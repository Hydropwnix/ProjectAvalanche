use serde_json::Value;

use super::glb;

pub const UNIT_TOLERANCE: f64 = 1e-5;
pub const WEIGHT_TOLERANCE: f64 = 1e-5;
const MAX_PROBLEMS: usize = 32;

fn beyond(error: f64, tolerance: f64) -> bool {
    error.is_nan() || error > tolerance
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Validated {
    pub primitives: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub max_unit_error: f64,
    pub max_weight_error: f64,
    pub bad_normals: usize,
    pub bad_tangents: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Validation {
    pub counts: Validated,
    pub problems: Vec<String>,
}

impl Validation {
    pub fn is_valid(&self) -> bool {
        self.problems.is_empty()
    }
}

struct Problems(Vec<String>, usize);

impl Problems {
    fn push(&mut self, p: String) {
        if self.0.len() < MAX_PROBLEMS {
            self.0.push(p);
        } else {
            self.1 += 1;
        }
    }
}

struct Accessor {
    count: usize,
    component: u64,
    components: usize,
    normalized: bool,
    kind: String,
    start: usize,
    stride: usize,
}

fn component_size(c: u64) -> Option<usize> {
    match c {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

fn components_of(kind: &str) -> Option<usize> {
    match kind {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" | "MAT2" => Some(4),
        "MAT3" => Some(9),
        "MAT4" => Some(16),
        _ => None,
    }
}

fn index(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}

fn array<'a>(root: &'a Value, key: &str, p: &mut Problems) -> &'a [Value] {
    match root.get(key) {
        None => &[],
        Some(Value::Array(a)) if !a.is_empty() => a,
        Some(_) => {
            p.push(format!("{key}: present but not a non-empty array"));
            &[]
        }
    }
}

impl Accessor {
    fn get(&self, bin: &[u8], e: usize, c: usize) -> f64 {
        let size = component_size(self.component).unwrap_or(4);
        let at = self.start + e * self.stride + c * size;
        let b = |n: usize| bin.get(at..at + n).unwrap_or(&[0; 4][..n]);
        let raw = match self.component {
            5120 => f64::from(b(1)[0] as i8),
            5121 => f64::from(b(1)[0]),
            5122 => f64::from(i16::from_le_bytes([b(2)[0], b(2)[1]])),
            5123 => f64::from(u16::from_le_bytes([b(2)[0], b(2)[1]])),
            5125 => f64::from(u32::from_le_bytes([b(4)[0], b(4)[1], b(4)[2], b(4)[3]])),
            _ => f64::from(f32::from_le_bytes([b(4)[0], b(4)[1], b(4)[2], b(4)[3]])),
        };
        match (self.normalized, self.component) {
            (true, 5120) => (raw / 127.0).max(-1.0),
            (true, 5121) => raw / 255.0,
            (true, 5122) => (raw / 32767.0).max(-1.0),
            (true, 5123) => raw / 65535.0,
            _ => raw,
        }
    }

    fn element(&self, bin: &[u8], e: usize) -> Vec<f64> {
        (0..self.components).map(|c| self.get(bin, e, c)).collect()
    }

    fn is_float(&self) -> bool {
        self.component == 5126
    }
}

pub fn validate_glb(data: &[u8]) -> Validation {
    let mut p = Problems(Vec::new(), 0);
    let counts = check(data, &mut p).unwrap_or_default();
    if p.1 > 0 {
        p.0.push(format!("and {} more problems", p.1));
    }
    Validation { counts, problems: p.0 }
}

fn check(data: &[u8], p: &mut Problems) -> Option<Validated> {
    let g = match glb::split(data, u64::MAX) {
        Ok(g) => g,
        Err(e) => {
            p.push(e);
            return None;
        }
    };
    let root: Value = match serde_json::from_slice(g.json) {
        Ok(v) => v,
        Err(e) => {
            p.push(format!("the JSON chunk: {e}"));
            return None;
        }
    };
    if root.pointer("/asset/version").and_then(Value::as_str) != Some("2.0") {
        p.push("asset.version is not \"2.0\"".into());
    }
    for key in ["animations", "cameras", "images", "materials", "samplers", "textures"] {
        array(&root, key, p);
    }
    let bin = g.bin.unwrap_or_default();
    if g.bin.is_some_and(<[u8]>::is_empty) {
        p.push("a BIN chunk of 0 bytes".into());
    }
    let buffers = buffers(&root, g.bin.is_some(), bin.len(), p);
    let views = views(&root, &buffers, p);
    let accessors = accessors(&root, &views, bin, p);
    let mut v = Validated::default();
    let nodes = array(&root, "nodes", p);
    let meshes = meshes(&root, &accessors, bin, &mut v, p);
    let skins = skins(&root, nodes.len(), &accessors, p);
    let parts = Parts { nodes, meshes: &meshes, skins: &skins, accessors: &accessors, bin };
    nodes_and_scenes(&root, &parts, &mut v, p);
    Some(v)
}

fn buffers(root: &Value, has_bin: bool, bin_len: usize, p: &mut Problems) -> Vec<usize> {
    let list = array(root, "buffers", p);
    if has_bin && list.first().is_none_or(|b| b.get("uri").is_some()) {
        p.push("a BIN chunk that no buffer (buffers[0] without a uri) takes".into());
    }
    let mut out = Vec::new();
    for (i, b) in list.iter().enumerate() {
        let len = b.get("byteLength").and_then(index).unwrap_or(0);
        if len == 0 {
            p.push(format!("buffers[{i}]: byteLength must be at least 1"));
        }
        if b.get("uri").is_some() {
            p.push(format!("buffers[{i}]: an external buffer (not checked; the writers write none)"));
        } else if i != 0 || !has_bin {
            p.push(format!("buffers[{i}]: no uri and not the GLB's BIN chunk"));
        } else if !(len <= bin_len && bin_len <= len + 3) {
            p.push(format!("buffers[0]: byteLength {len} against a BIN chunk of {bin_len} bytes"));
        }
        out.push(len);
    }
    out
}

fn views(root: &Value, buffers: &[usize], p: &mut Problems) -> Vec<Option<(usize, usize, Option<usize>)>> {
    let mut out = Vec::new();
    for (i, v) in array(root, "bufferViews", p).iter().enumerate() {
        let buffer = v.get("buffer").and_then(index);
        let offset = v.get("byteOffset").map_or(Some(0), index);
        let len = v.get("byteLength").and_then(index).unwrap_or(0);
        let stride = v.get("byteStride").map(|s| index(s).unwrap_or(0));
        let in_bounds = match (buffer.and_then(|b| buffers.get(b)), offset) {
            (Some(&blen), Some(o)) => o.checked_add(len).is_some_and(|end| end <= blen),
            _ => false,
        };
        if len == 0 {
            p.push(format!("bufferViews[{i}]: byteLength must be at least 1"));
        }
        if !in_bounds {
            p.push(format!("bufferViews[{i}]: not inside its buffer"));
        }
        if stride.is_some_and(|s| !(4..=252).contains(&s) || s % 4 != 0) {
            p.push(format!("bufferViews[{i}]: byteStride must be 4 to 252, a multiple of 4"));
        }
        out.push((in_bounds && len > 0).then(|| (offset.unwrap_or(0), len, stride)));
    }
    out
}

fn accessors(
    root: &Value,
    views: &[Option<(usize, usize, Option<usize>)>],
    bin: &[u8],
    p: &mut Problems,
) -> Vec<Option<Accessor>> {
    let mut out = Vec::new();
    for (i, a) in array(root, "accessors", p).iter().enumerate() {
        out.push(accessor(i, a, views, bin, p));
    }
    out
}

fn accessor(
    i: usize,
    a: &Value,
    views: &[Option<(usize, usize, Option<usize>)>],
    bin: &[u8],
    p: &mut Problems,
) -> Option<Accessor> {
    let at = format!("accessors[{i}]");
    if a.get("sparse").is_some() {
        p.push(format!("{at}: sparse (not checked; the writers write none)"));
        return None;
    }
    let Some(view) = a.get("bufferView").and_then(index) else {
        p.push(format!("{at}: no bufferView (not checked; the writers always write one)"));
        return None;
    };
    let Some(&Some((view_offset, view_len, view_stride))) = views.get(view) else {
        p.push(format!("{at}: bufferView {view} is not a valid view"));
        return None;
    };
    let count = a.get("count").and_then(index).unwrap_or(0);
    let component = a.get("componentType").and_then(Value::as_u64).unwrap_or(0);
    let kind = a.get("type").and_then(Value::as_str).unwrap_or("").to_string();
    let normalized = a.get("normalized").and_then(Value::as_bool).unwrap_or(false);
    let offset = a.get("byteOffset").map_or(Some(0), index);
    let (Some(size), Some(components), Some(offset)) = (component_size(component), components_of(&kind), offset) else {
        p.push(format!("{at}: componentType {component} / type {kind:?} / byteOffset are not glTF's"));
        return None;
    };
    if count == 0 {
        p.push(format!("{at}: count must be at least 1"));
        return None;
    }
    if normalized && matches!(component, 5125 | 5126) {
        p.push(format!("{at}: normalized on a componentType that cannot be"));
    }
    let element = size * components;
    let stride = view_stride.unwrap_or(element);
    let end = stride.checked_mul(count - 1).and_then(|n| n.checked_add(offset)).and_then(|n| n.checked_add(element));
    if !end.is_some_and(|e| e <= view_len) || stride < element {
        p.push(format!("{at}: {count} elements of {element} bytes do not fit its view of {view_len} bytes"));
        return None;
    }
    if !(view_offset + offset).is_multiple_of(size) {
        p.push(format!("{at}: not aligned to its component size {size}"));
        return None;
    }
    let acc = Accessor { count, component, components, normalized, kind, start: view_offset + offset, stride };
    let (lo, hi) = (a.get("min"), a.get("max"));
    if lo.is_some() || hi.is_some() {
        let mut actual = (vec![f64::INFINITY; components], vec![f64::NEG_INFINITY; components]);
        for e in 0..count {
            for (c, x) in acc.element(bin, e).into_iter().enumerate() {
                actual.0[c] = actual.0[c].min(x);
                actual.1[c] = actual.1[c].max(x);
            }
        }
        for (name, stated, real) in [("min", lo, &actual.0), ("max", hi, &actual.1)] {
            let stated: Option<Vec<f64>> =
                stated.and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_f64).collect());
            let same = |s: f64, r: f64| if acc.is_float() { s as f32 == r as f32 } else { s == r };
            match stated {
                Some(s) if s.len() == components && s.iter().zip(real).all(|(s, r)| same(*s, *r)) => {}
                Some(s) => p.push(format!("{at}: {name} {s:?} is not its data's {real:?}")),
                None => p.push(format!("{at}: {name} is not an array of {components} numbers")),
            }
        }
    }
    Some(acc)
}

struct PrimitiveSkin {
    joints: Option<usize>,
    weights: bool,
}

fn meshes(
    root: &Value,
    accessors: &[Option<Accessor>],
    bin: &[u8],
    v: &mut Validated,
    p: &mut Problems,
) -> Vec<Vec<PrimitiveSkin>> {
    let materials = root.get("materials").and_then(Value::as_array).map_or(0, Vec::len);
    let mut out = Vec::new();
    for (m, mesh) in array(root, "meshes", p).iter().enumerate() {
        let mut prims = Vec::new();
        let list = mesh.get("primitives").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        if list.is_empty() {
            p.push(format!("meshes[{m}]: no primitives"));
        }
        for (k, prim) in list.iter().enumerate() {
            let at = format!("meshes[{m}].primitives[{k}]");
            prims.push(primitive(&at, prim, accessors, bin, materials, v, p));
        }
        out.push(prims);
    }
    out
}

fn primitive(
    at: &str,
    prim: &Value,
    accessors: &[Option<Accessor>],
    bin: &[u8],
    materials: usize,
    v: &mut Validated,
    p: &mut Problems,
) -> PrimitiveSkin {
    let mut skin = PrimitiveSkin { joints: None, weights: false };
    if prim.get("mode").and_then(Value::as_u64).unwrap_or(4) != 4 {
        p.push(format!("{at}: not a triangle list (not checked; the writers write mode 4)"));
        return skin;
    }
    if prim.get("material").is_some_and(|i| index(i).is_none_or(|i| i >= materials)) {
        p.push(format!("{at}: material is not a valid index"));
    }
    let attrs = prim.get("attributes").and_then(Value::as_object);
    let Some(attrs) = attrs.filter(|a| a.contains_key("POSITION")) else {
        p.push(format!("{at}: no POSITION attribute"));
        return skin;
    };
    let mut count = None;
    let mut weights: Vec<f64> = Vec::new();
    for (name, i) in attrs {
        let Some(a) = index(i).and_then(|i| accessors.get(i)).and_then(Option::as_ref) else {
            p.push(format!("{at}: {name} is not a valid accessor"));
            continue;
        };
        if *count.get_or_insert(a.count) != a.count {
            p.push(format!("{at}: {name} has {} elements, POSITION and the others {count:?}", a.count));
            continue;
        }
        let ok_type = match name.as_str() {
            "POSITION" | "NORMAL" => a.kind == "VEC3" && a.is_float(),
            "TANGENT" => a.kind == "VEC4" && a.is_float(),
            n if n.starts_with("TEXCOORD_") => a.kind == "VEC2" && (a.is_float() || a.normalized),
            n if n.starts_with("COLOR_") => {
                matches!(a.kind.as_str(), "VEC3" | "VEC4") && (a.is_float() || a.normalized)
            }
            n if n.starts_with("JOINTS_") => a.kind == "VEC4" && matches!(a.component, 5121 | 5123) && !a.normalized,
            n if n.starts_with("WEIGHTS_") => a.kind == "VEC4" && (a.is_float() || a.normalized),
            n => n.starts_with('_'),
        };
        if !ok_type {
            p.push(format!("{at}: {name} of type {} / componentType {} is not glTF's", a.kind, a.component));
            continue;
        }
        let unit = |x: &[f64]| (x.iter().map(|c| c * c).sum::<f64>().sqrt() - 1.0).abs();
        match name.as_str() {
            "POSITION" => v.vertices += a.count,
            "NORMAL" | "TANGENT" => {
                for e in 0..a.count {
                    let x = a.element(bin, e);
                    let error = unit(&x[..3]);
                    v.max_unit_error = v.max_unit_error.max(error);
                    let bad = if beyond(error, UNIT_TOLERANCE) {
                        Some(format!("{at}: {name}[{e}] {x:?}: xyz of length {} (not 1)", 1.0 + error))
                    } else if name == "TANGENT" && x[3] != 1.0 && x[3] != -1.0 {
                        Some(format!("{at}: TANGENT[{e}] w {} (not ±1)", x[3]))
                    } else {
                        None
                    };
                    if let Some(problem) = bad {
                        *(if name == "NORMAL" { &mut v.bad_normals } else { &mut v.bad_tangents }) += 1;
                        p.push(problem);
                    }
                }
            }
            "JOINTS_0" => skin.joints = index(i),
            n if n.starts_with("WEIGHTS_") => {
                skin.weights |= n == "WEIGHTS_0";
                weights.resize(a.count, 0.0);
                for (e, w) in weights.iter_mut().enumerate() {
                    *w += a.element(bin, e).iter().sum::<f64>();
                }
            }
            _ => {}
        }
    }
    for (e, w) in weights.iter().enumerate() {
        let error = (w - 1.0).abs();
        v.max_weight_error = v.max_weight_error.max(error);
        if beyond(error, WEIGHT_TOLERANCE) {
            p.push(format!("{at}: the weights of vertex {e} sum to {w} (not 1)"));
        }
    }
    let vertices = count.unwrap_or(0);
    match prim.get("indices") {
        None if vertices % 3 != 0 => p.push(format!("{at}: {vertices} vertices without indices: not whole triangles")),
        None => v.triangles += vertices / 3,
        Some(i) => match index(i).and_then(|i| accessors.get(i)).and_then(Option::as_ref) {
            Some(a) if a.kind == "SCALAR" && matches!(a.component, 5121 | 5123 | 5125) && !a.normalized => {
                if a.count % 3 != 0 {
                    p.push(format!("{at}: {} indices: not whole triangles", a.count));
                }
                if let Some(e) = (0..a.count).find(|&e| a.get(bin, e, 0) >= vertices as f64) {
                    p.push(format!("{at}: index {e} is {} of {vertices} vertices", a.get(bin, e, 0)));
                }
                v.triangles += a.count / 3;
            }
            _ => p.push(format!("{at}: indices is not a SCALAR accessor of unsigned bytes, shorts or ints")),
        },
    }
    v.primitives += 1;
    skin
}

fn skins(root: &Value, nodes: usize, accessors: &[Option<Accessor>], p: &mut Problems) -> Vec<Option<usize>> {
    let mut out = Vec::new();
    for (s, skin) in array(root, "skins", p).iter().enumerate() {
        let joints: Vec<Option<usize>> =
            skin.get("joints").and_then(Value::as_array).map(|j| j.iter().map(index).collect()).unwrap_or_default();
        let mut ok = !joints.is_empty();
        if !ok {
            p.push(format!("skins[{s}]: no joints"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for j in &joints {
            if !j.is_some_and(|j| j < nodes && seen.insert(j)) {
                p.push(format!("skins[{s}]: joint {j:?} is not a node, or named twice"));
                ok = false;
            }
        }
        if skin.get("skeleton").is_some_and(|k| index(k).is_none_or(|k| k >= nodes)) {
            p.push(format!("skins[{s}]: skeleton is not a node"));
        }
        if let Some(i) = skin.get("inverseBindMatrices") {
            match index(i).and_then(|i| accessors.get(i)).and_then(Option::as_ref) {
                Some(a) if a.kind == "MAT4" && a.is_float() && a.count >= joints.len() => {}
                _ => {
                    p.push(format!("skins[{s}]: inverseBindMatrices is not a float MAT4 accessor of a matrix a joint"));
                    ok = false;
                }
            }
        }
        out.push(ok.then_some(joints.len()));
    }
    out
}

struct Parts<'a> {
    nodes: &'a [Value],
    meshes: &'a [Vec<PrimitiveSkin>],
    skins: &'a [Option<usize>],
    accessors: &'a [Option<Accessor>],
    bin: &'a [u8],
}

fn nodes_and_scenes(root: &Value, x: &Parts<'_>, v: &mut Validated, p: &mut Problems) {
    let n = x.nodes.len();
    let mut parent: Vec<Option<usize>> = vec![None; n];
    for (i, node) in x.nodes.iter().enumerate() {
        let at = format!("nodes[{i}]");
        for c in node.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            match index(c).filter(|&c| c < n && c != i) {
                Some(c) if parent[c].is_none() => parent[c] = Some(i),
                _ => p.push(format!("{at}: child {c} is not a node, itself, or another node's child")),
            }
        }
        let mesh = node.get("mesh").map(|m| index(m).filter(|&m| m < x.meshes.len()));
        if mesh.is_some_and(|m| m.is_none()) {
            p.push(format!("{at}: mesh is not a valid index"));
        }
        if let Some(s) = node.get("skin") {
            match (index(s).and_then(|s| x.skins.get(s)), mesh.flatten()) {
                (Some(Some(joints)), Some(m)) => {
                    for (k, prim) in x.meshes[m].iter().enumerate() {
                        let a = prim.joints.and_then(|j| x.accessors.get(j)).and_then(Option::as_ref);
                        let (Some(a), true) = (a, prim.weights) else {
                            p.push(format!("{at}: skinned, but its mesh's primitive {k} has no JOINTS_0 / WEIGHTS_0"));
                            continue;
                        };
                        let over = (0..a.count).find(|&e| a.element(x.bin, e).iter().any(|&j| j >= *joints as f64));
                        if let Some(e) = over {
                            p.push(format!(
                                "{at}: primitive {k}: JOINTS_0[{e}] names a joint past its skin's {joints}"
                            ));
                        }
                    }
                }
                (Some(Some(_)), None) => p.push(format!("{at}: a skin without a mesh")),
                _ => p.push(format!("{at}: skin is not a valid skin")),
            }
        }
        if let Some(r) = node.get("rotation") {
            let q: Vec<f64> = r.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            let error = (q.iter().map(|c| c * c).sum::<f64>().sqrt() - 1.0).abs();
            v.max_unit_error = v.max_unit_error.max(if q.len() == 4 { error } else { 0.0 });
            if q.len() != 4 || beyond(error, UNIT_TOLERANCE) {
                p.push(format!("{at}: rotation {q:?} is not a unit quaternion"));
            }
        }
        for (key, len) in [("translation", 3), ("scale", 3), ("matrix", 16)] {
            if let Some(t) = node.get(key) {
                let ok = t.as_array().is_some_and(|a| a.len() == len && a.iter().all(|c| c.as_f64().is_some()));
                if !ok {
                    p.push(format!("{at}: {key} is not {len} numbers"));
                }
            }
        }
    }
    for i in 0..n {
        let mut at = parent[i];
        for _ in 0..=n {
            match at {
                Some(a) if a == i => {
                    p.push(format!("nodes[{i}]: its parents form a cycle"));
                    break;
                }
                Some(a) => at = parent[a],
                None => break,
            }
        }
    }
    let scenes = array(root, "scenes", p);
    for (s, scene) in scenes.iter().enumerate() {
        let roots = scene.get("nodes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        if roots.is_empty() {
            p.push(format!("scenes[{s}]: no nodes"));
        }
        for r in roots {
            if !index(r).is_some_and(|r| r < n && parent[r].is_none()) {
                p.push(format!("scenes[{s}]: {r} is not a root node"));
            }
        }
    }
    if root.get("scene").is_some_and(|i| index(i).is_none_or(|i| i >= scenes.len())) {
        p.push("scene is not a valid index".into());
    }
}
