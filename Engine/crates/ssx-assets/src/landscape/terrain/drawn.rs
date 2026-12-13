use anyhow::{Context, Result};
use glam::Vec3;
use ssx_formats::subd::SubdMesh;

use crate::lod::lod_lists;
use crate::subdiv::{GAME_LEVELS, SubdLevel};
use crate::terrain::TriMesh;
use crate::terrain_vertex::displaced_position;

pub fn game_vertex_normals(positions: &[[f32; 3]], faces: &[Vec<u32>]) -> Vec<[f32; 3]> {
    let mut sum = vec![Vec3::ZERO; positions.len()];
    let mut count = vec![0u32; positions.len()];
    let p = |i: u32| Vec3::from_array(positions[i as usize]);
    for face in faces {
        let n = match *face.as_slice() {
            [a, b, c] => (p(b) - p(a)).cross(p(c) - p(a)),
            [a, b, c, d] => (p(b) - p(d)).cross(p(c) - p(a)),
            _ => continue,
        };
        let unit = n.normalize_or_zero();
        for &i in face {
            sum[i as usize] += unit;
            count[i as usize] += 1;
        }
    }
    sum.iter().zip(&count).map(|(s, &k)| if k == 0 { [0.0, 1.0, 0.0] } else { (*s / k as f32).to_array() }).collect()
}

pub fn drawn_lod0(mesh: &SubdMesh, snow_depth: &[f32; 6]) -> Result<TriMesh> {
    let cage = SubdLevel::from_subd(mesh);
    let level = cage.clone().refined(GAME_LEVELS);
    let [lod0, ..] = lod_lists(&cage, &level).context("the terrain's LOD lists")?;
    let mut drawn = level.to_trimesh();
    drawn.normals = game_vertex_normals(&drawn.positions, &level.face_loops().collect::<Vec<_>>());
    for ((p, n), a) in drawn.positions.iter_mut().zip(&drawn.normals).zip(&drawn.attributes) {
        *p = displaced_position(*p, *n, a, snow_depth);
    }
    drawn.indices = lod0.indices;
    Ok(drawn)
}

#[cfg(test)]
mod tests {
    use super::game_vertex_normals;

    #[test]
    fn normals_are_unit_face_normals_averaged() {
        let positions = [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.5], [9.0; 3]];
        let faces = vec![vec![0, 1, 2, 3], vec![3, 2, 4]];
        let n = game_vertex_normals(&positions, &faces);
        assert_eq!(n[0], [0.0, 1.0, 0.0]);
        assert_eq!(n[5], [0.0, 1.0, 0.0], "no face: +Y");
        let p = |i: usize| glam::Vec3::from_array(positions[i]);
        let t = (p(2) - p(3)).cross(p(4) - p(3)).normalize();
        assert!((t - glam::Vec3::new(-1.0, 1.0, 0.0).normalize()).length() < 1e-6);
        let shared = (glam::Vec3::Y + t) / 2.0;
        let got = glam::Vec3::from_array(n[3]);
        assert!(got.length() < 1.0, "{got:?} is not renormalised");
        assert!((got - shared).length() < 1e-6, "{got:?} against {shared:?}");
    }
}
