use bevy::camera::visibility::CascadesVisibleEntities;
use bevy::prelude::*;

use super::load::{ModelClass, ObjectLod};
use super::lods::{ObjectLods, PlacementSlot, transform_box};
use crate::render::shadows::{CASCADES, CascadeFit, GameSun};
use crate::render::terrain::{CascadeView, Containment, cascade_slots, inside_an_earlier_cascade};

const LAST_DEPTH_FROM: f32 = 100.0;
const LAST_DEPTH_SLOPE: f32 = 0.004;
const LAST_MIN_METRIC: f32 = 0.02;

pub(super) fn shadow_cascades(
    class: ModelClass,
    views: &[CascadeView; CASCADES],
    (centre, half, radius): (Vec3, Vec3, f32),
    near_depth: f32,
) -> [bool; CASCADES] {
    if class != ModelClass::Prelight {
        return [false; CASCADES];
    }
    let slots = cascade_slots(views, centre, half, radius);
    std::array::from_fn(|i| {
        let (containment, metric, _) = slots[i];
        let inside_earlier = inside_an_earlier_cascade(&slots, i);
        let weighted = i + 1 < CASCADES
            || metric * (1.0 - (near_depth.abs() - LAST_DEPTH_FROM) * LAST_DEPTH_SLOPE) > LAST_MIN_METRIC;
        containment != Containment::Outside && !inside_earlier && weighted
    })
}

// PORT(choice): a placement casts only while its LOD is shown (a hidden entity casts nothing in Bevy). The SHAD lists
// test view 0's SelectLod, not its 0.002 size cull; at the console's cascades (400 m, near plane 0.5 m: the first
// cascade's box about 49 m wide, so a caster needs r over 0.49 m) that keeps no shadow from a placement on the disc,
// whose class-0 models with a [0] threshold list (the only ones SelectLod keeps under 0.002) are the marker flares and
// smoke markers, r 0.18–0.46 m. The port's Medium and Low shadow levels (250 and 200 m) narrow the first cascade to
// about 31 and 25 m, so a flare over r 0.31 or 0.25 m that view 0 culls (220–410 m away) in that cascade's column
// toward the sun would cast there by the game's rule; it casts nothing here. The console had the one shadow level.
pub(super) fn cascade_objects(
    lods: Option<Res<ObjectLods>>,
    cameras: Query<&GlobalTransform, crate::model_view::GameCamera3d>,
    mut suns: Query<(&CascadeFit, &mut CascadesVisibleEntities), With<GameSun>>,
    mut out: Local<[Vec<Entity>; CASCADES]>,
) {
    let Some(lods) = lods else { return };
    for (fit, mut visible) in &mut suns {
        let Some(camera) = fit.camera else { continue };
        let Ok(view) = cameras.get(camera) else { continue };
        let Some(lists) = visible.entities.get_mut(&camera) else { continue };
        let (eye, forward) = (view.translation(), view.forward().as_vec3());
        let views = fit.boxes.map(|(min, max)| CascadeView::of_box(fit.light, min, max));
        out.iter_mut().for_each(Vec::clear);
        let mut take_out = |slot: &PlacementSlot, object: &ObjectLod| {
            let Some(entities) = slot.state.and_then(|(k, _)| slot.entities.get(k)) else { return };
            let (centre, half) = transform_box(object, &slot.current);
            let near_depth = (slot.centre - eye).dot(forward) - slot.radius;
            let drawn = shadow_cascades(object.class, &views, (centre, half, slot.radius), near_depth);
            for (list, _) in out.iter_mut().zip(drawn).filter(|(_, d)| !*d) {
                list.extend(entities.iter().map(|&(e, _)| e));
            }
        };
        for slot in &lods.slots {
            if let Some(object) = lods.objects.get(slot.object) {
                take_out(slot, object);
            }
        }
        for m in lods.scripted.models.iter().flatten() {
            take_out(&m.slot, &m.model.lod);
        }
        for (list, out) in lists.iter_mut().zip(out.iter_mut()) {
            if !out.is_empty() {
                out.sort_unstable();
                list.entities.retain(|e| out.binary_search(e).is_err());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn views() -> [CascadeView; CASCADES] {
        let b =
            |w: f32| CascadeView::of_box(Mat3::IDENTITY, Vec3::new(0.0, -w / 2.0, -1000.0), Vec3::new(w, w / 2.0, 0.0));
        [b(40.0), b(120.0), b(400.0)]
    }

    #[test]
    fn the_shad_pass_tests_of_0x829c1e60() {
        let v = views();
        let at = |x: f32, r: f32, d: f32| {
            shadow_cascades(ModelClass::Prelight, &v, (Vec3::new(x, 0.0, 500.0), Vec3::splat(r / 3f32.sqrt()), r), d)
        };
        assert_eq!(at(20.0, 2.0, 20.0), [true, false, false]);
        assert_eq!(at(20.0, 0.4, 20.0), [false, false, false]);
        assert_eq!(at(39.0, 2.0, 20.0), [true, true, false]);
        assert_eq!(at(60.0, 8.0, 50.0), [false, true, false]);
        assert_eq!(at(100.0, 8.0, 200.0), [false, true, false]);
        assert_eq!(at(119.0, 8.0, 200.0), [false, true, true]);
        assert_eq!(at(119.0, 8.0, -224.0), [false, true, true]);
        assert_eq!(at(119.0, 8.0, 226.0), [false, true, false]);
        assert_eq!(at(300.0, 8.0, 224.0), [false, false, true]);
        assert_eq!(at(300.0, 8.0, 260.0), [false, false, false]);
        assert_eq!(at(300.0, 8.0, -20.0), [false, false, true]);
        assert_eq!(at(300.0, 8.0, f32::NAN), [false, false, false]);
        let bounds = (Vec3::new(20.0, 0.0, 500.0), Vec3::splat(2.0 / 3f32.sqrt()), 2.0);
        assert_eq!(shadow_cascades(ModelClass::Forward, &v, bounds, 20.0), [false; CASCADES]);
        assert_eq!(shadow_cascades(ModelClass::Translucent, &v, bounds, 20.0), [false; CASCADES]);
    }
}
