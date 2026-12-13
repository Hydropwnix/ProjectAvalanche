use std::ops::Range;

use super::mesh::Transform;
use super::scene::{Scene, SceneNode};
use super::{FileReader, Limits, Model, ModelError};
use crate::hash::ContentHash;

pub const NAME_CHARS: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub struct WalkedNode {
    pub index: usize,
    pub parent: Option<usize>,
    pub name: String,
    pub world: Transform,
    pub lod: Option<usize>,
    pub names_lod: bool,
    pub in_collision: bool,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tangents {
    File,
    Generated,
    NotGenerated,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadPrimitive {
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
    pub lod: Option<usize>,
    pub stated_vertices: u64,
    pub vertices: u64,
    pub triangles: u64,
    pub attributes: Vec<String>,
    pub file_normals: bool,
    pub tangents: Tangents,
    pub material: Option<usize>,
    pub surface: Option<String>,
    pub group: Option<u32>,
    pub degenerate: usize,
    pub clusters: Vec<usize>,
    pub cluster_runs: Vec<(Option<usize>, u64)>,
    pub(super) collision: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    pub file_bytes: u64,
    pub json_bytes: Option<u64>,
    pub json: super::json::Measured,
    pub node_depth: u64,
    pub lods: u64,
    pub nodes: Vec<WalkedNode>,
    pub primitives: Vec<ReadPrimitive>,
    pub reached_primitive: bool,
    pub primitive_vertices: u64,
    pub vertices: u64,
    pub triangles: u64,
    pub held_bytes: u64,
    pub data_uri_bytes: Option<u64>,
    pub image_side: Option<u64>,
    pub drawn_image_bytes: Option<u64>,
    pub skins: Option<u64>,
    pub skin_joints: Option<u64>,
    pub joint_nodes: Vec<usize>,
}

pub struct Inspection {
    pub trace: Trace,
    pub result: Result<Model, ModelError>,
}

pub fn inspect_file(rel: &str, bytes: &[u8], files: &dyn FileReader, limits: &Limits) -> Inspection {
    let mut trace = Trace::default();
    let result =
        super::gltf::read_traced(rel, bytes, files, limits, Some(&mut trace), |r, dir, held| r.model(dir, files, held))
            .map(|mut m| {
                m.source = Some(ContentHash::of(bytes));
                m
            });
    Inspection { trace, result }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cap {
    pub name: &'static str,
    pub value: Option<u64>,
    pub limit: u64,
}

impl Cap {
    pub fn ok(&self) -> Option<bool> {
        self.value.map(|v| v <= self.limit)
    }
}

pub fn caps(t: &Trace, limits: &Limits) -> Vec<Cap> {
    let cap = |name, value, limit: u64| Cap { name, value, limit };
    let measured = |v: u64, any: bool| any.then_some(v);
    let read_any = t.reached_primitive;
    let mut out = vec![
        cap("file_bytes", Some(t.file_bytes), limits.max_file_bytes),
        cap("json_bytes", t.json_bytes, limits.max_json_bytes),
        cap("held_bytes", t.json_bytes.map(|_| t.held_bytes), limits.max_held_bytes),
        cap("image_side", t.image_side, u64::from(limits.max_image_side)),
        cap("drawn_image_bytes", t.drawn_image_bytes, limits.max_image_decoded_bytes),
        cap("json_depth", t.json.json_depth, limits.max_json_depth as u64),
        cap("items", t.json.items, limits.max_items as u64),
        cap("primitives", t.json.primitives, limits.max_primitives as u64),
        cap("morph_targets", t.json.morph_targets, limits.max_items as u64),
        cap("primitive_morph_targets", t.json.primitive_targets, limits.max_morph_targets as u64),
        cap("attributes", t.json.attributes, limits.max_attributes as u64),
        cap("extension_values", t.json.extension_values, limits.max_extension_values as u64),
        cap("data_uri_bytes", t.data_uri_bytes, limits.max_data_uri_bytes),
        cap(
            "node_depth",
            measured(t.node_depth, !t.nodes.is_empty() || t.node_depth > 0),
            limits.max_node_depth as u64,
        ),
        cap("primitive_vertices", measured(t.primitive_vertices, read_any), limits.max_primitive_vertices),
        cap("vertices", measured(t.vertices, read_any), limits.max_vertices),
        cap("triangles", measured(t.triangles, read_any), limits.max_triangles),
        cap("lods", measured(t.lods, !t.nodes.is_empty()), limits.max_lods as u64),
    ];
    if limits.read_skins {
        out.push(cap("skins", t.skins, limits.max_skins as u64));
        out.push(cap("skin_joints", t.skin_joints, limits.max_skin_joints as u64));
    }
    out
}

pub fn node_paths(nodes: &[WalkedNode]) -> Vec<String> {
    let position: std::collections::HashMap<usize, usize> =
        nodes.iter().enumerate().map(|(k, n)| (n.index, k)).collect();
    let scene = Scene {
        nodes: nodes
            .iter()
            .map(|n| SceneNode {
                index: n.index,
                name: n.name.clone(),
                parent: n.parent.and_then(|p| position.get(&p).copied()),
                xf: n.world,
                extras: None,
                mesh: None,
                camera: None,
            })
            .collect(),
        ..Scene::default()
    };
    (0..nodes.len()).map(|k| scene.path(k)).collect()
}
