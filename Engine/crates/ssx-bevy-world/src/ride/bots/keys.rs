use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use ssx_assets::content::GameContent;
use ssx_assets::content::characters::budget::RiderLooks;
use ssx_assets::content::characters::dress::LookChoice;
use ssx_assets::content::resolve::{MaterialUse, ModelUse};
use ssx_content::{ContentId, Kind};

use ssx_bevy_render::objects::keys::{KeyedPart, PartUse};

type RiderLook = (ContentId, String, LookChoice);

struct Made {
    root: PathBuf,
    track: Option<String>,
    generation: u64,
    looks: Vec<RiderLook>,
    parts: Arc<Vec<KeyedPart>>,
}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

pub(super) fn racer_keys(root: &Path, track: Option<&str>, riders: &RiderLooks) -> Arc<Vec<KeyedPart>> {
    let start = std::time::Instant::now();
    let content = GameContent::of(root);
    let generation = content.generation();
    let looks = rider_looks(&content, riders);
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    let same =
        |m: &&Made| m.root == root && m.track.as_deref() == track && m.generation == generation && m.looks == looks;
    if let Some(m) = made.as_ref().filter(same) {
        info!("racer keys: {} parts of the riders' looks, as made for the last level", m.parts.len());
        return m.parts.clone();
    }
    let parts = Arc::new(make(root, &content, track, &looks));
    info!("racer keys: {} parts of the riders' looks in {:.2} s", parts.len(), start.elapsed().as_secs_f32());
    *made = Some(Made {
        root: root.to_path_buf(),
        track: track.map(str::to_string),
        generation,
        looks,
        parts: parts.clone(),
    });
    parts
}

fn rider_looks(content: &GameContent, riders: &RiderLooks) -> Vec<RiderLook> {
    let names = ssx_physics::session::bots::CHARACTER_NAMES;
    let disc = names.iter().filter_map(|n| {
        let id = ContentId::new(ssx_content::BASE_NAMESPACE, Kind::Character, n).ok()?;
        Some((id, (*n).to_string()))
    });
    let server = content.session_stand_ins().into_iter().filter_map(|(id, _, stand_in)| {
        let name = ssx_physics::session::bots::character_name(stand_in);
        (ssx_formats::attrib::fnv1(name.as_bytes()) == stand_in).then(|| (id, name.to_string()))
    });
    disc.chain(server)
        .map(|(id, stand_in)| {
            let look = content.more_rider_looks(riders, std::slice::from_ref(&id)).1.pop().unwrap_or(LookChoice::Disc);
            (id, stand_in, look)
        })
        .collect()
}

fn make(root: &Path, content: &GameContent, track: Option<&str>, looks: &[RiderLook]) -> Vec<KeyedPart> {
    let names = ssx_physics::session::bots::CHARACTER_NAMES;
    let models = ssx_bevy_core::load_pool::ordered("racer keys", &names, |name| {
        ssx_assets::ghosts::load_bot_model(root, track, name)
    });
    let mut problems = Vec::new();
    let mut parts = Vec::new();
    let mut lods_of = std::collections::HashMap::new();
    for (name, model) in names.iter().zip(models) {
        let model = match model {
            Ok(m) => m,
            Err(e) => {
                warn!("racer keys: {name}'s game object did not load: {e:#}");
                continue;
            }
        };
        lods_of.insert(*name, model.lods.len());
        for p in model.lods.iter().flatten() {
            let material = content.material_for(&p.material, MaterialUse::Riders);
            parts.push(KeyedPart::new(root, (&p.mesh, &p.mesh_name), &material, true, PartUse::Part, &mut problems));
        }
        if let Some(b) = &model.board {
            match board_part(root, content, &b.geom, &b.material, &mut problems) {
                Ok(part) => parts.push(part),
                Err(e) => warn!("racer keys: {name}'s board {}: {e:#}", b.mesh_name),
            }
        }
    }
    for (id, stand_in, look) in looks {
        let LookChoice::Package(at) = look else { continue };
        let lods = lods_of.get(stand_in.as_str()).copied().unwrap_or(1);
        let look = match ssx_assets::content::characters::bots::bot_look(root, id, at, lods) {
            Ok(l) => l,
            Err(e) => {
                warn!("racer keys: {id}'s look from {} did not load: {e:#}", at.source);
                continue;
            }
        };
        for p in look.lods.iter().flatten() {
            let material = match &p.material {
                ssx_assets::character::PartMaterial::Disc(m) => content.material_for(m, MaterialUse::Riders),
                ssx_assets::character::PartMaterial::Def(d) => (**d).clone(),
            };
            parts.push(KeyedPart::new(root, (&p.mesh, &p.mesh_name), &material, true, PartUse::Part, &mut problems));
        }
    }
    for p in problems {
        info!("racer keys: {p}");
    }
    parts
}

fn board_part(
    root: &Path,
    content: &GameContent,
    geom: &str,
    material: &ssx_assets::vault_db::Material,
    problems: &mut Vec<String>,
) -> anyhow::Result<KeyedPart> {
    let id = ssx_assets::content::models::model_id(geom)
        .filter(|id| content.has(id))
        .ok_or_else(|| anyhow::anyhow!("{geom} not found under {}", root.display()))?;
    let def = content.material_for(material, MaterialUse::Riders);
    let found = content.model(&id, ModelUse::Rider)?;
    let (mesh, _) = found.value.lod0_mesh().map_err(|e| anyhow::anyhow!("{id}: {e}"))?;
    let label = id.path().rsplit('/').next().unwrap_or_default().to_string();
    Ok(KeyedPart::new(root, (&mesh, &label), &def, false, PartUse::Board, problems))
}
