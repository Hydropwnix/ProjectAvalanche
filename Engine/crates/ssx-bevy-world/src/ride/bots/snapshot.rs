//! The racers' pose blocks (`Docs/research/animation.md` §5.1): after every update the render-state write takes each
//! racer's world pose into its render state's newest snapshot ([`snapshot`]); every frame draws the last two blended at
//! the render clock ([`drawn`]), as the console's `LoopRender` did and as the port draws the rider and the helicopter.

use bevy::prelude::{Res, ResMut, Vec3, info, warn};
use ssx_assets::anim_db::AssetDb;
use ssx_physics::session::bots::{Bot, RACER_ALPHA_DRAWN_ABOVE};

use super::{BotVisual, Bots, alpha_inputs};
use crate::rider::anim::{JointRecord, interpolate_records, snapshot_block, world_records};

/// One update's pose block of a racer: its world joint records as its `GameObjectEntity` render state keeps them
/// ([`snapshot_block`] around the entity's position) and the header words the base interpolate compares (0x829F4780 →
/// 0x829F4B70): the warp count +0x10 (`Bot::warp`) and the mesh mask +0x20 (`entity+0x50 ? −1 : 0`, 0x829F06A0), whose
/// +0x50 is the draw flag `Racer_SetTint` 0x824FD6A0 writes (the racer's alpha above 2⁻²³) and the state's +4 copies
/// (0x829C84FC…0x829C851C). The model set +0x14 does not change during a ride; +0xC stays 1.
#[derive(Clone, Debug)]
pub(super) struct RacerSnapshot {
    records: Vec<JointRecord>,
    warps: u32,
    shown: bool,
}

/// The simulation phases the snapshots were taken in: the run, its steps (from 0 again after a restart) and the
/// ride's paused frames ([`crate::ride::PausedFrames`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SnapClock {
    run: u32,
    steps: u64,
    paused: u64,
}

/// After every simulation phase, after the racers' fades and ribbons (`super::fade_step`, `super::ribbon_step`): each
/// drawn racer's pose of the update — its graph stepped by the execution's ticks — as its render state's newest
/// snapshot, the one before kept as A (`RenderObjStateMgr_UpdateAllSlot14` 0x829E68E0 at 0x823D1AB4, after the racers
/// update: `GameObjectEntity_RenderObjState` 0x829C84D8 → 0x829F0E48). A paused frame runs the phase without the
/// update: the same pose under the flag its fade left. The update's own records, not the packed ones, are what the
/// racer's effects read: the `Board` record its snow sprays' locator (`EntityPoseLocation` 0x82995FA0 reads the
/// animation's pose, `crate::particles`), the `AITrajectory` record its trail's next step (`super::ribbon_step`). A
/// restart builds the level's render objects anew: their first update is drawn alone (0x829E1B70 → 0x829E20E8); a
/// racer without a pool entity holds none.
pub(super) fn snapshot(
    ride: Option<Res<crate::ride::Ride>>,
    paused: Option<Res<crate::ride::PausedFrames>>,
    bots: Option<ResMut<Bots>>,
) {
    let (Some(ride), Some(mut bots)) = (ride, bots) else { return };
    let Some(race) = ride.session.bots.as_ref() else { return };
    let phase = SnapClock { run: ride.run(), steps: ride.steps, paused: paused.map_or(0, |p| p.0) };
    let (fresh, updates) = match bots.snapped.replace(phase) {
        Some(last) if last == phase => return,
        Some(last) if last.run == phase.run && last.steps <= phase.steps => (false, phase.steps - last.steps),
        _ => (true, phase.steps.min(1)),
    };
    // the graphs' ticks: the execution's (`DT_TICKS × FLT_TimeDilation`, which the session's idles step on as well)
    let ticks = ride.last_exec.map_or(ssx_physics::DT_TICKS, |e| e.dt) * updates as f32;
    // (a watched ghost's recording at the watcher's rate: stopped, its body stops with it)
    let ticks = if race.watcher { ticks * race.watch_rate.abs() } else { ticks };
    let stopped = race.watcher && race.watch_rate == 0.0;
    let posing = fresh || updates > 0;
    let Bots { list, boards, points, nis_db, floats, .. } = &mut *bots;
    // A NIS binding the racer of `entitySet` "ghost" index 0 as `Ghost1` (the DD Lhotse's Griff): its track poses it.
    let intro = ride.state.start.as_ref().and_then(|l| l.intro.as_ref());
    let ghost = intro.and_then(|i| i.ghost().map(|g| (i, g)));
    // (its bundles as read ahead with the NIS, the heli grab's `IntroAssets::loaded`; else read now)
    if let Some((i, _)) = ghost
        && nis_db.as_ref().is_none_or(|(b, _)| *b != i.assets.nis.binding)
    {
        let read = match &i.assets.loaded {
            Some(db) => Ok(db.clone()),
            None => {
                let bundles: Vec<&str> = i.assets.nis.bundles.iter().map(String::as_str).collect();
                AssetDb::load(&ride.big_root, &bundles).map(std::sync::Arc::new)
            }
        };
        match read {
            Ok(db) => *nis_db = Some((i.assets.nis.binding.clone(), db)),
            Err(e) => warn!("bots: the NIS {} for its Ghost1: {e:#}", i.assets.nis.binding),
        }
    }
    let inputs = alpha_inputs(&ride, race);
    for (k, slot) in list.iter_mut().enumerate() {
        let Some(v) = slot.as_mut() else { continue };
        // `k` the request (`BotRace::requests`), `i` its racer; only a racer that holds a pool entity is drawn
        let Some((i, b)) = race.request_racer(k).filter(|(_, b)| b.entry.is_some()) else {
            v.snapshots = [None, None];
            (boards[k], points[k]) = (None, None);
            continue;
        };
        if fresh {
            v.snapshots = [None, None];
        }
        let bound = i == 0 && ghost.is_some();
        let shown = v.racer_alpha(b, inputs, bound) > RACER_ALPHA_DRAWN_ABOVE;
        let snap = if posing && !(stopped && v.snapshots[1].is_some()) {
            let nis = ghost.filter(|_| bound).zip(nis_db.as_ref());
            let nis = nis.and_then(|((_, (root, t, (q, p))), (_, db))| {
                let classic = b.pose.is_some_and(|block| block.classic_rig);
                let (pose, at) = v.anim.nis_pose(db, &v.rig, floats, root, t, p.to_array(), q.to_array(), classic)?;
                Some((pose.nodes, Vec3::from_array(at)))
            });
            // (nothing posed: the render state keeps the blocks it has, as an entity its last place)
            let Some((records, reference)) = pose_records(v, k, b, race.running, nis, ticks, ride.steps) else {
                continue;
            };
            boards[k] = v.rig.board.and_then(|j| records.get(j)).copied();
            points[k] = v.rig.rig.find("AITrajectory").and_then(|j| records.get(j)).copied();
            RacerSnapshot { records: snapshot_block(&records, reference), warps: b.warp.count, shown }
        } else {
            let Some(newest) = v.snapshots[1].as_ref() else { continue };
            RacerSnapshot { shown, ..newest.clone() }
        };
        let older = v.snapshots[1].take();
        v.snapshots = [Some(older.unwrap_or_else(|| snap.clone())), Some(snap)];
    }
}

/// Racer `v`'s world joint records of this update and its entity's position (the snapshot's reference point): a
/// scene's track while it binds the racer as `Ghost1` (`nis`); else the block the rewind playback wrote the racer —
/// none before the race start or while the ring holds fewer than two blocks (0x82C6530C writes nothing) — on its graph
/// stepped by `ticks`; without one its idle at the start slot (`nis.md` §6) as the session's racer left it
/// (`ssx_physics::session::bots::StartIdle`); once the playback ended, the last block (`Bot::pose`) under a kept racer's
/// `sf_ghost_idle` at its pin (`bots.md` §16), or held while a removed one fades out. `None`: nothing posed (no idle, a
/// graph that did not load). `steps` is the ride's step count (the wipeout's trigger reaches the graph once).
fn pose_records(
    v: &mut BotVisual,
    k: usize,
    b: &Bot,
    running: bool,
    nis: Option<(Vec<ssx_assets::character::Srt>, Vec3)>,
    ticks: f32,
    steps: u64,
) -> Option<(Vec<JointRecord>, Vec3)> {
    if b.kept.is_none() {
        v.anim.reset_kept();
    }
    // the update's `BLN_WarpedThisFrame` is both Rigamate rig ops' "Reset PSC history"
    if b.warp.this_frame {
        v.anim.reset_rig_history();
    }
    if let Some((nodes, at)) = nis {
        return Some((world_records(&v.rig.rig, &nodes, at), at));
    }
    let Some(block) = b.pose.as_ref().filter(|_| running) else {
        let idle = b.idle.as_ref()?;
        let (offset, q) = idle.frame();
        let (pose, at) = v.anim.idle_pose_at(&v.rig, idle.elapsed(), offset.to_array(), q.to_array())?;
        let at = Vec3::from_array(at);
        return Some((world_records(&v.rig.rig, &pose.nodes, at), at));
    };
    let (pose, at) = if b.ended.is_some() {
        // the playback is over: the element holds the last block written (`Bot::pose`); a kept racer idles in
        // `sf_ghost_idle` pinned at its trajectory, blended in over that block, a removed one holds it while it fades out
        v.anim.set_signal("BLN_TriggerWipeout", 0.0);
        match b.kept {
            Some(Some(pin)) => (v.anim.kept_pose(&v.rig, block, ticks, pin.rotation)?, pin.position),
            _ => (v.anim.pose(&v.rig, block, ticks), Vec3::from_array(block.trajectory_position)),
        }
    } else {
        // the step's `BLN_TriggerWipeout` reaches the graph's update once
        let wipeout = b.trigger_wipeout && v.trigger_step != Some(steps);
        if wipeout {
            v.trigger_step = Some(steps);
        }
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        v.anim.set_signal("BLN_TriggerWipeout", flag(wipeout));
        v.anim.set_signal("BLN_PlayerIsGrinding", flag(b.player_is_grinding));
        // the layer's game state from the session's `sf_ghost_wipeout` runtime
        v.anim.set_signal("BLN_InAir", flag(block.flags & ssx_formats::ghost::FLAG_IN_AIR != 0));
        if let Some(w) = &b.wipeout {
            v.anim.set_wipeout_weight(w.layer_weight);
            v.anim.set_signal("BLN_TriggerGetup", flag(w.trigger_getup));
        }
        let pose = v.anim.pose(&v.rig, block, ticks);
        let wipe: Vec<String> = v
            .anim
            .playing()
            .into_iter()
            .filter(|(n, w)| n.starts_with("bail_") && *w > 0.0)
            .map(|(n, w)| format!("{n} {w:.2}"))
            .collect();
        if wipe != v.wipeout_clips {
            info!("bot {k} ({}): wipeout layer {wipe:?} (contacts {})", v.name, b.contacts);
            v.wipeout_clips = wipe;
        }
        (pose, Vec3::from_array(block.trajectory_position))
    };
    let mut records = world_records(&v.rig.rig, &pose.nodes, at);
    // `BotIceAxeEquipped`: weight 1
    let axe = if b.replay.header.gear_flags & 2 != 0 { 1.0 } else { 0.0 };
    for &op in &v.axes {
        crate::rider::skin::prop_in_hands(&v.rig.rig, &mut records, op, axe);
    }
    Some((records, at))
}

/// Racer `v`'s pose block this frame, at 0x829E17A0's fraction `t` of the render clock between the last two updates
/// ([`blend`]), into its drawn records; returns whether the frame draws it, `None` without a snapshot.
pub(super) fn drawn(v: &mut BotVisual, t: f32) -> Option<bool> {
    let BotVisual { snapshots, drawn, .. } = v;
    let [Some(a), Some(b)] = snapshots else { return None };
    Some(blend(a, b, t, drawn))
}

/// The base interpolate of snapshots A and B at `t` (0x829F4780): per joint blended (0x829FE2E0,
/// [`interpolate_records`]), or across a header change (a warp, the draw flag) the nearer one whole
/// ([`crate::ride::snapshot_fraction`]), into `out`; returns the drawn snapshot's flag.
fn blend(a: &RacerSnapshot, b: &RacerSnapshot, t: f32, out: &mut Vec<JointRecord>) -> bool {
    let f = crate::ride::snapshot_fraction(a.warps == b.warps && a.shown == b.shown, t);
    interpolate_records(&a.records, &b.records, f, out);
    if f < 0.5 { a.shown } else { b.shown }
}

#[cfg(test)]
mod tests {
    use bevy::math::{Quat, Vec3};

    use super::{RacerSnapshot, blend};
    use crate::rider::anim::{JointRecord, snapshot_block};

    fn snap(x: f32, warps: u32, shown: bool) -> RacerSnapshot {
        let r = JointRecord { s: Vec3::ONE, q: Quat::from_rotation_y(x), p: Vec3::new(x, 1.0, 0.0) };
        RacerSnapshot { records: vec![r], warps, shown }
    }

    /// Two updates of one header blend at the render clock; a warp between them (`BLN_WarpedThisFrame` counted) or a
    /// changed draw flag draws the nearer one whole, the flag its own.
    #[test]
    fn the_pose_blocks_blend_unless_the_headers_differ() {
        let mut out = Vec::new();
        assert!(blend(&snap(0.0, 0, true), &snap(1.0, 0, true), 0.5, &mut out));
        assert!((out[0].p.x - 0.5).abs() < 1e-6, "the half-way blend");
        blend(&snap(0.0, 0, true), &snap(1.0, 1, true), 0.4, &mut out);
        assert_eq!(out[0].p.x, 0.0, "a warp: A below one half");
        blend(&snap(0.0, 0, true), &snap(1.0, 1, true), 0.5, &mut out);
        assert_eq!(out[0].p.x, 1.0, "a warp: B from one half");
        assert!(!blend(&snap(0.0, 0, false), &snap(1.0, 0, true), 0.25, &mut out), "A's flag below one half");
        assert!(blend(&snap(0.0, 0, false), &snap(1.0, 0, true), 0.75, &mut out), "B's from one half");
    }

    /// A racer's block holds float16 records around its entity's position: far from the origin its joints keep their
    /// place to the half's precision of the offset, not of the coordinate.
    #[test]
    fn the_block_is_packed_around_the_entity() {
        let at = Vec3::new(1832.5, 1201.25, -940.75);
        let r = JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: at + Vec3::new(0.1234, 0.9876, -0.0421) };
        let packed = snapshot_block(&[r], at);
        assert!((packed[0].p - r.p).abs().max_element() < 1e-3, "{:?} {:?}", packed[0].p, r.p);
    }
}
