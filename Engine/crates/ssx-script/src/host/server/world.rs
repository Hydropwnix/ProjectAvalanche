use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use ssx_content::ContentId;

use super::super::elements::ClientId;

pub const MAX_BLEND_S: f64 = 60.0;
pub const MAX_PRECIPITATION: f64 = 1.0;
pub const MAX_WIND_SPEED: f64 = 20.0;
pub const MAX_PACKAGES_PER_FIELD: usize = 8;

// PORT(choice): 4 a package and 8 an instance a second: each change replicates the instance's scene in force (at most
// 820 bytes) to each of its riders, so 8 a second bound it to 6.4 KiB/s a rider at the worst, and each starts a blend
// of the lighting or the post-FX; the game's own scene changes come from triggers a rider rides through (the
// whiteout, the weather volumes), a few a minute; the console had no scripts.
pub const SCENE_PER_SECOND: usize = 4;
pub const SCENE_PER_SECOND_ALL: usize = 8;
// PORT(choice): 16 a package, 32 together a second: each is one control message to one client (at most 33 bytes) on
// its reliable channel, beside the round's own; a gamemode respawns or freezes a few riders at a time; the console had
// no scripts.
pub const RIDER_PER_SECOND: usize = 16;
pub const RIDER_PER_SECOND_ALL: usize = 32;
// PORT(choice): 2 a second: each restarts the rider's run (`doRestart` 0x825F2570 tears the level's scripts and
// entities down and loads them again) and in a validated round ends its run's checks; a script that restarts a rider
// every frame would leave it no ride; the console had no scripts.
pub const PLACEMENTS_PER_RIDER_SECOND: usize = 2;
// PORT(choice): 8 a package, 16 together, one player every 2 s: each move leaves the player's level and launches the
// new instance's (a level's load takes 2 to 9 s on the reference machine), so a faster player's moves only stack
// relaunches; the console had no scripts.
pub const MOVES_PER_SECOND: usize = 8;
pub const MOVES_PER_SECOND_ALL: usize = 16;
pub const MOVE_EVERY: Duration = Duration::from_secs(2);
// PORT(choice): 4 a package, 8 together, one a second: each instance is a room with its replicated entities, a round
// mode's cycle and the validation of its levels (a map's load on the validation worker: its collision and its start
// simulated, 0.2 to 3 s); the server's configured instances come on top; the console had no scripts.
pub const INSTANCES_PER_PACKAGE: usize = 4;
pub const INSTANCES_ALL: usize = 8;
pub const INSTANCES_PER_SECOND: usize = 1;
pub const WORLD_CALLS: &[&str] = &[
    "spawnRider",
    "respawnRider",
    "freezeRider",
    "setRiderCharacter",
    "startCountdown",
    "createInstance",
    "setPlayerInstance",
    "setLighting",
    "setSky",
    "setWeather",
    "setPostFx",
];

impl WorldKind {
    pub fn call(&self) -> &'static str {
        match self {
            Self::Place { placement: Placement::Restart, .. } => "respawnRider",
            Self::Place { .. } => "spawnRider",
            Self::Freeze { .. } => "freezeRider",
            Self::Character { .. } => "setRiderCharacter",
            Self::Countdown { .. } => "startCountdown",
            Self::Create(_) => "createInstance",
            Self::Move { .. } => "setPlayerInstance",
            Self::Scene { change, .. } => match change.field() {
                SceneField::Lighting => "setLighting",
                SceneField::Sky => "setSky",
                SceneField::Weather => "setWeather",
                SceneField::PostFx => "setPostFx",
            },
        }
    }

    pub fn target(&self) -> (Option<ClientId>, Option<u16>) {
        match self {
            Self::Place { client, instance, .. }
            | Self::Freeze { client, instance, .. }
            | Self::Character { client, instance, .. } => (Some(*client), Some(*instance)),
            Self::Countdown { instance, .. } | Self::Scene { instance, .. } => (None, Some(*instance)),
            Self::Create(n) => (None, Some(n.id)),
            Self::Move { client, to } => (Some(*client), Some(*to)),
        }
    }
}

pub const MAX_CAPACITY: i64 = 64;
pub const MAX_ROTATION: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SceneField {
    Lighting = 0,
    Sky = 1,
    Weather = 2,
    PostFx = 3,
}

impl SceneField {
    pub fn name(self) -> &'static str {
        match self {
            Self::Lighting => "lighting",
            Self::Sky => "sky",
            Self::Weather => "weather",
            Self::PostFx => "post-FX",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherSet {
    pub precipitation: Option<f32>,
    pub wind_speed: Option<f32>,
    pub wind_direction: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SceneChange {
    Lighting { id: ContentId, blend: f32 },
    Sky { id: ContentId },
    Weather(WeatherSet),
    PostFx { id: ContentId, blend: f32 },
    Clear { field: SceneField, blend: f32 },
}

impl SceneChange {
    pub fn field(&self) -> SceneField {
        match self {
            Self::Lighting { .. } => SceneField::Lighting,
            Self::Sky { .. } => SceneField::Sky,
            Self::Weather(_) => SceneField::Weather,
            Self::PostFx { .. } => SceneField::PostFx,
            Self::Clear { field, .. } => *field,
        }
    }
}

#[cfg(feature = "wire")]
#[derive(Clone, Debug, PartialEq)]
pub enum WireScene {
    Set(ssx_net_proto::scene::SceneValue),
    Clear { field: ssx_net_proto::scene::SceneField, blend: f32 },
}

#[cfg(feature = "wire")]
const _: () = {
    use ssx_net_proto::scene as wire;
    assert!(MAX_BLEND_S as f32 == wire::MAX_BLEND_S);
    assert!(MAX_PRECIPITATION as f32 == wire::MAX_PRECIPITATION);
    assert!(MAX_WIND_SPEED as f32 == wire::MAX_WIND_SPEED);
    assert!(MAX_PACKAGES_PER_FIELD == wire::MAX_PACKAGES_PER_FIELD);
    assert!(wire::SceneField::ALL.len() == 4);
};

#[cfg(feature = "wire")]
impl SceneField {
    pub fn to_wire(self) -> ssx_net_proto::scene::SceneField {
        use ssx_net_proto::scene::SceneField as W;
        match self {
            Self::Lighting => W::Lighting,
            Self::Sky => W::Sky,
            Self::Weather => W::Weather,
            Self::PostFx => W::PostFx,
        }
    }

    pub fn of_wire(f: ssx_net_proto::scene::SceneField) -> Self {
        use ssx_net_proto::scene::SceneField as W;
        match f {
            W::Lighting => Self::Lighting,
            W::Sky => Self::Sky,
            W::Weather => Self::Weather,
            W::PostFx => Self::PostFx,
        }
    }
}

#[cfg(feature = "wire")]
impl SceneChange {
    pub fn to_wire(self) -> WireScene {
        use ssx_net_proto::scene::{SceneValue, WeatherValues};
        match self {
            Self::Lighting { id, blend } => WireScene::Set(SceneValue::Lighting { id: id.to_string(), blend }),
            Self::Sky { id } => WireScene::Set(SceneValue::Sky { id: id.to_string() }),
            Self::Weather(w) => WireScene::Set(SceneValue::Weather(WeatherValues {
                precipitation: w.precipitation,
                wind_speed: w.wind_speed,
                wind_direction: w.wind_direction,
            })),
            Self::PostFx { id, blend } => WireScene::Set(SceneValue::PostFx { id: id.to_string(), blend }),
            Self::Clear { field, blend } => WireScene::Clear { field: field.to_wire(), blend },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    Restart,
    At { position: [f32; 3], heading: f32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewInstance {
    pub id: u16,
    pub mode: String,
    pub levels: Vec<String>,
    pub capacity: Option<u16>,
    pub gamemode: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorldKind {
    Place { client: ClientId, instance: u16, placement: Placement },
    Freeze { client: ClientId, instance: u16, frozen: bool },
    Character { client: ClientId, instance: u16, character: ContentId },
    Countdown { instance: u16, round: u16 },
    Create(NewInstance),
    Move { client: ClientId, to: u16 },
    Scene { instance: u16, change: SceneChange },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldOrder {
    pub package: String,
    pub kind: WorldKind,
}

fn fits(times: &mut VecDeque<Duration>, now: Duration, per_second: usize) -> bool {
    while times.front().is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1)) {
        times.pop_front();
    }
    times.len() < per_second
}

#[derive(Default)]
struct Rates {
    scene: VecDeque<Duration>,
    rider: VecDeque<Duration>,
    moves: VecDeque<Duration>,
    made: VecDeque<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Made {
    pub package: String,
}

#[derive(Default)]
pub struct WorldCaps {
    packages: BTreeMap<String, Rates>,
    scene_all: BTreeMap<u16, VecDeque<Duration>>,
    rider_all: VecDeque<Duration>,
    moves_all: VecDeque<Duration>,
    placements: BTreeMap<ClientId, VecDeque<Duration>>,
    moved: BTreeMap<ClientId, Duration>,
    pub(crate) made: BTreeMap<u16, Made>,
}

impl WorldCaps {
    pub(crate) fn scene(&mut self, package: &str, instance: u16, now: Duration) -> Result<(), String> {
        let mine = &mut self.packages.entry(package.to_string()).or_default().scene;
        if !fits(mine, now, SCENE_PER_SECOND) {
            return Err(format!(
                "the package made {SCENE_PER_SECOND} scene changes in the last second (at most {SCENE_PER_SECOND})"
            ));
        }
        let all = self.scene_all.entry(instance).or_default();
        if !fits(all, now, SCENE_PER_SECOND_ALL) {
            return Err(format!(
                "the packages made {SCENE_PER_SECOND_ALL} scene changes of instance {instance} in the last second (at most {SCENE_PER_SECOND_ALL})"
            ));
        }
        all.push_back(now);
        self.packages.entry(package.to_string()).or_default().scene.push_back(now);
        Ok(())
    }

    pub(crate) fn rider(&mut self, package: &str, placing: Option<ClientId>, now: Duration) -> Result<(), String> {
        let mine = &mut self.packages.entry(package.to_string()).or_default().rider;
        if !fits(mine, now, RIDER_PER_SECOND) {
            return Err(format!(
                "the package gave {RIDER_PER_SECOND} rider orders in the last second (at most {RIDER_PER_SECOND})"
            ));
        }
        if !fits(&mut self.rider_all, now, RIDER_PER_SECOND_ALL) {
            return Err(format!(
                "the packages gave {RIDER_PER_SECOND_ALL} rider orders in the last second (at most {RIDER_PER_SECOND_ALL})"
            ));
        }
        if let Some(c) = placing {
            let p = self.placements.entry(c).or_default();
            if !fits(p, now, PLACEMENTS_PER_RIDER_SECOND) {
                return Err(format!(
                    "the rider was placed {PLACEMENTS_PER_RIDER_SECOND} times in the last second (at most {PLACEMENTS_PER_RIDER_SECOND})"
                ));
            }
            p.push_back(now);
        }
        self.rider_all.push_back(now);
        self.packages.entry(package.to_string()).or_default().rider.push_back(now);
        Ok(())
    }

    pub(crate) fn moving(&mut self, package: &str, client: ClientId, now: Duration) -> Result<(), String> {
        if let Some(ago) = self.moved.get(&client).map(|t| now.saturating_sub(*t)).filter(|ago| *ago < MOVE_EVERY) {
            let every = MOVE_EVERY.as_secs();
            return Err(format!("the player was moved {:.1} s ago (one move every {every} s)", ago.as_secs_f64()));
        }
        let mine = &mut self.packages.entry(package.to_string()).or_default().moves;
        if !fits(mine, now, MOVES_PER_SECOND) {
            return Err(format!(
                "the package moved {MOVES_PER_SECOND} players in the last second (at most {MOVES_PER_SECOND})"
            ));
        }
        if !fits(&mut self.moves_all, now, MOVES_PER_SECOND_ALL) {
            return Err(format!(
                "the packages moved {MOVES_PER_SECOND_ALL} players in the last second (at most {MOVES_PER_SECOND_ALL})"
            ));
        }
        self.moves_all.push_back(now);
        self.packages.entry(package.to_string()).or_default().moves.push_back(now);
        self.moved.insert(client, now);
        Ok(())
    }

    pub(crate) fn create(&mut self, package: &str, id: u16, now: Duration) -> Result<(), String> {
        let mine = self.made.values().filter(|m| m.package == package).count();
        if mine >= INSTANCES_PER_PACKAGE {
            return Err(format!("the package made {mine} instances (at most {INSTANCES_PER_PACKAGE})"));
        }
        if self.made.len() >= INSTANCES_ALL {
            return Err(format!("the packages made {} instances (at most {INSTANCES_ALL})", self.made.len()));
        }
        let rate = &mut self.packages.entry(package.to_string()).or_default().made;
        if !fits(rate, now, INSTANCES_PER_SECOND) {
            return Err(format!(
                "the package made an instance in the last second (at most {INSTANCES_PER_SECOND} a second)"
            ));
        }
        rate.push_back(now);
        self.made.insert(id, Made { package: package.to_string() });
        Ok(())
    }

    pub(crate) fn made_by(&self, package: &str) -> BTreeSet<u16> {
        self.made.iter().filter(|(_, m)| m.package == package).map(|(i, _)| *i).collect()
    }

    pub(crate) fn package_stopped(&mut self, package: &str) {
        self.packages.remove(package);
        self.made.retain(|_, m| m.package != package);
    }

    pub(crate) fn client_left(&mut self, client: ClientId) {
        self.placements.remove(&client);
        self.moved.remove(&client);
    }
}
