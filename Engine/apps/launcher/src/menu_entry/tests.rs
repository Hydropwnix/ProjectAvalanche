use std::ffi::OsString;
use std::fs;

use ssx_update::disk::Real;

use super::*;
use crate::data_folder::tests::{Cut, Scratch, link};

const HOSTILE: [&str; 5] = [
    "/home/you/Games/Project Avalanche",
    "/home/you/Spiele/Übung 雪",
    "/home/you/a\"b$c`d\\e%f g",
    "/home/you/new\nline\ttab",
    "/home/you/\" --evil %u",
];

#[test]
fn the_places_follow_the_xdg_rules() {
    let of = |data: Option<&str>, home: Option<&str>| Places::of(data.map(OsString::from), home.map(OsString::from));
    assert_eq!(of(Some("/d"), Some("/h")).unwrap().entry(), Path::new("/d/applications/project-avalanche.desktop"));
    assert_eq!(of(Some("d"), Some("/h")).unwrap().data, Path::new("/h/.local/share"));
    assert_eq!(of(Some(""), Some("/h")).unwrap().data, Path::new("/h/.local/share"));
    assert_eq!(of(None, Some("h")), None);
    assert_eq!(of(None, None), None);
    let icon = of(Some("/d"), None).unwrap().icon(48);
    assert_eq!(icon, Path::new("/d/icons/hicolor/48x48/apps/project-avalanche.png"));
}

#[test]
fn every_folder_name_gives_one_valid_entry_that_starts_its_launcher() {
    let s = Scratch::new("menu-valid");
    let places = Places { data: s.0.clone() };
    for folder in HOSTILE {
        let launcher = Path::new(folder).join("project-avalanche");
        let text = entry(&launcher).unwrap();
        let keys: Vec<_> = text.lines().filter_map(|line| line.split_once('=').map(|(key, _)| key)).collect();
        assert_eq!(keys.len(), 10, "{folder:?}: {text}");
        write(&places, &launcher, &[], &Real).unwrap();
        assert_eq!(whose(&places, &launcher), Ok(Whose::Ours), "{folder:?}");
        assert!(
            matches!(validate(&places.entry()), None | Some(Ok(()))),
            "{folder:?}: {:?}",
            validate(&places.entry())
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let launcher = Path::new(std::ffi::OsStr::from_bytes(b"/home/you/\xff/project-avalanche"));
        assert_eq!(entry(launcher), None);
        assert!(write(&places, launcher, &[], &Real).is_err());
    }
}

#[test]
fn the_icons_are_the_logo_at_every_size() {
    let icons = icons().unwrap();
    assert_eq!(icons.iter().map(|(size, _)| *size).collect::<Vec<_>>(), SIZES);
    for (size, png) in icons {
        let picture = Picture::from_png(png, "an icon").unwrap();
        assert_eq!((picture.width, picture.height), (*size, *size));
    }
}

#[test]
fn only_this_installs_entry_goes_and_a_cut_removal_is_finished() {
    let s = Scratch::new("menu-remove");
    let places = Places { data: s.0.clone() };
    let (ours, other) = (Path::new("/a/project-avalanche"), Path::new("/b/project-avalanche"));
    let icons = icons().unwrap();
    write(&places, ours, icons, &Real).unwrap();
    s.put("icons/hicolor/48x48/apps/other.png", "another program's");
    let written = s.picture();
    assert_eq!(written.len(), 4 + SIZES.len() * 3 + 1, "{written:?}");
    assert_eq!(remove(&places, other, &Real), Ok(false));
    assert_eq!(s.picture(), written);
    assert!(remove(&places, ours, &Cut::after(1)).is_err());
    assert_eq!(whose(&places, ours), Ok(Whose::Nobody));
    assert_eq!(remove(&places, ours, &Real), Ok(true));
    let left: Vec<_> = s.picture().into_iter().filter(|(_, what)| what != "folder").collect();
    assert_eq!(left, [("icons/hicolor/48x48/apps/other.png".to_owned(), "another program's".to_owned())]);
    assert_eq!(remove(&places, ours, &Real), Ok(false));
}

#[test]
fn another_installs_entry_or_a_link_in_its_place_stays() {
    let s = Scratch::new("menu-other");
    let places = Places { data: s.0.clone() };
    let ours = Path::new("/a/project-avalanche");
    write(&places, Path::new("/b/project-avalanche"), &[], &Real).unwrap();
    assert_eq!(whose(&places, ours), Ok(Whose::Other));
    assert_eq!(remove(&places, ours, &Real), Ok(false));
    let elsewhere = s.at("elsewhere.desktop");
    fs::write(&elsewhere, entry(ours).unwrap()).unwrap();
    fs::remove_file(places.entry()).unwrap();
    link(&elsewhere, &places.entry());
    assert_eq!(whose(&places, ours), Ok(Whose::Other));
    assert_eq!(remove(&places, ours, &Real), Ok(false));
    assert!(fs::symlink_metadata(places.entry()).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), entry(ours).unwrap());
}
