use std::collections::BTreeSet;
use std::path::Path;

use ssx_install::found::Ours;

use super::*;

const ENGLISH: &str = include_str!("../../../../tools/installer/en.isl");
const GERMAN: &str = include_str!("../../../../tools/installer/de.isl");

fn refusals() -> Vec<Refusal> {
    let path = PathBuf::from("/a");
    vec![
        Refusal::NotWhole,
        Refusal::BadName("con".into()),
        Refusal::NoDrive(path.clone()),
        Refusal::DriveRoot,
        Refusal::System(path.clone()),
        Refusal::Network,
        Refusal::NotAFolder(path.clone()),
        Refusal::NoPrograms,
        Refusal::InsideInstall(path.clone()),
        Refusal::InsidePlayerFolder(path.clone()),
        Refusal::Taken(path.clone()),
        Refusal::Untouchable(path.clone(), Untouchable::RecompLauncher),
        Refusal::Untouchable(path.clone(), Untouchable::OtherSystem),
        Refusal::Untouchable(path.clone(), Untouchable::Newer),
        Refusal::TooLong(3),
        Refusal::FileTooLarge,
        Refusal::NoSpace { needed: 2, free: 1 },
        Refusal::NotWritable(path, io::ErrorKind::Other, "why".into()),
    ]
}

fn stops() -> Vec<Stop> {
    let disk = Stop::Disk("/a".into(), io::ErrorKind::Other, "why".into());
    vec![Stop::Running(vec!["a".into(), "b".into()]), Stop::Busy, disk]
}

const WARNINGS: [Warning; 7] = [
    Warning::Synced,
    Warning::Personal(Personal::Desktop),
    Warning::Personal(Personal::Documents),
    Warning::Memory,
    Warning::Removable,
    Warning::Plain(FileSystem::Fat32),
    Warning::Plain(FileSystem::ExFat),
];

fn messages(text: &str) -> BTreeSet<&str> {
    let own = text.split_once("[CustomMessages]").expect("the section").1;
    own.lines().filter_map(|line| Some(line.split_once('=')?.0.trim())).collect()
}

#[test]
fn every_reason_has_its_words_in_both_languages() {
    let (refusals, stops) = (refusals(), stops());
    let refused = refusals.iter().map(refusal_id).chain(stops.iter().map(stop_id)).chain(["warned"]);
    let mut wanted: BTreeSet<String> = refused.map(|id| format!("Refused_{id}")).collect();
    wanted.extend(WARNINGS.map(|warning| format!("Warning_{}", warning_id(warning))));
    assert_eq!(wanted.len(), 18 + 3 + 1 + 7, "every id is its own");
    for (language, text) in [("English", ENGLISH), ("German", GERMAN)] {
        let has = messages(text);
        let has: BTreeSet<String> = has
            .iter()
            .filter(|m| m.starts_with("Refused_") || m.starts_with("Warning_"))
            .map(|m| m.to_string())
            .collect();
        assert_eq!(has, wanted, "{language}");
    }
    assert_eq!(messages(ENGLISH), messages(GERMAN));
}

#[test]
fn an_answer_is_lines_whatever_is_in_it() {
    let said = Said::refusal(&Refusal::BadName("a\nanswer=ok\r\u{1b}[2J".into()));
    assert_eq!(said.text(), "answer=refused\nreason=bad_name\nwhat=a answer=ok  [2J\n");
    let said = Said::stop(&Stop::Running(vec!["a".into(), "b".into()]));
    assert_eq!(said.text(), "answer=refused\nreason=running\nwhat=a, b\n");
}

#[test]
fn a_place_says_what_setup_shows() {
    let place = Place {
        folder: Path::new("/Spiele/\u{dc}bung \u{96ea}").into(),
        within: true,
        holds: Contents::Empty,
        warnings: vec![Warning::Synced, Warning::Removable],
        free: 7,
    };
    let said = Said::place(&place);
    let first = "answer=ok\nfolder=/Spiele/\u{dc}bung \u{96ea}\nwithin=1\nfree=7\nholds=nothing\n";
    assert_eq!(said.text(), format!("{first}strong=synced\nmild=removable\n"));
    assert!(Said::place(&place).links(true).text().ends_with("\nlinks=on\n"));
    assert!(Said::place(&place).links(false).text().ends_with("\nlinks=off\n"));
    assert!(Said::warned(&place).text().starts_with("answer=refused\nreason=warned\nfolder="));
    let ours =
        Ours { layout: Layout::Flat, install: None, flat_files: true, flat_parts: vec!["tools"], portable: false };
    let place = Place { holds: Contents::Ours(ours), warnings: vec![], ..place };
    assert!(Said::place(&place).text().ends_with("holds=flat\nportable=0\nserver=off\ntools=on\n"));
}
