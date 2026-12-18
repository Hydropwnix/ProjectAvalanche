use std::sync::Arc;

use glam::{Quat, Vec3};
use ssx_assets::track_objects::Placement;
use ssx_content::model::Collision;
use ssx_content::model::collision::{CollisionTriangle, build};

use super::*;
use crate::collision::{RIDABLE_CLASS_MASK, SegmentQuery};
use crate::props::prop_material_id;
use crate::surface;
use crate::testutil::plane;

fn cube(surface_id: u32, group: u32) -> Arc<Collision> {
    let c = |x: f32, y: f32, z: f32| [x - 0.5, y - 0.5, z - 0.5];
    let quads = [
        [c(0., 1., 0.), c(0., 1., 1.), c(1., 1., 1.), c(1., 1., 0.)],
        [c(0., 0., 0.), c(1., 0., 0.), c(1., 0., 1.), c(0., 0., 1.)],
        [c(1., 0., 0.), c(1., 1., 0.), c(1., 1., 1.), c(1., 0., 1.)],
        [c(0., 0., 0.), c(0., 0., 1.), c(0., 1., 1.), c(0., 1., 0.)],
        [c(0., 0., 1.), c(1., 0., 1.), c(1., 1., 1.), c(0., 1., 1.)],
        [c(0., 0., 0.), c(0., 1., 0.), c(1., 1., 0.), c(1., 0., 0.)],
    ];
    let mut tris = Vec::new();
    for q in quads {
        tris.push(CollisionTriangle { corners: [q[0], q[1], q[2]], surface_id, group });
        tris.push(CollisionTriangle { corners: [q[0], q[2], q[3]], surface_id, group });
    }
    let (collision, degenerate) = build(&tris);
    assert_eq!(degenerate, 0);
    Arc::new(collision)
}

fn at(position: Vec3, scale: f32, ao: f32) -> Placement {
    Placement {
        scale: [scale; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        position: position.to_array(),
        unk: [1.0, 1.0, ao, 0.0, 0.0, 0.0],
    }
}

fn prop(key: u64, collision: Arc<Collision>, placement: Placement) -> PlacedProp {
    PlacedProp { key, object: format!("test:object/{key}"), audio: None, collision, placement }
}

fn layer(props: &[PlacedProp]) -> Arc<PlacedLayer> {
    let (l, left_out) = PlacedLayer::build(props);
    assert_eq!(left_out, 0);
    Arc::new(l)
}

#[test]
fn a_prop_is_in_the_queries_while_its_layer_is_set() {
    let w = plane(10.0, 0.0);
    let base_clusters = w.clusters.len() as u32;
    let from = Vec3::new(1.0, 5.0, 2.0);
    let ground = w.ray_cast(from, -Vec3::Y, 10.0).expect("the plane");
    assert!(ground.cluster < base_clusters && w.placed().is_none());

    w.set_placed(Some(layer(&[prop(7, cube(40, 2), at(Vec3::new(1.0, 1.0, 2.0), 2.0, 0.5))])));
    let h = w.ray_cast(from, -Vec3::Y, 10.0).expect("the box");
    assert!((h.point.y - 2.0).abs() < 1e-5, "the 2 m box's top at y 2: {}", h.point);
    assert_eq!(h.cluster, base_clusters, "the layer's first cluster after the level's");
    let c = w.cluster(h.cluster).expect("the prop's cluster");
    assert_eq!((c.class, c.surface_id), (2, prop_material_id(40, 0.5)));
    let entity = w.cluster_entity_of(h.cluster);
    assert_eq!(entity, w.entities.len() as u32 + 1);
    assert_eq!(w.entity(entity).map(|e| e.object), Some("test:object/7".to_string()));
    assert_eq!(w.surface_weights(h.cluster, h.tri, h.bary, 1.0), surface::object_contact_weights(c.surface_id, 1.0));
    assert_eq!(w.smooth_normal(h.cluster, h.tri, h.bary, h.contact_normal), h.contact_normal);
    assert!(w.ray_cast_masked(from, -Vec3::Y, 10.0, RIDABLE_CLASS_MASK).is_some_and(|h| h.cluster == base_clusters));
    let s = w.segment_query(&SegmentQuery::sphere(from, from - Vec3::Y * 10.0, 0.25, 0)).expect("sweep");
    assert!(s.cluster >= base_clusters && (s.point.y - 2.0).abs() < 1e-4);
    let (p, _) = w.particle_sweep(Vec3::new(1.0, 2.5, 2.0), -Vec3::Y).expect("particle");
    assert!((p.y - 2.0).abs() < 1e-5);

    w.set_placed(None);
    assert_eq!(w.ray_cast(from, -Vec3::Y, 10.0), Some(ground));
    assert!(w.cluster(base_clusters).is_none() && w.cluster_entity_of(base_clusters) == 0);
    assert!(w.entity(entity).is_none());
}

#[test]
fn a_props_hit_wins_only_when_strictly_nearer() {
    let w = plane(10.0, 0.0);
    let from = Vec3::new(1.0, 5.0, 2.0);
    let ground = w.ray_cast(from, -Vec3::Y, 10.0).expect("the plane");
    w.set_placed(Some(layer(&[
        prop(1, cube(10, 0), at(Vec3::new(1.0, -0.5, 2.0), 1.0, 1.0)),
        prop(2, cube(10, 0), at(Vec3::new(1.0, -3.0, 2.0), 1.0, 1.0)),
    ])));
    assert_eq!(w.ray_cast(from, -Vec3::Y, 10.0), Some(ground));
}

#[test]
fn a_clone_keeps_the_layer_of_its_time() {
    let w = plane(10.0, 0.0);
    w.set_placed(Some(layer(&[prop(1, cube(10, 0), at(Vec3::new(1.0, 1.0, 2.0), 1.0, 1.0))])));
    let copy = w.clone();
    w.set_placed(None);
    assert!(copy.placed().is_some_and(|l| l.keys == [1]) && w.placed().is_none());
    let h = copy.ray_cast(Vec3::new(1.0, 5.0, 2.0), -Vec3::Y, 10.0).expect("hit");
    assert!((h.point.y - 1.5).abs() < 1e-5);
}

#[test]
fn a_props_placement_turns_and_scales_its_parts() {
    let w = plane(10.0, 0.0);
    let base = w.clusters.len() as u32;
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let mut pl = at(Vec3::new(0.0, 0.5, 0.0), 1.0, 1.0);
    pl.rotation = Quat::from_xyzw(0.0, h, 0.0, h).to_array();
    w.set_placed(Some(layer(&[prop(3, cube(30, 0), pl)])));
    let mut out = Vec::new();
    w.overlap_sphere(Vec3::new(0.0, 1.2, 0.0), 0.3, &mut out);
    assert!(!out.is_empty() && out.iter().all(|c| c.cluster >= base), "{out:?}");
    assert!(out.iter().any(|c| (c.depth - 0.1).abs() < 1e-4));
}

#[test]
fn a_cluster_the_world_cannot_hold_is_left_out() {
    let mut bad = (*cube(10, 0)).clone();
    bad.clusters[0].triangles[0] = [0, 1, 200];
    let good = cube(10, 0);
    let (l, left_out) = PlacedLayer::build(&[
        prop(1, Arc::new(bad), at(Vec3::ZERO, 1.0, 1.0)),
        prop(2, good.clone(), at(Vec3::new(f32::NAN, 0.0, 0.0), 1.0, 1.0)),
        prop(3, good, at(Vec3::ZERO, 1.0, 1.0)),
    ]);
    assert_eq!(left_out, 2);
    assert_eq!(l.keys, [1, 2, 3]);
    assert_eq!(l.world.entities.len(), 3);
    assert!(l.world.cluster_entity.iter().all(|&e| e == 3), "only the third prop's cluster is in");
}
