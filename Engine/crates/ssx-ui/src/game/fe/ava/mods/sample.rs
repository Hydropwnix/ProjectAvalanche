// PORT(choice): the test option `--mod-menu-sample` (the game and fe_run) installs these two menus built in Rust and
// answers their events in the host's place, to prove the view before the scripts' `ui` library hands it a package's;
// the console has no mods.

use super::model::{Item, Kind, Menu, Page, Refusal, Row, Tab, Value};
use super::{Edit, Event};
use crate::game::fe::FrontEnd;

pub const PACKAGES: [&str; 2] = ["sample.settings", "sample.player"];

fn row(id: &str, label: &str, description: &str, kind: Kind) -> Row {
    let (picture, input) = (None, false);
    Row { id: id.into(), label: label.into(), description: description.into(), enabled: true, picture, input, kind }
}

pub fn settings() -> Menu {
    let main = Page {
        id: "main".into(),
        title: "Sample Settings".into(),
        subtitle: "Every kind of row a menu can have".into(),
        rows: vec![
            row("h_play", "Gameplay", "", Kind::Header),
            row("toggle", "Infinite Boost", "A toggle: A, left or right switch it.", Kind::Toggle { on: false }),
            row(
                "choice",
                "Difficulty",
                "A choice: left and right step through its values, round.",
                Kind::Choice { values: vec!["Easy".into(), "Normal".into(), "Hard".into()], index: 1 },
            ),
            row(
                "slider",
                "Menu Size",
                "A slider from 30 to 150 in steps of 10; A types a value.",
                Kind::Slider { min: 30.0, max: 150.0, step: 10.0, value: 100.0, text: Some("100%".into()) },
            ),
            row(
                "number",
                "Credits",
                "A number: A opens the keyboard on its numbers.",
                Kind::Number { min: 0.0, max: 999_999.0, step: 1000.0, decimals: 0, value: 4500.0 },
            ),
            row("h_more", "More", "", Kind::Header),
            row("label", "Version", "A label: no focus.", Kind::Label { value: "1.0.0".into() }),
            row(
                "text",
                "Rider Nickname",
                "A text: A opens the keyboard.",
                Kind::Text { value: "Moby".into(), max_len: 20 },
            ),
            row("sub", "Advanced", "A sub-page: A opens it, B comes back.", Kind::Page { target: "advanced".into() }),
            row("action", "Say Hello", "An action: A runs it.", Kind::Action { confirm: None }),
            row(
                "reset",
                "Reset Everything",
                "An action with a confirmation first.",
                Kind::Action { confirm: Some("Reset every sample value to its default?".into()) },
            ),
            Row {
                enabled: false,
                ..row("disabled", "Locked Option", "A disabled row: shown, not changed.", Kind::Toggle { on: true })
            },
        ],
    };
    let advanced = Page {
        id: "advanced".into(),
        title: "Advanced".into(),
        subtitle: String::new(),
        rows: [
            row(
                "tint",
                "Board Tint",
                "A colour: A opens its wheel and swatches, left and right step through the swatches.",
                Kind::Colour {
                    value: 0x3399FF,
                    swatches: vec![0xFFFFFF, 0x000000, 0xE53935, 0xFB8C00, 0xFDD835, 0x43A047, 0x3399FF, 0x8E24AA],
                    wheel: true,
                },
            ),
            Row {
                input: true,
                ..row(
                    "preview",
                    "Preview",
                    "A canvas of three rows: the package draws in it.",
                    Kind::Canvas { rows: 3 },
                )
            },
        ]
        .into_iter()
        .chain((1..=14).map(|k| {
            row(
                &format!("opt{k}"),
                &format!("Option {k}"),
                "One of many rows: the page scrolls.",
                Kind::Toggle { on: k % 3 == 0 },
            )
        }))
        .collect(),
    };
    Menu {
        package: PACKAGES[0].into(),
        title: "Sample Settings".into(),
        description: "A menu built in Rust for the port's tests.\nVersion 1.0.0".into(),
        pages: vec![main, advanced],
    }
}

pub fn player() -> Menu {
    let tabs = ["All", "Favourites", "Recent"]
        .iter()
        .enumerate()
        .map(|(t, title)| Tab {
            id: title.to_lowercase(),
            title: (*title).into(),
            items: (1..=[1000, 120, 80][t])
                .map(|k| Item {
                    id: format!("s{k:04}"),
                    label: format!("Song {k:04} {}", ["Alpine", "Powder", "Tricky", "Glacier", "Summit"][k % 5]),
                    value: format!("{}:{:02}", 2 + k % 4, (k * 7) % 60),
                    picture: None,
                })
                .collect(),
        })
        .collect();
    let albums = vec![Tab {
        id: "all".into(),
        title: String::new(),
        items: (1..=40)
            .map(|k| Item {
                id: format!("a{k:02}"),
                label: format!("Album {k:02}"),
                value: String::new(),
                picture: None,
            })
            .collect(),
    }];
    let main = Page {
        id: "main".into(),
        title: "Sample Player".into(),
        subtitle: "A list of 1 200 songs under three tabs".into(),
        rows: vec![
            row(
                "songs",
                "Songs",
                "A list: LB / RB its tabs, R3 (F) its search.",
                Kind::List { tabs, search: true, tiles: false },
            ),
            row(
                "albums",
                "Albums",
                "A list of tiles: the D-pad moves on the grid.",
                Kind::List { tabs: albums, search: true, tiles: true },
            ),
            row("volume", "Volume", "", Kind::Slider { min: 0.0, max: 1.0, step: 0.05, value: 0.8, text: None }),
            row("playing", "Now Playing", "", Kind::Label { value: "Nothing".into() }),
        ],
    };
    Menu {
        package: PACKAGES[1].into(),
        title: "Sample Player".into(),
        description: "A list built in Rust for the port's tests.".into(),
        pages: vec![main],
    }
}

pub fn apply(fe: &mut FrontEnd, e: &Event) -> Result<(), Refusal> {
    let Event::Edit { package, row, edit, .. } = e else { return Ok(()) };
    match (package.as_str(), row.as_str(), edit) {
        ("sample.player", "songs", Edit::Pick { tab, item }) => {
            let label = fe.ava.mods.menu(package).and_then(|m| m.row("main", "songs")).and_then(|r| match &r.kind {
                Kind::List { tabs, .. } => {
                    tabs.iter().find(|t| t.id == *tab)?.items.iter().find(|i| i.id == *item).map(|i| i.label.clone())
                }
                _ => None,
            });
            let Some(label) = label else { return Ok(()) };
            super::set_value(fe, package, "main", "playing", Value::Text(label))
        }
        ("sample.settings", "slider", Edit::Slider(v)) => {
            super::set_value(fe, package, "main", "slider", Value::SliderText(Some(format!("{v:.0}%"))))
        }
        ("sample.settings", "reset", Edit::Action) => {
            let mut menus = fe.ava.mods.menus.clone();
            for m in menus.iter_mut().filter(|m| m.package == *package) {
                *m = settings();
            }
            super::set_menus(fe, menus).into_iter().next().map_or(Ok(()), Err)
        }
        _ => Ok(()),
    }
}
