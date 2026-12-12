//! The rider on foot drawn (the On-foot mod): the walk and the run of the disc's own cutscenes, read at run time, and
//! the poses made here for what the disc has none of (climbing, the throw, the leans), over the riding graph's pose.
// PORT(choice): the game has no walking rider in a ride. The walk is Tyler's and Zoe's to their helicopters, the run the
// riders' from the survive events' end, the leap Psymon's; every rider's skeleton has the same body
// joints, so one clip fits them all.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use bevy::math::{Quat, Vec3};
use bevy::prelude::{info, warn};
use ssx_assets::anim_db::AssetDb;
use ssx_assets::character::Srt;
use ssx_assets::rig_anim::{FPS, RIG_BUNDLE, RigClip, RigPose, has_bundle, load_clips_db};
use ssx_formats::crsf::SceneGraph;
use ssx_physics::foot::{self, CHANGE_TIME, TRAJ_HEIGHT, Walk};
use ssx_physics::rider::RiderState;

/// The ankle's height over the sole.
const ANKLE: f32 = 0.118;
/// The frames a loop's end is faded into its start over.
const CLOSE_FRAMES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// One whole stride, looped, its travel taken off.
    Stride,
    /// A stretch played there and back, standing.
    Stand,
    /// A stretch played once.
    Once,
}

struct Source {
    bundle: &'static str,
    clip: &'static str,
    from: f32,
    seconds: f32,
    kind: Kind,
}

const WALK_MAN: usize = 0;
const WALK_WOMAN: usize = 1;
const RUN: usize = 2;
const IDLE_MAN: usize = 3;
const IDLE_WOMAN: usize = 4;
const LEAP: usize = 5;

const fn source(bundle: &'static str, clip: &'static str, from: f32, seconds: f32, kind: Kind) -> Source {
    Source { bundle, clip, from, seconds, kind }
}

const SOURCES: [Source; 6] = [
    source("proxybank_nis_intro_race_tyler.cba", "rc_intro_sc02_int_ty_p00", 6.75, 1.133, Kind::Stride),
    source("nis_binding_intro_dd_lhotse.cba", "dd_lhotse_sc03_zoe_p00", 1.75, 1.333, Kind::Stride),
    source("nis_binding_outro_survive_til_die.cba", "surv_till_u_die_outro_sc01_p00", 0.0, 0.567, Kind::Stride),
    source("mac.cba", "neut_outro_sc01_snow_mac_p00", 1.2, 3.5, Kind::Stand),
    source("zoe.cba", "neut_outro_sc01_snow_zoe_p00", 0.0, 2.3, Kind::Stand),
    source("nis_binding_intro_dd_alps.cba", "dd_alps_sc07_psymon_p00", 0.6, 0.6, Kind::Once),
];

/// A place in the rider's own frame: the feet at the origin, ahead +Z, up +Y, the left +X.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    p: Vec3,
    q: Quat,
}

impl Place {
    const IDENTITY: Place = Place { p: Vec3::ZERO, q: Quat::IDENTITY };

    fn then(&self, local: &Place) -> Place {
        Place { p: self.p + self.q * local.p, q: (self.q * local.q).normalize() }
    }

    fn within(&self, world: &Place) -> Place {
        let i = self.q.inverse();
        Place { p: i * (world.p - self.p), q: (i * world.q).normalize() }
    }

    fn lerp(&self, to: &Place, t: f32) -> Place {
        Place { p: self.p.lerp(to.p, t), q: nlerp(self.q, to.q, t) }
    }
}

fn nlerp(a: Quat, b: Quat, t: f32) -> Quat {
    let b = if a.dot(b) < 0.0 { -b } else { b };
    a.lerp(b, t)
}

/// A whole body: the hips' place, each body joint's own rotation (in [`FootClips::joints`]' order), the board's place
/// in the left hand.
#[derive(Clone, Debug)]
struct Body {
    hips: Place,
    joints: Vec<Quat>,
    board: Place,
}

impl Body {
    fn blend(&mut self, to: &Body, t: f32) {
        if t <= 0.0 {
            return;
        }
        self.hips = self.hips.lerp(&to.hips, t);
        self.board = self.board.lerp(&to.board, t);
        for (a, b) in self.joints.iter_mut().zip(&to.joints) {
            *a = nlerp(*a, *b, t);
        }
    }
}

struct Clip {
    frames: Vec<Body>,
    kind: Kind,
}

impl Clip {
    /// The body `u` through the clip: a stride's phase (looped), a stretch's share (held at its ends).
    fn at(&self, u: f32) -> Body {
        let n = self.frames.len();
        let x = match self.kind {
            Kind::Stride => u.rem_euclid(1.0) * n as f32,
            _ => u.clamp(0.0, 1.0) * (n - 1) as f32,
        };
        let i = (x as usize).min(n - 1);
        let next = if self.kind == Kind::Stride { (i + 1) % n } else { (i + 1).min(n - 1) };
        let mut b = self.frames[i].clone();
        b.blend(&self.frames[next], x - i as f32);
        b
    }
}

pub struct FootClips {
    /// The body joints' names, without the hips.
    joints: Vec<String>,
    /// The ones of the left arm (the hand that carries the board).
    carry: Vec<bool>,
    clips: Vec<Clip>,
}

fn is_under(rig: &SceneGraph, node: usize, over: usize) -> bool {
    let mut at = rig.nodes[node].parent;
    while let Some(p) = at {
        if p == over {
            return true;
        }
        at = rig.nodes[p].parent;
    }
    false
}

fn body_joints(rig: &SceneGraph) -> Option<Vec<usize>> {
    let (hips, head) = (rig.find("Hips")?, rig.find("Head")?);
    Some(
        (0..rig.nodes.len())
            .filter(|&i| {
                let n = rig.nodes[i].name.as_str();
                is_under(rig, i, hips)
                    && !is_under(rig, i, head)
                    && !n.starts_with("RM_")
                    && !n.contains("Wing")
                    && !n.contains("Aux")
                    && !n.contains("Effector")
            })
            .collect(),
    )
}

fn place(s: &Srt) -> Place {
    Place { p: Vec3::from_array(s.translation), q: Quat::from_array(s.rotation).normalize() }
}

fn world_of(rig: &SceneGraph, nodes: &[Srt], node: usize) -> Place {
    let mut out = place(&nodes[node]);
    let mut at = rig.nodes[node].parent;
    while let Some(p) = at {
        out = place(&nodes[p]).then(&out);
        at = rig.nodes[p].parent;
    }
    out
}

fn bake(rig: &SceneGraph, bind: &RigPose, joints: &[usize], clip: &RigClip, from: &Source) -> Option<Clip> {
    let find = |n: &str| rig.find(n);
    let (hips, board, hand) = (find("Hips")?, find("Board")?, find("LeftHand")?);
    let (left, right) = (find("LeftFoot")?, find("RightFoot")?);
    let (arm_l, arm_r) = (find("LeftArm")?, find("RightArm")?);
    let n = ((from.seconds * FPS).round() as usize).max(2);
    let extra = if from.kind == Kind::Stride { CLOSE_FRAMES } else { 0 };
    struct Raw {
        hips: Place,
        feet: [Vec3; 2],
        across: Vec3,
        board: Place,
        joints: Vec<Quat>,
    }
    let raw: Vec<Raw> = (0..=n + extra)
        .map(|k| {
            let mut pose = bind.clone();
            clip.sample_pose_into(from.from * FPS + k as f32, &mut pose);
            let at = |i: usize| world_of(rig, &pose.nodes, i);
            Raw {
                hips: at(hips),
                feet: [at(left).p, at(right).p],
                across: at(arm_l).p - at(arm_r).p,
                board: at(hand).within(&at(board)),
                joints: joints.iter().map(|&j| place(&pose.nodes[j]).q).collect(),
            }
        })
        .collect();
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let travel = raw[n].hips.p - raw[0].hips.p;
    let stride = from.kind == Kind::Stride;
    let ahead = if stride { flat(travel) } else { flat(raw[0].across.cross(Vec3::Y)) }.try_normalize()?;
    let turn = Quat::from_rotation_y(ahead.x.atan2(ahead.z)).inverse();
    let share = |k: usize| k as f32 / n as f32;
    let drift = |k: usize| if stride { travel * share(k) } else { Vec3::ZERO };
    let low = |k: usize| raw[k].feet[0].y.min(raw[k].feet[1].y);
    let ground = match from.kind {
        // (a leap leaves the ground: the stretch's own lowest foot is each frame's)
        Kind::Once => None,
        _ => Some((0..=n).map(|k| low(k) - drift(k).y).fold(f32::MAX, f32::min) - ANKLE),
    };
    let middle = if stride {
        (0..n).map(|k| flat(raw[k].hips.p - drift(k))).sum::<Vec3>() / n as f32
    } else {
        (0..n).map(|k| flat(raw[k].hips.p)).sum::<Vec3>() / n as f32
    };
    let body = |k: usize| {
        let r = &raw[k];
        let mut p = r.hips.p - drift(k) - middle;
        p.y = match ground {
            Some(g) => r.hips.p.y - drift(k).y - g,
            None => r.hips.p.y - low(k) + ANKLE,
        };
        if from.kind == Kind::Once {
            (p.x, p.z) = (0.0, 0.0);
        }
        let hips = Place { p: turn * p, q: (turn * r.hips.q).normalize() };
        Body { hips, joints: r.joints.clone(), board: r.board }
    };
    let mut frames: Vec<Body> = match from.kind {
        Kind::Stride => (0..n)
            .map(|k| {
                if k < CLOSE_FRAMES {
                    let mut b = body(k + n);
                    b.blend(&body(k), (k as f32 + 0.5) / CLOSE_FRAMES as f32);
                    b
                } else {
                    body(k)
                }
            })
            .collect(),
        _ => (0..=n).map(body).collect(),
    };
    if stride {
        // The phase starts with the left foot furthest ahead.
        let reach = |k: usize| (turn * (raw[k].feet[0] - raw[k].feet[1])).z;
        let start = (0..n).max_by(|&a, &b| reach(a).total_cmp(&reach(b)))?;
        frames.rotate_left(start);
    }
    Some(Clip { frames, kind: from.kind })
}

impl FootClips {
    fn load(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> anyhow::Result<FootClips> {
        use anyhow::Context;
        let mut bundles = vec![RIG_BUNDLE];
        for s in &SOURCES {
            anyhow::ensure!(has_bundle(big_root, s.bundle), "the disc data has no {}", s.bundle);
            if !bundles.contains(&s.bundle) {
                bundles.push(s.bundle);
            }
        }
        let db = AssetDb::load(big_root, &bundles)?;
        let names = SOURCES
            .iter()
            .map(|s| {
                // (a clip's player has the clip's plain name in some banks)
                let a = db.by_name(&format!("{} Anim", s.clip)).or_else(|| db.by_name(s.clip));
                Ok((a.with_context(|| format!("no animation {} in {}", s.clip, s.bundle))?.guid, s.clip.to_string()))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let (clips, index, problems) = load_clips_db(&db, rig, &names)?;
        let joints = body_joints(rig).context("the rig has no hips or head")?;
        let clips = SOURCES
            .iter()
            .zip(&names)
            .map(|(s, (g, _))| {
                let c = index.get(g).with_context(|| format!("{}: {problems:?}", s.clip))?;
                bake(rig, bind, &joints, &clips[*c], s).with_context(|| format!("{}: no stride in it", s.clip))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let shoulder = rig.find("LeftShoulder").context("no left shoulder")?;
        Ok(FootClips {
            carry: joints.iter().map(|&j| j == shoulder || is_under(rig, j, shoulder)).collect(),
            joints: joints.iter().map(|&j| rig.nodes[j].name.clone()).collect(),
            clips,
        })
    }
}

type Loaded = Arc<OnceLock<Option<FootClips>>>;

/// The clips, read once for a session in the background (some seconds of the disc's cutscene banks).
pub fn clips(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> Loaded {
    static KEPT: Mutex<Vec<(PathBuf, Loaded)>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, l)) = kept.iter().find(|(p, _)| p == big_root) {
        return l.clone();
    }
    let loaded = Loaded::default();
    kept.push((big_root.to_path_buf(), loaded.clone()));
    let (to, root, rig, bind) = (loaded.clone(), big_root.to_path_buf(), rig.clone(), bind.clone());
    std::thread::spawn(move || {
        let t = std::time::Instant::now();
        let read = FootClips::load(&root, &rig, &bind);
        match &read {
            Ok(_) => info!("on foot: the walk and run clips read in {:.1} s", t.elapsed().as_secs_f32()),
            Err(e) => warn!("on foot: the clips were not read, the rider walks without them: {e:#}"),
        }
        let _ = to.set(read.ok());
    });
    loaded
}

#[derive(Clone, Copy)]
struct Limb {
    root: usize,
    mid: usize,
    end: usize,
}

pub struct FootPoser {
    clips: Loaded,
    map: Option<Vec<usize>>,
    rest: Vec<Place>,
}

/// The body's joints placed in the rider's frame, changed in place.
struct Figure<'a> {
    rig: &'a SceneGraph,
    local: Vec<Place>,
    rest: &'a [Place],
    hips: usize,
}

impl Figure<'_> {
    /// A joint of the rider standing at rest.
    fn rest_at(&self, node: usize) -> Place {
        Figure { rig: self.rig, local: self.rest.to_vec(), rest: self.rest, hips: self.hips }.at(node)
    }

    fn at(&self, node: usize) -> Place {
        let mut out = self.local[node];
        let mut i = node;
        while i != self.hips {
            let Some(p) = self.rig.nodes[i].parent else { break };
            out = self.local[p].then(&out);
            i = p;
        }
        out
    }

    /// Turns a joint by a rotation of the rider's frame.
    fn turn(&mut self, node: usize, by: Quat) {
        let up = self.rig.nodes[node].parent.map_or(Place::IDENTITY, |p| self.at(p));
        let q = up.q * self.local[node].q;
        self.local[node].q = (up.q.inverse() * by * q).normalize();
    }

    fn set_rotation(&mut self, node: usize, q: Quat) {
        let up = self.rig.nodes[node].parent.map_or(Place::IDENTITY, |p| self.at(p));
        self.local[node].q = (up.q.inverse() * q).normalize();
    }

    /// Reaches a limb's end to a place, its middle joint bent as it is or towards `pole`.
    fn reach(&mut self, l: Limb, to: Vec3, pole: Vec3) {
        let (a, b, c) = (self.at(l.root).p, self.at(l.mid).p, self.at(l.end).p);
        let (ab, bc) = ((b - a).length(), (c - b).length());
        let d = (to - a).length().clamp((ab - bc).abs() + 0.02, (ab + bc) * 0.995);
        let axis = (b - a).cross(c - b);
        let ahead = if pole == Vec3::ZERO { Vec3::Z } else { pole };
        let axis = if axis.length() > 0.02 * ab * bc { axis } else { ahead.cross(c - a) };
        let Some(axis) = axis.try_normalize() else { return };
        let bend = |d: f32| ((ab * ab + bc * bc - d * d) / (2.0 * ab * bc)).clamp(-1.0, 1.0).acos();
        let now = (c - a).length();
        self.turn(l.mid, Quat::from_axis_angle(axis, bend(now) - bend(d)));
        let c = self.at(l.end).p;
        if let (Some(u), Some(v)) = ((c - a).try_normalize(), (to - a).try_normalize()) {
            self.turn(l.root, Quat::from_rotation_arc(u, v));
        }
        // The middle joint swung about the limb towards the pole.
        let (b, along) = (self.at(l.mid).p, (to - a).normalize_or(Vec3::Y));
        let off = |v: Vec3| (v - along * v.dot(along)).try_normalize();
        if pole != Vec3::ZERO
            && let (Some(u), Some(v)) = (off(b - a), off(pole))
        {
            self.turn(l.root, Quat::from_axis_angle(along, along.dot(u.cross(v)).atan2(u.dot(v))));
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl FootPoser {
    pub fn new(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> Self {
        Self { clips: clips(big_root, rig, bind), map: None, rest: bind.nodes.iter().map(place).collect() }
    }

    /// The pose on foot over the riding pose, faded in and out as the rider gets off and on the board. True when it
    /// changed the pose.
    pub fn apply(&mut self, s: &RiderState, rig: &SceneGraph, pose: &mut RigPose) -> bool {
        let (walk, weight) = match (&s.foot.walk, &s.foot.left) {
            (Some(w), _) => (w, smooth(w.since / CHANGE_TIME)),
            (None, Some(l)) => (l, 1.0 - smooth(l.since / CHANGE_TIME)),
            (None, None) => return false,
        };
        let Some(Some(clips)) = self.clips.get() else { return false };
        let map = self.map.get_or_insert_with(|| {
            let index: HashMap<&str, usize> = rig.nodes.iter().enumerate().map(|(i, n)| (n.name.as_str(), i)).collect();
            clips.joints.iter().map(|j| index.get(j.as_str()).copied().unwrap_or(usize::MAX)).collect()
        });
        let Some((fig, board)) = figure(clips, map, rig, &self.rest, walk, s.foot.woman) else { return false };
        // The trajectory joint looks along the ride's ahead: the rider's frame turned half round, at its height.
        let half = Quat::from_rotation_y(std::f32::consts::PI);
        let out = |p: &Place| Place { p: half * (p.p - Vec3::Y * TRAJ_HEIGHT), q: (half * p.q).normalize() };
        let mut set = |node: usize, to: Place, moved: bool| {
            let Some(n) = pose.nodes.get_mut(node) else { return };
            let from = place(n);
            n.rotation = from.q.slerp(to.q, weight).normalize().to_array();
            if moved {
                n.translation = from.p.lerp(to.p, weight).to_array();
            }
        };
        set(fig.hips, out(&fig.local[fig.hips]), true);
        for &j in map.iter().filter(|&&j| j != usize::MAX) {
            set(j, fig.local[j], false);
        }
        if let Some(b) = rig.find("Board") {
            set(b, out(&board), true);
        }
        // The legs' effectors go with the feet, so a rewind's poses (which keep them) don't pin the feet to the board.
        for side in ["Left", "Right"] {
            let (Some(e), Some(f)) = (rig.find(&format!("{side}AnkleEffectorAux")), rig.find(&format!("{side}Foot")))
            else {
                continue;
            };
            let foot = world_of(rig, &pose.nodes, f);
            let up = rig.nodes[e].parent.map_or(Place::IDENTITY, |p| world_of(rig, &pose.nodes, p));
            let l = up.within(&foot);
            (pose.nodes[e].translation, pose.nodes[e].rotation) = (l.p.to_array(), l.q.to_array());
        }
        true
    }
}

fn figure<'a>(
    clips: &FootClips,
    map: &[usize],
    rig: &'a SceneGraph,
    rest: &'a [Place],
    w: &Walk,
    woman: bool,
) -> Option<(Figure<'a>, Place)> {
    let g = w.gait;
    let clip = |k: usize| &clips.clips[k];
    // There and back, eased at the ends.
    let there_and_back = |seconds: f32| 0.5 - 0.5 * (w.clock * std::f32::consts::PI / seconds).cos();
    let (walk, idle, len) = if woman { (WALK_WOMAN, IDLE_WOMAN, 2.3) } else { (WALK_MAN, IDLE_MAN, 3.5) };
    let carry = |b: &mut Body, from: &Body, t: f32| {
        for (k, (a, c)) in b.joints.iter_mut().zip(&from.joints).enumerate() {
            if clips.carry[k] {
                *a = nlerp(*a, *c, t);
            }
        }
        b.board = b.board.lerp(&from.board, t);
    };
    let carried = clip(WALK_MAN).at(w.phase);
    let mut body = clip(idle).at(there_and_back(len));
    carry(&mut body, &clip(WALK_MAN).at(0.25), 1.0);
    let mut stepping = clip(walk).at(w.phase);
    if woman {
        carry(&mut stepping, &carried, 1.0);
    }
    stepping.blend(&clip(RUN).at(w.phase), g.run);
    body.blend(&stepping, g.moving);
    if g.air > 0.0 {
        body.blend(&clip(LEAP).at((w.air_time / 0.7).min(0.85)), g.air);
    }
    if g.slide > 0.0 {
        // (the arms as a walk's, under the skid made below)
        body.blend(&clip(WALK_MAN).at(0.1), g.slide);
    }

    let find = |n: &str| rig.find(n);
    let hips = find("Hips")?;
    let limb = |a: &str, b: &str, c: &str| Some(Limb { root: find(a)?, mid: find(b)?, end: find(c)? });
    let legs = [limb("LeftUpLeg", "LeftLeg", "LeftFoot")?, limb("RightUpLeg", "RightLeg", "RightFoot")?];
    let arms = [limb("LeftArm", "LeftForeArm", "LeftHand")?, limb("RightArm", "RightForeArm", "RightHand")?];
    let spine = [find("Spine")?, find("Spine1")?, find("Spine2")?, find("Spine3")?];
    let mut fig = Figure { rig, local: rest.to_vec(), rest, hips };
    fig.local[hips] = body.hips;
    for (&j, q) in map.iter().zip(&body.joints) {
        if j != usize::MAX {
            fig.local[j].q = *q;
        }
    }

    if g.slide > 0.0 {
        skid(&mut fig, &legs, arms[1], &spine, w);
    }

    // The ground's slope in the rider's frame: its rise for each metre ahead and to the left.
    let ahead = foot::facing(w.yaw);
    let left = Vec3::Y.cross(ahead);
    let n = w.normal;
    let rise = |d: Vec3| -(n.x * d.x + n.z * d.z) / n.y.max(0.25);
    let on_ground = 1.0 - g.air;
    let (up, side) = (rise(ahead) * on_ground, rise(left) * on_ground);
    let (pitch, roll) = (up.atan(), side.atan());
    let ground = |p: Vec3| p.z * up + p.x * side;

    // The feet as the clip has them, taken to the slope; the hips come down for the lower one.
    let mut feet = legs.map(|l| fig.at(l.end));
    // Standing, both feet are flat on the snow (in the cutscenes' waits one rests on the board).
    let still = (1.0 - g.moving) * (1.0 - g.slide) * (1.0 - g.climb) * on_ground;
    // (closer together across a steep slope, where the upper leg would be folded up)
    let apart = 0.13 - 0.06 * side.abs().min(1.0);
    for (k, (f, side)) in feet.iter_mut().zip([1.0f32, -1.0]).enumerate() {
        let toes_out = Quat::from_rotation_y(side * 0.22);
        let stand =
            Place { p: Vec3::new(side * apart, ANKLE, side * 0.04 - 0.03), q: toes_out * fig.rest_at(legs[k].end).q };
        *f = f.lerp(&stand, still);
    }
    let h = fig.local[hips].p;
    fig.local[hips].p =
        h.lerp(Vec3::new(h.x.clamp(-0.06, 0.06), h.y.clamp(0.965, 0.98), h.z.clamp(-0.05, 0.05)), still);
    let tilt = Quat::from_rotation_arc(Vec3::Y, Vec3::new(-side, 1.0, -up).normalize());
    let mut drop = 0.0f32;
    for f in &mut feet {
        let h = ground(f.p);
        let lifted = ((f.p.y - ANKLE - 0.04) / 0.25).clamp(0.0, 1.0);
        f.p.y += h;
        f.q = Quat::IDENTITY.slerp(tilt, (1.0 - 0.7 * lifted) * on_ground) * f.q;
        drop = drop.min(h);
    }
    // (steep ground is taken with bent knees, more so going down)
    let crouch = 0.05 * g.moving * up.abs().min(0.8) + 0.10 * (-up).clamp(0.0, 0.8) * g.moving;
    fig.local[hips].p.y += drop * 0.75 - crouch;
    fig.local[hips].p.z += (0.10 * up.clamp(-0.6, 0.9)) * g.moving * (1.0 - g.slide);

    // The back: into the hill going up and across, held back going down, into a turn.
    let lean = (0.42 * pitch.clamp(-0.5, 0.8) * (0.35 + 0.65 * g.moving)) * (1.0 - g.climb);
    let bank = -0.30 * roll.clamp(-0.7, 0.7) + w.bank * 0.9;
    for s in spine {
        fig.turn(s, Quat::from_rotation_x((lean + 0.62 * g.climb) / 4.0) * Quat::from_rotation_z(bank / 4.0));
    }

    if g.climb > 0.01 {
        climb(&mut fig, &mut feet, (&legs, &arms), w, up.max(0.4));
    }
    for (l, f) in legs.into_iter().zip(feet) {
        fig.reach(l, f.p, Vec3::ZERO);
        fig.set_rotation(l.end, f.q);
    }
    if let Some(t) = w.throw {
        throw(&mut fig, &spine, arms[1], t);
    }

    // The board: in the left hand, on the back while both hands climb.
    let held = fig.at(arms[0].end).then(&body.board);
    let back = fig.at(spine[3]);
    let face = back.q * fig.rest_at(spine[3]).q.inverse();
    let slung = Place {
        p: back.p + face * Vec3::new(0.0, -0.05, -0.24),
        q: (face * Quat::from_rotation_z(0.35) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)).normalize(),
    };
    let board = held.lerp(&slung, smooth(g.climb));
    Some((fig, board))
}

/// Skidding down on the boots: side on and low, the left foot ahead, the free arm out for the balance.
fn skid(fig: &mut Figure, legs: &[Limb; 2], arm: Limb, spine: &[usize; 4], w: &Walk) {
    let t = smooth(w.gait.slide);
    let sway = (w.clock * 5.3).sin() * 0.5 + (w.clock * 8.9).sin() * 0.3;
    let side_on = Quat::from_rotation_y(-0.95);
    let hips = Place {
        p: Vec3::new(0.0, 0.79 + 0.015 * sway, -0.10),
        q: side_on * Quat::from_rotation_x(0.20) * rest_hips(fig),
    };
    fig.local[fig.hips] = fig.local[fig.hips].lerp(&hips, t);
    for s in spine {
        fig.turn(*s, Quat::from_rotation_y(0.11 * t) * Quat::from_rotation_x((0.05 + 0.01 * sway) * t));
    }
    for (l, z) in legs.iter().zip([0.27f32, -0.30]) {
        let foot = Place { p: Vec3::new(z * 0.10, ANKLE, z), q: Quat::from_rotation_y(-0.85) * fig.rest_at(l.end).q };
        let to = fig.at(l.end).lerp(&foot, t);
        fig.reach(*l, to.p, side_on * Vec3::Z);
        fig.set_rotation(l.end, to.q);
    }
    let chest = fig.at(spine[3]).p;
    let out = chest + Vec3::new(-0.42, 0.10 + 0.10 * sway, -0.34 + 0.06 * sway);
    let now = fig.at(arm.end).p;
    fig.reach(arm, now.lerp(out, t), Vec3::new(-0.3, -0.8, -0.3));
}

fn rest_hips(fig: &Figure) -> Quat {
    fig.rest[fig.hips].q
}

/// Climbing: the body close over the slope, a hand and the other side's foot going up in turn.
fn climb(fig: &mut Figure, feet: &mut [Place; 2], (legs, arms): (&[Limb; 2], &[Limb; 2]), w: &Walk, up: f32) {
    let t = smooth(w.gait.climb);
    let slope = Vec3::new(0.0, up, 1.0).normalize();
    let out = Vec3::new(0.0, 1.0, -up).normalize();
    let on = |along: f32, across: f32, off: f32| slope * along + Vec3::X * across + out * off;
    let bob = (w.phase * std::f32::consts::TAU * 2.0).sin() * 0.02;
    let hips = on(0.52 + bob, 0.0, 0.50);
    let sway = (w.phase * std::f32::consts::TAU).cos() * 0.05;
    fig.local[fig.hips].p = fig.local[fig.hips].p.lerp(hips + Vec3::X * sway, t);
    // A limb's way along the slope: down with the body's climb while it holds, up again off the snow.
    let cycle = |phase: f32| {
        let p = phase.rem_euclid(1.0);
        if p < 0.5 {
            (0.225 - 0.9 * p, 0.0)
        } else {
            let s = p * 2.0 - 1.0;
            (-0.225 + 0.45 * smooth(s), (s * std::f32::consts::PI).sin())
        }
    };
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let half = k as f32 * 0.5;
        let (along, lift) = cycle(w.phase + half);
        let target = on(along, side * 0.15, ANKLE + 0.10 * lift);
        feet[k].p = feet[k].p.lerp(target, t);
        let toes = Quat::from_rotation_x(-up.atan() * 0.55);
        let flat = fig.rest_at(legs[k].end).q;
        feet[k].q = nlerp(feet[k].q, toes * flat, t);
        let (along, lift) = cycle(w.phase + half + 0.5);
        let hand = on(1.22 + along * 0.9, side * 0.27, 0.05 + 0.12 * lift);
        let now = fig.at(arms[k].end).p;
        fig.reach(arms[k], now.lerp(hand, t), Vec3::new(side * 0.8, -0.6, -0.2));
    }
}

/// The throw: the right arm back over the shoulder, through, and down across the body.
fn throw(fig: &mut Figure, spine: &[usize; 4], arm: Limb, t: f32) {
    let release = foot::THROW_RELEASE;
    let keys = [
        (0.0, Vec3::new(-0.30, -0.45, 0.05), 0.0),
        (release * 0.62, Vec3::new(-0.34, 0.22, -0.34), -0.55),
        (release, Vec3::new(-0.16, 0.34, 0.42), 0.30),
        (release + 0.12, Vec3::new(0.16, -0.12, 0.50), 0.45),
        (foot::THROW_TIME, Vec3::new(-0.10, -0.45, 0.20), 0.0),
    ];
    let k = keys.windows(2).position(|w| t < w[1].0).unwrap_or(keys.len() - 2);
    let u = smooth((t - keys[k].0) / (keys[k + 1].0 - keys[k].0));
    let (hand, twist) = (keys[k].1.lerp(keys[k + 1].1, u), keys[k].2 + (keys[k + 1].2 - keys[k].2) * u);
    for &s in spine {
        fig.turn(s, Quat::from_rotation_y(twist / 4.0));
    }
    let weight = smooth(t / 0.08) * (1.0 - smooth((t - release - 0.12) / (foot::THROW_TIME - release - 0.12)));
    // (from the shoulders' middle, so the twist carries it)
    let chest = fig.at(spine[3]).p + Vec3::Y * 0.12;
    let target = chest + Quat::from_rotation_y(twist * 0.5) * hand;
    let now = fig.at(arm.end).p;
    fig.reach(arm, now.lerp(target, weight), Vec3::new(-0.8, -0.5, -0.3));
}
