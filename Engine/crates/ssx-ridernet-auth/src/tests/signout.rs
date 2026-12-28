use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{Scratch, fake, issuer_of, refresh_token_in, sign_in};
use crate::testkit::{Behaviour, browse};
use crate::{AuthError, BrowserSignOut, Program, SignOut, sign_out, stored};

#[test]
fn sign_out_revokes_the_token_then_removes_the_file() {
    let fake = fake(Behaviour::default());
    let folder = Scratch::new("signout");
    let account = sign_in(&fake, &folder).expect("signed in");
    let token = refresh_token_in(&folder);
    let result = sign_out(folder.path(), &issuer_of(&fake)).expect("signed out");
    assert!(matches!(result, SignOut::Revoked), "{result:?}");
    assert!(!fake.is_alive(&token), "revoked at the issuer");
    assert!(!folder.session().exists());
    assert_eq!(fake.counts().revocations, 1);
    assert!(stored(folder.path(), &issuer_of(&fake)).expect("read").is_none());
    let e = account.fresh_access_token().expect_err("signed out");
    assert!(matches!(e, AuthError::SignedOutElsewhere), "{e}");
    assert!(matches!(sign_out(folder.path(), &issuer_of(&fake)).expect("nothing"), SignOut::NotSignedIn));
}

#[test]
fn sign_out_with_the_issuer_down_removes_the_file_and_says_so() {
    let fake = fake(Behaviour::default());
    let folder = Scratch::new("signout-down");
    sign_in(&fake, &folder).expect("signed in");
    let token = refresh_token_in(&folder);
    fake.change(|b| b.down = true);
    let result = sign_out(folder.path(), &issuer_of(&fake)).expect("signed out here");
    assert!(matches!(&result, SignOut::NotRevoked(AuthError::Unreachable(_))), "{result:?}");
    assert!(!folder.session().exists());
    assert!(fake.is_alive(&token), "not revoked");
    fake.change(|b| b.down = false);
    sign_in(&fake, &folder).expect("signed in");
    let issuer = issuer_of(&fake);
    drop(fake);
    let result = sign_out(folder.path(), &issuer).expect("signed out here");
    assert!(matches!(&result, SignOut::NotRevoked(AuthError::Unreachable(_))), "{result:?}");
    assert!(!folder.session().exists());
}

#[test]
fn a_session_of_another_issuer_is_removed_without_sending_its_token() {
    let first = fake(Behaviour::default());
    let folder = Scratch::new("signout-other");
    sign_in(&first, &folder).expect("signed in");
    let other = fake(Behaviour::default());
    let result = sign_out(folder.path(), &issuer_of(&other)).expect("removed");
    assert!(matches!(&result, SignOut::NotRevoked(AuthError::File(m)) if m.contains("another")), "{result:?}");
    assert_eq!(first.counts().revocations + other.counts().revocations, 0);
    assert!(!folder.session().exists());
    std::fs::create_dir_all(folder.session().parent().expect("its folder")).expect("the folder");
    std::fs::write(folder.session(), b"{ not json").expect("a damaged file");
    let result = sign_out(folder.path(), &issuer_of(&other)).expect("removed");
    assert!(matches!(result, SignOut::NotRevoked(AuthError::File(_))), "{result:?}");
    assert!(!folder.session().exists());
}

#[test]
fn the_browser_sign_out_ends_the_browsers_session_at_the_account_server() {
    let lars = ("0a97d37a-6580-4c35-a5c0-02ac7aa4b4f6".to_owned(), "lars".to_owned());
    let fake = fake(Behaviour { browser: Some(lars), ..Behaviour::default() });
    let folder = Scratch::new("signout-browser");
    sign_in(&fake, &folder).expect("signed in");
    assert!(matches!(sign_out(folder.path(), &issuer_of(&fake)).expect("signed out"), SignOut::Revoked));
    assert!(fake.browser().is_some(), "the token's revocation leaves the browser's session");
    let browser = BrowserSignOut::begin(&issuer_of(&fake), Program::Launcher).expect("begun").expect("an endpoint");
    let url = url::Url::parse(browser.browser_url()).expect("an address");
    assert!(url.as_str().starts_with(&format!("{}/protocol/openid-connect/logout?", fake.issuer())));
    let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q.len(), 3, "client_id, post_logout_redirect_uri, state: {q:?}");
    assert_eq!(q["client_id"], "avalanche-game");
    assert_eq!(q["state"].len(), 43);
    let back = url::Url::parse(&q["post_logout_redirect_uri"]).expect("the redirect");
    assert_eq!((back.scheme(), back.host_str(), back.path()), ("http", Some("127.0.0.1"), "/signed-out"));
    let port = back.port().expect("a port");
    let waiting = std::thread::spawn(move || browser.finish(&AtomicBool::new(false)));
    let refused = crate::testkit::raw(
        std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        format!("GET /signed-out?state=another HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes(),
    )
    .expect("an answer");
    assert_eq!(crate::testkit::status_of(&refused), Some(400));
    assert_eq!(browse(url.as_str()).ok(), Some(200), "the loopback page");
    waiting.join().expect("the wait").expect("the browser signed out");
    assert_eq!(fake.browser(), None, "the browser's session ended");
    assert_eq!(fake.counts().logouts, 1);
    let again = BrowserSignOut::begin(&issuer_of(&fake), Program::Launcher).expect("begun").expect("an endpoint");
    let page = again.browser_url().to_owned();
    let browsing = std::thread::spawn(move || browse(&page));
    again.finish(&AtomicBool::new(false)).expect("signed out again");
    assert_eq!(browsing.join().expect("the browser").ok(), Some(200));
    assert_eq!(fake.counts().logouts, 2);
    assert!(stored(folder.path(), &issuer_of(&fake)).expect("read").is_none());
}

#[test]
fn the_browser_sign_outs_wait_ends_at_cancel_and_at_its_limit() {
    let fake = fake(Behaviour::default());
    let browser = BrowserSignOut::begin(&issuer_of(&fake), Program::Launcher).expect("begun").expect("an endpoint");
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&cancel);
    let waiting = std::thread::spawn(move || browser.finish(&stop));
    std::thread::sleep(Duration::from_millis(150));
    cancel.store(true, Ordering::Release);
    assert!(matches!(waiting.join().expect("the wait"), Err(AuthError::Cancelled)));
    let browser = BrowserSignOut::begin(&issuer_of(&fake), Program::Launcher).expect("begun").expect("an endpoint");
    let limit = Instant::now() + Duration::from_millis(200);
    assert!(matches!(browser.finish_by(&AtomicBool::new(false), limit), Err(AuthError::TimedOut)));
    assert_eq!(fake.counts().logouts, 0);
}
