use super::*;

fn e54aeb82() -> CatchUpCurve {
    let xs = [-50.0, -33.333_336, -16.666_668, 0.0, 16.666_656, 33.333_33, 50.0];
    let ys = [2.0, 2.0, 1.5, 1.2, 1.2, 0.8, 0.5];
    CatchUpCurve { points: xs.into_iter().zip(ys).collect() }
}

#[test]
fn the_curve_passes_its_points_and_holds_its_ends() {
    let c = e54aeb82();
    for &(x, y) in &c.points {
        assert!((c.eval(x) - y).abs() < 1e-6, "{x}: {} vs {y}", c.eval(x));
    }
    assert_eq!(c.eval(-80.0), 2.0);
    assert_eq!(c.eval(120.0), 0.5);
    assert!((c.eval(8.333_328) - 1.206_25).abs() < 1e-5, "{}", c.eval(8.333_328));
}

#[test]
fn the_raw_value_parses() {
    let words: [u32; 21] = [
        0xC248_0000,
        0,
        0x4248_0000,
        0x4000_0000,
        7,
        0xC248_0000,
        0xC205_5557,
        0xC185_5557,
        0,
        0x4185_5552,
        0x4205_5554,
        0x4248_0000,
        0x4248_0000,
        0x4000_0000,
        0x4000_0000,
        0x3FC0_0000,
        0x3F99_999A,
        0x3F99_999A,
        0x3F4C_CCCD,
        0x3F00_0000,
        0x3F00_0000,
    ];
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    let c = CatchUpCurve::from_raw(&bytes).expect("curve");
    assert_eq!(c.points.len(), 7);
    assert_eq!(c.points[0], (-50.0, 2.0));
    assert!((c.points[3].1 - 1.2).abs() < 1e-6 && c.points[6] == (50.0, 0.5));
}

#[test]
fn the_factor_is_clamped_near_the_end_and_one_after_the_finish() {
    let c = e54aeb82();
    assert_eq!(catch_up_factor(Some(&c), -50.0, 900.0, false), 2.0);
    assert_eq!(catch_up_factor(Some(&c), -50.0, 400.0, false), 1.0);
    assert_eq!(catch_up_factor(Some(&c), 50.0, 400.0, false), 0.5);
    assert_eq!(catch_up_factor(Some(&c), 50.0, 900.0, true), 1.0);
    assert_eq!(catch_up_factor(None, 50.0, 900.0, false), 1.0);
    let (d, h) = descent_and_height_left(300.0, -1000.0, 350.0);
    assert_eq!((d, h), (0.0, 1300.0));
    let (d, h) = descent_and_height_left(300.0, -1000.0, -1200.0);
    assert_eq!((d, h), (1300.0, 0.0));
}

#[test]
fn one_random_row_per_rival_character() {
    let row = |ghost_id, character, start| Rival {
        starting_idx: start,
        ghost_id,
        character,
        catchup: CATCHUP_NONE,
        score: 1000 * ghost_id as u32,
        tuned_score: 7,
        lap: 0,
        end_bits: [0; 3],
    };
    let mac = fnv1(b"mac");
    let griff = fnv1(b"griff");
    let rows = [row(1, mac, 1), row(2, mac, 1), row(3, mac, 1), row(4, griff, 2)];
    let mut picks = Vec::new();
    let reqs = bot_requests(
        &[mac, griff],
        &rows,
        |_| true,
        |n| {
            picks.push(n);
            n - 1
        },
    );
    assert_eq!(picks, [3]);
    assert_eq!(reqs.iter().map(|r| (r.ghost_id, r.start_slot)).collect::<Vec<_>>(), [(3, 1), (4, 2)]);
    assert_eq!(reqs.iter().map(|r| r.score).collect::<Vec<_>>(), [3000, 4000]);
    assert!(reqs.iter().all(|r| r.racer_type == 1 && r.collision && r.tint == BOT_TINT));
    let reqs = bot_requests(&[fnv1(b"zoe")], &rows, |c| c != griff, |_| 0);
    assert_eq!(reqs.iter().map(|r| r.ghost_id).collect::<Vec<_>>(), [4]);
    assert_eq!((reqs[0].character, reqs[0].tint), (GENERIC_CHARACTER, GENERIC_TINT));
    assert_eq!((reqs[0].racer_type, reqs[0].catchup, reqs[0].collision, reqs[0].racer_kind), (0, 0, false, 1));
}

#[test]
fn the_query_hands_over_the_bots_velocity_within_reach() {
    let v = Vec3::new(0.3, -0.1, 0.0);
    assert_eq!(ghost_query(true, Vec3::ZERO, v, Vec3::new(0.5, 0.0, 0.5)), Some(v));
    assert_eq!(ghost_query(true, Vec3::ZERO, v, Vec3::new(0.6, 0.0, 0.6)), None);
    assert_eq!(ghost_query(false, Vec3::ZERO, v, Vec3::ZERO), None);
    let mut clock = BotClock::default();
    clock.advance(1.5, None, 1.0 / 30.0);
    clock.advance(1.5, Some(0.5), 1.0 / 30.0);
    assert!((clock.seconds - 0.075).abs() < 1e-6);
}

#[test]
fn the_drawn_clock_moves_on_between_two_updates() {
    let mut clock = BotClock::default();
    let mut last = 0.0;
    for (k, dilation) in [1.0, 1.0, 0.2, 0.2, 0.05, 0.5, 1.0].into_iter().enumerate() {
        let before = clock.seconds;
        clock.advance(1.2, None, dilation / 30.0);
        for behind in [1.0, 0.75, 0.5, 0.25, 0.0] {
            let t = clock.drawn(behind);
            assert!(t >= last - 1e-7, "update {k}: {t} after {last}");
            assert!(t >= before - 1e-7 && t <= clock.seconds + 1e-7);
            last = t;
        }
        assert!((clock.drawn(1.0) - before).abs() < 1e-6, "a whole update behind: the clock before it");
    }
    assert_eq!(clock.drawn(2.0), clock.drawn(1.0), "at most one update behind");
}

#[test]
fn character_keys_name_the_riders() {
    assert_eq!(character_name(0xAFD9_E65D), "alex");
    assert_eq!(character_name(0x3E7E_1256), "mac");
    assert_eq!(character_name(0x405D_C1D5), "zoe");
    assert_eq!(character_name(1), "griff");
}

#[test]
fn playback_time_scale_pulls_to_one_and_avoids() {
    let (s, o) = playback_time_scale(0.5, None);
    assert!((s - 0.6).abs() < 1e-6 && !o);
    assert_eq!(playback_time_scale(0.95, None), (1.0, true));
    assert_eq!(playback_time_scale(1.0, None), (1.0, true));
    let a = AvoidInputs {
        position: Vec3::new(4.0, 0.0, 0.0),
        velocity: Vec3::new(-1.0, 0.0, 0.0),
        player_location: Vec3::ZERO,
        player_velocity: Vec3::new(1.0, 0.0, 0.0),
    };
    let (s, o) = playback_time_scale(1.0, Some(a));
    assert!((s - (1.0 + 1.0 / 3.0)).abs() < 1e-6 && !o, "towards 3 at 1/(1 + 2): {s}");
    let b = AvoidInputs { player_velocity: Vec3::new(-0.2, 0.0, 0.0), velocity: Vec3::new(-1.0, 0.0, 0.0), ..a };
    let (s, _) = playback_time_scale(1.0, Some(b));
    assert!((s - (1.0 - 1.0 / 3.0)).abs() < 1e-6, "towards 0: {s}");
}

#[test]
fn explore_rows_become_racers_of_type_two_in_leaderboard_order() {
    let row = |ghost_id, score| Rival {
        starting_idx: 0,
        ghost_id,
        character: fnv1(b"mac"),
        catchup: CATCHUP_NONE,
        score,
        tuned_score: u32::MAX,
        lap: 0,
        end_bits: [0; 3],
    };
    let mut def = crate::event::EventDef {
        name: "exp_test".into(),
        key: 0,
        drop_key: 0,
        event_type: Some(crate::event::EventType::RaceGhosts),
        scripts: Vec::new(),
        rivals: vec![row(1, 90_000), row(2, 70_000), row(3, 80_000)],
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
    };
    let reqs = explore_requests(&def);
    assert_eq!(reqs.iter().map(|r| r.ghost_id).collect::<Vec<_>>(), [2, 3, 1]);
    assert!(reqs.iter().all(|r| r.racer_type == EXPLORE_RACER_TYPE && !r.collision && r.start_slot == 0));
    def.event_type = Some(crate::event::EventType::TrickGhosts);
    let reqs = explore_requests(&def);
    assert_eq!(reqs.iter().map(|r| r.ghost_id).collect::<Vec<_>>(), [1, 3, 2]);
    let names: Vec<RacerName> = reqs.iter().map(|r| r.name).collect();
    assert_eq!(
        names,
        ["TXT_EXPLORE_GHOST_MEDAL_GOLD", "TXT_EXPLORE_GHOST_MEDAL_SILVER", "TXT_EXPLORE_GHOST_MEDAL_BRONZE"]
            .map(RacerName::Text)
    );
}

#[test]
fn a_free_ride_requests_no_explore_ghosts_and_changes_nothing_else() {
    use crate::event::EventType::{self, *};
    for t in (0..=8).map(|v| EventType::from_raw(v).expect("a UI_EventType")) {
        let event = start_drop_racers(t, false);
        let expected = match t {
            RaceBots | TrickBots => StartDropRacers::Bots,
            RaceGhosts | TrickGhosts => StartDropRacers::ExploreGhosts,
            _ => StartDropRacers::None,
        };
        assert_eq!(event, expected, "{t:?} without the flag");
        let free = start_drop_racers(t, true);
        match t {
            RaceGhosts | TrickGhosts => assert_eq!(free, StartDropRacers::None, "{t:?} in a free ride"),
            _ => assert_eq!(free, event, "{t:?}: the flag changes only the explore ghosts"),
        }
    }
}

#[test]
fn bots_are_named_after_their_characters() {
    let row = |ghost_id, character| Rival {
        starting_idx: 1,
        ghost_id,
        character,
        catchup: CATCHUP_NONE,
        score: 1000,
        tuned_score: u32::MAX,
        lap: 0,
        end_bits: [0; 3],
    };
    let elise = fnv1(b"elise");
    let reqs = bot_requests(&[elise], &[row(1, 77), row(2, elise)], |c| c == elise, |_| 0);
    assert_eq!(
        reqs.iter().map(|r| (r.character, r.name)).collect::<Vec<_>>(),
        [(GENERIC_CHARACTER, RacerName::Character), (elise, RacerName::Character)]
    );
    assert_eq!(reqs.iter().map(|r| r.tint).collect::<Vec<_>>(), [GENERIC_TINT, BOT_TINT]);
}

#[test]
fn a_racer_label_takes_its_tint_swizzled_under_the_fade() {
    assert_eq!(racer_label_colour(BOT_TINT, 1.0), 0xFFF3_B805);
    assert_eq!(racer_label_colour(BOT_TINT, 0.5), 0x7FF3_B805);
    assert_eq!(racer_label_colour(BOT_TINT, 0.0), 0x00F3_B805);
    assert_eq!(racer_label_colour(BOT_TINT, 1.7), 0xFFF3_B805);
    assert_eq!(racer_label_colour(BOT_TINT, -0.2), 0x00F3_B805);
    assert_eq!(racer_label_colour(GENERIC_TINT, 1.0), 0xFF0C_4E50);
}

#[test]
fn a_racers_alpha_is_its_fade_unless_the_game_hides_it() {
    let explore = RacerAlphaInputs { explore: true, ..Default::default() };
    let tour = RacerAlphaInputs::default();
    assert_eq!(racer_alpha(EXPLORE_RACER_TYPE, 0.4, true, explore, false, 33), 0.4);
    assert_eq!(racer_alpha(EXPLORE_RACER_TYPE, 0.4, false, explore, false, 33), 0.0, "+0xB8 clear");
    assert_eq!(racer_alpha(EXPLORE_RACER_TYPE, 0.4, true, explore, false, 0), 0.0, "Explore, no race clock yet");
    assert_eq!(racer_alpha(1, 1.0, false, tour, false, 0), 1.0, "World Tour: no clock term, no gate");
    assert_eq!(racer_alpha(1, 1.0, false, explore, false, 0), 0.0);
    assert_eq!(racer_alpha(1, 1.0, false, explore, false, 1), 1.0);
    let world_off = RacerAlphaInputs { world_render_disabled: true, ..tour };
    assert_eq!(racer_alpha(1, 1.0, true, world_off, true, 5), 0.0, "even a racer in the NIS");
    let outro = RacerAlphaInputs { outro_active: true, ..tour };
    assert_eq!(racer_alpha(1, 1.0, true, outro, false, 5), 0.0, "the outro without the racer");
    assert_eq!(racer_alpha(1, 1.0, true, outro, true, 5), 1.0, "the racer in the outro's NIS");
    assert_eq!(RACER_ALPHA_DRAWN_ABOVE, 1.192_092_9e-7);
    assert_eq!(racer_label_colour(BOT_TINT, racer_alpha(1, 1.0, true, outro, false, 5)), 0x00F3_B805);
}

#[test]
fn the_ghost_managers_latches_follow_the_ready_loop_race_start_and_results() {
    let mut g = GhostLatches::default();
    assert_eq!(g.update(false, false), Some(false), "the intro before the ready loop");
    assert_eq!(g.update(false, true), Some(true), "the ready loop latches");
    assert_eq!(g.update(false, false), Some(true), "and holds after it");
    assert_eq!(g.update(true, false), None);
    assert!(g.hud_list && g.ready_latch);
    assert_eq!(g.update(false, true), None);
    g.on_results();
    assert_eq!(g, GhostLatches::default());
    assert_eq!(g.update(false, false), Some(false), "after the results the explore racers' gate is closed");
    assert_eq!(g.update(false, true), Some(true));
    let mut r = BotRace { ready_gate: true, running: true, ..BotRace::default() };
    r.reset();
    assert!(!r.ready_gate && !r.running);
}

fn own_replay(slot: u32, score: u32) -> ssx_assets::ghosts::GhostReplay {
    let header = ssx_formats::ghost::UserHeader { gamertag: "Rider".into(), gear_flags: 0, score, build: 0 };
    let (times, positions, scores) = (vec![0.0], vec![[0.0; 3]], vec![0.0]);
    ssx_assets::ghosts::GhostReplay { id: slot, header, times, positions, scores, poses: Vec::new(), rejected: 0 }
}

fn medal_bot(id: i32) -> Bot {
    let request = BotRequest { ghost_id: id, ghost_type: GHOST_TYPE_DISC, start_slot: 1, ..own_ghost_request(0) };
    Bot::new(request, None, own_replay(0, 0), None)
}

#[test]
fn a_restart_reloads_the_own_ghost_from_its_slot() {
    let mut race = BotRace { bots: vec![medal_bot(11), medal_bot(22)], ..BotRace::default() };
    assert_eq!(race.own_ghost_slot(), None);
    race.reload_own_ghost(Some(own_replay(3, 1)));
    assert_eq!(race.bots.len(), 2, "no request: nothing is loaded");
    race.add_own_ghost(own_ghost_request(3), own_replay(3, 50_366));
    assert_eq!(race.own_ghost_slot(), Some(3));
    race.reset();
    race.reload_own_ghost(Some(own_replay(3, 141_000)));
    let ids: Vec<(i32, u32)> = race.bots.iter().map(|b| (b.request.ghost_id, b.replay.header.score)).collect();
    assert_eq!(ids, [(3, 141_000), (11, 0), (22, 0)]);
    assert_eq!(race.bots[0].request, own_ghost_request(3));
    race.reload_own_ghost(None);
    assert_eq!(race.bots.iter().map(|b| b.request.ghost_id).collect::<Vec<_>>(), [11, 22]);
    assert_eq!(race.own_ghost_slot(), Some(3), "the request stands");
    race.reload_own_ghost(Some(own_replay(3, 141_000)));
    assert_eq!(race.bots.iter().map(|b| b.request.ghost_id).collect::<Vec<_>>(), [3, 11, 22]);
    let mut race = BotRace { bots: vec![medal_bot(11)], ..BotRace::default() };
    race.request_own_ghost(own_ghost_request(5));
    assert_eq!((race.bots.len(), race.own_ghost_slot()), (1, Some(5)));
    race.reload_own_ghost(Some(own_replay(5, 9_000)));
    assert_eq!(race.bots.iter().map(|b| b.request.ghost_id).collect::<Vec<_>>(), [5, 11]);
}

#[test]
fn the_requests_keep_their_order_whether_the_own_ghost_loaded() {
    let mut race = BotRace { bots: vec![medal_bot(11), medal_bot(22)], ..BotRace::default() };
    let ids = |race: &BotRace| race.requests().iter().map(|r| r.ghost_id).collect::<Vec<_>>();
    let racers = |race: &BotRace| -> Vec<Option<(usize, i32)>> {
        (0..4).map(|k| race.request_racer(k).map(|(i, b)| (i, b.request.ghost_id))).collect()
    };
    assert_eq!(ids(&race), [11, 22]);
    assert_eq!(racers(&race), vec![Some((0, 11)), Some((1, 22)), None, None]);
    race.request_own_ghost(own_ghost_request(3));
    assert_eq!(ids(&race), [3, 11, 22]);
    assert_eq!(racers(&race), vec![None, Some((0, 11)), Some((1, 22)), None]);
    race.reload_own_ghost(Some(own_replay(3, 5)));
    assert_eq!(ids(&race), [3, 11, 22]);
    assert_eq!(racers(&race), vec![Some((0, 3)), Some((1, 11)), Some((2, 22)), None]);
    race.reload_own_ghost(None);
    assert_eq!(ids(&race), [3, 11, 22]);
    assert_eq!(racers(&race), vec![None, Some((0, 11)), Some((1, 22)), None]);
}
