use std::path::Path;

use super::super::view::{download_button, missing_notes};
use super::*;

fn offered() -> Seen {
    Seen { looked: true, lacks: Some(49_300_000), ..Seen::default() }
}

#[test]
fn a_missing_optional_server_is_offered_for_download() {
    let get = Get::of(&offered(), None);
    assert_eq!(get, Get::Offer(Some(49_300_000)));
    let button = download_button(&get, true);
    assert_eq!((button.label.as_str(), button.enabled, button.primary), ("Download server", true, true));
    let [(false, note)] = &missing_notes(&get, Path::new("/x/avalanche-server"))[..] else { panic!("one warning") };
    assert!(note.contains("optional part of this version (49.3 MB on disk)"), "{note}");
    assert!(!download_button(&get, false).enabled);
    let waiting = Get::of(&Seen::default(), None);
    assert_eq!(waiting, Get::Waiting);
    assert!(!download_button(&waiting, true).enabled);
}

#[test]
fn the_download_shows_its_progress_and_its_failure() {
    let asked = |a: Asked| Some(a);
    assert_eq!(Get::of(&offered(), asked(Asked::Looking).as_ref()), Get::Checking);
    assert_eq!(Get::of(&offered(), asked(Asked::News).as_ref()), Get::Checking);
    let getting = Seen { getting: Some((0.5, 10, 20)), ..offered() };
    let get = Get::of(&getting, asked(Asked::Begun).as_ref());
    assert_eq!(get, Get::Getting { fraction: 0.5, received: 10, total: 20 });
    let button = download_button(&get, true);
    assert_eq!((button.label.as_str(), button.enabled), ("Downloading server\u{2026}", false));
    assert_eq!(missing_notes(&get, Path::new("x")), [], "the status line says it");
    assert_eq!(getting_line(5_000_000, 49_300_000, 0.1), "Downloading the dedicated server: 5.0 MB of 49.3 MB (10 %).");
    let why = "Close the game or tool the launcher started first.";
    let waits = Seen { ready: true, waits: Some(why), ..offered() };
    let get = Get::of(&waits, asked(Asked::Begun).as_ref());
    assert_eq!(get, Get::Ready(why));
    assert_eq!(missing_notes(&get, Path::new("x")), [(false, why.to_owned())]);
    assert!(!download_button(&get, true).enabled);
    let ready = Seen { ready: true, ..offered() };
    assert_eq!(Get::of(&ready, asked(Asked::Begun).as_ref()), Get::Installing);
    let installing = Seen { installing: true, ..offered() };
    assert_eq!(Get::of(&installing, asked(Asked::Begun).as_ref()), Get::Installing);
    let asking = Seen { asking: true, ..offered() };
    assert_eq!(Get::of(&asking, asked(Asked::Begun).as_ref()), Get::Checking);
    let paused = Seen { paused: true, ..offered() };
    let get = Get::of(&paused, asked(Asked::Begun).as_ref());
    assert_eq!(get, Get::Paused);
    assert_eq!(download_button(&get, true).label, "Download server");
    let told = Told { good: false, text: "The download failed.".into(), detail: Some("HTTP 404".into()) };
    let get = Get::of(&offered(), asked(Asked::Failed(told)).as_ref());
    let button = download_button(&get, true);
    assert_eq!((button.label.as_str(), button.enabled), ("Try again", true));
    let notes = missing_notes(&get, Path::new("x"));
    let failed = "The server could not be downloaded. The download failed.";
    assert_eq!(notes, [(false, failed.to_owned()), (true, "HTTP 404".to_owned())], "the reason beneath, not a warning");
}

#[test]
fn without_an_updater_the_note_says_why() {
    let seen =
        Seen { none: Some("RecompLauncher installed Project Avalanche and installs its updates.".into()), ..offered() };
    let get = Get::of(&seen, Some(&Asked::Looking));
    let button = download_button(&get, true);
    assert_eq!((button.label.as_str(), button.enabled), ("Start server", false));
    let [(false, note)] = &missing_notes(&get, Path::new("/x/avalanche-server"))[..] else { panic!("one warning") };
    assert!(
        note.contains("/x/avalanche-server")
            && note.ends_with("RecompLauncher installed Project Avalanche and installs its updates."),
        "{note}"
    );
}
