use ssx_ridernet_auth::{AuthError, SignOut};

use crate::account::BrowserEnd;
use crate::ui::widgets::shown;

// PORT(choice): the Account section's words (RiderNet's sign-in in the launcher): what RiderNet is in one line, Sign
// in, the wait for the browser with Cancel and "Open the page again", the signed-in name with Manage account and Sign
// out, the sign-out's wait for the browser with Skip, and each way a step can end. The console signed in through Xbox
// Live, with no launcher.
pub const LEAD: &str = "Your account for RiderNet, the game's online side (leaderboards, rival ghosts, Global Events): \
     one account at the project's own account server, apart from your profiles. Without it the game plays offline.";

pub const ROW: &str = "RiderNet account";
pub const READING: &str = "Reading the sign-in on this computer\u{2026}";
pub const SIGNED_OUT: &str = "Not signed in. Sign in opens the account server's page in your browser, where you sign \
     in or make an account; the launcher keeps the sign-in on this computer.";
pub const WAITING: &str = "Waiting for your browser: sign in on the page it opened, then come back here. The page \
     stays valid for 30 minutes.";
pub const STARTING: &str = "Asking the account server\u{2026}";
pub const SIGNED_IN: &str = "Manage account opens your account page in your browser: your name, password and devices, \
     and deleting the account. Sign out ends the sign-in here, at the account server and in your browser.";
pub const SIGNING_OUT: &str = "Signing out\u{2026}";
pub const SIGNING_OUT_BROWSER: &str = "Signed out on this computer. Your browser opened the account server's page to \
     sign out there too: confirm it if the page asks, then come back here.";

pub const SIGN_IN: &str = "Sign in";
pub const CANCEL: &str = "Cancel";
pub const OPEN_AGAIN: &str = "Open the page again";
pub const MANAGE: &str = "Manage account";
pub const SIGN_OUT: &str = "Sign out";
pub const SKIP: &str = "Skip";

pub fn signed_in_as(name: &str) -> String {
    format!("Signed in as {}", shown(name))
}

pub fn no_server(why: &str) -> String {
    format!("Signing in is not possible in this build: {why}")
}

pub fn unreadable(why: &str) -> String {
    format!("The sign-in on this computer cannot be used: {why} Sign in again to replace it.")
}

pub fn signed_in(name: &str) -> String {
    format!("Signed in to RiderNet as {}.", shown(name))
}

pub fn not_signed_in(e: &AuthError) -> String {
    format!("Not signed in: {e}.")
}

pub fn signed_out(
    result: &Result<SignOut, AuthError>,
    browser: Option<&BrowserEnd>,
    page: &str,
    website: bool,
) -> (bool, String) {
    let section = if website { "Apps with access" } else { "Applications" };
    let (token_ok, token) = match result {
        Ok(SignOut::Revoked) => (true, None),
        Ok(SignOut::NotRevoked(e)) => (
            false,
            Some(format!(
                "Signed out on this computer, but the account server was not told ({e}). The sign-in stays valid \
                 there until it goes unused; to end it now, sign in to your account page at {page} and remove \
                 the game's access under {section}."
            )),
        ),
        Ok(SignOut::NotSignedIn) => (true, Some("Not signed in on this computer.".to_owned())),
        Err(e) => return (false, format!("Not signed out: {e}.")),
    };
    let (browser_ok, in_browser) = match browser {
        Some(BrowserEnd::SignedOut) => (true, "Your browser is signed out of the account server too."),
        Some(BrowserEnd::Skipped) => (
            true,
            "Your browser was not signed out of the account server (skipped): if it is signed in there, the next \
             sign-in's page names that account, and its \u{201c}Restart login\u{201d} signs in another.",
        ),
        Some(BrowserEnd::NoEndpoint) => (true, "The account server offers no sign-out for your browser."),
        Some(BrowserEnd::Failed(_)) | None => (false, ""),
    };
    let failed_browser = match browser {
        Some(BrowserEnd::Failed(e)) => format!("Your browser was not signed out of the account server: {e}."),
        _ => String::new(),
    };
    let text = match (token, browser) {
        (None, Some(BrowserEnd::SignedOut)) => {
            "Signed out, here, at the account server and in your browser.".to_owned()
        }
        (None, _) => format!("Signed out, here and at the account server. {in_browser}{failed_browser}"),
        (Some(token), _) => format!("{token} {in_browser}{failed_browser}"),
    };
    (token_ok && browser_ok, text.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_out_not_revoked_names_the_page_and_its_section() {
        let failed = || Ok(SignOut::NotRevoked(AuthError::Unreachable("no answer".into())));
        let out = Some(&BrowserEnd::SignedOut);
        let (ok, web) = signed_out(&failed(), out, "https://projavalanche.com/account/security/#rn-apps", true);
        assert!(!ok);
        assert!(web.contains("https://projavalanche.com/account/security/#rn-apps"), "{web}");
        assert!(
            web.ends_with("under Apps with access. Your browser is signed out of the account server too."),
            "{web}"
        );
        let (_, console) = signed_out(&failed(), out, "http://127.0.0.1:8080/realms/community/account", false);
        assert!(console.contains("under Applications."), "{console}");
        assert!(signed_out(&Ok(SignOut::Revoked), out, "", true).0);
    }

    #[test]
    fn a_sign_outs_browser_half_is_said() {
        let revoked = || Ok(SignOut::Revoked);
        let said = |b: BrowserEnd| signed_out(&revoked(), Some(&b), "", true);
        assert_eq!(
            said(BrowserEnd::SignedOut),
            (true, "Signed out, here, at the account server and in your browser.".into())
        );
        let (ok, skipped) = said(BrowserEnd::Skipped);
        assert!(
            ok && skipped.starts_with("Signed out, here and at the account server. Your browser was not"),
            "{skipped}"
        );
        assert!(skipped.contains("Restart login"), "{skipped}");
        let (ok, none) = said(BrowserEnd::NoEndpoint);
        assert!(ok && none.ends_with("offers no sign-out for your browser."), "{none}");
        let (ok, failed) = said(BrowserEnd::Failed(AuthError::Unreachable("no answer".into())));
        assert!(
            !ok && failed.contains("was not signed out of the account server: the account server cannot be"),
            "{failed}"
        );
        let busy = Err(AuthError::Busy);
        let (ok, text) = signed_out(&busy, None, "", true);
        assert!(!ok && text.starts_with("Not signed out: ") && !text.contains("browser"), "{text}");
    }
}
