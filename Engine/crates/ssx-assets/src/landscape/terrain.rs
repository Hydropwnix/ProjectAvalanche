use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ssx_formats::subd::{SubdFile, SubdMesh};

pub mod drawn;
pub mod seams;

#[derive(Clone, Debug, Default)]
pub struct TriMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub attributes: Vec<[f32; 8]>,
    pub indices: Vec<u32>,
}

impl TriMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn append(&mut self, other: &TriMesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.attributes.extend_from_slice(&other.attributes);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(self.positions.iter().fold((first, first), |(lo, hi), p| {
            (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i])))
        }))
    }
}

pub struct TerrainPiece {
    pub path: PathBuf,
    pub subd: SubdFile,
}

pub fn load_track(dir: &Path) -> Result<Vec<TerrainPiece>> {
    load_track_files(dir, None)
}

pub fn track_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with("_mesh_subd.subd")))
        .collect();
    paths.sort();
    Ok(paths)
}

pub fn track_file_names(dir: &Path) -> Result<Vec<String>> {
    Ok(track_files(dir)?.iter().map(|p| file_name(p)).collect())
}

pub fn select_drop_files<'a, S: AsRef<str>>(all: &'a [S], drop: Option<&[String]>) -> Vec<&'a str> {
    match drop {
        Some(drop) => {
            all.iter().map(AsRef::as_ref).filter(|n| drop.iter().any(|f| f.eq_ignore_ascii_case(n))).collect()
        }
        None => all.iter().map(AsRef::as_ref).collect(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoGround {
    NamesNone,
    NoneFound { named: usize },
}

impl std::fmt::Display for NoGround {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoGround::NamesNone => f.write_str(
                "the drop has no ground: its Meshes list names no terrain (.subd) file, and the game builds a drop's \
                 terrain from that list alone, not from the other files of the track's folder",
            ),
            NoGround::NoneFound { named } => write!(
                f,
                "the drop has no ground: none of the {named} terrain (.subd) files its Meshes list names is in the \
                 track's folder"
            ),
        }
    }
}

impl std::error::Error for NoGround {}

// PORT(choice): a drop without ground is refused with the reason instead of loaded as a level with nothing to stand
// on. The console's load would make no terrain mesh for it, but no ui_drop of the disc (265, naming 118 ge_drops) or
// of the DLC packages names such a drop (intimidator's ge_drop 0x2596D667, whose references reach 60 collections and
// no ge_meshsubd), so the console never starts one; the port's test ride and viewer and a package's added event can.
pub fn drop_ground<'a, S: AsRef<str>>(all: &'a [S], meshes: &[String]) -> Result<Vec<&'a str>, NoGround> {
    let chosen = select_drop_files(all, Some(meshes));
    match (chosen.is_empty(), meshes.len()) {
        (false, _) => Ok(chosen),
        (true, 0) => Err(NoGround::NamesNone),
        (true, named) => Err(NoGround::NoneFound { named }),
    }
}

pub fn load_track_files(dir: &Path, drop: Option<&[String]>) -> Result<Vec<TerrainPiece>> {
    let paths = track_files(dir)?;
    let names: Vec<String> = paths.iter().map(|p| file_name(p)).collect();
    let chosen = match drop {
        Some(meshes) => drop_ground(&names, meshes).with_context(|| dir.display().to_string())?,
        None => select_drop_files(&names, None),
    };
    paths
        .into_iter()
        .zip(&names)
        .filter(|(_, n)| chosen.contains(&n.as_str()))
        .map(|(path, _)| {
            let data = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let subd = SubdFile::parse(&data).with_context(|| format!("parsing {}", path.display()))?;
            Ok(TerrainPiece { path, subd })
        })
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn cage_trimesh(mesh: &SubdMesh) -> TriMesh {
    let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    let mut indices = Vec::with_capacity(mesh.faces.len() * 6);

    for face in mesh.faces.iter().filter(|f| !is_hidden_face(f.unk_a)) {
        let loop_: Vec<u32> = mesh.face_vertices(face).map(u32::from).collect();
        for k in 1..loop_.len().saturating_sub(1) {
            let tri = [loop_[0], loop_[k], loop_[k + 1]];
            let n = cross(
                sub(positions[tri[1] as usize], positions[tri[0] as usize]),
                sub(positions[tri[2] as usize], positions[tri[0] as usize]),
            );
            for &i in &tri {
                let acc = &mut normals[i as usize];
                *acc = [acc[0] + n[0], acc[1] + n[1], acc[2] + n[2]];
            }
            indices.extend_from_slice(&tri);
        }
    }
    for n in &mut normals {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        *n = if len > 0.0 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 1.0, 0.0] };
    }
    let attributes = mesh
        .vertices
        .iter()
        .map(|v| {
            let mut a = v.attributes;
            crate::terrain_vertex::normalise_layer_weights(&mut a);
            a
        })
        .collect();
    TriMesh { positions, normals, attributes, indices }
}

pub fn file_trimesh(subd: &SubdFile) -> TriMesh {
    let mut out = TriMesh::default();
    for mesh in &subd.meshes {
        out.append(&cage_trimesh(mesh));
    }
    out
}

pub fn is_hidden_face(unk_a: u8) -> bool {
    unk_a & 1 != 0
}

pub fn refined_triangles(pieces: &[TerrainPiece]) -> u64 {
    let faces = pieces.iter().flat_map(|p| &p.subd.meshes).flat_map(|m| &m.faces);
    faces.filter(|f| !is_hidden_face(f.unk_a)).map(|f| 8 * f.edges.len() as u64).sum()
}

// PORT(choice): a level whose terrain would draw more than 4 194 304 triangles at the game's two refinement levels is
// refused (mod check, the level's load and the collision build) before anything is refined. Measured over every track
// folder whole (61 of the disc, 2 of the DLC; `track-info`): the largest world the game ships is Mount Eddie's
// rockies0706, 1 875 056; the disc's antarc0801, 1 744 936; the largest developers' test track, test_profile,
// 1 178 664 — all below the budget, which is 2.2 times the largest and the same as a track's drawn package content
// (`track_packages::MAX_TRIANGLES`). A package chooses which track a level draws (an added event's ge_drop, a
// layout's base drawn whole), never the refinement (the player's setting, 0 to 3 in the launcher, multiplies a
// package's terrain as it does the disc's), so the count is taken at the game's two levels whatever the setting. The
// console had no packages.
pub const MAX_REFINED_TRIANGLES: u64 = 4 << 20;

pub fn refined_within_budget(what: &str, pieces: &[TerrainPiece]) -> Result<u64, String> {
    let n = refined_triangles(pieces);
    if n > MAX_REFINED_TRIANGLES {
        return Err(format!(
            "{what}: its terrain draws {n} triangles at the game's refinement, over the {MAX_REFINED_TRIANGLES} a \
             level may draw (the largest world the game ships draws 1 875 056)"
        ));
    }
    Ok(n)
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
mod tests {
    use super::{NoGround, drop_ground, select_drop_files};

    const ALL: [&str; 3] = ["a_mesh_subd.subd", "B_mesh_subd.subd", "c_mesh_subd.subd"];

    fn drop(files: &[&str]) -> Vec<String> {
        files.iter().map(|f| (*f).to_owned()).collect()
    }

    #[test]
    fn matches_case_insensitively() {
        let d = drop(&["A_MESH_SUBD.SUBD", "b_mesh_subd.subd"]);
        assert_eq!(select_drop_files(&ALL, Some(&d)), ["a_mesh_subd.subd", "B_mesh_subd.subd"]);
    }

    #[test]
    fn selects_only_the_drop_subset() {
        let d = drop(&["c_mesh_subd.subd", "missing_mesh_subd.subd"]);
        assert_eq!(select_drop_files(&ALL, Some(&d)), ["c_mesh_subd.subd"]);
    }

    #[test]
    fn a_drop_that_names_nothing_draws_nothing() {
        assert_eq!(select_drop_files(&ALL, Some(&[])), Vec::<&str>::new());
        let d = drop(&["other_mesh_subd.subd"]);
        assert_eq!(select_drop_files(&ALL, Some(&d)), Vec::<&str>::new());
    }

    #[test]
    fn no_drop_keeps_every_file() {
        assert_eq!(select_drop_files(&ALL, None), ALL);
    }

    #[test]
    fn a_drop_without_ground_is_refused_with_why() {
        assert_eq!(drop_ground(&ALL, &[]), Err(NoGround::NamesNone));
        let d = drop(&["other_mesh_subd.subd", "missing_mesh_subd.subd"]);
        assert_eq!(drop_ground(&ALL, &d), Err(NoGround::NoneFound { named: 2 }));
        assert!(NoGround::NamesNone.to_string().contains("names no terrain"));
        assert!(NoGround::NoneFound { named: 2 }.to_string().contains("none of the 2 terrain"));
        let d = drop(&["C_MESH_SUBD.SUBD", "missing_mesh_subd.subd"]);
        assert_eq!(drop_ground(&ALL, &d), Ok(vec!["c_mesh_subd.subd"]));
    }

    #[test]
    fn the_refined_count_is_the_refinements_and_the_budget_refuses_past_it() {
        use super::{
            MAX_REFINED_TRIANGLES, SubdFile, SubdMesh, TerrainPiece, refined_triangles, refined_within_budget,
        };
        use ssx_formats::subd::{SubdFace, SubdVertex};
        let v = |x: f32, z: f32| SubdVertex { position: [x, 0.0, z], attributes: [0.0; 8] };
        let face =
            |unk_a: u8, reversed_mask: u8, edges: &[u16]| SubdFace { unk_a, reversed_mask, edges: edges.to_vec() };
        let mesh = SubdMesh {
            version: 0,
            unk_header: [0; 3],
            vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0), v(2.0, 0.5), v(0.0, 2.0), v(1.0, 2.0)],
            edges: vec![[0, 1], [1, 2], [2, 3], [3, 0], [1, 4], [4, 2], [2, 6], [6, 5], [5, 3]],
            faces: vec![face(0, 0, &[0, 1, 2, 3]), face(0, 0b100, &[4, 5, 1]), face(1, 0b1, &[2, 6, 7, 8])],
            unk_face_flags: vec![0; 3],
            unk_tail: [0; 2],
        };
        let refined = crate::subdiv::SubdLevel::from_subd(&mesh).refined(crate::subdiv::GAME_LEVELS).to_trimesh();
        assert_eq!(refined.triangle_count(), 32 + 24, "the hidden quad draws none");
        let piece = || TerrainPiece {
            path: "t_terrain000_mesh_subd.subd".into(),
            subd: SubdFile { nodes: Vec::new(), leaf_mesh: Vec::new(), meshes: vec![mesh.clone()] },
        };
        assert_eq!(refined_triangles(&[piece()]), 32 + 24);
        assert_eq!(refined_within_budget("t", &[piece()]), Ok(56));
        let many = MAX_REFINED_TRIANGLES / 56 + 1;
        let pieces: Vec<TerrainPiece> = (0..many).map(|_| piece()).collect();
        let e = refined_within_budget("t", &pieces).expect_err("over the budget");
        assert!(e.starts_with(&format!("t: its terrain draws {} triangles", many * 56)), "{e}");
    }

    #[test]
    fn loading_a_drop_without_ground_names_the_folder_and_why() {
        let dir = std::env::temp_dir().join(format!("ssx-terrain-noground-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the test's folder");
        std::fs::write(dir.join("t_terrain000_mesh_subd.subd"), b"not a subd").expect("the test's file");
        let e = super::load_track_files(&dir, Some(&[])).err().map(|e| format!("{e:#}"));
        std::fs::remove_dir_all(&dir).expect("the test's folder removed");
        let e = e.expect("refused");
        assert!(e.starts_with(&dir.display().to_string()) && e.contains("the drop has no ground"), "{e}");
    }
}
