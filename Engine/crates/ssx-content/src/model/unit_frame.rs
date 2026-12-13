use super::Mesh;

pub(crate) fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = v.iter().map(|c| f64::from(*c) * f64::from(*c)).sum::<f64>().sqrt();
    (len.is_finite() && len > 0.0).then(|| v.map(|c| (f64::from(c) / len) as f32))
}

fn add(a: &mut [f64; 3], b: [f32; 3], w: f64) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += w * f64::from(y);
    }
}

fn unit64(v: [f64; 3]) -> Option<[f32; 3]> {
    let len = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    (len.is_finite() && len > 0.0).then(|| v.map(|c| (c / len) as f32))
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = [usize; 3]> + '_ {
    let n = mesh.positions.len();
    mesh.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| i as usize)).filter(move |t| t.iter().all(|&i| i < n))
}

// PORT(choice): a stored normal without a direction (zero) takes the area-weighted sum of its triangles' face
// normals, else +Z: glTF has no way to say "no normal" for one vertex. The disc stores 46 zero normals of
// 3 613 224 (the `export_verify` survey of all 1 430 models' n0), in 14 models, each a track's `<track>_proxy_geo`
// (1 to 10 each; newzeal0905's 10 of 20 381). The game normalised the interpolated n0 per pixel, so beside such a
// vertex it shows its neighbours' direction, which the face normals follow.
pub(crate) fn unit_normals(mesh: &Mesh, stored: &[[f32; 3]]) -> (Vec<[f32; 3]>, usize) {
    let mut out: Vec<Option<[f32; 3]>> = stored.iter().map(|&v| unit(v)).collect();
    let missing = out.iter().filter(|v| v.is_none()).count();
    if missing > 0 {
        let mut sums = vec![[0f64; 3]; out.len()];
        for [a, b, c] in triangles(mesh) {
            let p = |i: usize| mesh.positions[i].map(f64::from);
            let (pa, pb, pc) = (p(a), p(b), p(c));
            let (u, v) = ([0, 1, 2].map(|k| pb[k] - pa[k]), [0, 1, 2].map(|k| pc[k] - pa[k]));
            let face = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            for i in [a, b, c].into_iter().filter(|&i| out.get(i).is_some_and(Option::is_none)) {
                for k in 0..3 {
                    sums[i][k] += face[k];
                }
            }
        }
        for (o, s) in out.iter_mut().zip(&sums) {
            if o.is_none() {
                *o = Some(unit64(*s).unwrap_or([0.0, 0.0, 1.0]));
            }
        }
    }
    (out.into_iter().map(|v| v.unwrap_or([0.0, 0.0, 1.0])).collect(), missing)
}

// PORT(choice): a stored tangent without a direction (zero) takes the normalised sum of the unit tangents of the
// other corners of its triangles, else the unit vector perpendicular to its normal nearest +X (+Y when the normal
// is X): glTF needs a unit tangent at every vertex. The disc stores 24 018 zero tangents of 1 933 036 in 166 of its
// 1 430 models: 141 track models (the crashed Blackhawk's body 2 137 of 8 427 at LOD 0; test_slope_numbers_geo and
// test_spray_numbers_geo all 5 777, so they take the perpendicular), 3 front-end mountains (mg_mt_japan_lod0_geo
// 816 of 24 537) and 22 rider meshes (1 to 18 each). The game interpolates the stored g0 across each triangle and
// normalises it per pixel, so next to such a vertex it shows its neighbours' direction, which the sum follows; where
// all three corners are zero the console normalised a zero vector.
pub(crate) fn unit_tangents(mesh: &Mesh, stored: &[[f32; 3]], normals: &[[f32; 3]]) -> (Vec<[f32; 3]>, usize) {
    let mut out: Vec<Option<[f32; 3]>> = stored.iter().map(|&v| unit(v)).collect();
    let missing = out.iter().filter(|v| v.is_none()).count();
    if missing > 0 {
        let mut sums = vec![[0f64; 3]; out.len()];
        for corners in triangles(mesh) {
            for &i in corners.iter().filter(|&&i| out.get(i).is_some_and(Option::is_none)) {
                for &j in corners.iter().filter(|&&j| j != i) {
                    if let Some(Some(t)) = out.get(j) {
                        add(&mut sums[i], *t, 1.0);
                    }
                }
            }
        }
        for (i, o) in out.iter_mut().enumerate() {
            if o.is_none() {
                let n = normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
                *o = Some(unit64(sums[i]).unwrap_or_else(|| perpendicular(n)));
            }
        }
    }
    (out.into_iter().map(|v| v.unwrap_or([1.0, 0.0, 0.0])).collect(), missing)
}

fn perpendicular(n: [f32; 3]) -> [f32; 3] {
    let n64 = n.map(f64::from);
    for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        let d: f64 = (0..3).map(|k| axis[k] * n64[k]).sum();
        if let Some(t) = unit64([0, 1, 2].map(|k| axis[k] - d * n64[k])).filter(|_| d.abs() < 0.99) {
            return t;
        }
    }
    [0.0, 0.0, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(positions: Vec<[f32; 3]>) -> Mesh {
        Mesh { indices: vec![0, 1, 2], positions, ..Mesh::default() }
    }

    #[test]
    fn stored_vectors_come_out_at_unit_length_and_zero_ones_take_their_neighbours() {
        let m = tri(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        let (n, missing) = unit_normals(&m, &[[307.0 / 511.0, 409.0 / 511.0, 0.0], [0.0; 3], [0.0, 0.0, 2.0]]);
        assert_eq!(missing, 1);
        for v in &n {
            let len = v.iter().map(|c| f64::from(*c).powi(2)).sum::<f64>().sqrt();
            assert!((len - 1.0).abs() < 1e-6, "{v:?}");
        }
        assert_eq!(n[1], [0.0, 0.0, 1.0], "the face normal of the counter-clockwise triangle");
        let (t, missing) = unit_tangents(&m, &[[0.0; 3], [0.0, 2.0, 0.0], [0.0, 0.0, 0.0]], &n);
        assert_eq!(missing, 2);
        assert_eq!(t[0], [0.0, 1.0, 0.0], "its neighbour's direction");
        assert_eq!(t[2], [0.0, 1.0, 0.0]);
        let (t, _) = unit_tangents(&m, &[[0.0; 3]; 3], &[[0.0, 0.0, 1.0]; 3]);
        assert_eq!(t[0], [1.0, 0.0, 0.0]);
        assert_eq!(perpendicular([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
