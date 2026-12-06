use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui;
use ssx_assets::app_folder::copy_in::{self, Copied, GameDataChoice, Offer, Progress};
use ssx_assets::app_folder::{AppFolder, Source};

use crate::jobs::Background;
use crate::setup_flow::gb;
use crate::ui;
use crate::ui::widgets::{self, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Copied,
    Empty,
    Closed,
}

pub fn offer_for(folder: &AppFolder) -> Option<Offer> {
    match copy_in::recover(&folder.path) {
        Ok(done) => {
            for note in done.notes {
                ssx_core::eprintln!("note: {note}");
            }
        }
        Err(e) => ssx_core::eprintln!("error: a copy into the app folder cut short: {e}"),
    }
    let system = ssx_assets::app_folder::system_folder(&ssx_assets::app_folder::Inputs {
        env: &|k| std::env::var_os(k),
        program_dir: ssx_assets::app_folder::program_dir(),
        system: ssx_assets::app_folder::System::this(),
    });
    copy_in::offer(folder, system)
}

// PORT(choice): asked in a window of its own before the launcher's (nothing has read or written the new folder then),
// with copy with the game data, copy using it where it is, or an empty folder; closing it quits and asks again at the
// next start, so no answer is taken for the player. The console had one storage device and nothing to move.
pub fn ask(offer: Offer, source: Source, screenshot: Option<PathBuf>) -> Answer {
    let answer = Arc::new(Mutex::new(Answer::Closed));
    let out = answer.clone();
    let viewport = egui::ViewportBuilder::default()
        .with_title("Project Avalanche")
        .with_app_id("project-avalanche")
        .with_inner_size([760.0, 520.0]);
    let result = eframe::run_native(
        "Project Avalanche",
        crate::gpu::native_options(viewport),
        Box::new(move |cc| {
            ui::theme::install(&cc.egui_ctx);
            Ok(Box::new(Window { offer, source, state: State::Asking, answer: out, screenshot, frame: 0 }))
        }),
    );
    if let Err(e) = result {
        ssx_core::eprintln!("error: the copy offer's window: {e}");
    }
    answer.lock().map(|a| *a).unwrap_or(Answer::Closed)
}

enum State {
    Asking,
    Copying { progress: Arc<Mutex<Progress>>, cancel: Arc<AtomicBool>, job: Background<Result<Copied, String>> },
    Done(Result<Copied, String>),
}

struct Window {
    offer: Offer,
    source: Source,
    state: State,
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

    fn start(&mut self, ctx: &egui::Context, game_data: Option<GameDataChoice>) {
        let progress = Arc::new(Mutex::new(Progress::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (offer, p, c, repaint) = (self.offer.clone(), progress.clone(), cancel.clone(), ctx.clone());
        let job = Background::spawn(ctx, move || {
            copy_in::copy(&offer, game_data, &c, &|now| {
                if let Ok(mut p) = p.lock() {
                    *p = now;
                }
                repaint.request_repaint();
            })
        });
        self.state = State::Copying { progress, cancel, job };
    }

    fn asking(&mut self, ui: &mut egui::Ui) {
        let where_ = match self.source {
            Source::Portable => "the portable folder beside the program",
            _ => "RecompLauncher's folder for the game",
        };
        widgets::heading(ui, "Copy your files into the new folder?");
        widgets::paragraph(
            ui,
            &format!(
                "Project Avalanche now keeps its files in {where_}. The folder it used before has your files: copy \
                 them in to go on with them here. The old folder stays as it is; nothing in it is moved or deleted."
            ),
        );
        egui::Grid::new("copy-in-folders").num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
            widgets::field(ui, "New folder");
            widgets::path(ui, &self.offer.to);
            ui.end_row();
            widgets::field(ui, "Old folder");
            widgets::path(ui, &self.offer.from);
            ui.end_row();
            for found in &self.offer.items {
                widgets::field(ui, found.item.name);
                widgets::note(ui, &format!("{}: {}", found.item.what, size(found.bytes)));
                ui.end_row();
            }
            if self.offer.settings {
                widgets::field(ui, copy_in::SETTINGS);
                widgets::note(ui, "your settings, merged into the new folder's");
                ui.end_row();
            }
            if let Some(data) = &self.offer.game_data {
                widgets::field(ui, copy_in::GAME_DATA);
                widgets::note(ui, &format!("the game data: {}", size(data.bytes)));
                ui.end_row();
            }
        });
        ui.add_space(10.0);
        if let Some(why) = self.offer.blocked.clone() {
            widgets::status(ui, ui::theme::WARN, format!("They cannot be copied: {why}."));
            ui.add_space(6.0);
            if widgets::button(ui, "Start with an empty folder", Kind::Primary, true).clicked() {
                self.empty(ui.ctx());
            }
            return;
        }
        let mut copy = None;
        let mut empty = false;
        let data = self.offer.game_data.as_ref().map(|d| d.bytes);
        ui.horizontal_wrapped(|ui| {
            match data {
                Some(bytes) => {
                    let all = format!("Copy, with the game data ({})", gb(bytes));
                    if widgets::button(ui, &all, Kind::Primary, true).clicked() {
                        copy = Some(Some(GameDataChoice::Copy));
                    }
                    if widgets::button(ui, "Copy, game data used where it is", Kind::Plain, true).clicked() {
                        copy = Some(Some(GameDataChoice::UseWhereItIs));
                    }
                }
                None => {
                    if widgets::button(ui, "Copy my files", Kind::Primary, true).clicked() {
                        copy = Some(None);
                    }
                }
            }
            empty = widgets::button(ui, "Start with an empty folder", Kind::Plain, true).clicked();
        });
        widgets::note(ui, "Closing this window quits; the question comes again at the next start.");
        if let Some(choice) = copy {
            self.start(ui.ctx(), choice);
        } else if empty {
            self.empty(ui.ctx());
        }
    }

    fn empty(&self, ctx: &egui::Context) {
        if let Err(e) = ssx_assets::profiles::Store::new(&self.offer.to).open() {
            ssx_core::eprintln!("note: the new folder's profiles: {e}");
        }
        self.end(ctx, Answer::Empty);
    }
}

fn size(bytes: u64) -> String {
    if bytes >= 100_000_000 { gb(bytes) } else { format!("{:.1} MB", bytes as f64 / 1e6) }
}

impl eframe::App for Window {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        ui::theme::NIGHT.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame += 1;
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested())
            && let State::Copying { cancel, .. } = &self.state
        {
            cancel.store(true, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if let State::Copying { job, .. } = &self.state
            && let Some(result) = job.take()
        {
            self.state = State::Done(result);
        }
        let mut next = None;
        if matches!(self.state, State::Asking) {
            egui::Frame::NONE.inner_margin(24.0).show(ui, |ui| self.asking(ui));
        } else {
            egui::Frame::NONE.inner_margin(24.0).show(ui, |ui| self.progress_or_end(ui, &mut next));
        }
        if let Some(state) = next {
            self.state = state;
        }
        if let Some(path) = self.screenshot.clone() {
            self.shoot(&ctx, &path);
        }
    }
}

impl Window {
    fn progress_or_end(&self, ui: &mut egui::Ui, next: &mut Option<State>) {
        match &self.state {
            State::Asking => {}
            State::Copying { progress, cancel, .. } => {
                let p = progress.lock().map(|p| *p).unwrap_or_default();
                widgets::heading(ui, "Copying your files");
                let fraction = if p.total == 0 { 0.0 } else { p.done as f32 / p.total as f32 };
                widgets::progress(ui, fraction);
                widgets::note(ui, &format!("{} of {}", size(p.done), size(p.total)));
                ui.add_space(8.0);
                let stopping = cancel.load(Ordering::Acquire);
                if widgets::button(ui, "Stop", Kind::Plain, !stopping).clicked() {
                    cancel.store(true, Ordering::Release);
                }
            }
            State::Done(Ok(copied)) => {
                widgets::heading(ui, "Your files are in the new folder");
                widgets::paragraph(ui, &format!("Copied: {}.", copied.items.join(", ")));
                for note in &copied.notes {
                    widgets::note(ui, note);
                }
                ui.add_space(8.0);
                if widgets::button(ui, "Continue", Kind::Primary, true).clicked() {
                    self.end(ui.ctx(), Answer::Copied);
                }
            }
            State::Done(Err(why)) => {
                let why = why.clone();
                widgets::heading(ui, "Your files were not copied");
                widgets::status(ui, ui::theme::WARN, why);
                widgets::note(ui, "The new folder is as it was. Try again, or start with an empty folder.");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if widgets::button(ui, "Back", Kind::Primary, true).clicked() {
                        *next = Some(State::Asking);
                    }
                    if widgets::button(ui, "Start with an empty folder", Kind::Plain, true).clicked() {
                        self.empty(ui.ctx());
                    }
                });
            }
        }
    }

    fn shoot(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        if self.frame == 20 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            if let Err(e) = crate::save_png(path, &image) {
                ssx_core::eprintln!("error: saving {}: {e}", path.display());
            }
            self.screenshot = None;
            self.end(ctx, Answer::Closed);
        }
        ctx.request_repaint();
    }
}
