use serde_json::json;

use super::super::scene::read_scene;
use super::super::validate::validate_glb;
use super::super::write_scene::{SceneMesh, SceneNode, ScenePart, WriteScene, glb};
use super::super::{Limits, Mesh, decode_file};

fn quad() -> Mesh {
    Mesh {
        name: "quad".into(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 4]),
        indices: vec![0, 2, 1, 0, 3, 2],
        ..Mesh::default()
    }
}

const WEIGHTS_A: [[f32; 4]; 4] = [[0.25, 0.0, 0.0, 0.0], [0.5, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0; 4]];
const WEIGHTS_B: [[f32; 4]; 4] = [[0.0, 0.5, 0.0, 1.0]; 4];

fn scene<'a>(terrain: &'a Mesh, prop: &'a Mesh) -> WriteScene<'a> {
    let custom = vec![("_AVA_TERRAIN_A", &WEIGHTS_A[..]), ("_AVA_TERRAIN_B", &WEIGHTS_B[..])];
    let meshes = vec![
        SceneMesh { name: "ground".into(), parts: vec![ScenePart { mesh: terrain, material: Some(0), custom }] },
        SceneMesh { name: "rock".into(), parts: vec![ScenePart { mesh: prop, material: Some(1), custom: Vec::new() }] },
    ];
    let mut nodes = vec![SceneNode::named("terrain"), SceneNode::named("objects")];
    nodes[0].mesh = Some(0);
    nodes[0].extras = Some(json!({"ssx_terrain": "t_terrain000_mesh_subd.subd"}));
    for (k, x) in [10.0f32, -20.0].into_iter().enumerate() {
        let mut n = SceneNode::named(format!("rock#0000abcd-{k}"));
        n.translation = [x, 5.0, 0.0];
        n.rotation = [0.0, std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2];
        n.scale = [2.0, 2.0, 2.0];
        n.mesh = Some(1);
        n.extras = Some(json!({"ssx_object": "ssx:object/rock", "ssx_placement": k}));
        nodes.push(n);
    }
    nodes[1].children = vec![2, 3];
    WriteScene { meshes, nodes, roots: vec![0, 1], materials: vec!["ground_mat".into(), "rock_mat".into()] }
}

#[test]
fn a_scene_is_valid_gltf_and_reads_back_placed() {
    let (terrain, prop) = (quad(), quad());
    let bytes = glb(&scene(&terrain, &prop)).expect("written");
    assert_eq!(bytes, glb(&scene(&terrain, &prop)).unwrap(), "the same scene gives the same bytes");
    let v = validate_glb(&bytes);
    assert!(v.is_valid(), "{:?}", v.problems);
    assert_eq!((v.counts.primitives, v.counts.vertices, v.counts.triangles), (2, 8, 4), "the prop's mesh once");
    let m = decode_file("t.glb", &bytes, &(), &Limits::default()).expect("read");
    let parts = &m.lods[0].parts;
    assert_eq!((parts.len(), m.triangle_count()), (3, 6));
    let names: Vec<Option<&str>> = m.materials.iter().map(|x| x.name.as_deref()).collect();
    assert_eq!(names, [Some("ground_mat"), Some("rock_mat")]);
    assert!(m.notes.iter().any(|n| n.contains("AVA_TERRAIN_A")), "{:?}", m.notes);
    let placed = &parts[2].mesh.positions;
    assert!(placed.iter().any(|p| (p[0] + 20.0).abs() < 1e-5 && (p[2] + 2.0).abs() < 1e-5), "{placed:?}");
    let s = read_scene("t.glb", &bytes, &(), &Limits::default(), 4096).expect("scene");
    assert_eq!(s.path(3), "objects/rock#0000abcd-1");
    assert!(s.nodes[0].extras.as_deref().is_some_and(|e| e.contains("t_terrain000")));
    let w = s.nodes[0].mesh.as_ref().and_then(|m| m.primitives[0].terrain.clone()).expect("weights");
    assert_eq!(w[1], [0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 1.0]);
}

#[test]
fn what_gltf_cannot_hold_is_refused() {
    let (terrain, prop) = (quad(), quad());
    let refused = |f: &dyn Fn(&mut WriteScene<'_>), want: &str| {
        let mut s = scene(&terrain, &prop);
        f(&mut s);
        let e = glb(&s).expect_err(want);
        assert!(e.contains(want), "{e:?} does not name {want:?}");
    };
    refused(&|s| s.nodes[2].rotation = [0.0, 0.0, 0.0, 2.0], "not unit");
    refused(&|s| s.nodes[2].translation[1] = f32::NAN, "not finite");
    refused(&|s| s.nodes[0].children = vec![2], "a child out of range, its own or another's");
    refused(&|s| s.nodes[2].children = vec![1], "root 1: out of range, a child or named twice");
    refused(&|s| s.nodes[3].children = vec![3], "a child out of range, its own or another's");
    refused(&|s| s.roots = vec![0], "below no root");
    refused(&|s| s.roots = vec![0, 1, 2], "a child or named twice");
    refused(&|s| s.nodes[2].mesh = Some(9), "a mesh past the meshes");
    refused(&|s| s.meshes[1].parts[0].material = Some(2), "a material slot past");
    refused(&|s| s.meshes[0].parts[0].custom[0].0 = "AVA", "with a `_` name");
    refused(&|s| s.meshes[0].parts[0].custom[1].0 = "_AVA_TERRAIN_A", "with a `_` name");
    refused(&|s| s.meshes[0].parts[0].custom[0].1 = &WEIGHTS_A[..3], "not one per vertex");
    refused(&|s| s.meshes[1].parts.clear(), "no primitive");
    let mut broken = quad();
    broken.indices.push(4);
    broken.indices.extend([0, 1]);
    let mut s = scene(&terrain, &broken);
    s.meshes[1].parts[0].mesh = &broken;
    assert!(glb(&s).expect_err("an index past").contains("an index past its vertices"));
}

#[test]
fn a_scene_without_meshes_has_no_buffer() {
    let s = WriteScene {
        meshes: Vec::new(),
        nodes: vec![SceneNode::named("start")],
        roots: vec![0],
        materials: Vec::new(),
    };
    let bytes = glb(&s).expect("written");
    assert!(validate_glb(&bytes).is_valid());
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("buffers") && text.contains("\"start\""));
}

#[test]
fn a_scene_splits_at_its_roots_each_node_in_one_file() {
    let (terrain, prop) = (quad(), quad());
    let whole = scene(&terrain, &prop);
    let ground = whole.subset(&[0]).expect("the terrain");
    let objects = whole.subset(&[1]).expect("the objects");
    assert_eq!((ground.nodes.len(), ground.meshes.len(), ground.roots.clone()), (1, 1, vec![0]));
    assert_eq!(
        (ground.materials.clone(), ground.meshes[0].parts[0].material),
        (vec!["ground_mat".to_string()], Some(0))
    );
    assert_eq!(
        (objects.nodes.len(), objects.nodes[0].children.clone(), objects.roots.clone()),
        (3, vec![1, 2], vec![0])
    );
    assert_eq!((objects.nodes[1].mesh, objects.meshes[0].parts[0].material), (Some(0), Some(0)));
    assert_eq!(objects.materials, vec!["rock_mat".to_string()]);
    for (part, triangles) in [(&ground, 2), (&objects, 4)] {
        let bytes = glb(part).expect("written");
        assert!(validate_glb(&bytes).is_valid());
        let m = decode_file("t.glb", &bytes, &(), &Limits::default()).expect("read");
        assert_eq!(m.triangle_count(), triangles);
    }
    let both = whole.subset(&[1, 0]).expect("both");
    assert_eq!((both.nodes.len(), both.roots.clone()), (4, vec![0, 1]), "the scene's order, whatever the order asked");
    assert!(whole.subset(&[2]).is_err(), "a child is no root");
}

#[test]
fn vertex_and_index_views_name_their_target() {
    let (terrain, prop) = (quad(), quad());
    let bytes = glb(&scene(&terrain, &prop)).expect("written");
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).expect("the JSON chunk");
    let target = |accessor: &serde_json::Value| {
        let view = &doc["accessors"][accessor.as_u64().unwrap() as usize]["bufferView"];
        doc["bufferViews"][view.as_u64().unwrap() as usize]["target"].as_u64()
    };
    let mut seen = 0;
    for p in doc["meshes"].as_array().unwrap().iter().flat_map(|m| m["primitives"].as_array().unwrap()) {
        for (name, a) in p["attributes"].as_object().unwrap() {
            assert_eq!(target(a), Some(34962), "{name}");
            seen += 1;
        }
        assert_eq!(target(&p["indices"]), Some(34963));
    }
    assert_eq!(seen, 4 + 2, "the ground's four attributes, the rock's two");
}
