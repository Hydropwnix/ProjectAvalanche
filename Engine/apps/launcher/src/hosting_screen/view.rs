use std::net::Ipv4Addr;

use eframe::egui;

use super::server_part::{self, Get};
use crate::app::Launcher;
use crate::command;
use crate::host::{self, Listen, Shown};
use crate::ui::frame::Frame;
use crate::ui::hosting::{self, Field, Key, Status, View};
use crate::ui::settings::table::{Button, Control, Input};

const LEAD: &str =
    "Run a server on this computer for friends or the public list. Players join from the game's Online menu.";
const PANEL_TEXT: &str = "Saved when you change it; used the next time the server starts.";
const LISTEN_SUB: &str = "Which network the server answers on";
const STOPPED_TEXT: &str = "Not running. Starting it keeps it running until you stop it or close the launcher.";

// PORT(choice): the link for friends is the game's own server link, `avalanche://connect/<address>:<port>` (the address
// of this computer on its network: the first interface that is up, neither loopback nor point to point, with a private
// IPv4 address; read again every 10 s); the mockup's `avalanche://192.168.1.20:27450` lacks the link's `connect/`, which
// the game's link reader requires. The console had no launcher.
const LINK_REREAD_S: u64 = 10;

const NAME_MAX: usize = 40;
const PASSWORD_MAX: usize = 64;
const PORT_MAX_CHARS: usize = 5;

const LOG_TABS: [&str; 3] = ["Server", "Setup", "Check"];
const SHOWN: [Shown; 3] = [Shown::Server, Shown::Setup, Shown::Check];

fn lan_address() -> Option<Ipv4Addr> {
    let all = ssx_net_lan::interfaces().ok()?;
    all.into_iter()
        .filter(|i| i.up && !i.loopback && !i.point_to_point && i.address.is_private())
        .map(|i| i.address)
        .next()
}

impl Launcher {
    pub fn hosting_page(&mut self, ui: &mut egui::Ui, f: &Frame) {
        let ctx = ui.ctx().clone();
        self.poll_host(&ctx);
        self.host_script(&ctx);
        let stale = self.redesign.hosting.lan.is_none_or(|(at, _)| at.elapsed().as_secs() >= LINK_REREAD_S);
        if stale {
            self.redesign.hosting.lan = Some((std::time::Instant::now(), lan_address()));
        }
        let view = self.hosting_view(&ctx, f);
        let mut state = std::mem::take(&mut self.redesign.hosting);
        let asked = hosting::page(ui, f, &view, &mut state);
        self.redesign.hosting = state;
        if let Some((key, input)) = asked.input {
            self.hosting_input(&ctx, key, input);
        }
        match asked.edited {
            Some(true) => {
                self.host_save(true);
            }
            Some(false) => {
                self.host.edited_by_hand = false;
                self.host.note = Some((true, "server.toml kept; the server reads it as you wrote it.".into()));
            }
            None => {}
        }
        if asked.primary {
            self.hosting_primary(&ctx);
        }
        match asked.more {
            Some(0) => {
                if let Some(p) = &mut self.host.server {
                    p.send("status");
                }
                self.host.shown = Shown::Server;
            }
            Some(_) => {
                let server = Listen::join_address(self.settings.host.port);
                let big = self.settings.big_root();
                self.start_game(&ctx, |s, id| command::game_joining(s, &big, id, server));
            }
            None => {}
        }
        if asked.copy {
            ctx.copy_text(view.status.link.clone());
        }
        if let Some(i) = asked.log_tab {
            self.host.shown = SHOWN[i];
        }
    }

    fn hosting_primary(&mut self, ctx: &egui::Context) {
        if self.host.server_running() {
            if let Some(p) = &mut self.host.server {
                p.stop();
            }
        } else if self.host.setup.as_ref().is_some_and(host::Process::running) {
            if let Some(p) = &mut self.host.setup {
                p.kill();
            }
        } else if !command::server_exe().is_file() {
            match Get::of(&self.server_seen(), self.host.server_asked.as_ref()) {
                Get::Paused => self.retry_update(ctx),
                Get::Offer(_) | Get::Failed(_) => self.download_server(ctx),
                _ => {}
            }
        } else if !ssx_assets::subset::is_complete(&self.settings.host.data_dir()) {
            self.host_prepare(ctx);
        } else {
            self.host_start(ctx);
        }
    }
}

impl Launcher {
    fn hosting_view(&self, ctx: &egui::Context, f: &Frame) -> View<'static> {
        let h = &self.settings.host;
        let running = self.host.server_running();
        let busy = self.host.busy();
        let free = !running && !busy;
        let text = |text: &str, max: usize, mono: bool, password: bool, hint: &str| Control::Text {
            text: text.to_owned(),
            hint: hint.to_owned(),
            max,
            mono,
            password,
        };
        let select = |label: &str, sub: &str, shown: String, options: Vec<String>, on: Option<usize>| {
            let room = hosting::select_room(ctx, f, label, sub, &shown);
            let shown = hosting::fit(ctx, &shown, &crate::ui::settings::controls::TEXT, room);
            Control::Select { shown, options, on }
        };
        let mut fields =
            vec![Field::new(Key::Name, "Server name", "", text(&h.name, NAME_MAX, false, false, "")).enabled(free)];
        fields.push(match &self.host.drops {
            Some(Ok(list)) => {
                let titles: Vec<String> = list.ids.iter().map(|d| list.title(d).to_owned()).collect();
                let on = list.ids.iter().position(|d| *d == h.drop);
                let shown = on.map_or_else(|| h.drop.clone(), |i| titles[i].clone());
                let sub = "Where a round starts";
                Field::new(Key::Drop, "Drop", sub, select("Drop", sub, shown, titles, on)).enabled(free)
            }
            Some(Err(e)) => {
                let sub = format!("The drops do not read: {}", ssx_core::text::shown_max(e, 256));
                let control = select("Drop", &sub, h.drop.clone(), Vec::new(), None);
                Field::new(Key::Drop, "Drop", sub, control).warn(true).enabled(false)
            }
            None => {
                let shown = "Set up the game data first".to_owned();
                let sub = "Where a round starts";
                Field::new(Key::Drop, "Drop", sub, select("Drop", sub, shown, Vec::new(), None)).enabled(false)
            }
        });
        fields.extend(self.map_fields(ctx, f, free));
        let players = Control::Stepper { value: i64::from(h.max_players), min: 1, max: 64 };
        fields.push(Field::new(Key::Players, "Players", "1 to 64", players).enabled(free));
        let password = text(&h.password, PASSWORD_MAX, false, true, "none");
        fields.push(Field::new(Key::Password, "Password", "Empty: anyone can join", password).enabled(free));
        let port = self.redesign.hosting.port_typed.clone().unwrap_or_else(|| h.port.to_string());
        fields.push(Field::new(Key::Port, "Port", "", text(&port, PORT_MAX_CHARS, true, false, "")).enabled(free));
        let mut problems: Vec<String> = host::problems(h);
        if self.redesign.hosting.port_typed.is_some() {
            problems.push("The port is a number from 1 to 65534: the server keeps the last one until then.".into());
        }
        if let Some(maps) = &self.host.maps {
            problems.extend(maps.unusable.iter().take(3).map(|why| format!("Cannot host {why}")));
        }
        if self.tu_blocker().is_some() {
            problems.push(crate::tu_words::HOST_NEEDS.into());
        }
        problems.extend(self.settings_file_lines());
        View {
            lead: LEAD,
            edited: self.host.edited_by_hand,
            panel_text: PANEL_TEXT,
            fields,
            advanced: self.advanced_fields(ctx, f, free),
            problems,
            status: self.hosting_status(),
        }
    }

    fn map_fields(&self, ctx: &egui::Context, f: &Frame, free: bool) -> Vec<Field> {
        let h = &self.settings.host;
        let select = |label: &str, sub: &str, shown: String, options: Vec<String>, on: Option<usize>| {
            let room = hosting::select_room(ctx, f, label, sub, &shown);
            let shown = hosting::fit(ctx, &shown, &crate::ui::settings::controls::TEXT, room);
            Control::Select { shown, options, on }
        };
        let Some(maps) = &self.host.maps else {
            let sub = "A map mod instead of the drop";
            let control = select("Map", sub, "Reading the installed maps\u{2026}".into(), Vec::new(), None);
            return vec![Field::new(Key::Map, "Map", sub, control).enabled(false)];
        };
        let title = |m: &host::InstalledMap| format!("{} ({})", ssx_core::text::shown_max(&m.title, 64), m.id);
        let options: Vec<String> = std::iter::once("None".to_owned()).chain(maps.maps.iter().map(title)).collect();
        let at = h.map.as_ref().and_then(|c| maps.maps.iter().position(|m| m.id == c.id));
        let on = match (&h.map, at) {
            (None, _) => Some(0),
            (Some(_), at) => at.map(|i| i + 1),
        };
        let shown = match (&h.map, at) {
            (None, _) => "None".to_owned(),
            (Some(_), Some(i)) => title(&maps.maps[i]),
            (Some(c), None) => c.id.clone(),
        };
        let sub = match (maps.maps.is_empty(), maps.unusable.is_empty()) {
            (true, true) => "A map mod instead of the drop; none is installed",
            (true, false) => "A map mod instead of the drop; none can be hosted",
            (false, _) => "A map mod instead of the drop",
        };
        let mut out = vec![Field::new(Key::Map, "Map", sub, select("Map", sub, shown, options, on)).enabled(free)];
        if let (Some(chosen), Some(i)) = (&h.map, at) {
            let modes = maps.modes_of(&maps.maps[i]);
            let on = modes.iter().position(|(v, _)| *v == chosen.mode);
            let shown = on.map_or_else(|| chosen.mode.clone(), |i| modes[i].1.clone());
            let names = modes.iter().map(|(_, name)| name.clone()).collect();
            let sub = "Those its map.toml offers and the installed gamemodes that take it";
            out.push(Field::new(Key::Mode, "Mode", sub, select("Mode", sub, shown, names, on)).enabled(free));
        }
        out
    }
}

impl Launcher {
    fn advanced_fields(&self, ctx: &egui::Context, f: &Frame, free: bool) -> Vec<Field> {
        let h = &self.settings.host;
        let names: Vec<String> = Listen::ALL.iter().map(|(_, t)| (*t).to_owned()).collect();
        let on = Listen::ALL.iter().position(|(v, _)| *v == h.listen);
        let shown = on.map_or_else(String::new, |i| names[i].clone());
        let room = hosting::select_room(ctx, f, "Listen on", LISTEN_SUB, &shown);
        let shown = hosting::fit(ctx, &shown, &crate::ui::settings::controls::TEXT, room);
        let listen = Control::Select { shown, options: names, on };
        let local = h.listen == Listen::Local;
        let public = match local {
            true => Field::new(
                Key::Public,
                "Public server list",
                "A server for this computer only is not listed",
                Control::Switch(false),
            )
            .warn(true)
            .enabled(false),
            false => Field::new(
                Key::Public,
                "Public server list",
                "Listed on the public server list",
                Control::Switch(h.public),
            )
            .enabled(free),
        };
        let folder = h.folder_in(&self.app_dir).display().to_string();
        let have_server = command::server_exe().is_file();
        let running = self.host.server_running();
        let busy = self.host.busy();
        let folder_buttons = Control::Buttons(vec![
            Button::new("Prepare again").enabled(!running && !busy && have_server),
            Button::new("Check").enabled(!busy && have_server),
        ]);
        let maps = match &self.host.maps {
            Some(m) => format!("{} installed, {} cannot be hosted", m.maps.len(), m.unusable.len()),
            None => "Being read\u{2026}".to_owned(),
        };
        vec![
            Field::new(Key::Listen, "Listen on", LISTEN_SUB, listen).enabled(free),
            Field::new(
                Key::Lan,
                "LAN and server query",
                "Answers the game's LAN tab and the server query",
                Control::Switch(h.lan),
            )
            .enabled(free),
            public,
            Field::new(Key::Mapping, "Map ports on my router", "UPnP, PCP, NAT-PMP", Control::Switch(h.port_mapping))
                .enabled(free),
            Field::new(
                Key::Folder,
                "Server folder",
                ssx_core::text::shown_max(&folder, 512).to_string(),
                folder_buttons,
            ),
            Field::new(Key::Maps, "Installed maps", maps, Control::Buttons(vec![Button::new("Read again")])),
        ]
    }

    fn hosting_status(&self) -> Status {
        let h = &self.settings.host;
        let exe = command::server_exe();
        let have_server = exe.is_file();
        let running = self.host.server_running();
        let setting_up = self.host.setup.as_ref().is_some_and(host::Process::running) || self.host.staging.is_some();
        let checking = self.host.check.as_ref().is_some_and(host::Process::running);
        let lines = self.host.lines();
        let server_lines = if self.host.shown == Shown::Server { lines.clone() } else { self.server_lines() };
        let get = (!have_server).then(|| Get::of(&self.server_seen(), self.host.server_asked.as_ref()));
        let getting = match &get {
            Some(Get::Getting { fraction, received, total }) => {
                Some((("DOWNLOADING", hosting::DOT_BUSY), server_part::getting_line(*received, *total, *fraction)))
            }
            Some(Get::Installing) => Some((
                ("INSTALLING", hosting::DOT_BUSY),
                "Putting the dedicated server beside the launcher\u{2026}".to_owned(),
            )),
            Some(Get::Checking) => {
                Some((("CHECKING", hosting::DOT_BUSY), "Looking up the dedicated server's files\u{2026}".to_owned()))
            }
            Some(Get::Ready(_)) => Some((
                ("READY", hosting::DOT_BUSY),
                "The dedicated server is downloaded and goes in as soon as nothing else needs the launcher's files."
                    .to_owned(),
            )),
            _ => None,
        };
        let (chip, text) = match (getting, &self.host.server, running, setting_up, checking) {
            (Some(shown), ..) => shown,
            (None, Some(p), true, _, _) => {
                let word = if listed(&server_lines) { "LISTED" } else { "RUNNING" };
                let text = format!(
                    "Running on port {} (process {}). It keeps running until you stop it or close the launcher.",
                    h.port, p.pid
                );
                ((word, hosting::DOT_RUNNING), text)
            }
            (None, _, _, true, _) => {
                (("PREPARING", hosting::DOT_BUSY), "Copying the server's rules from your game data\u{2026}".into())
            }
            (None, _, _, _, true) => (("CHECKING", hosting::DOT_BUSY), "Checking the server's folder\u{2026}".into()),
            (None, Some(p), false, _, _) => {
                let ended = p.status().unwrap_or_default();
                (("STOPPED", hosting::DOT_STOPPED), format!("Stopped: {}. {STOPPED_TEXT}", ended.trim_end_matches('.')))
            }
            (None, None, ..) => (("STOPPED", hosting::DOT_STOPPED), STOPPED_TEXT.to_owned()),
        };
        let mut notes = Vec::new();
        if let Some(get) = &get {
            notes.extend(missing_notes(get, &exe));
        }
        if let Some(note) = &self.host.note {
            notes.push(note.clone());
        }
        let prepared = ssx_assets::subset::is_complete(&h.data_dir());
        let can = !self.host.busy();
        let download = get.as_ref().map(|get| download_button(get, can));
        let primary = match (running, self.host.setup.as_ref().is_some_and(host::Process::running), download) {
            (true, ..) => Button::new("Stop server").primary(),
            (false, true, _) => Button::new("Cancel"),
            (false, false, Some(button)) => button,
            (false, false, None) if !prepared => {
                Button::new("Prepare the server").primary().enabled(!self.host.busy() && have_server)
            }
            (false, false, None) => Button::new("Start server").primary().enabled(!self.host.busy() && have_server),
        };
        let more = match running {
            true => {
                let can_join = self.data_state.is_complete() && !self.running();
                vec![Button::new("Show status"), Button::new("Join with the game").enabled(can_join)]
            }
            false => Vec::new(),
        };
        let lan = self.redesign.hosting.lan.and_then(|(_, a)| a);
        let (address, link_note) = match (h.listen, lan) {
            (Listen::Local, _) => {
                (Ipv4Addr::LOCALHOST, "This computer only: friends cannot join (Advanced, Listen on).")
            }
            (_, None) => (Ipv4Addr::LOCALHOST, "No network found: only this computer can join."),
            (_, Some(a)) => {
                (a, "On your network. Over the internet, friends need your public address and the port open.")
            }
        };
        let link = format!("avalanche://connect/{address}:{}", h.port);
        let log_on = SHOWN.iter().position(|s| *s == self.host.shown).unwrap_or(0);
        Status {
            chip,
            text,
            notes,
            primary,
            more,
            link,
            link_note: link_note.to_owned(),
            log_tabs: LOG_TABS,
            log_on,
            log: lines.iter().map(|l| host::compact(l)).collect(),
        }
    }

    fn server_lines(&self) -> Vec<String> {
        let p = self.host.server.as_ref();
        p.and_then(|p| p.lines.lock().ok().map(|l| l.clone())).unwrap_or_default()
    }
}

// PORT(choice): the chip says LISTED while the server's newest line about the public list is its own "listed on the
// master <url>" (avalanche-server, discovery/heartbeat.rs), and RUNNING after "not listed on the master" or "left the
// master"; the approved design names the chip's three states (Stopped / Running / Listed), the server tells nothing
// else of its listing. The console had no launcher.
fn listed(lines: &[String]) -> bool {
    let newest = lines.iter().rev().find(|l| l.contains("listed on the master ") || l.contains("left the master "));
    newest.is_some_and(|l| !l.contains("not listed on the master ") && !l.contains("left the master "))
}

impl Launcher {
    fn hosting_input(&mut self, ctx: &egui::Context, key: Key, input: Input) {
        let ctx_maps = self.host.maps.clone();
        let drops = match &self.host.drops {
            Some(Ok(d)) => d.ids.clone(),
            _ => Vec::new(),
        };
        let h = &mut self.settings.host;
        match (key, input) {
            (Key::Name, Input::Text(t)) => h.name = t,
            (Key::Password, Input::Text(t)) => h.password = t,
            (Key::Port, Input::Text(t)) => {
                let digits: String = t.chars().filter(char::is_ascii_digit).take(PORT_MAX_CHARS).collect();
                match digits.parse::<u16>().ok().filter(|p| (1..=65534).contains(p)) {
                    Some(port) if port.to_string() == digits => {
                        h.port = port;
                        self.redesign.hosting.port_typed = None;
                    }
                    _ => self.redesign.hosting.port_typed = Some(digits),
                }
            }
            (Key::Port, Input::Submit | Input::Cancel) => self.redesign.hosting.port_typed = None,
            (Key::Drop, Input::Pick(i)) => {
                if let Some(d) = drops.get(i) {
                    h.drop = d.clone();
                }
            }
            (Key::Map, Input::Pick(i)) => {
                if let Some(maps) = &ctx_maps {
                    h.map = i.checked_sub(1).and_then(|i| maps.maps.get(i)).map(|m| host::HostMap {
                        id: m.id.clone(),
                        mode: m.modes.first().cloned().unwrap_or_default(),
                    });
                }
            }
            (Key::Mode, Input::Pick(i)) => {
                if let (Some(maps), Some(chosen)) = (&ctx_maps, h.map.as_mut())
                    && let Some(m) = maps.maps.iter().find(|m| m.id == chosen.id)
                    && let Some((value, _)) = maps.modes_of(m).get(i)
                {
                    chosen.mode = value.clone();
                }
            }
            (Key::Players, Input::Step(n)) => h.max_players = u16::try_from(n.clamp(1, 64)).unwrap_or(h.max_players),
            (Key::Listen, Input::Pick(i)) => {
                if let Some((l, _)) = Listen::ALL.get(i) {
                    h.listen = *l;
                }
            }
            (Key::Lan, Input::Switch(on)) => h.lan = on,
            (Key::Public, Input::Switch(on)) => h.public = on,
            (Key::Mapping, Input::Switch(on)) => h.port_mapping = on,
            (Key::Folder, Input::Press(0)) => self.host_prepare(ctx),
            (Key::Folder, Input::Press(_)) => {
                if self.host_save(false) {
                    self.host_run_check(ctx);
                }
            }
            (Key::Maps, Input::Press(_)) => self.host.maps = None,
            _ => {}
        }
    }
}

// PORT(choice): where the dedicated server is missing, Hosting's primary button is Download server (the player's report
// on build 7): it changes the installation's optional parts through the updater as Settings, Updates, Parts does (or
// repairs it when the part is chosen and its file is gone); while that runs the status chip says CHECKING, DOWNLOADING
// (with the bytes and the share done), READY (downloaded, waiting for what blocks every install: the game running…,
// which the note names) or INSTALLING in gold and the button is disabled; a failure is the panel's note, its exact
// reason beneath, with Try again; once the file is there the button is Start server (or Prepare the server) again. Without an updater (RecompLauncher, a launcher built on this PC) the note says why and Start server stays
// disabled. The approved mockup's Hosting has no missing server. The console had no launcher.
pub(super) fn download_button(get: &Get, can: bool) -> Button {
    match get {
        Get::Not(_) => Button::new("Start server").primary().enabled(false),
        Get::Offer(_) | Get::Paused => Button::new("Download server").primary().enabled(can),
        Get::Waiting => Button::new("Download server").primary().enabled(false),
        Get::Checking | Get::Getting { .. } | Get::Installing => {
            Button::new("Downloading server\u{2026}").primary().enabled(false)
        }
        Get::Ready(_) => Button::new("Waiting to install").primary().enabled(false),
        Get::Failed(_) => Button::new("Try again").primary().enabled(can),
    }
}

pub(super) fn missing_notes(get: &Get, exe: &std::path::Path) -> Vec<(bool, String)> {
    let warning = match get {
        Get::Not(why) => format!(
            "The server is missing: {} (it ships next to the launcher). It cannot be downloaded here: {}.",
            exe.display(),
            why.trim_end_matches('.')
        ),
        Get::Waiting | Get::Offer(None) => {
            "The dedicated server isn't installed. Download server adds it beside the launcher.".into()
        }
        Get::Offer(Some(bytes)) => format!(
            "The dedicated server isn't installed: it is an optional part of this version ({} on disk). Download \
             server adds it beside the launcher.",
            crate::updater::words::size(*bytes)
        ),
        Get::Paused => "The server's download is paused. Download server goes on where it stopped.".into(),
        Get::Ready(why) => (*why).to_owned(),
        Get::Failed(told) => {
            let failed = (false, format!("The server could not be downloaded. {}", told.text));
            return std::iter::once(failed).chain(told.detail.clone().map(|d| (true, d))).collect();
        }
        Get::Checking | Get::Getting { .. } | Get::Installing => return Vec::new(),
    };
    vec![(false, warning)]
}
