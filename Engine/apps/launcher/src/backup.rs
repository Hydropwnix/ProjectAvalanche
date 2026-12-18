use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use ssx_assets::app_folder::backup::{self, Backup, Before, Restored, Stopped};

use crate::ui;
use crate::ui::widgets::{self, Kind};

pub const OPTION: &str = "--restore-backup";

pub const HINT: &str = "A backup from before it, if there is one, can be put back under Online, Profile & links.";

#[derive(Default)]
pub struct Page {
    pub list: Option<Vec<Backup>>,
    pub selected: Option<String>,
    pub confirm: Option<Backup>,
    pub error: Option<String>,
}

pub fn at_start(app: &Path, restore: Option<&str>, screenshot: Option<PathBuf>) -> bool {
    loop {
        match backup::before_start(app) {
            Ok(Before::Made(made)) => {
                ssx_core::eprintln!("note: {}", made_line(&made));
                break;
            }
            Ok(Before::SameBuild | Before::NoData) => break,
            Err(stopped) => match ask(Told::NotCopied(stopped), screenshot.clone()) {
                Answer::Again => {}
                Answer::GoOn => {
                    if let Err(e) = backup::without(app) {
                        ssx_core::eprintln!("note: the start without a backup is asked again next time: {e}");
                    }
                    break;
                }
                Answer::Closed => return false,
            },
        }
    }
    let Some(name) = restore else { return true };
    let told = match backup::restore(app, name) {
        Ok(done) => Told::Restored(Box::new(done)),
        Err(why) => Told::NotRestored(why),
    };
    ask(told, screenshot) != Answer::Closed
}

pub fn made_line(made: &Backup) -> String {
    format!(
        "this is another version than the one that last wrote your files ({}): your saves and settings were copied to \
         {}/{} first",
        made.version(),
        backup::BACKUPS_DIR,
        made.name
    )
}

pub fn restart_with(name: &str) -> String {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return format!("the launcher's own path: {e}"),
    };
    let mut again = std::process::Command::new(exe);
    again.args([OPTION, name]);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        format!("the launcher could not be started again: {}", again.exec())
    }
    #[cfg(not(unix))]
    match again.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => format!("the launcher could not be started again: {e}"),
    }
}

enum Told {
    NotCopied(Stopped),
    Restored(Box<Restored>),
    NotRestored(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Again,
    GoOn,
    Closed,
}

// PORT(choice): asked in a window of its own before the launcher's, as the copy into a new folder is: the player's files
// are read by nothing yet. Closing it starts nothing, so no answer is taken for the player. The console had one build.
fn ask(told: Told, screenshot: Option<PathBuf>) -> Answer {
    let answer = Arc::new(Mutex::new(Answer::Closed));
    let out = answer.clone();
    let viewport = egui::ViewportBuilder::default()
        .with_title("Project Avalanche")
        .with_app_id("project-avalanche")
        .with_inner_size([760.0, 360.0]);
    let result = eframe::run_native(
        "Project Avalanche",
        crate::gpu::native_options(viewport),
        Box::new(move |cc| {
            ui::theme::install(&cc.egui_ctx);
            Ok(Box::new(Window { told, answer: out, screenshot, frame: 0 }))
        }),
    );
    if let Err(e) = result {
        ssx_core::eprintln!("error: the backup's window: {e}");
    }
    answer.lock().map(|a| *a).unwrap_or(Answer::Closed)
}

struct Window {
    told: Told,
    answer: Arc<Mutex<Answer>>,
    screenshot: Option<PathBuf>,
    frame: u64,
}

impl Window {
    fn end(&self, ctx: &egui::Context, answer: Answer) {
        if let Ok(mut a) = self.answer.lock() {
            *a = answer;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn not_copied(&self, ui: &mut egui::Ui, stopped: &Stopped) {
        widgets::heading(ui, "Your files are not copied yet");
        widgets::paragraph(
            ui,
            "Another version of Project Avalanche used your files last. Before this one touches them it copies your \
             profiles, your settings and your list of mods to the Backups folder. That did not work:",
        );
        widgets::status(ui, ui::theme::WARN, stopped.why.clone());
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::button(ui, "Try again", Kind::Primary, true).clicked() {
                self.end(ui.ctx(), Answer::Again);
            }
            if stopped.may_go_on && widgets::button(ui, "Go on without a copy", Kind::Plain, true).clicked() {
                self.end(ui.ctx(), Answer::GoOn);
            }
        });
        widgets::note(ui, "Closing this window quits: nothing was changed, and the next start tries again.");
    }

    fn restored(&self, ui: &mut egui::Ui, done: &Restored) {
        widgets::heading(ui, "The older files are back");
        widgets::paragraph(
            ui,
            &format!(
                "Your profiles, your settings and your list of mods are as they were on {} (version {}).",
                done.from.time(),
                done.from.version()
            ),
        );
        if let Some(before) = &done.before {
            widgets::note(ui, &format!("The state they replaced is kept as a backup too: {}.", before.name));
        }
        ui.add_space(8.0);
        if widgets::button(ui, "Continue", Kind::Primary, true).clicked() {
            self.end(ui.ctx(), Answer::GoOn);
        }
    }

    fn not_restored(&self, ui: &mut egui::Ui, why: &str) {
        widgets::heading(ui, "The backup was not put back");
        widgets::status(ui, ui::theme::WARN, why.to_owned());
        ui.add_space(8.0);
        if widgets::button(ui, "Continue", Kind::Primary, true).clicked() {
            self.end(ui.ctx(), Answer::GoOn);
        }
    }
}

impl eframe::App for Window {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        ui::theme::NIGHT.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame += 1;
        let ctx = ui.ctx().clone();
        egui::Frame::NONE.inner_margin(24.0).show(ui, |ui| match &self.told {
            Told::NotCopied(stopped) => self.not_copied(ui, stopped),
            Told::Restored(done) => self.restored(ui, done),
            Told::NotRestored(why) => self.not_restored(ui, why),
        });
        if self.screenshot.is_some() && crate::copy_in::shoot(&ctx, self.frame, self.screenshot.as_deref()) {
            self.screenshot = None;
            self.end(&ctx, Answer::Closed);
        }
    }
}
