//! The game's network session (port feature, multiplayer phases 2 and F2: `Docs/architecture/multiplayer.md` §5, §6,
//! §10.3, §12; the wire and the join: `net-protocol.md`). Built only with the `net` feature; its plugin is added to a
//! game with the Project Avalanche menu (a session can start from the server browser at any time) or with `--connect`,
//! never to the classic front end. Its systems run only while a session lasts: single player has none of it running.
//!
//! - [`session`]: the join on a worker thread, the connect, the instance's drop checked and handed to the shell
//!   (`ssx_bevy_shell::shell::live`), and the session's end with its reason.
//! - [`racers`]: the other riders as the ride's live racers and the drawn ones.
//! - [`send`]: the player's look, `Loaded`, `Ready`, a level left for the equipment, and pose samples.
//! - [`chat`]: the players, the chat's lines in and out, the chat's keys, for the session's in-level screens.
//! - [`round`]: a round mode's cycle on the client (phase 3): the start's GO at the start tick, the run's reports, the
//!   results, the next round; [`spectate`]: the round on the HUD, its banner, a spectator's camera.
//! - [`errors`]: the error handler that ends the session, never the game, on a network system's error.

mod chat;
mod choice;
mod errors;
mod racers;
mod round;
mod send;
mod session;
mod spectate;
// world (modworld1): a server script's orders
mod world;

use bevy::prelude::*;
use ssx_net::lightyear::link::RecvLinkConditioner;
use ssx_ui::game::fe::ava::browser::NetRequest;

use ssx_bevy_core::ride_shared::RideStepSet;
use ssx_bevy_shell::shell::game_mode::{NetConnect, NetHooks, NetRoundStatus, NetRoundSync};
use ssx_bevy_shell::shell::live::{LiveEnd, LiveOrigin, LiveSession};
use ssx_bevy_ui::GameUiRes;

/// The session's entry points as the shell takes them (`GameArgs::net`; pull request #185: the shell is below this
/// crate).
pub fn hooks() -> NetHooks {
    NetHooks { register, connect_at_start, request, finished }
}

/// The network plugin and the session's systems (each running only while a session lasts).
pub fn register(app: &mut App) {
    app.set_error_handler(errors::handler);
    app.add_plugins(ssx_net::NetClientPlugin);
    app.init_resource::<send::Sent>().init_resource::<round::Rounds>().init_resource::<racers::ViewMaps>();
    app.init_resource::<choice::Choice>().init_resource::<choice::Level>();
    app.init_resource::<world::WorldOrders>();
    // while the session lasts (the shell removes `LiveSession` once its end is shown)
    fn live(a: Option<Res<LiveSession>>, b: Option<Res<session::NetSession>>) -> bool {
        a.is_some() && b.is_some()
    }
    app.add_systems(
        PreUpdate,
        (
            session::drive,
            session::connect_granted,
            world::orders,
            world::scene_target,
            choice::take,
            round::track,
            round::align,
            racers::sync,
            racers::samples,
            chat::sync,
            spectate::hud,
            spectate::banner,
        )
            .chain()
            .after(ssx_net::NetSystems::Receive)
            .run_if(live),
    );
    app.add_systems(Update, (chat::keys, spectate::keys, choice::level).run_if(live));
    app.add_systems(Update, spectate::focus.before(ssx_bevy_world::camera::spectator::drive).run_if(live));
    app.init_resource::<ssx_bevy_world::camera::spectator::Spectator>().add_systems(Update, spectate::release);
    // Discord Rich Presence (round drp1): the round as the presence reads it, after the shell's frame
    app.init_resource::<NetRoundStatus>().add_systems(Update, round::sync_status.in_set(NetRoundSync));
    // scripts (net7): a game built without the script host cannot run the server's scripts: their messages are
    // dropped as they come (the client's bound would end the connection otherwise)
    #[cfg(not(feature = "scripts"))]
    app.add_systems(Update, |mut got: ResMut<ssx_net::client::ScriptReceived>| drop(got.take()));
    app.add_systems(FixedUpdate, (racers::step_live, round::gate).chain().before(RideStepSet).run_if(live));
    // props (modprops1): the instance's props at the step about to run, after the gate (the round's grid)
    app.add_systems(
        FixedUpdate,
        world::props_target.after(round::gate).before(ssx_bevy_shell::world_props::PropsSet).run_if(live),
    );
    app.add_systems(Update, world::props_end);
    app.add_systems(FixedUpdate, world::hold_frozen.before(RideStepSet).run_if(live));

    app.add_systems(FixedUpdate, (round::reports, spectate::camera_target).chain().after(RideStepSet).run_if(live));
    app.add_systems(PostUpdate, racers::clock.before(ssx_bevy_world::ride::bots::RacersDrawSet).run_if(live));
    app.add_systems(PostUpdate, (send::control, send::sample).chain().before(ssx_net::NetSystems::Send).run_if(live));
}

/// `--connect`'s session, started with the app; without `--name` and a stored name, once the first start's name prompt
/// is answered (`multiplayer.md` §10.6).
pub fn connect_at_start(app: &mut App, connect: NetConnect) {
    app.add_systems(Startup, move |world: &mut World| {
        // (the profile's name; without a profile `settings.json`'s, as the front end read it at the start)
        let stored = connect.name.is_none().then(|| world.resource::<GameUiRes>().stored_name()).flatten();
        if connect.name.is_none() && stored.is_none() && world.resource::<GameUiRes>().name_prompt_waiting() {
            info!("network: the join to {} waits for the name prompt", ssx_core::text::Text::new(&connect.server));
            world.insert_resource(PendingConnect(connect.clone()));
            return;
        }
        let name = stored.unwrap_or_else(|| world.resource::<GameUiRes>().join_name());
        begin(world, &connect, name);
    });
    app.add_systems(Update, pending_connect.run_if(resource_exists::<PendingConnect>));
}

/// `--connect`'s join waiting for the name prompt's answer.
#[derive(Resource)]
struct PendingConnect(NetConnect);

fn pending_connect(world: &mut World) {
    if world.resource::<GameUiRes>().name_prompt_waiting() {
        return;
    }
    let Some(PendingConnect(connect)) = world.remove_resource::<PendingConnect>() else { return };
    let name = world.resource::<GameUiRes>().join_name();
    begin(world, &connect, name);
}

fn begin(world: &mut World, connect: &NetConnect, name: String) {
    let spec = session::spec_of(connect, name);
    let server = connect.server.clone();
    start(world, spec.map_err(|e| (server, e)));
}

/// A session begun from nothing (the last one forgotten, `ssx_net::reset_session`): its join on a worker thread, or —
/// a join refused before anything is sent — its end with the reason.
fn start(world: &mut World, spec: Result<session::JoinSpec, (String, String)>) {
    ssx_net::reset_session(world);
    let _ = errors::take();
    world.insert_resource(send::Sent::default());
    world.insert_resource(round::Rounds::default());
    world.insert_resource(choice::Choice::default());
    world.insert_resource(choice::Level::default());
    let (origin, made) = match spec {
        Ok(spec) => {
            let origin = spec.origin;
            let server = spec.address.to_string();
            // resources (net6): the game's content the server's resources are mounted over
            let big_root = world.get_resource::<ssx_bevy_core::world_bridge::SessionRoot>().map(|r| r.0.clone());
            match big_root {
                // (a data folder without its verified content index: refused before anything is sent)
                Some(root) => match ssx_bevy_shell::shell::session_content::join_data_check(&root) {
                    Ok(()) => (origin, session::NetSession::start(spec, &root).map_err(|e| (server, e))),
                    Err(incomplete) => {
                        warn!("network: no join: {incomplete}");
                        let why = match world.get_resource_mut::<GameUiRes>() {
                            Some(mut ui) => ssx_bevy_shell::shell::session_content::incomplete_text(
                                &incomplete.state,
                                &mut |key, args| ui.0.loc.format(key, args),
                            ),
                            None => incomplete.to_string(),
                        };
                        (origin, Err((server, why)))
                    }
                },
                None => (origin, Err((server, "the game's data folder is not known".to_string()))),
            }
        }
        Err(e) => (LiveOrigin::Hub, Err(e)),
    };
    match made {
        Ok(s) => {
            world.insert_resource(s);
            world.insert_resource(LiveSession { origin, ..default() });
        }
        Err((server, why)) => {
            warn!("network: no session with {server}: {why}");
            world.insert_resource(session::NetSession::ended(server));
            let end = LiveEnd { reason: Some(why), refusal: None };
            world.insert_resource(LiveSession { origin, end: Some(end), ..default() });
        }
    }
}

/// The server browser's requests: a join (a session begun), a cancel (the session over without a word).
pub fn request(commands: &mut Commands, r: NetRequest) {
    match r {
        NetRequest::Connect(c) => commands.queue(move |world: &mut World| {
            let spec = session::JoinSpec {
                address: c.address,
                name: c.name,
                password: c.password,
                origin: LiveOrigin::Browser,
                key: c.key,
                watch: c.watch,
            };
            start(world, Ok(spec));
        }),
        NetRequest::Cancel => commands.queue(|world: &mut World| {
            let client = world.get_resource_mut::<session::NetSession>().and_then(|mut s| s.cancel());
            if let Some(entity) = client {
                world.trigger(ssx_net::lightyear::prelude::Disconnect { entity });
                world.flush();
            }
            world.remove_resource::<LiveSession>();
            world.remove_resource::<session::NetSession>();
            ssx_net::reset_session(world);
            if let Some(mut ui) = world.get_resource_mut::<GameUiRes>() {
                ui.session_end();
            }
        }),
    }
}

/// The session over and shown: the link and the client's state forgotten (its socket closed), the in-level screens'
/// state (its mutes included) gone.
pub fn finished(commands: &mut Commands) {
    commands.queue(|world: &mut World| {
        world.remove_resource::<session::NetSession>();
        ssx_net::reset_session(world);
        if let Some(mut ui) = world.get_resource_mut::<GameUiRes>() {
            ui.session_end();
        }
    });
}

/// A test option: `SSX_NET_CONDITIONS=LATENCY_MS,JITTER_MS,LOSS` puts lightyear's link conditioner on what this client
/// receives (the acceptance runs' 100 ms round trip); unset, none.
pub fn test_conditioner() -> Option<RecvLinkConditioner> {
    let v = std::env::var("SSX_NET_CONDITIONS").ok()?;
    let p: Vec<&str> = v.split(',').map(str::trim).collect();
    let parsed = match p.as_slice() {
        [l, j, x] => match (l.parse::<u64>(), j.parse::<u64>(), x.parse::<f32>()) {
            (Ok(l), Ok(j), Ok(x)) => Some(ssx_net::harness::Conditions {
                latency: std::time::Duration::from_millis(l),
                jitter: std::time::Duration::from_millis(j),
                loss: x,
            }),
            _ => None,
        },
        _ => None,
    };
    match parsed.map(|c| c.conditioner()) {
        Some(Ok(c)) => {
            warn!("network: SSX_NET_CONDITIONS={v}: the link conditioner on what this client receives (a test option)");
            Some(c)
        }
        Some(Err(e)) => {
            error!("network: SSX_NET_CONDITIONS={v}: {e}; no conditioner");
            None
        }
        None => {
            error!("network: SSX_NET_CONDITIONS={v}: LATENCY_MS,JITTER_MS,LOSS; no conditioner");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_net_join::browse::{ServerAddress, Zeroizing};

    /// The user's join of 2026-11-08 with game data set up by v0.2.0 (archives and movies, no `content.tsv`): refused
    /// before anything is sent (no join task: the session has ended at once), with what is wrong and what repairs it,
    /// never the raw "file not found" of the operating system.
    #[test]
    fn a_join_with_game_data_of_an_earlier_version_is_refused_before_it_is_sent() {
        let data = std::env::temp_dir().join(format!("ssx-join-v020-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(data.join("big")).unwrap();
        let finished: serde_json::Map<String, serde_json::Value> =
            ssx_assets::setup::ARCHIVES.iter().map(|a| (a.to_string(), serde_json::json!({ "members": 1 }))).collect();
        let marker =
            serde_json::json!({ "format": 2, "complete": true, "finished": finished, "movies": { "files": 36 } });
        std::fs::write(data.join(ssx_assets::setup::MARKER), marker.to_string()).unwrap();
        let mut world = World::new();
        world.insert_resource(ssx_bevy_core::world_bridge::SessionRoot(data.join("big")));
        let spec = session::JoinSpec {
            address: ServerAddress::parse("127.0.0.1:1", None).unwrap(),
            name: "Player".into(),
            password: Zeroizing::new(Vec::new()),
            origin: LiveOrigin::Browser,
            key: None,
            watch: false,
        };
        start(&mut world, Ok(spec));
        assert!(world.resource::<session::NetSession>().is_ended(), "no join task was started");
        let live = world.resource::<LiveSession>();
        assert_eq!(live.origin, LiveOrigin::Browser);
        let why = live.end.as_ref().and_then(|e| e.reason.clone()).unwrap();
        assert!(why.contains("no content index") && why.contains("Repair game data"), "{why}");
        assert!(!why.contains("os error") && !why.contains("content.tsv:"), "{why}");
        std::fs::remove_dir_all(&data).unwrap();
    }
}
