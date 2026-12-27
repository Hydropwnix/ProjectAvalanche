use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use ssx_content::model::Mesh;

use ssx_assets::terrain::drawn::drawn_lod0;
use ssx_assets::terrain::{TerrainPiece, TriMesh, load_track_files, refined_within_budget};
use ssx_assets::terrain_material::{TerrainMaterial, load_track_materials};

pub struct Chunk {
    pub mesh: Mesh,
    pub weights: [Vec<[f32; 4]>; 2],
}

#[derive(Default)]
pub struct GroupMeshes {
    pub meshes: usize,
    pub chunks: Vec<Chunk>,
}

pub struct DrawnFile {
    pub file: String,
    pub stem: String,
    pub material: Option<TerrainMaterial>,
    pub groups: BTreeMap<u16, GroupMeshes>,
}

impl DrawnFile {
    fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.groups.values().flat_map(|g| &g.chunks)
    }

    pub fn meshes(&self) -> usize {
        self.groups.values().map(|g| g.meshes).sum()
    }

    pub fn vertices(&self) -> usize {
        self.chunks().map(|c| c.mesh.positions.len()).sum()
    }

    pub fn triangles(&self) -> usize {
        self.chunks().map(|c| c.mesh.triangle_count()).sum()
    }
}

// PORT(choice): the terrain is written as the game draws it at the rider: two Catmull-Clark levels (GAME_LEVELS, the
// level's JobSubdivideMesh twice; the launcher's refinement setting 0 to 3 is the port's), the game's vertex normals
// (0x82BC8D68), the snow depths' displacement (0x82A04450), LOD 0 of the three index lists (0x82A04750), the vertices
// no LOD 0 triangle uses left out (the model reader drops them with a note). One level of detail, the one every drop
// draws nearest; the console drew LOD 1 and 2 farther away and had no export.
pub fn drawn_terrain(big: &Path, track: &str, dir: &Path, max_vertices: usize) -> Result<(Vec<DrawnFile>, [f32; 6])> {
    let pieces = load_track_files(dir, None)?;
    if pieces.is_empty() {
        bail!("{}: no *_mesh_subd.subd files", dir.display());
    }
    refined_within_budget(track, &pieces).map_err(anyhow::Error::msg)?;
    let depth = ssx_assets::terrain_vertex::snow_depths(big).context("the terrain's snow depths (anim_all.cba)")?;
    let materials = load_track_materials(big, track).with_context(|| format!("{track}: the terrain's materials"))?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let mut out = Vec::with_capacity(pieces.len());
    for batch in pieces.chunks(threads) {
        let drawn: Vec<Result<DrawnFile>> = std::thread::scope(|s| {
            let handles: Vec<_> =
                batch.iter().map(|p| s.spawn(|| draw_file(p, &depth, &materials, max_vertices))).collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("a refining thread failed"))))
                .collect()
        });
        for d in drawn {
            out.push(d?);
        }
    }
    Ok((out, depth))
}

fn draw_file(
    piece: &TerrainPiece,
    depth: &[f32; 6],
    materials: &BTreeMap<String, TerrainMaterial>,
    max_vertices: usize,
) -> Result<DrawnFile> {
    let file = piece.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = file.strip_suffix(".subd").unwrap_or(&file).to_string();
    let mut groups: BTreeMap<u16, GroupMeshes> = BTreeMap::new();
    for (m, subd) in piece.subd.meshes.iter().enumerate() {
        let group = groups.entry(subd.unk_tail[0]).or_default();
        group.meshes += 1;
        let drawn = drawn_lod0(subd, depth).with_context(|| format!("{file}: mesh {m}"))?;
        let part = used(&drawn).with_context(|| format!("{file}: mesh {m}"))?;
        if part.indices.is_empty() {
            continue;
        }
        if part.positions.len() > max_vertices {
            bail!("{file}: mesh {m} draws {} vertices, a primitive holds {max_vertices}", part.positions.len());
        }
        let fits = group.chunks.last().is_some_and(|c| c.mesh.positions.len() + part.positions.len() <= max_vertices);
        if !fits {
            let name = format!("{stem}#group{}", subd.unk_tail[0]);
            group.chunks.push(Chunk { mesh: Mesh { name, ..Mesh::default() }, weights: [Vec::new(), Vec::new()] });
        }
        if let Some(open) = group.chunks.last_mut() {
            append(open, &part);
        }
    }
    let material = materials.iter().find(|(f, _)| f.eq_ignore_ascii_case(&file)).map(|(_, m)| m.clone());
    Ok(DrawnFile { file, stem, material, groups })
}

fn used(drawn: &TriMesh) -> Result<TriMesh> {
    let mut out = TriMesh::default();
    let mut remap = vec![u32::MAX; drawn.positions.len()];
    for &v in &drawn.indices {
        let slot = remap.get_mut(v as usize).context("a triangle past the vertices")?;
        if *slot == u32::MAX {
            let v = v as usize;
            let (p, a) = (drawn.positions[v], drawn.attributes[v]);
            if p.iter().any(|c| !c.is_finite()) || a.iter().any(|w| !(0.0..=1.0).contains(w)) {
                bail!("vertex {v}: position {p:?} or weights {a:?} out of range");
            }
            *slot = u32::try_from(out.positions.len())?;
            out.positions.push(p);
            out.normals.push(drawn.normals[v]);
            out.attributes.push(a);
        }
        out.indices.push(*slot);
    }
    Ok(out)
}

fn append(chunk: &mut Chunk, part: &TriMesh) {
    let base = chunk.mesh.positions.len() as u32;
    chunk.mesh.positions.extend_from_slice(&part.positions);
    chunk.mesh.normals.get_or_insert_with(Vec::new).extend_from_slice(&part.normals);
    chunk.mesh.indices.extend(part.indices.iter().map(|i| i + base));
    for a in &part.attributes {
        chunk.weights[0].push([a[0], a[1], a[2], a[3]]);
        chunk.weights[1].push([a[4], a[5], a[6], a[7]]);
    }
}
