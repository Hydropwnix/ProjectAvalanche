//! A ride's start: the ride state built for its setup — the event, the gear,
//! the intro, the racers, the session's parts — and the level start.

use bevy::prelude::*;
use ssx_physics::DT_TICKS;
use ssx_physics::event::{Course, EventDef, EventManager, EventSetup, EventType, level_event};
use ssx_physics::rewind::{LiveRewindRule, RewindPad};
use ssx_physics::rider::{RiderState, TrickInput, World as PhysicsWorld};
use ssx_physics::session::Session;

use super::clock::pose_of;
use super::controls::PadLock;
use super::scripted::{AutoRewind, env_flag, press_script, wingsuit_script};
use super::{Clock, Ride, RideSetup};
use crate::camera::graph::CameraPresets;

impl Ride {
    /// The ride state for `setup` with the camera's presets `camera_presets`; `None` without ground below the spawn
    /// point.
    pub(super) fn new(mut setup: RideSetup, camera_presets: CameraPresets) -> Option<Self> {
        // the drop's event on its course from the level start (`VEC_LevelStartPosition`), its survival part and gear:
        // the launched one (the game shell's), else the asset viewer's choice
        // maps (M8b): a map's ride has no event of the disc (its world keeps a layout's drop's events); a package's
        // added event on the map (modevents1) is its world's one (`MapLevel::apply_event`), launched by its key
        // the TU's Freeride keeps the drop's event (TU2's `GameMode_StartDrop` 0x8244c048 switches on the drop's own
        // type): its rules change only where TU2 reads the flag (`EventSetup::free_ride`)
        let def = match setup.event_key {
            None if setup.map.is_some() => None,
            key => {
                let def = level_event(&setup.world.events, key, super::viewer_event_choice);
                if let (Some(key), None) = (key, def) {
                    warn!("ride: the launched event {key:#010x} is not on the drop: the ride has no event");
                }
                def.cloned()
            }
        };
        setup.world.survival.apply_event(def.as_ref());
        // the game shell's committed setup is the actor's gear (0x82AB2C48; every launch has a rider, `frontend.md`
        // §10.3), else the event's loadout; the viewer's test gear goes first (`viewer_controls::ViewerRide`; the game
        // has none)
        use ssx_bevy_core::world_bridge::TestGear;
        let test_gear = setup.viewer.gear.clone();
        let game_setup = setup.setup.clone().filter(|s| s.character != 0 && test_gear == TestGear::Off);
        if let Some(s) = &game_setup {
            let gear = s.gear_stats();
            let stats: Vec<String> = (0..37)
                .filter(|&i| gear.stats[i] != 0.0)
                .map(|i| format!("{} {}", ssx_physics::character::GEAR_STAT_NAMES[i], gear.stats[i]))
                .collect();
            info!("gear: the launch's game setup (0x82AB2C48): {}", stats.join(", "));
            if let Err(e) = setup.world.equip(&gear) {
                warn!("gear: the setup failed ({e:#}); the event's loadout");
                setup.world.equip(&ssx_physics::survival::event_loadout(&setup.world.survival)).ok();
            }
        } else if test_gear == TestGear::DefaultOnly {
            info!("survival: default gear (SSX_RIDE_LOADOUT=none)");
        } else {
            // the event's gear (`survival::event_loadout`); `SSX_RIDE_GEAR` adds items at the templates' stats
            let gear = match &test_gear {
                TestGear::Items(list) => {
                    for name in list {
                        match required_value(name) {
                            Some(v) if !setup.world.survival.required.contains(&v) => {
                                setup.world.survival.required.push(v)
                            }
                            Some(_) => {}
                            None => warn!("SSX_RIDE_GEAR: unknown item {name:?}"),
                        }
                    }
                    let value = ssx_physics::survival::TEMPLATE_VALUE;
                    ssx_physics::survival::loadout(&setup.world.survival.required, value)
                }
                TestGear::Off | TestGear::DefaultOnly => ssx_physics::survival::event_loadout(&setup.world.survival),
            };
            if let Err(e) = setup.world.equip(&gear) {
                warn!("survival: the loadout failed ({e:#}); default gear");
            }
        }
        // the drawn gear: the setup's entries and its HeadLamp's stats 20 / 21 (0x8293F298), else the equipped slots
        // PORT(choice): without a game setup each equipped item is drawn as its first variant
        // (`equipment_description.id` 0) and the head lamp unscaled (factor 1); the look is the player's choice, which
        // only a front end's setup carries; the game always has that setup.
        let loadout = match &game_setup {
            Some(s) => {
                let entries: Vec<(usize, u32)> = s
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| !g.is_cleared())
                    .map(|(t, g)| (t, g.description))
                    .collect();
                let lamp = s.item(6).map_or([None; 2], |g| [g.stat(20), g.stat(21)]);
                let mut l = ssx_assets::character::Loadout::from_setup(&entries, lamp);
                l.looks = setup.looks.clone();
                l
            }
            None => ssx_assets::character::Loadout::from_slots(&setup.world.survival.slots, 0),
        };
        setup.world.survival.goggles_preset = goggles_preset(&setup.big_root, &setup.character, &loadout);
        let d = &setup.world.survival;
        info!(
            "survival: cold {}, low oxygen {}, rock damage {}, permanent death {}, required gear {:?}",
            d.cold, d.low_oxygen, d.rock_damage, d.death_permanent, d.required
        );
        // the event's intro NIS; `intro_short`: the short path's, for a restart and the survive loop (`BLN_NisShort`)
        let (intro, intro_short) = match (&def, setup.drop_start && !ssx_bevy_render::post::env_is("SSX_INTRO", "off"))
        {
            // (a map's event starts as the map does: at its spawn or in its helicopter, not in a disc drop's NIS)
            (Some(d), true) if setup.map.is_none() => {
                use ssx_physics::nis::IntroPath;
                // the intro's path (`NisObjective_Start` 0x824E7DF8, `IntroPath::decide`;
                // `nis.md` §10); `SSX_INTRO_PATH` overrides
                let wingsuit = setup.world.survival.item_enabled(ssx_physics::character::SLOT_WINGSUIT);
                let decide = |visits: u32| {
                    ssx_physics::nis::profile_path(&setup.big_root, d, visits, wingsuit).unwrap_or(IntroPath::Short)
                };
                let path = match (std::env::var("SSX_INTRO_PATH").as_deref(), setup.intro_visits) {
                    (Ok("long"), _) => IntroPath::Long,
                    (Ok("medium"), _) => IntroPath::Medium,
                    (Ok("short"), _) => IntroPath::Short,
                    (Ok("profile"), _) => decide(1),
                    (_, Some(visits)) => decide(visits),
                    _ => IntroPath::Short,
                };
                info!("intro: the {path:?} path (range visits {:?}, wingsuit {wingsuit})", setup.intro_visits);
                let mut prepare = |path| {
                    ssx_physics::nis::prepare_path(&mut setup.world, &setup.big_root, d, &setup.character, path)
                        .unwrap_or_else(|e| {
                            warn!("intro: {e:#}; the default level start");
                            None
                        })
                };
                let first = prepare(path).map(|i| read_ahead(i, &setup.big_root));
                let short = match path {
                    IntroPath::Short => None,
                    _ => prepare(IntroPath::Short).map(|i| read_ahead(i, &setup.big_root)),
                };
                (first, short)
            }
            // helicopter (content16): a map's helicopter intro, its event's scripts' `DO_PlayNis` as a disc event's
            (_, true) => match setup.map.as_ref().and_then(|m| Some((m.heli.clone()?, m))) {
                Some((heli, m)) => {
                    let (id, objectives) = (m.id.to_string(), m.setup.objectives.clone());
                    super::map_intro::intros(
                        &mut setup.world,
                        &setup.big_root,
                        &setup.character,
                        &heli,
                        &id,
                        objectives,
                        setup.intro_visits,
                    )
                }
                None => (None, None),
            },
            _ => (None, None),
        };
        match &intro {
            Some(i) => info!(
                "intro: {} ({}): ready loop {}, go {}; helicopter {}",
                i.choice.binding,
                i.nis.controller,
                i.nis.ready.sequence,
                i.nis.jump.sequence,
                match &i.heli {
                    Ok(h) => format!("{} ({:?}, game object {:08x})", h.name, h.source, h.gameobject),
                    Err(e) => format!("not found: {e}"),
                }
            ),
            None => {
                info!("intro: none (no event, a test spawn or SSX_INTRO=off): the default level start")
            }
        }
        let mut state = level_start(&setup.world, setup.spawn, intro.as_ref())?;
        state.tricks.classic = setup.classic;
        let course = setup.world.end_locator.map(|e| Course { start_y: setup.spawn.0.y, end_y: e.y });
        let event = match &setup.map {
            // maps (M8b): the map level's event setup (its course from spawn slot 0 to the finish: `load_map_level`)
            Some(m) => EventManager::new(m.setup.clone()),
            None => {
                // (the start's height kept without an end locator: the score manager's +0x334, `EventSetup::start_y`)
                let start_y = setup.spawn.0.y;
                EventManager::new(EventSetup {
                    free_ride: setup.free_ride,
                    start_y,
                    ..EventSetup::new(def.as_ref(), course)
                })
            }
        };
        let workers: std::sync::Arc<dyn ssx_physics::workers::Workers> =
            std::sync::Arc::new(super::workers::PoolWorkers);
        // the stats service as the running executable registers it (3.02: `GameUpdateTimeStamp`)
        let stats = ssx_physics::stats::StatsStore::registered(setup.world.tuning.executable);
        let mut session = Session { event, workers: Some(workers), stats, ..Session::default() };
        if let Some(m) = setup.map.as_mut() {
            m.gates.reset(&mut session);
        }
        // the equipped rider's name for the stats' per-rider keys
        match ssx_physics::event::rider_display_names(&setup.big_root) {
            Ok(names) => session.stats.rider = names.get(&setup.character).cloned(),
            Err(e) => warn!("the riders' names: {e:#}"),
        }
        // the drop helicopter's controller (`DropHeli`; a map's helicopter from its vaults: a new track's `ge_attribdb`)
        let heli_vaults = match setup.map.as_ref().and_then(|m| m.heli.as_ref()) {
            Some(h) => h.vault_track.clone(),
            None => Some(setup.track.clone()),
        };
        if let Some(Ok(h)) = intro.as_ref().map(|i| &i.heli)
            && let Some(e) = ssx_physics::controllers::NamedEntity::load_in(
                &setup.big_root,
                heli_vaults.as_deref(),
                "DropHeli",
                h.gameobject,
            )
        {
            info!("controllers: DropHeli runs {}", e.script);
            session.named_entities.push(e);
        }
        // a live session: the event's bots off, its explore ghosts with `ghosts = on`, the other riders as live racers
        // (`super::live`, `multiplayer.md` §6.4)
        if let Some(rules) = setup.live {
            let level = racer_level(&setup);
            session.bots = Some(live_rivals(&setup.big_root, level, def.as_ref(), rules, session.event.setup.course));
            let m = &mut session.manager;
            // (every node the level builds gets the rule: this one and each restart's, `RewindManager::restart`)
            match rules.rewinds {
                super::live::LiveRewinds::Event => {}
                super::live::LiveRewinds::Off => m.set_live_rule(LiveRewindRule::Off),
                // the count the first execution's init gives (`RewindManager::init_count`)
                super::live::LiveRewinds::Limit(n) => m.set_live_rule(LiveRewindRule::Limit(i32::from(n))),
            }
            info!("live: rewinds {:?} ({:?}, rule {:?})", rules.rewinds, m.count, m.live_rule);
        } else {
            // a package's single-player switches, fixed on the world at the level's load (`shell::level`): unlimited
            // rewinds, the history's rings (reserved there, before the sim content id) and the held speed
            let sw = &setup.world.switches;
            if let Err(e) = session.apply_rewind_switches(sw, setup.rewind_rings.take()) {
                error!(
                    "ride: rewinds.history {} s refused, its ring of {} snapshots has no memory ({e}): the game's 15 s",
                    sw.rewind_history_s,
                    sw.rewind_snapshots()
                );
            }
            if *sw != ssx_assets::career::switches::RuleSwitches::OFF {
                let (m, b) = (&session.manager, &session.buffer);
                info!(
                    "ride: the rewind switches (a package's rules): unlimited {}, a ring of {} snapshots ({} bytes in \
                     place), held speed {} ({:?})",
                    sw.unlimited_rewinds,
                    b.snapshots(),
                    b.ring_bytes(),
                    m.held_speed,
                    m.count
                );
            }
        }
        // a Global Event's ride runs no `GameMode_StartDrop` ([`start_drop_runs`])
        if !start_drop_runs(setup.game_mode) {
            info!(
                "ride: game mode {:?} runs no GameMode_StartDrop: none of the drop's event's racers, no explore \
                 request, none of its records",
                setup.game_mode
            );
        }
        // the event's rival racers (`BotRace::for_event`, `bots.md`; `SSX_BOT_SEED`); the TU's Freeride requests no
        // explore ghosts (TU2 `GameMode_StartDrop` 0x8244C048 reads the flag at 0x8244C1A0)
        if let Some(d) = def.as_ref().filter(|d| {
            builds_event_racers(setup.game_mode, setup.live.is_some(), d.event_type)
                && !ssx_bevy_render::post::env_is("SSX_GHOSTS", "off")
        }) {
            match ssx_physics::session::bots::BotData::load(&setup.big_root) {
                Ok(data) => {
                    let seed: Option<u32> = std::env::var("SSX_BOT_SEED").ok().and_then(|v| v.parse().ok());
                    let mut rng = ssx_assets::career::random::Source::seeded(seed);
                    let course = session.event.setup.course;
                    let free_ride = session.event.setup.free_ride;
                    match ssx_physics::session::bots::BotRace::for_event(
                        &setup.big_root,
                        racer_level(&setup),
                        d,
                        &data,
                        &mut rng,
                        course,
                        free_ride,
                    ) {
                        Some((race, problems)) => {
                            for p in problems {
                                warn!("bots: {p}");
                            }
                            info!("bots: {} for {} (GlobalRandom_Below, seed {seed:?})", race.bots.len(), d.name);
                            session.bots = Some(race);
                        }
                        None if free_ride => info!("bots: none for {} (the title update's Freeride)", d.name),
                        None => {}
                    }
                }
                Err(e) => warn!("bots unavailable: {e:#}"),
            }
        }
        // the player's own ghost: UI value 0x85, which `GameMode_BuildExploreGhostRequests` 0x82480840 hands to the
        // request list first ([`hands_explore_request`])
        let explore_racers =
            hands_explore_request(setup.game_mode, setup.free_ride, def.as_ref().and_then(|d| d.event_type));
        if let Some((slot, replay)) = setup.own_ghost.take()
            && let Some(race) = session.bots.as_mut()
            && explore_racers
        {
            let request = ssx_physics::session::bots::own_ghost_request(slot);
            match replay {
                Some(replay) => {
                    info!(
                        "own ghost: slot {slot}, {} samples over {:.2} s (gear {:#x}, score {})",
                        replay.posi.times.len(),
                        replay.duration(),
                        replay.header.gear_flags,
                        replay.header.score
                    );
                    if let Err(e) = race.add_own_ghost(request, replay) {
                        warn!("own ghost: slot {slot}: no racer: {e:#}");
                    }
                }
                None => {
                    info!(
                        "own ghost: slot {slot} requested, its load gave no ghost: no racer (a restart loads it again)"
                    );
                    race.request_own_ghost(request);
                }
            }
        }
        // a friend's ghost: the drop screen's picked friend row is UI value 0x85 in the own row's place (0x82480D70;
        // the shell asks for one of the two), handed on first as the own ghost is
        if let Some(friend) = setup.friend_ghost.take()
            && let Some(race) = session.bots.as_mut()
            && explore_racers
        {
            let request = ssx_physics::session::bots::friend_ghost_request(friend.id, friend.name);
            match friend.replay {
                Some(replay) => {
                    info!(
                        "friend's ghost: content {}, {} samples over {:.2} s (score {})",
                        friend.id,
                        replay.posi.times.len(),
                        replay.duration(),
                        replay.header.score
                    );
                    if let Err(e) = race.add_friend_ghost(request, replay) {
                        warn!("friend's ghost: content {}: no racer: {e:#}", friend.id);
                    }
                }
                None => {
                    info!("friend's ghost: content {} requested, its fetch gave no ghost: no racer", friend.id);
                    race.request_own_ghost(request);
                }
            }
        }
        // game mode 3: the leader's ghost the ride's start answer may queue (0x82422970 → 0x824B5740) is a racer
        // (`GhostManager_CreateGhostSlot` → 0x82503A00 at 0x824B72C4): its place in the race, with a race of none else
        if setup.game_mode == Some(3) && setup.live.is_none() && !ssx_bevy_render::post::env_is("SSX_GHOSTS", "off") {
            leader_ghost_place(&setup, &mut session);
        }
        // game mode 3: the ghost controller's `GhostSpawner` (+0x1C8), whose entries the race's racers and BigWorld's
        // streamed players share
        if setup.game_mode == Some(3) && setup.live.is_none() {
            spawner_place(&setup, &mut session);
        }
        // `Racers_UpdateFade`'s game mode (`FUN_825775C0`: the flow manager's +0x10734, Explore 0)
        if let Some(b) = session.bots.as_mut() {
            b.explore_mode = explore_game_mode(setup.game_mode, def.as_ref());
        }
        // the event's tombstones (`ssx_physics::session::tombstones`, `events.md` §13); TU2's StartDrop builds them
        // (0x8244c1c4 → 0x82448ef8) without reading the Freeride flag
        let own = setup.own_tombstone.as_ref();
        // a connected ride's (`ssx_ui::game::geocache`): the entities of every level load (+0xBDD0, 0x8244A9A0), the
        // online manager's pool, then `StartDrop`'s records
        let online = setup.online_geotags.as_ref().and_then(|o| o.tombstones.clone());
        if let Some(t) = start_tombstones(def.as_ref(), start_drop_runs(setup.game_mode), own, online) {
            for r in &t.pool {
                info!("tombstone: {} {} m at {:?}", r.name, r.distance_m, r.position);
            }
            session.tombstones = Some(t);
        }
        // a survive-to-death event loops (`ssx_physics::session::survive`; `SSX_OUTRO=off`: no loop)
        if let Some(d) = def.as_ref().filter(|d| {
            d.event_type == Some(ssx_physics::event::EventType::SurviveToDeath)
                && ssx_physics::outro::outro_of_scripts(&d.scripts) == Some(ssx_physics::outro::OutroScript::HeliJump)
        }) {
            let (at, heading) = setup.spawn;
            let q = ssx_physics::spawn::level_start_orientation(&setup.world, at, heading);
            info!("survive-to-death loop: the heli jump's outro after the finish ({})", d.name);
            // later intros take the short path (`BLN_NisShort`, 0x824CBFF4)
            let later = intro_short.clone().or_else(|| intro.clone());
            session.survive = Some(ssx_physics::session::survive::SurviveLoop::new(later, None, at, q));
        }
        if let Some(d) = def.as_ref().filter(|d| {
            d.event_type == Some(ssx_physics::event::EventType::SurviveToDeath)
                && ssx_physics::outro::outro_of_scripts(&d.scripts) == Some(ssx_physics::outro::OutroScript::HeliPickup)
                && !ssx_bevy_render::post::env_is("SSX_OUTRO", "off")
        }) {
            match ssx_physics::outro::prepare_heli_pickup(&setup.big_root, d, &setup.character) {
                Ok(outro) => {
                    let (at, heading) = setup.spawn;
                    let q = ssx_physics::spawn::level_start_orientation(&setup.world, at, heading);
                    info!(
                        "survive-to-death loop: {} after the finish, then {:?}",
                        outro.nis.binding,
                        intro.as_ref().map(|i| &i.nis.binding)
                    );
                    let later = intro_short.clone().or_else(|| intro.clone());
                    session.survive = Some(ssx_physics::session::survive::SurviveLoop::new(later, Some(outro), at, q));
                }
                Err(e) => warn!("survive-to-death loop unavailable: {e:#}"),
            }
        }
        // the TU's Freeride loops after its finish (`EventManager::loops_after_finish`): TU2's
        // `outro_standard_celebration.lua` waits for `FreerideFinish` (set at the finish line) and plays
        // `nis_binding_outro_survive_til_die` at `nis_outro_locator` with the heli pickup's fades, then restarts its
        // objective; a drop with another outro script has no Freeride objective
        if let Some(d) = def.as_ref().filter(|d| {
            setup.free_ride
                && ssx_physics::outro::outro_of_scripts(&d.scripts) == Some(ssx_physics::outro::OutroScript::Standard)
                && !ssx_bevy_render::post::env_is("SSX_OUTRO", "off")
        }) {
            match ssx_physics::outro::prepare_heli_pickup(&setup.big_root, d, &setup.character) {
                Ok(outro) => {
                    let (at, heading) = setup.spawn;
                    let q = ssx_physics::spawn::level_start_orientation(&setup.world, at, heading);
                    info!("free ride: {} after the finish, then the level start again", outro.nis.binding);
                    let later = intro_short.clone().or_else(|| intro.clone());
                    session.survive = Some(ssx_physics::session::survive::SurviveLoop::new(later, Some(outro), at, q));
                }
                Err(e) => warn!("free ride: the heli pickup is unavailable: {e:#}"),
            }
        }
        // helicopter (content16): a map's survive-to-death run loops through the heli pickup at its outro locator
        if let Some(m) = setup.map.as_ref().filter(|_| !ssx_bevy_render::post::env_is("SSX_OUTRO", "off"))
            && let Some(loop_) = super::map_intro::survive_loop(
                &setup.world,
                &setup.big_root,
                &setup.character,
                m,
                setup.spawn,
                &intro,
                &intro_short,
            )
        {
            session.survive = Some(loop_);
        }
        state.score.set_boost_meter(setup.boost_meter, &setup.world.tuning.scoring);
        // the level's render state as its constructors build it (0x829CD2D8 / 0x829F43E0; the first write is the first
        // step's): no older snapshot ([`super::Pose::snapshot`])
        let hide = super::clock::hide_goggles(&state, &session.nis_events);
        let pose = super::Pose { snapshot: false, ..pose_of(&state, super::CasterContact::default(), 0, hide) };
        let clock = match setup.screenshot_steps {
            Some(n) => {
                let sub = std::env::var("SSX_RIDE_SUBFRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
                Clock::PerFrame { started: false, remaining: n, sub, drawn: 0, phase: 0 }
            }
            None => Clock::Fixed,
        };
        // the helicopter's flight after the intro (`ssx_physics::helicopter`; a map's over its height grid)
        let map_heli = setup.map.as_ref().and_then(|m| m.heli.as_ref());
        let heli_flight = match (&intro, setup.drop_key) {
            // helicopter (content16)
            (Some(_), None) if map_heli.is_some() => {
                let grid = map_heli.and_then(|h| h.grid.as_ref().ok().cloned());
                match ssx_physics::helicopter::HeliFlightData::with_grid(&setup.big_root, grid) {
                    Ok(f) => Some(std::sync::Arc::new(f)),
                    Err(e) => {
                        warn!("helicopter flight unavailable: {e:#}");
                        None
                    }
                }
            }
            (Some(_), Some(key)) => {
                let scripts =
                    ssx_physics::spawn::drop_objective_scripts(&setup.big_root, &setup.track, key).unwrap_or_default();
                let locator = ssx_physics::outro::outro_locator(&setup.world);
                match ssx_physics::helicopter::HeliFlightData::load(&setup.big_root, &setup.track, &scripts, locator) {
                    Ok(f) => {
                        info!(
                            "helicopter flight: height grid {}",
                            f.grid.as_ref().map_or("none (no elevation, no avoidance)".to_string(), |g| format!(
                                "{} × {} cells over {:.0} … {:.0}",
                                g.width, g.height, g.min, g.max
                            ))
                        );
                        Some(std::sync::Arc::new(f))
                    }
                    Err(e) => {
                        warn!("helicopter flight unavailable: {e:#}");
                        None
                    }
                }
            }
            _ => None,
        };
        let mut heli = state
            .start
            .as_ref()
            .and_then(|l| l.intro.as_ref())
            .map(|i| ssx_physics::helicopter::Helicopter::with_flight(i, heli_flight.clone()));
        // the drop's disc geotags (`geotags.md`; `SSX_GEOTAG_SEED`,
        // `SSX_GEOTAGS=off`); the shell leaves out the collected. Connected, the online manager's lists
        // (`ridernet-geotags.md` §6: its own placed tags, the previews, the drop's list with the disc's rows in it)
        let geotags_on = !ssx_bevy_render::post::env_is("SSX_GEOTAGS", "off") && setup.map.is_none();
        let online_collected: std::collections::BTreeSet<u64> =
            setup.online_collected_geotags.iter().copied().collect();
        if geotags_on && let Some(online) = setup.online_geotags.clone() {
            match ssx_physics::session::geotags::GeotagData::load_online(&setup.big_root, &setup.track) {
                Ok(data) => {
                    let (own, previews) = (online.own.len(), online.preview_levels.len());
                    let run = ssx_physics::session::geotags::GeotagRun::spawn_online(std::sync::Arc::new(data), online);
                    info!(
                        "geotags: online: {own} own, {previews} previews, {} of the drop's list",
                        run.entities.len() - own - previews
                    );
                    session.geotags = Some(run);
                }
                Err(e) => warn!("geotags unavailable: {e:#}"),
            }
        } else if geotags_on {
            match ssx_physics::session::geotags::GeotagData::load(&setup.big_root, &setup.track) {
                Ok(Some(data)) => {
                    let seed = ssx_bevy_render::geotags::seed();
                    let mut rng = ssx_assets::career::random::Source::seeded(seed);
                    let collected = &setup.collected_geotags;
                    let run = ssx_physics::session::geotags::GeotagRun::new(
                        std::sync::Arc::new(data),
                        |key| collected.contains(&key),
                        &mut rng,
                    );
                    let ids: Vec<u32> = run.entities.iter().filter_map(|e| e.source.disc()).map(|r| r.row.id).collect();
                    info!("geotags: {} of {} rows placed (seed {seed:?}): {ids:?}", ids.len(), run.data.rows.len());
                    let mut run = run;
                    run.online_collected = online_collected;
                    session.geotags = Some(run);
                }
                Ok(None) => info!("geotags: {} has none", setup.track),
                Err(e) => warn!("geotags unavailable: {e:#}"),
            }
        }
        // a tutorial drop (`ssx_physics::session::tutorial`)
        if def.is_some()
            && let Some(key) = setup.drop_key
        {
            let scripts =
                ssx_physics::spawn::drop_objective_scripts(&setup.big_root, &setup.track, key).unwrap_or_default();
            session.tutorial = ssx_physics::session::tutorial::Tutorial::for_drop(&setup.big_root, &scripts);
            if session.tutorial.is_some() {
                info!("tutorial drop: {scripts:?}");
            }
            // the end NIS's `DO_PlayNis` reads it when the objectives build it (`Session::load_objectives`)
            let event = def.as_ref().map_or("", |d| d.name.as_str());
            session.sequence_nis = Some(ssx_physics::session::read_ahead::SequenceNis::new(
                &setup.big_root,
                event,
                &setup.character,
                ssx_assets::nis::TUTORIAL_END_BINDING,
            ));
        }
        // `WAIT_ObjectiveMessage` reads `HUD_Ready` (UI 0x124, `tutorial.md`
        // §4c): the shell's UI value; else taken as set
        if setup.game {
            session.set_ui_flag(ssx_physics::objectives::UI_HUD_READY, false);
        }
        // the heli-jump finish (`ssx_physics::session::heli_jump`)
        let mut intro = intro;
        // maps (M8b): no heli jump on a map (a layout keeps its drop's volumes, not its events' outros)
        let heli_jump = match &setup.map {
            Some(_) => Err(anyhow::anyhow!("a map's ride")),
            None => ssx_physics::session::heli_jump::HeliJumpData::load(&setup.big_root, &setup.world.triggers),
        };
        if let Ok(data) = heli_jump {
            let data = std::sync::Arc::new(data);
            let outro_script = def.as_ref().and_then(|d| ssx_physics::outro::outro_of_scripts(&d.scripts))
                == Some(ssx_physics::outro::OutroScript::HeliJump);
            let name = def.as_ref().map_or("", |d| d.name.as_str());
            let drop = def.as_ref().map_or(ssx_assets::helicopter::DropRef::named(""), |d| d.drop_ref());
            info!("heli jump: the track's objectives{}", if outro_script { ", outro_heli_jump.lua" } else { "" });
            let mut heli_jump = ssx_physics::session::heli_jump::HeliJump::new(
                data.clone(),
                outro_script,
                &setup.big_root,
                name,
                drop,
                &setup.character,
            );
            heli_jump.flow_game_mode = setup.game_mode;
            session.heli_jump = Some(heli_jump);
            // `SSX_RIDE_FROM_GHOST` (a test start, [`ride_from_ghost`])
            if let Some(s) =
                ride_from_ghost(&setup.world, def.as_ref(), &setup.big_root, &data, &mut session, heli.as_mut(), None)
            {
                state = s;
                intro = None;
            }
        }
        // `SSX_COURSE=auto|ID`: the course line (`ssx_physics::harness`)
        let course = match std::env::var("SSX_COURSE").ok().filter(|_| setup.autoplay || env_flag("SSX_RIDE_AUTOPLAY"))
        {
            Some(v) => {
                let line = match (v.parse::<u32>(), setup.world.end_locator) {
                    (Ok(id), _) => ssx_assets::ghosts::GhostReplay::load(&setup.big_root, id)
                        .map(|r| (ssx_physics::harness::CourseLine::from_replay(&r), f32::NAN, f32::NAN)),
                    (Err(_), Some(end)) => {
                        ssx_physics::harness::CourseLine::nearest_disc(&setup.big_root, setup.spawn.0, end)
                    }
                    (Err(_), None) => Err(anyhow::anyhow!("no end locator")),
                };
                match line {
                    Ok((line, ds, de)) => {
                        info!(
                            "course: replay {} ({} samples, {:.0} m; {ds:.0} m from the level start, {de:.0} m from the \
                             end locator, wingsuit on {} samples)",
                            line.id,
                            line.points.len(),
                            line.along.last().copied().unwrap_or(0.0),
                            line.wingsuit.iter().filter(|&&w| w).count()
                        );
                        Some(ssx_physics::harness::CoursePlayer::new(line))
                    }
                    Err(e) => {
                        warn!("course: unavailable ({e:#}); the scripted player rides");
                        None
                    }
                }
            }
            None => None,
        };
        let stream_start = stream_start(&setup.world, setup.drop_key, setup.spawn.0);
        let foot_woman = setup.world.switches.on_foot && takes_womens_strides(&setup.character);
        Some(Self {
            camera_presets,
            viewer_camera_type: None,
            vault_track: setup.vault_track,
            start_index: setup.start_index,
            world: std::sync::Arc::new(setup.world),
            scripts_task: None,
            spawn: setup.spawn,
            intro,
            intro_short,
            placed: None,
            big_root: setup.big_root,
            sim_content_id: setup.sim_content_id,
            map: setup.map,
            intro_graph: false,
            cabin_seen: None,
            world_hidden: false,
            heli,
            heli_flight,
            vista: None,
            event_def: def,
            character: setup.character,
            // resources (net6)
            wire_key: setup.wire_key,
            outro: None,
            game_mode: setup.game_mode,
            bind: Default::default(),
            state,
            prev: pose,
            curr: pose,
            step_ticks: DT_TICKS,
            render_lag: 0.0,
            render_steps: 0,
            render: pose,
            render_time: 0.0,
            steps: 0,
            audio_tag_log: Default::default(),
            distance: 0.0,
            input: setup.fixed_input.unwrap_or_default(),
            tricks: TrickInput::default(),
            fixed_input: setup.fixed_input,
            jump_release: setup.jump_release,
            air_input: setup.air_input,
            steer_from: setup.steer_from,
            grab: setup.grab,
            tweak: setup.tweak,
            shoulders: setup.shoulders,
            boost: setup.boost,
            boost_meter: setup.boost_meter,
            r2: 0.0,
            clock,
            report: false,
            step_ms: 0.0,
            session,
            rewind_pad: RewindPad::default(),
            foot_pad: ssx_physics::foot::FootPad::default(),
            foot_y: false,
            foot_woman,
            rewinding: false,
            auto_rewind: AutoRewind::default(),
            autoplay_waited: 0,
            autoplay_sat_out: false,
            numpad_held: Vec::new(),
            key_rewind: Default::default(),
            key_rewind_state: ssx_physics::rewind::RewindState::Idle,
            key_holds: Default::default(),
            course,
            course_logged: 0,
            course_clock: Default::default(),
            flare_pushes: 0,
            l2: false,
            l2_hold: false,
            grind_fixed: env_flag("SSX_RIDE_GRIND"),
            rail_debug: setup.viewer.rail_debug,
            last_grind_capture: 0.0,
            rewind_backwards: false,
            last_exec: None,
            press_script: press_script(),
            last_press_capture: 0.0,
            motion_blur_cue: 0,
            r1: false,
            r3: false,
            wingsuit_script: wingsuit_script(),
            ws_pressed: None,
            ws_deployed: None,
            oxygen_held: false,
            hold: setup.game,
            paused: false,
            back_held: false,
            back_was: false,
            back_press: false,
            // `SSX_RIDE_AUTOPLAY=1`: the scripted player on a `--ride` too
            autoplay: setup.autoplay || env_flag("SSX_RIDE_AUTOPLAY"),
            classic: setup.classic,
            scheme: setup.classic,
            a_lock: PadLock::default(),
            latch: super::latch::PadLatch::default(),
            flush_latch: false,
            step_read: false,
            grind_since: None,
            grind_ended: None,
            messages_logged: 0.0,
            loadout,
            game_setup,
            live: setup.live,
            pads_held: false,
            chat_held: false,
            keys_held: false,
            pose_blocks: setup.live.map(|_| ssx_physics::graph::LiveBlocks::default()),
            ghost_rumble: ssx_physics::graph::LandingRumble::default(),
            rumble: super::rumble::RumblePost::default(),
            start_gate: super::live::StartGate::Free,
            go_step: None,
            stream_start,
            stream_from_start: true,
            stream_with_camera: false,
            run: 0,
        })
    }
}

/// `SSX_RIDE_FROM_GHOST=K,S[,EVENT]` (a test start, `game-shell.md` §5): the rider at the recording of the event's
/// `ghostdb.csv` row K (file order; EVENT's, an event of the same drop: a survive event's recordings end elsewhere) S
/// seconds before its contact with the helicopter's rail (`nis.md`), the race started, the helicopter at its start —
/// at a level's start and at a restart in place ([`Ride::respawn`]); `before` in place of S (a survive loop's race start,
/// [`loop_ghost_start`]). None without the switch or the recording.
pub(super) fn ride_from_ghost(
    world: &PhysicsWorld,
    def: Option<&ssx_physics::event::EventDef>,
    big_root: &std::path::Path,
    data: &ssx_physics::session::heli_jump::HeliJumpData,
    session: &mut Session,
    heli: Option<&mut ssx_physics::helicopter::Helicopter>,
    before: Option<f32>,
) -> Option<RiderState> {
    if let Some((k, before, rivals_of)) = std::env::var("SSX_RIDE_FROM_GHOST").ok().and_then(|v| {
        let mut f = v.split(',').map(str::trim);
        let (k, b) = (f.next()?.parse::<usize>().ok()?, f.next()?.parse::<f32>().ok()?);
        Some((k, before.unwrap_or(b), f.next().map(str::to_string)))
    }) && let Some(row) = match rivals_of {
        Some(n) => world.events.iter().find(|d| d.name == n),
        None => def,
    }
    .and_then(|d| d.rivals.get(k))
        && let Ok(loaded) = ssx_assets::ghosts::GhostReplay::load(big_root, row.ghost_id as u32)
    {
        // the samples a playback takes (`GhostReplay::taken`)
        let replay = loaded.taken(ssx_physics::session::LOOP_STEP_S);
        let (times, positions) = (&replay.posi.times, &replay.posi.samples);
        let rail = data.rail_at_start();
        let contact = times
            .iter()
            .zip(positions)
            .find(|(_, p)| Vec3::from_array(**p).distance(rail) < ssx_physics::session::heli_jump::CONTACT_DISTANCE)
            .map_or(replay.duration(), |(t, _)| *t);
        let from = contact - before;
        let i0 = times.iter().position(|&t| t >= from).unwrap_or(times.len().checked_sub(1)?);
        let p0 = Vec3::from_array(*positions.get(i0)?);
        // a playback started and updated once at `from`: the blend of the blocks around it (the first at the start);
        // the blend's velocity, not the drawn pose's (its velocity word is the trajectory curve's w lane, `ring_pose`)
        let mut play = ssx_assets::ghosts::GhostPlayback::running(&loaded);
        play.update_at(&loaded, from);
        let v0 =
            Vec3::from_array(play.blended_pose(&loaded).or_else(|| loaded.gmpy.samples.first().cloned())?.velocity);
        let heading = Vec3::new(v0.x, 0.0, v0.z).normalize_or(Vec3::Z);
        if let Some(mut s) = RiderState::spawn(world, p0 + Vec3::Y, heading) {
            (s.velocity, s.traj_velocity, s.filtered_velocity) = (v0, v0, v0);
            session.event.on_trigger_race_start(&mut session.timer);
            session.flow.race_proper_started = true;
            if let Some(h) = heli {
                h.traj = (data.heli_start.1, data.heli_start.0);
                h.move_to = Some(data.heli_start);
            }
            // the objectives as the ride before the start left them
            session.update_objectives(&mut s, world, false, 0.0);
            if let Some(o) = session.objectives.as_mut() {
                (o.heli.move_to, o.heli.generation) = (Some(data.heli_start), o.heli.generation + 1);
            }
            info!(
                "SSX_RIDE_FROM_GHOST: ghost {} at {from:.2} s ({before} s before its contact at {contact:.2} s): {p0}, \
                 {:.1} km/h",
                row.ghost_id,
                v0.length() * ssx_physics::KMH_PER_M_PER_TICK
            );
            return Some(s);
        }
    }
    None
}

/// `SSX_RIDE_FROM_GHOST_LOOPS=S1[,S2…]` (a test start with `SSX_RIDE_FROM_GHOST`, `game-shell.md` §5): the race start
/// of the survive loop `loops` (1: the second run) puts the rider on the recording Sn seconds before its contact (the
/// last entry for the later loops; `-` rides that loop from the top). Read at a loop's race start only.
pub(super) fn loop_ghost_start(loops: u32) -> Option<f32> {
    let v = std::env::var("SSX_RIDE_FROM_GHOST_LOOPS").ok()?;
    let list: Vec<&str> = v.split(',').map(str::trim).collect();
    let k = usize::try_from(loops).ok()?.checked_sub(1)?;
    list.get(k).or(list.last())?.parse().ok()
}

/// The intro's NIS bundles read on the level's loading thread ([`ssx_physics::nis::IntroAssets::loaded`]): the rider's
/// graph binds the intro at the ride's first step (a restart's short path at the restart's), the intro's audio and a
/// `Ghost1` racer read the same bundles.
// `Docs/architecture/performance.md` §28.4, §33
// PORT(choice): the level's intro and the short path a restart takes read their NIS bundles while the level loads, off
// the game thread: the ride's first step read them (`AssetDb::load` in `IntroGraph::load`) on the game thread when the
// loading screen went (part of a 73 ms step at alps0101's start, development laptop, `trace_chrome`), the first step
// after a restart read the short path's and built its graph (60 ms of an 83 ms frame on alps0101), and the intro's
// audio read them again. The bundles and what is built from them are the same; the console's loader threads are not
// decoded.
fn read_ahead(
    intro: std::sync::Arc<ssx_physics::nis::IntroAssets>,
    big_root: &std::path::Path,
) -> std::sync::Arc<ssx_physics::nis::IntroAssets> {
    let mut assets = match std::sync::Arc::try_unwrap(intro) {
        Ok(a) => a,
        Err(shared) => return shared,
    };
    if assets.loaded.is_none() {
        let t0 = std::time::Instant::now();
        let bundles: Vec<&str> = assets.nis.bundles.iter().map(String::as_str).collect();
        match ssx_assets::anim_db::AssetDb::load(big_root, &bundles) {
            Ok(db) => {
                info!("intro: its {} NIS bundle(s) read ahead in {:.3} s", bundles.len(), t0.elapsed().as_secs_f32());
                assets.loaded = Some(std::sync::Arc::new(db));
            }
            Err(e) => warn!("intro: its NIS bundles not read ahead ({e:#}): the ride's first step reads them"),
        }
    }
    std::sync::Arc::new(assets)
}

/// A Global Event ride's race keeps a place for its leader's racer (`BotRace::reserve_leader_ghost`): a race of none,
/// with the hologram's idle, as the ride requests none of the drop's event's racers ([`start_drop_runs`]).
fn leader_ghost_place(setup: &super::RideSetup, session: &mut ssx_physics::session::Session) {
    use ssx_physics::session::bots::{BotData, BotRace};
    if session.bots.is_none() {
        match BotData::load(&setup.big_root) {
            Ok(data) => {
                let course = session.event.setup.course;
                let (race, problems) =
                    BotRace::load_requests(&setup.big_root, racer_level(setup), Vec::new(), Vec::new(), &data, course);
                for p in problems {
                    warn!("leader ghost: {p}");
                }
                session.bots = Some(race);
            }
            Err(e) => {
                warn!("leader ghost: no racers' data, so no place for the leader's racer: {e:#}");
                return;
            }
        }
    }
    if let Some(race) = session.bots.as_mut() {
        race.reserve_leader_ghost();
        info!("leader ghost: the race keeps a place for the Global Event's leader's racer");
    }
}

/// A Global Event ride's `GhostSpawner` (`ssx_physics::session::bots::spawner`) on its race of none
/// ([`leader_ghost_place`]'s, else one of its own), the characters' game objects its pool search reads.
fn spawner_place(setup: &super::RideSetup, session: &mut ssx_physics::session::Session) {
    use ssx_physics::session::bots::BotRace;
    let objects = match ssx_assets::ghosts::character_game_objects(&setup.big_root) {
        Ok(o) => o,
        Err(e) => {
            warn!("spawner: the characters' game objects not read ({e:#}): a racer of type 1 or 2 finds style 0");
            std::collections::BTreeMap::new()
        }
    };
    let course = session.event.setup.course;
    let race = session.bots.get_or_insert_with(|| BotRace { course, ..BotRace::default() });
    race.attach_spawner(objects);
    info!("spawner: the Global Event ride's racers' pool (4 entries) for its racers and streamed players");
}

/// Whether the ride's start runs `GameMode_StartDrop`'s part (`ssx_physics::session::bots::start_drop_runs`): in the
/// launch's game mode 0, 1 or 2, not in a Global Event's (3); a ride without a front end (the viewer's, which rides no
/// Global Event) runs it.
fn start_drop_runs(game_mode: Option<i64>) -> bool {
    game_mode.is_none_or(ssx_physics::session::bots::start_drop_runs)
}

/// Whether the start builds the drop's event's rival racers (`BotRace::for_event`, which requests the type's,
/// `start_drop_racers`): an event of a type, outside a live session (whose racers are `live_rivals`), in a ride that
/// runs `GameMode_StartDrop` ([`start_drop_runs`]).
fn builds_event_racers(game_mode: Option<i64>, live: bool, event_type: Option<EventType>) -> bool {
    !live && event_type.is_some() && start_drop_runs(game_mode)
}

/// Whether the start hands the drop screen's request (UI value 0x85: the own ghost's slot or a picked friend's row) to
/// the race: `GameMode_BuildExploreGhostRequests` 0x82480840 hands it to the request list first, and it runs for the
/// event types 6 / 2 alone (`GameMode_StartDrop` 0x82483248, 0x82483368…0x8248339C), not in TU2's Freeride
/// (0x8244C19C), and not in a ride that runs no `GameMode_StartDrop` ([`start_drop_runs`]).
fn hands_explore_request(game_mode: Option<i64>, free_ride: bool, event_type: Option<EventType>) -> bool {
    use ssx_physics::session::bots::{StartDropRacers, start_drop_racers};
    start_drop_runs(game_mode)
        && event_type.is_some_and(|t| start_drop_racers(t, free_ride) == StartDropRacers::ExploreGhosts)
}

/// The ride's tombstones at its start (`ssx_physics::session::tombstones`, `events.md` §13): a connected ride's
/// (`online`) the online manager's pool and its level load's entities, then `GameMode_StartDrop`'s records of `def`
/// (0x824800F8, with the player's `own`); another ride's those records alone. A ride that runs no `GameMode_StartDrop`
/// (`start_drop` false, [`start_drop_runs`]) adds none of them: a connected one keeps the pool and the entities.
fn start_tombstones(
    def: Option<&EventDef>,
    start_drop: bool,
    own: Option<&ssx_physics::session::tombstones::OwnRecord>,
    online: Option<ssx_physics::session::tombstones::OnlineStart>,
) -> Option<ssx_physics::session::tombstones::Tombstones> {
    use ssx_physics::session::tombstones::Tombstones;
    let records = def.filter(|_| start_drop);
    match online {
        Some(o) => Some(Tombstones::online(records, own, o.held, o.entities)),
        None => records.and_then(|d| Tombstones::for_event_with(d, own)),
    }
}

/// The game mode is Explore (0): the launch's (the front end's flow manager), else the event's name's.
fn explore_game_mode(game_mode: Option<i64>, def: Option<&ssx_physics::event::EventDef>) -> bool {
    match game_mode {
        Some(m) => m == 0,
        // PORT(choice): without a front end (the viewer's ride) the game mode comes from the event's name (`exp_`
        // Explore), as `ssx_ui::game::ride`'s results take it; in the game the front end's flow manager holds it.
        None => def.is_some_and(|d| d.name.starts_with("exp_")),
    }
}

/// A live session's racers: no bots; the event's explore ghosts when the server keeps them (`ghosts = on`, the event
/// types 6 / 2, `explore_requests`); the live racers join later.
fn live_rivals(
    big_root: &std::path::Path,
    level: ssx_physics::session::bots::RacerLevel,
    def: Option<&ssx_physics::event::EventDef>,
    rules: super::live::LiveRules,
    course: Option<Course>,
) -> ssx_physics::session::bots::BotRace {
    use ssx_physics::event::EventType;
    use ssx_physics::session::bots::{BotData, BotRace, explore_requests};
    let empty = || BotRace { course, ..BotRace::default() };
    let Some(d) = def.filter(|d| matches!(d.event_type, Some(EventType::RaceGhosts | EventType::TrickGhosts))) else {
        info!("live: no rivals (the event has no explore ghosts)");
        return empty();
    };
    if !rules.explore_ghosts {
        info!("live: the event's explore ghosts are off (the server's `ghosts = off`)");
        return empty();
    }
    match BotData::load(big_root) {
        Ok(data) => {
            let (race, problems) =
                BotRace::load_requests(big_root, level, explore_requests(d), Vec::new(), &data, course);
            for p in problems {
                warn!("live: explore ghosts: {p}");
            }
            info!("live: {} explore ghosts of {} kept (the server's `ghosts = on`)", race.bots.len(), d.name);
            race
        }
        Err(e) => {
            warn!("live: the explore ghosts unavailable: {e:#}");
            empty()
        }
    }
}

/// Where the ride's racers stand before the race (`ssx_physics::session::bots::RacerLevel`): the setup's vault track,
/// its drop's start list in the world.
fn racer_level(setup: &super::RideSetup) -> ssx_physics::session::bots::RacerLevel<'_> {
    ssx_physics::session::bots::RacerLevel {
        track: setup.vault_track.as_deref(),
        starts: setup.start_index.and_then(|i| setup.world.starts.get(i)),
        world: &setup.world,
    }
}

/// `UI_DropReqEquipment` value of a gear name (`survival.md` §2).
fn required_value(name: &str) -> Option<u32> {
    let names = ["wingsuit", "iceaxe", "oxygen", "thermal", "armour", "headlamp", "goggles"];
    names.iter().position(|n| n.eq_ignore_ascii_case(name)).map(|i| i as u32)
}

/// The rider at the level start (`ssx_physics::levelstart`) at the start locator, waiting in the ready loop for GO;
/// with the event's heli intro in its ready loop (`ssx_physics::nis::level_start`).
pub(super) fn level_start(
    world: &PhysicsWorld,
    (at, heading): (Vec3, Vec3),
    intro: Option<&std::sync::Arc<ssx_physics::nis::IntroAssets>>,
) -> Option<RiderState> {
    let q = ssx_physics::spawn::level_start_orientation(world, at, heading);
    match intro {
        // a level start in the sky: the ground state from the terrain below
        Some(i) => ssx_physics::nis::level_start_or_below(world, at, q, i.clone()),
        None => RiderState::level_start(world, at, q),
    }
}

/// The rider walks with the women's strides on foot (`rider.onFoot`, `ssx_physics::foot`): the disc's riders Alex,
/// Elise, Kaori and Zoe by their bundles' names (`alex.cba` …); every other rider, a package's by the disc rider it
/// stands in for, takes the men's.
// PORT(choice): the disc's 15 rider bundles (alex, dragonfly, eddie, elise, griff, kaori, mac, moby, psymon, red, tane,
// travis, tyler, wizard, zoe) and the executable carry no gender field (its one "FEMALE" string is the online
// account's), and SSX 2012 has no rider on foot whose strides would differ. The four are the contributor's list (pull
// request #147), whose version matched name prefixes on every step; here the exact bundle name once a ride.
fn takes_womens_strides(character: &str) -> bool {
    matches!(character, "alex" | "elise" | "kaori" | "zoe")
}

/// The equipped pulse goggles' post-FX preset (`PostFxFromGear` 0x82932248: the item's `equipment_description`
/// `post_fx_key`; `post-fog-sky.md` §13): its key, layer and post-FX state, `None` without the item or its preset.
fn goggles_preset(
    big_root: &std::path::Path,
    character: &str,
    loadout: &ssx_assets::character::Loadout,
) -> Option<ssx_physics::survival::GogglesPreset> {
    use ssx_assets::character::{GearItem, gear_postfx_key};
    use ssx_assets::postfx_state::PostFxState;
    let key = match gear_postfx_key(big_root, character, loadout, GearItem::PulseGoggles) {
        Ok(key) => key?,
        Err(e) => {
            warn!("goggles: the item's post-FX preset: {e:#}");
            return None;
        }
    };
    let preset = match ssx_assets::postfx::load_preset_routed(big_root, key) {
        Ok(p) => p,
        Err(e) => {
            warn!("goggles: post-FX preset {key:#010x}: {e:#}");
            return None;
        }
    };
    let refused = PostFxState::refused(&preset);
    if !refused.is_empty() {
        warn!("goggles: preset {} ({:?}): not in the state: {}", preset.name, preset.chain, refused.join(", "));
    }
    info!("goggles: post-FX preset {} ({:?}), layer {:?}", preset.name, preset.chain, preset.layer);
    Some(ssx_physics::survival::GogglesPreset { key, layer: preset.layer.clone(), state: PostFxState::of(&preset) })
}

/// Where the terrain streaming measures from at the level's load: the drop's +0x110, which
/// `Drop_ReadLocatorTransforms` (0x82923D50, store 0x82923E70) fills with slot 0's position of the drop's start
/// locator (object 0x13434084, `Drop_ProcessLoadedSceneInstances` 0x829241C8) and `Drop_DefaultLocatorTransforms`
/// (0x82923C10) with the origin when the drop has no start; the level's load (0x823FE980, rerun by every restart) and
/// the survive loop (0x823FC928, message 0x78669743) make the streamer its own provider at that position. Slot 0 for
/// every player of a session, whatever slot it starts in.
fn stream_start(world: &PhysicsWorld, drop_key: Option<u32>, spawn: Vec3) -> Vec3 {
    match drop_key {
        Some(key) => {
            world.starts.iter().find(|s| s.drop_key == key).and_then(|s| s.slot(0)).map_or(Vec3::ZERO, |s| s.0)
        }
        // PORT(choice): a ride without a drop (a map's track, a test ride) streams from its spawn; the game always
        // rides a drop.
        None => spawn,
    }
}

#[cfg(test)]
mod tests {
    use ssx_physics::event::{EventDef, EventType, Rival};
    use ssx_physics::session::tombstones::{OnlineStart, OwnRecord, TOMBSTONE_ENTITIES};

    use super::{builds_event_racers, hands_explore_request, start_drop_runs, start_tombstones};

    /// Every `UI_EventType`, 0 TrickScore … 8 FreeRide.
    fn event_types() -> impl Iterator<Item = EventType> {
        (0..=8).map(|v| EventType::from_raw(v).expect("a UI_EventType"))
    }

    /// A Global Event's ride (game mode 3) runs no `GameMode_StartDrop` (its object's slot +0x2C is `startCompeting`
    /// 0x8242F050): the drop's event of type 1, 7, 6 or 2 gets none of its racers and no explore request; the modes 0,
    /// 1 and 2 (and a ride without a front end) keep the type's, as before.
    #[test]
    fn a_global_event_ride_builds_none_of_the_drop_s_racers() {
        use EventType::*;
        for t in [TrickBots, RaceBots, RaceGhosts, TrickGhosts] {
            for free_ride in [false, true] {
                assert!(!builds_event_racers(Some(3), false, Some(t)), "{t:?} in a Global Event");
                assert!(!hands_explore_request(Some(3), free_ride, Some(t)), "{t:?} in a Global Event");
            }
        }
        for t in event_types() {
            let explore = matches!(t, RaceGhosts | TrickGhosts);
            for mode in [Some(0), Some(1), Some(2), None] {
                assert!(builds_event_racers(mode, false, Some(t)), "{t:?} in game mode {mode:?}");
                assert!(!builds_event_racers(mode, true, Some(t)), "{t:?} live in game mode {mode:?}");
                assert_eq!(hands_explore_request(mode, false, Some(t)), explore, "{t:?} in game mode {mode:?}");
                assert!(!hands_explore_request(mode, true, Some(t)), "{t:?} in a free ride");
            }
            assert!(!builds_event_racers(Some(3), false, Some(t)), "{t:?} in a Global Event");
        }
        assert!(!builds_event_racers(Some(0), false, None), "no event type");
        assert!(start_drop_runs(None) && !start_drop_runs(Some(3)));
    }

    /// A survive event whose two rows end on the first lap.
    fn survive() -> EventDef {
        let row = |score, at: [f32; 3]| Rival {
            starting_idx: 0,
            ghost_id: 1,
            character: 0,
            catchup: 0,
            score,
            tuned_score: u32::MAX,
            lap: 0,
            end_bits: at.map(f32::to_bits),
        };
        EventDef {
            name: "exp_test_survive".into(),
            key: 0,
            drop_key: 0,
            event_type: Some(EventType::SurviveToDeath),
            scripts: Vec::new(),
            rivals: vec![row(900_000, [1.0, 2.0, 3.0]), row(800_000, [4.0, 5.0, 6.0])],
            required_equipment: Vec::new(),
            avalanche_scripts: Vec::new(),
            forced_rider: 0,
            forced_items: [0; 5],
            loadout: None,
            objectives: None,
            message: Default::default(),
            places: None,
            goal: None,
            quick_select: false,
            generated: None,
        }
    }

    /// `GameMode_StartDrop`'s records (0x824800F8, the only caller of `TombstoneMgr_Add` 0x82440478) are the drop's
    /// rows and the player's own: a Global Event's ride adds none of them, a connected one keeping the online manager's
    /// pool and its entities; the other modes add them as before.
    #[test]
    fn a_global_event_ride_adds_none_of_the_drop_s_records() {
        let def = survive();
        let own = OwnRecord { score: 700_000, lap: 0, position: [7.0, 8.0, 9.0], name: "player".into() };
        let online = || Some(OnlineStart { held: Vec::new(), entities: TOMBSTONE_ENTITIES });
        let start_drop = start_drop_runs(Some(3));
        assert!(start_tombstones(Some(&def), start_drop, Some(&own), None).is_none(), "offline");
        let connected = start_tombstones(Some(&def), start_drop, Some(&own), online()).expect("the online pool");
        assert!(connected.pool.is_empty(), "no record: {:?}", connected.pool);
        assert_eq!(connected.entities.len(), TOMBSTONE_ENTITIES);
        for mode in [Some(0), Some(1), Some(2), None] {
            let start_drop = start_drop_runs(mode);
            let offline = start_tombstones(Some(&def), start_drop, Some(&own), None).expect("the records");
            assert_eq!(offline.pool.len(), 3, "two rows and the own record in game mode {mode:?}");
            let connected = start_tombstones(Some(&def), start_drop, Some(&own), online()).expect("the online pool");
            assert_eq!(connected.pool.len(), 3, "game mode {mode:?}, connected");
        }
    }
}
