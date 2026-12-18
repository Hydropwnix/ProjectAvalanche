mod animation;
mod model;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ssx_formats::ant::Value as AntValue;
use ssx_formats::attrib::Value;
use ssx_formats::crsf::{CrsfFile, SceneGraph};
use ssx_formats::ghost::{
    self, FLAG_BOARD_PARTICLE, FLAG_GROUND_RAY, GhostFile, PoseBlock, ROTATION_CHANNELS, TRANSLATION_CHANNELS,
    UserHeader,
};

use crate::anim_db::AssetDb;
use crate::anim_eval::Animator;
use crate::anim_rigops::LegRigOps;
use crate::character::{PaletteJoint, Skin, Srt};
use crate::object_mesh::ObjectMesh;
use crate::rig_anim::RigPose;
use crate::rigamate::RigamateRig;
use crate::track_objects::asset_file;
use crate::vault_db::{Db, Material, fnv1, refs, single, single_text};

pub use animation::*;
pub use model::*;

pub const GHOST_DIR: &str = "data/common/ghosts";
pub const MEDAL_LABELS: [&str; 3] =
    ["TXT_EXPLORE_GHOST_MEDAL_GOLD", "TXT_EXPLORE_GHOST_MEDAL_SILVER", "TXT_EXPLORE_GHOST_MEDAL_BRONZE"];
pub const EXPLORE_GHOST_TINT: u32 = 0xFF05_B8F3;
pub const SPAWN_TINT: u32 = 0xFF0C_0A28;
const VELOCITY_TICKS_PER_SECOND: f32 = 60.0;

pub fn tint_rgba(word: u32) -> [f32; 4] {
    let b = word.to_be_bytes();
    [b[3], b[2], b[1], b[0]].map(|x| f32::from(x) / 255.0)
}

pub fn replay_file(big_root: &Path, id: u32) -> Option<PathBuf> {
    crate::data_roots::find(big_root, &format!("{GHOST_DIR}/{id}.bin"))
}

pub fn disc_replay_ids(big_root: &Path) -> std::collections::BTreeSet<u32> {
    let files = crate::data_roots::files_in(big_root, GHOST_DIR, "bin");
    files.iter().filter_map(|p| p.file_stem()?.to_str()?.parse().ok()).collect()
}

pub fn read_replay(path: &Path) -> Result<GhostFile> {
    let data = ssx_rules::read::read_file_at_most(path, ssx_formats::ghost::REPLAY_BUFFER_SIZE as u64)?;
    GhostFile::from_container(&data).with_context(|| format!("parsing {}", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GhostPose {
    pub trajectory_rotation: [f32; 4],
    pub trajectory_position: [f32; 3],
    pub rotations: [[f32; 4]; 29],
    pub translations: [[f32; 3]; 12],
    pub flags: u8,
    pub classic_rig: bool,
    pub velocity: [f32; 3],
    pub snow_spray_carving: [f32; 3],
    pub snow_spray_speed: f32,
    pub landing_impact: f32,
    pub snow_coverage: f32,
}

impl GhostPose {
    pub fn of(b: &PoseBlock) -> Self {
        Self {
            trajectory_rotation: normalized(b.trajectory_rotation),
            trajectory_position: b.trajectory_position,
            rotations: std::array::from_fn(|i| b.rotation(i)),
            translations: std::array::from_fn(|i| b.translation(i)),
            flags: b.flags,
            classic_rig: b.classic_rig(),
            velocity: b.velocity(),
            snow_spray_carving: b.snow_spray_carving(),
            snow_spray_speed: ghost::unpack_half(b.snow_spray_speed),
            landing_impact: ghost::unpack_half(b.landing_impact),
            snow_coverage: f32::from(b.snow_coverage) / 255.0,
        }
    }

    pub fn blend(a: &Self, b: &Self, u: f32) -> Self {
        let near = if u < 0.5 { a.flags } else { b.flags };
        let repack = |v: [f32; 3], range: f32| ghost::unpack_vector(ghost::pack_vector(v, [range; 3]), [range; 3]);
        Self {
            trajectory_rotation: ghost::blend_rotation(a.trajectory_rotation, b.trajectory_rotation, u),
            trajectory_position: lerp3(a.trajectory_position, b.trajectory_position, u),
            rotations: std::array::from_fn(|i| {
                ghost::unpack_quaternion(ghost::pack_quaternion(ghost::blend_rotation(
                    a.rotations[i],
                    b.rotations[i],
                    u,
                )))
            }),
            translations: std::array::from_fn(|i| {
                repack(ghost::blend_lerp(a.translations[i], b.translations[i], u), ghost::CHANNEL_RANGE)
            }),
            flags: (near & !FLAG_GROUND_RAY) | (a.flags & b.flags & FLAG_GROUND_RAY),
            classic_rig: a.classic_rig,
            velocity: blend_velocity(a.velocity, b.velocity, u),
            snow_spray_carving: repack(
                ghost::blend_lerp(a.snow_spray_carving, b.snow_spray_carving, u),
                ghost::CARVING_RANGE,
            ),
            snow_spray_speed: requantize_half((b.snow_spray_speed - a.snow_spray_speed).mul_add(u, a.snow_spray_speed)),
            landing_impact: requantize_half((b.landing_impact - a.landing_impact).mul_add(u, a.landing_impact)),
            // TODO(guess): coverage lerps already-normalised endpoint floats, the game lerps raw bytes then × 1/255 (0x82C77040…90); settle: keep the endpoint bytes for last-bit parity.
            snow_coverage: (b.snow_coverage - a.snow_coverage).mul_add(u, a.snow_coverage),
        }
    }

    pub fn board_particle(&self) -> bool {
        self.flags & FLAG_BOARD_PARTICLE != 0
    }
}

fn requantize_half(value: f32) -> f32 {
    ghost::unpack_half(ghost::pack_half(value))
}

fn blend_velocity(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    let v = ghost::blend_lerp(a, b, u);
    let range = ssx_formats::vmx::mul(ghost::vector_length(v), f32::from_bits(0x3F80_20C5));
    ghost::unpack_vector(ghost::pack_vector(v, [range; 3]), [requantize_half(range); 3])
}

fn normalized(q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if n > 0.0 { q.map(|c| c / n) } else { [0.0, 0.0, 0.0, 1.0] }
}

fn lerp3(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u)
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn length3(v: [f32; 3]) -> f32 {
    v.iter().map(|c| c * c).sum::<f32>().sqrt()
}

fn nlerp(a: [f32; 4], b: [f32; 4], u: f32) -> [f32; 4] {
    let dot: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let s = if dot > 0.0 { 1.0 } else { -1.0 };
    normalized(std::array::from_fn(|i| a[i] + (s * b[i] - a[i]) * u))
}

#[derive(Clone, Debug)]
pub struct GhostReplay {
    pub id: u32,
    pub header: UserHeader,
    pub times: Vec<f32>,
    pub positions: Vec<[f32; 3]>,
    pub scores: Vec<f32>,
    pub poses: Vec<GhostPose>,
    pub rejected: usize,
}

impl GhostReplay {
    pub fn load(big_root: &Path, id: u32) -> Result<Self> {
        if let Some(file) = crate::content::GameContent::of(big_root).rival_replay(id) {
            let file = file.map_err(|e| anyhow::anyhow!("the package replay {id}: {e}"))?;
            return Self::from_file(id, &file);
        }
        let path = replay_file(big_root, id).with_context(|| format!("{GHOST_DIR}/{id}.bin not found"))?;
        Self::from_file(id, &read_replay(&path)?)
    }

    pub fn from_file(id: u32, file: &GhostFile) -> Result<Self> {
        let times = &file.stream(ssx_formats::ghost::POSI).context("no POSI stream")?.times;
        let (positions, scores, poses) = (file.positions()?, file.scores()?, file.poses()?);
        if positions.len() != times.len() || scores.len() != times.len() || poses.len() != times.len() {
            bail!("ghost {id}: the streams' sample counts differ");
        }
        let mut out = Self {
            id,
            header: file.header.clone(),
            times: Vec::new(),
            positions: Vec::new(),
            scores: Vec::new(),
            poses: Vec::new(),
            rejected: 0,
        };
        for (i, &t) in times.iter().enumerate() {
            if out.times.last().is_some_and(|&last| t <= last) {
                out.rejected += 1;
                continue;
            }
            out.times.push(t);
            out.positions.push(positions[i]);
            out.scores.push(scores[i]);
            out.poses.push(GhostPose::of(&poses[i]));
        }
        if out.times.is_empty() {
            bail!("ghost {id}: no samples");
        }
        Ok(out)
    }

    pub fn duration(&self) -> f32 {
        *self.times.last().unwrap_or(&0.0)
    }

    pub fn finished(&self, t: f32) -> bool {
        t > self.duration()
    }

    fn bracket(&self, t: f32) -> (usize, usize, f32) {
        let i = self.times.partition_point(|&x| x < t);
        if i == 0 {
            return (0, 0, 0.0);
        }
        if i == self.times.len() {
            let last = self.times.len() - 1;
            return (last, last, 0.0);
        }
        let (t0, t1) = (self.times[i - 1], self.times[i]);
        (i - 1, i, if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 })
    }

    pub fn position(&self, t: f32) -> [f32; 3] {
        let (a, b, u) = self.bracket(t);
        lerp3(self.positions[a], self.positions[b], u)
    }

    // PORT(choice): the trail's path between two samples (0.366 s, about 13 m apart at race speed) is the cubic through
    // both positions along both recorded velocities, where the rider itself is drawn on the straight line between them
    // as the console draws it. Over 61 disc replays with every second sample held out, the cubic misses the held-out
    // position by 0.25 m (median; 3.1 m at the 99th percentile), the straight line by 1.32 m (5.9 m). A velocity that
    // does not fit the samples (a replay written without velocities) gives way to the neighbours' slope, and no tangent
    // is longer than twice the chord, so the curve makes no loop where a rider crashes.
    pub fn trail_position(&self, t: f32) -> [f32; 3] {
        let (a, b, u) = self.bracket(t);
        if a == b || self.poses.len() != self.positions.len() || self.jumps(a) {
            return lerp3(self.positions[a], self.positions[b], u);
        }
        let h = self.times[b] - self.times[a];
        let (m0, m1) = (self.trail_tangent(a, a, h), self.trail_tangent(b, a, h));
        let (u2, u3) = (u * u, u * u * u);
        std::array::from_fn(|k| {
            (2.0 * u3 - 3.0 * u2 + 1.0) * self.positions[a][k]
                + (u3 - 2.0 * u2 + u) * m0[k]
                + (3.0 * u2 - 2.0 * u3) * self.positions[b][k]
                + (u3 - u2) * m1[k]
        })
    }

    pub fn jumped_between(&self, from: f32, to: f32) -> bool {
        let (first, last) = (self.times.partition_point(|&x| x <= from), self.times.partition_point(|&x| x < to));
        (first.max(1)..=last.min(self.times.len() - 1)).any(|b| self.jumps(b - 1))
    }

    fn jumps(&self, a: usize) -> bool {
        let Some((from, to)) = self.poses.get(a).zip(self.poses.get(a + 1)) else { return false };
        let speed = length3(from.velocity).max(length3(to.velocity)) * VELOCITY_TICKS_PER_SECOND;
        let span = length3(sub3(self.positions[a + 1], self.positions[a]));
        speed > 0.0 && span > (1.6 * speed + 12.0) * (self.times[a + 1] - self.times[a])
    }

    fn trail_tangent(&self, at: usize, segment: usize, h: f32) -> [f32; 3] {
        let chord = length3(sub3(self.positions[segment + 1], self.positions[segment]));
        let (mut before, mut after) = (at.saturating_sub(1), (at + 1).min(self.positions.len() - 1));
        if before < at && self.jumps(before) {
            before = at;
        }
        if after > at && self.jumps(at) {
            after = at;
        }
        let slope = sub3(self.positions[after], self.positions[before])
            .map(|d| d / (self.times[after] - self.times[before]).max(f32::EPSILON));
        let velocity = self.poses[at].velocity.map(|v| v * VELOCITY_TICKS_PER_SECOND);
        let off = length3(sub3(velocity, slope));
        let v = if off < length3(slope).max(5.0) { velocity } else { slope };
        let m = v.map(|x| x * h);
        let most = (2.0 * chord / length3(m).max(f32::EPSILON)).min(1.0);
        m.map(|x| x * most)
    }

    pub fn pose(&self, t: f32) -> GhostPose {
        let (a, b, u) = self.bracket(t);
        GhostPose::blend(&self.poses[a], &self.poses[b], u)
    }

    pub fn fed_score(&self, t: f32) -> f32 {
        let i = self.times.partition_point(|&x| x < t);
        self.scores.get((i + 1).min(self.scores.len().saturating_sub(1))).copied().unwrap_or(0.0)
    }

    pub fn time_below(&self, y: f32) -> Option<f32> {
        let i = self.positions.iter().position(|p| p[1] < y)?;
        if i == 0 {
            return Some(self.times[0]);
        }
        let (y0, y1) = (self.positions[i - 1][1], self.positions[i][1]);
        let u = if y0 > y1 { (y0 - y) / (y0 - y1) } else { 1.0 };
        Some(self.times[i - 1] + (self.times[i] - self.times[i - 1]) * u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_file_past_the_buffer_is_refused() {
        use ssx_formats::ghost::{RECORDER_BUILD, RECORDER_STREAMS, REPLAY_BUFFER_SIZE, UserHeader, compress};
        let dir = std::env::temp_dir().join(format!("ssx-ghost-replay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let header = UserHeader { gamertag: "Probe".into(), gear_flags: 0, score: 1, build: RECORDER_BUILD };
        let gcmp = compress(&GhostFile::empty(header, &RECORDER_STREAMS).unwrap().write().unwrap()).unwrap();
        let ok = dir.join("ok.bin");
        std::fs::write(&ok, &gcmp).unwrap();
        assert_eq!(read_replay(&ok).unwrap().header.score, 1);
        let big = dir.join("big.bin");
        let mut long = gcmp.clone();
        long.resize(REPLAY_BUFFER_SIZE + 1, 0);
        std::fs::write(&big, &long).unwrap();
        let e = format!("{:#}", read_replay(&big).unwrap_err());
        assert!(e.contains("larger than 290000 bytes"), "{e}");
        long.resize(4 << 20, 0);
        std::fs::write(&big, &long).unwrap();
        assert!(read_replay(&big).is_err());
        assert!(read_replay(&dir.join("missing.bin")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn auxiliary_pose() -> GhostPose {
        GhostPose {
            trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
            trajectory_position: [0.0; 3],
            rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
            translations: [[0.0; 3]; 12],
            flags: 0,
            classic_rig: false,
            velocity: [0.0; 3],
            snow_spray_carving: [0.0; 3],
            snow_spray_speed: 0.0,
            landing_impact: 0.0,
            snow_coverage: 0.0,
        }
    }

    #[test]
    fn auxiliary_halves_truncate_and_flush() {
        assert_eq!(requantize_half(1.0009), 1.0);
        assert_eq!(requantize_half(-1.0009), -1.0);
        assert_eq!(requantize_half(2f32.powi(-15)), 0.0);
        assert_eq!(requantize_half(-2f32.powi(-15)).to_bits(), (-0.0f32).to_bits());
        assert_eq!(requantize_half(2f32.powi(-14)), 2f32.powi(-14));
        assert_eq!(requantize_half(65536.0), 65536.0);
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        a.snow_spray_speed = 1.0;
        b.snow_spray_speed = 1.001_953_1;
        a.landing_impact = 2f32.powi(-14);
        assert_eq!(GhostPose::blend(&a, &b, 0.375).snow_spray_speed, 1.0);
        assert_eq!(GhostPose::blend(&a, &b, 0.5).landing_impact, 0.0);
    }

    #[test]
    fn auxiliary_carving_requantizes() {
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        let step = 1.5 / 512.0;
        b.snow_spray_carving = [step, -step, 2.0 * step];
        assert_eq!(GhostPose::blend(&a, &b, 0.5).snow_spray_carving, [0.0, -step, step]);
        a.snow_spray_carving = [0.75, -0.75, 0.0];
        assert_eq!(GhostPose::blend(&a, &a, 0.0).snow_spray_carving, a.snow_spray_carving);
    }

    #[test]
    fn auxiliary_coverage_stays_continuous() {
        let (a, mut b) = (auxiliary_pose(), auxiliary_pose());
        b.snow_coverage = 1.0 / 255.0;
        assert_eq!(GhostPose::blend(&a, &b, 0.5).snow_coverage, 0.5 / 255.0);
    }

    #[test]
    fn joint_translations_requantize_all_channels_in_biased_code_space() {
        let (a, mut b) = (auxiliary_pose(), auxiliary_pose());
        let step = 2.0 / 512.0;
        b.translations.fill([step, -step, 3.0 * step]);
        let pose = GhostPose::blend(&a, &b, 0.5);
        assert!(pose.translations.iter().all(|p| *p == [0.0, -step, step]));
        b.trajectory_position = [step, -step, 3.0 * step];
        assert_eq!(GhostPose::blend(&a, &b, 0.5).trajectory_position, [step / 2.0, -step / 2.0, 1.5 * step]);
    }

    #[test]
    fn joint_translation_grid_endpoints_and_vector_wrap() {
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        a.translations.fill([-2.0, 0.0, 511.0 / 256.0]);
        b.translations.fill([0.75, -0.75, 0.5]);
        assert_eq!(GhostPose::blend(&a, &b, 0.0).translations, a.translations);
        assert_eq!(GhostPose::blend(&a, &b, 1.0).translations, b.translations);
        let wrapped = ghost::unpack_vector(ghost::pack_vector([-2.0, 0.0, 2.0], [2.0; 3]), [2.0; 3]);
        assert_eq!(wrapped, [-2.0, 0.0, -2.0]);
    }

    #[test]
    fn auxiliary_velocity_repacks_blended_direction_and_length() {
        assert_eq!(blend_velocity([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], 0.5), [0.0; 3]);
        let out = blend_velocity([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.5);
        assert!(out[0] > 0.498 && out[0] < 0.5);
        assert_eq!(out[0], out[1]);
        assert_eq!(out[2], 0.0);
        let range = ghost::unpack_half(0x3c01);
        assert_eq!(blend_velocity([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0), [511.0 * range / 512.0, 0.0, 0.0]);
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        a.classic_rig = true;
        b.classic_rig = false;
        assert!(GhostPose::blend(&a, &b, 1.0).classic_rig);
    }

    #[test]
    fn tints() {
        let gold = tint_rgba(EXPLORE_GHOST_TINT);
        assert!((gold[0] - 243.0 / 255.0).abs() < 1e-6 && (gold[1] - 184.0 / 255.0).abs() < 1e-6);
        assert!((gold[2] - 5.0 / 255.0).abs() < 1e-6 && gold[3] == 1.0);
        assert_eq!(tint_rgba(SPAWN_TINT)[0], 40.0 / 255.0);
    }

    #[test]
    fn blend_takes_the_short_way() {
        let a = [0.0, 0.0, 0.0, 1.0];
        let b = [0.0, -0.382_683_43, 0.0, -0.923_879_5];
        let q = ghost::blend_rotation(a, b, 1.0);
        assert!((q[1] - 0.382_683_43).abs() < 1e-6 && (q[3] - 0.923_879_5).abs() < 1e-6);
    }

    #[test]
    fn blended_flags() {
        let pose = |flags| GhostPose {
            trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
            trajectory_position: [0.0; 3],
            rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
            translations: [[0.0; 3]; 12],
            flags,
            classic_rig: false,
            velocity: [0.0; 3],
            snow_spray_carving: [0.0; 3],
            snow_spray_speed: 0.0,
            landing_impact: 0.0,
            snow_coverage: 0.0,
        };
        let (a, b) = (pose(FLAG_GROUND_RAY), pose(FLAG_GROUND_RAY | FLAG_BOARD_PARTICLE));
        assert_eq!(GhostPose::blend(&a, &b, 0.49).flags, FLAG_GROUND_RAY);
        assert!(GhostPose::blend(&a, &b, 0.5).board_particle());
        assert_eq!(GhostPose::blend(&a, &pose(FLAG_BOARD_PARTICLE), 0.9).flags, FLAG_BOARD_PARTICLE);
    }

    #[test]
    fn brackets() {
        let pose = GhostPose {
            trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
            trajectory_position: [0.0; 3],
            rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
            translations: [[0.0; 3]; 12],
            flags: 0,
            classic_rig: false,
            velocity: [0.0; 3],
            snow_spray_carving: [0.0; 3],
            snow_spray_speed: 0.0,
            landing_impact: 0.0,
            snow_coverage: 0.0,
        };
        let r = GhostReplay {
            id: 1,
            header: UserHeader { gamertag: String::new(), gear_flags: 0, score: 0, build: 0 },
            times: vec![0.0, 0.5, 1.0],
            positions: vec![[0.0, 10.0, 0.0], [1.0, 9.0, 0.0], [3.0, 7.0, 0.0]],
            scores: vec![0.0; 3],
            poses: vec![pose; 3],
            rejected: 0,
        };
        assert_eq!(r.position(-1.0), [0.0, 10.0, 0.0]);
        assert_eq!(r.position(0.75), [2.0, 8.0, 0.0]);
        assert_eq!(r.position(2.0), [3.0, 7.0, 0.0]);
        assert!(r.finished(1.01) && !r.finished(1.0));
        assert_eq!(r.time_below(8.0), Some(0.75));
    }

    fn trail_replay(samples: &[([f32; 3], [f32; 3])]) -> GhostReplay {
        let header = UserHeader { gamertag: String::new(), gear_flags: 0, score: 0, build: 0 };
        GhostReplay {
            id: 1,
            header,
            times: (0..samples.len()).map(|i| i as f32).collect(),
            positions: samples.iter().map(|s| s.0).collect(),
            scores: vec![0.0; samples.len()],
            poses: samples.iter().map(|s| GhostPose { velocity: s.1.map(|v| v / 60.0), ..auxiliary_pose() }).collect(),
            rejected: 0,
        }
    }

    #[test]
    fn the_trail_follows_the_recorded_velocities_through_every_sample() {
        let arc = |t: f32| ([30.0 * t.sin(), 0.0, 30.0 * t.cos()], [30.0 * t.cos(), 0.0, -30.0 * t.sin()]);
        let r = trail_replay(&[arc(0.0), arc(1.0), arc(2.0), arc(3.0)]);
        for k in 0..=30 {
            let t = k as f32 * 0.1;
            let off = length3(sub3(r.trail_position(t), arc(t).0));
            assert!(off < 0.15, "{off} m off the arc at {t}");
        }
        assert!(length3(sub3(r.position(0.5), arc(0.5).0)) > 3.0, "the rider's own straight line cuts the corner");
        assert_eq!(r.trail_position(2.0), r.positions[2]);
    }

    #[test]
    fn a_replay_without_velocities_still_curves_and_a_jump_is_told() {
        let still = [0.0; 3];
        let r = trail_replay(&[([0.0; 3], still), ([10.0, 0.0, 0.0], still), ([20.0, 0.0, 10.0], still)]);
        assert!(r.trail_position(0.5)[2] < 0.0, "the neighbours' slope bends it");
        assert!(!r.jumped_between(0.0, 2.0));
        let v = [10.0, 0.0, 0.0];
        let r = trail_replay(&[([0.0; 3], v), ([10.0, 0.0, 0.0], v), ([500.0, 0.0, 0.0], v), ([510.0, 0.0, 0.0], v)]);
        assert!(!r.jumped_between(0.1, 0.9) && r.jumped_between(0.9, 1.1) && r.jumped_between(1.4, 1.5));
        assert!(!r.jumped_between(2.0, 2.5));
        assert!(r.trail_position(0.9)[0] <= 10.0, "no overshoot towards the far side of the jump");
    }
}
