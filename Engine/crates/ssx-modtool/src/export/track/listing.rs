use std::collections::BTreeMap;

use anyhow::Result;
use serde::Serialize;
use ssx_assets::vault_db::MaterialTextures;
use ssx_content::ContentId;
use ssx_content::model::Limits;
use ssx_rules::triggers::{TriggerScope, VolumeShape};

use super::gather::Gathered;
use super::scene::{Built, BuiltFile, Checked};
use super::summary::ObjectsSummary;
use super::terrain::DrawnFile;
use super::{CLASS_PEAK, CLASS_POSTFX, Ids};

pub const FORMAT: u32 = 1;

pub struct Input<'a> {
    pub id: &'a ContentId,
    pub track: &'a str,
    pub folder: &'a str,
    pub g: &'a Gathered,
    pub terrain: &'a [DrawnFile],
    pub snow_depths: [f32; 6],
    pub built: &'a Built,
    pub checked: &'a [Checked],
    pub ids: &'a Ids,
    pub events: &'a [(ContentId, u32, Option<&'static str>)],
    pub summary: &'a ObjectsSummary,
    pub object_lines: Vec<String>,
    pub limits: &'a Limits,
}

fn hex(key: u32) -> String {
    format!("0x{key:08x}")
}

fn id_text(id: Option<&ContentId>) -> Option<String> {
    id.map(ToString::to_string)
}

#[derive(Serialize)]
struct Listing {
    format: u32,
    track: String,
    folder: String,
    glb: String,
    objects_glb: String,
    terrain: TerrainOut,
    drop: Vec<DropOut>,
    event: Vec<EventOut>,
    object: Vec<ObjectOut>,
    volume: Vec<VolumeOut>,
    material: Vec<MaterialOut>,
    markers: Markers,
    spatial: Vec<SpatialOut>,
    splines: Splines,
    midground: Option<Midground>,
    proxy: Option<String>,
    summary: SummaryOut,
    caps: Caps,
    written: Vec<Written>,
}

#[derive(Serialize)]
struct TerrainOut {
    refinement: usize,
    lod: usize,
    snow_depths: [f32; 6],
    vertices: usize,
    triangles: usize,
    file: Vec<FileOut>,
}

#[derive(Serialize)]
struct FileOut {
    file: String,
    node: String,
    material: Option<String>,
    material_id: Option<String>,
    meshes: usize,
    groups: BTreeMap<String, usize>,
    vertices: usize,
    triangles: usize,
    drops: Vec<String>,
}

#[derive(Serialize)]
struct DropOut {
    id: Option<String>,
    key: String,
    node: String,
    text_id: Option<String>,
    peak: Option<String>,
    peak_id: Option<String>,
    lighting: String,
    lighting_id: Option<String>,
    lighting_key: Option<String>,
    postfx: Option<String>,
    postfx_id: Option<String>,
    selectable: bool,
    meshes: Vec<String>,
    at_origin: bool,
    start_slots: usize,
    end_locator: Option<[f32; 3]>,
    finish: Vec<String>,
    own_instances: usize,
    events: Vec<String>,
}

#[derive(Serialize)]
struct EventOut {
    id: String,
    drop: Option<String>,
    ge_drop: String,
    event_type: Option<String>,
}

#[derive(Serialize)]
struct ObjectOut {
    id: Option<String>,
    key: String,
    name: String,
    mesh: Option<String>,
    lods: usize,
    lod_thresholds: Vec<f32>,
    controller: Option<String>,
    pob: Option<String>,
    placements: usize,
    instances: Vec<String>,
    lod0: Vec<MeshOut>,
}

#[derive(Serialize)]
struct MeshOut {
    geometry: String,
    model: Option<String>,
    source: Option<String>,
    material: Option<String>,
}

#[derive(Serialize)]
struct VolumeOut {
    node: String,
    name: String,
    #[serde(rename = "type")]
    type_text: String,
    shape: String,
    size: [f32; 3],
    centre: [f32; 3],
    rotation: [f32; 4],
    scope: String,
    object_key: String,
    instance: String,
    placement: usize,
}

#[derive(Serialize)]
struct MaterialOut {
    name: String,
    id: Option<String>,
    key: String,
    effect: Option<String>,
    technique: Option<String>,
    textures: BTreeMap<String, String>,
    file: Option<String>,
}

#[derive(Serialize)]
struct Markers {
    count: usize,
    note: &'static str,
}

#[derive(Serialize)]
struct SpatialOut {
    key: String,
    path: String,
    subtype: Option<String>,
}

#[derive(Serialize)]
struct Splines {
    count: usize,
    named: Vec<String>,
    note: &'static str,
}

#[derive(Serialize)]
struct Midground {
    object: String,
    object_id: Option<String>,
    position: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
}

#[derive(Serialize)]
struct SummaryOut {
    #[serde(flatten)]
    counts: ObjectsSummary,
    unreached_instances: Vec<String>,
    empty_instances: Vec<String>,
    outside_instances: Vec<String>,
    lines: Vec<String>,
    objects: Vec<String>,
}

#[derive(Serialize)]
struct Caps {
    items: usize,
    primitives: usize,
    vertices: u64,
    triangles: u64,
    primitive_vertices: u64,
    file_bytes: u64,
    json_bytes: u64,
    coordinate: f32,
}

#[derive(Serialize)]
struct Written {
    file: String,
    holds: &'static [&'static str],
    glb_bytes: u64,
    nodes: usize,
    meshes: usize,
    primitives: usize,
    materials: usize,
    vertices: u64,
    triangles: u64,
    read_nodes: usize,
    read_by: &'static str,
    read_parts: usize,
    read_vertices: usize,
    read_triangles: usize,
    read_notes: usize,
    max_rotation_error: f64,
}

const MARKERS: &str = "the disc's tracks place none: markers are the port's (ava:marker/*), placed by maps";
const SPLINES: &str = "the disc holds no spline: three track vaults (patagon0203, rockies0703, siberia0402) name a \
                       <track>_track_splinegeom.spdt that no archive or DLC package holds (its reader 0x82BD4440 \
                       allocates as SpatialDataSplineGeom); rails are terrain meshes of collision group 12";

pub fn toml(input: &Input<'_>) -> Result<String> {
    let Input { g, ids, built, .. } = input;
    let drop_ref = |key: u32| ids.ge_drop(key).map_or_else(|| hex(key), ToString::to_string);
    let names: Vec<&str> = input.terrain.iter().map(|f| f.file.as_str()).collect();
    let file: Vec<FileOut> = input
        .terrain
        .iter()
        .map(|f| {
            let m = f
                .material
                .as_ref()
                .and_then(|r| built.materials.iter().find(|m| m.key == r.key && m.record.name == r.name));
            FileOut {
                file: f.file.clone(),
                node: f.stem.clone(),
                material: m.map(|m| m.name.clone()),
                material_id: m.and_then(|m| id_text(m.id.as_ref())),
                meshes: f.meshes(),
                groups: f.groups.iter().map(|(k, v)| (k.to_string(), v.meshes)).collect(),
                vertices: f.vertices(),
                triangles: f.triangles(),
                drops: g
                    .drops
                    .iter()
                    .filter(|d| {
                        ssx_assets::terrain::select_drop_files(&names, Some(&d.terrain_files))
                            .contains(&f.file.as_str())
                    })
                    .map(|d| drop_ref(d.drop.key))
                    .collect(),
            }
        })
        .collect();
    let terrain = TerrainOut {
        refinement: ssx_assets::subdiv::GAME_LEVELS,
        lod: 0,
        snow_depths: input.snow_depths,
        vertices: file.iter().map(|f| f.vertices).sum(),
        triangles: file.iter().map(|f| f.triangles).sum(),
        file,
    };
    let finish = |key: u32| -> Vec<String> {
        g.volumes
            .iter()
            .zip(&built.volume_nodes)
            .filter(|(v, _)| v.name == "end" && (v.scope == TriggerScope::Track || v.scope == TriggerScope::Drop(key)))
            .map(|(_, n)| n.clone())
            .collect()
    };
    let drop = g
        .drops
        .iter()
        .zip(&built.drop_nodes)
        .map(|(d, node)| {
            let l = &d.drop;
            DropOut {
                id: id_text(ids.ge_drop(l.key)),
                key: hex(l.key),
                node: node.clone(),
                text_id: l.text_id.clone(),
                peak: l.peak.clone(),
                peak_id: l.peak.as_deref().and_then(|p| id_text(ids.named(CLASS_PEAK, p))),
                lighting: l.lighting.name.clone(),
                lighting_id: l.lighting_key.and_then(|k| id_text(ids.get(super::CLASS_LIGHTING, k))),
                lighting_key: l.lighting_key.map(hex),
                postfx: l.postfx.clone(),
                postfx_id: l.postfx.as_deref().and_then(|p| id_text(ids.named(CLASS_POSTFX, p))),
                selectable: l.selectable,
                meshes: d.terrain_files.clone(),
                at_origin: d.at_origin,
                start_slots: d.starts.len(),
                end_locator: d.end,
                finish: finish(l.key),
                own_instances: d.own_instances,
                events: input.events.iter().filter(|e| e.1 == l.key).map(|e| e.0.to_string()).collect(),
            }
        })
        .collect();
    let event = input
        .events
        .iter()
        .map(|(id, key, t)| EventOut {
            id: id.to_string(),
            drop: ContentId::new(id.namespace(), ssx_content::Kind::Drop, id.path()).ok().map(|d| d.to_string()),
            ge_drop: drop_ref(*key),
            event_type: t.map(str::to_string),
        })
        .collect();
    let listing = Listing {
        format: FORMAT,
        track: input.id.to_string(),
        folder: input.folder.to_string(),
        glb: built.files[0].file.clone(),
        objects_glb: built.files[1].file.clone(),
        terrain,
        drop,
        event,
        object: objects(input),
        volume: volumes(input),
        material: materials(input),
        markers: Markers { count: 0, note: MARKERS },
        spatial: g
            .spatial
            .iter()
            .map(|s| SpatialOut { key: hex(s.key), path: s.path.clone(), subtype: s.subtype.clone() })
            .collect(),
        splines: Splines {
            count: 0,
            named: g
                .spatial
                .iter()
                .filter(|s| s.path.to_ascii_lowercase().ends_with("_splinegeom.spdt"))
                .map(|s| s.path.clone())
                .collect(),
            note: SPLINES,
        },
        midground: g.midground.as_ref().map(|m| Midground {
            object: m.object.name.clone(),
            object_id: id_text(ids.object(m.object.key)),
            position: m.position,
            rotation: m.rotation,
            scale: m.scale,
        }),
        proxy: g.proxy.clone(),
        summary: SummaryOut {
            counts: input.summary.clone(),
            unreached_instances: g.unreached.iter().map(|&k| hex(k)).collect(),
            empty_instances: g.empty.iter().map(|&k| hex(k)).collect(),
            outside_instances: g.outside.iter().map(|&k| hex(k)).collect(),
            lines: input.summary.lines(input.track).to_vec(),
            objects: input.object_lines.clone(),
        },
        caps: caps(input.limits),
        written: built.files.iter().zip(input.checked).map(|(f, c)| written(f, c)).collect(),
    };
    let header = format!(
        "# {} as the disc and the installed DLC define it: what {}.glb and {}.objects.glb hold, by content id (an \
         export for your own use, not a package record: https://github.com/MnkyArts/ProjectAvalanche/wiki/Mod-Tools).\n",
        input.id, input.track, input.track
    );
    Ok(header + &toml::to_string(&listing)?)
}

fn objects(input: &Input<'_>) -> Vec<ObjectOut> {
    let (g, built) = (input.g, input.built);
    let mut instances: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for i in &g.instances {
        instances.entry(i.object).or_default().push(hex(i.key));
    }
    g.objects
        .iter()
        .zip(&built.objects)
        .enumerate()
        .map(|(k, (o, e))| ObjectOut {
            id: id_text(input.ids.object(o.key)),
            key: hex(o.key),
            name: o.name.clone(),
            mesh: e.mesh.and_then(|m| built.object_meshes.get(m).cloned()),
            lods: o.lods.len(),
            lod_thresholds: o.lod_thresholds.clone(),
            controller: o.controller.clone(),
            pob: o.pob.clone(),
            placements: e.placed,
            instances: instances.remove(&k).unwrap_or_default(),
            lod0: e
                .meshes
                .iter()
                .map(|m| MeshOut {
                    geometry: m.geometry.clone(),
                    model: id_text(m.model.as_ref()),
                    source: m.source.clone(),
                    material: m.material.map(|s| built.materials[s].name.clone()),
                })
                .collect(),
        })
        .collect()
}

fn volumes(input: &Input<'_>) -> Vec<VolumeOut> {
    let drop_ref = |key: u32| input.ids.ge_drop(key).map_or_else(|| hex(key), ToString::to_string);
    input
        .g
        .volumes
        .iter()
        .zip(&input.built.volume_nodes)
        .map(|(v, node)| {
            let (shape, size) = match v.shape {
                VolumeShape::Box { half_extents } => ("box", (half_extents * 2.0).to_array()),
                VolumeShape::Sphere { radius } => ("sphere", [radius; 3]),
            };
            VolumeOut {
                node: node.clone(),
                name: v.name.clone(),
                type_text: v.type_text.clone(),
                shape: shape.to_string(),
                size,
                centre: v.centre.to_array(),
                rotation: v.rotation.to_array(),
                scope: match v.scope {
                    TriggerScope::Drop(d) => drop_ref(d),
                    _ => "track".to_string(),
                },
                object_key: hex(v.object),
                instance: hex(v.instance),
                placement: v.placement,
            }
        })
        .collect()
}

fn materials(input: &Input<'_>) -> Vec<MaterialOut> {
    input
        .built
        .materials
        .iter()
        .map(|m| MaterialOut {
            name: m.name.clone(),
            id: id_text(m.id.as_ref()),
            key: hex(m.key),
            effect: m.record.effect.clone(),
            technique: m.record.technique.clone(),
            textures: m
                .record
                .textures
                .iter()
                .map(|(param, path)| {
                    (param.clone(), m.record.texture_id(param).map_or_else(|| path.clone(), |id| id.to_string()))
                })
                .collect(),
            file: m.file.clone(),
        })
        .collect()
}

fn caps(l: &Limits) -> Caps {
    Caps {
        items: l.max_items,
        primitives: l.max_primitives,
        vertices: l.max_vertices,
        triangles: l.max_triangles,
        primitive_vertices: l.max_primitive_vertices,
        file_bytes: l.max_file_bytes,
        json_bytes: l.max_json_bytes,
        coordinate: l.max_coordinate,
    }
}

fn written(f: &BuiltFile, c: &Checked) -> Written {
    Written {
        file: f.file.clone(),
        holds: f.holds,
        glb_bytes: c.bytes,
        nodes: f.nodes,
        meshes: f.meshes,
        primitives: f.primitives,
        materials: f.materials,
        vertices: f.placed_vertices,
        triangles: f.placed_triangles,
        read_nodes: c.nodes,
        read_by: c.reader,
        read_parts: c.parts,
        read_vertices: c.vertices,
        read_triangles: c.triangles,
        read_notes: c.notes,
        max_rotation_error: f.max_rotation_error,
    }
}
