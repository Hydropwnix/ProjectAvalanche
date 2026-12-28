pub mod server_part;
mod view;

use eframe::egui;

use crate::app::Launcher;
use crate::host::{self, Process, Shown, Written};

impl Launcher {
    pub fn host_script(&mut self, ctx: &egui::Context) {
        if self.host.script.is_empty() && self.host.scripted.is_none() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        if !self.host.scripted_done() || self.frame < 20 {
            return;
        }
        self.host.scripted = None;
        let Some(action) = self.host.script.pop_front() else { return };
        match action {
            host::Action::Prepare => self.host_prepare(ctx),
            host::Action::Start => self.host_start(ctx),
            host::Action::Status => {
                if let Some(p) = &mut self.host.server {
                    p.send("status");
                }
                self.host.shown = Shown::Server;
            }
            host::Action::Stop => {
                if let Some(p) = &mut self.host.server {
                    p.stop();
                }
                self.host.shown = Shown::Server;
            }
        }
        self.host.scripted = Some((action, std::time::Instant::now()));
    }

    pub fn poll_host(&mut self, ctx: &egui::Context) {
        let h = &mut self.host;
        if let Some(job) = &h.loading_drops
            && let Some(drops) = job.take()
        {
            h.drops = Some(drops);
            h.loading_drops = None;
        }
        if h.drops.is_none() && h.loading_drops.is_none() && self.data_ready {
            let big = self.settings.big_root();
            h.loading_drops = Some(crate::jobs::Background::spawn(ctx, move || host::drops(&big)));
        }
        if let Some(job) = &h.loading_maps
            && let Some(maps) = job.take()
        {
            h.maps = Some(maps);
            h.loading_maps = None;
        }
        if h.maps.is_none() && h.loading_maps.is_none() {
            let app_dir = crate::settings::app_dir();
            h.loading_maps = Some(crate::jobs::Background::spawn(ctx, move || host::installed_maps(&app_dir)));
        }
        if let Some(job) = &h.staging
            && let Some(staged) = job.take()
        {
            h.staging = None;
            match staged {
                Ok(_) => self.host_setup(ctx),
                Err(e) => self.host.note = Some((false, format!("the map's packages were not copied: {e}"))),
            }
        }
    }

    fn host_map(&self) -> Result<Option<host::HostedMap>, String> {
        let Some(m) = &self.settings.host.map else { return Ok(None) };
        let Some(maps) = &self.host.maps else { return Err("the installed maps are still being read".into()) };
        maps.hosted(m).map(Some)
    }
    fn host_save(&mut self, replace: bool) -> bool {
        let mut problems = host::problems(&self.settings.host);
        if self.tu_blocker().is_some() {
            problems.push(crate::tu_words::HOST_NEEDS.into());
        }
        if !problems.is_empty() {
            self.host.note = Some((false, problems.join("; ")));
            return false;
        }
        let map = match self.host_map() {
            Ok(m) => m,
            Err(e) => {
                self.host.note = Some((false, e));
                return false;
            }
        };
        let h = &self.settings.host;
        let tu = host::title_update_folder(&crate::settings::app_dir());
        let text = match host::config_text(h, map.as_ref(), tu.as_deref()) {
            Ok(t) => t,
            Err(e) => {
                self.host.note = Some((false, e));
                return false;
            }
        };
        match host::write_config(&h.config_path(), &text, h.written, replace) {
            Ok(Written::Yes(hash)) => {
                self.settings.host.written = Some(hash);
                self.host.edited_by_hand = false;
                self.save_settings_now();
                true
            }
            Ok(Written::EditedByHand) => {
                self.host.edited_by_hand = true;
                true
            }
            Err(e) => {
                self.host.note = Some((false, e));
                false
            }
        }
    }

    fn host_prepare(&mut self, ctx: &egui::Context) {
        if !self.host_save(false) {
            return;
        }
        match self.host_map() {
            Ok(Some(map)) => {
                let (h, app_dir) = (self.settings.host.clone(), crate::settings::app_dir());
                self.host.staging =
                    Some(crate::jobs::Background::spawn(ctx, move || host::stage_map(&h, &map, &app_dir)));
                self.host.shown = Shown::Setup;
            }
            Ok(None) => self.host_setup(ctx),
            Err(e) => self.host.note = Some((false, e)),
        }
    }

    fn host_setup(&mut self, ctx: &egui::Context) {
        let map = match self.host_map() {
            Ok(m) => m,
            Err(e) => {
                self.host.note = Some((false, e));
                return;
            }
        };
        let h = &self.settings.host;
        let map = map.as_ref().map(|m| &m.map);
        let inv = if self.data_state.is_complete() {
            host::setup_from_extraction(h, &self.settings.game_data(), map)
        } else if let Some(iso) = self.settings.iso.clone().filter(|p| p.is_file()) {
            host::setup_from_image(h, &iso, map)
        } else {
            self.host.note = Some((
                false,
                "Set up or repair the game data first (Settings, Game data), or select the disc image there: the \
                 server's rules come from it."
                    .into(),
            ));
            return;
        };
        let log = h.folder().join("launcher-setup.log");
        self.host.setup = spawn(ctx, &inv, &log, false, &mut self.host.note);
        self.host.shown = Shown::Setup;
    }

    fn host_run_check(&mut self, ctx: &egui::Context) {
        let h = &self.settings.host;
        let log = h.folder().join("launcher-check.log");
        self.host.check = spawn(ctx, &host::check(h), &log, false, &mut self.host.note);
        self.host.shown = Shown::Check;
    }

    fn host_start(&mut self, ctx: &egui::Context) {
        if !self.host_save(false) {
            return;
        }
        if !ssx_assets::subset::is_complete(&self.settings.host.data_dir()) {
            let text = "Prepare the folder first: the server's rules are taken from your game data there.";
            self.host.note = Some((false, text.into()));
            return;
        }
        if let Ok(Some(map)) = self.host_map() {
            let dir = host::resources_dir(&self.settings.host);
            if let Some((_, missing)) = map.packages().iter().find(|(_, name)| !dir.join(name).is_dir()) {
                let text = format!("Prepare the folder first: the map's package {missing} is copied there.");
                self.host.note = Some((false, text));
                return;
            }
        }
        let h = &self.settings.host;
        let log = h.folder().join("launcher-server.log");
        self.host.server = spawn(ctx, &host::run(h), &log, true, &mut self.host.note);
        self.host.shown = Shown::Server;
    }
}

fn spawn(
    ctx: &egui::Context,
    inv: &crate::command::Invocation,
    log: &std::path::Path,
    console: bool,
    note: &mut Option<(bool, String)>,
) -> Option<Process> {
    if crate::updater::start::half_done() {
        *note = Some((false, "Not started: an update is being put in place. Start the launcher again.".into()));
        return None;
    }
    match Process::spawn(ctx, inv, log, console) {
        Ok(p) => {
            *note = None;
            Some(p)
        }
        Err(e) => {
            *note = Some((false, format!("could not start {}: {e}", inv.program.display())));
            None
        }
    }
}
