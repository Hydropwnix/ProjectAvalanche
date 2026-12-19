use eframe::egui::{self, RichText, Ui};

use crate::app::Launcher;
use crate::ui::footer;
use crate::ui::theme::{self, Face, size};
use crate::ui::widgets::{self, Kind};
use crate::update::Update;

pub const INTRO: &str = "The launcher asks GitHub for the project's latest release when it starts. An update is \
     downloaded from the project's own releases, checked against the SHA-256 GitHub publishes, and unpacked beside this \
     launcher; settings, saves and game data stay where they are.";

pub const RL_INTRO: &str = "RecompLauncher installed Project Avalanche and installs its updates. The launcher still \
     asks GitHub for the project's latest release when it starts and says when a newer one is out, so you can update it \
     in RecompLauncher: players and servers need the same version. It never downloads or installs one itself.";

pub fn intro() -> &'static str {
    if crate::update::managed_by_recomplauncher() { RL_INTRO } else { INTRO }
}

impl Launcher {
    pub fn update_section(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Project Avalanche").font(Face::Title.id(size::TITLE)).color(theme::TEXT));
            ui.label(RichText::new(footer::version()).color(theme::TEXT_DIM));
        });
        ui.add_space(8.0);
        self.setup_offer_rows(ui);
        self.install_offer_rows(ui);
        let mut repair = false;
        if let Some(lack) = lack(&self.program_missing) {
            match lack {
                Lack::Needed(text) => widgets::status(ui, theme::ERROR, text),
                Lack::Tools(text) => widgets::note(ui, &text),
            }
            let can = matches!(self.update, Update::Idle | Update::UpToDate | Update::Failed(_));
            if matches!(&self.update, Update::Available(r) if r.reinstall.is_empty()) {
                widgets::note(ui, "The update below puts them back too.");
            } else if can && widgets::button(ui, "Repair the installation", Kind::Primary, true).clicked() {
                repair = true;
            }
            ui.add_space(8.0);
        }
        let mut check = false;
        let mut download = false;
        let mut apply = false;
        let mut discard = false;
        let mut open = None;
        let blocker = self.restart_blocker();
        match &self.update {
            Update::Idle => {
                widgets::status(ui, theme::TEXT_DIM, "Automatic checks are off.");
                if widgets::button(ui, "Check for updates", Kind::Primary, true).clicked() {
                    check = true;
                }
            }
            Update::Checking(_) => {
                widgets::status(ui, theme::CYAN_SOFT, "Asking GitHub for the latest release…");
            }
            Update::UpToDate => {
                widgets::status(
                    ui,
                    theme::GOOD,
                    format!("This is the latest version (v{}).", ssx_core::build::shown()),
                );
                if widgets::button(ui, "Check again", Kind::Plain, true).clicked() {
                    check = true;
                }
            }
            Update::Failed(e) => {
                widgets::status(ui, theme::ERROR, e.clone());
                if widgets::button(ui, "Try again", Kind::Primary, true).clicked() {
                    check = true;
                }
            }
            Update::Available(release) if !release.reinstall.is_empty() => {
                widgets::status(
                    ui,
                    theme::CYAN,
                    format!(
                        "The release of v{} holds the missing files: it is downloaded again, checked against its \
                         SHA-256 and installed as an update is.",
                        release.version
                    ),
                );
                ui.add_space(8.0);
                if widgets::button(ui, "Download and repair", Kind::Primary, true).clicked() {
                    download = true;
                }
            }
            Update::Available(release) if crate::update::managed_by_recomplauncher() => {
                widgets::status(
                    ui,
                    theme::CYAN,
                    format!(
                        "v{} is out (this is v{}): update it in RecompLauncher, on Project Avalanche's page.",
                        release.version,
                        ssx_core::build::shown()
                    ),
                );
                if !release.page.is_empty() && widgets::button(ui, "Release page", Kind::Plain, true).clicked() {
                    open = Some(release.page.clone());
                }
            }
            Update::Available(release) => {
                widgets::status(
                    ui,
                    theme::CYAN,
                    format!("Version v{} is available (this is v{}).", release.version, ssx_core::build::shown()),
                );
                if !release.title.is_empty() && release.title != release.tag {
                    widgets::note(ui, &release.title);
                }
                if !release.notes.is_empty() {
                    ui.add_space(4.0);
                    widgets::heading(ui, "What changed");
                    let notes = truncate(&release.notes, 4000);
                    ui.label(RichText::new(notes).color(theme::TEXT_SOFT));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if widgets::button(ui, "Download and install", Kind::Primary, true).clicked() {
                        download = true;
                    }
                    if !release.page.is_empty() && widgets::button(ui, "Release page", Kind::Plain, true).clicked() {
                        open = Some(release.page.clone());
                    }
                });
            }
            Update::Downloading { release, progress, .. } => {
                let p = progress.lock().map(|p| p.clone()).unwrap_or_default();
                widgets::status(ui, theme::CYAN_SOFT, format!("Downloading v{}…", release.version));
                widgets::progress(ui, p.fraction);
                widgets::note(ui, &p.detail);
            }
            Update::Ready(staged) => {
                widgets::status(ui, theme::GOOD, format!("v{} is downloaded and verified.", staged.release.version));
                widgets::paragraph(
                    ui,
                    "Restart the launcher to finish the update. It closes, the new files are put in place and it \
                     starts again.",
                );
                if let Some(why) = blocker {
                    widgets::status(ui, theme::WARN, why);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if widgets::button(ui, "Restart and install", Kind::Primary, blocker.is_none()).clicked() {
                        apply = true;
                    }
                    if widgets::button(ui, "Cancel", Kind::Plain, true).clicked() {
                        discard = true;
                    }
                });
            }
        }
        if check {
            self.update = Update::start_check(ui.ctx());
        }
        if repair {
            let missing = self.program_missing.iter().map(|n| n.to_string()).collect();
            self.update = Update::start_repair(ui.ctx(), missing);
        }
        if download && let Err(e) = self.update.download(ui.ctx()) {
            self.update = Update::Failed(e);
        }
        if apply && blocker.is_none() {
            self.settings_save.flush(&mut self.settings, &mut self.saved);
            if let Err(e) = self.update.apply() {
                self.update = Update::Failed(e);
            }
        }
        if discard {
            self.update.discard();
        }
        if let Some(url) = open {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
}

impl Launcher {
    pub(super) fn restart_blocker(&self) -> Option<&'static str> {
        install_blocker(Busy {
            started: self.running(),
            server: self.host.server_running() || self.host.busy(),
            setup: self.job.is_some(),
            install: self.mods.install.is_some(),
        })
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
        Some("Stop the server first (Online, Host).")
    } else if busy.setup {
        Some("Wait for the game data's setup to end: closing the launcher would stop it.")
    } else if busy.install {
        Some("Wait for the mod install to end: closing the launcher would cut it short.")
    } else {
        None
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

#[derive(Debug, PartialEq, Eq)]
enum Lack {
    Needed(String),
    Tools(String),
}

fn lack(missing: &[&str]) -> Option<Lack> {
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

pub(crate) fn tools_hint(missing: &[&str]) -> Option<String> {
    let line = tools_line(missing)?;
    let tools: Vec<&str> = missing.iter().copied().filter(|n| crate::update::install::is_tool(n)).collect();
    Some(format!("{line} Extras, Updates: Repair the installation adds {}.", them(&tools)))
}

fn them(files: &[&str]) -> &'static str {
    if files.len() == 1 { "it" } else { "them" }
}

pub(crate) fn tools_line(missing: &[&str]) -> Option<String> {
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

fn missing_status(missing: &[&str]) -> String {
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
                "The mod tools aren't installed (an update from 0.4.2 or earlier leaves them out). Extras, Updates: \
                 Repair the installation adds them."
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
}
