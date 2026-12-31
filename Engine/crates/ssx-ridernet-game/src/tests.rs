use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use ssx_ridernet::{TokenError, TokenRequest, TokenSource};
use ssx_ridernet_auth::testkit::{Authorize, Behaviour, FakeIssuer, browse};
use ssx_ridernet_auth::{Account, Issuer, SignIn};
use ssx_ridernet_proto::ConnectionState;
use ssx_ui::game::ridernet::{Link, RiderNet, Session, SignInFailure};

use super::*;

mod config;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ssx-ridernet-game-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn issuer(fake: &FakeIssuer) -> Issuer {
    fake.as_issuer().expect("a development build takes the fake")
}

fn browser() -> Opener {
    Arc::new(|url: &str| {
        let url = url.to_owned();
        std::thread::spawn(move || browse(&url));
        Ok(())
    })
}

fn idle_browser() -> Opener {
    Arc::new(|_: &str| Ok(()))
}

fn setup(fake: &FakeIssuer, folder: &Path, opener: Opener) -> Setup {
    Setup {
        app_folder: folder.to_owned(),
        issuer: Ok(issuer(fake)),
        service: Some("http://127.0.0.1:9".into()),
        options: ssx_ridernet::Options::default(),
        opener,
    }
}

fn launcher_sign_in(fake: &FakeIssuer, folder: &Path) -> Account {
    let flow = SignIn::begin(&issuer(fake)).expect("begun");
    let url = flow.browser_url().to_owned();
    let browsing = std::thread::spawn(move || browse(&url));
    let account = flow.finish(folder, &AtomicBool::new(false)).expect("signed in");
    assert_eq!(browsing.join().expect("the browser").expect("the page"), 200);
    account
}

fn end_of(rn: &mut GameRiderNet) -> Result<Session, SignInFailure> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(end) = rn.poll_sign_in() {
            return end;
        }
        assert!(Instant::now() < deadline, "the sign-in did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn frosty() -> Session {
    Session::SignedIn { name: "frosty".into() }
}

#[test]
fn without_a_session_the_game_is_offline_and_with_one_it_holds_the_client() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("start");
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    assert!(rn.can_sign_in());
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn);
    assert_eq!(rn.entered(), Session::NotSignedIn);
    assert!(rn.take_notes().iter().any(|n| n.contains("not signed in")));
    launcher_sign_in(&fake, &folder.0);
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    assert_ne!(rn.online().state(), ConnectionState::NotSignedIn, "the client");
    assert_eq!(rn.entered(), frosty());
    let mut none = setup(&fake, &folder.0, idle_browser());
    none.service = None;
    let mut rn = GameRiderNet::start(none);
    assert!(!rn.can_sign_in());
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn);
    assert!(matches!(rn.begin_sign_in(), Err(SignInFailure::Failed(_))));
}

#[test]
fn a_sign_in_from_the_game_swaps_offline_for_the_client_at_once() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("game");
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, browser()));
    rn.begin_sign_in().expect("started");
    assert!(matches!(rn.begin_sign_in(), Err(SignInFailure::Failed(_))), "one at a time");
    assert_eq!(end_of(&mut rn), Ok(frosty()));
    assert_ne!(rn.online().state(), ConnectionState::NotSignedIn, "no restart: the client now");
    assert!(ssx_ridernet_auth::stored(&folder.0, &issuer(&fake)).expect("read").is_some(), "the shared session");
    assert_eq!(rn.entered(), frosty());
    assert_eq!(fake.counts().exchanges, 1);
}

#[test]
fn cancel_ends_the_wait_and_an_error_answer_is_told() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("cancel");
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    rn.begin_sign_in().expect("started");
    rn.cancel_sign_in();
    assert!(rn.poll_sign_in().is_none(), "nothing after a cancel");
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn);
    fake.change(|b| b.authorize = Authorize::Deny("access_denied".into()));
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, browser()));
    rn.begin_sign_in().expect("started");
    match end_of(&mut rn) {
        Err(SignInFailure::Denied(text)) => assert!(text.contains("access_denied"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn);
    fake.change(|b| b.authorize = Authorize::Approve);
    let broken: Opener = Arc::new(|_: &str| Err(std::io::Error::other("no browser here")));
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, broken));
    rn.begin_sign_in().expect("started");
    assert_eq!(end_of(&mut rn), Err(SignInFailure::NoBrowser("no browser here".into())));
    fake.change(|b| b.down = true);
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, browser()));
    rn.begin_sign_in().expect("started");
    assert!(matches!(end_of(&mut rn), Err(SignInFailure::Unreachable(_))));
}

#[test]
fn a_sign_in_or_out_in_the_launcher_is_taken_at_the_next_entry() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("launcher");
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    assert_eq!(rn.entered(), Session::NotSignedIn);
    launcher_sign_in(&fake, &folder.0);
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn, "not before the entry");
    assert_eq!(rn.entered(), frosty());
    assert_ne!(rn.online().state(), ConnectionState::NotSignedIn);
    fake.change(|b| (b.sub, b.name) = ("5b7f".into(), "slush".into()));
    launcher_sign_in(&fake, &folder.0);
    assert_eq!(rn.entered(), Session::SignedIn { name: "slush".into() });
    ssx_ridernet_auth::sign_out(&folder.0, &issuer(&fake)).expect("signed out");
    assert_eq!(rn.entered(), Session::NotSignedIn);
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn);
    assert!(rn.take_notes().iter().any(|n| n.contains("signed out in another program")));
}

#[test]
fn a_request_finds_a_sign_out_or_another_account_and_the_frame_goes_offline() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("request");
    let account = launcher_sign_in(&fake, &folder.0);
    let tokens = AccountTokens::new(account, folder.0.clone(), issuer(&fake));
    let ask = |fresh| TokenRequest { fresh, until: Instant::now() + Duration::from_secs(10) };
    assert!(tokens.access_token(ask(false)).is_ok());
    assert!(tokens.access_token(ask(true)).is_ok(), "a fresh one after a 401");
    assert_eq!(fake.counts().refreshes, 1);
    let late = TokenRequest { fresh: false, until: Instant::now() };
    assert_eq!(tokens.access_token(late).err(), Some(TokenError::TimedOut), "no time left: out of time, no outage");
    assert_eq!(fake.counts().refreshes, 1, "nothing asked");
    fake.change(|b| b.sub = "another".into());
    launcher_sign_in(&fake, &folder.0);
    assert_eq!(tokens.access_token(ask(false)).err(), Some(TokenError::SignedOut));
    assert!(!tokens.signed_in());
    assert!(tokens.take_ended().is_some_and(|why| why.contains("another account")));
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    assert_ne!(rn.online().state(), ConnectionState::NotSignedIn);
    std::fs::remove_file(ssx_ridernet_auth::session_path(&folder.0)).expect("removed");
    let current = rn.current.as_ref().map(|c| Arc::clone(&c.tokens)).expect("signed in");
    assert_eq!(current.access_token(ask(false)).err(), Some(TokenError::SignedOut));
    rn.frame();
    assert_eq!(rn.online().state(), ConnectionState::NotSignedIn);
    assert!(rn.take_notes().iter().any(|n| n.contains("signed out in another program")));
}

#[test]
fn only_the_account_servers_own_page_is_handed_to_the_system() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let own = issuer(&fake);
    let page = format!("{}/protocol/openid-connect/auth?client_id=avalanche-game", fake.issuer());
    assert_eq!(sign_in::checked_page(&page, &own), Ok(()));
    let port = fake.port();
    for bad in [
        "file:///etc/passwd".to_owned(),
        "javascript:alert(1)".to_owned(),
        format!("http://127.0.0.1:{}/realms/community", port + 1),
        format!("https://127.0.0.1:{port}/realms/community"),
        format!("http://localhost:{port}/realms/community"),
        "not an address".to_owned(),
    ] {
        assert!(sign_in::checked_page(&bad, &own).is_err(), "{bad}");
    }
}

#[test]
fn the_link_is_connecting_until_the_check_ends_and_unreachable_when_nobody_answers() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("link");
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    assert_eq!(rn.link(), Link::SignedOut);
    rn.connect();
    assert_eq!(rn.link(), Link::SignedOut, "nothing to connect without a session");
    launcher_sign_in(&fake, &folder.0);
    let mut rn = GameRiderNet::start(setup(&fake, &folder.0, idle_browser()));
    assert_eq!(rn.link(), Link::Unreachable, "nothing sent at the start: a connect job connects (r03c §5.5)");
    rn.connect();
    assert_eq!(rn.link(), Link::Connecting, "the check sent by the connect job");
    rn.connect();
    let deadline = Instant::now() + Duration::from_secs(20);
    while rn.link() == Link::Connecting {
        assert!(Instant::now() < deadline, "the check did not end");
        rn.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(rn.link(), Link::Unreachable, "nobody listens on the service's port");
    assert!(rn.client_config().is_none());
    let notes = rn.take_notes();
    assert!(notes.iter().any(|n| n.contains("not connected")), "{notes:?}");
    let sent = notes.iter().filter(|n| n.contains("check sent")).count();
    assert_eq!(sent, 1, "no second check while the first was under way: {notes:?}");
    rn.connect();
    assert_eq!(rn.link(), Link::Connecting, "sent again");
    ssx_ridernet_auth::sign_out(&folder.0, &issuer(&fake)).expect("signed out");
    assert_eq!(rn.entered(), Session::NotSignedIn);
    assert_eq!(rn.link(), Link::SignedOut);
}

struct Scripted {
    origin: String,
    down: Arc<std::sync::atomic::AtomicBool>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Scripted {
    fn start() -> Self {
        use ssx_ridernet_proto::Endpoint;
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        listener.set_nonblocking(true).expect("non-blocking");
        let origin = format!("http://{}", listener.local_addr().expect("its address"));
        let (down, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (is_down, stopped) = (Arc::clone(&down), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let (mut read, mut chunk) = (Vec::new(), [0u8; 4096]);
                let end = loop {
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => read.extend_from_slice(&chunk[..n]),
                        _ => break None,
                    }
                    if let Some(end) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(end);
                    }
                };
                let Some(end) = end else { continue };
                let head = String::from_utf8_lossy(&read[..end]).to_ascii_lowercase();
                let length = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                while read.len() < end + 4 + length {
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => read.extend_from_slice(&chunk[..n]),
                        _ => break,
                    }
                }
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let (status, body): (u16, Vec<u8>) = if is_down.load(Ordering::Acquire) {
                    (502, Vec::new())
                } else if path == FetchClientConfig::PATH.to_ascii_lowercase() {
                    let config = ssx_ridernet_proto::encode_response::<FetchClientConfig>(&ClientConfig::default());
                    (200, config.expect("the configuration encoded"))
                } else if path == ssx_ridernet_proto::session::PATH {
                    (200, br#"{"id":7,"name":"frosty"}"#.to_vec())
                } else {
                    let unknown =
                        ssx_ridernet_proto::ErrorAnswer::new(ssx_ridernet_proto::Refusal::NotFound, "no such path");
                    (404, unknown.to_json().expect("the error answer encoded"))
                };
                let reply =
                    format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(reply.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Self { origin, down, stop, thread: Some(thread) }
    }

    fn set_down(&self, down: bool) {
        self.down.store(down, std::sync::atomic::Ordering::Release);
    }
}

impl Drop for Scripted {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn frames_while(rn: &mut GameRiderNet, mut going: impl FnMut(&GameRiderNet) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while going(rn) {
        assert!(Instant::now() < deadline, "still going after 20 s: link {:?}, notes {:?}", rn.link(), rn.notes);
        rn.frame();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn command(rn: &mut GameRiderNet) -> Result<ClientConfig, OnlineError> {
    let pending = ssx_ridernet_proto::online::send::<FetchClientConfig>(rn.online(), &Empty::default()).expect("sent");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        rn.frame();
        if let Status::Ready(end) = pending.poll(rn.online()) {
            return end;
        }
        assert!(Instant::now() < deadline, "the command did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_lost_connection_stays_lost_through_the_clients_retry_until_a_connect_job_checks_again() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("lost-link");
    launcher_sign_in(&fake, &folder.0);
    let service = Scripted::start();
    let advanced = Arc::new(AtomicU64::new(0));
    let clock: Arc<dyn Fn() -> Instant + Send + Sync> = {
        let (advanced, start) = (Arc::clone(&advanced), Instant::now());
        Arc::new(move || start + Duration::from_millis(advanced.load(Ordering::Acquire)))
    };
    let options = ssx_ridernet::Options {
        timeout: Duration::from_secs(5),
        backoff: ssx_ridernet::Backoff::driven(clock, 0),
        ..ssx_ridernet::Options::default()
    };
    let setup = Setup { service: Some(service.origin.clone()), options, ..setup(&fake, &folder.0, idle_browser()) };
    let mut rn = GameRiderNet::start(setup);
    rn.connect();
    frames_while(&mut rn, |rn| rn.link() == Link::Connecting);
    assert_eq!(rn.link(), Link::Connected, "the connect job's check answered");
    frames_while(&mut rn, |rn| rn.me().is_none());

    service.set_down(true);
    assert_eq!(command(&mut rn).err(), Some(OnlineError::Offline));
    assert_eq!(rn.online().state(), ConnectionState::Unreachable);
    rn.frame();
    assert_eq!(rn.link(), Link::Unreachable, "the connection lost");

    service.set_down(false);
    advanced.fetch_add(60_000, Ordering::AcqRel);
    command(&mut rn).expect("the client reaches the service again");
    assert_eq!(rn.online().state(), ConnectionState::Online);
    for _ in 0..10 {
        rn.frame();
        assert_eq!(rn.link(), Link::Unreachable, "not connected by the client's retry");
    }

    rn.connect();
    assert_eq!(rn.link(), Link::Connecting);
    frames_while(&mut rn, |rn| rn.link() == Link::Connecting);
    assert_eq!(rn.link(), Link::Connected);
    let notes = rn.take_notes();
    assert_eq!(notes.iter().filter(|n| n.contains("the connection was lost")).count(), 1, "{notes:?}");
}
