use ssx_assets::ghosts::GhostPose;

pub fn pose(x: f32) -> GhostPose {
    GhostPose {
        trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
        trajectory_position: [x, 0.0, 0.0],
        rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
        translations: [[0.0; 3]; 12],
        flags: 0,
        classic_rig: false,
        velocity: [0.0; 3],
        snow_spray_carving: [0.0; 3],
        snow_spray_speed: 0.0,
        landing_impact: 0.0,
        snow_coverage: 0.0,
        snow_coverage_code: 0,
        depth_below_snow: 0.0,
        velocity_code: 0,
        ground_normal: [0.0; 3],
    }
}
