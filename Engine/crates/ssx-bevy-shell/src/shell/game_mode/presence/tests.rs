use super::*;

fn lines(details: &str, state: Option<&str>, competing: bool, timer: Timer) -> Lines {
    Lines { details: details.into(), state: state.map(str::to_string), competing, timer }
}

#[test]
fn the_activity_has_the_lines_the_logo_and_both_buttons() {
    let a = activity(
        &lines("WORLD TOUR · RACE IT!", Some("Corkscrew, Kilimanjaro"), false, Timer::Run),
        Some(1_763_250_000),
        None,
    );
    assert_eq!(
        a.to_json(),
        serde_json::json!({
            "type": 0,
            "details": "WORLD TOUR · RACE IT!",
            "state": "Corkscrew, Kilimanjaro",
            "timestamps": { "start": 1_763_250_000u64 },
            "assets": { "large_image": "logo", "large_text": large_text() },
            "buttons": [
                { "label": "Get Project Avalanche", "url": "https://github.com/MnkyArts/ProjectAvalanche/releases" },
                { "label": "Join the Discord", "url": "https://discord.com/invite/XrFGQEfwdJ" },
            ],
        })
    );
    let a = activity(&lines("Online · Race", None, true, Timer::Run), None, None);
    let j = a.to_json();
    assert_eq!(j["type"], 5);
    assert!(j.get("state").is_none() && j.get("timestamps").is_none());
    assert_eq!(a.buttons().len(), 2);
}

#[test]
fn an_event_is_a_party_to_join() {
    use ssx_ridernet_proto::{DropKey, event_links::LinkCode, liveevents::EventId};
    let code = LinkCode::read("0123456789abcdef").unwrap();
    let (event, drop, plate) = (EventId::new(7).unwrap(), DropKey(1), Some("alaska-denali"));
    let party = |riders| Party { event, code, riders, open: true, drop, event_type: 6, plate };
    let a = |riders| activity(&lines("Global Event", None, false, Timer::Game), None, Some(party(riders))).to_json();
    let j = a(12);
    assert_eq!(j["party"], serde_json::json!({ "id": "event-7", "size": [12, 100_001], "privacy": 1 }));
    assert_eq!(j["secrets"], serde_json::json!({ "join": "0123456789abcdef" }));
    assert!(j.get("buttons").is_none());
    let friends =
        activity(&lines("Global Event", None, false, Timer::Game), None, Some(Party { open: false, ..party(12) }));
    let friends = friends.to_json();
    let banner = |j: &serde_json::Value| j["assets"]["invite_cover_image"].as_str().map(str::to_string);
    assert_eq!(banner(&j).as_deref(), Some("https://projavalanche.com/discord/invite/alaska-denali.png"));
    let nowhere =
        activity(&lines("Global Event", None, false, Timer::Game), None, Some(Party { plate: None, ..party(12) }));
    assert_eq!(banner(&nowhere.to_json()).as_deref(), Some("logo"));
    let alone = activity(&lines("Global Event", None, false, Timer::Game), None, None).to_json();
    assert_eq!((banner(&alone), &alone["assets"]["large_image"]), (None, &"logo".into()));
    assert_eq!((&friends["party"]["privacy"], &friends["secrets"]), (&0.into(), &j["secrets"]));
    assert_eq!((&a(0)["party"]["size"][0], &a(u32::MAX)["party"]["size"][0]), (&1.into(), &100_000.into()));
}

#[test]
fn a_hostile_line_is_cleaned_and_bounded() {
    let hostile = format!("\u{202E}Big\u{0}Air\u{200B} {}", "x".repeat(500));
    let a = activity(&lines("Map · Race", Some(&hostile), false, Timer::Run), None, None);
    let state = a.state.as_ref().map(|t| t.as_str().to_string()).unwrap();
    assert!(state.starts_with("BigAir x") && state.len() <= 128, "{state:?}");
}

#[test]
fn a_long_drop_is_cut_behind_the_type() {
    for name in ["Ж".repeat(200), "雪".repeat(200), "Whiteout ".repeat(40)] {
        let a = activity(&lines(&format!("RACE IT! · {name}"), Some("GLOBAL EVENTS"), false, Timer::Run), None, None);
        let details = a.details.as_ref().map(|t| t.as_str().to_string()).unwrap();
        assert!(details.starts_with("RACE IT! · ") && details.ends_with('…'), "{details:?}");
        assert!((120..=128).contains(&details.len()), "{details:?}");
    }
}

#[test]
fn the_constants_are_valid() {
    assert!(ssx_discord::payload::valid_client_id(APPLICATION_ID));
    assert!(AssetKey::new(LARGE_IMAGE).is_some());
    assert!(BUTTONS.iter().all(|(l, u)| Button::new(l, u).is_some()));
}

#[cfg(unix)]
#[test]
fn off_opens_no_socket_and_on_connects() {
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};
    let dir = std::env::temp_dir().join(format!("sp-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("discord-ipc-0");
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = Config { client_id: APPLICATION_ID.into(), endpoints: vec![path.clone()], timing: Timing::default() };
    assert!(client(DiscordPresence::Off, config.clone()).is_none());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(listener.accept().map(|_| ()).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    let on = client(DiscordPresence::On, config).unwrap().unwrap();
    let started = Instant::now();
    let connected = loop {
        match listener.accept() {
            Ok(_) => break true,
            Err(_) if started.elapsed() < Duration::from_secs(5) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => break false,
        }
    };
    assert!(connected);
    assert!(on.stop(Duration::from_secs(5)));
    let _ = std::fs::remove_dir_all(&dir);
}
