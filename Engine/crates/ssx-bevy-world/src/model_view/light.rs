use std::path::Path;

use bevy::math::Vec4;
use bevy::prelude::Component;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;
use ssx_assets::content::GameContent;
use ssx_assets::track_lighting::LightingPreset;
use ssx_content::ContentId;

use ssx_bevy_render::lighting::Directions;
use ssx_bevy_render::lighting::game::{GameLightUniform, level_light_bytes};
use ssx_bevy_render::post::hable;

// PORT(choice): a view without a preset is lit by the disc's `default_lighting`, the collection the game's lighting
// stack falls back to when no condition's exists (its flush 0x82FBCDB8 takes 0x8219DCC8) and the preset 7 of the disc's
// drops use; the front end's own (the globe's 0x778F96FE) holds no key light and draws a rider black (measured in this
// round's runs). The console had no model view: its menus showed riders as 2-D portraits.
pub const VIEW_LIGHTING: &str = "ssx:lighting/default_lighting";

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ViewTone {
    pub hable_a: Vec4,
    pub hable_b: Vec4,
    pub exposure: Vec4,
}

pub(super) struct LightSet {
    pub name: String,
    pub uniform: GameLightUniform,
    pub level_light: Vec<u8>,
    pub local_lights: Vec<u8>,
    pub tone: ViewTone,
}

pub(super) fn load(big_root: &Path, id: Option<&ContentId>) -> Result<LightSet, String> {
    let content = GameContent::of(big_root);
    let default = VIEW_LIGHTING.parse::<ContentId>().map_err(|e| format!("{VIEW_LIGHTING}: {e}"))?;
    let preset = content.map_lighting(id.unwrap_or(&default)).map_err(|e| format!("lighting: {e:#}"))?;
    of_preset(preset)
}

#[cfg(feature = "preview-server")]
pub(super) fn load_studio(big_root: &Path) -> Result<LightSet, String> {
    let content = GameContent::of(big_root);
    let default = VIEW_LIGHTING.parse::<ContentId>().map_err(|e| format!("{VIEW_LIGHTING}: {e}"))?;
    let disc = content.disc_lighting(&default).map_err(|e| format!("lighting: {e:#}"))?;
    let mut set = of_preset(studio(disc))?;
    set.name = STUDIO_NAME.into();
    Ok(set)
}

#[cfg(feature = "preview-server")]
pub const STUDIO_NAME: &str = "studio";

// PORT(choice): the preview server's `studio` light is the disc's `default_lighting` (the views' preset, key 0.5,
// globalLightingMult 40) with its five light colours greyed at equal luminance — rampColor0 (1.0, 0.88, 0.70) the warm
// lit side, rampColor1 and rampColor2 the shade and bounce, dirLight_Colour the key and globalSpecularColour — and its
// fog's amount (fog_data.w) 0, so a material shows its own colours under a light of the same strength, direction and
// tone as a view's; the console had no preview scene (the Workbench asks for a neutral light).
#[cfg(feature = "preview-server")]
pub(super) const STUDIO_GREYED: [&str; 5] =
    ["rampColor0", "rampColor1", "rampColor2", "dirLight_Colour", "globalSpecularColour"];

#[cfg(feature = "preview-server")]
pub(super) fn studio(mut p: LightingPreset) -> LightingPreset {
    for name in STUDIO_GREYED {
        if let Some(v) = p.vectors.get_mut(name) {
            let y = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
            (v[0], v[1], v[2]) = (y, y, y);
        }
    }
    if let Some(f) = p.vectors.get_mut("fog_data") {
        f[3] = 0.0;
    }
    p
}

fn of_preset(preset: LightingPreset) -> Result<LightSet, String> {
    let tone = tone(&preset)?;
    let d = Directions::of(&preset);
    if ![d.sun, d.sun_offset, d.bounce, d.fill, d.rim_offset_dir].iter().all(|v| v.is_finite()) {
        return Err(format!("lighting {}: its directions are not finite", preset.name));
    }
    let uniform = GameLightUniform::of_preset(&preset, &d);
    Ok(LightSet {
        name: preset.name.clone(),
        uniform,
        level_light: level_light_bytes(&preset, &d),
        local_lights: ssx_bevy_render::lighting::local::unlit_buffer(&uniform),
        tone,
    })
}

// PORT(choice): 3.0, the luminance a ride's chain adapts to on a day preset: Whitehorn drop 1's race (rockies0701,
// day_sunny_lighting) read back every 15 frames for 206 s, 1 774 reads, geometric mean 3.02, median 3.00 (10th-90th
// percentile 1.84-4.73). A view of one subject over a clear background has no picture to adapt to; the chain over it
// floors every texel at 1 and gives key / 1. Measured with a suit of flat colours (mid red, mid grey, white) in two
// views drawn over that ride, the same frame, each part's lit side taken as its brightest quarter of pixels (relative
// luminance Y): the ride's rider in its lit frames, adapted to 2.50 and 4.49, red 0.162 and 0.141 ((197, 62, 77) at
// 2.50), grey 0.497 and 0.384, white 0.98 and 0.93. At key / 1 the view drew red 0.285, grey 0.70 under the ride's
// preset (`lighting = day_sunny_lighting`) and red 0.367 (254, 123, 117), grey 0.97 under `default_lighting`, the white
// clipped in both. At key / 3.0, under the ride's preset: red 0.153 (186, 63, 71), within the ride's and its hue; grey
// 0.309 and white 0.78, a sixth to two fifths darker (not isolated: a view has its preset's lights only, none of the
// level's). Under `default_lighting`: red 0.271 (235, 93, 98), grey 0.557, the white clipped, brighter and warmer by
// its preset, not its exposure (key 0.5 × globalLightingMult 40 against day_sunny's 0.4 × 35; fill, rim and rampColor0
// (1.0, 0.88, 0.70) against (0.81, 0.84, 0.90)). A view under any other preset takes the same 3.0 (only the day preset
// was measured). The console had no 3-D rider in its menus to take an exposure from: they showed the 408
// `riderPortraitsLarge` pictures (88 × 256 DXT3, drawn 1:1; the executable's one rider-picture string
// `assets/riderPortraitsLarge/elise.dds`), its front end's presets (the globe's 0x778F96FE) hold no key light, and the
// animation library's `ActorPreviewControllerAsset` / `ActorPreviewDofScale` (names registered at 0x8353FE88 and
// 0x8353CC70 beside the IK tags and rig ops) have no instance in any of the disc's 92 `.cba` bundles.
const VIEW_LAVG: f32 = 3.0;

fn tone(p: &LightingPreset) -> Result<ViewTone, String> {
    let f = |n: &str| p.float(n).unwrap_or(0.0);
    let curve = [
        f("toneMappingShoulderStrength"),
        f("toneMappingLinearStrength"),
        f("toneMappingLinearAngle"),
        f("toneMappingToeStrength"),
        f("toneMappingToeNumerator"),
        f("toneMappingToeDenominator"),
    ];
    let [a, b, c, d, e, fd] = curve;
    let white = hable(f("toneMappingLinearWhite"), curve);
    let tone = ViewTone {
        hable_a: Vec4::new(a, b, b * c, d * e),
        hable_b: Vec4::new(d * fd, e / fd, 1.0 / white, 0.0),
        exposure: Vec4::new(f("globalLightingMult"), f("dynamicExposureKeyValue") / VIEW_LAVG, 0.0, 0.0),
    };
    let finite = [tone.hable_a, tone.hable_b, tone.exposure].iter().all(|v| v.is_finite());
    if !(finite && white > 0.0 && tone.exposure.x >= 0.0 && tone.exposure.y >= 0.0) {
        return Err(format!("lighting {}: its tone curve maps the white to {white}, not a positive number", p.name));
    }
    Ok(tone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(white: f32) -> LightingPreset {
        let mut p = LightingPreset { name: "default_lighting".into(), ..Default::default() };
        for (k, v) in [
            ("toneMappingShoulderStrength", 0.22),
            ("toneMappingLinearStrength", 0.3),
            ("toneMappingLinearAngle", 0.1),
            ("toneMappingToeStrength", 0.2),
            ("toneMappingToeNumerator", 0.01),
            ("toneMappingToeDenominator", 0.3),
            ("toneMappingLinearWhite", white),
            ("globalLightingMult", 40.0),
            ("dynamicExposureKeyValue", 0.5),
        ] {
            p.floats.insert(k.into(), v);
        }
        p
    }

    #[test]
    fn the_exposure_is_the_key_over_the_view_lavg() {
        let t = tone(&preset(3.0)).expect("the disc's curve");
        assert_eq!(t.exposure, Vec4::new(40.0, 0.5 / VIEW_LAVG, 0.0, 0.0));
        assert!((t.hable_b.z * hable(3.0, [0.22, 0.3, 0.1, 0.2, 0.01, 0.3]) - 1.0).abs() < 1e-6);
    }

    #[cfg(feature = "preview-server")]
    #[test]
    fn the_studio_light_greys_the_colours_at_their_luminance_and_drops_the_fog() {
        let mut p = preset(3.0);
        p.vectors.insert("rampColor0".into(), [1.0, 0.88, 0.70, 1.0]);
        p.vectors.insert("dirLight_Colour".into(), [0.5, 0.5, 0.5, 2.0]);
        p.vectors.insert("fog_data".into(), [10.0, 500.0, 1.0, 0.6]);
        let s = studio(p.clone());
        let y = 0.2126 + 0.7152 * 0.88 + 0.0722 * 0.70;
        let c0 = s.vectors["rampColor0"];
        assert!(c0[..3].iter().all(|c| (c - y).abs() < 1e-6) && c0[3] == 1.0);
        let key = s.vectors["dirLight_Colour"];
        assert!(key[..3].iter().all(|c| (c - 0.5).abs() < 1e-6) && key[3] == 2.0);
        assert_eq!(s.vectors["fog_data"], [10.0, 500.0, 1.0, 0.0]);
        assert_eq!(s.floats, p.floats);
        assert!(!s.vectors.contains_key("rampColor1"));
    }

    #[test]
    fn a_curve_without_a_positive_white_is_refused() {
        assert!(tone(&preset(-1.0)).is_err());
        assert!(tone(&preset(f32::NAN)).is_err());
        assert!(tone(&preset(f32::INFINITY)).is_err());
    }
}
