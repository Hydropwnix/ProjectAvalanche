//! A network session's live racers drawn as the bots are (port feature, multiplayer phase 2; `Docs/architecture/
//! multiplayer.md` §5.4, decision D11's recommendation): each the character's own game object with its LODs and head
//! lamps (racer kind 1), or with the explore racers' fade and glitch (kind 2, the server's `ghost_style =
//! "hologram"`), posed from its `LivePose` view (`ssx_physics::session::bots::live`) through `GhostAnimation`. A racer
//! joins and leaves during the level: its model loads on a worker thread (the ride does not wait) and its entities are
//! spawned when it is there; every racer of the session is drawn, not only the score manager's six.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::Result;
use bevy::prelude::{Commands, Res, ResMut, info, warn};

use ssx_assets::content::characters::budget::RiderLooks;
use ssx_assets::content::characters::dress::LookChoice;
use ssx_content::{ContentId, Kind};
use ssx_physics::session::bots::{RACER_ALPHA_DRAWN_ABOVE, RacerAlphaInputs, racer_alpha, racer_label_colour};

use super::{BotVisual, Bots, FrameFacts, LoadedBot, RacerDraw, RacerSources, RacerSpawner, load_racer_as};
use crate::rider::anim::{JointRecord, world_records};

/// The game's replicated player ids start here (`GhostManager_CreateGhostSlot` 0x824B7050: `0x40000001 + n`): a live
/// racer's billboard id is this plus its rider number, apart from the explore ghosts' ids.
const PLAYER_IDS: u64 = 0x4000_0001;

/// A live racer's request colour: its name's colour is this packed as `Racer_SetTint` 0x824FD6A0 packs a request's
/// (`ssx_physics::session::bots::racer_label_colour`: gold 0xFFF3B805 at alpha 1, the explore racers' and bots').
// PORT(choice): a live racer's request colour is the explore racers' 0xFF05B8F3 (`[0x837E6FA8]`,
// `GameMode_BuildExploreGhostRequests` 0x82480840), its name drawn through the racers' tint path as theirs; the original
// has no real-time racers (its racers are replays with a request each), so no live player's colour to decode.
const NAME_COLOUR: u32 = 0xFF05_B8F3;

/// How a live racer looks: its name, its `character` key (an unknown key draws the game's fallback rider `griff`,
/// 0x8247ED34), its gear flags (bit 0 head lamp, bit 1 ice axe), the hologram style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveLook {
    pub name: String,
    pub character: u32,
    pub gear: u16,
    pub hologram: bool,
}

struct LiveVisual {
    id: u16,
    look: LiveLook,
    visual: BotVisual,
    trajectory: Option<JointRecord>,
    /// Its view's root as last drawn (`None`: no view): where its fade's update measures the player's distance from.
    root: Option<bevy::prelude::Vec3>,
    /// The drawn `Board` record and the view's pose block (its snow spray's inputs, `crate::particles`).
    spray: Option<(JointRecord, ssx_assets::ghosts::GhostPose)>,
    /// Its fade's entry ([`Self::fade_step`]).
    entry: ssx_physics::session::bots::RacerEntry,
}

type Loading = (LiveLook, Mutex<Receiver<Result<LoadedBot>>>);

/// Racer models loading at once (each a worker thread reading the rider bundle and the character's game object).
// PORT(choice): two loader threads at most, counted until each ends (also those whose racer left meanwhile), bound the
// threads and the memory a join flood can start; a port feature: the original has no live racers.
const MAX_LOADS: usize = 2;

/// A running loader thread, counted in [`LiveVisuals`]' loader count until the thread ends.
struct LoaderCount(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl Drop for LoaderCount {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// The frame's facts the live racers' update reads besides [`FrameFacts`]: the animation's ticks and
/// `Racers_UpdateFade`'s reads of the player and the game mode.
#[derive(Clone, Copy)]
pub(super) struct LiveFrame {
    pub facts: FrameFacts,
    pub dt_ticks: f32,
    pub inputs: RacerAlphaInputs,
}

/// The session's live racers' visuals: wanted (set by the network session), loading, drawn, failed.
#[derive(Default)]
pub struct LiveVisuals {
    wanted: BTreeMap<u16, LiveLook>,
    loading: BTreeMap<u16, Loading>,
    drawn: Vec<LiveVisual>,
    failed: BTreeMap<u16, String>,
    /// The loader threads running (those of racers that left too).
    loaders: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// This client's network tick at the drawn frame (the session sets it every frame): the live racers' view time.
    pub now: f64,
    // resources (net6)
    /// The level's riders' decision with its bots (`content.md` §17.10): a live racer's look is decided after it.
    riders: std::sync::Arc<RiderLooks>,
    /// The tint word of the racers' records (`Racer_SetTint` 0x824FD6A0's colour): a notified BigWorld player's
    /// record's +0x189C (the bind's 0x8250160C `addi r24,r26,0x188c` with r26 = record+0x10, 0x82501490)
    /// ([`Self::set_tint`]); `None` for the live racers, [`NAME_COLOUR`].
    tint: Option<u32>,
}

impl LiveVisuals {
    // resources (net6)
    /// No racer yet, the level's riders' decision `riders` taken before theirs.
    pub(super) fn with_riders(riders: RiderLooks) -> Self {
        LiveVisuals { riders: std::sync::Arc::new(riders), ..Default::default() }
    }

    /// No racer yet, the riders' decision `self`'s: the visuals of another kind of remote racer (BigWorld's streamed
    /// players, [`Self::update_streamed`]).
    pub(super) fn sibling(&self) -> Self {
        LiveVisuals { riders: self.riders.clone(), ..Default::default() }
    }

    /// The racers' records' tint word ([`Self::tint`]).
    pub fn set_tint(&mut self, tint: u32) {
        self.tint = Some(tint);
    }

    /// A racer to draw with `look` (a changed look loads it again).
    pub fn want(&mut self, id: u16, look: LiveLook) {
        if self.wanted.get(&id) != Some(&look) {
            self.failed.remove(&id);
            self.wanted.insert(id, look);
        }
    }

    /// A racer that left.
    pub fn forget(&mut self, id: u16) {
        self.wanted.remove(&id);
        self.failed.remove(&id);
    }

    /// The racers wanted now.
    pub fn wanted_ids(&self) -> Vec<u16> {
        self.wanted.keys().copied().collect()
    }

    /// The racers drawn now.
    pub fn drawn(&self) -> usize {
        self.drawn.len()
    }

    /// Whether the racer of rider number `id` is drawn now: its model is there, its view placed it this frame, its
    /// alpha is above 2⁻²³ as a bot's (`super::Bots::drawn_racer`) and its size metric selects a LOD
    /// (`RacerDraw::place`). A live racer carries no ribbon, and its HUD name (`HUD_GhostList` 0x8253C7C8: alpha
    /// k = 1 − z/120 of the racer's) ends at 120 m, where the size metric r / (d · tan(fov/2)) is above the 0.002
    /// cut-off for any bounds radius above 0.24 m at a field up to 90° (a rider with its board is larger; the
    /// characters' last LOD threshold is 0: alex, griff, mac, moby, tyler at [0.4, 0.0]), so its body is the form that
    /// counts.
    #[cfg(feature = "scripts")]
    pub fn drawn_rider(&self, id: u16) -> bool {
        self.drawn.iter().any(|r| {
            r.id == id && r.trajectory.is_some() && r.visual.alpha > RACER_ALPHA_DRAWN_ABOVE && r.visual.lod.is_some()
        })
    }

    /// Each drawn racer with a view: its rider number, its drawn `Board` record and its view's pose block (the snow
    /// spray's driver reads the block's game state, as a bot's its replay's).
    pub fn sprays(&self) -> impl Iterator<Item = (u16, JointRecord, &ssx_assets::ghosts::GhostPose)> + '_ {
        self.drawn.iter().filter_map(|r| r.spray.as_ref().map(|(board, pose)| (r.id, *board, pose)))
    }

    /// Each drawn racer's name over its head (`HUD_GhostList`, `ssx_ui::game::hud::billboards`) in its request colour
    /// under its alpha (the records' tint, [`Self::set_tint`], else [`NAME_COLOUR`]).
    pub fn billboards(&self) -> Vec<ssx_ui::game::hud::billboards::Ghost> {
        self.drawn
            .iter()
            .filter_map(|r| {
                let t = r.trajectory?;
                Some(ssx_ui::game::hud::billboards::Ghost {
                    id: PLAYER_IDS + u64::from(r.id),
                    name: r.look.name.clone(),
                    colour: racer_label_colour(self.tint.unwrap_or(NAME_COLOUR), r.visual.alpha),
                    position: t.p.to_array(),
                })
            })
            .collect()
    }

    /// One fade update of each drawn hologram-style racer (`super::fade_step`, after the bots'): its entry's fade, the
    /// on-screen test in the racers' `view` and the squared distance from the player's trajectory point `traj`, both
    /// at its view's root as last drawn.
    // PORT(choice): a live racer holds an entry from its first drawn frame on and measures the distance and the
    // on-screen test from its view as the last rendered frame posed it (the view follows this client's network tick,
    // set every frame); the original has no live racers, its racers are activated by the racers manager
    // (`Racers_Activate` 0x82501438) and its updates read their replays' positions at the step.
    pub(super) fn fade_step(
        &mut self,
        traj: bevy::prelude::Vec3,
        view: &ssx_physics::session::bots::RacersView,
        racers: usize,
        rng: &mut dyn ssx_assets::career::random::GameRandom,
    ) {
        for r in &mut self.drawn {
            if r.visual.racer_type == 2
                && let Some(root) = r.root
            {
                r.entry.update(super::FADE_STEP_S, false);
                let visible = view.sees(root, super::RACER_SPHERE_RADIUS);
                let (updates, fade) = (r.entry.updates, r.entry.fade);
                r.visual.fade_update(updates, fade, visible, root.distance_squared(traj), racers, rng);
            }
        }
    }

    /// The live racers of `race` posed at [`Self::now`] and placed (`super::update`, after the bots).
    pub(super) fn update(
        &mut self,
        race: &ssx_physics::session::bots::BotRace,
        ride: &crate::ride::Ride,
        frame: LiveFrame,
        draw: &mut RacerDraw,
    ) {
        let LiveFrame { facts, dt_ticks, inputs } = frame;
        // Docs/research/bots.md §13
        // PORT(choice): a live racer's `IRaceInterface` +0x28 (`Racers_UpdateFade`'s Explore test, 0x825021E4…
        // 0x82502210) is the race clock in ms, the value the score manager writes into each unfinished racer it holds
        // (0x824CC520…0x824CC534), whichever score slot the port gives the live racer (re-chosen each second, or none);
        // the original has no live racers, its racers' +0x28 is written per racer of its rival list.
        let clock_ms = ride.session.event.clock.ms();
        for r in &mut self.drawn {
            let view = race.live.iter().find(|l| l.id == r.id).and_then(|l| l.pose.view(self.now));
            let Some(view) = view else {
                draw.hide(&r.visual);
                (r.trajectory, r.spray, r.root) = (None, None, None);
                continue;
            };
            r.root = Some(view.root);
            let v = &mut r.visual;
            if v.racer_type == 2 {
                draw.holo(v);
            }
            // its alpha as the racers': no NIS binds a live racer (the scenes' `Ghost1` is the first bot)
            let fade = if v.racer_type == 2 { v.fade.alpha } else { 1.0 };
            v.alpha = racer_alpha(v.racer_type, fade, inputs, false, clock_ms);
            let shown = v.alpha > RACER_ALPHA_DRAWN_ABOVE;
            let in_air = view.pose.flags & ssx_formats::ghost::FLAG_IN_AIR != 0;
            v.anim.set_signal("BLN_InAir", if in_air { 1.0 } else { 0.0 });
            // the joints one interval late, the trajectory rotation turned on with the root
            let posed = ssx_assets::ghosts::GhostPose { trajectory_rotation: view.rotation, ..view.pose };
            let pose = v.anim.pose(&v.rig, &posed, dt_ticks);
            let mut records = world_records(&v.rig.rig, &pose.nodes, view.root);
            // `BotIceAxeEquipped`'s weight by the look's ice axe
            let axe = if r.look.gear & 2 != 0 { 1.0 } else { 0.0 };
            for &op in &v.axes {
                crate::rider::skin::prop_in_hands(&v.rig.rig, &mut records, op, axe);
            }
            // `BotHeadlampOn` (`NightDrop` ∧ the head lamp item); a live racer rides from its first sample
            let lamp_on = facts.night && r.look.gear & 1 != 0;
            let (board, trajectory) = draw.place(&format!("live rider {}", r.id), v, &records, facts, lamp_on, shown);
            r.trajectory = trajectory;
            r.spray = board.map(|b| (b, view.pose));
        }
    }
}

/// Whether every value of a streamed pose block is finite.
fn finite_pose(p: &ssx_assets::ghosts::GhostPose) -> bool {
    let all = |v: &[f32]| v.iter().all(|x| x.is_finite());
    all(&p.trajectory_rotation)
        && all(&p.trajectory_position)
        && p.rotations.iter().all(|q| all(q))
        && p.translations.iter().all(|t| all(t))
}

impl LiveVisuals {
    /// One fade update of each drawn streamed player (`super::fade_step`, before the bots: a notified player's record
    /// key is below every racer's in the map): its entry's count `updates` this phase (`behind` updates before the
    /// last) and fade (`sp`'s, [`ssx_physics::session::bots::spawner::Entry::fade`]), the screen test in the racers'
    /// `view` at its entity and the squared distance from the player's trajectory point `traj` (the far fade).
    pub(super) fn fade_step_streamed(
        &mut self,
        sp: &ssx_physics::session::bots::spawner::Spawner,
        (traj, view, behind): (bevy::prelude::Vec3, &ssx_physics::session::bots::RacersView, u32),
        racers: usize,
        rng: &mut dyn ssx_assets::career::random::GameRandom,
    ) {
        for r in &mut self.drawn {
            let Some(e) = sp.entries.get(usize::from(r.id)) else { continue };
            let (Some(root), Some(updates)) = (e.position(), e.fade.updates.checked_sub(behind)) else { continue };
            let visible = view.sees(root, super::RACER_SPHERE_RADIUS);
            r.visual.fade_update(updates, e.fade.fade, visible, root.distance_squared(traj), racers, rng);
        }
    }

    /// The streamed players posed from their entries' rings at the session's clock
    /// ([`ssx_physics::session::bots::spawner::Entry::pose`]) and placed (`super::update`, after the live racers): the
    /// type-2 alpha of its fade ([`racer_alpha`]; the spawner is a Global Event ride's, game mode 3, so the Explore
    /// test never holds), its ice axe and head lamp by its gear bits.
    pub(super) fn update_streamed(
        &mut self,
        race: &ssx_physics::session::bots::BotRace,
        (frame, part): (LiveFrame, f32),
        draw: &mut RacerDraw,
    ) {
        let LiveFrame { facts, dt_ticks, inputs } = frame;
        let sp = race.spawner.as_ref();
        for r in &mut self.drawn {
            // PORT(choice): a streamed pose block with a value that is not finite (a hostile or broken sender's) is not
            // drawn; the console posed its entity with whatever the block held.
            let entry = sp.and_then(|sp| sp.entries.get(usize::from(r.id)));
            let pose = entry.and_then(|e| e.drawn_pose(part)).filter(finite_pose);
            let Some(pose) = pose else {
                draw.hide(&r.visual);
                (r.trajectory, r.spray, r.root) = (None, None, None);
                continue;
            };
            let root = bevy::prelude::Vec3::from_array(pose.trajectory_position);
            r.root = Some(root);
            let v = &mut r.visual;
            draw.holo(v);
            // no NIS scene binds a streamed player's entity (the scenes' `Ghost1` is the first bot)
            v.alpha = racer_alpha(v.racer_type, v.fade.alpha, inputs, false, 0);
            let shown = v.alpha > RACER_ALPHA_DRAWN_ABOVE;
            let in_air = pose.flags & ssx_formats::ghost::FLAG_IN_AIR != 0;
            v.anim.set_signal("BLN_InAir", if in_air { 1.0 } else { 0.0 });
            let posed = v.anim.pose(&v.rig, &pose, dt_ticks);
            let mut records = world_records(&v.rig.rig, &posed.nodes, root);
            let axe = if r.look.gear & 2 != 0 { 1.0 } else { 0.0 };
            for &op in &v.axes {
                crate::rider::skin::prop_in_hands(&v.rig.rig, &mut records, op, axe);
            }
            let lamp_on = facts.night && r.look.gear & 1 != 0;
            let (board, trajectory) =
                draw.place(&format!("streamed player {}", r.id), v, &records, facts, lamp_on, shown);
            r.trajectory = trajectory;
            r.spray = board.map(|b| (b, pose));
        }
    }
}

/// Loads the wanted racers' models on worker threads and spawns them when they arrive; despawns the racers that left
/// (`PostUpdate`, before the racers' update).
pub(super) fn spawn_live(
    bots: Option<ResMut<Bots>>,
    root: Option<Res<ssx_bevy_render::lighting::BigRoot>>,
    mut spawner: RacerSpawner,
) {
    let (Some(mut bots), Some(root)) = (bots, root) else { return };
    let bots = &mut *bots;
    // maps (net8): the level's racers' vault track (a drop's; a map's base drop's or none)
    let vault_track = bots.vault_track.clone();
    let Bots { live, streamed, board_mesh, .. } = bots;
    spawn_visuals(live, &root.0, vault_track.as_ref(), board_mesh.as_ref(), &mut spawner);
    spawn_visuals(streamed, &root.0, vault_track.as_ref(), board_mesh.as_ref(), &mut spawner);
}

/// [`spawn_live`] for one kind of remote racer.
fn spawn_visuals(
    live: &mut LiveVisuals,
    root: &std::path::Path,
    vault_track: Option<&String>,
    board_mesh: Option<&(
        bevy::prelude::Handle<bevy::prelude::Mesh>,
        bevy::prelude::Handle<ssx_bevy_render::materials::character::CharacterMaterial>,
    )>,
    spawner: &mut RacerSpawner,
) {
    // the racers that left
    let gone: Vec<u16> = live.drawn.iter().map(|r| r.id).filter(|id| !live.wanted.contains_key(id)).collect();
    for id in gone {
        if let Some(k) = live.drawn.iter().position(|r| r.id == id) {
            let r = live.drawn.remove(k);
            despawn(&mut spawner.commands, &r.visual);
            info!("live rider {id} ({}): left", r.look.name);
        }
    }
    live.loading.retain(|id, _| live.wanted.contains_key(id));
    // a look that changed: drawn again
    let changed: Vec<u16> =
        live.drawn.iter().filter(|r| live.wanted.get(&r.id) != Some(&r.look)).map(|r| r.id).collect();
    for id in changed {
        if let Some(k) = live.drawn.iter().position(|r| r.id == id) {
            let r = live.drawn.remove(k);
            despawn(&mut spawner.commands, &r.visual);
        }
    }
    // new loads, at most [`MAX_LOADS`] at a time (a server that makes riders come and go every frame starts no more)
    let starts: Vec<(u16, LiveLook)> = live
        .wanted
        .iter()
        .filter(|(id, _)| {
            !live.loading.contains_key(id) && !live.failed.contains_key(id) && !live.drawn.iter().any(|r| r.id == **id)
        })
        .take(MAX_LOADS.saturating_sub(live.loaders.load(std::sync::atomic::Ordering::Acquire)))
        .map(|(id, look)| (*id, look.clone()))
        .collect();
    for (id, look) in starts {
        let (tx, rx) = std::sync::mpsc::channel();
        let (root, track, l) = (root.to_path_buf(), vault_track.cloned(), look.clone());
        // resources (net6): the racers drawn or loading before it take their share of the budget first
        let before: Vec<u32> = live
            .drawn
            .iter()
            .map(|r| r.look.character)
            .chain(live.loading.values().map(|(l, _)| l.character))
            .collect();
        let riders = live.riders.clone();
        live.loaders.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let count = LoaderCount(live.loaders.clone());
        let spawned = std::thread::Builder::new().name(format!("live rider {id} loader")).spawn(move || {
            let _count = count;
            let _ = tx.send(load_live(&root, track.as_deref(), &l, &riders, &before));
        });
        match spawned {
            Ok(_) => {
                live.loading.insert(id, (look, Mutex::new(rx)));
            }
            Err(e) => {
                live.failed.insert(id, e.to_string());
            }
        }
    }
    // arrivals: one spawn a frame (each uploads its meshes and textures)
    let mut arrived = None;
    for (&id, (look, rx)) in &live.loading {
        let got = match rx.lock() {
            Ok(rx) => rx.try_recv(),
            Err(_) => Err(TryRecvError::Disconnected),
        };
        match got {
            Ok(r) => {
                arrived = Some((id, look.clone(), r));
                break;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                arrived = Some((id, look.clone(), Err(anyhow::anyhow!("the loader ended without a model"))));
                break;
            }
        }
    }
    if let Some((id, look, result)) = arrived {
        live.loading.remove(&id);
        match result {
            Ok(b) => {
                let t0 = std::time::Instant::now();
                let visual = spawner.spawn_racer(board_mesh, b);
                info!(
                    "live rider {id} ({}): drawn as {} ({} style), spawned in {:.2} ms",
                    look.name,
                    visual.name,
                    if look.hologram { "hologram" } else { "character" },
                    t0.elapsed().as_secs_f64() * 1000.0
                );
                let entry = ssx_physics::session::bots::RacerEntry::activated();
                live.drawn.push(LiveVisual { id, look, visual, trajectory: None, root: None, spray: None, entry });
            }
            Err(e) => {
                warn!("live rider {id} ({}): not drawn: {e:#}", look.name);
                live.failed.insert(id, format!("{e:#}"));
            }
        }
    }
}

/// A live racer's model on a worker thread: the character's game object (`load_racer_as`), racer kind 2 for the
/// hologram style, else 1; no start slot (it rides from its samples). Its look is the riders' decision's for its
/// character, taken after the level's and the racers `before` it (`content.md` §17.10).
fn load_live(
    root: &std::path::Path,
    track: Option<&str>,
    look: &LiveLook,
    level: &RiderLooks,
    before: &[u32],
) -> Result<LoadedBot> {
    let floats = ssx_assets::rig_anim::float_dofs(root)?;
    let db = ssx_assets::anim_db::AssetDb::load(root, &[ssx_assets::rig_anim::RIG_BUNDLE])?;
    let content = ssx_assets::content::GameContent::of(root);
    let (name, added) = live_rider(&content, look.character);
    let id_of = |key: u32| {
        let (name, added) = live_rider(&content, key);
        added.or_else(|| ContentId::new(ssx_content::BASE_NAMESPACE, Kind::Character, name).ok())
    };
    let mut ids: Vec<ContentId> = before.iter().filter_map(|&k| id_of(k)).collect();
    ids.extend(id_of(look.character));
    let choice = content.more_rider_looks(level, &ids).1.pop().unwrap_or(LookChoice::Disc);
    let src = RacerSources { root, track, db: &db, floats: &floats };
    load_racer_as(&src, name, look.gear, if look.hologram { 2 } else { 1 }, &choice, added.as_ref())
}

// resources (net6)
/// A remote rider's key (`Appearance::character`, `modding.md` §5.4): a disc rider's name; a rider a server's resource
/// adds (its stand-in's name and its id: every player of the session mounts it); any other key the game's fallback
/// rider `griff` (0x8247ED34), never an error or an invisible rider.
fn live_rider(content: &ssx_assets::content::GameContent, key: u32) -> (&'static str, Option<ContentId>) {
    let name = ssx_physics::session::bots::character_name(key);
    if ssx_formats::attrib::fnv1(name.as_bytes()) == key {
        return (name, None);
    }
    match content.session_rider(key) {
        Some((id, stand_in)) => {
            (ssx_physics::session::bots::character_name(ssx_formats::attrib::fnv1(stand_in.as_bytes())), Some(id))
        }
        None => (name, None),
    }
}

fn despawn(commands: &mut Commands, v: &BotVisual) {
    if let Ok(mut e) = commands.get_entity(v.root) {
        e.despawn();
    }
}
