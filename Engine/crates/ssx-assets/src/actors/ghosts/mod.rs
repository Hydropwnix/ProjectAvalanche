//! The rival ghosts of a drop as the game plays them (`Docs/file-formats/ghost.md`, `Docs/research/events.md` §11):
//! the replays, their playback and the ghost game object. Requests: `GameMode_StartDrop` 0x82483248 → 0x82480840
//! (labels 0x820243C4, file 0x8253EB68); playback `GhostManager_Update` 0x824B61B0 ([`GhostPlayback`]: clock
//! 0x824B5D98 / 0x824B5E50, entries 0x82539608, `POSI` 0x82539C78, `GMPY` ring 0x82C65040 → 0x82C652B0 → 0x82C763E8,
//! `SCOR` 0x824B5690, end 0x8253A620); pose [`GhostAnimation`] (`RewindController_RiderPose` 0x82C786B8).

mod animation;
mod idle;
mod model;
pub mod playback;
// smooth trails (pull request #168)
mod trail;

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
pub use idle::{GhostIdle, place_trajectory};
pub use model::*;
pub use playback::{Feed, GhostPlayback, trajectory_point};
pub use trail::PlayedBlocks;

/// The replays' folder inside an archive (`cache3.big`).
pub const GHOST_DIR: &str = "data/common/ghosts";
/// `TXT_EXPLORE_GHOST_MEDAL_*` (0x820243C4): the names of the ranked rivals, best first.
pub const MEDAL_LABELS: [&str; 3] =
    ["TXT_EXPLORE_GHOST_MEDAL_GOLD", "TXT_EXPLORE_GHOST_MEDAL_SILVER", "TXT_EXPLORE_GHOST_MEDAL_BRONZE"];
/// The tint of every explore ghost (request +0x74 = `[0x837E6FA8]`, 0x82480A04).
pub const EXPLORE_GHOST_TINT: u32 = 0xFF05_B8F3;
/// The tint a racer gets when spawned (`[0x837F153C]`, 0x825037C0), before its request's colour.
pub const SPAWN_TINT: u32 = 0xFF0C_0A28;

/// A packed colour as `FUN_824FD430` reads it: bytes 3, 2, 1, 0 / 255 (`TintColour`; 0x824FD6A0 takes the racer's
/// fade).
pub fn tint_rgba(word: u32) -> [f32; 4] {
    let b = word.to_be_bytes();
    [b[3], b[2], b[1], b[0]].map(|x| f32::from(x) / 255.0)
}

/// The replay of ghost `id` under the mounted packages or the extracted archives (`data/common/ghosts/<id>.bin`; the
/// disc keeps it in `cache3`, a DLC package at its root).
pub fn replay_file(big_root: &Path, id: u32) -> Option<PathBuf> {
    crate::data_roots::find(big_root, &format!("{GHOST_DIR}/{id}.bin"))
}

/// The ids of the replay files the extracted archives and the mounted DLC packages hold (`<id>.bin`, [`replay_file`]'s
/// folder; 727 on the disc).
pub fn disc_replay_ids(big_root: &Path) -> std::collections::BTreeSet<u32> {
    let files = crate::data_roots::files_in(big_root, GHOST_DIR, "bin");
    files.iter().filter_map(|p| p.file_stem()?.to_str()?.parse().ok()).collect()
}

/// The replay file at `path` as `GhostManager_LoadGhostFile` 0x824B7480 takes it: a regular file of at most the replay
/// buffer ([`ssx_formats::ghost::REPLAY_BUFFER_SIZE`], 290 000 bytes; the loader drops a larger one), read no further
/// than that, then inflated and parsed.
pub fn read_replay(path: &Path) -> Result<GhostFile> {
    let data = ssx_rules::read::read_file_at_most(path, ssx_formats::ghost::REPLAY_BUFFER_SIZE as u64)?;
    GhostFile::from_container(&data).with_context(|| format!("parsing {}", path.display()))
}

/// One sample's pose block, unpacked (`ssx_formats::ghost::PoseBlock`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GhostPose {
    /// The `AITrajectory` DOF: world rotation `x, y, z, w` and the trajectory point.
    pub trajectory_rotation: [f32; 4],
    pub trajectory_position: [f32; 3],
    /// Local rotations of the 29 rewind joints (`ssx_physics::graph::REWIND_ROTATIONS` order).
    pub rotations: [[f32; 4]; 29],
    /// Local translations of the 12 rewind joints (`REWIND_TRANSLATIONS` order).
    pub translations: [[f32; 3]; 12],
    /// The block's flag byte (`ssx_formats::ghost::FLAG_*`; `PoseBlock::flags`).
    pub flags: u8,
    /// `BLN_ClassicRig` (`PoseBlock::classic_rig`: recordings of builds ≤ 434 653).
    pub classic_rig: bool,
    /// `VEC_Velocity` (m per 1/60-s tick): written by 0x82C786B8 from the block (0x82C78CC4…0x82C78D84) — what a bot's
    /// collision query relays. Always `velocity_code`'s direction over the block's speed half.
    pub velocity: [f32; 3],
    /// The block's +0x1C as it holds it: the direction (bits 0…29), `BLN_IsGrinding` (bit 30), `BLN_IsBoosting` (bit
    /// 31). The blend writes the packed lerp and either block's two bits; the ring's pose (`playback::ring_pose`,
    /// 0x82C79E90) then the trajectory vector's w lane (0x82C79FE8 stores all 16 bytes at +0x10).
    pub velocity_code: u32,
    /// `VEC_GroundRayNormal` (+0x34 over ±2): what the trajectory curve's in-air switch reads (0x82C798F0); the blend
    /// lerps it and packs it again (0x82C7720C…0x82C77270).
    pub ground_normal: [f32; 3],
    /// The block's snow-spray game state (`ghost.md` §3) a bot's `lod_snowspray` driver reads (`particles.md` §6.5).
    pub snow_spray_carving: [f32; 3],
    pub snow_spray_speed: f32,
    pub landing_impact: f32,
    /// `FLT_SurfaceWeightSnowCoverage` as the blend 0x82C763E8 hands it to the game state: a float, written through
    /// the handle +0x5C's setter at 0x82C77AD4 and never turned back into a byte ([`blend_coverage`]).
    pub snow_coverage: f32,
    /// The block's +0x21 (`FLT_SurfaceWeightSnowCoverage` × 255, truncated), the byte the blend reads (0x82C77040 /
    /// 0x82C77044). 0 in a blended pose: the blend never writes its output's +0x21, and both of its callers zero it
    /// before the call (`RewindPlayback_GhostPose` at 0x82C65410, `FUN_82C79DC8` at 0x82C79DE4).
    pub snow_coverage_code: u8,
    /// `FLT_DepthBelowSnow` (+0x3C); the blend lerps the halves and truncates the result back to one
    /// (0x82C77048…0x82C771A0).
    pub depth_below_snow: f32,
}

impl GhostPose {
    /// A block unpacked as `RewindController_RiderPose` 0x82C786B8 reads it.
    pub fn of(b: &PoseBlock) -> Self {
        Self {
            trajectory_rotation: normalized(b.trajectory_rotation),
            trajectory_position: b.trajectory_position,
            rotations: std::array::from_fn(|i| b.rotation(i)),
            translations: std::array::from_fn(|i| b.translation(i)),
            flags: b.flags,
            classic_rig: b.classic_rig(),
            velocity: b.velocity(),
            velocity_code: b.velocity,
            ground_normal: b.ground_normal(),
            snow_spray_carving: b.snow_spray_carving(),
            snow_spray_speed: ghost::unpack_half(b.snow_spray_speed),
            landing_impact: ghost::unpack_half(b.landing_impact),
            // what the blend gives this block at either end (as `a` at u = 0, as `b` at u = 1: the fused lerp returns
            // the byte exactly, then × the float 1/255)
            snow_coverage: blend_coverage(b.snow_coverage, b.snow_coverage, 0.0),
            snow_coverage_code: b.snow_coverage,
            depth_below_snow: ghost::unpack_half(b.depth_below_snow),
        }
    }

    /// 0x82C763E8: `a → b` by `u` — the trajectory rotation and every joint rotation by `ghost::blend_rotation`, the
    /// joints packed again (0x82C76880) and read back as `RewindController_RiderPose` reads them; the translations,
    /// carving, ground normal and velocity lerped and packed again; flags 0x82C76D3C…0x82C7701C and speed as
    /// `todo-audit/ghost-blend.md`. Its caller in the ring's playback clamps `u` first and replaces the trajectory point
    /// and the velocity word ([`playback::ring_pose`]).
    pub fn blend(a: &Self, b: &Self, u: f32) -> Self {
        Self::blend_with_speed(a, b, u).0
    }

    /// [`Self::blend`] and the speed `RewindController_RiderPose` reads from the output's +0x22 (the blend's half,
    /// 0x82C77544…0x82C77550, bit 15 dropped by the reader 0x82C78CD4).
    fn blend_with_speed(a: &Self, b: &Self, u: f32) -> (Self, f32) {
        let near = if u < 0.5 { a.flags } else { b.flags };
        let repack = |v: [f32; 3], range: f32| ghost::unpack_vector(ghost::pack_vector(v, [range; 3]), [range; 3]);
        let (velocity_code, speed) = blend_velocity(a, b, u);
        let pose = Self {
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
            velocity: velocity_of(velocity_code, speed),
            velocity_code,
            ground_normal: repack(ghost::blend_lerp(a.ground_normal, b.ground_normal, u), ghost::CHANNEL_RANGE),
            snow_spray_carving: repack(
                ghost::blend_lerp(a.snow_spray_carving, b.snow_spray_carving, u),
                ghost::CARVING_RANGE,
            ),
            snow_spray_speed: requantize_half((b.snow_spray_speed - a.snow_spray_speed).mul_add(u, a.snow_spray_speed)),
            landing_impact: requantize_half((b.landing_impact - a.landing_impact).mul_add(u, a.landing_impact)),
            snow_coverage: blend_coverage(a.snow_coverage_code, b.snow_coverage_code, u),
            snow_coverage_code: 0,
            depth_below_snow: requantize_half((b.depth_below_snow - a.depth_below_snow).mul_add(u, a.depth_below_snow)),
        };
        (pose, speed)
    }

    /// `BLN_IsGrinding` and `BLN_IsBoosting` of the velocity word (`PoseBlock::grinding`, `PoseBlock::boosting`).
    pub fn grinding(&self) -> bool {
        self.velocity_code & 0x4000_0000 != 0
    }

    pub fn boosting(&self) -> bool {
        self.velocity_code & 0x8000_0000 != 0
    }

    /// `BLN_EnableBoardParticle`: the recorded rider is in an uber crash with the board detached.
    pub fn board_particle(&self) -> bool {
        self.flags & FLAG_BOARD_PARTICLE != 0
    }
}

/// The blend's 1/255 as it is stored (`[0x820362FC]`, loaded at 0x82C77070): the float nearest 1/255. A product with
/// it is not the quotient by 255: 126 of the 256 bytes scale to another float than `code / 255` (254: 0x3F7EFF00, the
/// quotient 0x3F7EFEFF).
const COVERAGE_SCALE: f32 = f32::from_bits(0x3B80_8081);

/// 0x82C77040…0x82C77090: the coverage bytes of the blocks `a` (+0x21 of the argument r5) and `b` (of r6) as floats
/// (`std` of the zero-extended byte, `fcfid`, `frsp`: exact), `b − a` (`fsubs`: exact), `(b − a)·u + a` (`fmadds`:
/// one rounding) and that times [`COVERAGE_SCALE`] (`fmuls`) — the byte codes lerped, then scaled.
fn blend_coverage(a: u8, b: u8, u: f32) -> f32 {
    let (a, b) = (f32::from(a), f32::from(b));
    (b - a).mul_add(u, a) * COVERAGE_SCALE
}

/// 0x82C77504…0x82C77540 (also 0x82C77660…0x82C776A0): the half packer (mantissa truncated, below 2⁻¹⁴ flushed, ±∞ from
/// 2¹⁶) and the playback's reader (`ghost::pack_half`, `ghost::unpack_half`).
fn requantize_half(value: f32) -> f32 {
    ghost::unpack_half(ghost::pack_half(value))
}

/// 0x82C773BC…0x82C774D4: the velocity word — the lerp packed against length × 1.001 (the range, into the speed half),
/// bit 30 / 31 set when either block has it (`r26`/`r25`, `r24`/`r22` from 0x82C772A8…0x82C772B8) — and the speed the
/// output's half gives back (0x82C77BF4…0x82C77CA0).
fn blend_velocity(a: &GhostPose, b: &GhostPose, u: f32) -> (u32, f32) {
    let v = ghost::blend_lerp(a.velocity, b.velocity, u);
    let range = ssx_formats::vmx::mul(ghost::vector_length(v), f32::from_bits(0x3F80_20C5));
    let flags = (a.velocity_code | b.velocity_code) & 0xC000_0000;
    (ghost::pack_vector(v, [range; 3]) | flags, requantize_half(range))
}

/// `VEC_Velocity` as `RewindController_RiderPose` reads it from a velocity word and the speed of its half
/// (0x82C78CC4…0x82C78D6C, `RewindUnpack_Vector101010`: bits 30 and 31 are not read).
fn velocity_of(code: u32, speed: f32) -> [f32; 3] {
    ghost::unpack_vector(code & 0x3FFF_FFFF, [speed; 3])
}

fn normalized(q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if n > 0.0 { q.map(|c| c / n) } else { [0.0, 0.0, 0.0, 1.0] }
}

fn lerp3(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u)
}

/// A shortest-path normalised lerp: towards `b` when `a·b > 0`, else towards `−b` (the wipeout layer's rotations).
fn nlerp(a: [f32; 4], b: [f32; 4], u: f32) -> [f32; 4] {
    let dot: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let s = if dot > 0.0 { 1.0 } else { -1.0 };
    normalized(std::array::from_fn(|i| a[i] + (s * b[i] - a[i]) * u))
}

/// One stream of a replay as its file holds it: the times and elements in the file's order, none left out — which
/// samples the playback takes is decided as they are fed ([`GhostPlayback`], `Docs/file-formats/ghost.md` §7).
#[derive(Clone, Debug, PartialEq)]
pub struct Track<T> {
    /// The samples' times (s since the race start).
    pub times: Vec<f32>,
    pub samples: Vec<T>,
}

impl<T> Track<T> {
    /// The slot clock past which the feed ends this stream (`GhostManager_FeedPlayback` 0x824B5E50: the scan passes a
    /// sample while the clock is greater than its time, in order, from where the last feed left it, and the stream ends
    /// when it passes the last, 0x824B6008…0x824B6010): past the largest time; never once a time is NaN (the scan stops
    /// at it for good, `fcmpu` + `ble`).
    pub fn end_time(&self) -> f32 {
        self.times.iter().try_fold(f32::NEG_INFINITY, |m, &t| (!t.is_nan()).then(|| m.max(t))).unwrap_or(f32::INFINITY)
    }
}

/// A decoded replay: its three streams as the file holds them.
#[derive(Clone, Debug)]
pub struct GhostReplay {
    /// The `ghostid` (file name).
    pub id: u32,
    pub header: UserHeader,
    /// `POSI`: the entity position per sample.
    pub posi: Track<[f32; 3]>,
    /// `GMPY`, unpacked.
    pub gmpy: Track<GhostPose>,
    /// `SCOR`: `FLT_Points` per sample.
    pub scor: Track<f32>,
}

impl GhostReplay {
    /// Reads and decodes ghost `id`: a package's rival replay an added event names (`GameContent::rival_replay`, round
    /// modevents1: its key is no disc replay's id), else the file ([`replay_file`], [`read_replay`]).
    pub fn load(big_root: &Path, id: u32) -> Result<Self> {
        if let Some(file) = crate::content::GameContent::of(big_root).rival_replay(id) {
            let file = file.map_err(|e| anyhow::anyhow!("the package replay {id}: {e}"))?;
            return Self::from_file(id, &file);
        }
        let path = replay_file(big_root, id).with_context(|| format!("{GHOST_DIR}/{id}.bin not found"))?;
        Self::from_file(id, &read_replay(&path)?)
    }

    /// The streams of `file`, every sample as written, once its values passed the one check every source of a replay
    /// goes through (`ssx_content::package::check_ghost_values`: finite times from 0, finite positions and
    /// trajectories within ±2^18 m, finite rotations and points): the disc's, a package's, the save's own ghost, the
    /// ghost cache's file, a friend's download.
    pub fn from_file(id: u32, file: &GhostFile) -> Result<Self> {
        // Docs/file-formats/ghost.md §7.5
        // PORT(choice): a replay is taken only with the recorder's three streams (`POSI` of 12-byte, `GMPY` of 240-byte
        // and `SCOR` of 4-byte elements: `GhostManager_Config` 0x824BB948 at 0x824BB9F8 / 0x824BBA38 / 0x824BBA58), each
        // with a sample, and with no element larger than a window entry's 0x124-byte payload; any other file is
        // refused at load. The console makes a channel for every stream whatever its tag and size (`CreateGhostSlot`
        // 0x824B71D4 → 0x8253A050): `Replication_ReceiveSample` copies an element into the 0x124-byte payload with an
        // unchecked `memcpy` (0x825396D4…0x825396DC), so a larger one overruns the entry and what follows it; without
        // `POSI` the position E+0x1850 stays at its zero (0x8253A0FC), without `GMPY` the racer is never posed, and an
        // empty stream ends the playback at its first feed (0x824B6008…0x824B6010).
        if let Some(s) = file.streams.iter().find(|s| s.element_size as usize > playback::PAYLOAD_SIZE) {
            let tag = String::from_utf8_lossy(&s.tag);
            bail!("ghost {id}: {tag} elements of {} bytes, past the window's 0x124", s.element_size);
        }
        ssx_content::package::check_ghost_values(file).map_err(|e| anyhow::anyhow!("ghost {id}: {e}"))?;
        let times = |tag| file.stream(tag).map(|s| s.times.clone()).unwrap_or_default();
        let out = Self {
            id,
            header: file.header.clone(),
            posi: Track { times: times(ghost::POSI), samples: file.positions()? },
            gmpy: Track { times: times(ghost::GMPY), samples: file.poses()?.iter().map(GhostPose::of).collect() },
            scor: Track { times: times(ghost::SCOR), samples: file.scores()? },
        };
        if out.posi.times.is_empty() || out.gmpy.times.is_empty() || out.scor.times.is_empty() {
            bail!("ghost {id}: a stream without samples");
        }
        Ok(out)
    }

    /// The slot clock past which the playback ends: when the first of its streams ends ([`Track::end_time`]; the feed
    /// clears the slot's playing flag once any stream reached its limit, 0x824B6130…0x824B6180).
    pub fn duration(&self) -> f32 {
        self.posi.end_time().min(self.gmpy.end_time()).min(self.scor.end_time())
    }

    /// The first `POSI` sample: the run's start as the recorder kept it (`ghost.md` §3.3). Not where a racer stands
    /// before its first pose block: that is its idle at its start slot (`GhostIdle`, `ghost.md` §7.4).
    pub fn first_position(&self) -> [f32; 3] {
        self.posi.samples.first().copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A replay file past the loader's buffer is refused without being read whole; one within it is read and parsed.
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
        // the same container with bytes after it past the buffer: the read stops at the cap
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
            velocity_code: 0,
            ground_normal: [0.0; 3],
            snow_spray_carving: [0.0; 3],
            snow_spray_speed: 0.0,
            landing_impact: 0.0,
            snow_coverage: 0.0,
            snow_coverage_code: 0,
            depth_below_snow: 0.0,
        }
    }

    /// 0x82C776A4 / 0x82C7784C: blended halves truncate, not round to nearest.
    #[test]
    fn auxiliary_halves_truncate_and_flush() {
        assert_eq!(requantize_half(1.0009), 1.0);
        assert_eq!(requantize_half(-1.0009), -1.0);
        assert_eq!(requantize_half(2f32.powi(-15)), 0.0);
        assert_eq!(requantize_half(-2f32.powi(-15)).to_bits(), (-0.0f32).to_bits());
        assert_eq!(requantize_half(2f32.powi(-14)), 2f32.powi(-14));
        // The packer's ∞ (0x7C00) reads back finite: the reader's ∞ test never holds (0x82C78BE4).
        assert_eq!(requantize_half(65536.0), 65536.0);
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        a.snow_spray_speed = 1.0;
        b.snow_spray_speed = 1.001_953_1;
        a.landing_impact = 2f32.powi(-14);
        assert_eq!(GhostPose::blend(&a, &b, 0.375).snow_spray_speed, 1.0);
        assert_eq!(GhostPose::blend(&a, &b, 0.5).landing_impact, 0.0);
    }

    /// 0x82C776F0…0x82C77724: carving lerps components and returns to the ±1.5 vector grid.
    #[test]
    fn auxiliary_carving_requantizes() {
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        let step = 1.5 / 512.0;
        b.snow_spray_carving = [step, -step, 2.0 * step];
        assert_eq!(GhostPose::blend(&a, &b, 0.5).snow_spray_carving, [0.0, -step, step]);
        a.snow_spray_carving = [0.75, -0.75, 0.0];
        assert_eq!(GhostPose::blend(&a, &a, 0.0).snow_spray_carving, a.snow_spray_carving);
    }

    /// 0x82C77088…90 → 0x82C77AD4…AE8: coverage has no byte-code round trip.
    #[test]
    fn auxiliary_coverage_stays_continuous() {
        let (a, mut b) = (auxiliary_pose(), auxiliary_pose());
        b.snow_coverage_code = 1;
        let half = GhostPose::blend(&a, &b, 0.5);
        assert_eq!(half.snow_coverage.to_bits(), 0x3B00_8081, "0.5 × the float 1/255: no byte in between");
        assert_eq!(half.snow_coverage_code, 0, "the output's +0x21 stays as the callers zeroed it");
    }

    /// 0x82C77040…0x82C77090 on edge bytes: the codes lerped by `fmadds`, then × the float 1/255 (0x3B808081) — not
    /// the quotient by 255, nor a lerp of already scaled floats. The expected bits were computed apart from the port:
    /// exact rationals, each step rounded once to the nearest float as the instruction does.
    #[test]
    fn coverage_is_the_lerp_of_the_bytes_times_the_float_1_over_255() {
        let coverage = |a: u8, b: u8, u: f32| {
            let (mut pa, mut pb) = (auxiliary_pose(), auxiliary_pose());
            (pa.snow_coverage_code, pb.snow_coverage_code) = (a, b);
            GhostPose::blend(&pa, &pb, u).snow_coverage.to_bits()
        };
        // the ends: the fused lerp returns the byte exactly, then the product
        for (code, bits) in [(0, 0), (1, 0x3B80_8081), (127, 0x3EFE_FF00), (254, 0x3F7E_FF00), (255, 0x3F80_0000)] {
            assert_eq!(coverage(code, 200, 0.0), bits, "{code} as a at u = 0");
            assert_eq!(coverage(200, code, 1.0), bits, "{code} as b at u = 1");
        }
        // 254 / 255 would be 0x3F7EFEFF, 127 / 255 0x3EFEFEFF: the game multiplies
        assert_ne!(coverage(254, 254, 0.0), (254.0f32 / 255.0).to_bits());
        // between: one rounding in the lerp, one in the product; the former lerp of scaled floats gave 0x3E810101 and
        // 0x3C5A740E
        assert_eq!(coverage(1, 254, 0.25), 0x3E81_0102);
        assert_eq!(coverage(3, 7, 0.1), 0x3C5A_740F);
        assert_eq!(coverage(254, 255, 0.5), 0x3F7F_7F80);
        assert_eq!(coverage(0, 255, 0.5), 0x3F00_0000);
        assert_eq!(coverage(255, 0, 0.75), 0x3E80_0000);
        // a block on its own reads as the blend gives it at either end
        let mut block = PoseBlock::parse(&[0; ssx_formats::ghost::POSE_BLOCK_SIZE]).unwrap();
        block.snow_coverage = 254;
        let pose = GhostPose::of(&block);
        assert_eq!((pose.snow_coverage.to_bits(), pose.snow_coverage_code), (0x3F7E_FF00, 254));
    }

    #[test]
    fn joint_translations_requantize_all_channels_in_biased_code_space() {
        let (a, mut b) = (auxiliary_pose(), auxiliary_pose());
        let step = 2.0 / 512.0;
        b.translations.fill([step, -step, 3.0 * step]);
        let pose = GhostPose::blend(&a, &b, 0.5);
        assert!(pose.translations.iter().all(|p| *p == [0.0, -step, step]));
        // Root position is stored as floats, not in the joint vector words.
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
        // +range converts to unsigned code 1024 before mask, not a clamp to 1023.
        let wrapped = ghost::unpack_vector(ghost::pack_vector([-2.0, 0.0, 2.0], [2.0; 3]), [2.0; 3]);
        assert_eq!(wrapped, [-2.0, 0.0, -2.0]);
    }

    /// 0x82C77424…84 / 0x82C77550: speed is recomputed from the vector lerp, not lerped separately.
    #[test]
    fn auxiliary_velocity_repacks_blended_direction_and_length() {
        let velocity = |a: [f32; 3], b: [f32; 3], u: f32| {
            let (mut pa, mut pb) = (auxiliary_pose(), auxiliary_pose());
            (pa.velocity, pb.velocity) = (a, b);
            GhostPose::blend(&pa, &pb, u).velocity
        };
        assert_eq!(velocity([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], 0.5), [0.0; 3]);
        let out = velocity([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.5);
        assert!(out[0] > 0.498 && out[0] < 0.5);
        assert_eq!(out[0], out[1]);
        assert_eq!(out[2], 0.0);
        let range = ghost::unpack_half(0x3c01);
        assert_eq!(velocity([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0), [511.0 * range / 512.0, 0.0, 0.0]);
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        a.classic_rig = true;
        b.classic_rig = false;
        assert!(GhostPose::blend(&a, &b, 1.0).classic_rig);
    }

    /// 0x82C77488…0x82C774D0: the blended word carries `BLN_IsGrinding` (bit 30) and `BLN_IsBoosting` (bit 31) when
    /// either block has it, over the packed lerp; 0x82C7720C…0x82C77270: the ground normals lerped and packed over ±2.
    #[test]
    fn the_blended_velocity_word_and_ground_normal() {
        let (mut a, mut b) = (auxiliary_pose(), auxiliary_pose());
        (a.velocity_code, b.velocity_code) = (0x4000_0000, 0x8000_0000);
        let word = GhostPose::blend(&a, &b, 0.25).velocity_code;
        assert_eq!(word, 0xC000_0000 | ghost::pack_vector([0.0; 3], [0.0; 3]));
        b.velocity_code = 0;
        assert_eq!(GhostPose::blend(&a, &b, 0.75).velocity_code & 0xC000_0000, 0x4000_0000);
        let step = 2.0 / 512.0;
        (a.ground_normal, b.ground_normal) = ([0.0, 1.0, 0.0], [2.0 * step, 1.0 - 2.0 * step, -step]);
        // z: −step/2 · 256 + 512 = 511.5, truncated to the code 511
        assert_eq!(GhostPose::blend(&a, &b, 0.5).ground_normal, [step, 1.0 - step, -step]);
        // a block's own: +0x34 over ±2, +0x1C as stored
        let mut block = PoseBlock::parse(&[0; ssx_formats::ghost::POSE_BLOCK_SIZE]).unwrap();
        (block.ground_normal, block.velocity) = ((512 << 20) | (768 << 10) | 512, 0xC000_0000 | (600 << 20));
        let pose = GhostPose::of(&block);
        assert_eq!((pose.ground_normal, pose.velocity_code), ([0.0, 1.0, 0.0], 0xC000_0000 | (600 << 20)));
    }

    /// 0x824FD430's byte order: the explore tint is gold, the spawn tint dark red, both opaque.
    #[test]
    fn tints() {
        let gold = tint_rgba(EXPLORE_GHOST_TINT);
        assert!((gold[0] - 243.0 / 255.0).abs() < 1e-6 && (gold[1] - 184.0 / 255.0).abs() < 1e-6);
        assert!((gold[2] - 5.0 / 255.0).abs() < 1e-6 && gold[3] == 1.0);
        assert_eq!(tint_rgba(SPAWN_TINT)[0], 40.0 / 255.0);
    }

    /// The shortest-path blend turns `−b` into `b`'s hemisphere.
    #[test]
    fn blend_takes_the_short_way() {
        let a = [0.0, 0.0, 0.0, 1.0];
        let b = [0.0, -0.382_683_43, 0.0, -0.923_879_5]; // 45° about y, stored on the far hemisphere
        let q = ghost::blend_rotation(a, b, 1.0);
        assert!((q[1] - 0.382_683_43).abs() < 1e-6 && (q[3] - 0.923_879_5).abs() < 1e-6);
    }

    /// 0x82C763E8's flag byte: `BLN_GroundRay` only when both blocks have it, the other bits from the nearer.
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
            velocity_code: 0,
            ground_normal: [0.0; 3],
            snow_spray_carving: [0.0; 3],
            snow_spray_speed: 0.0,
            landing_impact: 0.0,
            snow_coverage: 0.0,
            snow_coverage_code: 0,
            depth_below_snow: 0.0,
        };
        let (a, b) = (pose(FLAG_GROUND_RAY), pose(FLAG_GROUND_RAY | FLAG_BOARD_PARTICLE));
        assert_eq!(GhostPose::blend(&a, &b, 0.49).flags, FLAG_GROUND_RAY);
        assert!(GhostPose::blend(&a, &b, 0.5).board_particle());
        assert_eq!(GhostPose::blend(&a, &pose(FLAG_BOARD_PARTICLE), 0.9).flags, FLAG_BOARD_PARTICLE);
    }

    /// A file of the recorder's layout with `times` (every stream), `positions` (`POSI`) and `SCOR` = the sample's
    /// index.
    pub(super) fn recording(times: &[f32], positions: &[[f32; 3]]) -> GhostFile {
        use ssx_formats::ghost::{POSE_BLOCK_SIZE, RECORDER_BUILD, RECORDER_STREAMS};
        let header = UserHeader { gamertag: "Probe".into(), gear_flags: 0, score: 1, build: RECORDER_BUILD };
        let mut file = GhostFile::empty(header, &RECORDER_STREAMS).unwrap();
        for (k, (&t, p)) in times.iter().zip(positions).enumerate() {
            let posi: Vec<u8> = p.iter().flat_map(|c| c.to_be_bytes()).collect();
            assert!(file.streams[0].push(t, &posi));
            assert!(file.streams[1].push(t, &[0; POSE_BLOCK_SIZE]));
            assert!(file.streams[2].push(t, &(k as f32).to_be_bytes()));
        }
        file
    }

    /// The load keeps every sample as written, times going back included (the window decides as the samples are fed);
    /// the playback ends past a stream's largest time, never on a NaN (a stream the port builds itself: a file with
    /// a NaN time is refused at load).
    #[test]
    fn the_load_keeps_every_sample() {
        let p: Vec<[f32; 3]> = (0..5).map(|k| [k as f32, 100.0 - k as f32, 0.0]).collect();
        let r = GhostReplay::from_file(7, &recording(&[0.0, 2.0, 3.0, 1.0, 0.5], &p)).unwrap();
        assert_eq!((r.posi.samples.as_slice(), r.scor.samples.as_slice()), (&p[..], &[0.0, 1.0, 2.0, 3.0, 4.0][..]));
        assert!(r.posi.times[3] == 1.0 && r.gmpy.samples.len() == 5);
        assert_eq!((r.duration(), r.first_position()), (3.0, p[0]));
        let nan = Track { times: vec![0.0, f32::NAN, 1.0], samples: vec![0.0; 3] };
        assert_eq!(nan.end_time(), f32::INFINITY);
    }

    /// Every loader's replay passes the one value check: a file with a NaN or infinite time, a time below 0, a
    /// non-finite or far position or trajectory (rnhostile10's NaN trajectory, its +∞ `GMPY` time, its ±3e38
    /// trajectory) is no replay, read from a file as the disc's and the ghost cache's are or parsed as a download is.
    #[test]
    fn a_hostile_replay_is_refused_at_load() {
        let p: Vec<[f32; 3]> = (0..5).map(|k| [k as f32, 100.0 - k as f32, 0.0]).collect();
        let times = [0.0, 0.5, 1.0, 1.5, 2.0];
        assert!(GhostReplay::from_file(7, &recording(&times, &p)).is_ok());
        let pose = |trajectory: [f32; 3]| {
            let mut b = PoseBlock::parse(&[0; ssx_formats::ghost::POSE_BLOCK_SIZE]).unwrap();
            (b.trajectory_rotation, b.trajectory_position, b.pose_weight) = ([0.0, 0.0, 0.0, 1.0], trajectory, 1.0);
            b.to_bytes()
        };
        let with_block = |trajectory: [f32; 3]| {
            let mut f = recording(&times, &p);
            let at = 2 * ssx_formats::ghost::POSE_BLOCK_SIZE;
            f.streams[1].data[at..at + ssx_formats::ghost::POSE_BLOCK_SIZE].copy_from_slice(&pose(trajectory));
            f
        };
        let mut infinite_time = recording(&times, &p);
        infinite_time.streams[1].times[3] = f32::INFINITY;
        let cases = [
            ("a NaN trajectory", with_block([f32::NAN; 3]), "a pose block's trajectory is"),
            ("a huge trajectory", with_block([3e38, -3e38, 3e38]), "a pose block's trajectory is"),
            ("a +inf GMPY time", infinite_time, "a sample time is inf"),
            ("a NaN POSI time", recording(&[0.0, 0.5, f32::NAN, 1.5, 2.0], &p), "a sample time is NaN"),
            ("a negative time", recording(&[-0.5, 0.5, 1.0, 1.5, 2.0], &p), "a sample time is -0.5"),
        ];
        let dir = std::env::temp_dir().join(format!("ssx-ghost-hostile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, file, why) in cases {
            let e = format!("{:#}", GhostReplay::from_file(9, &file).expect_err(name));
            assert!(e.starts_with("ghost 9: ") && e.contains(why), "{name}: {e}");
            let path = dir.join("9.bin");
            std::fs::write(&path, ssx_formats::ghost::compress(&file.write().unwrap()).unwrap()).unwrap();
            assert!(GhostReplay::from_file(9, &read_replay(&path).unwrap()).is_err(), "{name}: from its file");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The port refuses an element past the window entry's 0x124-byte payload (the console's `memcpy` overruns it), a
    /// stream missing and a stream without samples.
    #[test]
    fn the_load_refuses_what_the_window_cannot_hold() {
        let p = [[0.0; 3]; 2];
        let mut file = recording(&[0.0, 1.0], &p);
        let s = &mut file.streams[2];
        (s.element_size, s.data) = (0x125, vec![0; 2 * 0x125]);
        let e = format!("{:#}", GhostReplay::from_file(7, &file).unwrap_err());
        assert!(e.contains("SCOR elements of 293 bytes"), "{e}");
        file.streams[2].element_size = 0x124;
        assert!(GhostReplay::from_file(7, &file).is_err(), "SCOR's elements are 4 bytes");
        let mut file = recording(&[0.0, 1.0], &p);
        file.streams.remove(1);
        assert!(GhostReplay::from_file(7, &file).is_err(), "no GMPY");
        let e = format!("{:#}", GhostReplay::from_file(7, &recording(&[], &[])).unwrap_err());
        assert!(e.contains("without samples"), "{e}");
    }
}
