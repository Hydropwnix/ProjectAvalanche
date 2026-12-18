use serde_json::{Value, json};
use ssx_core::text::quoted;

use super::Mesh;
use super::assemble_glb;
use super::write::{Bin, View};

const ROTATION_TOLERANCE: f64 = super::validate::UNIT_TOLERANCE;

pub struct ScenePart<'a> {
    pub mesh: &'a Mesh,
    pub material: Option<usize>,
    pub custom: Vec<(&'a str, &'a [[f32; 4]])>,
}

pub struct SceneMesh<'a> {
    pub name: String,
    pub parts: Vec<ScenePart<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneNode {
    pub name: String,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub mesh: Option<usize>,
    pub children: Vec<usize>,
    pub extras: Option<Value>,
}

impl SceneNode {
    pub fn named(name: impl Into<String>) -> SceneNode {
        SceneNode {
            name: name.into(),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            mesh: None,
            children: Vec::new(),
            extras: None,
        }
    }
}

pub struct WriteScene<'a> {
    pub meshes: Vec<SceneMesh<'a>>,
    pub nodes: Vec<SceneNode>,
    pub roots: Vec<usize>,
    pub materials: Vec<String>,
}

fn check(scene: &WriteScene<'_>) -> Result<(), String> {
    for m in &scene.meshes {
        if m.parts.is_empty() {
            return Err(format!("mesh {}: no primitive", quoted(&m.name)));
        }
        for p in &m.parts {
            let mesh = p.mesh;
            if mesh.indices.len() < 3 || mesh.positions.is_empty() {
                return Err(format!("mesh {}: a primitive without a triangle", quoted(&m.name)));
            }
            if mesh.positions.iter().flatten().any(|v| !v.is_finite()) {
                return Err(format!("mesh {}: a position that is not a finite number", quoted(&m.name)));
            }
            if mesh.indices.iter().any(|&i| i as usize >= mesh.positions.len()) {
                return Err(format!("mesh {}: an index past its vertices", quoted(&m.name)));
            }
            if p.material.is_some_and(|k| k >= scene.materials.len()) {
                return Err(format!("mesh {}: a material slot past the materials", quoted(&m.name)));
            }
            for (k, (name, values)) in p.custom.iter().enumerate() {
                let bad_name = !name.starts_with('_') || name.len() < 2 || p.custom[..k].iter().any(|(n, _)| n == name);
                if bad_name || values.len() != mesh.positions.len() {
                    return Err(format!(
                        "mesh {}: attribute {} not one per vertex with a `_` name",
                        quoted(&m.name),
                        quoted(name)
                    ));
                }
                if values.iter().flatten().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "mesh {}: attribute {}: a value that is not finite",
                        quoted(&m.name),
                        quoted(name)
                    ));
                }
            }
        }
    }
    let mut parent: Vec<Option<usize>> = vec![None; scene.nodes.len()];
    for (i, n) in scene.nodes.iter().enumerate() {
        let finite = n.translation.iter().chain(&n.rotation).chain(&n.scale).all(|v| v.is_finite());
        if !finite {
            return Err(format!("node {}: a value that is not finite", quoted(&n.name)));
        }
        let length = n.rotation.iter().map(|&c| f64::from(c) * f64::from(c)).sum::<f64>().sqrt();
        if (length - 1.0).abs() > ROTATION_TOLERANCE {
            return Err(format!("node {}: a rotation of length {length}, not unit", quoted(&n.name)));
        }
        if n.mesh.is_some_and(|m| m >= scene.meshes.len()) {
            return Err(format!("node {}: a mesh past the meshes", quoted(&n.name)));
        }
        for &c in &n.children {
            match parent.get_mut(c) {
                Some(p @ None) if c != i => *p = Some(i),
                _ => return Err(format!("node {}: a child out of range, its own or another's", quoted(&n.name))),
            }
        }
    }
    let mut seen = vec![false; scene.nodes.len()];
    let mut stack: Vec<usize> = Vec::new();
    for &r in &scene.roots {
        if r >= scene.nodes.len() || parent[r].is_some() || seen[r] {
            return Err(format!("root {r}: out of range, a child or named twice"));
        }
        stack.push(r);
        while let Some(i) = stack.pop() {
            seen[i] = true;
            stack.extend(&scene.nodes[i].children);
        }
    }
    if let Some(i) = seen.iter().position(|s| !s) {
        return Err(format!("node {}: below no root", quoted(&scene.nodes[i].name)));
    }
    Ok(())
}

impl<'a> WriteScene<'a> {
    pub fn subset(&self, roots: &[usize]) -> Result<WriteScene<'a>, String> {
        check(self)?;
        if let Some(r) = roots.iter().find(|r| !self.roots.contains(r)) {
            return Err(format!("node {r} is not a root of the scene"));
        }
        let mut kept = vec![false; self.nodes.len()];
        let mut stack: Vec<usize> = roots.to_vec();
        while let Some(i) = stack.pop() {
            kept[i] = true;
            stack.extend(&self.nodes[i].children);
        }
        let renumber = |keep: &[bool]| {
            let mut to = vec![None; keep.len()];
            for (next, (i, _)) in keep.iter().enumerate().filter(|(_, k)| **k).enumerate() {
                to[i] = Some(next);
            }
            to
        };
        let node_to = renumber(&kept);
        let mut mesh_used = vec![false; self.meshes.len()];
        for (n, _) in self.nodes.iter().zip(&kept).filter(|(_, k)| **k) {
            if let Some(m) = n.mesh {
                mesh_used[m] = true;
            }
        }
        let mesh_to = renumber(&mesh_used);
        let mut material_used = vec![false; self.materials.len()];
        for (m, _) in self.meshes.iter().zip(&mesh_used).filter(|(_, u)| **u) {
            for k in m.parts.iter().filter_map(|p| p.material) {
                material_used[k] = true;
            }
        }
        let material_to = renumber(&material_used);
        let meshes = self
            .meshes
            .iter()
            .zip(&mesh_used)
            .filter(|(_, u)| **u)
            .map(|(m, _)| SceneMesh {
                name: m.name.clone(),
                parts: m
                    .parts
                    .iter()
                    .map(|p| ScenePart {
                        mesh: p.mesh,
                        material: p.material.and_then(|k| material_to[k]),
                        custom: p.custom.clone(),
                    })
                    .collect(),
            })
            .collect();
        let nodes = self
            .nodes
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .map(|(n, _)| SceneNode {
                mesh: n.mesh.and_then(|m| mesh_to[m]),
                children: n.children.iter().filter_map(|&c| node_to[c]).collect(),
                ..n.clone()
            })
            .collect();
        let materials = self.materials.iter().zip(&material_used).filter(|(_, u)| **u).map(|(m, _)| m.clone());
        Ok(WriteScene {
            meshes,
            nodes,
            roots: self.roots.iter().filter(|r| roots.contains(r)).filter_map(|&r| node_to[r]).collect(),
            materials: materials.collect(),
        })
    }
}

pub fn glb(scene: &WriteScene<'_>) -> Result<Vec<u8>, String> {
    check(scene)?;
    let mut bin = Bin::default();
    let mut meshes = Vec::with_capacity(scene.meshes.len());
    for m in &scene.meshes {
        let mut primitives = Vec::with_capacity(m.parts.len());
        for p in &m.parts {
            let mut prim = bin.primitive(p.mesh, p.material);
            for (name, values) in &p.custom {
                let a = bin.floats(values.iter().flatten().copied(), values.len(), "VEC4", View::Vertices, json!({}));
                prim["attributes"][*name] = json!(a);
            }
            primitives.push(prim);
        }
        meshes.push(json!({"name": m.name, "primitives": primitives}));
    }
    let nodes: Vec<Value> = scene
        .nodes
        .iter()
        .map(|n| {
            let mut v = json!({"name": n.name});
            if n.translation != [0.0; 3] {
                v["translation"] = json!(n.translation);
            }
            if n.rotation != [0.0, 0.0, 0.0, 1.0] {
                v["rotation"] = json!(n.rotation);
            }
            if n.scale != [1.0; 3] {
                v["scale"] = json!(n.scale);
            }
            if let Some(m) = n.mesh {
                v["mesh"] = json!(m);
            }
            if !n.children.is_empty() {
                v["children"] = json!(n.children);
            }
            if let Some(e) = &n.extras {
                v["extras"] = e.clone();
            }
            v
        })
        .collect();
    let mut root = json!({
        "asset": {"version": "2.0", "generator": "Project Avalanche content export"},
        "scene": 0,
        "scenes": [{"nodes": scene.roots}],
        "nodes": nodes,
    });
    if !meshes.is_empty() {
        root["meshes"] = json!(meshes);
        root["accessors"] = json!(bin.accessors);
        root["bufferViews"] = json!(bin.views);
        root["buffers"] = json!([{"byteLength": bin.data.len()}]);
    }
    if !scene.materials.is_empty() {
        root["materials"] = json!(scene.materials.iter().map(|n| json!({"name": n})).collect::<Vec<_>>());
    }
    let text = serde_json::to_vec(&root).map_err(|e| format!("writing the glTF JSON: {e}"))?;
    let data = (!scene.meshes.is_empty()).then_some(bin.data.as_slice());
    Ok(assemble_glb(&text, data))
}
