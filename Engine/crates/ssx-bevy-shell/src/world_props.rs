use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use bevy::prelude::*;
use ssx_content::ContentId;
use ssx_net_proto::props::PropsView;
use ssx_physics::collision::{PlacedLayer, PlacedProp, PropObject};

use ssx_bevy_render::objects::{PropModelReserve, ScriptModel, ScriptObjects};
use ssx_bevy_world::ride::Ride;

pub const MAX_LAYER_TRIANGLES: usize = 32_768;
pub const PROP_SLOTS: usize = ssx_net_proto::props::MAX_PROPS;

#[derive(Resource, Default)]
pub struct PropsTarget {
    pub network: Option<PropsFeed>,
    pub local: Option<PropsFeed>,
    pub reserve_network: bool,
    pub reserve_local: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropsFeed {
    pub view: Option<PropsView>,
    pub time: Option<f64>,
}

#[derive(Resource, Default)]
pub struct PropObjects {
    generation: Option<u64>,
    objects: HashMap<String, Result<Arc<PropObject>, String>>,
    warmed: Option<std::path::PathBuf>,
}

// PORT(choice): 64 objects (an instance's props show 16 objects at most, `ssx_net_proto::props::MAX_PROP_OBJECTS`; a
// session's levels' worth); the console had no scripts.
const MAX_RESOLVED: usize = 64;

impl PropObjects {
    pub fn resolve(&mut self, root: &std::path::Path, object: &str) -> Result<Arc<PropObject>, String> {
        let content = ssx_assets::content::GameContent::of(root);
        let generation = content.generation();
        if self.generation != Some(generation) {
            self.objects.clear();
            self.generation = Some(generation);
        }
        if let Some(r) = self.objects.get(object) {
            return r.clone();
        }
        let r = ContentId::parse(object)
            .map_err(|e| format!("{}: {e}", ssx_core::text::shown(object)))
            .and_then(|id| PropObject::resolve(&content, &id))
            .map(Arc::new);
        if self.objects.len() >= MAX_RESOLVED {
            self.objects.clear();
        }
        self.objects.insert(object.to_string(), r.clone());
        r
    }
}

#[derive(Resource, Default)]
pub struct PropsApplied {
    present: Vec<(u32, u32)>,
    layer: Option<Arc<PlacedLayer>>,
    warned: BTreeSet<String>,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropsSet;

pub fn register(app: &mut App) {
    app.init_resource::<PropsTarget>().init_resource::<PropsApplied>().init_resource::<PropObjects>();
    app.add_systems(FixedUpdate, apply.in_set(PropsSet).before(ssx_bevy_core::ride_shared::RideStepSet));
    app.add_systems(Update, reserve);
}

fn reserve(target: Res<PropsTarget>, mut slots: ResMut<PropModelReserve>) {
    let want = if target.reserve_network || target.reserve_local { PROP_SLOTS } else { 0 };
    if slots.0 != want {
        slots.0 = want;
    }
}

pub fn apply(
    ride: Option<Res<Ride>>,
    target: Res<PropsTarget>,
    (mut state, mut resolved): (ResMut<PropsApplied>, ResMut<PropObjects>),
    mut objects: ResMut<ScriptObjects>,
) {
    let Some(ride) = ride else {
        if state.layer.is_some() || !state.present.is_empty() {
            (state.layer, state.present) = (None, Vec::new());
        }
        if !objects.props.is_empty() {
            objects.props.clear();
        }
        return;
    };
    if (target.reserve_network || target.reserve_local) && resolved.warmed.as_deref() != Some(ride.big_root()) {
        let root = ride.big_root().to_path_buf();
        resolved.warmed = Some(root.clone());
        bevy::tasks::AsyncComputeTaskPool::get()
            .spawn(async move {
                if let Err(e) = ssx_assets::content::GameContent::of(&root).warm_disc_objects() {
                    warn!("props: the disc's objects' records are not decoded ahead: {e:#}");
                }
            })
            .detach();
    }
    let feed = target.network.as_ref().or(target.local.as_ref());
    let time = feed.and_then(|f| f.time);
    let view = feed.and_then(|f| f.view.as_ref()).zip(time);
    let present: Vec<(u32, u32)> =
        view.map_or_else(Vec::new, |(v, t)| v.present(t).map(|s| (s.prop, s.from)).collect());
    let world = &ride.world().collision;
    let same_world = match (&state.layer, world.placed()) {
        (Some(ours), Some(set)) => Arc::ptr_eq(ours, &set),
        (None, None) => true,
        _ => false,
    };
    if present == state.present && same_world {
        return;
    }
    let state = &mut *state;
    let mut props = Vec::new();
    let mut models = Vec::new();
    let mut triangles = 0usize;
    if let Some((view, t)) = view {
        for o in view.objects() {
            let _ = resolved.resolve(ride.big_root(), o);
        }
        for s in view.present(t) {
            let name = view.object_of(s);
            let object = match resolved.resolve(ride.big_root(), name) {
                Ok(o) => o,
                Err(why) => {
                    if state.warned.insert(name.to_string()) {
                        warn!("props: prop {} is not in this game's collision: {why}", s.prop);
                    }
                    continue;
                }
            };
            if triangles + object.triangles.len() > MAX_LAYER_TRIANGLES {
                if state.warned.insert(format!("#{}", s.prop)) {
                    warn!(
                        "props: prop {} would bring the props past {MAX_LAYER_TRIANGLES} collision triangles",
                        s.prop
                    );
                }
                continue;
            }
            triangles += object.triangles.len();
            let tf = &s.transform;
            let placement = ssx_assets::track_objects::Placement {
                scale: [tf.scale; 3],
                rotation: tf.rotation,
                position: tf.position,
                unk: [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            };
            if let Some(collision) = &object.collision {
                let (object, audio) = (name.to_string(), object.audio.clone());
                props.push(PlacedProp {
                    key: u64::from(s.prop),
                    object,
                    audio,
                    collision: collision.clone(),
                    placement,
                });
            }
            if let Ok(id) = ContentId::parse(name) {
                let transform = Transform {
                    translation: Vec3::from_array(tf.position),
                    rotation: Quat::from_array(tf.rotation),
                    scale: Vec3::splat(tf.scale),
                };
                models.push(ScriptModel {
                    key: ("#prop".into(), s.prop),
                    version: 0,
                    object: id,
                    transform,
                    ao: 1.0,
                    shown: true,
                });
            }
        }
    }
    let layer = if props.is_empty() {
        None
    } else {
        let (layer, left_out) = PlacedLayer::build(&props);
        if left_out > 0 {
            warn!("props: {left_out} collision clusters the world cannot hold left out");
        }
        Some(Arc::new(layer))
    };
    world.set_placed(layer.clone());
    info!(
        "props: {} props ({triangles} collision triangles) in the ride's collision from its step {} (the clock {:.3})",
        props.len(),
        ride.steps + 1,
        time.unwrap_or(0.0)
    );
    (state.layer, state.present) = (layer, present);
    if objects.props != models {
        objects.props = models;
    }
}
