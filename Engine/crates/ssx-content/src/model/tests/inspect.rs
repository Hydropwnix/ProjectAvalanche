use super::super::inspect::{Inspection, caps, inspect_file};
use super::*;

fn limit_of<'a>(limits: &'a mut Limits, name: &str) -> &'a mut u64 {
    match name {
        "file_bytes" => &mut limits.max_file_bytes,
        "json_bytes" => &mut limits.max_json_bytes,
        "held_bytes" => &mut limits.max_held_bytes,
        "drawn_image_bytes" => &mut limits.max_image_decoded_bytes,
        "primitive_vertices" => &mut limits.max_primitive_vertices,
        "vertices" => &mut limits.max_vertices,
        "triangles" => &mut limits.max_triangles,
        other => panic!("a cap the test has no u64 limit for: {other}"),
    }
}

fn set(limits: &mut Limits, name: &str, value: u64) {
    let n = usize::try_from(value).unwrap();
    match name {
        "image_side" => limits.max_image_side = u32::try_from(value).unwrap(),
        "primitives" => limits.max_primitives = n,
        "json_depth" => limits.max_json_depth = n,
        "morph_targets" => limits.max_items = n,
        "primitive_morph_targets" => limits.max_morph_targets = n,
        "attributes" => limits.max_attributes = n,
        "extension_values" => limits.max_extension_values = n,
        "data_uri_bytes" => limits.max_data_uri_bytes = value,
        "items" => limits.max_items = n,
        "node_depth" => limits.max_node_depth = n,
        "lods" => limits.max_lods = n,
        "skins" => limits.max_skins = n,
        "skin_joints" => limits.max_skin_joints = n,
        other => *limit_of(limits, other) = value,
    }
}

fn limit_name(cap: &str) -> &str {
    if cap == "morph_targets" { "items" } else { cap }
}

fn inspect(bytes: &[u8], files: &Counted, limits: &Limits) -> Inspection {
    let name = if bytes.starts_with(b"glTF") { "models/m.glb" } else { "models/m.gltf" };
    inspect_file(name, bytes, files, limits)
}

#[track_caller]
fn every_cap_refuses_one_below(bytes: &[u8], files: &Counted, limits: &Limits) -> Vec<&'static str> {
    let good = inspect(bytes, files, limits);
    assert!(good.result.is_ok(), "{:?}", good.result.err());
    let measured = caps(&good.trace, limits);
    assert!(measured.iter().all(|c| c.ok() != Some(false)), "{measured:#?}");
    let mut tried = Vec::new();
    for c in measured.iter().filter(|c| c.value.is_some_and(|v| v > 0)) {
        let value = c.value.unwrap();
        let mut tight = *limits;
        set(&mut tight, c.name, value - 1);
        let read = inspect(bytes, files, &tight);
        assert!(read.result.is_err(), "{} one below {value}: taken", c.name);
        let after = caps(&read.trace, &tight);
        let cap = after.iter().find(|x| x.name == c.name).unwrap();
        assert_eq!(cap.ok(), Some(false), "{}: {cap:?}, refused with {:?}", c.name, read.result.err());
        let shared = measured.iter().filter(|x| limit_name(x.name) == limit_name(c.name)).filter_map(|x| x.value);
        set(&mut tight, c.name, shared.max().unwrap_or(value));
        assert!(inspect(bytes, files, &tight).result.is_ok(), "{} at {value}", c.name);
        tried.push(c.name);
    }
    tried
}

#[test]
fn every_cap_is_the_readers_own_verdict() {
    let (mut doc, bin) = triangle_gltf();
    doc["nodes"] = json!([{"name": "root", "children": [1]}, {"name": "rock", "mesh": 0}]);
    materials_with_images(&mut doc, 1, |_| json!({"uri": "t.png"}));
    let files = Counted::new([("models/m.bin", bin), ("models/t.png", png_bytes())]);
    let text = serde_json::to_vec(&doc).unwrap();
    let mut tried = every_cap_refuses_one_below(&text, &files, &Limits::default());
    let (mut doc, bin) = triangle();
    doc["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION": 0}]);
    doc["extensionsUsed"] = json!(["EXT_unread"]);
    doc["nodes"][0]["extensions"] = json!({"EXT_unread": {"a": 1, "b": [2, 3]}});
    doc["nodes"].as_array_mut().unwrap().push(json!({"name": "rock_lod1", "mesh": 0}));
    doc["scenes"][0]["nodes"] = json!([0, 1]);
    doc["buffers"][0]["uri"] =
        json!(format!("data:application/octet-stream;base64,{}", crate::map::template::base64(&bin)));
    tried.extend(every_cap_refuses_one_below(
        &serde_json::to_vec(&doc).unwrap(),
        &Counted::new([]),
        &Limits::default(),
    ));
    let (doc, bin) = super::skins::skinned(super::skins::PAIR, super::skins::HALF);
    tried.extend(every_cap_refuses_one_below(&pack(&doc, &bin), &Counted::new([]), &Limits::skinned()));
    for limits in [Limits::default(), Limits::skinned()] {
        for c in caps(&Default::default(), &limits) {
            assert!(tried.contains(&c.name), "{} tried on no file", c.name);
        }
    }
}

#[test]
fn the_trace_leaves_the_decode_as_it_was_and_survives_a_refusal() {
    let (doc, bin) = triangle();
    let bytes = pack(&doc, &bin);
    let traced = inspect_file("models/m.glb", &bytes, &(), &Limits::default()).result.unwrap();
    let mut plain = decode_file("models/m.glb", &bytes, &(), &Limits::default()).unwrap();
    plain.source = traced.source;
    assert_eq!(format!("{traced:?}"), format!("{plain:?}"));
    let (mut doc, mut bin) = triangle();
    let at = bin.len();
    for p in [[0.0f32, 0.0, 0.0], [1.0e9, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        bin.extend(p.iter().flat_map(|v| v.to_le_bytes()));
    }
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    doc["bufferViews"].as_array_mut().unwrap().push(json!({"buffer": 0, "byteOffset": at, "byteLength": 36}));
    doc["accessors"].as_array_mut().unwrap().push(
        json!({"bufferView": 2, "count": 3, "type": "VEC3", "componentType": 5126, "min": [0, 0, 0], "max": [1.0e9, 1, 0]}),
    );
    doc["meshes"].as_array_mut().unwrap().push(json!({"primitives": [{"attributes": {"POSITION": 2}, "indices": 1}]}));
    doc["nodes"] = json!([{"name": "rock", "mesh": 0}, {"name": "far", "mesh": 1}]);
    doc["scenes"] = json!([{"nodes": [0, 1]}]);
    let read = inspect_file("models/m.glb", &pack(&doc, &bin), &(), &Limits::default());
    assert!(read.result.is_err());
    assert_eq!(read.trace.nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["rock", "far"]);
    assert_eq!((read.trace.primitives.len(), read.trace.primitives[0].triangles), (1, 1));
}
