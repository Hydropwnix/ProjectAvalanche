use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ssx_content::{BASE_NAMESPACE, ContentId, Kind};

mod gather;
mod listing;
mod scene;
mod summary;
mod terrain;
#[cfg(test)]
mod tests;

pub use summary::{ObjectsSummary, object_lines};

use ssx_assets::vault_db::fnv1;

const CLASS_GAMEOBJECT: u32 = fnv1("ge_scene_gameobject");
const CLASS_MATERIAL: u32 = fnv1("ge_material");
const CLASS_LIGHTING: u32 = fnv1("ge_globallightingparams");
const CLASS_POSTFX: u32 = fnv1("postfx");
const CLASS_UI_DROP: u32 = fnv1("ui_drop");
const CLASS_GE_DROP: u32 = fnv1("ge_drop");
const CLASS_PEAK: u32 = ssx_assets::content::data::places::CLASS_PEAK;

pub(super) struct Ids(BTreeMap<(u32, u32), ContentId>);

impl Ids {
    fn load(big: &Path, dlc: &[PathBuf]) -> Result<Ids> {
        let classes = [
            (CLASS_GAMEOBJECT, Kind::Object),
            (CLASS_MATERIAL, Kind::Material),
            (CLASS_LIGHTING, Kind::Lighting),
            (CLASS_POSTFX, Kind::Postfx),
            (CLASS_UI_DROP, Kind::Event),
            (CLASS_GE_DROP, Kind::GeDrop),
            (CLASS_PEAK, Kind::Peak),
        ];
        let mut out = BTreeMap::new();
        for root in dlc.iter().map(PathBuf::as_path).chain([big]) {
            let ids = ssx_assets::content::record_ids(root, &classes)
                .with_context(|| format!("naming the records of {}", root.display()))?;
            for (key, id) in ids {
                out.entry(key).or_insert(id);
            }
        }
        Ok(Ids(out))
    }

    fn get(&self, class: u32, key: u32) -> Option<&ContentId> {
        self.0.get(&(class, key))
    }

    fn object(&self, key: u32) -> Option<&ContentId> {
        self.get(CLASS_GAMEOBJECT, key)
    }

    fn material(&self, key: u32) -> Option<&ContentId> {
        (key != 0).then(|| self.get(CLASS_MATERIAL, key)).flatten()
    }

    fn ge_drop(&self, key: u32) -> Option<&ContentId> {
        self.get(CLASS_GE_DROP, key)
    }

    fn named(&self, class: u32, name: &str) -> Option<&ContentId> {
        self.get(class, fnv1(name))
    }

    fn events(&self, big: &Path, drops: &[u32]) -> Result<Vec<(ContentId, u32, Option<&'static str>)>> {
        let mut out = Vec::new();
        for r in ssx_assets::career::event_records(big)? {
            if !drops.contains(&r.drop_key) {
                continue;
            }
            if let Some(id) = self.get(CLASS_UI_DROP, r.key) {
                out.push((id.clone(), r.drop_key, r.event_type.map(|t| t.name())));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }
}

fn leaf(id: &ContentId) -> &str {
    id.path().rsplit('/').next().unwrap_or(id.path())
}

pub fn export(big: &Path, id: &ContentId, out_dir: &Path, app_dir: &Path, dlc: Option<&Path>) -> Result<Vec<PathBuf>> {
    let mut records = Vec::new();
    if let Some(root) = dlc {
        let report = ssx_assets::content::GameContent::of(big).mount_dlc(root);
        for line in &report.notes {
            eprintln!("{line}");
        }
        for p in report.set.mounted() {
            if report.mounted.iter().any(|m| m.name == p.info.name && m.records) {
                records.push(p.root.clone());
            }
        }
    }
    let (files, report) = files(big, id, &records)?;
    for line in report {
        eprintln!("{line}");
    }
    crate::export_records::write_files(id, out_dir, app_dir, files)
}

pub type TrackFiles = (Vec<(String, Vec<u8>)>, Vec<String>);

// PORT(choice): a disc track's scene is a `content export` of its id (`ssx:track/<name>`, one of the catalogue's 61):
// the one export path, its files' BLAKE3 in exports.tsv like every export's so `mod check` and `mod pack` refuse them,
// the scene in two `.glb` files, `<name>.glb` (terrain, volumes, starts) and `<name>.objects.glb` (the placed
// objects), so every one of the 61 tracks fits the model reader's caps (newzeal0901's scene in one file: 4 237 757
// placed triangles, past the 4 194 304), and one listing TOML (format 1), in place of the `track-scene` command the
// modding studio asked for. The console had no mod tools.
pub fn files(big: &Path, id: &ContentId, dlc: &[PathBuf]) -> Result<TrackFiles> {
    if id.kind() != Kind::Track || id.namespace() != BASE_NAMESPACE {
        bail!("{id}: a track's scene is exported from the base game's tracks (ssx:track/<name>)");
    }
    let track = id.path();
    let dir = ssx_assets::data_roots::track_dir(big, track)
        .with_context(|| format!("{id}: no track folder on the disc or in a mounted DLC package"))?;
    let started = std::time::Instant::now();
    let g = gather::gather(big, track)?;
    let ids = Ids::load(big, dlc)?;
    let content = ssx_assets::content::GameContent::of(big);
    let models = scene::BaseModels(&content);
    let limits = ssx_content::map::scene_limits();
    let (terrain, snow_depths) = terrain::drawn_terrain(big, track, &dir, limits.max_primitive_vertices as usize)?;
    let built = scene::build(track, &g, &terrain, &models, &ids, &limits)?;
    let folder = ssx_assets::content::track_source(big, &dir);
    let checked = scene::check(&built, &limits)?;
    let objs = ssx_assets::track_objects::load_track_objects(big, track, None)?;
    let summary = ObjectsSummary::of(big, &objs);
    let mut report = summary.lines(track).to_vec();
    let events = ids.events(big, &g.drops.iter().map(|d| d.drop.key).collect::<Vec<_>>())?;
    let input = listing::Input {
        id,
        track,
        folder: &folder,
        g: &g,
        terrain: &terrain,
        snow_depths,
        built: &built,
        checked: &checked,
        ids: &ids,
        events: &events,
        summary: &summary,
        object_lines: object_lines(&objs),
        limits: &limits,
    };
    let text = listing::toml(&input)?;
    for (f, c) in built.files.iter().zip(&checked) {
        report.push(format!(
            "{}: {} bytes, {} nodes, {} placed triangles, read back in {:.1} s",
            f.file, c.bytes, f.nodes, f.placed_triangles, c.seconds
        ));
    }
    report.push(format!("{id}: exported in {:.1} s", started.elapsed().as_secs_f64()));
    let mut files: Vec<(String, Vec<u8>)> = built.files.iter().map(|f| (f.file.clone(), f.glb.clone())).collect();
    files.push((format!("{track}.toml"), text.into_bytes()));
    files.extend(built.material_files.iter().cloned());
    Ok((files, report))
}
