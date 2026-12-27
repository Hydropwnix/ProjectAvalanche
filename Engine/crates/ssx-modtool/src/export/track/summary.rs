use std::path::Path;

use serde::Serialize;

use ssx_assets::track_objects::{TrackObjects, asset_file};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ObjectsSummary {
    pub instance_sets: usize,
    pub placements: usize,
    pub game_objects: usize,
    pub drawable: usize,
    pub meshes: usize,
    pub textured: usize,
    pub quaternion_not_unit: usize,
    pub w_not_1: usize,
    pub words_12_16_other: usize,
    pub missing_geom: usize,
    pub missing_textures: usize,
}

impl ObjectsSummary {
    pub fn of(big: &Path, objs: &TrackObjects) -> ObjectsSummary {
        let mut s = ObjectsSummary {
            instance_sets: objs.instances.len(),
            placements: objs.placement_count(),
            game_objects: objs.objects.len(),
            ..ObjectsSummary::default()
        };
        for p in objs.instances.iter().flat_map(|(_, ps)| ps) {
            let q = p.rotation;
            let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
            s.quaternion_not_unit += usize::from((n - 1.0).abs() > 1e-3);
            s.w_not_1 += usize::from(p.unk[0] != 1.0 || p.unk[1] != 1.0);
            s.words_12_16_other += usize::from(p.unk[2..] != [1.0, 0.0, 0.0, 0.0]);
        }
        for o in &objs.objects {
            s.drawable += usize::from(o.lods.first().is_some_and(|l| !l.is_empty()));
            for m in o.lods.iter().flatten() {
                s.meshes += 1;
                s.missing_geom += usize::from(asset_file(big, &m.geometry).is_none());
                s.textured += usize::from(!m.material.textures.is_empty());
                s.missing_textures +=
                    m.material.textures.values().filter(|t| asset_file(big, &format!("{t}.xpr")).is_none()).count();
            }
        }
        s
    }

    pub fn lines(&self, track: &str) -> [String; 2] {
        [
            format!(
                "{track}: {} instance sets, {} placements, {} game objects ({} with LOD-0 meshes), {} meshes ({} with textures)",
                self.instance_sets, self.placements, self.game_objects, self.drawable, self.meshes, self.textured
            ),
            format!(
                "checks: quaternion |q|≠1: {}, w≠1: {}, words 12..16 ≠ (1,0,0,0): {}, missing .geom: {}, missing textures: {}",
                self.quaternion_not_unit,
                self.w_not_1,
                self.words_12_16_other,
                self.missing_geom,
                self.missing_textures
            ),
        ]
    }
}

pub fn object_lines(objs: &TrackObjects) -> Vec<String> {
    let mut out = Vec::new();
    for o in &objs.objects {
        out.push(format!(
            "{} lods {} thresholds {:?} controller {} pob {:?}",
            o.name,
            o.lods.len(),
            o.lod_thresholds,
            o.has_controller,
            o.pob
        ));
        for (i, lod) in o.lods.iter().enumerate() {
            for m in lod {
                out.push(format!("    lod{i} {} [{}] {:?}", m.geometry, m.material.name, m.material.effect));
            }
        }
    }
    out
}
