mod ops;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;

// PORT(choice): a package holds at most 64 placed effects and every package together 128, 4 lights and together 8,
// 64 models and together 256, 32 objects' looks; it makes at most 32 placements a second (a model loads its meshes
// and textures on a worker). The totals are what the frame takes (round modorders1, four packages on alps0103 at
// 1280×720 on the Arc 140T, whose budget is 16.7 ms a frame, 7–9 ms without packages): 202 effects made the frame
// 1.8–2.2 ms longer (the particles' update on the CPU), 16 point lights reaching 1 000 m 4.3 ms more GPU time (3.6 of
// it the opaque pass: every fragment walks the dynamic records), 256 models moved every frame 0.3–2.9 ms; so the
// effects came down to 128 and the lights to 8 (2.3 ms more of the opaque pass, measured). From the game: the particle manager binds at most 0x180 = 384 effect records for everything a
// level plays (`ActiveParticleEffectInfo` at manager +0x3078, ctor 0x8295BB70) and none past them
// (0x8295B1E4–0x8295B31C; the port reports such an effect `failed`); the dynamic lights are a growing vector
// (0x8297FDF0), each one of the vis manager's 4 256 handles (0x82D46780), where the port's light records are a buffer
// sized once at the level's start; the models' slots are reserved at the level's spawn (the placement buffer's bind
// group is made there). The console had no placement a package could make.
pub const MAX_EFFECTS: usize = 64;
pub const SCRIPT_EFFECTS: usize = 128;
pub const MAX_LIGHTS: usize = 4;
pub const SCRIPT_LIGHTS: usize = 8;
pub const MAX_MODELS: usize = 64;
pub const SCRIPT_MODELS: usize = 256;
pub const MAX_LOOKS: usize = 32;
pub const MAKES_PER_SECOND: usize = 32;
pub const MAX_COORD: f64 = 1.0e5;
pub const MAX_LENGTH: f64 = 1.0e3;
pub const MAX_RADIUS: f64 = 1.0e5;

// PORT(choice): a package has at most one hint popup queued or up (the game's queue, 0x825BD678, is a growing vector
// pushed by 0x825BEDF0 with no count: its own popups come one at a time from the tutorial's script), its text at most
// 1 024 bytes. The console's popups show the game's own strings (`DO_TutorialPopup` 0x824DC908 takes a string key).
pub const MAX_HINT_BYTES: usize = 1024;

// PORT(choice): at most two movies play on anchors at once for every package together, one a package (each holds a
// decoder — a package's movie in a process of its own — and up to 128 MiB of pictures and units in flight); at most
// four starts a second a package. The console's movie player plays one movie at a time, full screen (0x824F9F48).
pub const MAX_MOVIES: usize = 2;
pub const MOVIES_PER_PACKAGE: usize = 1;
pub const MOVIE_STARTS_PER_SECOND: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    At([f32; 3]),
    Rider { joint: String },
    Object { object: ContentId, near: [f32; 3] },
}

impl Place {
    pub fn kind(&self) -> &'static str {
        match self {
            Place::At(_) => "at",
            Place::Rider { .. } => "rider",
            Place::Object { .. } => "object",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
}

impl Default for Node {
    fn default() -> Self {
        Node { position: [0.0; 3], rotation: [0.0; 3], scale: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectSpec {
    pub particles: ContentId,
    pub effect: Option<String>,
    pub place: Place,
    pub node: Node,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Point,
    Spot,
    Box,
}

pub const LIGHT_KINDS: &[&str] = &["point", "spot", "box"];

impl LightKind {
    pub fn as_str(self) -> &'static str {
        LIGHT_KINDS[self as usize]
    }

    pub fn parse(s: &str) -> Option<Self> {
        [LightKind::Point, LightKind::Spot, LightKind::Box].into_iter().find(|k| k.as_str() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LightSpec {
    pub kind: LightKind,
    pub place: Place,
    pub node: Node,
    pub colour: u32,
    pub diffuse: f32,
    pub specular: f32,
    pub specular_on: bool,
    pub inner: f32,
    pub outer: f32,
    pub falloff: f32,
    pub cone: f32,
    pub penumbra: f32,
    pub dropoff: f32,
    pub width: f32,
    pub height: f32,
    pub projection: Option<ContentId>,
}

impl LightSpec {
    pub fn new(kind: LightKind, place: Place) -> Self {
        LightSpec {
            kind,
            place,
            node: Node::default(),
            colour: 0xFF_FF_FF,
            diffuse: 1.0,
            specular: 1.0,
            specular_on: false,
            inner: 0.0,
            outer: 1.0,
            falloff: 1.0,
            cone: 0.0,
            penumbra: 0.0,
            dropoff: 0.0,
            width: 0.0,
            height: 0.0,
            projection: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelSpec {
    pub object: ContentId,
    pub at: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub ao: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LookSpec {
    pub object: ContentId,
    pub near: Option<([f32; 3], f32)>,
    pub ao: Option<f32>,
    pub visible: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaceSpec {
    Effect(EffectSpec),
    Light(LightSpec),
    Model(ModelSpec),
    Look(LookSpec),
}

pub const PLACE_KINDS: &[&str] = &["effect", "light", "model", "look"];

impl PlaceSpec {
    pub fn kind(&self) -> &'static str {
        PLACE_KINDS[self.index()]
    }

    fn index(&self) -> usize {
        match self {
            PlaceSpec::Effect(_) => 0,
            PlaceSpec::Light(_) => 1,
            PlaceSpec::Model(_) => 2,
            PlaceSpec::Look(_) => 3,
        }
    }

    fn outcome(&self) -> PlaceSpec {
        let bound = |p: &Place| match p {
            Place::At(_) => Place::At([0.0; 3]),
            other => other.clone(),
        };
        match self {
            PlaceSpec::Effect(e) => PlaceSpec::Effect(EffectSpec {
                particles: e.particles.clone(),
                effect: e.effect.clone(),
                place: bound(&e.place),
                node: Node::default(),
            }),
            PlaceSpec::Light(l) => PlaceSpec::Light(LightSpec {
                projection: l.projection.clone(),
                ..LightSpec::new(l.kind, bound(&l.place))
            }),
            PlaceSpec::Model(m) => PlaceSpec::Model(ModelSpec {
                object: m.object.clone(),
                at: [0.0; 3],
                rotation: [0.0; 3],
                scale: [1.0; 3],
                ao: 1.0,
            }),
            PlaceSpec::Look(l) => {
                PlaceSpec::Look(LookSpec { object: l.object.clone(), near: l.near, ao: None, visible: None })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
    Finish,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WantedPlace {
    pub package: String,
    pub n: u32,
    pub version: u64,
    pub serial: u64,
    pub spec: PlaceSpec,
    pub switch: Switch,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WantedHint {
    pub package: String,
    pub id: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WantedMovie {
    pub package: String,
    pub id: u64,
    pub movie: ContentId,
    pub screen: String,
    pub anchor: String,
    pub looping: bool,
    pub paused: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaceSync {
    pub level: Option<u64>,
    pub places: Vec<WantedPlace>,
    pub hints: Vec<WantedHint>,
    pub movies: Vec<WantedMovie>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaceReport {
    Loading,
    Shown,
    Finished,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintReport {
    Queued,
    Shown,
    Closed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MovieReport {
    Loading,
    Playing,
    Paused,
    Ended,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedFrame {
    pub places: BTreeMap<(String, u32), (u64, PlaceReport)>,
    pub hints: BTreeMap<(String, u64), HintReport>,
    pub movies: BTreeMap<(String, u64), MovieReport>,
}

pub(crate) type PlacedEvents = (Vec<(String, u64)>, Vec<(String, u64, Option<String>)>);

#[derive(Default)]
struct PackagePlaces {
    last: u32,
    makes: VecDeque<Duration>,
    movie_starts: VecDeque<Duration>,
}

struct Held {
    want: WantedPlace,
    since: u64,
}

#[derive(Default)]
pub struct Places {
    places: BTreeMap<(String, u32), Held>,
    hints: BTreeMap<(String, u64), WantedHint>,
    closed: BTreeMap<(String, u64), ()>,
    movies: BTreeMap<(String, u64), WantedMovie>,
    over: BTreeMap<(String, u64), Option<MovieReport>>,
    packages: BTreeMap<String, PackagePlaces>,
    next_id: u64,
    level: Option<u64>,
    version: u64,
    sync: Arc<PlaceSync>,
    dirty: bool,
}

fn fits(times: &mut VecDeque<Duration>, now: Duration, per_second: usize) -> bool {
    while times.front().is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1)) {
        times.pop_front();
    }
    times.len() < per_second
}
