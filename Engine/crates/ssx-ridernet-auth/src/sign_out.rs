use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use zeroize::Zeroizing;

use crate::discovery::discover;
use crate::error::AuthError;
use crate::issuer::Issuer;
use crate::loopback::{Callback, Expect, Listener, Program, Redirect};
use crate::session::{self, MAX_SESSION_BYTES, Session, session_path};
use crate::sign_in::BROWSER_TIME_LIMIT;
use crate::token;

#[derive(Debug)]
pub enum SignOut {
    Revoked,
    NotRevoked(AuthError),
    NotSignedIn,
}

enum Held {
    Removed(Option<AuthError>),
    NotSignedIn,
    Failed(AuthError),
}

impl From<ssx_files::Error> for Held {
    fn from(e: ssx_files::Error) -> Self {
        Held::Failed(e.into())
    }
}

pub fn sign_out(app_folder: &Path, issuer: &Issuer) -> Result<SignOut, AuthError> {
    let path = session_path(app_folder);
    let endpoints = discover(issuer);
    let result = ssx_files::update(&path, &session::options(), MAX_SESSION_BYTES, |old| {
        let Some(old) = old.map(Zeroizing::new) else { return Err(Held::NotSignedIn) };
        if let Err(newer) = ssx_files::newer::Syntax::Json.check(&old, session::SESSION_FORMAT) {
            return Err(Held::Failed(AuthError::Newer(newer)));
        }
        let why = match Session::parse(&old) {
            Ok(s) if s.is_for(issuer) => match endpoints {
                Ok(endpoints) => token::revoke(&endpoints.revocation, &s.refresh_token).err(),
                Err(e) => Some(e),
            },
            Ok(_) => Some(AuthError::File("the sign-in was another account server's; it is removed".into())),
            Err(e) => Some(e),
        };
        session::remove_held(&path).map_err(Held::Failed)?;
        Err(Held::Removed(why))
    });
    match result {
        Err(Held::Removed(None)) => Ok(SignOut::Revoked),
        Err(Held::Removed(Some(why))) => Ok(SignOut::NotRevoked(why)),
        Err(Held::NotSignedIn) => Ok(SignOut::NotSignedIn),
        Err(Held::Failed(e)) => Err(e),
        Ok(()) => Err(AuthError::File("the sign-out wrote the session file".into())),
    }
}

pub struct BrowserSignOut {
    issuer: String,
    listener: Listener,
    state: String,
    url: String,
    began: Instant,
    program: Program,
}

impl std::fmt::Debug for BrowserSignOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserSignOut").field("issuer", &self.issuer).finish_non_exhaustive()
    }
}

impl BrowserSignOut {
    // PORT(choice): the sign-out ends the browser's session at the account server (OpenID Connect RP-Initiated Logout
    // 1.0, its section 2: `client_id` avalanche-game, `post_logout_redirect_uri` http://127.0.0.1:<port>/signed-out, `state`), no
    // `id_token_hint`: the session file keeps no ID token, and the game's own sign-in leaves no browser session behind
    // (Keycloak 26.8.2 measured: after the code's exchange with `offline_access` the account has its offline session
    // and no online one), so the session to end is another client's (the website's, the account pages'), which a
    // hint of the game's would not name. Keycloak then asks "Do you want to log out?" when the browser has a session,
    // and redirects at once when it has none; it takes the loopback address on any port with this path (client
    // avalanche-game's `post.logout.redirect.uris` `http://127.0.0.1/signed-out`, narrowed from `http://127.0.0.1/*`
    // on 2026-12-27). The wait is the sign-in's 30 minutes
    // (`BROWSER_TIME_LIMIT`), which the caller's cancel ends at once. The browser's session of the first account
    // answered the next sign-in as that account (the player report of 2026-12-27). The console signed out through Xbox
    // Live's guide.
    pub fn begin(issuer: &Issuer, program: Program) -> Result<Option<BrowserSignOut>, AuthError> {
        let endpoints = discover(issuer)?;
        let Some(mut url) = endpoints.end_session else { return Ok(None) };
        let listener = Listener::bind()?;
        let state = crate::pkce::random_text()?;
        url.query_pairs_mut()
            .append_pair("client_id", ssx_core::ridernet::CLIENT_ID)
            .append_pair("post_logout_redirect_uri", &listener.redirect_uri(Redirect::SignOut))
            .append_pair("state", &state);
        let began = Instant::now();
        Ok(Some(BrowserSignOut { issuer: issuer.url().to_owned(), listener, state, url: url.into(), began, program }))
    }

    pub fn browser_url(&self) -> &str {
        &self.url
    }

    pub fn finish(self, cancel: &AtomicBool) -> Result<(), AuthError> {
        let deadline = self.began + BROWSER_TIME_LIMIT;
        self.finish_by(cancel, deadline)
    }

    pub(crate) fn finish_by(self, cancel: &AtomicBool, deadline: Instant) -> Result<(), AuthError> {
        let expect = Expect {
            state: self.state.clone(),
            issuer: self.issuer.clone(),
            port: self.listener.port(),
            program: self.program,
            redirect: Redirect::SignOut,
        };
        match self.listener.wait(expect, deadline, cancel)? {
            Callback::SignedOut => Ok(()),
            Callback::Code(_) | Callback::Error { .. } => {
                Err(AuthError::Malformed("a sign-in's redirect came to the sign-out".into()))
            }
        }
    }
}
