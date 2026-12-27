use std::collections::BTreeMap;
use std::path::Path;

use glam::{Quat, Vec3};
use ssx_assets::content::models::DiscModels;
use ssx_assets::track_lighting::Drop;
use ssx_assets::track_objects::GameObject;
use ssx_assets::vault_db::Material;
use ssx_content::ContentId;
use ssx_content::model::validate::validate_glb;
use ssx_content::model::{Limits, Mesh};
use ssx_rules::placement::Placement;
use ssx_rules::triggers::{TriggerScope, TriggerVolume, VolumeShape};

use super::gather::{DropPlaces, Gathered, Instance, Spatial};
use super::summary::ObjectsSummary;
use super::terrain::{Chunk, DrawnFile, GroupMeshes};
use super::{CLASS_GAMEOBJECT, Ids, listing, scene};

const FILE: &str = "t_terrain000_mesh_subd.subd";

fn at(position: [f32; 3], rotation: [f32; 4]) -> Placement {
    Placement { scale: [1.0; 3], rotation, position, unk: [1.0, 1.0, 1.0, 0.0, 0.0, 0.0] }
}

fn material(name: &str, key: u32) -> Material {
    Material {
        name: name.into(),
        key,
        effect: Some("terrain_default.fx".into()),
        technique: None,
        textures: BTreeMap::new(),
        floats: BTreeMap::new(),
        vectors: BTreeMap::new(),
    }
}

fn track() -> (Gathered, Vec<DrawnFile>) {
    let quad = Mesh {
        name: "t#group0".into(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 4]),
        indices: vec![0, 2, 1, 0, 3, 2],
        ..Mesh::default()
    };
    let chunk = Chunk { mesh: quad, weights: [vec![[0.0; 4]; 4], vec![[0.0, 1.0, 0.0, 1.0]; 4]] };
    let groups = BTreeMap::from([
        (0, GroupMeshes { meshes: 1, chunks: vec![chunk] }),
        (12, GroupMeshes { meshes: 1, chunks: Vec::new() }),
    ]);
    let file = DrawnFile {
        file: FILE.into(),
        stem: "t_terrain000_mesh_subd".into(),
        material: Some(material("snow_mat", 5)),
        groups,
    };
    let volume = |name: &str, shape, scope| TriggerVolume {
        name: name.into(),
        type_text: "gameflow".into(),
        groups: 64,
        interacts: 1,
        shape,
        centre: Vec3::new(0.0, -50.0, 100.0),
        rotation: Quat::IDENTITY,
        object: 9,
        instance: 0xdef,
        placement: 0,
        scope,
    };
    let drop = DropPlaces {
        drop: Drop { key: 0x11, lighting_key: None, selectable: true, ..default_drop() },
        terrain_files: vec![FILE.to_ascii_uppercase()],
        starts: vec![at([0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]), at([2.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0])],
        at_origin: false,
        end: Some([0.0, -50.0, 100.0]),
        own_instances: 1,
    };
    let g = Gathered {
        instances: vec![Instance {
            key: 0xabc,
            object: 0,
            placements: vec![at([5.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]), at([6.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.001])],
            drops: vec![0x11],
        }],
        unreached: vec![0x99],
        empty: Vec::new(),
        outside: Vec::new(),
        objects: vec![GameObject { name: "flag_gameobject".into(), key: 7, ..GameObject::default() }],
        drops: vec![drop],
        volumes: vec![
            volume("end", VolumeShape::Box { half_extents: Vec3::new(10.0, 5.0, 1.0) }, TriggerScope::Track),
            volume("death", VolumeShape::Sphere { radius: 3.0 }, TriggerScope::Drop(0x11)),
        ],
        spatial: vec![Spatial { key: 1, path: "t\\t_track_splinegeom.spdt".into(), subtype: None }],
        midground: None,
        proxy: None,
    };
    (g, vec![file])
}

fn default_drop() -> Drop {
    Drop {
        key: 0,
        text_id: None,
        peak: None,
        postfx: None,
        selectable: false,
        lighting: Default::default(),
        lighting_key: None,
    }
}

fn ids() -> Ids {
    let id: ContentId = "ssx:object/flag".parse().expect("an id");
    Ids(BTreeMap::from([((CLASS_GAMEOBJECT, 7), id)]))
}

fn no_models() -> DiscModels {
    DiscModels::index_archive(Path::new("no-archive-here")).expect("an empty index")
}

#[test]
fn a_track_is_valid_gltf_and_its_listing_names_every_part() {
    let (g, terrain) = track();
    let (ids, limits) = (ids(), Limits::default());
    let built = scene::build("test", &g, &terrain, &no_models(), &ids, &limits).expect("built");
    let [ground, objects] = &built.files[..] else { panic!("two files") };
    assert_eq!((ground.file.as_str(), objects.file.as_str()), ("test.glb", "test.objects.glb"));
    for f in &built.files {
        let v = validate_glb(&f.glb);
        assert!(v.is_valid(), "{}: {:?}", f.file, v.problems);
    }
    assert_eq!((ground.nodes, ground.meshes, ground.primitives, ground.materials), (4 + 3 + 5, 1, 1, 1));
    assert_eq!((ground.placed_vertices, ground.placed_triangles), (4, 2));
    assert_eq!((objects.nodes, objects.meshes, objects.materials, objects.placed_triangles), (3, 0, 0, 0));
    assert!((objects.max_rotation_error - 1e-3).abs() < 1e-6, "{}", objects.max_rotation_error);
    assert!(ground.max_rotation_error < 1e-6, "{}", ground.max_rotation_error);
    let checked = scene::check(&built, &limits).expect("read back");
    assert_eq!((checked[0].reader, checked[0].nodes), ("model", 12));
    assert_eq!((checked[0].parts, checked[0].vertices, checked[0].triangles), (1, 4, 2));
    assert_eq!((checked[1].reader, checked[1].nodes, checked[1].parts), ("scene", 3, 0));
    let id: ContentId = "ssx:track/test".parse().expect("an id");
    let summary = ObjectsSummary::default();
    let input = listing::Input {
        id: &id,
        track: "test",
        folder: "data0/data/xenon/gameexplorer/test",
        g: &g,
        terrain: &terrain,
        snow_depths: [0.1; 6],
        built: &built,
        checked: &checked,
        ids: &ids,
        events: &[],
        summary: &summary,
        object_lines: vec!["flag_gameobject lods 0 thresholds [] controller false pob None".into()],
        limits: &limits,
    };
    let text = listing::toml(&input).expect("listed");
    assert!(text.starts_with("# ssx:track/test as the disc and the installed DLC define it"), "{text}");
    let t: toml::Table = toml::from_str(&text).expect("the listing parses");
    let get = |path: &str| -> toml::Value {
        let mut v = toml::Value::Table(t.clone());
        for k in path.split('.') {
            v = match k.parse::<usize>() {
                Ok(i) => v.as_array().and_then(|a| a.get(i)).cloned(),
                Err(_) => v.get(k).cloned(),
            }
            .unwrap_or_else(|| panic!("{path}: no {k} in {text}"));
        }
        v
    };
    assert_eq!(get("format").as_integer(), Some(i64::from(listing::FORMAT)));
    assert_eq!(get("folder").as_str(), Some("data0/data/xenon/gameexplorer/test"));
    assert_eq!((get("glb").as_str(), get("objects_glb").as_str()), (Some("test.glb"), Some("test.objects.glb")));
    assert_eq!((get("terrain.refinement").as_integer(), get("terrain.lod").as_integer()), (Some(2), Some(0)));
    assert_eq!(get("terrain.file.0.groups").to_string(), r#"{ 0 = 1, 12 = 1 }"#);
    assert_eq!(get("terrain.file.0.drops.0").as_str(), Some("0x00000011"), "the Meshes list names it, any case");
    assert_eq!(get("terrain.file.0.material").as_str(), Some("snow_mat"));
    assert_eq!(get("drop.0.start_slots").as_integer(), Some(2));
    assert_eq!(get("drop.0.finish").to_string(), r#"["end#00000def-0"]"#);
    assert_eq!(get("object.0.id").as_str(), Some("ssx:object/flag"));
    assert_eq!((get("object.0.placements").as_integer(), get("object.0.lod0").to_string()), (Some(2), "[]".into()));
    assert_eq!(get("volume.1.scope").as_str(), Some("0x00000011"));
    assert_eq!(get("volume.0.size").to_string(), "[20.0, 10.0, 2.0]");
    assert_eq!((get("markers.count").as_integer(), get("splines.count").as_integer()), (Some(0), Some(0)));
    assert_eq!(get("splines.named.0").as_str(), Some("t\\t_track_splinegeom.spdt"));
    assert_eq!(get("summary.unreached_instances.0").as_str(), Some("0x00000099"));
    assert_eq!(get("summary.objects").as_array().map(Vec::len), Some(1));
    assert_eq!((get("caps.items").as_integer(), get("caps.triangles").as_integer()), (Some(4096), Some(4 << 20)));
    assert_eq!(get("written.0.nodes").as_integer(), Some(12));
    assert_eq!(get("written.0.read_triangles").as_integer(), Some(2));
    assert_eq!(get("written.1.holds").to_string(), r#"["objects"]"#);
    assert_eq!((get("written.1.read_by").as_str(), get("written.1.read_nodes").as_integer()), (Some("scene"), Some(3)));
}

#[test]
fn a_scene_past_the_caps_is_refused_before_it_is_written() {
    let (g, terrain) = track();
    let refused = |limits: Limits, want: &str| {
        let e = scene::build("test", &g, &terrain, &no_models(), &ids(), &limits).err().expect(want).to_string();
        assert!(e.contains(want) && e.contains("not written"), "{e}");
    };
    refused(Limits { max_items: 8, ..Limits::default() }, "test.glb: holds 12 nodes");
    refused(Limits { max_triangles: 1, ..Limits::default() }, "test.glb: holds 2 triangles");
    refused(Limits { max_vertices: 3, ..Limits::default() }, "test.glb: holds 4 vertices");
    let built =
        scene::build("test", &g, &terrain, &no_models(), &ids(), &Limits { max_items: 12, ..Limits::default() });
    assert_eq!(built.map(|b| b.files.len()).ok(), Some(2), "15 nodes in all, 12 and 3 a file");
}

#[test]
fn a_rotation_of_no_length_is_refused() {
    let (mut g, terrain) = track();
    g.instances[0].placements[1].rotation = [0.0; 4];
    let e = scene::build("test", &g, &terrain, &no_models(), &ids(), &Limits::default()).err().expect("refused");
    assert!(e.to_string().contains("flag#00000abc-1: rotation [0.0, 0.0, 0.0, 0.0] has no length"), "{e}");
}
