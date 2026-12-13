use serde_json::{Value, json};

use super::collision::SURFACES;
use super::{Collision, Mesh, assemble_glb, unit_frame};

pub struct WriteModel<'a> {
    pub name: &'a str,
    pub lods: Vec<Vec<(&'a Mesh, Option<usize>)>>,
    pub materials: Vec<String>,
    pub collision: Option<&'a Collision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Vertices,
    Indices,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Component {
    F32,
    U32,
    U16,
    U8Unit,
}

impl Component {
    fn code(self) -> u32 {
        match self {
            Component::F32 => 5126,
            Component::U32 => 5125,
            Component::U16 => 5123,
            Component::U8Unit => 5121,
        }
    }
}

#[derive(Default)]
pub(crate) struct Bin {
    pub(crate) data: Vec<u8>,
    pub(crate) views: Vec<Value>,
    pub(crate) accessors: Vec<Value>,
}

impl Bin {
    pub(crate) fn push(
        &mut self,
        bytes: &[u8],
        count: usize,
        kind: &str,
        component: Component,
        view: View,
        extra: Value,
    ) -> usize {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let mut v = json!({"buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len()});
        match view {
            View::Vertices => v["target"] = json!(34962),
            View::Indices => v["target"] = json!(34963),
            View::Other => {}
        }
        self.views.push(v);
        self.data.extend_from_slice(bytes);
        let mut a = json!({
            "bufferView": self.views.len() - 1, "count": count, "type": kind, "componentType": component.code(),
        });
        if component == Component::U8Unit {
            a["normalized"] = json!(true);
        }
        if let (Value::Object(a), Value::Object(e)) = (&mut a, extra) {
            a.extend(e);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    pub(crate) fn floats(
        &mut self,
        values: impl Iterator<Item = f32>,
        count: usize,
        kind: &str,
        view: View,
        extra: Value,
    ) -> usize {
        let bytes: Vec<u8> = values.flat_map(f32::to_le_bytes).collect();
        self.push(&bytes, count, kind, Component::F32, view, extra)
    }

    pub(super) fn primitive(&mut self, mesh: &Mesh, material: Option<usize>) -> Value {
        let n = mesh.positions.len();
        let (lo, hi) = mesh.position_bounds().unwrap_or(([0.0; 3], [0.0; 3]));
        let mut attributes = serde_json::Map::new();
        let positions = mesh.positions.iter().flatten().copied();
        let pos = self.floats(positions, n, "VEC3", View::Vertices, json!({"min": lo, "max": hi}));
        attributes.insert("POSITION".into(), json!(pos));
        let normals = mesh.normals.as_ref().map(|v| unit_frame::unit_normals(mesh, v).0);
        if let Some(v) = &normals {
            let a = self.floats(v.iter().flatten().copied(), n, "VEC3", View::Vertices, json!({}));
            attributes.insert("NORMAL".into(), json!(a));
        }
        if let Some(t) = &mesh.tangents {
            let up = vec![[0.0, 0.0, 1.0]; n];
            let (t, _) = unit_frame::unit_tangents(mesh, t, normals.as_deref().unwrap_or(&up));
            let signs = mesh.tangent_signs.as_deref();
            let sign = |i: usize| match signs.and_then(|s| s.get(i)) {
                Some(s) if *s < 0.0 => -1.0,
                _ => 1.0,
            };
            let values = t.iter().enumerate().flat_map(|(i, t)| [t[0], t[1], t[2], sign(i)]);
            attributes.insert("TANGENT".into(), json!(self.floats(values, n, "VEC4", View::Vertices, json!({}))));
        }
        for (name, uv) in [("TEXCOORD_0", &mesh.uv0), ("TEXCOORD_1", &mesh.uv1)] {
            if let Some(uv) = uv {
                let a = self.floats(uv.iter().flatten().copied(), n, "VEC2", View::Vertices, json!({}));
                attributes.insert(name.into(), json!(a));
            }
        }
        if let Some(c) = &mesh.colours {
            let bytes: Vec<u8> = c.iter().flat_map(|b| [b[3], b[2], b[1], b[0]]).collect();
            let a = self.push(&bytes, n, "VEC4", Component::U8Unit, View::Vertices, json!({}));
            attributes.insert("COLOR_0".into(), json!(a));
        }
        let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let idx = self.push(&indices, mesh.indices.len(), "SCALAR", Component::U32, View::Indices, json!({}));
        let mut p = json!({"attributes": attributes, "indices": idx, "mode": 4});
        if let Some(m) = material {
            p["material"] = json!(m);
        }
        p
    }
}

pub fn glb(model: &WriteModel<'_>) -> Result<Vec<u8>, String> {
    if model.lods.is_empty() {
        return Err(format!("{}: no mesh to write", model.name));
    }
    if let Some(k) = model.lods.iter().position(Vec::is_empty) {
        return Err(format!("{}: LOD {k} has no mesh", model.name));
    }
    let meshes_of = model.lods.iter().flatten().map(|(m, _)| *m);
    for m in meshes_of {
        let finite = m.positions.iter().flatten().all(|v| v.is_finite());
        if !finite {
            return Err(format!("{}: a position that is not a finite number", m.name));
        }
        if m.indices.len() < 3 || m.positions.is_empty() {
            return Err(format!("{}: a mesh without a triangle", m.name));
        }
    }
    let mut bin = Bin::default();
    let (mut nodes, mut meshes, mut roots) = (Vec::new(), Vec::new(), Vec::new());
    for (k, parts) in model.lods.iter().enumerate() {
        let primitives: Vec<Value> = parts.iter().map(|(m, mat)| bin.primitive(m, *mat)).collect();
        meshes.push(json!({"name": format!("lod{k}"), "primitives": primitives}));
        let name = if k == 0 { model.name.to_string() } else { format!("{}_lod{k}", model.name) };
        roots.push(nodes.len());
        nodes.push(json!({"name": name, "mesh": meshes.len() - 1}));
    }
    if let Some(c) = model.collision {
        let mut sets: Vec<((u32, u32), Mesh)> = Vec::new();
        for cluster in &c.clusters {
            let key = (cluster.surface_id, cluster.group);
            let at = match sets.iter().position(|(k, _)| *k == key) {
                Some(i) => i,
                None => {
                    sets.push((key, Mesh::default()));
                    sets.len() - 1
                }
            };
            let mesh = &mut sets[at].1;
            let base = mesh.positions.len() as u32;
            mesh.positions.extend(&cluster.vertices);
            mesh.indices.extend(cluster.triangles.iter().flat_map(|t| t.map(|i| base + u32::from(i))));
        }
        let mut children = Vec::new();
        for ((surface, group), mesh) in sets.iter().filter(|(_, m)| !m.indices.is_empty()) {
            let name = SURFACES.iter().find(|(_, id)| id == surface).map_or("powder", |(n, _)| n);
            let primitive = bin.primitive(mesh, None);
            meshes.push(json!({"name": format!("collision_{name}_{group}"), "primitives": [primitive]}));
            let mut extras = json!({"ava_surface": name});
            if *group != 0 {
                extras["ava_group"] = json!(group);
            }
            children.push(nodes.len());
            nodes
                .push(json!({"name": format!("collision_{name}_{group}"), "mesh": meshes.len() - 1, "extras": extras}));
        }
        if !children.is_empty() {
            roots.push(nodes.len());
            nodes.push(json!({"name": "collision", "children": children}));
        }
    }
    let materials: Vec<Value> = model.materials.iter().map(|n| json!({"name": n})).collect();
    let mut root = json!({
        "asset": {"version": "2.0", "generator": "Project Avalanche content export"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": meshes,
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });
    if !materials.is_empty() {
        root["materials"] = json!(materials);
    }
    let text = serde_json::to_vec(&root).map_err(|e| format!("writing the glTF JSON: {e}"))?;
    Ok(assemble_glb(&text, Some(&bin.data)))
}
