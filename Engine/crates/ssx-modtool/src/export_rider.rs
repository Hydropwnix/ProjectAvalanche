use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use ssx_assets::character::{
    Character, CharacterPart, Loadout, PartMaterial, Srt, load_character, load_character_with,
};
use ssx_assets::content::GameContent;
use ssx_assets::content::objects::material_def;
use ssx_content::anim::Clip;
use ssx_content::live::view::{MAX_ITEMS, Worn};
use ssx_content::model::weights::PartWeights;
use ssx_content::model::write_skinned::{WriteJoint, WriteMaterial, WritePart, WriteSkinned, glb};
use ssx_content::rider::{CharacterDef, ItemDef};
use ssx_content::{ContentId, Kind};

use crate::export_records::material_toml;

const TRACK: &str = "alps0101";

fn joints(rig: &ssx_formats::crsf::SceneGraph, bind: &[Srt]) -> Vec<WriteJoint> {
    rig.nodes
        .iter()
        .zip(bind)
        .map(|(n, s)| WriteJoint {
            name: n.name.clone(),
            parent: n.parent,
            translation: s.translation,
            rotation: ssx_formats::ant_anim::normalize(s.rotation),
            scale: s.scale,
        })
        .collect()
}

struct LookFiles {
    files: Vec<(String, Vec<u8>)>,
    bound: BTreeMap<String, ContentId>,
    weights: Vec<PartWeightsOut>,
}

pub const FORMAT: u32 = 1;

// PORT(choice): at most 8 clips in one rider export (8 × 106 = 848 accessors, the rest for the parts' ~120): a bound on
// the request ahead of the reader's own cap; the console had no exports.
pub const MAX_CLIPS: usize = 8;

#[derive(Serialize)]
struct PartWeightsOut {
    glb: String,
    slot: String,
    mesh: String,
    material: String,
    vertices: usize,
    triangles: usize,
    palette: usize,
    joints_used: Vec<String>,
    influences: [usize; 5],
    max_sum_error: f64,
    sum_not_1: usize,
    sum_refused: usize,
    out_of_range: usize,
    past_palette: usize,
    clean: bool,
}

#[derive(Serialize)]
struct WeightsOut {
    format: u32,
    part: Vec<PartWeightsOut>,
}

fn part_weights(
    glb: &str,
    parts: &[&CharacterPart],
    joints: &[WriteJoint],
    materials: &[String],
) -> Vec<PartWeightsOut> {
    parts
        .iter()
        .zip(materials)
        .map(|(p, material)| {
            let w = PartWeights::of(&p.skin.joints, &p.skin.weights, p.skin.palette.len());
            let name = |j: usize| {
                let node = p.skin.palette.get(j).map(|pj| pj.node);
                node.and_then(|n| joints.get(n)).map_or_else(|| format!("#{j}"), |jt| jt.name.clone())
            };
            PartWeightsOut {
                glb: glb.to_string(),
                slot: p.slot.clone(),
                mesh: p.mesh_name.clone(),
                material: material.clone(),
                vertices: w.vertices,
                triangles: p.mesh.triangle_count(),
                palette: w.palette,
                joints_used: w.joints_used.iter().map(|&j| name(j)).collect(),
                influences: w.influences,
                max_sum_error: w.max_sum_error,
                sum_not_1: w.sum_not_1,
                sum_refused: w.sum_refused,
                out_of_range: w.out_of_range,
                past_palette: w.past_palette,
                clean: w.clean(),
            }
        })
        .collect()
}

fn weights_toml(part: Vec<PartWeightsOut>) -> Result<(String, Vec<u8>)> {
    let head = "# The weights of the .glb files' parts as they are written (JOINTS_0 / WEIGHTS_0, before a reader divides \
                each vertex's weights by their sum): the joints each part uses, its vertices by their count of \
                influences, the vertices whose weights do not sum to 1.\n";
    Ok((
        "weights.toml".into(),
        (head.to_string() + &toml::to_string(&WeightsOut { format: FORMAT, part })?).into_bytes(),
    ))
}

fn look_files(
    big_root: &Path,
    c: &Character,
    parts: &[&CharacterPart],
    stem: &str,
    package: &str,
    clips: &[(String, Clip)],
) -> Result<LookFiles> {
    let (rig, bind, _) = ssx_assets::anim_rigops::extend_character_rig(big_root, &c.rig, &c.bind_pose())?;
    let joints = joints(&rig, &bind);
    let mut names: Vec<String> = Vec::new();
    let mut files = Vec::new();
    let mut bound = BTreeMap::new();
    let mut write_parts = Vec::new();
    let mut part_materials = Vec::new();
    for p in parts {
        let PartMaterial::Disc(m) = &p.material else { bail!("{}: not a disc part", p.mesh_name) };
        let slot = match names.iter().position(|n| *n == m.name) {
            Some(i) => i,
            None => {
                names.push(m.name.clone());
                let def = GameContent::of(big_root).material_for(m, ssx_assets::content::resolve::MaterialUse::Riders);
                let def = if def.family.is_some() { def } else { material_def(m) };
                match material_toml(&def) {
                    Ok(text) => {
                        files.push((format!("materials/{}.toml", m.name), text.into_bytes()));
                        let id = ContentId::new(package, Kind::Material, &m.name.to_ascii_lowercase())
                            .with_context(|| format!("{}: not an id", m.name))?;
                        bound.insert(m.name.clone(), id);
                    }
                    Err(e) => bail!("{}: {e}", m.name),
                }
                names.len() - 1
            }
        };
        part_materials.push(m.name.clone());
        write_parts.push(WritePart {
            slot: &p.slot,
            mesh: &p.mesh,
            material: Some(slot),
            palette: p.skin.palette.iter().map(|j| j.node).collect(),
            inverse_binds: p.skin.palette.iter().map(|j| j.inverse_bind).collect(),
            joints: std::borrow::Cow::Borrowed(&p.skin.joints),
            weights: &p.skin.weights,
        });
    }
    let materials = names.into_iter().map(|name| WriteMaterial { name, ..WriteMaterial::default() }).collect();
    let animations = clips.iter().map(|(name, clip)| (name.as_str(), clip)).collect();
    let w = WriteSkinned { joints: &joints, parts: write_parts, materials, animations };
    let bytes = glb(&w).map_err(anyhow::Error::msg)?;
    let rel = format!("{stem}.glb");
    ssx_content::model::decode_file(&rel, &bytes, &(), &ssx_content::model::Limits::skinned())
        .with_context(|| format!("{rel}: the port's model reader refuses it"))?;
    files.push((rel, bytes));
    let weights = part_weights(&format!("{stem}.glb"), parts, &joints, &part_materials);
    Ok(LookFiles { files, bound, weights })
}

fn record_text(head: &str, t: &toml::Table) -> Result<String> {
    Ok(format!("{head}\n{}", toml::to_string(t).context("writing the record")?))
}

#[derive(Clone, Copy, Debug)]
pub struct RiderExport<'a> {
    pub package: &'a str,
    pub wear: &'a [ContentId],
    pub clips: &'a [ContentId],
}

pub fn export(
    big_root: &Path,
    id: &ContentId,
    out_dir: &Path,
    app_dir: &Path,
    ask: &RiderExport<'_>,
) -> Result<Vec<PathBuf>> {
    crate::export_records::write_files(id, out_dir, app_dir, files(big_root, id, ask)?)
}

pub fn files(big_root: &Path, id: &ContentId, ask: &RiderExport<'_>) -> Result<Vec<(String, Vec<u8>)>> {
    let package = ask.package;
    let content = GameContent::of(big_root);
    let disc = content.disc_riders().context("the disc's riders and items could not be indexed")?;
    let record = disc.record(id).with_context(|| format!("{id}: not one of the disc's"))?;
    let leaf = id.path().rsplit('/').next().unwrap_or(id.path()).to_string();
    if (!ask.wear.is_empty() || !ask.clips.is_empty()) && id.kind() != Kind::Character {
        bail!("{id}: only a rider wears items and plays clips (--wear and --clips are for ssx:character/<name>)");
    }
    let clips = clips(&content, ask.clips)?;
    if !ask.wear.is_empty() {
        return dressed(big_root, id, &leaf, package, ask.wear, &clips);
    }
    let files = match id.kind() {
        Kind::Character => {
            let c = load_character(big_root, TRACK, &leaf)?;
            let parts: Vec<&CharacterPart> = c.parts.iter().collect();
            let LookFiles { mut files, bound, weights } = look_files(big_root, &c, &parts, &leaf, package, &clips)?;
            files.push(weights_toml(weights)?);
            let mut def =
                ssx_content::rider::parse_character_table(record).map_err(|p| anyhow::anyhow!("{id}: {p:?}"))?;
            def.face = Some(id.clone());
            def.materials = bound;
            let head = format!(
                "# {id} as the disc defines it (an export for your own use; https://github.com/MnkyArts/ProjectAvalanche/wiki/Riders-Gear-and-Boards). As an override of \
                 {id}: [career] may go (the disc's record stays). As an added rider: set stands_in_for, and its own \
                 title, display_name, portraits."
            );
            files.push(("character.toml".into(), record_text(&head, &CharacterDef::to_table(&def))?.into_bytes()));
            files
        }
        Kind::Gear | Kind::Board => {
            let item = ssx_content::rider::parse_item_table(record, id.kind() == Kind::Board)
                .map_err(|p| anyhow::anyhow!("{id}: {p:?}"))?;
            let key = disc.key(id).with_context(|| format!("{id}: no record key"))?;
            let (c, parts) = item_parts(big_root, id, key, &item)?;
            let file = if id.kind() == Kind::Board { "board.toml" } else { "gear.toml" };
            let mut head = format!(
                "# {id} as the disc defines it (an export for your own use; https://github.com/MnkyArts/ProjectAvalanche/wiki/Riders-Gear-and-Boards)"
            );
            let (mut files, bound) = if parts.is_empty() {
                head += "\n# No look: its description's accessory names no mesh on the disc, so the item draws nothing \
                         (as an [override] the record alone; an added item needs a model).";
                (Vec::new(), BTreeMap::new())
            } else {
                let refs: Vec<&CharacterPart> = parts.iter().collect();
                let LookFiles { mut files, bound, weights } = look_files(big_root, &c, &refs, &leaf, package, &[])?;
                files.push(weights_toml(weights)?);
                (files, bound)
            };
            let mut item = item;
            item.materials = bound;
            files.push((file.into(), record_text(&head, &ItemDef::to_table(&item))?.into_bytes()));
            files
        }
        k => bail!("{id}: {} is not a rider kind", k.as_str()),
    };
    Ok(files)
}

fn dressed(
    big_root: &Path,
    id: &ContentId,
    leaf: &str,
    package: &str,
    wear: &[ContentId],
    clips: &[(String, Clip)],
) -> Result<Vec<(String, Vec<u8>)>> {
    if wear.len() > MAX_ITEMS {
        bail!("{id}: {} items to wear; at most {MAX_ITEMS}", wear.len());
    }
    for w in wear {
        if !matches!(w.kind(), Kind::Gear | Kind::Board) || w.namespace() != ssx_content::BASE_NAMESPACE {
            bail!("{w}: a rider wears the disc's gear and boards (ssx:gear/…, ssx:board/…)");
        }
    }
    let db = ssx_assets::career::CareerDb::load_disc(big_root)?;
    let worn: Vec<Worn> = wear.iter().cloned().map(Worn::Content).collect();
    let outfit = ssx_assets::content::characters::wear::outfit(big_root, &db, id, &worn).map_err(anyhow::Error::msg)?;
    let c = ssx_assets::content::characters::dress::dress(big_root, Some(TRACK), &outfit.request, &outfit.loadout)?;
    if c.parts.is_empty() {
        bail!("{id} dressed: no part loaded ({})", c.problems.join("; "));
    }
    let parts: Vec<&CharacterPart> = c.parts.iter().collect();
    let LookFiles { mut files, bound, weights } = look_files(big_root, &c, &parts, leaf, package, clips)?;
    files.push(weights_toml(weights)?);
    let board = c.parts.iter().any(|p| p.slot == "snowboard");
    let out = OutfitOut {
        format: FORMAT,
        character: id.to_string(),
        glb: format!("{leaf}.glb"),
        wear: wear.iter().map(ToString::to_string).collect(),
        look: outfit
            .loadout
            .descriptions
            .iter()
            .map(|(slot, d)| LookOut { slot: format!("{slot:?}"), description: format!("{d:#010x}") })
            .collect(),
        part: c
            .parts
            .iter()
            .map(|p| {
                let material = match &p.material {
                    PartMaterial::Disc(m) => m.name.clone(),
                    _ => String::new(),
                };
                let material_id = bound.get(&material).map(ToString::to_string);
                PartOut {
                    slot: p.slot.clone(),
                    mesh: p.mesh_name.clone(),
                    source: p.source.clone(),
                    material,
                    material_id,
                }
            })
            .collect(),
        notes: outfit.notes,
        problems: c.problems.clone(),
    };
    let mut head = format!(
        "# {id} dressed in the disc's items below as a ride dresses the player (an export for your own use; \
         https://github.com/MnkyArts/ProjectAvalanche/wiki/Riders-Gear-and-Boards): every part {leaf}.glb draws.\n"
    );
    if board {
        head += "# Its snowboard part makes it no character model: a package's character has no board (a board is a \
                 board entry; `model info --use character` says so).\n";
    }
    files.push(("outfit.toml".into(), (head + &toml::to_string(&out)?).into_bytes()));
    Ok(files)
}

fn clips(content: &GameContent, ids: &[ContentId]) -> Result<Vec<(String, Clip)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > MAX_CLIPS {
        bail!("{} clips; at most {MAX_CLIPS} go into one rider (the model reader's caps)", ids.len());
    }
    let disc = content.disc_anims().context("the disc's clips cannot be read")?;
    let mut out: Vec<(String, Clip)> = Vec::with_capacity(ids.len());
    for id in ids {
        let dc =
            disc.clips.get(id).with_context(|| format!("{id}: no clip of the disc (`content ids --kind anim`)"))?;
        if let Some(why) = dc.not_offered() {
            bail!("{why}");
        }
        let clip = crate::anim_export::clip_of(content, dc)?;
        let export = format!("its tracks are exported alone with `content export {id}`");
        if clip.additive {
            bail!("{id}: an additive clip plays relative to another pose, which glTF cannot say; {export}");
        }
        if clip.joints.is_empty() {
            bail!("{id}: no joint track (float tracks alone); {export}");
        }
        let name = id.path().rsplit('/').next().unwrap_or(id.path()).to_string();
        if out.iter().any(|(n, _)| *n == name) {
            bail!("{id}: a second clip named {name} (a glTF animation's name)");
        }
        out.push((name, clip));
    }
    Ok(out)
}

#[derive(Serialize)]
struct OutfitOut {
    format: u32,
    character: String,
    glb: String,
    wear: Vec<String>,
    look: Vec<LookOut>,
    part: Vec<PartOut>,
    notes: Vec<String>,
    problems: Vec<String>,
}

#[derive(Serialize)]
struct LookOut {
    slot: String,
    description: String,
}

#[derive(Serialize)]
struct PartOut {
    slot: String,
    mesh: String,
    source: String,
    material: String,
    material_id: Option<String>,
}

fn item_parts(big_root: &Path, id: &ContentId, key: u32, item: &ItemDef) -> Result<(Character, Vec<CharacterPart>)> {
    let db = ssx_assets::career::CareerDb::load_disc(big_root)?;
    let i = db.items.iter().find(|i| i.key == key).with_context(|| format!("{id}: no item"))?;
    let desc = i.descriptions.first().copied().context("the item names no look")?;
    let d = db.descriptions.iter().find(|d| d.key == desc).context("its look is not a description")?;
    let rider = [d.rider, i.rider]
        .into_iter()
        .find_map(|k| db.riders.iter().find(|r| r.key == k && k != 0).map(|r| r.name.clone()))
        .unwrap_or_else(|| ssx_assets::character::DEFAULT_CHARACTER.to_string());
    let gear = ssx_assets::character::GearItem::from_slot(usize::try_from(i.slot).unwrap_or(usize::MAX))
        .or(match i.slot {
            12 => Some(ssx_assets::character::GearItem::Jacket),
            13 => Some(ssx_assets::character::GearItem::Pants),
            _ => None,
        })
        .with_context(|| format!("{id}: GearItemType {}", i.slot))?;
    let mut loadout = Loadout::default();
    loadout.descriptions.push((gear, desc));
    if gear == ssx_assets::character::GearItem::Jacket
        && let Some(&pants) = i.descriptions.get(1)
    {
        loadout.descriptions.push((ssx_assets::character::GearItem::Pants, pants));
    }
    let c = load_character_with(big_root, TRACK, &rider, &loadout)?;
    let slots: Vec<&str> = match item.slot {
        "jacket" => vec!["jackets", "pants"],
        s => ssx_content::rider::gear_type(s).map(|(_, _, sl)| sl.to_vec()).unwrap_or_default(),
    };
    let parts = c.parts.iter().filter(|p| slots.contains(&p.slot.as_str())).cloned().collect::<Vec<_>>();
    if parts.is_empty() {
        let (after, problems) = ssx_assets::character::equipped_parts(big_root, Some(TRACK), &rider, &loadout, &c.rig)?;
        let meshless = |slot: &&str| {
            after.iter().any(|(s, p)| {
                s == slot && matches!(p, ssx_assets::character::SlotParts::Equipped(v, _) if v.is_empty())
            })
        };
        if slots.is_empty() || !problems.is_empty() || !c.problems.is_empty() || !slots.iter().all(meshless) {
            let why: Vec<&String> = problems.iter().chain(&c.problems).collect();
            bail!("{id}: its look draws nothing on {rider} ({why:?})");
        }
    }
    Ok((c, parts))
}
