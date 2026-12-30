use eframe::egui;
use ssx_assets::app_folder::backup;
use ssx_assets::profiles::{List, MAX_PROFILES, ProfileError, ProfileId};
use ssx_config::port_options::DiscordPresence;

use super::switched;
use crate::app::Launcher;
use crate::profile_list::{Confirm, shown_name};
use crate::ui::settings::table::{Button, Control, Group, Input, Key, Row, Table};
use crate::ui::widgets;

// PORT(choice): the PLAYER sections' words, the approved mockup's app.js `S.PLAYER` (the leads, a profile per row with
// Make active, Rename and Delete, "New profile" with "Create…", the Backups group, "Discord status", "Discord can start the game" and "Game links"
// with their lines), with the launcher's own: Delete asks first, Rename and Create… open the name's field in the row
// (Enter takes it, Esc lets it go), the backups are the ones the launcher made, each with "Put back…". The console had
// no launcher.
const PROFILES_LEAD: &str = "A profile is one player: their saves, ghosts and name in the game and on servers. Also in \
     the menu at the top right.";
const PRIVACY_LEAD: &str = "What the launcher and the game share, and which links they open.";
const NAME_RULE: &str = "1 to 20 characters the game's fonts can draw; Enter takes it, Esc lets it go";

fn name_check(list: Option<&List>, text: &str, except: Option<&ProfileId>) -> Result<String, String> {
    let name = ssx_core::name::player_name(text).map_err(|r| r.to_string())?;
    if let Some(other) = list.and_then(|l| l.named_like(&name, except)).and_then(|e| e.name.as_deref()) {
        return Err(format!("Another profile is named {}", widgets::shown(other)));
    }
    Ok(name)
}

fn name_field(text: &str, hint: &str) -> Control {
    Control::Text {
        text: text.to_owned(),
        hint: hint.to_owned(),
        max: ssx_core::name::MAX_PLAYER_NAME_CHARS * 2,
        mono: false,
        password: false,
    }
}

fn size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

fn read_list(p: &crate::profile_list::ProfilesPage) -> Option<List> {
    p.snapshot.as_ref().and_then(|s| s.list.as_ref().ok()).cloned()
}

impl Launcher {
    pub(super) fn profiles_table(&mut self) -> Table {
        let busy = self.profiles.busy();
        let p = &self.profiles;
        let mut notice = p.message.as_ref().map(|(_, text)| text.clone());
        let rows = match p.snapshot.as_ref().map(|s| &s.list) {
            None => vec![Row::new(Key::ProfilesState, "Profiles", "Reading the profiles\u{2026}", Control::None)],
            Some(Err(e)) => {
                let repairable = matches!(e, ProfileError::List(_) | ProfileError::NoList);
                let why = if repairable {
                    "Nothing was changed. Repair makes a new list from the profile folders (their progress stays; \
                     their names are asked again) and keeps the unreadable file beside it."
                } else {
                    "Nothing was changed. Put right what is said, then read again: a link or another kind of file \
                     where the profiles' own belong is never followed or replaced."
                };
                notice = Some(format!("The profiles cannot be used: {e}"));
                let mut buttons = Vec::new();
                if repairable {
                    buttons.push(Button::new("Repair the list").enabled(!busy));
                }
                buttons.push(Button::new("Read again").enabled(!busy));
                vec![Row::new(Key::ProfilesState, "Profiles", why, Control::Buttons(buttons))]
            }
            Some(Ok(list)) => self.profile_rows(list, busy),
        };
        if busy {
            notice = Some("Changing the profiles\u{2026}".to_owned());
        }
        Table::new(PROFILES_LEAD, vec![Group::new("", rows), Group::new("Backups", self.backup_rows())]).notice(notice)
    }

    fn profile_rows(&self, list: &List, busy: bool) -> Vec<Row> {
        let p = &self.profiles;
        let playing: Vec<ProfileId> = p.snapshot.as_ref().map(|s| s.playing.clone()).unwrap_or_default();
        let mut rows = Vec::new();
        for (i, entry) in list.profiles.iter().enumerate() {
            let key = Key::Profile(u16::try_from(i).unwrap_or(u16::MAX));
            let active = entry.id == list.active;
            let plays = playing.contains(&entry.id);
            let name = shown_name(entry.name.as_deref());
            if let Some((_, text)) = p.rename.as_ref().filter(|(id, _)| *id == entry.id) {
                let line = match name_check(Some(list), text, Some(&entry.id)) {
                    Err(why) if !text.is_empty() => why,
                    _ => NAME_RULE.to_owned(),
                };
                rows.push(Row::new(key, name, line, name_field(text, "a name")));
                continue;
            }
            let line = match (plays, active, entry.name.is_some()) {
                (true, _, _) => "Playing: close the game to rename or delete it",
                (false, true, true) => "Active",
                (false, true, false) => "Active; the game asks for its name",
                (false, false, _) => "",
            };
            let mut buttons = Vec::new();
            if !active {
                buttons.push(Button::new("Make active").enabled(!busy));
            }
            buttons.push(Button::new("Rename").enabled(!plays && !busy));
            buttons.push(Button::new("Delete").enabled(!plays && !busy && list.profiles.len() > 1));
            rows.push(Row::new(key, name, line, Control::Buttons(buttons)));
        }
        let full = list.profiles.len() >= MAX_PROFILES;
        let line = match self.redesign.creating {
            true => match name_check(Some(list), &p.new_name, None) {
                Err(why) if !p.new_name.is_empty() => why,
                _ => NAME_RULE.to_owned(),
            },
            false if full => format!("The list holds {MAX_PROFILES} profiles, the most it can hold"),
            false => format!("Up to {MAX_PROFILES}"),
        };
        let control = match self.redesign.creating && !full {
            true => name_field(&p.new_name, "its name"),
            false => Control::Buttons(vec![Button::new("Create\u{2026}").enabled(!full && !busy)]),
        };
        rows.push(Row::new(Key::NewProfile, "New profile", line, control));
        rows
    }

    fn backup_rows(&mut self) -> Vec<Row> {
        let app = self.app_dir.clone();
        let list = self.backups.list.get_or_insert_with(|| backup::list(&app)).clone();
        if list.is_empty() {
            let line = "None yet: the first is made when another version starts with your files";
            return vec![Row::new(Key::BackUp, "Backups", line, Control::None)];
        }
        let blocker = self.restart_blocker();
        let mut rows: Vec<Row> = list
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let why = match b.reason {
                    backup::Reason::NewBuild => "before another version's first start",
                    backup::Reason::Restore => "before an older backup was put back",
                };
                let line = format!("Version {}, {}; made {why}", b.version(), size(b.bytes()));
                let key = Key::Backup(u16::try_from(i).unwrap_or(u16::MAX));
                Row::new(
                    key,
                    b.time(),
                    line,
                    Control::Buttons(vec![Button::new("Put back\u{2026}").enabled(blocker.is_none())]),
                )
            })
            .collect();
        let mut line = format!(
            "Copies of your profiles, settings and list of mods, made before another version uses them; the newest {} \
             are kept",
            backup::KEPT
        );
        if let Some(why) = blocker {
            line = format!("{line}. {why}");
        }
        if let Some(e) = &self.backups.error {
            line = format!("{line}. {e}");
        }
        rows.insert(0, Row::new(Key::BackUp, "Backups", line, Control::None));
        rows
    }

    pub(super) fn privacy_table(&mut self) -> Table {
        use crate::link_handler;
        let s = &self.settings;
        let discord = Row::new(
            Key::DiscordStatus,
            "Discord status",
            "Shows on Discord that you play and where, and lets others join the Global Event you are in",
            Control::Switch(s.discord_presence == DiscordPresence::On),
        )
        .words("rich presence");
        let links = link_row(
            Key::GameLinks,
            "Game links",
            "Open avalanche:// links from the browser in the game: servers, live events, mods",
            &link_handler::GAME_LINKS,
            &mut self.game_links,
        )
        .words("avalanche link protocol server event");
        let join = link_row(
            Key::DiscordJoin,
            "Discord can start the game",
            "Pressing Join on Discord starts the game when it is not running",
            &link_handler::DISCORD_JOIN,
            &mut self.discord_join,
        )
        .words("discord join invite link protocol");
        Table::new(PRIVACY_LEAD, vec![Group::new("", vec![discord, join, links])])
    }
}

fn link_row(
    key: Key,
    title: &'static str,
    what: &str,
    links: &crate::link_handler::Handler,
    switch: &mut crate::link_handler::LinkSwitch,
) -> Row {
    use crate::link_handler::Status;
    let status = switch.status(links).clone();
    let line = match (&status, &switch.note) {
        (Status::Other(who), _) => format!("{who} opens these links. Switch this on to use Project Avalanche instead"),
        (Status::Copy(at), _) => {
            format!("Another copy of Project Avalanche opens these links: {at}. Switch this on to use this one")
        }
        (Status::Unavailable(why), _) => format!("Not available on this system: {why}"),
        (_, Some(note)) => note.clone(),
        _ => what.to_owned(),
    };
    Row::new(key, title, line, Control::Switch(status == Status::Ours))
        .enabled(!matches!(status, Status::Unavailable(_)))
}

impl Launcher {
    pub(super) fn apply_player(&mut self, ctx: &egui::Context, key: Key, input: &Input) -> bool {
        let app = self.app_dir.clone();
        let list = read_list(&self.profiles);
        match (key, input) {
            (Key::ProfilesState, Input::Press(i)) => {
                let repairable = matches!(
                    self.profiles.snapshot.as_ref().map(|s| &s.list),
                    Some(Err(ProfileError::List(_) | ProfileError::NoList))
                );
                match (repairable, i) {
                    (true, 0) => self.profiles.repair(ctx, &app),
                    _ => self.profiles.refresh(ctx, &app),
                }
            }
            (Key::Profile(i), input) => {
                let Some(entry) = list.as_ref().and_then(|l| l.profiles.get(usize::from(i))).cloned() else {
                    return true;
                };
                let active = list.as_ref().is_some_and(|l| l.active == entry.id);
                match input {
                    Input::Press(b) => match *b {
                        0 if !active => self.profiles.set_active(ctx, &app, entry.id.clone()),
                        b if b == usize::from(!active) => {
                            self.profiles.rename = Some((entry.id.clone(), entry.name.clone().unwrap_or_default()));
                        }
                        _ => {
                            let name = shown_name(entry.name.as_deref());
                            self.profiles.confirm = Some(Confirm::Delete { id: entry.id.clone(), name });
                        }
                    },
                    Input::Text(t) => {
                        if let Some((_, text)) = self.profiles.rename.as_mut() {
                            *text = t.clone();
                        }
                    }
                    Input::Submit => {
                        if let Some((id, text)) = self.profiles.rename.clone()
                            && let Ok(name) = name_check(list.as_ref(), &text, Some(&id))
                        {
                            if Some(&name) != entry.name.as_ref() {
                                self.profiles.rename(ctx, &app, id, text);
                            }
                            self.profiles.rename = None;
                        }
                    }
                    Input::Cancel => self.profiles.rename = None,
                    _ => {}
                }
            }
            (Key::NewProfile, Input::Press(_)) => {
                self.redesign.creating = true;
                self.profiles.new_name.clear();
            }
            (Key::NewProfile, Input::Text(t)) => self.profiles.new_name = t.clone(),
            (Key::NewProfile, Input::Submit) => {
                let typed = self.profiles.new_name.clone();
                let full = list.as_ref().is_some_and(|l| l.profiles.len() >= MAX_PROFILES);
                if name_check(list.as_ref(), &typed, None).is_ok() && !full && !self.profiles.busy() {
                    self.profiles.create(ctx, &app, typed);
                    self.profiles.new_name.clear();
                    self.redesign.creating = false;
                }
            }
            (Key::NewProfile, Input::Cancel) => {
                self.redesign.creating = false;
                self.profiles.new_name.clear();
            }
            (Key::Backup(i), Input::Press(_)) => {
                let chosen = self.backups.list.as_ref().and_then(|l| l.get(usize::from(i))).cloned();
                if self.restart_blocker().is_none() {
                    self.backups.confirm = chosen;
                }
            }
            (Key::DiscordStatus, input) => {
                if let Some(on) = switched(input) {
                    self.settings.discord_presence = if on { DiscordPresence::On } else { DiscordPresence::Off };
                }
            }
            (Key::GameLinks, input) => {
                if let Some(on) = switched(input) {
                    self.settings.game_links = Some(on);
                    self.game_links.set(&crate::link_handler::GAME_LINKS, on);
                }
            }
            (Key::DiscordJoin, input) => {
                if let Some(on) = switched(input) {
                    self.settings.discord_starts = Some(on);
                    self.discord_join.set(&crate::link_handler::DISCORD_JOIN, on);
                }
            }
            (Key::ProfilesState | Key::NewProfile | Key::Backup(_) | Key::BackUp, _) => {}
            _ => return false,
        }
        true
    }
}
