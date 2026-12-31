use std::collections::BTreeMap;

use ssx_physics::session::bots::{Bot, BotRace, BotRequest, RacerName, friend_ghost_request, own_ghost_request};
use ssx_ui::game::hud::billboards::{Ghost, RACER_IDS};

use super::*;

/// A racer of `character` with identity kind `racer_kind` and `name`, whose replay runs 0…1 s.
fn racer(character: u32, racer_kind: u32, name: RacerName) -> Bot {
    let pose = |p: [f32; 3]| ssx_assets::ghosts::GhostPose {
        trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
        trajectory_position: p,
        rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
        translations: [[0.0; 3]; 12],
        flags: 0,
        classic_rig: false,
        velocity: [0.0; 3],
        snow_spray_carving: [0.0; 3],
        snow_spray_speed: 0.0,
        landing_impact: 0.0,
        snow_coverage: 0.0,
        snow_coverage_code: 0,
        depth_below_snow: 0.0,
        velocity_code: 0,
        ground_normal: [0.0; 3],
    };
    let header = ssx_formats::ghost::UserHeader { gamertag: "Rider".into(), gear_flags: 0, score: 0, build: 0 };
    let (times, positions) = (vec![0.0, 1.0], vec![[0.0; 3], [10.0, 0.0, 0.0]]);
    let track = |samples| ssx_assets::ghosts::Track { times: times.clone(), samples };
    let replay = ssx_assets::ghosts::GhostReplay {
        id: 1,
        header,
        gmpy: ssx_assets::ghosts::Track { times: times.clone(), samples: positions.iter().map(|&p| pose(p)).collect() },
        posi: track(positions),
        scor: ssx_assets::ghosts::Track { times: times.clone(), samples: vec![0.0; 2] },
    };
    let request = BotRequest { character, racer_kind, name, ..own_ghost_request(0) };
    Bot::new(request, None, replay, None, None)
}

fn ghost(id: u64) -> Ghost {
    Ghost { id, name: format!("ghost {id:x}"), colour: 0xFF05_B8F3, position: [0.0; 3] }
}

/// Premise (round darkview1): each racer of the session is one rider of the frame. The HUD's ghost list names the same
/// racers (`RACER_IDS` + index) and a network session's riders (`0x40000001` + number) under its own ids, so the frame
/// reads it only when the session has no racers (each race rival was listed twice); a removed racer is not listed; each
/// racer is shown as the game draws it.
#[test]
fn each_racer_is_one_rider_shown_as_the_game_draws_it() {
    let mut race = BotRace {
        bots: vec![
            racer(11, 1, RacerName::Character),
            racer(22, 1, RacerName::Text("TXT_MEDAL_GOLD")),
            racer(33, 1, RacerName::Character),
        ],
        ..BotRace::default()
    };
    race.bots[2].removed = true;
    let riders = racer_riders(&race, |_| None, |k| k == 0);
    let listed: Vec<(u64, &str, bool)> = riders.iter().map(|r| (r.key, r.name.as_str(), r.shown)).collect();
    assert_eq!(listed, [(BOT_KEYS, "Rival 1", true), (BOT_KEYS + 1, "Rival 2", false)]);
    assert!(riders.iter().all(|r| r.local.is_none()));
    // the HUD's list holds the same racers and a live racer: nothing more is listed
    let hud = [ghost(RACER_IDS), ghost(RACER_IDS + 1), ghost(0x4000_0003)];
    assert!(hud_ghost_riders(true, Some(&hud)).is_empty());
    // without racers it is the viewer's holograms the renderer draws: each once, shown
    let holograms = [ghost(0xABCD), ghost(0xABCD), ghost(0x1234)];
    let listed: Vec<(u64, bool)> = hud_ghost_riders(false, Some(&holograms)).iter().map(|r| (r.key, r.shown)).collect();
    assert_eq!(listed, [(GHOST_KEYS | 0xABCD, true), (GHOST_KEYS | 0x1234, true)]);
    assert!(hud_ghost_riders(false, None).is_empty());
}

/// Premise: a racer is named as the race leaderboard names it (0x824CB548), so the standings' rows find their riders:
/// identity kind 1 by its character's title whatever its request's name (an Explore medal ghost's label is its medal,
/// its leaderboard row its character), the own ghost and a friend's (kind 2) by their request's name.
#[test]
fn a_racer_is_named_as_the_race_leaderboard_names_it() {
    let titles: BTreeMap<u32, String> = [(11, "TXT_RIDER_MAC_NAME".to_string())].into();
    let medal = racer(11, 1, RacerName::Text("TXT_MEDAL_GOLD"));
    assert_eq!(leaderboard_key(&medal, Some(&titles)), Some(LeaderboardName::Text("TXT_RIDER_MAC_NAME")));
    let own = Bot::new(own_ghost_request(0), None, racer(0, 0, RacerName::Character).replay, None, None);
    assert_eq!(leaderboard_key(&own, Some(&titles)), Some(LeaderboardName::Text("TXT_PERSONAL_BEST")));
    let request = friend_ghost_request(41, "anna".into());
    let friend = Bot::new(request, None, racer(0, 0, RacerName::Character).replay, None, None);
    assert_eq!(leaderboard_key(&friend, Some(&titles)), Some(LeaderboardName::Player("anna")));
    assert_eq!(leaderboard_key(&racer(99, 1, RacerName::Character), Some(&titles)), None);
    assert_eq!(leaderboard_key(&medal, None), None);
}
