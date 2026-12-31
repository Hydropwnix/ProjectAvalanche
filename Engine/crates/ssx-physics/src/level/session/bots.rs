//! Bots: the rivals of the `RaceBots` / `TrickBots` events (`Docs/research/bots.md`): replays of recorded runs
//! (`GameMode_BuildBotRequests` 0x8247EC00, one random `ghostdb.csv` row per rival character), played on a catch-up
//! clock (`GhostManager_FeedPlayback` 0x824B5E50, [`catch_up_factor`]) as `BotSnowboarderRef`s (0x82503940) with a
//! collision query on the player (`QueryTask_Ghost_PlayerCollision`, [`ghost_query`]; the bounce 0x82CE1A40).

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use glam::Vec3;
use ssx_formats::attrib::collection::{self, FieldData};
use ssx_formats::attrib::{Value, Vault, fnv1};
use ssx_formats::vmx;

use ssx_assets::career::random::GameRandom;

use crate::event::Rival;

/// The `bot_catchup` class and its curve field (`TCBSpline8Variable`, `[0x837F1004]` / `[0x837F1008]`).
pub const CLASS_BOT_CATCHUP: u32 = fnv1(b"bot_catchup");
pub const FIELD_CATCHUP_CURVE: u32 = 0xFC3D_2D7F;
/// The catch-up key of most rows: `none` (factor 1 everywhere).
pub const CATCHUP_NONE: u32 = fnv1(b"none");
/// `ui_drop`'s rival characters (`ClassRefSpec_character`, ≤ 5; `[0x83840538]`).
pub const FIELD_UI_DROP_RIVAL_CHARACTERS: u32 = 0xC211_FF58;
/// The `character` class (a row whose character is none of its records is a generic row, 0x8247E7C0).
pub const CLASS_CHARACTER: u32 = fnv1(b"character");
/// The `ui_drop` class.
pub const CLASS_UI_DROP: u32 = fnv1(b"ui_drop");
/// A bot request's tint (+0x74 = `[0x837E6FA8]`, 0x8247EDE0): the explore ghosts' too.
pub const BOT_TINT: u32 = 0xFF05_B8F3;
/// The generic row's request (0x8247EF48…): `griff` (hash at 0x82024514, by `thunk_FUN_82B95C80`; the flow's bot list
/// 0x825790C8 and the HUD 0x824CB548 use it) with the tint `[0x837E6FA4]`.
pub const GENERIC_CHARACTER: u32 = fnv1(b"griff");
pub const GENERIC_TINT: u32 = 0xFF50_4E0C;
/// Within this height above the end the factor is clamped to [0, 1] (`[0x8202E7FC]`, 0x82ACDB98).
pub const CATCHUP_CLAMP_HEIGHT: f32 = 500.0;
/// `QueryTask_Ghost_PlayerCollision`'s distance filter (m, `anim_all.cba`).
pub const GHOST_COLLISION_DISTANCE: f32 = 0.75;

/// A `bot_catchup` curve: the points `(x, y)` the racer's `IRaceInterface` +0x64 (0x82ACDCA8) copies, stored as the
/// setter stores them (+0x58: `(y, x)` pairs, the count at +0xA8, the closed byte +0xB0 cleared at 0x82ACDCF4). Only a
/// curve whose evaluation stays finite exists
/// ([`ssx_assets::content::data::vault_records::check_catchup_points`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CatchUpCurve {
    points: Vec<(f32, f32)>,
}

impl CatchUpCurve {
    /// The curve of `points` (1 to 8), refused (with the reason) when its evaluation could overflow or depend on the
    /// search's cached index: xs strictly rising and within ±`MAX_CATCHUP_X`, ys within ±`MAX_CATCHUP_Y`.
    pub fn new(points: Vec<(f32, f32)>) -> Result<Self, String> {
        if points.is_empty() || points.len() > 8 {
            return Err(format!("{} points (1 to the struct's 8)", points.len()));
        }
        ssx_assets::content::data::vault_records::check_catchup_points(&points)?;
        Ok(Self { points })
    }

    /// The `TCBSpline8Variable` value: 4 header floats, the count (+0x10), 8 xs (+0x14), 8 ys (+0x34), big-endian;
    /// `None` for a count of 0 (no curve: the setter clears +0x54) or past 8, and for a curve [`Self::new`] refuses.
    pub fn from_raw(b: &[u8]) -> Option<Self> {
        let f = |o: usize| b.get(o..o + 4).map(|w| f32::from_be_bytes([w[0], w[1], w[2], w[3]]));
        let n = u32::from_be_bytes(b.get(0x10..0x14)?.try_into().ok()?) as usize;
        if n == 0 || n > 8 {
            return None;
        }
        let points = (0..n).map(|k| Some((f(0x14 + 4 * k)?, f(0x34 + 4 * k)?))).collect::<Option<Vec<_>>>()?;
        Self::new(points).ok()
    }

    /// The points `(x, y)`.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    /// The curve at `x`, as `FUN_82ACE7B0` evaluates it (not closed). Its search `FUN_82ACE5B8`: `!(x > x₀)` (a NaN
    /// included) gives y₀ and −1 (no evaluation); else the first point k with `x < x_k` (the console walks from the
    /// index it cached at +0x54, the same point for rising xs); none gives the last y. Then Catmull-Rom on
    /// p₋ = p[k−2] (p[0] for k = 1), p₀ = p[k−1], p₁ = p[k], p₂ = p[k+1] (p[k] at the last), each operation one
    /// single rounding as written at 0x82ACE824…0x82ACE898 (constants 0.5 `[0x820083EC]`, 2 `[0x8200740C]`, 3
    /// `[0x8201E82C]`, 1 `[0x82007418]`).
    pub fn eval(&self, x: f32) -> f32 {
        let p = &self.points;
        let n = p.len();
        if x.partial_cmp(&p[0].0) != Some(std::cmp::Ordering::Greater) {
            return p[0].1;
        }
        let Some(k) = p.iter().position(|q| x < q.0) else { return p[n - 1].1 };
        let ((_, ym), (x0, y0), (x1, y1), (_, y2)) = (p[k.saturating_sub(2)], p[k - 1], p[k], p[(k + 1).min(n - 1)]);
        let t = (x - x0) / (x1 - x0);
        let m1 = (y2 - y0) * 0.5;
        let m0 = (y1 - ym) * 0.5;
        let t2 = t * t;
        let a = -t.mul_add(2.0, -3.0);
        let t3 = t2 * t;
        let t2x3 = t2 * 3.0;
        let ay1 = a * y1;
        let h10 = -t2.mul_add(2.0, -t3);
        let h11 = t3 - t2;
        let h00 = t3.mul_add(2.0, -t2x3);
        let ay1t = ay1 * t;
        let h10 = h10 + t;
        let m1h11 = m1 * h11;
        let h00 = h00 + 1.0;
        let r = h10.mul_add(m0, m1h11);
        let r = h00.mul_add(y0, r);
        ay1t.mul_add(t, r)
    }
}

/// `IRaceInterface` +0x68 (0x82ACDB28): 1 without a curve or once finished, else the curve at the descent lead
/// (+0x10); within [`CATCHUP_CLAMP_HEIGHT`] of the end (+0x14 below it, `fcmpu` + `bge`: a NaN height is not below)
/// held to [0, 1] by two `fsel` ([`held_to_unit`]). Farther from the end the curve's value is the factor as it is
/// (`fmr f1,f31` at 0x82ACDBC0; finite for every curve [`CatchUpCurve::new`] takes).
pub fn catch_up_factor(curve: Option<&CatchUpCurve>, lead: f32, height_left: f32, finished: bool) -> f32 {
    let f = match curve {
        Some(c) if !finished => c.eval(lead),
        _ => 1.0,
    };
    if height_left < CATCHUP_CLAMP_HEIGHT { held_to_unit(f) } else { f }
}

/// `f` held to [0, 1] as 0x82ACDBA4…0x82ACDBB8 holds it: `f' = fsel(−f, 0, f)`, then `fsel(1 − f', f', 1)` (`fsel(a,
/// b, c)` = `a ≥ 0 ? b : c`, a NaN `a` choosing `c`): a NaN gives 1, −0 gives +0.
fn held_to_unit(f: f32) -> f32 {
    let fsel = |a: f32, b: f32, c: f32| if a >= 0.0 { b } else { c };
    let f = fsel(-f, 0.0, f);
    fsel(1.0 - f, f, 1.0)
}

/// A height's descent and height left on a course (`bot_race`'s lines): what the score manager keeps per racer
/// (0x824CC250, `events.md` §3: +0x0C and +0x14) for heights that are numbers; its own clamp, a NaN included, is
/// `crate::event::racer_course_inputs`, which the racers' catch-up reads.
pub fn descent_and_height_left(start_y: f32, end_y: f32, y: f32) -> (f32, f32) {
    let range = start_y - end_y;
    ((start_y - y).max(0.0).min(range), (y - end_y).max(0.0).min(range))
}

/// One bot request (`GameMode_BuildBotRequests` 0x8247EC00): replay, start slot, character, catch-up key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotRequest {
    /// +0x8C: the replay's id — a disc ghost's run, the save's ghost slot or a Locker content id
    /// ([`Self::ghost_type`]).
    pub ghost_id: i32,
    /// +0x88: where the replay comes from: [`GHOST_TYPE_DISC`], [`GHOST_TYPE_SAVED`] or [`GHOST_TYPE_FRIEND`].
    pub ghost_type: u32,
    /// The drop's start slot (`startingidx`; slot 0 is the player's).
    pub start_slot: i32,
    pub character: u32,
    /// +0x78: the `bot_catchup` key; 0 (the generic row's) names no curve, so the factor stays 1.
    pub catchup: u32,
    /// The racer type (+0x7C): 1 = the character's own game object, a `BotSnowboarderRef`; 0 = the `ghost_gameobject`
    /// hologram, a `GhostSnowboarderRef` (the generic row's, the own ghost's).
    pub racer_type: u32,
    /// +0x80, the racer's second word (info +0x8C → record +0x1888): its identity kind ([`Self::identity_kind`]).
    pub racer_kind: u32,
    /// +0x85: `BLN_EnableGhostCollision`.
    pub collision: bool,
    pub tint: u32,
    /// The row's recorded `score` (the entry's +4, 0x8247ED74; 0x824B6648 keeps the raw score there): the flow's
    /// bot list ([`BotRace::scores`]).
    pub score: u32,
    /// The request's name (+0x00), the racer's `HUD_GhostList` label ([`RacerName`]).
    pub name: RacerName,
}

/// +0x88 of a disc ghost: `data\common\ghosts\%u.bin` (`GhostCache_LoadDiscGhost` 0x8253EB68).
pub const GHOST_TYPE_DISC: u32 = 5;
/// +0x88 of the player's own ghost: a slot of the `ssxvghosts` save (`GhostCache_Update` 0x8244E0A0 → the console
/// group's slot load; `Docs/file-formats/save.md` §8).
pub const GHOST_TYPE_SAVED: u32 = 4;
/// +0x88 of a friend's ghost: the Locker's content type 1 (`explore_ghost`), fetched by the ghost cache's miss
/// 0x8253F9C0 (`ridernet-boards.md` §12.5); +0x8C is the content id the friend's board row names.
pub const GHOST_TYPE_FRIEND: u32 = 1;

impl BotRequest {
    /// The identity kind `Racers_Activate` 0x82501438 hands the racer's entity (0x8250150C…0x82501534, vt+0x20 at
    /// 0x825018A0: the component's +0x170, `FUN_82ABCB78`): +0x80 1 → 1, 2 → 3, anything else → 2.
    /// `ScoreManager_CollectRivals` 0x824CDFC0 takes the kinds 1 and 2 (read back through 0x351E0D7A vt+8,
    /// `FUN_82ABCCE0`), and the race leaderboard names kind 1 by its character, kinds 2 / 3 as players (0x824CB548).
    pub fn identity_kind(&self) -> u32 {
        match self.racer_kind {
            1 => 1,
            2 => 3,
            _ => 2,
        }
    }

    /// The racer is one of the score manager's rivals (`ScoreManager_CollectRivals`: identity kind 1 or 2).
    pub fn is_rival(&self) -> bool {
        matches!(self.identity_kind(), 1 | 2)
    }
}

/// A racer request's name (+0x00): `GhostCache_RequestToInfo` 0x8253EA88 copies it to the info (+0x00, 0x8253EAD0…
/// 0x8253EAE0), `GhostManager_AddGhostReplay` 0x824B7320 hands it to the slot (`GhostManager_CreateGhostSlot`
/// 0x824B7050 → record +0x17F4, 0x824B7228…0x824B725C), and `Racers_Activate` 0x82501438 gives it to the racer
/// entity's 0x3D4D6AFE interface (vt+0x10, 0x82501670…0x82501688), whose vt+0x14 `HUD_GhostList` 0x8253C7C8 shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RacerName {
    /// The request character's `TXT_RIDER_*_NAME` (attribute 0xC068AC7B) localised: a bot's (0x8247ED8C…0x8247EEB0;
    /// the generic row's, `griff`'s, 0x8247EFE4…0x8247F070).
    Character,
    /// This text id localised: an explore racer's medal by its place on the ghost board (0x82480A80…0x82480B7C,
    /// table 0x820243C4: [`ssx_assets::ghosts::MEDAL_LABELS`]); the own ghost's `TXT_PERSONAL_BEST`
    /// ([`own_ghost_request`]).
    Text(&'static str),
    /// A player's name as it is, not localised: a friend's ghost, whose request takes the picked board row's name
    /// (`FUN_82487D70` copies the row's +0x2C for a row of any kind but 2, 0x82487DBC; [`friend_ghost_request`]).
    Player(String),
}

/// A racer's `HUD_GhostList` colour (ARGB, the entity's 0x3D4D6AFE vt+0x1C): `Racer_SetTint` 0x824FD6A0 packs the
/// request's tint word (record +0x189C ← info +0x7C ← request +0x74: 0x824B7274 `stw r9,0x188c(r28)` with r28 =
/// record+0x10 from 0x824B7224) as bytes 3, 2, 1 under the alpha
/// `⌊clamp(alpha, 0, 1)·255⌋` (`fctidz`, 0x824FD808…0x824FD86C); `alpha` is `Racers_UpdateFade` 0x82501BA0's (the
/// fade for the racer types 0 / 2, else 1, zeroed by [`racer_alpha`]).
pub fn racer_label_colour(tint: u32, alpha: f32) -> u32 {
    let [_, b1, b2, b3] = tint.to_be_bytes();
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    a << 24 | u32::from(b3) << 16 | u32::from(b2) << 8 | u32::from(b1)
}

/// What `Racers_UpdateFade` 0x82501BA0 reads besides each racer's own state: the racers manager's +0xB8, the player's game
/// state (the ghost manager's +0x1DC, `Entity_GetGameStateValues` of the group 0xF72365AC "Player1"'s first entity, bound by
/// 0x824B93B8; ids of the table 0x82130BE4) and the game mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RacerAlphaInputs {
    /// The racers manager's +0xB8 ([`BotRace::ready_gate`], 0x82502168…0x82502194).
    pub ready_gate: bool,
    /// The player's `BLN_DisableWorldRender` (id 0x65, vt+0xC at 0x82501C08…0x82501C1C).
    pub world_render_disabled: bool,
    /// The player's `BLN_NisOutroActive` (id 0x84, 0x82501C20…0x82501C3C).
    pub outro_active: bool,
    /// The game mode (`FUN_825775C0`: the flow manager's +0x10734) is 0, Explore (0x82501C40…0x82501C6C).
    pub explore: bool,
}

/// A racer of this alpha or less is not drawn: `Racer_SetTint` 0x824FD6A0 hands `¬(−ε ≤ α ≤ ε)` (`[0x82035EFC]` /
/// `[0x82030108]`, 0x824FD768…0x824FD7AC) to the render interface 0x992F2472's slot 0x14 (0x8298D028: the render
/// object's +0x50), which `GameObjectEntity_RenderObjState` 0x829C84D8 copies to the render state's +4
/// (0x829C84FC…0x829C851C); the object's update 0x829CA1B8 keeps its +0xC8 clear while that is 0 (0x829CA1E8…
/// 0x829CA21C) and its pass draw 0x829CA5B8 then draws nothing (0x829CA5C8…0x829CA608).
pub const RACER_ALPHA_DRAWN_ABOVE: f32 = f32::from_bits(0x3400_0000);

/// `Racers_UpdateFade` 0x82501BA0's alpha of one racer (the `f29` it hands `Racer_SetTint` 0x824FD6A0 at
/// 0x82502230…0x82502244): `fade` is its type's (types 0 / 2 the fade, the far and off-screen fades; any other type
/// 1, 0x82501FAC…0x82501FF0); then
/// * type 2: 0 while the racers manager's +0xB8 ([`RacerAlphaInputs::ready_gate`]) is clear (0x82502168…0x82502194);
/// * every type: 0 while the player's `BLN_DisableWorldRender` holds, or its `BLN_NisOutroActive` holds and the racer's
///   own `BLN_NisActive` (id 0x83, its pool entry's game state +0x1C, vt+0xC at 0x82502198…0x825021B4) does not
///   (0x825021C0…0x825021E0);
/// * in Explore: 0 while the racer's `IRaceInterface` (vtable 0x821332E8, its pool entry's +8) +0x28 is 0
///   (0x825021E4…0x82502210; vt+0x24 = 0x82ACDA50): the race clock in ms the score manager writes each update for its
///   unfinished racers ([`crate::event::RacerProgress::clock_ms`]).
pub fn racer_alpha(racer_type: u32, fade: f32, inputs: RacerAlphaInputs, in_nis: bool, clock_ms: u32) -> f32 {
    let gated = racer_type == EXPLORE_RACER_TYPE && !inputs.ready_gate;
    let player = inputs.world_render_disabled || (inputs.outro_active && !in_nis);
    let waiting = inputs.explore && clock_ms == 0;
    if gated || player || waiting { 0.0 } else { fade }
}

/// The rows a bot event's racers are drawn from (0x8247E7C0): one random generic row (`griff`'s request), then one
/// random row per rival character; `pick(n)` = `GlobalRandom_Below(n)`.
///
/// `GameMode_BuildBotRequests` 0x8247EC00 builds a character's row (0x8247EDD8…0x8247EE58) with the row's catch-up
/// (+0x78), racer type 1 (+0x7C: the character's game object, a `BotSnowboarderRef`) and the ghost collision (+0x85 = 1),
/// and lists the character's game object for the racers' pool (0x8247EEC0…0x8247EF2C → the racers manager 0x82435B28);
/// the generic row (0x8247EF48…0x8247EFB4) gets catch-up 0 (+0x78), racer type 0 (+0x7C: the `ghost_gameobject`
/// hologram, a `GhostSnowboarderRef`, `Racers_Activate` 0x82501438 / `Racers_SpawnEntities` 0x82503940), no ghost
/// collision (+0x85 = 0) and no pool entry; both +0x80 = 1 and +0x84 = 1.
pub fn bot_requests(
    rival_characters: &[u32],
    rows: &[Rival],
    known: impl Fn(u32) -> bool,
    mut pick: impl FnMut(usize) -> usize,
) -> Vec<BotRequest> {
    let mut chosen = Vec::new();
    let mut take = |cands: Vec<&Rival>, chosen: &mut Vec<Rival>| match cands.len() {
        0 => {}
        1 => chosen.push(*cands[0]),
        n => chosen.push(*cands[pick(n).min(n - 1)]),
    };
    take(rows.iter().filter(|r| !known(r.character)).collect(), &mut chosen);
    for &c in rival_characters {
        take(rows.iter().filter(|r| r.character == c).collect(), &mut chosen);
    }
    chosen
        .into_iter()
        .map(|r| {
            let generic = !known(r.character);
            BotRequest {
                ghost_id: r.ghost_id,
                ghost_type: GHOST_TYPE_DISC,
                start_slot: r.starting_idx,
                character: if generic { GENERIC_CHARACTER } else { r.character },
                catchup: if generic { 0 } else { r.catchup },
                racer_type: if generic { 0 } else { 1 },
                racer_kind: 1,
                collision: !generic,
                tint: if generic { GENERIC_TINT } else { BOT_TINT },
                score: r.score,
                name: RacerName::Character,
            }
        })
        .collect()
}

/// The racers `GameMode_StartDrop` requests for a drop ([`start_drop_racers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartDropRacers {
    /// `GameMode_BuildBotRequests` (retail 0x8247EC00, TU2 0x824479E8): [`bot_requests`].
    Bots,
    /// `GameMode_BuildExploreGhostRequests` (retail 0x82480840, TU2 0x82449640): [`explore_requests`].
    ExploreGhosts,
    /// No racer request (the other types take the records' branch, retail 0x824800F8 / TU2 0x82448EF8:
    /// `crate::session::tombstones`).
    None,
}

/// The racers `GameMode_StartDrop` (retail 0x82483248; the title update's twin TU2 0x8244C048) requests by the drop's
/// event type: the types 7 / 1 the bots, the types 6 / 2 the explore ghosts, any other type none. TU2 reads the flow's
/// Freeride flag (+0x10774, `free_ride`) on the explore branch alone (0x8244C194…0x8244C1A8): set, the explore-ghost
/// builder is skipped and no racer is requested; the bots' branch (0x8244C144…0x8244C164 → 0x8244C1E0) and the
/// records' (0x8244C1BC) do not read it. `GameMode_LoadGhostRequests` (TU2 0x82447F98) then loads what was requested.
pub fn start_drop_racers(event_type: crate::event::EventType, free_ride: bool) -> StartDropRacers {
    use crate::event::EventType;
    match event_type {
        EventType::RaceBots | EventType::TrickBots => StartDropRacers::Bots,
        EventType::RaceGhosts | EventType::TrickGhosts if !free_ride => StartDropRacers::ExploreGhosts,
        _ => StartDropRacers::None,
    }
}

/// The flow manager's game mode of a Global Event's ride (`FlowManager_SetGameMode` 0x8257B450, the flow's +0x10734):
/// the FE meta manager's mode object 3 (`FMMetaManager+0xF4C`, constructor 0x8242F708 stored at 0x8239B8F0) is the
/// live-event manager.
pub const GLOBAL_EVENT_GAME_MODE: i64 = 3;

/// Whether `GameMode_StartDrop` (retail 0x82483248, TU2 0x8244C048) starts a ride of the flow manager's game mode
/// `game_mode`. The ride tick 0x8239A550 calls slot +0x2C of the current mode's object once (0x8239A5F8…0x8239A600;
/// the object `*(FMMetaManager + 0xF40 + 4·mode)`, 0x823833A8), and only the tables of the modes 0, 1 and 2 hold
/// `GameMode_StartDrop` there (0x82024734, 0x82028824, and mode 2's stub 0x824BE688 `b 0x82483248` at 0x8202CFAC; TU2
/// 0x8202422C, 0x8202754C, the stub 0x824885D8 at 0x8202CE14). Game mode 3's object, the live-event manager (table
/// 0x8201E838; TU2 constructor 0x82401F38, table 0x8201E1E0), has `startCompeting` 0x8242F050 there (TU2 0x82401610):
/// a Global Event's ride requests none of the drop's event's racers ([`start_drop_racers`]: `GameMode_BuildBotRequests`
/// 0x8247EC00 and `GameMode_BuildExploreGhostRequests` 0x82480840, one caller each, both in `GameMode_StartDrop`),
/// loads none (`GameMode_LoadGhostRequests` 0x8247F1B0, one caller 0x824833CC) and adds none of its records (0x824800F8,
/// one caller 0x824833A4, the only caller of `TombstoneMgr_Add` 0x82440478: `crate::session::tombstones`).
// Docs/research/ridernet/r12i-x41-ge-ride-mode-slots.md §5
pub fn start_drop_runs(game_mode: i64) -> bool {
    game_mode != GLOBAL_EVENT_GAME_MODE
}

/// The racer type of the explore ghosts' requests (`GameMode_BuildExploreGhostRequests` 0x82480840: 0x82480BA4,
/// 0x824809E4), read by `Racers_Activate` 0x82501438 and `Racers_UpdateFade` 0x82501BA0 (0x82501FB8).
pub const EXPLORE_RACER_TYPE: u32 = 2;

/// The rival requests of an explore event (`GameMode_BuildExploreGhostRequests` 0x82480840 over every entry of the
/// ghost leaderboard, 0x8247FD18 → 0x8250CB68: [`crate::event::EventDef::ghost_board`]): a type-5 disc ghost per
/// entry (a padding entry's ghost id −1, start slot 0, `mac`), racer type [`EXPLORE_RACER_TYPE`], no ghost collision
/// (0x82480A5C). `score` is the row's (0 for padding); [`BotRace::for_event`] hands these requests no scores.
pub fn explore_requests(def: &crate::event::EventDef) -> Vec<BotRequest> {
    def.ghost_board()
        .into_iter()
        .zip(ssx_assets::ghosts::MEDAL_LABELS)
        .map(|(g, medal)| {
            let row = g.row.and_then(|i| def.rivals.get(i));
            BotRequest {
                ghost_id: row.map_or(-1, |r| r.ghost_id),
                ghost_type: GHOST_TYPE_DISC,
                start_slot: row.map_or(0, |r| r.starting_idx),
                character: g.character,
                catchup: row.map_or(0, |r| r.catchup),
                racer_type: EXPLORE_RACER_TYPE,
                racer_kind: 1,
                collision: false,
                tint: BOT_TINT,
                score: row.map_or(0, |r| r.score),
                name: RacerName::Text(medal),
            }
        })
        .collect()
}

/// The own ghost's request character (+0x70 = `[0x838C6AE0]`, the hash of "elise" by its static initialiser
/// 0x83695648); its racer is the `ghost_gameobject` hologram, which no character dresses.
pub const OWN_GHOST_CHARACTER: u32 = fnv1(b"elise");

/// The drop screen's own row as a racer request (`FUN_82480D70`: the request at r1+0x90, 0x82480FCC…0x82481048, kept as
/// UI value 0x85 at 0x824814C0) for the player's saved ghost `slot` (the row's type 4 / slot, +0x88): the generic
/// tint 0xFF504E0C (`[0x837E6FA4]`), no catch-up, racer type 0 (the `GhostSnowboarderRef` hologram, `Racers_Activate`
/// 0x82501438), +0x80 = 0 (identity kind 2: a rival, named as a player), no collision (+0x85), the start-slot flag
/// (+0x84) with the start pose `GameMode_BuildExploreGhostRequests` 0x82480840 copies from the drop's slot table at
/// +0xF0 + 0x10 (0x82480908…0x82480928: slot 0), named `TXT_PERSONAL_BEST`: `FUN_82487D70` gives the own row's request
/// the gamertag, which the drop screen replaces for a picked row of kind 2 (0x824810B0…0x824810FC; the console's HUD
/// labels the hologram "Personal Best", Xenia 2026-11-15).
pub fn own_ghost_request(slot: usize) -> BotRequest {
    BotRequest {
        ghost_id: i32::try_from(slot).unwrap_or(-1),
        ghost_type: GHOST_TYPE_SAVED,
        start_slot: 0,
        character: OWN_GHOST_CHARACTER,
        catchup: 0,
        racer_type: 0,
        racer_kind: 0,
        collision: false,
        tint: GENERIC_TINT,
        score: 0,
        name: RacerName::Text("TXT_PERSONAL_BEST"),
    }
}

/// The drop screen's picked friend row as a racer request (`FUN_82480D70`, the same request at r1+0x90 as
/// [`own_ghost_request`]'s, 0x82480FCC…0x82481048: the tint, no catch-up, racer type 0, +0x80 = 0, no collision, the
/// start-slot flag): the row's ghost type 1 and content id `ghost` at +0x88 / +0x8C (`std r9,0x118(r1)` at 0x82481040,
/// the row's pair) and its `name` at +0x00 (`FUN_82487D70` 0x82487DBC: the row's name for a row of kind 1; only a row
/// of kind 2 is renamed `TXT_PERSONAL_BEST`, 0x824810B0…0x824810FC).
pub fn friend_ghost_request(ghost: i32, name: String) -> BotRequest {
    BotRequest { ghost_id: ghost, ghost_type: GHOST_TYPE_FRIEND, name: RacerName::Player(name), ..own_ghost_request(0) }
}

/// A bot's replay clock, the slot's +0x78 (`GhostManager_FeedPlayback` 0x824B5E50; started at 0 by the race start,
/// `GhostManager_StartPlayback` 0x824B5D98).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BotClock {
    pub seconds: f32,
}

impl BotClock {
    /// One feed: `+0x78 = speed · dt + +0x78` with one rounding (`fmadds f1,f31,f30,f0` at 0x824B5F94), `dt` the ghost
    /// feed's (`FUN_824BBAE8`: the change of UI 0xFC's milliseconds × 0.001, [`crate::session::recorder::GhostRecorder::feed`]).
    pub fn advance(&mut self, speed: f32, dt_s: f32) {
        self.seconds = speed.mul_add(dt_s, self.seconds);
    }
}

/// What `BLNX_ShouldAvoidPlayer`'s branch reads (0x82C6558C…0x82C6569C): of the racer's pose (`FUN_83186840`) the
/// trajectory position (rig set +0x44 word 2, +0x20: `lvx128` 0x82C6564C) and the `DeltaTrajectory` set's
/// `deltaTranslation` (rig set +0x58 word 2, +0x30: `lvx128` 0x82C65698, [`PLAYBACK_DELTA_TRANSLATION`]), and the relayed
/// player's location and velocity (`d` = position − location, `w` = delta − velocity: `vsubfp128` 0x82C65650 /
/// 0x82C6569C).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvoidInputs {
    pub position: Vec3,
    pub delta_translation: Vec3,
    pub player_location: Vec3,
    pub player_velocity: Vec3,
}

/// The racer pose's `deltaTranslation` (the `DeltaTrajectory` set at rig +0x58, word 2, slot +0x30) when the rewind
/// playback's avoid branch reads it: zero. The ghost's `SOM_Game` column (`GhostSnowboarderAnimatable`, the cells
/// 4·42 + op set: ops 1 3 5 6 12 14 16 17 18 21 22 27 28…31 36 38) runs the playback (op 14) before `ControllerUpdate`
/// (16), where `RewindController_RiderPose` 0x82C786B8 sets the slot to `conj(Q)·(P_block − P)` (handle slot 3 of
/// 0x82B7C6A0 at 0x82C787E0, the set-DOF command 0x82DD5528 at 0x82C78930, its kernel 0x82DC5EE0), and
/// `RigOpListUpdate_Character` (18, the job on the actor pose `FUN_83186840`: 0x82DF2884), whose `DeltaTrajectory` op
/// (list op 1, no enable key; its binding 0x82D655C0 takes the same rig word, 0x82D65668…0x82D65684) applies it to the
/// trajectory and zeroes it on either branch (`stvx128 v125,0,r27` at 0x82DA8BC0, `vspltisw128 v125,0` at 0x82DA8780 /
/// 0x82DA8920). No asset of the disc's 92 animation bundles names the slot (the set is named only by the rigs' layouts,
/// blend masks, that op and `VelocityFilter`'s `velocity` / `angularVelocity`), and every other store found that
/// targets the record writes zero (X42 §5: 0x8351ECFC, 0x82EB4AF8, 0x82EC5AA8, 0x82EC6C00).
pub const PLAYBACK_DELTA_TRANSLATION: Vec3 = Vec3::ZERO;

/// `RewindPlayback_GhostPose` 0x82C652B0's time-scale part (0x82C65548…0x82C65930, `bots.md` §10): towards 1 + δ while
/// avoiding a grinding player, else 1; the override set exactly at 1. Returns the new scale and override.
///
/// The step is the console's compare-and-select, not a clamp (0x82C658A4…0x82C658E8): `diff = (1 + δ) − s`
/// (`vsubfp128`), `|diff|` (`vandc128` with the sign mask), its reciprocal refined twice (`vrefp128`, two
/// `vnmsubfp128` + `vmaddfp`: [`vmx::recip`]), `diff·(1/|diff|)·rate` (two `vmulfp128`), and `vsel` on
/// `|diff| > rate` (`vcmpgtfp128`): that product when greater, else `diff`, added to `s` (`vaddfp128`). A NaN rate
/// (a NaN or infinite distance to the player) compares false and steps the whole `diff`. The override is
/// `!(|s' − 1| > ε)` (0x82C658EC…0x82C6590C: `vcmpgtfp128`, `vperm128`, `cntlzw`, `rlwinm` 27,31,31).
pub fn playback_time_scale(scale: f32, avoid: Option<AvoidInputs>) -> (f32, bool) {
    let (target, rate) = match avoid {
        Some(a) => {
            let d = a.position - a.player_location;
            let w = a.delta_translation - a.player_velocity;
            let (dn, wn, vn) = (d.normalize_or_zero(), w.normalize_or_zero(), a.player_velocity.normalize_or_zero());
            let delta = if dn.dot(wn) < 0.0 { if dn.dot(vn) > 0.0 { 2.0 } else { -1.0 } } else { 0.0 };
            (1.0 + delta, 1.0 / (1.0 + 0.5 * d.length()))
        }
        None => (1.0, 0.1),
    };
    let diff = vmx::sub(target, scale);
    let size = vmx::abs(diff);
    let step = if vmx::gt(size, rate) { vmx::mul(vmx::mul(vmx::recip(size), diff), rate) } else { diff };
    let s = vmx::add(scale, step);
    (s, !vmx::gt(vmx::abs(vmx::sub(s, 1.0)), 1.192_092_9e-7))
}

/// `QueryTask_Ghost_PlayerCollision`: a collision-enabled racer within [`GHOST_COLLISION_DISTANCE`] of the player
/// raises its `BLN_TriggerWipeout` and returns its `VEC_Velocity` as the player's `VEC_GhostImpactVelocity`.
// TODO(guess): the `Distance Filter`'s `Comparison` 2 read as "closer than" (its inputs unresolved) and the `GameState Compare` filter as passed; settle: `DistanceQueryFilterAsset`'s and `ValueCompareQueryFilterAsset`'s evaluation (the query runtime's kernels).
pub fn ghost_query(enabled: bool, bot_position: Vec3, bot_velocity: Vec3, player_position: Vec3) -> Option<Vec3> {
    if enabled {
        crate::guess_hit!();
    }
    (enabled && bot_position.distance(player_position) < GHOST_COLLISION_DISTANCE).then_some(bot_velocity)
}

fn read_pair(vlt: &Path) -> Result<(Vec<u8>, Vec<u8>)> {
    let bin = vlt.with_extension("bin");
    Ok((
        std::fs::read(vlt).with_context(|| format!("reading {}", vlt.display()))?,
        std::fs::read(&bin).with_context(|| format!("reading {}", bin.display()))?,
    ))
}

fn values(d: &FieldData) -> Vec<&Value> {
    match d {
        FieldData::Single(v) => vec![v],
        FieldData::Array(vs) => vs.iter().collect(),
    }
}

/// What the bot requests read from `attribdb.vlt`: the catch-up curves, the `character` keys, the rival characters.
#[derive(Clone, Debug, Default)]
pub struct BotData {
    pub curves: HashMap<u32, CatchUpCurve>,
    pub characters: Vec<u32>,
    pub rival_characters: HashMap<u32, Vec<u32>>,
}

impl BotData {
    pub fn load(big_root: &Path) -> Result<Self> {
        let dir = big_root.join("bootcache/data/xenon/attribdb");
        // the events' rivals as the content registry routes them (M9), the packages' added events with theirs (their
        // rival characters 0xC211FF58: modevents1)
        let (cols, decoded, index) = ssx_assets::content::data::events::read_attribdb(big_root)?;
        let mut out = Self::default();
        for (i, c) in cols.iter().enumerate() {
            if c.class == CLASS_CHARACTER {
                out.characters.push(c.key);
                continue;
            }
            if c.class != CLASS_BOT_CATCHUP && c.class != CLASS_UI_DROP {
                continue;
            }
            let fields = collection::with_inherited(&cols, &decoded, &index, i)?;
            let field = |k: u32| fields.iter().find(|(_, f)| f.key == k).map(|(_, f)| &f.data);
            if c.class == CLASS_BOT_CATCHUP {
                if let Some(Value::Raw { bytes, .. }) =
                    field(FIELD_CATCHUP_CURVE).and_then(|d| values(d).first().copied())
                    && let Some(curve) = CatchUpCurve::from_raw(bytes)
                {
                    out.curves.insert(c.key, curve);
                }
            } else if let Some(d) = field(FIELD_UI_DROP_RIVAL_CHARACTERS) {
                let chars: Vec<u32> = values(d)
                    .into_iter()
                    .filter_map(|v| if let Value::Ref(r) = v { Some(r.collection) } else { None })
                    .filter(|&k| k != 0)
                    .collect();
                out.rival_characters.insert(c.key, chars);
            }
        }
        // alex's `character` record is in ge_attribdb.vlt (the game's attribute database holds both vaults).
        if let Ok((gv, gb)) = read_pair(&dir.join("ge_attribdb.vlt")) {
            let gvault = Vault::parse(&gv, &gb).context("parsing ge_attribdb.vlt")?;
            out.characters
                .extend(collection::collections(&gvault)?.iter().filter(|c| c.class == CLASS_CHARACTER).map(|c| c.key));
        }
        Ok(out)
    }
}

/// The riders a `character` record names (the `ghost_<name>.cba` bundles); a key is the FNV-1 of the name.
pub const CHARACTER_NAMES: [&str; 12] =
    ["alex", "eddie", "elise", "griff", "kaori", "mac", "moby", "psymon", "tane", "travis", "tyler", "zoe"];

/// The rider of a request's character key; a key with no record falls back to `griff` (0x8247ED34).
pub fn character_name(key: u32) -> &'static str {
    CHARACTER_NAMES.iter().copied().find(|n| fnv1(n.as_bytes()) == key).unwrap_or("griff")
}

/// The seed of the port's own generator for reproducible runs (`ride_sim --bot-seed`, the tests); the game draws from
/// the global generator (`ssx_assets::career::random::GlobalRandom`) unless `SSX_BOT_SEED` names a seed.
pub const DEFAULT_BOT_SEED: u32 = 1;

/// One bot racer: its request, replay and its playback, catch-up curve and clock, and this update's results.
#[derive(Clone, Debug)]
pub struct Bot {
    pub request: BotRequest,
    pub replay: ssx_assets::ghosts::GhostReplay,
    /// The replay's slot and record and the racer's parts its handlers reach (`ssx_assets::ghosts::GhostPlayback`):
    /// the windows, the ring of pose blocks, the points.
    pub playback: ssx_assets::ghosts::GhostPlayback,
    pub curve: Option<CatchUpCurve>,
    pub clock: BotClock,
    /// The racer entity's position — what the score manager reads (`ScoreManager_UpdateRaceProgressAndFinish`: the
    /// racer's +4 vt+0x14 at 0x824CC484, into `ScoreManager_SplitAndProgress` 0x824C1EC8: the descent and height left
    /// the catch-up reads), what the playback op's avoid branch takes (rig set +0x44 entry +0x20), and the port's
    /// collision query's — and `VEC_Velocity` (m/tick): the trajectory and velocity of the pose block the rewind playback
    /// last wrote (`RewindController_RiderPose` 0x82C786B8 moves the entity to the block's trajectory); before the first,
    /// where its idle puts it ([`Bot::idle`]), at rest. The `POSI`
    /// window's read (E+0x1850, `GhostPlayback::position`) is not it: only a network record's paths read it
    /// (`FUN_824FDF60`, `FUN_824FDA48`); on 254 of the 727 disc replays 8 684 of 329 230 `POSI` samples lie off their
    /// `GMPY` trajectory (most by 1…2.4 m, one replay's by up to 108 m: `ghost_feed_check`).
    pub position: Vec3,
    pub velocity: Vec3,
    /// The racer entity's idle at its start slot until the race start ([`StartIdle`], `Docs/research/nis.md` §6): where
    /// it stands until the first pose block. `None` in a race made without its racers' idles ([`BotRace::idles`]: the
    /// unit tests'), whose racers stand at the origin until then.
    pub idle: Option<StartIdle>,
    /// The pose block the rewind playback last wrote into the racer's element (`RewindPlayback_GhostPose` 0x82C652B0
    /// from the ring at its time; it writes nothing while the ring holds fewer than two blocks, 0x82C6530C): what the
    /// element holds, its game state with it.
    pub pose: Option<ssx_assets::ghosts::GhostPose>,
    /// This update's catch-up factor (`IRaceInterface::CatchUpFactor` 0x82ACDB28), and the inputs it reads: the descent
    /// lead (+0x10, m) and the height left (+0x14, m) as the score manager's last update wrote them for the unfinished
    /// racer (`crate::event::RacerProgress::descent_lead` / `height_left`, copied after each update) — 0 and `f32::MAX`
    /// from the reset (vt+8 0x82ACD998) until it first does; they stand while it writes none (after the player's finish,
    /// while rewinding, once the racer finished).
    pub factor: f32,
    pub lead: f32,
    pub height_left: f32,
    /// The racer finished (its "Touch" in the `end` volume; the score manager's update): the race clock (ms).
    pub finish_ms: Option<u32>,
    /// Record flag 0x8: the playback ended and the racer was not kept ([`Bot::end_playback`]); its entry fades out
    /// and leaves ([`racers::RacerEntry::update`]). Cleared by the race start (0x825391E0).
    pub removed: bool,
    /// The playback ended on a kind-1 racer: it idles at its pin ([`racers::KeptPin`]; `Some(None)`: the rewind playback
    /// never wrote it a block, so it idles where it was spawned).
    pub kept: Option<Option<racers::KeptPin>>,
    /// The playback ended: the slot's clock before the update that ended it (s). The racer's element holds [`Bot::pose`]
    /// from then on: a kept racer's the block written before the end (under the idle's hand-over), a removed one's the
    /// ring read at the end's clock while it fades out ([`Bot::end_playback`]).
    pub ended: Option<f32>,
    /// Its slot's key (`GhostManager_CreateGhostSlot` 0x824B7050: [`BotRace::slots_made`]'s next count + 0x40000000,
    /// written to the slot +0x64 and used as its records' key, 0x824B70A4…0x824B70B8): the key the spawner's map holds
    /// its entry by ([`spawner::Holder::Racer`]) and its records' order in the choice. 0 while it has no slot.
    pub slot: u32,
    /// Its racers-manager entry while it holds a pool entity (record flag 0x2, [`racers::RacerEntry`]).
    pub entry: Option<racers::RacerEntry>,
    /// The entity's +0x454 the race leaderboard asks (0x824CC8B8 → the racer's 0xD6FEE28B vt+0x28): record flag 0x20
    /// (`GhostPlayback::fed`) copied each racers update while the racer is active (0x824FDE78), kept as it was while it
    /// is not.
    pub present: bool,
    /// `BLN_TriggerWipeout` (the collision query) and `BLN_PlayerIsGrinding` (within 20 m).
    pub trigger_wipeout: bool,
    pub player_is_grinding: bool,
    /// `BLN_InAir` of the racer this update (its replay pose's in-air flag; the score manager's take-down test reads
    /// it).
    pub in_air: bool,
    /// `BLN_GhostAvoidGrindCollision` and its relays of the player's position and velocity.
    pub avoid_grind_collision: bool,
    pub player_location: Vec3,
    pub player_velocity: Vec3,
    pub contacts: u32,
    /// Its `sf_ghost_wipeout` layer ([`wipeout`]): the bail a contact starts, which slows its replay.
    pub wipeout: Option<wipeout::Wipeout>,
    /// The racer entity's `BLN_WarpedThisFrame` (game state 0x92) over its executions and the count its render state
    /// keeps (`GameObjectEntity_RenderObjState` 0x829C84D8 adds one to the header's +0x10 for an execution that ends
    /// with it, 0x829C875C…0x829C8790): its column's `GameLoop` clears it each execution, the idle node's tag
    /// ([`StartIdle::update`]) and a scene binding it as `Ghost1` ([`BotRace::after_scene`]) set it. Nothing writes a
    /// racer's `BLN_RequestWarp` (`DO_WarpEntity` is the helicopter's).
    pub warp: crate::helicopter::WarpState,
}

impl Bot {
    /// A racer on `replay` before the race: where its idle puts it, its clock at 0, its record's windows empty.
    pub fn new(
        request: BotRequest,
        curve: Option<CatchUpCurve>,
        replay: ssx_assets::ghosts::GhostReplay,
        flow: Option<&wipeout::WipeoutFlow>,
        idle: Option<StartIdle>,
    ) -> Self {
        let position = idle.as_ref().map_or(Vec3::ZERO, StartIdle::position);
        Self {
            request,
            curve,
            replay,
            playback: ssx_assets::ghosts::GhostPlayback::new(),
            clock: BotClock::default(),
            position,
            velocity: Vec3::ZERO,
            idle,
            pose: None,
            factor: 1.0,
            lead: 0.0,
            height_left: f32::MAX,
            finish_ms: None,
            removed: false,
            kept: None,
            ended: None,
            slot: 0,
            entry: None,
            present: false,
            trigger_wipeout: false,
            in_air: false,
            player_is_grinding: false,
            avoid_grind_collision: false,
            player_location: Vec3::ZERO,
            player_velocity: Vec3::ZERO,
            contacts: 0,
            wipeout: flow.map(wipeout::Wipeout::new),
            warp: crate::helicopter::WarpState::default(),
        }
    }
}

/// The level's intro and its `Ghost1`'s world trajectory while a scene binds the racer of `entitySet` "ghost" index 0
/// (`crate::nis::IntroState::ghost`).
fn ghost_binding(s: &crate::rider::RiderState) -> Option<(&crate::nis::IntroState, crate::nis::Rt)> {
    let intro = s.start.as_ref()?.intro.as_ref()?;
    let (_, _, at) = intro.ghost()?;
    Some((intro, at))
}

/// `QueryTask_Ghost_PlayerCollisionGrinding`'s distance filter (m, `anim_all.cba`).
pub const GHOST_GRINDING_DISTANCE: f32 = 20.0;

/// The ghost manager's latches (`GhostManager_Update` 0x824B61B0, one per level with racers or without:
/// `Session::ghost_manager`). A restart reloads the ghost module: its shutdown 0x824BBA68 → 0x824B6CD8 → the reset
/// 0x824B6BB0 clears both (0x824B6C0C…0x824B6C10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GhostLatches {
    /// +0x1E8: the update writes `HUD_GhostList` (0x8253C7C8, at 0x824B6224…0x824B6234) while it holds. Set by
    /// `GhostManager_OnRaceStart` 0x824B62C0 (0x824B6314); cleared by `GhostManager_StopRecording` 0x824B5300 on the
    /// results ([`Self::on_results`]).
    pub hud_list: bool,
    /// +0x1E9: while +0x1E8 is clear, each update ORs the player's `BLN_IsNisReadyLoop` (id 0x75) into it
    /// (0x824B623C…0x824B627C); cleared with +0x1E8.
    pub ready_latch: bool,
}

impl GhostLatches {
    /// One update's latches: `race_start` sets +0x1E8, then without it `ready_loop` (the player's
    /// `BLN_IsNisReadyLoop`) is ORed into +0x1E9. Returns what the racers manager's +0xB8 takes
    /// ([`BotRace::ready_gate`], 0x824B6298…0x824B62A0); `None` while the HUD list runs.
    pub fn update(&mut self, race_start: bool, ready_loop: bool) -> Option<bool> {
        if race_start {
            self.hud_list = true;
        }
        if self.hud_list {
            return None;
        }
        self.ready_latch |= ready_loop;
        Some(self.ready_latch)
    }

    /// `GhostRecorder_OnMsgResults` 0x824BB7E8 → `GhostManager_StopRecording` 0x824B5300: the results (0xD157D318) clear
    /// +0x1E8 and +0x1E9 (0x824B5320…0x824B532C). The failed results (0x8E48348C → `OnMsgFailed` → 0x824B5360) leave
    /// them; the playback runs on either way.
    pub fn on_results(&mut self) {
        *self = Self::default();
    }
}

/// Where the rewind of a watched ghost stops, s.
// PORT(choice): 1 ms: past the recording's first sample, as a pose needs one on either side. The console rewinds no ghost.
const WATCH_START_S: f32 = 1e-3;

/// The bots of a `RaceBots` / `TrickBots` event: their replays on the catch-up clock, collision and racer inputs.
#[derive(Clone, Debug, Default)]
pub struct BotRace {
    pub bots: Vec<Bot>,
    /// The drop screen's picked row as the request list's head (UI value 0x85): the player's saved ghost of type 4 and
    /// its slot ([`own_ghost_request`]), or a friend's Locker ghost of type 1 ([`friend_ghost_request`]). It stands for
    /// the level's life — a restart's `GameMode_StartDrop` requests it again — whether or not its ghost loaded
    /// ([`Self::request_own_ghost`], [`Self::reload_own_ghost`]).
    pub own_request: Option<BotRequest>,
    /// A Global Event ride's leader ghost's request ([`leader_ghost_request`]): its place reserved before the start's
    /// answer, then the leader's ([`Self::reserve_leader_ghost`], [`Self::add_leader_ghost`]).
    pub leader_request: Option<BotRequest>,
    /// `sf_ghost_wipeout` (`None` when `anim_all.cba` did not load).
    pub wipeout: Option<std::sync::Arc<wipeout::WipeoutFlow>>,
    /// The idles the level's racers are made with ([`StartIdles`]); every racer of a race that has them has its own,
    /// and a request whose idle does not load gets no racer. `None`: a race made without them (the unit tests').
    pub idles: Option<std::sync::Arc<StartIdles>>,
    /// The drop's course (the descent lead and the height left).
    pub course: Option<crate::event::Course>,
    /// `GhostManager_OnRaceStart` 0x824B62C0 started the playback.
    pub running: bool,
    /// PORT(choice): a Global Event's watcher plays the event's ghost with no race of its own (`watch_ghosts`): the
    /// racers run on the step's time, not the race clock's. The console's game has no spectator.
    pub watcher: bool,
    /// The watcher's rate of the recording: 1 as it was ridden, 0 stopped, below 0 backwards.
    pub watch_rate: f32,
    /// The racers manager's +0xB8, the type-2 racers' alpha gate ([`racer_alpha`]): the ghost manager's +0x1E9 copied
    /// while its HUD list is off ([`GhostLatches::update`], 0x824B6298…0x824B62A0); cleared when the player is bound
    /// (0x824B93B8 → 0x824FD658, 0x824FD694) and by the module's shutdown (0x825029E8, 0x82502A00).
    pub ready_gate: bool,
    /// The game mode is Explore (`FUN_825775C0` is 0), set by the ride ([`RacerAlphaInputs::explore`]).
    pub explore_mode: bool,
    /// A test setup (`bot_race --wipeout-check`, `SSX_BOT_WIPEOUT`): this bot's `BLN_TriggerWipeout` on the next
    /// update.
    pub forced_wipeout: Option<usize>,
    /// The flow manager's bot list (+0x7244; 0x82578418, 0x825790C8; 0x8247ED88, 0x8247F0C0): every request's score,
    /// read by `Results_BotCount` 0x82577C60 / `Results_BotScore` 0x82577C20 for 0x8251CAB0.
    pub scores: Vec<u32>,
    /// Live racers (a network session's other riders, [`live`]): drawn all; the racer slots the bots leave hold the
    /// nearest of them ([`live::LiveSlots`]).
    pub live: Vec<live::LiveRacer>,
    pub live_slots: live::LiveSlots,
    /// GhostStorage: the buffers the loaded ghosts hold since the ghosts module's last load ([`storage::GhostStorage`]);
    /// every racer's ghost takes one ([`Self::load_requests`], [`Self::add_own_ghost`], [`Self::add_leader_ghost`]).
    pub storage: storage::GhostStorage,
    /// `GC+0x1E0`: the slots made since the ghosts module's reset (0x824B6BB0 zeroes it at 0x824B6C08), the count a new
    /// slot's key takes ([`Bot::slot`], [`Self::slot_made`]).
    pub slots_made: u32,
    /// A Global Event ride's `GhostSpawner` ([`spawner::Spawner`]): its entries hold the race's racers and the players
    /// BigWorld streams, one choice binds both ([`Self::update_racers`]). `None`: the racers bind as
    /// [`Self::update_racers`] reads it for a race of racers alone.
    pub spawner: Option<spawner::Spawner>,
    /// The notified players' entities among the score manager's rivals (3.02's head-to-head event) and what the port
    /// knows of the pool's entities ([`rivals`]).
    pub streamed_rivals: rivals::StreamedRivals,
}

impl BotRace {
    /// The event's bots on `level`: the requests drawn from `rng`, their replays, idles and catch-up curves (what failed
    /// to load listed).
    pub fn load(
        big_root: &Path,
        level: RacerLevel,
        def: &crate::event::EventDef,
        data: &BotData,
        rng: &mut dyn GameRandom,
        course: Option<crate::event::Course>,
    ) -> (Self, Vec<String>) {
        let chars = data.rival_characters.get(&def.key).cloned().unwrap_or_default();
        let known = |c: u32| data.characters.contains(&c);
        let reqs = bot_requests(&chars, &def.rivals, known, |n| rng.below(n as u32) as usize);
        let scores = reqs.iter().map(|r| r.score).collect();
        Self::load_requests(big_root, level, reqs, scores, data, course)
    }

    /// The racers of an event's rivals as `GameMode_StartDrop` requests them ([`start_drop_racers`]): bots or explore
    /// ghosts; `None` for the other types and for the explore ghosts of the title update's Freeride (`free_ride`, the
    /// flow's flag +0x10774: `crate::event::EventSetup::free_ride`).
    pub fn for_event(
        big_root: &Path,
        level: RacerLevel,
        def: &crate::event::EventDef,
        data: &BotData,
        rng: &mut dyn GameRandom,
        course: Option<crate::event::Course>,
        free_ride: bool,
    ) -> Option<(Self, Vec<String>)> {
        match start_drop_racers(def.event_type?, free_ride) {
            StartDropRacers::Bots => Some(Self::load(big_root, level, def, data, rng, course)),
            // The flow manager's bot list (+0x7244) is only `GameMode_BuildBotRequests`'s.
            StartDropRacers::ExploreGhosts => {
                Some(Self::load_requests(big_root, level, explore_requests(def), Vec::new(), data, course))
            }
            StartDropRacers::None => None,
        }
    }

    /// The player's own ghost (`own_ghost_request`) on `replay` as the first racer: `GameMode_BuildExploreGhostRequests`
    /// 0x82480840 hands UI value 0x85 to the request list (0x8247C258) before the board's rivals. Only a race of
    /// explore racers takes it (the builder runs for the event types 6 / 2 only, `GameMode_StartDrop` 0x82483248), before
    /// its start. A request whose idle does not load ([`Self::idles`]) stands without its racer, as one whose ghost did
    /// not load ([`Self::request_own_ghost`]); the error says why.
    pub fn add_own_ghost(&mut self, request: BotRequest, replay: ssx_assets::ghosts::GhostReplay) -> Result<()> {
        self.own_request = Some(request.clone());
        let idle = self.racer_idle(&request)?;
        self.storage.take(&request, &replay)?;
        let bot = Bot::new(request, None, replay, self.wipeout.as_deref(), idle);
        self.bots.insert(0, bot);
        self.slot_made(0);
        Ok(())
    }

    /// The idle request `r`'s racer is made with ([`StartIdles::racer_idle`]); `None` in a race without idles.
    fn racer_idle(&self, r: &BotRequest) -> Result<Option<StartIdle>> {
        self.idles.as_ref().map(|i| i.racer_idle(r)).transpose()
    }

    /// A friend's ghost (`friend_ghost_request`) on `replay` as the first racer: the drop screen's picked friend row is
    /// UI value 0x85 in the own row's place (one request, 0x824814C0), which `GameMode_BuildExploreGhostRequests`
    /// 0x82480840 hands to the request list (0x8247C258) before the board's rivals, as [`Self::add_own_ghost`]. A
    /// restart fetches it again ([`Self::friend_ghost`]): the module's reload released the storage, so the ghost
    /// cache's state 1 (`FUN_8253DF38`) finds nothing and reads the cache file, or asks the Locker on a miss.
    pub fn add_friend_ghost(&mut self, request: BotRequest, replay: ssx_assets::ghosts::GhostReplay) -> Result<()> {
        self.add_own_ghost(request, replay)
    }

    /// The own ghost's request without its ghost: the drop screen asked for the slot (type 4), and its load failed or
    /// dialog 0xB's "Cancel" left the request without it (`GhostCache_Update` 0x8253FB78 → the load's callback
    /// 0x8253F710) — no racer, as the console's ghost cache adds none; a restart loads it again. A friend's request
    /// (type 1) whose fetch failed stands so too (the miss 0x8253F9C0 counted as missed); a restart fetches it again
    /// ([`Self::friend_ghost`]).
    pub fn request_own_ghost(&mut self, request: BotRequest) {
        self.own_request = Some(request);
    }

    /// The level's racer requests in their order (`GameMode_BuildExploreGhostRequests` 0x82480840: UI value 0x85
    /// first, then the rest): the own ghost's request whether or not its ghost loaded — a restart loads it again
    /// ([`Self::reload_own_ghost`]) —, then every other racer's, then a Global Event's leader's place whether or not
    /// its racer came ([`Self::reserve_leader_ghost`]). The list stays the same for the level's life, so a racer's
    /// drawn state (its visual, its spray) is kept per request; [`Self::request_racer`] finds the racer.
    pub fn requests(&self) -> Vec<BotRequest> {
        let vacant = self.own_request.clone().filter(|_| self.own_vacant());
        // a Global Event's leader's place last while it has no racer: its racer is appended (`add_leader_ghost`)
        let leader = self.leader_request.clone().filter(|_| self.leader_vacant());
        vacant.into_iter().chain(self.bots.iter().map(|b| b.request.clone())).chain(leader).collect()
    }

    /// The racer of request `k` of [`Self::requests`] and its index in [`Self::bots`]; `None`: the own ghost's request
    /// without its ghost (or `k` past the list).
    pub fn request_racer(&self, k: usize) -> Option<(usize, &Bot)> {
        let i = k.checked_sub(usize::from(self.own_vacant()))?;
        self.bots.get(i).map(|b| (i, b))
    }

    /// The own ghost's request has no racer: its load gave no ghost.
    fn own_vacant(&self) -> bool {
        self.own_request.as_ref().is_some_and(|r| self.bots.first().is_none_or(|b| b.request != *r))
    }

    /// The content id of a friend's request (type 1, [`Self::own_request`]), with its racer or without. A restart
    /// fetches it again: the ghosts module's shutdown and load released the storage (0x8253DB88 at 0x824B6D14 and from
    /// 0x824B93B8, [`Self::ghosts_module_reloaded`]), so `GhostCache_Update` 0x8253FB78 finds no ghost of it there
    /// (state 1, `FUN_8253DF38` on the key {type, id}) and reads its cache file (state 2, 0x8253FD68…0x8253FDD0), which
    /// the first fetch wrote, or asks the Locker when the file is not there (`r04a-ghost-download.md` §3.2).
    pub fn friend_ghost(&self) -> Option<i32> {
        let r = self.own_request.as_ref().filter(|r| r.ghost_type == GHOST_TYPE_FRIEND)?;
        Some(r.ghost_id)
    }

    /// A restart's way out of `FSGameSimulationBE` and back in: the ghosts module's shutdown (0x824B6CD8) and its load
    /// (0x824B93B8) each release the storage (0x8253DB88), so the leader's racer goes ([`Self::remove_leader_ghost`]:
    /// the next start's answer queues its ghost again), and the racers `GameMode_StartDrop` requests from the disc
    /// again take their buffers again in their order; the drop screen's request, own or a friend's, is loaded or
    /// fetched again by the shell ([`Self::reload_own_ghost`]), which takes its buffer then. Whether a leader's racer
    /// went.
    pub fn ghosts_module_reloaded(&mut self) -> bool {
        let leader = self.remove_leader_ghost();
        let own = self.own_request.clone();
        let mut storage = std::mem::take(&mut self.storage);
        storage.release();
        self.forget_racers(|b| own.as_ref() == Some(&b.request) || storage.take(&b.request, &b.replay).is_ok());
        self.storage = storage;
        leader
    }

    /// The save's slot of the own ghost's request ([`Self::own_request`]).
    pub fn own_ghost_slot(&self) -> Option<usize> {
        let r = self.own_request.as_ref().filter(|r| r.ghost_type == GHOST_TYPE_SAVED)?;
        usize::try_from(r.ghost_id).ok()
    }

    /// A restart's own ghost (`FSGameSimulationBE` entered again: `GameMode_StartDrop` → `GameMode_LoadGhostRequests`
    /// 0x8247F1B0 → 0x824B5740 → `GhostCache_Update` 0x8253FB78, whose state 2 loads every type-4 request from the
    /// console group's file again, 0x8244E0A0 — never from its cache, state 1 at 0x8253FC34): the request's racer on
    /// `replay`, the first racer as at the launch; `None` (the load failed or was cancelled) leaves it without one.
    /// Nothing happens without a request. A friend's request (type 1) takes a restart's fetch so ([`Self::friend_ghost`]). The error: the request's idle did not load, or its ghost found no free buffer
    /// ([`storage::Full`]), so it has no racer.
    pub fn reload_own_ghost(&mut self, replay: Option<ssx_assets::ghosts::GhostReplay>) -> Result<()> {
        let Some(request) = self.own_request.clone() else { return Ok(()) };
        self.forget_racers(|b| b.request != request);
        if let Some(replay) = replay {
            let idle = self.racer_idle(&request)?;
            self.storage.take(&request, &replay)?;
            let bot = Bot::new(request, None, replay, self.wipeout.as_deref(), idle);
            self.bots.insert(0, bot);
            self.slot_made(0);
        }
        Ok(())
    }

    /// The racers of `reqs` on `level`: the requests the mode's list takes ([`storage::enter_list`]: no id −1, no type
    /// 0, no pair {type, id} twice; a duplicate listed), then each replay, idle ([`StartIdles`]) and catch-up curve and
    /// a buffer of the new module's storage ([`Self::storage`]); a request whose replay or idle does not load, or whose
    /// ghost finds no free buffer, gets no racer (listed).
    pub fn load_requests(
        big_root: &Path,
        level: RacerLevel,
        reqs: Vec<BotRequest>,
        scores: Vec<u32>,
        data: &BotData,
        course: Option<crate::event::Course>,
    ) -> (Self, Vec<String>) {
        let (mut bots, mut problems) = (Vec::new(), Vec::new());
        let mut listed = Vec::new();
        for r in reqs {
            let (kind, id) = (r.ghost_type, r.ghost_id);
            let twice = id != -1 && kind != 0;
            if !storage::enter_list(&mut listed, r) && twice {
                problems.push(format!("ghost request {{{kind}, {id}}}: in the request list already (0x8247C258)"));
            }
        }
        let reqs = listed;
        let db = ssx_assets::anim_db::AssetDb::load(big_root, &[ssx_assets::rig_anim::RIG_BUNDLE]);
        let flow = db.as_ref().map_err(|e| anyhow::anyhow!("{e:#}")).and_then(wipeout::WipeoutFlow::load);
        let flow = match flow {
            Ok(f) => Some(std::sync::Arc::new(f)),
            Err(e) => {
                problems.push(format!("sf_ghost_wipeout: {e:#}"));
                None
            }
        };
        let floats = ssx_assets::rig_anim::float_dofs(big_root);
        let idles = match (&db, &floats) {
            (Ok(db), Ok(floats)) => {
                let (idles, failed) = StartIdles::load(big_root, level, db, floats, &reqs);
                problems.extend(failed);
                idles
            }
            (Err(e), _) | (_, Err(e)) => {
                problems.push(format!("the racers' idles: {e:#}"));
                std::sync::Arc::new(StartIdles::default())
            }
        };
        // the ghosts module's load released the storage (0x824B93B8 → 0x8253DB88)
        let mut storage = storage::GhostStorage::default();
        // Docs/research/ridernet/r04a-ghost-download.md §2, §3.2
        // PORT(choice): the disc ghosts take their buffers in the requests' order, before a drop screen's own or friend's
        // ghost (the shell's load after the level's, `Self::add_own_ghost`) and a Global Event's leader (after the start's
        // answer): the port reads its files one after another on the level's loading thread. The console started every
        // request's load at once (`GhostCache_Update` state 2) and a buffer went to each load as it ended
        // (`GhostManager_LoadGhostFile` 0x824B7480; the disc reads polled in the list's order, state 3 / 0x8253F5F0), so
        // which of more than four ghosts got none followed the reads' timing. A disc event requests at most four: a bot
        // event a generic row and three rival characters, an explore drop three medal ghosts and the picked row.
        for r in reqs {
            let idle = match idles.racer_idle(&r) {
                Ok(i) => i,
                Err(e) => {
                    problems.push(format!("bot ghost {}: {e:#}", r.ghost_id));
                    continue;
                }
            };
            match ssx_assets::ghosts::GhostReplay::load(big_root, r.ghost_id as u32) {
                Ok(replay) => match storage.take(&r, &replay) {
                    Ok(()) => {
                        let curve = data.curves.get(&r.catchup).cloned();
                        bots.push(Bot::new(r, curve, replay, flow.as_deref(), Some(idle)));
                    }
                    Err(full) => problems.push(format!("bot ghost {}: {full}", r.ghost_id)),
                },
                Err(e) => problems.push(format!("bot ghost {}: {e:#}", r.ghost_id)),
            }
        }
        let idles = Some(idles);
        let mut race = Self { bots, wipeout: flow, idles, course, scores, storage, ..Self::default() };
        // each loaded ghost's slot, in the loads' order (`GhostManager_AddGhostReplay` 0x824B7320 →
        // `GhostManager_CreateGhostSlot`): each binds as it is made
        for i in 0..race.bots.len() {
            race.slot_made(i);
        }
        (race, problems)
    }

    /// One update (`GhostManager_Update` 0x824B61B0; 0x823D2DF0 → 0x824BBAE8 at 0x823D314C): on `race_start` the clocks
    /// start (`GhostManager_OnRaceStart` 0x824B62C0), then per bot the factor, the clock, the pose, the replay's end
    /// and the collision query ([`RiderState::ghost_impact`]). The update's latches are [`GhostLatches`]'.
    ///
    /// `feed_dt_s` is the ghost feed's dt, the one `GhostManager_Update` takes (`FUN_824BBAE8` 0x824BBB40…0x824BBB70:
    /// UI 0xFC's milliseconds × 0.001 less the wrapper's +0x50 before, [`super::recorder::GhostRecorder::feed`]): the
    /// replay clocks run on it. `sim_dt_s` is the last execution's simulated seconds, the wipeout layer's step.
    /// `graph_ticks` is this execution's ticks (`DT_TICKS × FLT_TimeDilation`, the execution's dt), the scene's graph
    /// update's: the racers' idles before the race start ([`StartIdle`]; run here, before this execution's readers of
    /// the entity — the collision query, the race's progress — as the scene's `ControllerUpdate` runs before them).
    pub fn step(
        &mut self,
        s: &mut crate::rider::RiderState,
        race_start: bool,
        sim_dt_s: f32,
        feed_dt_s: f32,
        graph_ticks: f32,
    ) {
        // each racer's `GameLoop` (its column's first op): its warp flag cleared; a racer has no warp request
        for b in &mut self.bots {
            let _no_request = b.warp.game_loop();
        }
        let feed_dt_s = if self.watcher { sim_dt_s * self.watch_rate } else { feed_dt_s };
        if race_start {
            self.running = true;
            for b in &mut self.bots {
                b.clock = BotClock::default();
            }
        }
        if !self.running {
            // the racer entities' graphs in this execution's scene: each idle steps on the execution's ticks and moves
            // its entity (the race start's `MsgTriggerRaceStart` comes after the scene's `ControllerUpdate`, so the
            // execution that started the race stepped them last); the racer a scene binds as `Ghost1` runs the
            // binding's flow instead ([`Self::after_scene`])
            let bound = ghost_binding(s).is_some();
            for (_, b) in self.bots.iter_mut().enumerate().filter(|(k, _)| !(bound && *k == 0)) {
                if let Some(idle) = b.idle.as_mut() {
                    let warped;
                    (b.position, warped) = idle.update(graph_ticks);
                    b.warp.this_frame |= warped;
                }
            }
            return;
        }
        let grinding = s.grind.is_grinding();
        let mut contact = None;
        let forced = self.forced_wipeout.take();
        for (k, b) in self.bots.iter_mut().enumerate().filter(|(_, b)| b.playing()) {
            // the factor on the racer's +0x10 / +0x14 / +0x20 as the score manager's last update left them (the score
            // manager runs after this feed in the frame, `Session::frame_head`)
            b.factor = catch_up_factor(b.curve.as_ref(), b.lead, b.height_left, b.finish_ms.is_some());
            // The slot's speed (0x824B5F08…0x824B5F88): 1 (`[0x82007418]`, f29) for a racer without a pool entity (the
            // lookup 0x824FDDA8 gives the empty object, whose +4 and +0x18 are 0); with one its catch-up factor (vt+0x68),
            // times `FLT_GhostTimeScale` (id 0xA3) while `BLN_OverrideGhostTimeScale` (id 0x8B) holds (the wipeout's
            // tags; `fmuls f31,f1,f31`).
            let speed = if b.entry.is_some() {
                let scale = b.wipeout.as_ref().and_then(wipeout::Wipeout::time_scale_override);
                scale.map_or(b.factor, |scale| scale * b.factor)
            } else {
                1.0
            };
            let before = b.clock.seconds;
            b.clock.advance(speed, feed_dt_s);
            if self.watcher && feed_dt_s < 0.0 {
                b.clock.seconds = b.clock.seconds.max(WATCH_START_S);
                b.play_again();
            }
            // `GhostManager_Update`'s passes for this racer (`ssx_assets::ghosts::GhostPlayback::update_at`): the feed
            // (0x824B5E50: the samples around the clock through the windows, the end once a stream passed its last), the
            // read of the `POSI` window (0x82539C78), the ring's time (0x824FDBE0); then the rewind playback's pose from
            // the ring, which writes nothing below two blocks (the element keeps its last)
            if b.playback.update_at(&b.replay, b.clock.seconds) == ssx_assets::ghosts::Feed::Ended {
                b.end_playback(before);
                // The racer's element at the end: the update's `FUN_824FDBE0` set the ring's time to the end's clock.
                // A kept racer's `BLN_RewindActive` is cleared (0x8253A620), so the rewind playback, whose ghost branch
                // runs only while its `IsRewindActiveAsset` reads true (node +0x10 at 0x82C65C80, the asset's +0x18 in
                // the registration 0x82CA7CE8; `RewindPlayback_GhostPose` at 0x82C65D10 behind it), writes it no block:
                // it keeps the one before. A removed racer's still holds: the playback reads the ring at the end's clock,
                // past the newest block (the at-end pair, 0x82C65368…0x82C65394), and reads it so every update while
                // the racer fades, the slot fed no more and its clock standing.
                if b.removed
                    && let Some(pose) = b.playback.pose(&b.replay)
                {
                    b.position = Vec3::from_array(pose.trajectory_position);
                    b.velocity = Vec3::from_array(pose.velocity);
                    b.in_air = pose.flags & ssx_formats::ghost::FLAG_IN_AIR != 0;
                    b.pose = Some(pose);
                }
                continue;
            }
            if let Some(pose) = b.playback.pose(&b.replay) {
                b.position = Vec3::from_array(pose.trajectory_position);
                b.velocity = Vec3::from_array(pose.velocity);
                b.in_air = pose.flags & ssx_formats::ghost::FLAG_IN_AIR != 0;
                b.pose = Some(pose);
            }
            // The playback op's time scale (`RewindPlayback_GhostPose` past its count test, 0x82C6530C), on the last
            // query's avoid flag and relays.
            if let Some(w) = b.wipeout.as_mut().filter(|_| b.playback.ring().len() >= 2) {
                // Docs/research/bots.md §10
                // the pose the playback reads: the trajectory where the last block put it, the delta the last
                // `DeltaTrajectory` op consumed ([`PLAYBACK_DELTA_TRANSLATION`])
                let avoid = (b.player_is_grinding && b.avoid_grind_collision).then_some(AvoidInputs {
                    position: b.position,
                    delta_translation: PLAYBACK_DELTA_TRANSLATION,
                    player_location: b.player_location,
                    player_velocity: b.player_velocity,
                });
                (w.time_scale, w.override_time_scale) = playback_time_scale(w.time_scale, avoid);
            }
            // `QueryTask_Ghost_PlayerCollisionGrinding` (within 20 m): `BLN_GhostAvoidGrindCollision` and the relays.
            b.avoid_grind_collision = b.position.distance(s.traj) < GHOST_GRINDING_DISTANCE;
            b.player_is_grinding = grinding && b.avoid_grind_collision;
            if b.avoid_grind_collision {
                (b.player_location, b.player_velocity) = (s.traj_cached, s.traj_velocity);
            }
            b.trigger_wipeout = false;
            if let Some(v) = ghost_query(b.request.collision, b.position, b.velocity, s.traj) {
                b.trigger_wipeout = true;
                b.contacts += 1;
                contact = Some(v);
            }
            if forced == Some(k) {
                b.trigger_wipeout = true;
            }
            // The racer's graph after the query: `layers_ghost_rewind`'s `sf_ghost_wipeout` on its game state.
            if let (Some(w), Some(flow)) = (b.wipeout.as_mut(), self.wipeout.as_deref()) {
                w.update(flow, b.trigger_wipeout, b.player_is_grinding, b.in_air, sim_dt_s * 60.0);
            }
        }
        if contact.is_some() {
            s.ghost_impact = contact;
        }
    }

    pub fn watching_ghosts(&self) -> bool {
        self.watcher
    }

    /// A watcher's ghost from its recording's start (`on`), or the racers as before any race (`!on`).
    pub fn watch_ghosts(&mut self, on: bool) {
        (self.watcher, self.running, self.watch_rate) = (on, on, 1.0);
        if !on {
            return;
        }
        for b in self.bots.iter_mut().filter(|b| b.request.ghost_type == GHOST_TYPE_LIVE_EVENT) {
            (b.clock, b.pose) = (BotClock::default(), None);
            b.play_again();
            (b.removed, b.ended, b.kept) = (false, None, None);
        }
    }

    /// A respawn (`Session::reset`): the playback waits for the next race start, every replay from its start; the
    /// restart reloads the ghost module (its shutdown 0x824BBA68 → 0x824B6CD8: the module's reset 0x824B6BB0
    /// releases every entry of the spawner, 0x82502878 at 0x824B6BD0, clears the records, 0x82539A58, and the slots'
    /// count, 0x824B6C08; the spawner's teardown 0x825029E8 at 0x824B6D04 clears +0xB8 at 0x82502A00 and destroys the
    /// entries' entities, [`spawner::Spawner::teardown`]): no racer holds an entity, none is fed, kept or removed, and
    /// the leaderboard's presence reads false until a racer is fed again. The racers the restart keeps get their slots
    /// again in their order (the ghost cache finds their ghosts in the storage, `GhostCache_Update` 0x8253FB78 state 1
    /// → `GhostManager_CreateGhostSlot`), each binding as it is made ([`Self::slot_made`], whose
    /// `Racers_SpawnEntities` makes the entities again); the drop screen's own or friend's request gets its slot when
    /// its reload ends ([`Self::reload_own_ghost`]: state 2 loads it again).
    pub fn reset(&mut self) {
        (self.running, self.ready_gate, self.watcher) = (false, false, false);
        if let Some(sp) = self.spawner.as_mut() {
            sp.teardown();
        }
        self.slots_made = 0;
        for b in &mut self.bots {
            b.slot = 0;
            b.clock = BotClock::default();
            (b.playback, b.pose) = (ssx_assets::ghosts::GhostPlayback::new(), None);
            if let Some(idle) = b.idle.as_mut() {
                idle.reset();
            }
            b.position = b.idle.as_ref().map_or(Vec3::ZERO, StartIdle::position);
            (b.velocity, b.factor, b.lead, b.height_left) = (Vec3::ZERO, 1.0, 0.0, f32::MAX);
            (b.finish_ms, b.removed) = (None, false);
            (b.kept, b.ended, b.entry, b.present) = (None, None, None, false);
            (b.trigger_wipeout, b.player_is_grinding, b.contacts) = (false, false, 0);
            (b.avoid_grind_collision, b.player_location, b.player_velocity) = (false, Vec3::ZERO, Vec3::ZERO);
            b.wipeout = self.wipeout.as_deref().map(wipeout::Wipeout::new);
            b.warp = crate::helicopter::WarpState::default();
        }
        for i in 0..self.bots.len() {
            if self.own_request.as_ref() != Some(&self.bots[i].request) {
                self.slot_made(i);
            }
        }
    }

    /// The racers' ops in the execution's scene after the step, and its render-state write: the racer a scene binds as
    /// `Ghost1` (racer 0, the DD Lhotse's Griff: `nis.md` §9.5) runs the binding's flow (`PTR_NisController`), so the
    /// scene node's tags land on its own game state (its `BLN_WarpedThisFrame`, `crate::nis::apply_warp_tags`) and,
    /// until the race start, its track's `AITrajectory` places its entity (in place of its idle, [`Self::step`]); then
    /// each racer's warp flag is counted (`GameObjectEntity_RenderObjState` 0x829C875C…0x829C8790, [`Bot::warp`]).
    pub fn after_scene(&mut self, s: &crate::rider::RiderState) {
        if let Some((intro, (_, p))) = ghost_binding(s)
            && let Some(b) = self.bots.first_mut()
        {
            crate::nis::apply_warp_tags(intro.node_game_state_events(), &mut b.warp.this_frame);
            if !self.running {
                b.position = p;
            }
        }
        for b in &mut self.bots {
            b.warp.end_step();
        }
    }

    /// The score manager's inputs of the racers: height, "Touch" (0.35 m, `IG_GHOST`) in `end`, points (`IRaceInterface`
    /// +0x50 as the `SCOR` handler set it, `GhostPlayback::points`); the
    /// slots after the bots' hold live racers ([`live::LiveSlots`]: no points, no collision), then the notified
    /// players' entities the score manager collected ([`Self::streamed_rival_slots`], [`rivals::StreamedRivals::input`]).
    pub fn racers(&self, w: &crate::rider::World) -> [Option<crate::event::RacerInput>; crate::event::MAX_RACERS] {
        let mut out = [None; crate::event::MAX_RACERS];
        let set = &w.triggers;
        let touches_end = |p: Vec3| {
            set.touching(p, crate::triggers::PLAYER_TOUCH_RADIUS, crate::triggers::IG_GHOST)
                .any(|i| set.volumes[i].name == "end")
        };
        for (k, id) in self.live_slots.occupants() {
            if let Some(r) = self.live.iter().find(|r| r.id == id) {
                out[k] = Some(crate::event::RacerInput {
                    y: Some(r.position.y),
                    touching_end: touches_end(r.position),
                    points: 0.0,
                    trigger_wipeout: false,
                    in_air: r.in_air,
                });
            }
        }
        for (k, b) in self.bots.iter().take(crate::event::MAX_RACERS).enumerate() {
            let touching_end = !b.removed && touches_end(b.position);
            out[k] = Some(crate::event::RacerInput {
                y: Some(b.position.y),
                touching_end,
                points: b.playback.points(),
                trigger_wipeout: b.trigger_wipeout,
                in_air: b.in_air,
            });
        }
        for (k, entry) in self.streamed_rival_slots() {
            out[k] = Some(self.streamed_rivals.input(entry, touches_end));
        }
        out
    }
}

pub mod idle;
mod leader;
pub mod live;
pub mod racers;
pub mod ribbon;
pub mod rivals;
pub mod spawner;
pub mod storage;
pub mod wipeout;

pub use idle::{RacerLevel, StartIdle, StartIdles};
pub use leader::{GHOST_TYPE_LIVE_EVENT, leader_ghost_request};
pub use racers::{FADE_STEP_S, KeptPin, RACER_POOL, RACER_SPHERE_RADIUS, RacerEntry, RacersView};

#[cfg(test)]
mod tests;
