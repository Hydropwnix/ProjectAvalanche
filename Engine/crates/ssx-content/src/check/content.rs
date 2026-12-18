use std::collections::{BTreeMap, BTreeSet};

use super::{Checked, Names, Naming, Severity};
use crate::id::{ContentId, Kind};
use crate::manifest::{MANIFEST_FILE, Manifest, line_col};
use crate::material::{self, TextureRef};
use crate::model::{self, FileReader};
use crate::object::{self, ObjectCollision, ObjectLods};
use crate::path::PackageTree;
use crate::texture;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFile {
    pub file: String,
    pub lods: Vec<(usize, usize, usize)>,
    pub collision_triangles: usize,
    pub materials: Vec<Option<String>>,
    pub parts_without_material: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub file: String,
    pub at: (usize, usize),
    pub id: ContentId,
    pub what: &'static str,
    pub entry: Option<ContentId>,
}

pub(super) fn locate(text: &str, needle: &str) -> (usize, usize) {
    text.find(&format!("\"{needle}\"")).map_or((0, 0), |at| line_col(text, at + 1))
}

pub fn locate_key(text: &str, key: &str) -> (usize, usize) {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.strip_prefix(key).is_some_and(|r| r.trim_start().starts_with('=')) {
            return line_col(text, at + line.len() - t.len());
        }
        at += line.len();
    }
    (0, 0)
}

pub(super) fn check_model(
    c: &mut Checked,
    tree: &PackageTree,
    id: &ContentId,
    f: &str,
    at: (usize, usize),
    limits: &texture::Limits,
    named: &mut Names,
) {
    let caps = model::Limits::default();
    let bytes = match tree.read(f, caps.max_file_bytes) {
        Ok(b) => b,
        Err(e) => return c.push(Severity::Error, MANIFEST_FILE, at, format!("{id}: {e}")),
    };
    if let Ok(files) = model::files_of(f, &bytes, &caps) {
        for file in files {
            named.add(file, Naming::part(id, f, (0, 0)));
        }
    }
    let read = model::decode_file(f, &bytes, tree as &dyn FileReader, &caps);
    for (severity, message) in model_findings(&read, limits) {
        c.push(severity, f, (0, 0), message);
    }
    if let Ok(m) = read {
        c.models.insert(id.clone(), ModelFile::of(f, &m));
    }
}

impl ModelFile {
    pub fn of(file: &str, m: &model::Model) -> ModelFile {
        let lods: Vec<(usize, usize, usize)> = m
            .lods
            .iter()
            .map(|l| {
                let v = l.parts.iter().map(|p| p.mesh.positions.len()).sum();
                (l.parts.len(), v, l.parts.iter().map(|p| p.mesh.triangle_count()).sum())
            })
            .collect();
        let collision_triangles = m.collision.as_ref().map_or(0, |c| c.triangle_count());
        let parts_without_material = m.lods.iter().flat_map(|l| &l.parts).filter(|p| p.material.is_none()).count();
        let materials = m.materials.iter().map(|x| x.name.clone()).collect();
        ModelFile { file: file.to_string(), lods, collision_triangles, materials, parts_without_material }
    }
}

pub fn model_findings(
    read: &Result<model::Model, model::ModelError>,
    limits: &texture::Limits,
) -> Vec<(Severity, String)> {
    let m = match read {
        Ok(m) => m,
        Err(e) => return vec![(Severity::Error, e.message.clone())],
    };
    let mut out = Vec::new();
    let drawn: BTreeSet<usize> =
        m.materials.iter().flat_map(model::ModelMaterial::drawn_images).map(|r| r.image).collect();
    for img in drawn.iter().filter_map(|&i| m.images.get(i)) {
        let settings = texture::TextureSettings::default();
        if let Err(e) = texture::decode_file(&img.file_name, &img.bytes, &settings, limits) {
            out.push((Severity::Error, format!("its image {e}")));
        }
    }
    for n in &m.notes {
        out.push((Severity::Note, n.clone()));
    }
    let shown: Vec<String> = ModelFile::of("", m)
        .lods
        .iter()
        .enumerate()
        .map(|(k, (p, v, t))| format!("LOD {k}: {p} parts, {v} vertices, {t} triangles"))
        .collect();
    let col = match &m.collision {
        Some(c) => format!("collision {} triangles in {} clusters", c.triangle_count(), c.clusters.len()),
        None => "no collision node".into(),
    };
    out.push((Severity::Note, format!("{}; {col}", shown.join("; "))));
    out
}

pub(super) fn check_toml_record(c: &mut Checked, tree: &PackageTree, id: &ContentId, f: &str) {
    let bytes = match tree.read(f, crate::limits::MAX_RECORD_BYTES) {
        Ok(b) => b,
        Err(e) => return c.push(Severity::Error, f, (0, 0), e.to_string()),
    };
    let problems = match id.kind() {
        Kind::Object => object::parse_toml(&bytes, f).map(|o| {
            c.objects.insert(id.clone(), (f.to_string(), o));
        }),
        _ => material::parse_toml(&bytes, f).map(|m| {
            c.materials.insert(id.clone(), (f.to_string(), m));
        }),
    };
    for (line, col, m) in problems.err().unwrap_or_default() {
        c.push(Severity::Error, f, (line, col), m);
    }
}

pub(super) fn own_or_reference(
    c: &mut Checked,
    m: &Manifest,
    (file, text): (&str, &str),
    id: &ContentId,
    what: &'static str,
) -> bool {
    if id.namespace() != m.resource.name {
        let at = locate(text, id.as_str());
        let entry = c.entry.clone();
        c.references.push(Reference { file: file.to_string(), at, id: id.clone(), what, entry });
        return false;
    }
    if !m.add.contains_key(id) {
        c.push(
            Severity::Error,
            file,
            locate(text, id.as_str()),
            format!("{what} {id}: this package's [add] has no such id"),
        );
        return false;
    }
    true
}

pub(super) fn cross_check(c: &mut Checked, tree: &PackageTree, m: &Manifest) {
    let text_of = |f: &str| tree.read(f, crate::limits::MAX_RECORD_BYTES).ok().and_then(|b| String::from_utf8(b).ok());
    let mut done: BTreeSet<String> = BTreeSet::new();
    for (id, (f, mat)) in c.materials.clone() {
        if !done.insert(f.clone()) {
            continue;
        }
        let text = text_of(&f).unwrap_or_default();
        c.within(&id, |c| {
            for r in mat.textures.values() {
                if let TextureRef::Id(t) = r
                    && own_or_reference(c, m, (&f, &text), t, "texture")
                    && !c.textures.contains_key(t)
                {
                    let message = format!("texture {t}: its file did not decode");
                    c.push(Severity::Error, &f, locate(&text, t.as_str()), message);
                }
            }
        });
    }
    for (id, (f, o)) in c.objects.clone() {
        if !done.insert(f.clone()) {
            continue;
        }
        c.within(&id, |c| check_object(c, m, &text_of, &id, &f, &o));
    }
    let overrides: Vec<ContentId> = m.overrides.keys().filter(|id| id.kind() == Kind::Model).cloned().collect();
    for id in overrides {
        if let Some(mf) = c.models.get(&id).cloned()
            && (mf.lods.len() > 1 || mf.collision_triangles > 0)
        {
            let at = m.positions.entries.get(&id).copied().unwrap_or((0, 0));
            let message = format!(
                "{id}: in place of one disc mesh only LOD 0 is drawn, with the disc's material; an object override gives LODs and collision"
            );
            c.push_for(&id, Severity::Warning, MANIFEST_FILE, at, message);
        }
    }
}

fn check_object(
    c: &mut Checked,
    m: &Manifest,
    text_of: &dyn Fn(&str) -> Option<String>,
    id: &ContentId,
    f: &str,
    o: &object::ObjectDef,
) {
    let text = text_of(f).unwrap_or_default();
    if let ObjectLods::Model { model, materials, material } = &o.lods {
        check_object_model(c, m, (f, &text), id, o, (model, materials, material.as_ref()));
    }
    if let Some(s) = &o.controller {
        if s.namespace() == crate::BASE_NAMESPACE {
            c.references.push(Reference {
                file: f.to_string(),
                at: locate(&text, s.as_str()),
                id: s.clone(),
                what: "controller",
                entry: Some(id.clone()),
            });
        } else {
            let message = format!(
                "controller {s}: a controller is one of the game's own Lua scripts (ssx:script/…); a package's Luau \
                 scripts are not controllers"
            );
            c.push(Severity::Error, f, locate(&text, s.as_str()), message);
        }
    }
}

fn check_object_model(
    c: &mut Checked,
    m: &Manifest,
    (f, text): (&str, &str),
    id: &ContentId,
    o: &object::ObjectDef,
    (model, materials, material): (&ContentId, &BTreeMap<String, ContentId>, Option<&ContentId>),
) {
    let own_model = own_or_reference(c, m, (f, text), model, "model").then(|| c.models.get(model).cloned()).flatten();
    if let Some(mf) = &own_model {
        for (severity, at, message) in object_model_fit(o, mf, text) {
            c.push(severity, f, at, message);
        }
    }
    for mat in materials.values().chain(material) {
        if own_or_reference(c, m, (f, text), mat, "material") && !c.materials.contains_key(mat) {
            c.push(
                Severity::Error,
                f,
                locate(text, mat.as_str()),
                format!("material {mat}: its material.toml did not read"),
            );
        }
    }
    if let ObjectCollision::Model(cm) = &o.collision
        && (cm == model || own_or_reference(c, m, (f, text), cm, "collision model"))
        && let Some(message) = c.models.get(cm).and_then(|x| object_collision_fit(id, cm, x))
    {
        c.push(Severity::Note, f, (0, 0), message);
    }
}

pub fn object_model_fit(o: &object::ObjectDef, mf: &ModelFile, text: &str) -> Vec<(Severity, (usize, usize), String)> {
    let mut out = Vec::new();
    let ObjectLods::Model { materials, material, .. } = &o.lods else { return out };
    if o.lod_thresholds.len() != mf.lods.len() {
        let message = format!(
            "lod_thresholds has {} values for the model's {} LODs (the game reads 0 for a missing one; extra ones are not read)",
            o.lod_thresholds.len(),
            mf.lods.len()
        );
        out.push((Severity::Warning, locate_key(text, "lod_thresholds"), message));
    }
    let read: Vec<f32> = (0..mf.lods.len()).map(|k| o.lod_thresholds.get(k).copied().unwrap_or(0.0)).collect();
    for (k, w) in read.windows(2).enumerate().filter(|(_, w)| w[1] >= w[0]) {
        let message = format!(
            "lod_thresholds: LOD {}'s threshold {} is not below LOD {k}'s {}: LOD {} is never drawn",
            k + 1,
            w[1],
            w[0],
            k + 1
        );
        out.push((Severity::Warning, locate_key(text, "lod_thresholds"), message));
    }
    if read.last() == Some(&0.0) {
        let message = format!(
            "lod_thresholds: the last LOD's is 0, so the object is drawn at any distance until it is smaller on screen \
             than the view's size cull ({}); the disc's placed objects end at 0.02 to 0.2 (0 only on \
             its markers and foreground mountains)",
            object::VIEW_SIZE_CULL
        );
        out.push((Severity::Note, locate_key(text, "lod_thresholds"), message));
    }
    let names: BTreeSet<&str> = mf.materials.iter().flatten().map(String::as_str).collect();
    for name in materials.keys().filter(|n| !names.contains(n.as_str())) {
        out.push((
            Severity::Warning,
            locate(text, name),
            format!("[materials] {}: the model has no glTF material of that name", ssx_core::text::quoted(name)),
        ));
    }
    if mf.parts_without_material > 0 && material.is_none() {
        let message = format!(
            "{} parts name no glTF material and there is no `material`: drawn with glTF's default material",
            mf.parts_without_material
        );
        out.push((Severity::Note, (0, 0), message));
    }
    out
}

pub fn object_collision_fit(id: &ContentId, cm: &ContentId, mf: &ModelFile) -> Option<String> {
    (mf.collision_triangles == 0).then(|| format!("{id}: {cm} has no `collision` node: the object has no collision"))
}
