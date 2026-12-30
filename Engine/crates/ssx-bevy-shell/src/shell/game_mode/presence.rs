//! Discord Rich Presence in the game (port feature, round drp1): with `--discord-presence on` (the launcher's switch)
//! the presence's thread (`ssx_discord::Client`) starts with the game; once per frame the shell, the front end, the
//! level and the network session are read into a small `Doing` (`ssx_ui::game::presence`), and only when it changes
//! are its lines made and handed to the thread, which never blocks the frame. Off, nothing here runs and no socket is
//! opened. The console had no Discord.
// Docs/architecture/discord.md §6

use std::time::{SystemTime, UNIX_EPOCH};

use bevy::prelude::*;
use ssx_config::port_options::DiscordPresence;
use ssx_discord::join::{Join, Privacy};
use ssx_discord::{Activity, ActivityType, AssetKey, Button, Client, Config, Image, Text, Timing};
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ridernet::event_share::Party;
use ssx_ui::game::presence::{self as words, Doing, Lines, Menu, Part, Ride, RideNames, Round, Timer};

use super::{GameUiRes, Shell, Stage};
use crate::shell::game_level::LevelGame;
use crate::shell::live::LiveSession;

// PORT(choice): the presence names the Discord application "Project Avalanche" by its id, shows its art asset `logo`
// (the project's own logo, `Engine/assets/branding/project-avalanche-logo-1024.png`, uploaded in the Developer
// Portal) and two buttons, the releases and the community server (the user's decisions, 2026-11-15). The console had
// no Discord.
/// The Discord application's id.
pub const APPLICATION_ID: &str = "1571572936433995906";
/// The large image's art asset key.
pub const LARGE_IMAGE: &str = "logo";
/// The large image's hover text.
pub fn large_text() -> String {
    format!("Project Avalanche {}", ssx_core::build::shown())
}
/// The buttons under the presence: label and link.
pub const BUTTONS: [(&str, &str); 2] = [
    ("Get Project Avalanche", "https://github.com/MnkyArts/ProjectAvalanche/releases"),
    ("Join the Discord", "https://discord.com/invite/XrFGQEfwdJ"),
];

/// The presence's thread and what it was last told.
#[derive(Resource)]
struct Presence {
    client: Client,
    doing: Option<Doing>,
    party: Option<Party>,
    /// When the game started (Unix seconds; none when the clock is before 1970).
    game_start: Option<u64>,
    /// The run whose timer shows (its launch and restart count) and its start.
    run: Option<((u32, u32), Option<u64>)>,
}

/// The presence's client for the player's choice: none when off — no thread, no socket, nothing looked for.
pub(crate) fn client(choice: DiscordPresence, config: Config) -> Option<std::io::Result<Client>> {
    match choice {
        DiscordPresence::Off => None,
        DiscordPresence::On => Some(Client::start(config)),
    }
}

/// The presence for the game (`GameArgs::discord_presence`): its thread started and its system added, or nothing.
pub(super) fn register(app: &mut App, choice: DiscordPresence) {
    let config = Config {
        client_id: APPLICATION_ID.into(),
        endpoints: ssx_discord::transport::endpoints(),
        timing: Timing::default(),
    };
    match client(choice, config) {
        None => info!("presence: Discord Rich Presence is off (no connection to Discord)"),
        Some(Err(e)) => warn!("presence: Discord Rich Presence could not start its thread: {e}"),
        Some(Ok(client)) => {
            info!("presence: Discord Rich Presence is on (the Discord app on this computer, when it runs)");
            app.insert_resource(Presence { client, doing: None, party: None, game_start: unix_now(), run: None });
            #[cfg(feature = "net")]
            app.add_systems(Update, update.after(super::frame::shell_step).after(super::NetRoundSync));
            #[cfg(not(feature = "net"))]
            app.add_systems(Update, update.after(super::frame::shell_step));
        }
    }
}

/// Unix seconds now (none when the clock is before 1970).
fn unix_now() -> Option<u64> {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// A network session's round as the presence shows it (none outside a session).
#[cfg(feature = "net")]
fn round(live: Option<&LiveSession>, rounds: Option<&super::NetRoundStatus>) -> Option<Round> {
    use ssx_net_proto::InstanceState;
    live?;
    let mode = rounds.and_then(|r| r.mode).map(ssx_net_proto::Mode::name);
    let state = rounds.and_then(|r| r.state);
    Some(Round { mode, competing: matches!(state, Some(InstanceState::Countdown | InstanceState::Running)) })
}

#[cfg(not(feature = "net"))]
fn round(live: Option<&LiveSession>) -> Option<Round> {
    live.map(|_| Round { mode: None, competing: false })
}

/// What the player is doing this frame.
fn observe(shell: &Shell, ui: &GameUi, level: Option<&LevelGame>, online: Option<Round>) -> Doing {
    if shell.stage != Stage::Menus {
        let up = shell.stage == Stage::Level && level.is_some_and(LevelGame::is_up);
        let part = match level {
            _ if !up => Part::Loading,
            Some(l) if l.results_shown() => Part::Results,
            _ => Part::Riding,
        };
        let run = level.map_or(0, LevelGame::restarts);
        return Doing::Ride(Ride { launch: shell.rides, run, part, online });
    }
    let Some(fe) = ui.fe.as_ref().filter(|fe| !words::starting(fe.screen)) else { return Doing::Starting };
    let menu = words::menu(fe.screen, fe.game_mode, &|n| ui.nav.is_active(n));
    match (online, menu) {
        (None, m) => Doing::Menu(m),
        (Some(_), Menu::Equipment(_)) => Doing::Menu(Menu::OnlineEquipment),
        (Some(_), _) => Doing::Menu(Menu::Joining),
    }
}

/// The activity of the lines: Playing (or Competing in a session's round), the timer's start, the logo, the buttons;
/// every text cleaned and bounded (`ssx_discord::Text`).
fn activity(lines: &Lines, start: Option<u64>, party: Option<Party>) -> Activity {
    let mut a = Activity::new(if lines.competing { ActivityType::Competing } else { ActivityType::Playing });
    a.details = Text::new(&lines.details);
    a.state = lines.state.as_deref().and_then(Text::new);
    a.start = start;
    a.large_image = AssetKey::new(LARGE_IMAGE);
    a.large_text = Text::new(&large_text());
    // (both are valid buttons: the tests check them)
    for b in BUTTONS.into_iter().filter_map(|(label, url)| Button::new(label, url)) {
        a.push_button(b);
    }
    a.join = party.and_then(join);
    a
}

/// The most riders a party shows; its room is one more.
const MAX_RIDERS: u32 = 100_000;

/// The live event the player is in as Discord's party: Join, Ask to Join and Invite to Play open its link's code in
/// the game of whoever joins, where the service admits him or not.
// Docs/architecture/discord.md §12
// PORT(choice): the party is the event (its number, which everybody's events list has), its size the event's riders (at
// least the player himself) and its room 100,001, which an invite shows as "1/100,001 players". An event has no limit,
// but Discord asks for one: its reference has Join and invites only for a party that "must specify the size of the group,
// and there must be room in the group for another person to join", and marks the size's maximum as needed for Join and
// Ask to Join. Its Social SDK hides a maximum of 0, but nothing says that Join stays then. The secret is the link's code,
// which ends with the event. One for friends only is private: Discord offers no Join for it to whoever sees the presence,
// only an invite and Ask to Join. The console had no Discord.
fn join(p: Party) -> Option<Join> {
    let party = format!("event-{}", p.event.get());
    let privacy = if p.open { Privacy::Public } else { Privacy::Private };
    let join = Join::new(&party, p.code.as_str(), p.riders.clamp(1, MAX_RIDERS), MAX_RIDERS + 1, privacy)?;
    // its invites show its mountain, else the logo
    let mountain = p.plate.and_then(|plate| Image::url(&words::invite::address(plate)));
    let cover = mountain.or_else(|| AssetKey::new(LARGE_IMAGE).map(Image::asset));
    Some(match cover {
        Some(cover) => join.with_cover(cover),
        None => join,
    })
}

/// Once per frame: the doing read; when it changed, its lines made and handed to the presence's thread.
fn update(
    shell: Res<Shell>,
    mut ui: ResMut<GameUiRes>,
    level: Option<Res<LevelGame>>,
    live: Option<Res<LiveSession>>,
    #[cfg(feature = "net")] rounds: Option<Res<super::NetRoundStatus>>,
    mut presence: ResMut<Presence>,
) {
    // a join on Discord goes the way of every link
    if let Some(secret) = presence.client.joined() {
        info!("presence: a join on Discord");
        if !super::event_links::want(&mut ui.0, &secret) {
            warn!("presence: the join's secret is no event's code");
        }
    }
    let party = ui.0.fe.as_mut().and_then(|fe| {
        fe.event_share.presence = true;
        fe.event_share.party
    });
    #[cfg(feature = "net")]
    let online = round(live.as_deref(), rounds.as_deref());
    #[cfg(not(feature = "net"))]
    let online = round(live.as_deref());
    let doing = observe(&shell, &ui.0, level.as_deref(), online);
    if presence.doing == Some(doing) && presence.party == party {
        return;
    }
    (presence.doing, presence.party) = (Some(doing), party);
    let ui = &mut ui.0;
    // the ride's names from the launch the shell rides, its results' line from the level's result
    let (names, outcome) = match (doing, shell.launch.as_ref()) {
        (Doing::Ride(r), Some(launch)) => {
            let names = words::ride_names(ui.fe.as_ref(), &mut ui.loc, launch);
            let result = level.as_deref().and_then(LevelGame::result).filter(|_| r.part == Part::Results);
            (names, result.map(|res| words::outcome(&mut ui.loc, launch.event_type, res)))
        }
        _ => (RideNames::default(), None),
    };
    // (an event's drop is known from its drop screen on, before there is a launch)
    let event = party.zip(ui.fe.as_ref()).and_then(|(p, fe)| words::event_title(fe, &mut ui.loc, p.drop, p.event_type));
    let lines = words::lines(&doing, event.as_deref(), &names, outcome.as_deref(), &mut ui.loc);
    // PORT(choice): the timer counts a run from the frame its level is drawn (a restart starts it over, a pause does
    // not stop it: Discord's timer cannot pause), and the game's time everywhere else. The console had no Discord.
    let start = match (lines.timer, doing) {
        (Timer::Run, Doing::Ride(r)) => {
            let key = (r.launch, r.run);
            if presence.run.is_none_or(|(k, _)| k != key) {
                presence.run = Some((key, unix_now()));
            }
            presence.run.and_then(|(_, at)| at)
        }
        _ => presence.game_start,
    };
    debug!("presence: {doing:?}: {lines:?}");
    presence.client.set(activity(&lines, start, party));
}

#[cfg(test)]
mod tests;
