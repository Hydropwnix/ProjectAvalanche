use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Clip, Interpolation, Keys, Path};
use crate::model::assemble_glb;
use crate::model::write::{Bin, View};
use crate::model::write_skinned::WriteJoint;

fn interpolation(i: Interpolation) -> &'static str {
    match i {
        Interpolation::Step => "STEP",
        Interpolation::Linear => "LINEAR",
        Interpolation::CubicSpline => "CUBICSPLINE",
    }
}

const UNIT_KEY: f64 = 1e-6;

fn cubic_rotation(what: &str, keys: &Keys) -> Result<Keys, String> {
    let n = keys.times.len();
    let q = |k: usize| -> [f32; 4] { std::array::from_fn(|i| keys.values[k * 4 + i]) };
    let mut w: Vec<[f64; 4]> = Vec::with_capacity(n);
    let mut sign = 1.0f64;
    for k in 0..n {
        if k > 0 && !ssx_formats::ant_anim::blends_towards(q(k - 1), q(k)) {
            sign = -sign;
        }
        w.push(q(k).map(|x| sign * f64::from(x)));
    }
    let inv: Vec<f64> = w
        .iter()
        .enumerate()
        .map(|(k, v)| {
            let len = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            if len > 0.0 && len.is_finite() {
                Ok(1.0 / len)
            } else {
                Err(format!("{what}: key {k}: a rotation of length {len} (no direction to write)"))
            }
        })
        .collect::<Result<_, _>>()?;
    let mut tangents = vec![([0.0f64; 4], [0.0f64; 4]); n];
    for k in 0..n - 1 {
        let dt = f64::from(keys.times[k + 1]) - f64::from(keys.times[k]);
        if !(dt.is_finite() && dt > 0.0) {
            return Err(format!("{what}: key {} is not after the key before it", k + 1));
        }
        let (a, b, alpha, beta) = (w[k], w[k + 1], inv[k], inv[k + 1]);
        tangents[k].1 = std::array::from_fn(|i| ((beta - alpha) * a[i] + alpha * (b[i] - a[i])) / dt);
        tangents[k + 1].0 = std::array::from_fn(|i| ((beta - alpha) * b[i] + beta * (b[i] - a[i])) / dt);
    }
    let mut values = Vec::with_capacity(n * 12);
    for ((&(tin, tout), v), &scale) in tangents.iter().zip(&w).zip(&inv) {
        values.extend(tin.iter().chain(&v.map(|x| x * scale)).chain(&tout).map(|&x| x as f32));
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err(format!("{what}: a cubic key that is not finite"));
    }
    Ok(Keys { interpolation: Interpolation::CubicSpline, times: keys.times.clone(), values })
}

// PORT(choice): rotations whose stored keys are not unit are exported as CUBICSPLINE keys (unit values, the tangents
// of the quadratic whose normalisation is the blend of the stored keys), so the file is valid glTF 2.0 (unit rotation
// outputs) and the port's reader blends it exactly as the game blends the stored keys; three times the numbers of
// such a track. Unit tracks stay linear (nlerp of unit keys is the same blend). The console had no clip export.
pub fn written(clip: &Clip) -> Result<Clip, String> {
    let mut out = clip.clone();
    for t in out.joints.iter_mut().filter(|t| t.path == Path::Rotation) {
        let what = format!("{} {}", t.joint, t.path.name());
        let n = t.keys.times.len();
        if t.keys.values.len() != n * 4 * t.keys.interpolation.per_key() {
            return Err(format!("{what}: values for another count of keys"));
        }
        let unit = t.keys.values.as_chunks::<4>().0.iter().all(|q| {
            let len = q.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>().sqrt();
            (len - 1.0).abs() <= UNIT_KEY
        });
        match t.keys.interpolation {
            Interpolation::Linear if n > 1 && !unit => t.keys = cubic_rotation(&what, &t.keys)?,
            Interpolation::Step if n > 1 && !unit => {
                for (k, q) in t.keys.values.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let len = q.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>().sqrt();
                    if !(len > 0.0 && len.is_finite()) {
                        return Err(format!("{what}: key {k}: a rotation of length {len} (no direction to write)"));
                    }
                    q.iter_mut().for_each(|x| *x = (f64::from(*x) / len) as f32);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

pub fn glb(joints: &[WriteJoint], name: &str, clip: &Clip) -> Result<Vec<u8>, String> {
    let mut by_name = BTreeMap::new();
    for (i, j) in joints.iter().enumerate() {
        if j.parent.is_some_and(|p| p >= i) {
            return Err(format!("joint {}: its parent does not come before it", ssx_core::text::quoted(&j.name)));
        }
        if j.translation.iter().chain(&j.rotation).chain(&j.scale).any(|v| !v.is_finite()) {
            return Err(format!("joint {}: a value that is not finite", ssx_core::text::quoted(&j.name)));
        }
        if by_name.insert(j.name.as_str(), i).is_some() {
            return Err(format!("two joints are named {}", ssx_core::text::quoted(&j.name)));
        }
    }
    let mut nodes: Vec<Value> = joints
        .iter()
        .map(|j| json!({"name": j.name, "translation": j.translation, "rotation": j.rotation, "scale": j.scale}))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); joints.len()];
    let mut roots = Vec::new();
    for (i, j) in joints.iter().enumerate() {
        match j.parent {
            Some(p) => children[p].push(i),
            None => roots.push(i),
        }
    }
    for (i, c) in children.into_iter().enumerate() {
        if !c.is_empty() {
            nodes[i]["children"] = json!(c);
        }
    }
    let mut bin = Bin::default();
    let animation = animation(&mut bin, &by_name, name, clip)?;
    let root = json!({
        "asset": {"version": "2.0", "generator": "Project Avalanche content export"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "animations": [animation],
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });
    let json = serde_json::to_vec(&root).map_err(|e| e.to_string())?;
    Ok(assemble_glb(&json, Some(&bin.data)))
}

pub(crate) fn animation(
    bin: &mut Bin,
    by_name: &BTreeMap<&str, usize>,
    name: &str,
    clip: &Clip,
) -> Result<Value, String> {
    let (mut channels, mut samplers) = (Vec::new(), Vec::new());
    let clip = written(clip)?;
    for t in &clip.joints {
        let node = *by_name
            .get(t.joint.as_str())
            .ok_or_else(|| format!("no joint node {}", ssx_core::text::quoted(&t.joint)))?;
        let (lo, hi) = (t.keys.times.first().copied(), t.keys.times.last().copied());
        let (Some(lo), Some(hi)) = (lo, hi) else { return Err(format!("{} {}: no keys", t.joint, t.path.name())) };
        let n = t.keys.times.len();
        if t.keys.values.len() != n * t.path.width() * t.keys.interpolation.per_key() {
            return Err(format!("{} {}: values for another count of keys", t.joint, t.path.name()));
        }
        let input =
            bin.floats(t.keys.times.iter().copied(), n, "SCALAR", View::Other, json!({"min": [lo], "max": [hi]}));
        let kind = if t.path == Path::Rotation { "VEC4" } else { "VEC3" };
        let count = n * t.keys.interpolation.per_key();
        let output = bin.floats(t.keys.values.iter().copied(), count, kind, View::Other, json!({}));
        samplers.push(json!({"input": input, "output": output, "interpolation": interpolation(t.keys.interpolation)}));
        channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": node, "path": t.path.name()}}));
    }
    if channels.is_empty() {
        return Err("the clip has no joint track".into());
    }
    Ok(json!({"name": name, "channels": channels, "samplers": samplers}))
}

pub fn anim_toml(clip: &Clip, gltf: Option<&str>, animation: &str, header: &str) -> String {
    let mut s = String::from(header);
    s.push_str("[anim]\n");
    if let Some(g) = gltf {
        s.push_str(&format!("gltf = {}\n", toml::Value::String(g.into())));
        s.push_str(&format!("animation = {}\n", toml::Value::String(animation.into())));
    }
    s.push_str(&format!("additive = {}\n", clip.additive));
    for f in &clip.floats {
        let list = |xs: &[f32]| xs.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>();
        s.push_str("\n[[anim.float]]\n");
        s.push_str(&format!("dof = {}\n", toml::Value::String(f.dof.clone())));
        s.push_str(&format!("interpolation = \"{}\"\n", f.keys.interpolation.name()));
        s.push_str(&format!("times = [{}]\n", list(&f.keys.times).join(", ")));
        s.push_str(&format!("values = [{}]\n", list(&f.keys.values).join(", ")));
    }
    s
}
