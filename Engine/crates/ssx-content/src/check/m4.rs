use std::collections::{BTreeMap, BTreeSet};

use super::{Checked, Names, Naming, Severity};
use crate::id::{ContentId, Kind};
use crate::lighting::LightingRecord;
use crate::manifest::{MANIFEST_FILE, Manifest};
use crate::material::Problem;
use crate::model::FileReader;
use crate::path::{EntryKind, PackageTree};
use crate::postfx::PostFxRecord;
use crate::sky::{self, SkyDef};
use crate::{lighting, particles, postfx, shader};

#[derive(Default)]
pub struct M4Files {
    pub skies: Vec<(ContentId, String, SkyDef)>,
    pub lighting: Vec<(ContentId, String, bool, LightingRecord)>,
    pub postfx: Vec<(ContentId, String, bool, PostFxRecord)>,
    pub particles: Vec<(ContentId, String, bool, Particles)>,
    pub shaders: Vec<(String, String, shader::Accepted)>,
    pub record_hooks: Vec<(ContentId, String, String, shader::HookFamily)>,
}

#[derive(Clone)]
pub enum Particles {
    System(ssx_formats::lynx::ParticleSystem),
    HookPatch,
    Spray(Box<particles::SprayTable>),
    SprayPatch(Box<toml::Table>),
}

fn problems(c: &mut Checked, file: &str, ps: Vec<Problem>) {
    for (l, col, m) in ps {
        c.push(Severity::Error, file, (l, col), m);
    }
}

fn read(c: &mut Checked, tree: &PackageTree, f: &str) -> Option<Vec<u8>> {
    match tree.read(f, crate::limits::MAX_RECORD_BYTES) {
        Ok(b) => Some(b),
        Err(e) => {
            c.push(Severity::Error, f, (0, 0), e.to_string());
            None
        }
    }
}

pub(super) fn check_entry(
    c: &mut Checked,
    tree: &PackageTree,
    id: &ContentId,
    f: &str,
    at: (usize, usize),
    patch: bool,
    named: &mut Names,
) {
    let ext = f.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match (id.kind(), ext.as_str()) {
        (Kind::Sky, _) => check_sky(c, tree, id, f, at, named),
        (Kind::Lighting, "toml") => {
            let Some(b) = read(c, tree, f) else { return };
            match lighting::parse_toml(&b) {
                Ok(r) => c.m4.lighting.push((id.clone(), f.to_string(), patch, r)),
                Err(ps) => problems(c, f, ps),
            }
        }
        (Kind::Postfx, "toml") => {
            let Some(b) = read(c, tree, f) else { return };
            match postfx::parse_toml(&b) {
                Ok(r) => {
                    if let Some(s) = &r.shader {
                        c.m4.record_hooks.push((id.clone(), f.to_string(), s.clone(), shader::HookFamily::Post));
                    }
                    c.m4.postfx.push((id.clone(), f.to_string(), patch, r));
                }
                Err(ps) => problems(c, f, ps),
            }
        }
        (Kind::Postfx, "png") => match tree.read(f, 64 << 20) {
            Ok(b) => {
                if let Err(e) = postfx::cube_from_strip(f, &b) {
                    c.push(Severity::Error, MANIFEST_FILE, at, format!("{id}: {e}"));
                }
            }
            Err(e) => c.push(Severity::Error, MANIFEST_FILE, at, format!("{id}: {e}")),
        },
        (Kind::Particles, "toml") => {
            let Some(b) = read(c, tree, f) else { return };
            let read = if particles::is_spray(id) && patch {
                particles::parse_spray_patch(&b).map(|t| Particles::SprayPatch(Box::new(t)))
            } else if particles::is_spray(id) {
                particles::parse_spray(&b).map(|t| Particles::Spray(Box::new(t)))
            } else if patch {
                particles::parse_system_patch(&b).map(|s| s.map_or(Particles::HookPatch, Particles::System))
            } else {
                particles::parse_system(&b).map(Particles::System)
            };
            let hook =
                crate::package::parse_record_at(&b).ok().and_then(|t| particles::system_shader(&t).ok().flatten());
            if let (Ok(_), Some(s)) = (&read, hook) {
                c.m4.record_hooks.push((id.clone(), f.to_string(), s, shader::HookFamily::Particles));
            }
            match read {
                Ok(p) => c.m4.particles.push((id.clone(), f.to_string(), patch, p)),
                Err(ps) => problems(c, f, ps),
            }
        }
        (Kind::Particles, _) => {
            let message = format!("{id}: a particle system is a particles.toml (its textures are texture ids)");
            c.push(Severity::Error, MANIFEST_FILE, at, message);
        }
        _ => {}
    }
}

fn check_sky(c: &mut Checked, tree: &PackageTree, id: &ContentId, f: &str, at: (usize, usize), named: &mut Names) {
    let ext = f.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let def = match ext.as_str() {
        "toml" => {
            let Some(b) = read(c, tree, f) else { return };
            match sky::parse_toml(&b, f) {
                Ok(d) => d,
                Err(ps) => return problems(c, f, ps),
            }
        }
        "hdr" | "exr" | "ktx2" | "dds" => {
            let mut d = SkyDef::scattering();
            d.name = f.to_string();
            let source = if matches!(ext.as_str(), "hdr" | "exr") {
                sky::CubeSource::Equirect(f.to_string())
            } else {
                sky::CubeSource::Cube(f.to_string())
            };
            d.kind = sky::SkyKind::Cubemap { source, color: sky::ColorEncoding::Srgb, face_size: None };
            d.clouds = false;
            d
        }
        _ => {
            let message = format!("{id}: six faces are named by a sky.toml (`faces = [...]`)");
            return c.push(Severity::Error, MANIFEST_FILE, at, message);
        }
    };
    for file in def.files() {
        named.add(file, Naming::part(id, f, (0, 0)));
    }
    let limits = sky::Limits::default();
    for file in def.files() {
        if tree.kind(file) != Some(EntryKind::File) {
            c.push(
                Severity::Error,
                f,
                (0, 0),
                format!("names {}, which the package does not have", ssx_core::text::quoted(file)),
            );
            return;
        }
    }
    match sky::probe(&def, tree as &dyn FileReader, &limits) {
        Ok(cost) => match sky::decode(&def, tree as &dyn FileReader, &limits) {
            Ok(cube) => {
                let what = match (&def.kind, cube) {
                    (sky::SkyKind::Cubemap { .. }, Some(cube)) => {
                        format!(
                            "a cubemap sky: faces {}², {} levels, {} bytes decoded",
                            cube.size(),
                            cube.levels.len(),
                            cost.decoded_bytes
                        )
                    }
                    (sky::SkyKind::Dome { model, material }, _) => format!("a dome: {model} with {material}"),
                    _ => "a sky".to_string(),
                };
                c.push(Severity::Note, f, (0, 0), what);
                c.m4.skies.push((id.clone(), f.to_string(), def));
            }
            Err(e) => c.push(Severity::Error, &e.file, (0, 0), e.message),
        },
        Err(e) => c.push(Severity::Error, &e.file, (0, 0), e.message),
    }
}

struct NamedHook {
    by: String,
    at: (usize, usize),
    file: String,
    family: shader::HookFamily,
    id: Option<ContentId>,
}

pub(super) fn check_shaders(c: &mut Checked, tree: &PackageTree, m: &Manifest, named: &mut Names) {
    let mut budget = crate::glob::Budget(super::PATTERN_BUDGET);
    let patterns: Vec<crate::glob::Pattern> =
        m.shaders.files.iter().filter_map(|p| crate::glob::Pattern::parse(p).ok()).collect();
    let mut declared = |file: &str| patterns.iter().any(|p| p.matches(file, &mut budget).unwrap_or(false));
    let gpu: Vec<String> = tree
        .entries()
        .filter(|(p, k)| {
            *k == EntryKind::File
                && p.rsplit_once('.')
                    .is_some_and(|(_, e)| crate::package::SHADER_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .map(|(p, _)| p.to_string())
        .collect();
    let mut declared_hooks = Vec::new();
    for f in &gpu {
        if !f.to_ascii_lowercase().ends_with(".wgsl") {
            c.push(Severity::Error, f, (0, 0), "GPU code that is not WGSL: shader hooks are WGSL (`.wgsl`) only");
        } else if !declared(f) {
            let message = "GPU code the manifest does not declare: list it in [shaders] files (the Mods page says \
                           \"contains GPU code\", servers refuse such packages)";
            c.push(Severity::Error, f, (0, 0), message);
        } else {
            named.add(f.clone(), Naming::pattern("shaders.files", m.positions.shaders));
            declared_hooks.push(f.clone());
        }
    }
    let mut seen = BTreeSet::new();
    let materials: Vec<(ContentId, (String, crate::material::MaterialDef))> = c
        .materials
        .iter()
        .filter(|(_, (f, _))| seen.insert(f.clone()))
        .map(|(id, x)| (id.clone(), x.clone()))
        .collect();
    let limits = shader::Limits::default();
    let mut named_by: Vec<NamedHook> = Vec::new();
    for (id, (mat_file, def)) in materials {
        let (Some(hook), Some(family)) = (&def.shader, def.family) else { continue };
        let Some(hooks) = family.hooks() else { continue };
        let at = super::locate_key_in(tree, &mat_file, "shader");
        named_by.push(NamedHook { by: mat_file.clone(), at, file: hook.file.clone(), family: hooks, id: Some(id) });
    }
    for (id, record, file, family) in c.m4.record_hooks.clone() {
        let at = super::locate_key_in(tree, &record, "shader");
        named_by.push(NamedHook { by: record, at, file, family, id: Some(id) });
    }
    if let Some(ui) = &m.shaders.ui {
        let (at, file) = (m.positions.shaders, ui.clone());
        named_by.push(NamedHook { by: MANIFEST_FILE.to_string(), at, file, family: shader::HookFamily::Ui, id: None });
    }
    if let Some(ribbon) = &m.shaders.ribbon {
        let (at, file) = (m.positions.shaders, ribbon.clone());
        let family = shader::HookFamily::Ribbon;
        named_by.push(NamedHook { by: MANIFEST_FILE.to_string(), at, file, family, id: None });
    }
    let mut by_material: BTreeMap<String, BTreeSet<shader::HookFamily>> = BTreeMap::new();
    for NamedHook { by: mat_file, at, file, family: hooks, id } in named_by {
        by_material.entry(file.clone()).or_default().insert(hooks);
        let is_declared = tree.kind(&file) == Some(EntryKind::File) && declared(&file);
        if is_declared {
            let naming = match &id {
                Some(id) => Naming::part(id, &mat_file, at),
                None if hooks == shader::HookFamily::Ribbon => Naming::part_of_none("ribbon", &mat_file, at),
                None => Naming::part_of_none(Kind::Ui.as_str(), &mat_file, at),
            };
            named.add(file.clone(), naming);
        }
        let check = |c: &mut Checked| {
            if tree.kind(&file) != Some(EntryKind::File) {
                let message = format!("shader {}: the package has no such file", ssx_core::text::quoted(&file));
                return c.push(Severity::Error, &mat_file, at, message);
            }
            if !is_declared {
                let message = format!(
                    "shader {}: not declared in resource.toml's [shaders] files",
                    ssx_core::text::quoted(&file)
                );
                return c.push(Severity::Error, &mat_file, at, message);
            }
            match tree.read(&file, limits.max_bytes as u64) {
                Ok(bytes) => check_hook(c, &mat_file, &file, hooks, &bytes, &limits),
                Err(e) => c.push(Severity::Error, &file, (0, 0), e.to_string()),
            }
        };
        match &id {
            Some(id) => c.within(id, check),
            None => check(c),
        }
    }
    for file in declared_hooks {
        let materials = by_material.get(&file);
        if materials.is_some_and(|f| f.contains(&shader::HookFamily::Character)) {
            continue;
        }
        let bytes = match tree.read(&file, limits.max_bytes as u64) {
            Ok(b) => b,
            Err(_) if materials.is_some() => continue,
            Err(e) => {
                c.push(Severity::Error, &file, (0, 0), e.to_string());
                continue;
            }
        };
        check_look_hook(c, &file, &bytes, &limits, materials.is_some());
    }
    if m.gpu_code() {
        let message = "the package contains GPU code ([shaders]): a client mod only — servers refuse it, the Mods \
                       page marks it";
        c.push(Severity::Note, MANIFEST_FILE, m.positions.shaders, message);
    }
}

#[cfg(feature = "shader")]
fn check_hook(
    c: &mut Checked,
    mat_file: &str,
    file: &str,
    family: shader::HookFamily,
    bytes: &[u8],
    limits: &shader::Limits,
) {
    match shader::check_hook(family, bytes, limits) {
        Ok(a) => {
            c.push(Severity::Note, file, (0, 0), format!("accepted: {}", a.summary()));
            c.m4.shaders.push((mat_file.to_string(), file.to_string(), a));
        }
        Err(ps) => problems(c, file, ps),
    }
}

#[cfg(not(feature = "shader"))]
fn check_hook(c: &mut Checked, _: &str, file: &str, _: shader::HookFamily, _: &[u8], _: &shader::Limits) {
    c.push(Severity::Error, file, (0, 0), shader::NOT_CHECKED);
}

#[cfg(feature = "shader")]
fn check_look_hook(c: &mut Checked, file: &str, bytes: &[u8], limits: &shader::Limits, material: bool) {
    match shader::check_hook(shader::HookFamily::Character, bytes, limits) {
        Ok(a) => {
            c.push(Severity::Note, file, (0, 0), format!("accepted as a look's hook: {}", a.summary()));
            c.m4.shaders.push((MANIFEST_FILE.to_string(), file.to_string(), a));
        }
        Err(ps) => {
            let severity = if material { Severity::Note } else { Severity::Error };
            for (l, col, m) in ps {
                c.push(severity, file, (l, col), format!("as a look's hook (the character family): {m}"));
            }
        }
    }
}

#[cfg(not(feature = "shader"))]
fn check_look_hook(c: &mut Checked, file: &str, _: &[u8], _: &shader::Limits, material: bool) {
    if !material {
        c.push(Severity::Error, file, (0, 0), shader::NOT_CHECKED);
    }
}
