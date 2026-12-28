use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use ssx_content::material::{MaterialDef, TextureRef, unread_effect};
use ssx_content::model::collision::SURFACES;
use ssx_content::model::write::{WriteModel, glb};
use ssx_content::object::{ObjectCollision, ObjectDef, ObjectLods};
use ssx_content::{ContentHash, ContentId, Kind, Source};

use ssx_assets::content::models::DiscModels;
use ssx_assets::content::objects::DiscRecords;
use ssx_assets::export_index::{ExportRow, record_exports};

fn leaf(id: &ContentId) -> &str {
    id.path().rsplit('/').next().unwrap_or(id.path())
}

pub fn material_toml(def: &MaterialDef) -> Result<String, String> {
    let family = def.family.ok_or_else(|| {
        format!("its effect {} is not replaced by packages ({})", def.effect, unread_effect(&def.effect))
    })?;
    if let Some(t) = &def.technique
        && !family.techniques().contains(&t.as_str())
    {
        return Err(format!(
            "its technique {} is not one a package's material draws with ({})",
            ssx_core::text::quoted(t),
            family.techniques().join(", ")
        ));
    }
    let stem = def.effect.strip_suffix(".fx").unwrap_or(&def.effect);
    let mut out = format!(
        "# {} as the disc defines it (an export for your own use: https://github.com/MnkyArts/ProjectAvalanche/wiki/Textures-and-Models).\nfamily = \"{}\"\neffect = \"{stem}\"\n",
        def.name,
        family.as_str()
    );
    if let Some(t) = &def.technique {
        out += &format!("technique = {t:?}\n");
    }
    let mut rest = Vec::new();
    out += "\n[textures]\n";
    for (k, r) in &def.textures {
        match r {
            TextureRef::Id(id) if family.textures().contains(&k.as_str()) => out += &format!("{k} = \"{id}\"\n"),
            TextureRef::Id(id) => rest.push(format!("{k} = \"{id}\"")),
            TextureRef::Path(p) => rest.push(format!("{k} = {p:?} (not a texture id)")),
            TextureRef::ModelImage { .. } => {}
        }
    }
    out += "\n[parameters]\n";
    let number = |v: f32| if v.fract() == 0.0 && v.abs() < 1e15 { format!("{v:.1}") } else { format!("{v}") };
    let read = |k: &str| family.parameters().contains(&k);
    let vector = |k: &str| ssx_content::material::VECTOR_PARAMETERS.contains(&k);
    for (k, v) in &def.floats {
        let line = format!("{k} = {}", number(*v));
        if read(k) && !vector(k) && v.is_finite() { out += &format!("{line}\n") } else { rest.push(line) }
    }
    for (k, v) in &def.vectors {
        let line = format!("{k} = [{}]", v.iter().map(|x| number(*x)).collect::<Vec<_>>().join(", "));
        let fits = read(k) && vector(k) && (2..=4).contains(&v.len()) && v.iter().all(|x| x.is_finite());
        if fits { out += &format!("{line}\n") } else { rest.push(line) }
    }
    if !rest.is_empty() {
        out += "\n# the record's other values, which the port's family does not read:\n";
        rest.iter().for_each(|l| out += &format!("# {l}\n"));
    }
    Ok(out)
}

fn surface_name(id: u32) -> Option<&'static str> {
    SURFACES.iter().find(|(_, s)| *s == id).map(|(n, _)| *n)
}

fn float(x: f32) -> String {
    match x {
        x if x.is_finite() => format!("{x:?}"),
        x if x.is_nan() => "nan".into(),
        x if x > 0.0 => "inf".into(),
        _ => "-inf".into(),
    }
}

fn object_toml(
    o: &ObjectDef,
    package: &str,
    name: &str,
    (lods, left_out): (Option<usize>, &[String]),
    materials: &BTreeMap<String, String>,
) -> String {
    let mut out = format!(
        "# {} as the disc defines it (an export for your own use: https://github.com/MnkyArts/ProjectAvalanche/wiki/Textures-and-Models).\n",
        o.name
    );
    if !left_out.is_empty() {
        let paths = ssx_core::text::quoted_list(left_out);
        out += &format!("# Left out: its record names meshes that are not on the disc: {paths}.\n");
    }
    match lods {
        Some(lods) => {
            out += &format!("model = \"{package}:model/{name}\"\n");
            let t: Vec<String> = (0..lods).map(|k| float(o.lod_thresholds.get(k).copied().unwrap_or(0.0))).collect();
            out += &format!("lod_thresholds = [{}]\n", t.join(", "));
            if matches!(o.collision, ObjectCollision::None) {
                out += "collision = \"none\"\n";
            }
        }
        None => {
            out += "# No model: no mesh of the disc's record is on the disc, so the object draws nothing. Its trigger volumes and its \
                    model's particle nodes are not part of an object.toml: they come from the disc's record (by the \
                    object's key) whatever this file says.\n";
        }
    }
    if let Some(c) = &o.controller {
        out += &format!("controller = \"{c}\"\n");
    }
    if lods.is_some() {
        out += "\n[materials]\n";
        for (gltf, id) in materials {
            out += &format!("{gltf:?} = \"{id}\"\n");
        }
    }
    match &o.audio {
        Some(a) if a.is_nameable() => {
            out += &format!("\n[audio]\ntype = {:?}\nsub_type = {:?}\n", a.type_name, a.sub_type);
        }
        Some(a) => {
            out += &format!(
                "\n# [audio] left out: the disc's pair {:?} / {:?} names no audio object (the game makes none of it).\n",
                a.type_name, a.sub_type
            );
        }
        None => {}
    }
    if let Some(b) = &o.rigid_body {
        let v3 = |v: [f32; 3]| format!("[{}, {}, {}]", float(v[0]), float(v[1]), float(v[2]));
        out += &format!(
            "\n[rigid_body]\noffset = {}\naxis = {}\nhalf_height = {}\nradius = {}\nfat = {}\ninv_mass = {}\ninv_inertia = {}\nmax_speed = {}\nmax_angular_speed = {}\nlinear_damping = {}\nangular_damping = {}\nmaterial = {}\n",
            v3(b.offset),
            v3(b.axis),
            float(b.half_height),
            float(b.radius),
            float(b.fat),
            float(b.inv_mass),
            v3(b.inv_inertia),
            float(b.max_speed),
            float(b.max_angular_speed),
            float(b.linear_damping),
            float(b.angular_damping),
            v3(b.material)
        );
    }
    out
}

pub fn write_files(
    id: &ContentId,
    out_dir: &Path,
    app_dir: &Path,
    files: Vec<(String, Vec<u8>)>,
) -> Result<Vec<PathBuf>> {
    write_all(id, out_dir, app_dir, files)
}

fn write_all(id: &ContentId, out_dir: &Path, app_dir: &Path, files: Vec<(String, Vec<u8>)>) -> Result<Vec<PathBuf>> {
    let mut rows = Vec::new();
    let mut written = Vec::new();
    for (rel, bytes) in files {
        let path = out_dir.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        std::fs::write(&path, &bytes).with_context(|| format!("writing {}", path.display()))?;
        let file = path.display().to_string();
        rows.push(ExportRow { hash: ContentHash::of(&bytes), size: bytes.len() as u64, id: id.to_string(), file });
        written.push(path);
    }
    record_exports(app_dir, &rows)?;
    Ok(written)
}

pub fn export_record(
    big_root: &Path,
    id: &ContentId,
    out_dir: &Path,
    app_dir: &Path,
    package: &str,
) -> Result<Vec<PathBuf>> {
    if matches!(id.kind(), Kind::Sound | Kind::Music) {
        return ssx_audio::content::export_audio::export_to(big_root, id, out_dir, app_dir);
    }
    if id.kind() == Kind::Movie {
        return crate::fmv_export::export_to(big_root, id, out_dir, app_dir);
    }
    if matches!(id.kind(), Kind::Ui | Kind::String | Kind::Font) {
        return write_all(id, out_dir, app_dir, ssx_assets::content::m6::export::files(big_root, id)?);
    }
    if ssx_assets::content::data::DATA_KINDS.contains(&id.kind()) {
        return write_all(id, out_dir, app_dir, ssx_assets::content::data::export::files(big_root, id)?);
    }
    if id.is_disc_script() {
        return write_all(id, out_dir, app_dir, ssx_assets::content::script_overrides::export_files(big_root, id)?);
    }
    let models = Arc::new(DiscModels::index(big_root)?);
    write_all(id, out_dir, app_dir, record_files(big_root, id, &models, package)?)
}

pub fn record_files(
    big_root: &Path,
    id: &ContentId,
    models: &Arc<DiscModels>,
    package: &str,
) -> Result<Vec<(String, Vec<u8>)>> {
    let models = models.clone();
    let name = leaf(id).to_string();
    let files = match id.kind() {
        Kind::Model => export_model(big_root, id, &models, &name)?,
        Kind::Material => {
            let records = DiscRecords::new(big_root, models);
            let def = records.load(id)?.into_value::<MaterialDef>().context("not a material")?;
            let text = material_toml(&def).map_err(|e| anyhow::anyhow!("{id}: {e}"))?;
            vec![(format!("{name}.toml"), text.into_bytes())]
        }
        Kind::Object => export_object(big_root, id, &models, package, &name)?,
        Kind::Lighting | Kind::Postfx | Kind::Particles => {
            crate::export_m4::export(big_root, id, &models, package, &name)?
        }
        k => bail!("{id}: {} is not exported by this command's records part", k.as_str()),
    };
    Ok(files)
}

type MaterialFile = (ContentId, Option<(String, Vec<u8>)>);

fn material_files(records: &DiscRecords, slots: &[ContentId]) -> Result<Vec<MaterialFile>> {
    let mut out = Vec::new();
    for mat in slots {
        let def = records.load(mat)?.into_value::<MaterialDef>().context("not a material")?;
        let file = material_toml(&def).ok().map(|text| (format!("materials/{}.toml", leaf(mat)), text.into_bytes()));
        out.push((mat.clone(), file));
    }
    Ok(out)
}

fn export_model(
    big_root: &Path,
    id: &ContentId,
    models: &Arc<DiscModels>,
    name: &str,
) -> Result<Vec<(String, Vec<u8>)>> {
    let m = models.decode(id).map_err(|e| anyhow::anyhow!("{e}"))?;
    let content = ssx_assets::content::GameContent::of(big_root);
    let records = content.disc_records().context("the disc's objects and materials could not be indexed")?;
    let users = records.model_users().map_err(anyhow::Error::msg)?;
    let mut slots: Vec<ContentId> = Vec::new();
    for mat in users.get(id).into_iter().flatten().filter_map(|(_, mat)| mat.as_ref()) {
        if !slots.contains(mat) {
            slots.push(mat.clone());
        }
    }
    // PORT(choice): a glTF primitive names one material, so the mesh draws its first user's (object ids sorted) and
    // every other material its users pair it with is a glTF material of the file an `object.toml` can bind by name; of
    // the disc's 1 430 models 242 have no user with a material, 1 178 one, 10 two (the midground mountains
    // `mg_mt_<range>_lod0_geo`: the front end's `fe_mt_<range>_mat` first, the level's `mg_mt_<range>_mat`); the
    // console had no model export (each object pairs the `.geom` with its material when it is drawn).
    let slot = (!slots.is_empty()).then_some(0);
    let parts = m.lods[0].parts.iter().map(|p| (&*p.mesh, slot)).collect();
    let materials: Vec<String> = slots.iter().map(|s| leaf(s).to_string()).collect();
    let w = WriteModel { name, lods: vec![parts], materials, collision: None };
    let mut files = vec![(format!("{name}.glb"), glb(&w).map_err(anyhow::Error::msg)?)];
    files.extend(material_files(records, &slots)?.into_iter().filter_map(|(_, f)| f));
    Ok(files)
}

fn export_object(
    big_root: &Path,
    id: &ContentId,
    models: &Arc<DiscModels>,
    package: &str,
    name: &str,
) -> Result<Vec<(String, Vec<u8>)>> {
    let records = DiscRecords::new(big_root, models.clone());
    let o = records.load(id)?.into_value::<ObjectDef>().context("not an object")?;
    let ObjectLods::Records(lods) = &o.lods else { bail!("{id}: not a disc record") };
    let mut files = Vec::new();
    let mut slots: Vec<ContentId> = Vec::new();
    let mut meshes = Vec::new();
    let mut left_out = Vec::new();
    for lod in lods {
        let mut parts = Vec::new();
        for r in lod {
            let Some(model) = r.model.as_ref().filter(|m| models.has(m)) else {
                left_out.push(r.geometry.clone());
                continue;
            };
            let m = models.decode(model).map_err(|e| anyhow::anyhow!("{e}"))?;
            let slot = r.material.as_ref().map(|mat| match slots.iter().position(|s| s == mat) {
                Some(i) => i,
                None => {
                    slots.push(mat.clone());
                    slots.len() - 1
                }
            });
            parts.push((m.lods[0].parts[0].mesh.clone(), slot));
        }
        meshes.push(parts);
    }
    if meshes.iter().all(Vec::is_empty) {
        if !matches!(o.collision, ObjectCollision::None) {
            bail!("{id}: a .pob without a mesh: an object.toml carries a collision only with a model");
        }
        files.push((
            format!("objects/{name}.toml"),
            object_toml(&o, package, name, (None, &left_out), &BTreeMap::new()).into_bytes(),
        ));
        return Ok(files);
    }
    if let Some(k) = meshes.iter().position(Vec::is_empty) {
        bail!("{id}: LOD {k} has no mesh while LOD {} has: a model's LODs cannot skip one", meshes.len() - 1);
    }
    let lods: Vec<Vec<(&ssx_content::model::Mesh, Option<usize>)>> =
        meshes.iter().map(|l| l.iter().map(|(m, s)| (&**m, *s)).collect()).collect();
    let collision = match &o.collision {
        ObjectCollision::Decoded { collision, .. } => {
            if let Some(c) = collision.clusters.iter().find(|c| surface_name(c.surface_id).is_none()) {
                bail!("{id}: a collision surface id {} that no ava_surface names", c.surface_id);
            }
            Some(collision.clone())
        }
        _ => None,
    };
    let materials: Vec<String> = slots.iter().map(|s| leaf(s).to_string()).collect();
    let w = WriteModel { name, lods, materials: materials.clone(), collision: collision.as_deref() };
    files.push((format!("models/{name}.glb"), glb(&w).map_err(anyhow::Error::msg)?));
    let mut bound = BTreeMap::new();
    for (mat, file) in material_files(&records, &slots)? {
        match file {
            Some(file) => {
                files.push(file);
                bound.insert(leaf(&mat).to_string(), format!("{package}:material/{}", leaf(&mat)));
            }
            None => {
                bound.insert(leaf(&mat).to_string(), mat.to_string());
            }
        }
    }
    files.push((
        format!("objects/{name}.toml"),
        object_toml(&o, package, name, (Some(meshes.len()), &left_out), &bound).into_bytes(),
    ));
    Ok(files)
}

#[cfg(test)]
mod tests {
    use ssx_content::object::{AudioName, ObjectCollision, ObjectDef, ObjectLods, RigidBody, parse_toml};

    use super::{float, object_toml};

    #[test]
    fn an_exported_object_toml_reads_back() {
        let body = RigidBody {
            offset: [5.0, 0.375, 0.0],
            axis: [0.0, -1.0, -4.371_139e-8],
            half_height: 0.35,
            radius: 0.2,
            fat: 0.0,
            inv_mass: 1.0,
            inv_inertia: [6.0; 3],
            max_speed: 1e32,
            max_angular_speed: 100.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            material: [0.2, 0.2, 0.1],
        };
        let o = ObjectDef {
            name: "flare_cannon_red_gameobject".into(),
            lod_thresholds: vec![0.25, 0.1],
            lods: ObjectLods::Records(Vec::new()),
            collision: ObjectCollision::None,
            controller: None,
            rigid_body: Some(body),
            audio: Some(AudioName { type_name: "GenericObject ".into(), sub_type: "flare".into() }),
        };
        assert_eq!((float(1e32), float(0.0), float(0.25)), ("1e32".to_string(), "0.0".to_string(), "0.25".to_string()));
        let materials = [("m".to_string(), "pkg:material/m".to_string())].into_iter().collect();
        let with = object_toml(&o, "pkg", "flare", (Some(3), &[]), &materials);
        assert!(with.contains("lod_thresholds = [0.25, 0.1, 0.0]") && with.contains("max_speed = 1e32"), "{with}");
        assert!(with.contains("# [audio] left out") && !with.contains("\n[audio]"), "{with}");
        let read = parse_toml(with.as_bytes(), "flare.toml").unwrap();
        assert_eq!((read.rigid_body, read.audio), (Some(body), None));
        assert!(matches!(read.lods, ObjectLods::Model { .. }));
        let without = object_toml(&o, "pkg", "flare", (None, &["missing.geom".into()]), &Default::default());
        assert!(without.contains("# Left out: ") && !without.contains("model ="), "{without}");
        assert_eq!(parse_toml(without.as_bytes(), "flare.toml").unwrap().lods, ObjectLods::None);
        let named =
            ObjectDef { audio: Some(AudioName { type_name: "GenericObject".into(), ..o.audio.clone().unwrap() }), ..o };
        let text = object_toml(&named, "pkg", "flare", (None, &[]), &Default::default());
        assert_eq!(parse_toml(text.as_bytes(), "flare.toml").unwrap().audio, named.audio);
    }
}
