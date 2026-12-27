use eframe::egui;

use crate::app::Launcher;
use crate::setup_flow::gb;
use crate::ui::play_page::{Intent, Step, sample_steps};
use crate::ui::play_state::{Action, PlayState, View};
use crate::ui::shell::Opt;
use crate::ui::{Page, SettingsTab};

const LOOKING: &str = "Looking at the folder…";

impl Launcher {
    pub fn shown_view(&self) -> View {
        match self.redesign.forced {
            Some(state) => View::sample(state),
            None => self.play_view(),
        }
    }

    pub fn play_steps(&mut self, ctx: &egui::Context) -> [Step; 3] {
        if self.redesign.forced.is_some() {
            return sample_steps();
        }
        self.check_remembered_image(ctx);
        self.judge_data_folder(ctx);
        [self.image_step(), self.folder_step(), self.extract_step()]
    }

    fn image_step(&self) -> Step {
        let busy = self.job.is_some();
        let choose = |text: String, done, button: &str| Step {
            title: "Disc image".into(),
            text,
            done,
            button: button.into(),
            ghost: false,
            intent: (!busy).then_some(Intent::ChooseImage),
        };
        if self.checking.is_some() {
            return choose("Checking the image…".into(), false, "Choose another…");
        }
        match (&self.check, &self.settings.iso) {
            (Some(Ok(c)), iso) => {
                let name = iso.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
                let text = format!(
                    "{}, checked: SSX (2012) for Xbox 360, {} archives and {} movies, {} to read.",
                    name.as_deref().unwrap_or("The image"),
                    c.archives.len(),
                    c.movies.len(),
                    gb(c.archive_bytes() + c.movie_bytes())
                );
                choose(text, true, "Choose another…")
            }
            (Some(Err(e)), _) => choose(e.clone(), false, "Choose another…"),
            (None, _) => {
                choose("The .iso of your own SSX (2012) Xbox 360 disc. It is only read.".into(), false, "Select ISO…")
            }
        }
    }

    fn folder_step(&self) -> Step {
        let busy = self.job.is_some() || self.data_place.busy();
        let folder = self.settings.game_data();
        let step = |text: String, done, button: &str, intent| Step {
            title: "Where the data goes".into(),
            text,
            done,
            button: button.into(),
            ghost: false,
            intent: (!busy).then_some(intent),
        };
        if self.settings.game_data_gone(&self.data_state) {
            let text = format!("Your game data were in {}, and that folder is not there now.", folder.display());
            return step(text, false, "Locate folder…", Intent::LocateFolder);
        }
        if let Some(place) = &self.data_place.warned {
            let why = place.warnings.first().map_or("", |w| crate::folder_words::warning(*w));
            let text = format!("Another folder would be better than {}: {why}", place.folder.display());
            return step(text, false, "Use this folder anyway", Intent::UseFolderAnyway);
        }
        if !crate::data_state::may_set_up(&self.data_state) {
            let text = "A newer version set this folder up: choose another one.".to_owned();
            return step(text, false, "Change folder…", Intent::ChangeFolder);
        }
        let text = match &self.data_place.verdict {
            Some((at, Ok(place))) if *at == folder => {
                let warn = place.warnings.first().map(|w| format!(" {}", crate::folder_words::warning(*w)));
                format!(
                    "{}. About 4.7 GB needed; {} free.{}",
                    folder.display(),
                    gb(place.free),
                    warn.unwrap_or_default()
                )
            }
            Some((at, Err(refusal))) if *at == folder => {
                let text = crate::folder_words::refusal(refusal, ssx_install::place::Kind::GameData);
                return step(text, false, "Change folder…", Intent::ChangeFolder);
            }
            _ => LOOKING.to_owned(),
        };
        step(text, false, "Change folder…", Intent::ChangeFolder)
    }

    fn extract_step(&self) -> Step {
        let text = match (&self.setup_message, self.setup_progress()) {
            (_, Some(p)) => p.line,
            (Some((_, message)), None) => message.clone(),
            (None, None) => {
                "Unpacks the game's archives and movies from the image into the data folder, once. You can \
                             cancel and resume later."
                    .to_owned()
            }
        };
        Step {
            title: "Extract".into(),
            text,
            done: self.data_ready,
            button: "Starts with the button below".into(),
            ghost: true,
            intent: None,
        }
    }

    pub fn setup_ready(&self) -> bool {
        let folder = self.settings.game_data();
        let refused = matches!(&self.data_place.verdict, Some((at, Err(_))) if *at == folder);
        matches!(self.check, Some(Ok(_)))
            && self.job.is_none()
            && !self.running()
            && crate::data_state::may_set_up(&self.data_state)
            && !refused
            && !self.data_place.busy()
            && self.data_place.warned.is_none()
    }
}

impl Launcher {
    pub fn play_intent(&mut self, ctx: &egui::Context, intent: Intent, view: &View) {
        match intent {
            Intent::PlayButton => self.play_button(ctx, view),
            Intent::Gear if view.pause => {
                if let Some(updates) = &mut self.updates {
                    updates.pause();
                }
            }
            Intent::Gear => self.toggle_pop(crate::ui::shell::Pop::Gear),
            Intent::Channel => self.toggle_pop(crate::ui::shell::Pop::Channel),
            Intent::Link(action) => self.play_link(ctx, action),
            Intent::OpenNews(i) => self.open_post(ctx, i),
            Intent::AllNews => {
                let page = self.redesign.news.page.as_deref().unwrap_or(crate::news::feed::NEWS_PAGE);
                ctx.open_url(egui::OpenUrl::new_tab(page));
            }
            Intent::ChooseImage => self.pick_iso(ctx),
            Intent::ChangeFolder => {
                self.data_place.warned = None;
                self.pick_data_dir(ctx);
            }
            Intent::LocateFolder => self.locate_data_dir(ctx),
            Intent::UseFolderAnyway => {
                if let Some(place) = self.data_place.warned.clone() {
                    self.use_data_folder(place.folder);
                }
            }
            Intent::InstallTuFile => self.install_tu_from(ctx, false),
            Intent::InstallTuFolder => self.install_tu_from(ctx, true),
        }
    }

    fn play_button(&mut self, ctx: &egui::Context, view: &View) {
        match view.state {
            PlayState::Setup => {
                if self.setup_ready() {
                    self.start_setup(ctx);
                } else if !matches!(self.check, Some(Ok(_))) && self.checking.is_none() {
                    self.pick_iso(ctx);
                } else if self.data_place.warned.is_none() && !self.data_place.busy() && self.checking.is_none() {
                    self.pick_data_dir(ctx);
                }
            }
            PlayState::Repair if self.setup_ready() => self.start_setup(ctx),
            PlayState::Repair => self.go_to_setup(),
            PlayState::Ready | PlayState::Updated | PlayState::Failed if !self.running() => {
                self.flow.updated_from = None;
                self.play(ctx);
            }
            PlayState::Update => self.begin_update(ctx),
            PlayState::UpdFailed => self.retry_update(ctx),
            PlayState::WaitServer if !self.flow.stopping_server => self.stop_server_for_update(),
            PlayState::TitleUpdate | PlayState::TuFailed => self.download_tu(ctx),
            _ => {}
        }
    }

    fn open_post(&mut self, ctx: &egui::Context, i: usize) {
        let news = &self.redesign.news;
        let post = match i {
            0 if news.is_empty() => self.redesign.notes.as_ref(),
            0 => news.pinned.as_ref(),
            _ => news.recent.get(i - 1),
        };
        let Some(post) = post else { return };
        match &post.link {
            Some(link) if link.own => ctx.open_url(egui::OpenUrl::new_tab(&link.url)),
            Some(link) => self.redesign.ask_link = Some(link.url.clone()),
            None => {
                let page = news.page.as_deref().unwrap_or(crate::news::feed::NEWS_PAGE);
                ctx.open_url(egui::OpenUrl::new_tab(page));
            }
        }
    }

    pub fn release_notes(&self) -> Option<crate::news::Post> {
        let pointer = self.updates.as_ref()?.looked.as_ref()?.installed_pointer()?;
        let label = crate::news::feed::plain(&pointer.label, 60);
        let notes = pointer.notes.as_deref().map(|n| crate::news::feed::plain(n, 160)).unwrap_or_default();
        Some(crate::news::Post {
            kind: "Patch notes".into(),
            title: format!("What's new in {label}"),
            summary: notes,
            date: crate::news::feed::day(pointer.created),
            pinned: false,
            picture: None,
            link: pointer.page.as_ref().map(|page| crate::news::feed::Link { url: page.to_string(), own: true }),
        })
    }

    pub fn link_dialog(&mut self, ctx: &egui::Context) {
        let Some(url) = self.redesign.ask_link.clone() else { return };
        let text =
            format!("This post leads away from the project's website, to:\n{}", ssx_core::text::shown_max(&url, 300));
        let (cancel, go) = (egui::Id::new("link cancel"), egui::Id::new("link go"));
        let buttons = [
            (crate::ui::settings::table::Button::new("Cancel"), cancel),
            (crate::ui::settings::table::Button::new("Open").primary(), go),
        ];
        let out = crate::ui::dialog::show(
            ctx,
            egui::Id::new("link dialog"),
            "Open this address?",
            &text,
            &buttons,
            |_, _| (),
        );
        if out.clicked == Some(1) {
            ctx.open_url(egui::OpenUrl::new_tab(&url));
        }
        if out.clicked.is_some() || out.closed {
            self.redesign.ask_link = None;
        }
    }

    fn play_link(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::CancelSetup => {
                if let Some(job) = &self.job {
                    job.cancel();
                }
            }
            Action::WhatsNew => self.show_update(),
            Action::PlayInstead | Action::Retry if !self.running() => {
                self.flow.updated_from = None;
                self.play(ctx);
            }
            Action::PlayInstead | Action::Retry => {}
            Action::RetryUpdate => self.retry_update(ctx),
            Action::InstallTuFile => self.install_tu_from(ctx, false),
            Action::CancelTuDownload => self.cancel_tu_download(),
            Action::CopyReason => {
                if let Some(crate::update_flow::Phase::Failed { text, detail, .. }) = self.update_phase() {
                    ctx.copy_text(detail.map_or(text.clone(), |detail| format!("{text}\n{detail}")));
                }
            }
            Action::ShowLog | Action::OpenLog => self.go_settings(SettingsTab::Troubleshooting),
            Action::CopyLog => {
                if let Some(viewer) = &self.viewer
                    && let Ok(log) = viewer.log.lock()
                {
                    ctx.copy_text(log.join("\n"));
                }
            }
        }
    }

    pub fn go_settings(&mut self, tab: SettingsTab) {
        self.go(Page::Settings);
        self.settings_tab = tab;
    }

    fn toggle_pop(&mut self, pop: crate::ui::shell::Pop) {
        self.redesign.pop = if self.redesign.pop == Some(pop) { None } else { Some(pop) };
    }
}

// PORT(choice): the approved mockup's channel lines (index.html `#chanpop`): "The tested version. Recommended for
// everyone.", "The next version a week early. Mostly tested; tell us what breaks.", "Today's work. Can break things;
// keeps its own copy of your saves and settings." The console had no launcher.
const CHANNELS: [(&str, &str); 3] = [
    ("Release", "The tested version. Recommended for everyone."),
    ("Release candidate", "The next version a week early. Mostly tested; tell us what breaks."),
    ("Dev", "Today's work. Can break things; keeps its own copy of your saves and settings."),
];

const GEAR: [&str; 4] = ["Open the game folder", "Check and repair game data", "Open the log", "Game settings"];

impl Launcher {
    fn profile_opts(&self) -> (Vec<Opt>, Vec<ssx_assets::profiles::ProfileId>) {
        let mut opts = Vec::new();
        let mut ids = Vec::new();
        if let Some(list) = self.profiles.snapshot.as_ref().and_then(|s| s.list.as_ref().ok()) {
            for entry in &list.profiles {
                let name = crate::profile_list::shown_name(entry.name.as_deref());
                let active = entry.id == list.active;
                let mut opt = Opt::new(name).ticked(active);
                if active {
                    opt = opt.sub("Active. Its saves, ghosts and name in the game and on servers.");
                }
                opts.push(opt);
                ids.push(entry.id.clone());
            }
        }
        opts.push(Opt::new("New profile\u{2026}").plus().sep());
        opts.push(Opt::new("Manage profiles and backups").ticked(false));
        (opts, ids)
    }

    pub fn popovers(&mut self, ui: &egui::Ui, openers: Openers) {
        use crate::ui::shell::{self, Anchor, Pop};
        let ctx = ui.ctx().clone();
        let Some(pop) = self.redesign.pop else { return };
        let (chosen, closed) = match pop {
            Pop::Profile => {
                let Some(at) = openers.profile else { return self.redesign.pop = None };
                let (opts, ids) = self.profile_opts();
                let anchor = Anchor::TopRight(egui::pos2(at.max.x, at.max.y + shell::PROFILE_POP_GAP));
                let (chosen, closed) = shell::popover(ui, "profilepop", anchor, shell::PROFILE_POP_W, &opts, at);
                if let Some(i) = chosen {
                    match ids.get(i) {
                        Some(id) => self.profiles.set_active(&ctx, &self.app_dir.clone(), id.clone()),
                        None => {
                            self.redesign.creating = i == ids.len();
                            self.go_settings(SettingsTab::Profiles);
                        }
                    }
                }
                (chosen, closed)
            }
            Pop::Channel => {
                let Some(at) = openers.channel else { return self.redesign.pop = None };
                let current = self.shown_view().channel;
                let opts: Vec<Opt> =
                    CHANNELS.iter().map(|(name, line)| Opt::new(*name).ticked(*name == current).sub(*line)).collect();
                let anchor = Anchor::BottomLeft(egui::pos2(at.min.x, at.min.y - shell::CHANNEL_POP_GAP));
                let (chosen, closed) = shell::popover(ui, "chanpop", anchor, shell::CHANNEL_POP_W, &opts, at);
                if let Some(i) = chosen.filter(|i| CHANNELS[*i].0 != current) {
                    self.ask_channel(&ctx, i);
                }
                (chosen, closed)
            }
            Pop::Gear => {
                let Some(at) = openers.gear else { return self.redesign.pop = None };
                let opts: Vec<Opt> = GEAR
                    .iter()
                    .enumerate()
                    .map(|(i, t)| if i == 3 { Opt::new(*t).sep() } else { Opt::new(*t) })
                    .collect();
                let anchor =
                    Anchor::BottomLeft(egui::pos2(at.min.x - shell::GEAR_POP_LEFT, at.min.y - shell::GEAR_POP_GAP));
                let (chosen, closed) = shell::popover(ui, "gearpop", anchor, shell::GEAR_POP_W, &opts, at);
                match chosen {
                    Some(0) => open_folder(&ctx, &self.settings.game_data()),
                    Some(1) => self.go_to_setup(),
                    Some(2) => self.go_settings(SettingsTab::Troubleshooting),
                    Some(_) => self.go_settings(SettingsTab::Graphics),
                    None => {}
                }
                (chosen, closed)
            }
        };
        if chosen.is_some() || closed {
            self.redesign.pop = None;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Openers {
    pub profile: Option<egui::Rect>,
    pub channel: Option<egui::Rect>,
    pub gear: Option<egui::Rect>,
}

fn open_folder(ctx: &egui::Context, dir: &std::path::Path) {
    match url::Url::from_directory_path(dir) {
        Ok(url) if dir.is_dir() => ctx.open_url(egui::OpenUrl::new_tab(url.as_str())),
        _ => ssx_core::eprintln!("launcher: {} is not a folder to open", dir.display()),
    }
}
