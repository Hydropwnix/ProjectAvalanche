use glam::Vec3;
use ssx_formats::ant::Stream;

use super::{Bound, Entry, Names, Preset, PresetValue, Use};

const MINUS_1_5708: f32 = f32::from_bits(0xBFC9_0FF9);

macro_rules! presets {
    ($( $field:ident : $ty:ident = $default:expr, $name:literal, $bound:ident, $reaches:ident; )*) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct CameraPresets {
            $( #[doc = concat!("`", $name, "`")] pub $field: $ty, )*
        }

        impl CameraPresets {
            pub const DISC: Self = Self { $( $field: $default, )* };

            pub const TABLE: &'static [Preset] =
                &[ $( Preset {
                    name: $name,
                    class: <$ty as PresetValue>::CLASS,
                    bound: Bound::$bound,
                    reaches: Use::$reaches,
                }, )* ];

            pub(super) fn read_fields(&mut self, names: &Names, s: &Stream, problems: &mut Vec<String>) {
                $( names.read(s, $name, Bound::$bound, &mut self.$field, problems); )*
            }

            pub fn entries(&self) -> Vec<(&'static str, Entry)> {
                vec![ $( ($name, self.$field.entry()), )* ]
            }

            pub fn differences(&self) -> Vec<String> {
                let mut out = Vec::new();
                $(
                    if self.$field != Self::DISC.$field {
                        out.push(format!("{}: {:?} → {:?}", $name, Self::DISC.$field, self.$field));
                    }
                )*
                out
            }
        }
    };
}

presets! {
    fov_min: f32 = 90.0, "FLT_CameraFOVMinPreset", Fov, View;
    fov_max: f32 = 105.0, "FLT_CameraFOVMaxPreset", Fov, View;
    fov_reverse: f32 = 50.01, "FLT_CameraFOVReversePreset", Fov, View;
    fov_tutorial: f32 = 105.0, "FLT_CameraFOVTutorialPreset", Fov, View;
    distance: f32 = 6.0, "FLT_CameraDistance", Positive, View;
    distance_air: f32 = 6.9, "FLT_CameraDistanceAir", Positive, View;
    distance_grind: f32 = 4.6, "FLT_CameraDistance_grindRegular", Positive, View;
    distance_far: f32 = 9.9, "FLT_CameraDistance_Far", Positive, View;
    distance_air_far: f32 = 9.9, "FLT_CameraDistanceAir_Far", Positive, View;
    distance_near: f32 = 2.2, "FLT_CameraDistance_Near", Positive, View;
    distance_air_near: f32 = 2.5, "FLT_CameraDistanceAir_Near", Positive, View;
    distance_side: f32 = 20.0, "FLT_CameraDistanceSide", Positive, View;
    distance_preset: f32 = 6.4, "FLT_CameraDistancePreset", Positive, View;
    distance_master: f32 = 6.4, "FLT_CameraDistanceMaster", Positive, View;
    reverse_distance: f32 = 54.0, "FLT_CameraReverseDistance", Positive, View;
    distance_tutorial: f32 = 7.0, "FLT_CameraDistanceTutorial", Positive, View;
    p15_distance: f32 = 4.75, "FLT_Camera15PDistance", Positive, View;
    p15_distance_air: f32 = 5.75, "FLT_Camera15PDistanceAir", Positive, View;
    p15_distance_heli: f32 = 7.0, "FLT_Camera15PDistanceHeli", Positive, View;
    p15_distance_rails: f32 = 4.75, "FLT_Camera15PDistanceRails", Positive, View;
    p15_distance_wipeout: f32 = 5.15, "FLT_Camera15PDistanceWipeout", Positive, View;
    player_offset_y: f32 = 0.8, "FLT_CameraPlayerOffsetY", Offset, View;
    player_offset_grind_y: f32 = 0.25, "FLT_CameraPlayerOffsetGrindY", Offset, View;
    player_offset_y_far: f32 = 1.4, "FLT_CameraPlayerOffsetY_Far", Offset, View;
    player_offset_y_near: f32 = 0.25, "FLT_CameraPlayerOffsetY_Near", Offset, View;
    finished_offset: f32 = 0.8, "FLT_CameraFinishedOffset", Unit, Presentation;
    lookahead: f32 = 75.0, "FLT_CameraLookAheadDistance", Positive, View;
    reverse_lookahead: f32 = 10.0, "FLT_CameraReverseLookAheadDistance", Positive, View;
    p15_lookahead: f32 = 50.0, "FLT_Camera15PLookAheadDistance", Positive, View;
    p15_lookahead_air: f32 = 50.0, "FLT_Camera15PLookAheadDistanceAir", Positive, View;
    p15_hinge: f32 = 4.0, "FLT_Camera15PHingeDistancePreset", Hinge, View;
    p15_hinge_air: f32 = 8.0, "FLT_Camera15PHingeDistanceAirPreset", Hinge, View;
    hinge_wingsuit: f32 = 6.0, "FLT_CameraHingeDistanceWingsuitPreset", Hinge, View;
    pitch_offset: f32 = -0.12, "FLT_CameraPitchOffset", Pitch, View;
    pitch_offset_air: f32 = -0.21, "FLT_CameraPitchOffsetAir", Pitch, View;
    pitch_offset_grind: f32 = -0.54, "FLT_CameraPitchOffsetGrind", Pitch, View;
    pitch_offset_ground_far: f32 = -0.13, "FLT_CameraPitchOffset_ground_far", Pitch, View;
    pitch_offset_air_far: f32 = -0.15, "FLT_CameraPitchOffsetAir_far", Pitch, View;
    pitch_offset_side: f32 = -0.7, "FLT_CameraPitchOffsetSide", Pitch, View;
    reverse_pitch_offset: f32 = -0.81, "FLT_CameraReversePitchOffset", Pitch, View;
    p15_pitch_offset: f32 = -0.26, "FLT_Camera15PPitchOffset", Pitch, View;
    p15_pitch_offset_air: f32 = -0.39, "FLT_Camera15PPitchOffsetAir", Pitch, View;
    p15_pitch_offset_rails: f32 = -0.32, "FLT_Camera15PPitchOffsetRails", Pitch, View;
    p15_pitch_offset_wipeout: f32 = -0.33, "FLT_Camera15PPitchOffsetWipeout", Pitch, View;
    pitch_preset: f32 = 0.0, "FLT_CameraPitchPreset", Pitch, View;
    pitch_clamp: f32 = 1.197, "FLT_CameraPitchClampPreset", Clamp, View;
    reverse_pitch_clamp: f32 = 0.8, "FLT_CameraReversePitchClamp", Clamp, View;
    p15_pitch_clamp: f32 = 1.29, "FLT_Camera15PPitchClampPreset", Clamp, View;
    p15_pitch_clamp_air: f32 = 1.29, "FLT_Camera15PPitchClampPresetAir", Clamp, View;
    pitch_clamp_wingsuit: f32 = 0.6, "FLT_CameraPitchClampPreset_Wingsuit", Clamp, View;
    avalanche_intensity_preset: f32 = 1.0, "FLT_CameraAvalancheIntensityPreset", Unit, View;
    avalanche_mass_min: f32 = 1.0, "FLT_CameraAvalancheMinAggregateMassPreset", Length, View;
    avalanche_mass_max: f32 = 5.0, "FLT_CameraAvalancheMaxAggregateMassPreset", Length, View;
    avalanche_return_rate: f32 = 0.01, "FLT_CameraAvalancheReturnRatePreset", Unit, View;
    avalanche_max_distance_offset: f32 = 3.0, "FLT_CameraAvalancheMaxDistanceOffset", Length, View;
    layer_carving_min_speed: f32 = 15.0, "FLT_CameraLayerCarvingMinSpeedPreset", Length, Presentation;
    layer_carving_max_speed: f32 = 70.0, "FLT_CameraLayerCarvingMaxSpeedPreset", Length, Presentation;
    layer_land_min_speed: f32 = 0.0, "FLT_CameraLayerLandMinSpeedIntoTerrainPreset", Length, Presentation;
    layer_land_max_speed: f32 = 0.7, "FLT_CameraLayerLandMaxSpeedIntoTerrainPreset", Length, Presentation;
    humanizing_max_speed_strength: f32 = 0.0, "FLT_CameraHumanizingMaxSpeedStrengthPreset", Unit, Presentation;
    humanizing_min_speed_strength: f32 = 1.0, "FLT_CameraHumanizingMinSpeedStrengthPreset", Unit, Presentation;
    sense_of_speed: bool = true, "BLN_CameraEnableSenseOfSpeed", Any, View;
    handycam: bool = true, "BLN_CameraEnableHandycamModePreset", Any, View;
    downhill: bool = false, "BLN_CameraEnableDownhillContribution", Any, View;
    downhill_angle: f32 = 2.35, "FLT_CameraDownhillContributionAngle", Clamp, View;
    transition_speed_set_default: f32 = 0.28072, "FLT_CameraTransitionSpeedSetDefault", Unit, View;
    type_transition_speed_set_default: f32 = 0.015, "FLT_CameraTypeTransitionSpeedSetDefault", Unit, View;
    transition_speed_default: f32 = 1.0, "FLT_CameraTransitionSpeedDefault", Unit, View;
    near_plane: f32 = 0.5, "FLT_CameraNearPlaneGroundPreset", Positive, View;
    near_plane_reverse: f32 = 0.5, "FLT_CameraNearPlaneReverseAvalanchePreset", Positive, View;
    far_plane: f32 = 8000.0, "FLT_CameraFarPlanePreset", Far, View;
    collision_start_avoidance: f32 = 0.99, "FLT_CameraCollisionDistanceToStartAvoidancePreset", Length, View;
    collision_start_avoidance_far: f32 = 1.5, "FLT_CameraCollisionDistanceToStartAvoidanceFarPreset", Length, View;
    collision_start_avoidance_15p: f32 = 0.6, "FLT_CameraCollisionDistanceToStartAvoidance15PPreset", Length, View;
    collision_start_avoidance_reverse: f32 =
        9.0, "FLT_CameraCollisionDistanceToStartAvoidanceReversePreset", Length, View;
    collision_min_to_ground: f32 = 0.3, "FLT_CameraCollisionMinDistanceToGroundPreset", Length, View;
    collision_min_to_ground_far: f32 = 0.75, "FLT_CameraCollisionMinDistanceToGroundFarPreset", Length, View;
    collision_min_to_ground_15p: f32 = 0.3, "FLT_CameraCollisionMinDistanceToGround15PPreset", Length, View;
    collision_min_to_ground_reverse: f32 = 6.0, "FLT_CameraCollisionMinDistanceToGroundReversePreset", Length, View;
    tutorial_local_rotations: Vec3 =
        Vec3::new(0.0, MINUS_1_5708, MINUS_1_5708), "VEC_CameraTutorialLocalRotations", Angle, View;
    tutorial_fixed_pan: bool = false, "BLN_CameraTutorialFixedPanEnabled", Any, View;
    tutorial_jitter_filter_rate: f32 = 0.3, "FLT_CameraTutorialJitterFilterRate", Unit, View;
    tutorial_jitter_offset_delay: f32 = 2.0, "FLT_CameraTutorialJitterOffsetDelay", Ticks, View;
    tutorial_sway_filter_rate: f32 = 0.02, "FLT_CameraTutorialSwayFilterRate", Unit, View;
    tutorial_sway_offset_delay: f32 = 80.0, "FLT_CameraTutorialSwayOffsetDelay", Ticks, View;
    tutorial_shake_intensity: f32 = 0.0, "FLT_CameraTutorialShakeIntensity", Unit, Presentation;
    tutorial_world_pan_rate: f32 = 0.002, "FLT_CameraTutorialWorldPanRate", Angle, View;
    tutorial_world_pitch: f32 = -0.7, "FLT_CameraTutorialWorldPitch", Angle, View;
    tutorial_jitter_offset_scale: Vec3 =
        Vec3::new(0.05, 0.12, 0.05), "VEC_CameraTutorialJitterOffsetScale", Offset, View;
    tutorial_sway_offset_scale: Vec3 = Vec3::new(0.4, 0.7, 0.4), "VEC_CameraTutorialSwayOffsetScale", Offset, View;
    vista_position_sway_filter_rate: f32 = 0.02, "FLT_CameraVistaPositionSwayFilterRate", Unit, Presentation;
    vista_position_sway_offset_delay: f32 = 80.0, "FLT_CameraVistaPositionSwayOffsetDelay", Ticks, Presentation;
    vista_target_sway_filter_rate: f32 = 0.01, "FLT_CameraVistaTargetSwayFilterRate", Unit, Presentation;
    vista_target_sway_offset_delay: f32 = 200.0, "FLT_CameraVistaTargetSwayOffsetDelay", Ticks, Presentation;
    vista_position_sway_offset_scale: Vec3 =
        Vec3::new(0.0, 1.0, 0.0), "VEC_CameraVistaPositionSwayOffsetScale", Offset, Presentation;
    vista_target_sway_offset_scale: Vec3 =
        Vec3::new(4.0, 3.0, 4.0), "VEC_CameraVistaTargetSwayOffsetScale", Offset, Presentation;
    view_aspect_ratio: f32 = 1.777_777_8, "FLT_CameraViewAspectRatio", Positive, View;
}
