use crate::app::Launcher;

pub const INTRO: &str = "The launcher asks GitHub for the project's latest release when it starts. An update is \
     downloaded from the project's own releases, checked against the SHA-256 GitHub publishes, and unpacked beside this \
     launcher; settings, saves and game data stay where they are.";

pub const RL_INTRO: &str = "RecompLauncher installed Project Avalanche and installs its updates. The launcher still \
     asks GitHub for the project's latest release when it starts and says when a newer one is out, so you can update it \
     in RecompLauncher: players and servers need the same version. It never downloads or installs one itself.";

pub fn updates_intro() -> &'static str {
    if crate::update::managed_by_recomplauncher() { RL_INTRO } else { INTRO }
}

impl Launcher {
    pub(crate) fn restart_blocker(&self) -> Option<&'static str> {
        install_blocker(Busy {
            started: self.running(),
            server: self.host.server_running() || self.host.busy(),
            setup: self.job.is_some(),
            install: self.mods.install.is_some(),
        })
    }

    pub fn mods_line(&self) -> Option<(String, bool)> {
        let r = self.mods.snapshot.as_ref()?.report.as_ref()?;
        let problems = !r.skipped.is_empty() || !r.registry.conflicts.is_empty() || r.list_error.is_some();
        let more = if problems { " See Content: What the game will load." } else { "" };
        Some((format!("{}{more}", crate::content_screen::load_summary(r)), problems))
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Busy {
    started: bool,
    server: bool,
    setup: bool,
    install: bool,
}

fn install_blocker(busy: Busy) -> Option<&'static str> {
    if busy.started {
        Some("Close the game or tool the launcher started first.")
    } else if busy.server {
        Some("Stop the server first (Hosting).")
    } else if busy.setup {
        Some("Wait for the game data's setup to end: closing the launcher would stop it.")
    } else if busy.install {
        Some("Wait for the mod install to end: closing the launcher would cut it short.")
    } else {
        None
    }
}

pub fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\u{2026}", &text[..end])
}

#[derive(Debug, PartialEq, Eq)]
pub enum Lack {
    Needed(String),
    Tools(String),
}

pub fn lack(missing: &[&str]) -> Option<Lack> {
    if missing.is_empty() {
        return None;
    }
    match tools_line(missing) {
        Some(line) if missing.iter().all(|n| crate::update::install::is_tool(n)) => {
            Some(Lack::Tools(format!("{line} Repair the installation to add {}.", them(missing))))
        }
        _ => Some(Lack::Needed(missing_status(missing))),
    }
}

pub fn lack_line(missing: &[&str]) -> Option<String> {
    lack(missing).map(|lack| match lack {
        Lack::Needed(text) | Lack::Tools(text) => text,
    })
}

pub fn tools_hint(missing: &[&str]) -> Option<String> {
    let line = tools_line(missing)?;
    let tools: Vec<&str> = missing.iter().copied().filter(|n| crate::update::install::is_tool(n)).collect();
    Some(format!("{line} Settings, Updates: Repair the installation adds {}.", them(&tools)))
}

fn them(files: &[&str]) -> &'static str {
    if files.len() == 1 { "it" } else { "them" }
}

pub fn tools_line(missing: &[&str]) -> Option<String> {
    use crate::update::install::TOOLS;
    let tools: Vec<&str> = missing.iter().copied().filter(|n| TOOLS.contains(n)).collect();
    let programs = TOOLS.iter().filter(|t| !t.ends_with(".txt"));
    match tools.as_slice() {
        [] => None,
        _ if programs.clone().all(|p| tools.contains(p)) => {
            Some("The mod tools aren't installed (an update from 0.4.2 or earlier leaves them out).".to_owned())
        }
        some => Some(format!("The mod tools lack {}.", some.join(", "))),
    }
}

pub fn missing_status(missing: &[&str]) -> String {
    use crate::update::install::{TOOLS, decoder_name, folder_of};
    let mut text = format!("This installation lacks {} of its files: {}.", missing.len(), missing.join(", "));
    let decoder = missing.contains(&decoder_name());
    let tools = missing.iter().any(|n| TOOLS.contains(n));
    let tool_programs = missing.iter().any(|n| TOOLS.contains(n) && !n.ends_with(".txt"));
    if decoder || missing.iter().any(|n| folder_of(n).is_some()) {
        text.push_str(" Launcher 0.2.0 did not know the movie decoder and the fonts when it updated.");
    }
    if tools {
        text.push_str(" Launcher 0.4.2 and earlier did not know the mod tools when they updated.");
    }
    if decoder {
        text.push_str(" Without the movie decoder a mod's movies do not play.");
    }
    if tool_programs {
        text.push_str(" Without the mod tools' programs, ssx-assets and its checks do not run from this folder.");
    }
    text
}

pub fn repair_line(missing: &[&str]) -> Option<String> {
    let needed: Vec<&str> = missing.iter().copied().filter(|n| !crate::update::install::is_tool(n)).collect();
    let (first, rest) = needed.split_first()?;
    Some(match rest.len() {
        0 => format!("This installation lacks {first}: repair it in Settings, Updates."),
        1 => format!("This installation lacks {first} and 1 more file: repair it in Settings, Updates."),
        more => format!("This installation lacks {first} and {more} more files: repair it in Settings, Updates."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_restart_waits_for_what_the_launcher_runs() {
        assert_eq!(install_blocker(Busy::default()), None);
        let each = [
            Busy { started: true, ..Busy::default() },
            Busy { server: true, ..Busy::default() },
            Busy { setup: true, ..Busy::default() },
            Busy { install: true, ..Busy::default() },
        ];
        let reasons: Vec<_> = each.iter().map(|b| install_blocker(*b).expect("blocked")).collect();
        for (i, r) in reasons.iter().enumerate() {
            assert!(reasons[i + 1..].iter().all(|other| other != r), "one reason per cause: {r}");
        }
        let all = Busy { started: true, server: true, setup: true, install: true };
        assert_eq!(install_blocker(all), Some(reasons[0]));
    }

    #[test]
    fn the_mod_tools_alone_are_offered_calmly() {
        use crate::update::install::{TOOLS, decoder_name, game_name};
        assert_eq!(lack(&[]), None);
        assert_eq!(lack(&[game_name()]), Some(Lack::Needed(missing_status(&[game_name()]))));
        let mixed = [TOOLS[0], decoder_name()];
        assert_eq!(lack(&mixed), Some(Lack::Needed(missing_status(&mixed))));
        assert_eq!(
            lack(&TOOLS),
            Some(Lack::Tools(
                "The mod tools aren't installed (an update from 0.4.2 or earlier leaves them out). Repair the \
                 installation to add them."
                    .into()
            ))
        );
        assert_eq!(
            lack(&TOOLS[..4]),
            Some(Lack::Tools(
                "The mod tools aren't installed (an update from 0.4.2 or earlier leaves them out). Repair the \
                 installation to add them."
                    .into()
            ))
        );
        assert_eq!(
            lack(&TOOLS[2..3]),
            Some(Lack::Tools(format!("The mod tools lack {}. Repair the installation to add it.", TOOLS[2])))
        );
        assert_eq!(
            lack(&TOOLS[4..]),
            Some(Lack::Tools(format!("The mod tools lack {}. Repair the installation to add it.", TOOLS[4])))
        );
        assert_eq!(tools_line(&[game_name()]), None);
        assert_eq!(tools_hint(&[game_name()]), None);
        assert_eq!(
            tools_hint(&[game_name(), TOOLS[0], TOOLS[1], TOOLS[2], TOOLS[3]]),
            Some(
                "The mod tools aren't installed (an update from 0.4.2 or earlier leaves them out). Settings, \
                 Updates: Repair the installation adds them."
                    .into()
            )
        );
    }

    #[test]
    fn the_missing_files_are_told_with_the_updater_that_skipped_them() {
        use crate::update::install::{TOOLS, decoder_name, game_name};
        let tools = missing_status(&TOOLS);
        assert!(
            tools.starts_with(&format!("This installation lacks 5 of its files: {}.", TOOLS.join(", "))),
            "{tools}"
        );
        assert!(tools.contains("Launcher 0.4.2 and earlier did not know the mod tools"), "{tools}");
        assert!(tools.contains("ssx-assets and its checks do not run from this folder"), "{tools}");
        let notices = missing_status(&TOOLS[4..]);
        assert!(notices.contains("0.4.2") && !notices.contains("do not run"), "{notices}");
        assert!(!tools.contains("0.2.0") && !tools.contains("movie decoder"), "{tools}");
        let old = missing_status(&[decoder_name(), "fonts/NotoSans-Regular.ttf"]);
        assert!(old.contains("Launcher 0.2.0 did not know the movie decoder and the fonts"), "{old}");
        assert!(old.contains("Without the movie decoder a mod's movies do not play."), "{old}");
        assert!(!old.contains("0.4.2") && !old.contains("mod tools"), "{old}");
        let fonts = missing_status(&["fonts/NotoSans-Regular.ttf"]);
        assert!(fonts.contains("0.2.0") && !fonts.contains("Without the movie decoder"), "{fonts}");
        assert_eq!(missing_status(&[game_name()]), format!("This installation lacks 1 of its files: {}.", game_name()));
    }

    #[test]
    fn only_a_missing_program_turns_the_hero_to_a_repair() {
        use crate::update::install::{TOOLS, decoder_name, game_name};
        assert_eq!(
            repair_line(&[game_name()]),
            Some(format!("This installation lacks {}: repair it in Settings, Updates.", game_name()))
        );
        let mixed = [TOOLS[0], decoder_name(), TOOLS[4], game_name()];
        assert_eq!(
            repair_line(&mixed),
            Some(format!(
                "This installation lacks {} and 1 more file: repair it in Settings, Updates.",
                decoder_name()
            ))
        );
        assert_eq!(repair_line(&TOOLS), None);
        assert_eq!(repair_line(&TOOLS[1..3]), None);
        assert_eq!(repair_line(&TOOLS[4..]), None);
        assert_eq!(repair_line(&[]), None);
    }
}
