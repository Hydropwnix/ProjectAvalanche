use ssx_content::material::{CHARACTER_TEXTURES, Family, OBJECT_TEXTURES};
use ssx_content::texture::{BlockFormat, Sampling, Want};
use ssx_formats::fxo::{Effect, Pass, RegisterSet};

pub use ssx_content::material::{
    AMB_OCCLUSION_TEXTURE, BASE_CHANNEL_TEXTURE, DIFFUSE_TEXTURE, GREEN_CHANNEL_TEXTURE, MASK_TEXTURE, NORMAL_TEXTURE,
    RED_CHANNEL_TEXTURE, SCATTER_NORMAL_MAP, SPARKLE_NORMAL_MAP, SPECULAR_TEXTURE,
};
pub const FE_PEAK_HIGHLIGHT_TEXTURE: &str = "fePeakHighlightTexture";
pub const RELIEF_TEXTURE: &str = "reliefTexture";

pub const SHADOW_EFFECT: &str = "object_shadow.fx";
pub const FOREGROUND_EFFECT: &str = "terrain_foreground.fx";
pub const FOREGROUND_TEXTURES: [&str; 5] = {
    let f = ssx_content::material::FOREGROUND_TEXTURES;
    [f[0], f[1], f[2], f[3], f[4]]
};
pub const ADVANCED_EFFECT: &str = "object_advanced.fx";
pub const PLAYER_BODY_EFFECT: &str = "player_body.fx";
pub const PLAYER_HAIR_EFFECT: &str = "player_hair.fx";
pub const PLAYER_EYE_EFFECT: &str = "player_eye.fx";
pub const PLAYER_APPAREL_EFFECT: &str = "player_apparel.fx";
pub const PLAYER_BOARD_EFFECT: &str = "player_board.fx";
pub const PLAYER_WINGSUIT_EFFECT: &str = "player_wingsuit.fx";
pub const PLAYER_SECONDARY_EFFECT: &str = "player_secondary.fx";
pub const CHARACTER_EFFECTS: [&str; 7] = [
    PLAYER_BODY_EFFECT,
    PLAYER_HAIR_EFFECT,
    PLAYER_EYE_EFFECT,
    PLAYER_APPAREL_EFFECT,
    PLAYER_BOARD_EFFECT,
    PLAYER_WINGSUIT_EFFECT,
    PLAYER_SECONDARY_EFFECT,
];
pub const GHOST_EFFECT: &str = "player_ghost.fx";
pub const GHOST_TEXTURE: &str = NORMAL_TEXTURE;
pub const TERRAIN_EFFECT: &str = "terrain_default.fx";
pub const TERRAIN_BASE_SURFACES: [[&str; 2]; 2] =
    [["baseSurface1DiffuseMap", "baseSurface1NormalMap"], ["baseSurface2DiffuseMap", "baseSurface2NormalMap"]];
pub const TERRAIN_SNOW_LAYERS: [&str; 6] = ["Windswept", "Crusty", "Wet", "Groomed", "Crud", "Powder"];
pub const MIDGROUND_EFFECT: &str = "terrain_midground.fx";
pub const MIDGROUND_TEXTURES: [&str; 6] = [
    NORMAL_TEXTURE,
    AMB_OCCLUSION_TEXTURE,
    MASK_TEXTURE,
    RED_CHANNEL_TEXTURE,
    GREEN_CHANNEL_TEXTURE,
    BASE_CHANNEL_TEXTURE,
];
pub const WAVE_EFFECT: &str = "terrain_oceanwave.fx";
pub const WAVE_TEXTURES: [&str; 3] = [NORMAL_TEXTURE, DIFFUSE_TEXTURE, SPECULAR_TEXTURE];
pub const FE_MIDGROUND_EFFECT: &str = "terrain_midground_fe.fx";
pub const FE_MIDGROUND_TEXTURES: [&str; 7] = [
    NORMAL_TEXTURE,
    AMB_OCCLUSION_TEXTURE,
    MASK_TEXTURE,
    RED_CHANNEL_TEXTURE,
    GREEN_CHANNEL_TEXTURE,
    BASE_CHANNEL_TEXTURE,
    FE_PEAK_HIGHLIGHT_TEXTURE,
];
pub const FE_WAVE_EFFECT: &str = "terrain_oceanwave_fe.fx";
pub const FE_WAVE_TEXTURES: [&str; 3] = [NORMAL_TEXTURE, DIFFUSE_TEXTURE, SPECULAR_TEXTURE];
pub const GLOBE_EFFECT: &str = "globe_default.fx";
pub const GLOBE_TEXTURES: [&str; 2] = [DIFFUSE_TEXTURE, RELIEF_TEXTURE];
pub const GEOTAG_EFFECT: &str = "object_geotag.fx";
pub const GEOTAG_TEXTURE: &str = DIFFUSE_TEXTURE;
pub const PRESET_CUBE: &str = "reflectCubeTexture";
pub const CLOUD_DENSITY_TEXTURE: &str = "cloudDensityTexture";
pub const CLOUD_DENSITY_NORMAL_TEXTURE: &str = "cloudDensityNormalTexture";
pub const DIR_LIGHT_TEXTURE: &str = "dirLightTexture";
pub const PRESET_PLANES: [&str; 3] = [CLOUD_DENSITY_TEXTURE, CLOUD_DENSITY_NORMAL_TEXTURE, DIR_LIGHT_TEXTURE];

pub const SNOW_NOISE: &str = "worlds/textures/snow_noise_displace";
pub const TOPOGRID_TEXTURE: &str = "postfx_pulse_grid";
pub const COLOUR_CUBE: &str = "postfx/textures/postfx_colourcube_base";
pub const LAUNCHER_LOGO_PATH: &str = "fe/views/bootlogo_i6";
pub const LAUNCHER_SPLASH_PATHS: [&str; 3] = [
    "frontend/textures/fe_splashscreen_eu",
    "frontend/textures/fe_splashscreen_na_eng",
    "frontend/textures/fe_splashscreen_na_fre",
];

pub fn terrain_snow_map(layer: &str) -> String {
    format!("{}NormalMap", layer.to_ascii_lowercase())
}

pub fn techniques(effect: &str) -> &'static [&'static str] {
    if effect == SHADOW_EFFECT {
        &["render_bc_shadowbuffer"]
    } else if effect == FOREGROUND_EFFECT {
        &["forward"]
    } else {
        &["prelight_gbuffer", "prelight_material", "forward"]
    }
}

pub fn object_slots(effect: &str) -> Vec<&'static str> {
    if effect == FOREGROUND_EFFECT {
        return Family::Foreground.textures().to_vec();
    }
    if CHARACTER_EFFECTS.contains(&effect) {
        return CHARACTER_TEXTURES.to_vec();
    }
    let advanced = effect == ADVANCED_EFFECT;
    OBJECT_TEXTURES.into_iter().filter(|t| advanced || ![SCATTER_NORMAL_MAP, SPARKLE_NORMAL_MAP].contains(t)).collect()
}

pub fn slot_want(param: &str) -> Want {
    if param == NORMAL_TEXTURE { Want::NORMAL } else { Want::PLANE }
}

pub fn sampler_slot(fx: &Effect, pass: &Pass, name: &str) -> Option<u16> {
    let shaders = [
        pass.pixel_shader.and_then(|i| fx.pixel_shaders.get(i)?.as_ref()),
        pass.vertex_shader.and_then(|i| fx.vertex_shaders.get(i)?.as_ref()),
    ];
    shaders
        .into_iter()
        .flatten()
        .flat_map(|s| &s.constants)
        .find_map(|c| (c.register_set == RegisterSet::Sampler && c.name == name).then_some(c.register_index))
}

pub fn samples(fx: &Effect, techniques: &[&str], param: &str) -> bool {
    let name = format!("{param}Sampler");
    techniques
        .iter()
        .any(|t| fx.technique(t).and_then(|t| t.passes.first()).is_some_and(|p| sampler_slot(fx, p, &name).is_some()))
}

pub fn uploads_blocks(format: BlockFormat, sampling: Sampling) -> bool {
    match sampling {
        Sampling::Texels => true,
        Sampling::NormalXy => format == BlockFormat::Bc5,
    }
}

pub fn upload_format(blocks: Option<BlockFormat>, base: (u32, u32), sampling: Sampling) -> &'static str {
    match blocks {
        Some(b) if uploads_blocks(b, sampling) && base.0.is_multiple_of(4) && base.1.is_multiple_of(4) => b.name(),
        _ => raw_format(sampling),
    }
}

pub fn raw_format(sampling: Sampling) -> &'static str {
    match sampling {
        Sampling::Texels => "RGBA8",
        Sampling::NormalXy => "RG8",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_object_reader_reads_each_family_s_slots() {
        assert_eq!(object_slots("object_default.fx"), ["diffuseTexture", "normalTexture", "specularTexture"]);
        assert_eq!(object_slots(ADVANCED_EFFECT).len(), 5);
        assert!(object_slots("player_apparel.fx").contains(&"ambOcclusionTexture"));
        assert!(!object_slots(FOREGROUND_EFFECT).contains(&"specularTexture"));
        assert_eq!(slot_want("normalTexture"), Want::NORMAL);
        assert_eq!(slot_want("specularTexture"), Want::PLANE);
        assert_eq!(techniques(SHADOW_EFFECT), ["render_bc_shadowbuffer"]);
        assert_eq!(techniques(FOREGROUND_EFFECT), ["forward"]);
        assert_eq!(
            object_slots(FOREGROUND_EFFECT),
            [
                "maskTexture",
                "baseChannelTexture",
                "redChannelTexture",
                "greenChannelTexture",
                "ambOcclusionTexture",
                "normalTexture"
            ]
        );
    }

    #[test]
    fn the_readers_effects_and_textures_are_the_families() {
        use crate::shaders::effect_stem;
        assert_eq!(CHARACTER_EFFECTS.map(effect_stem), Family::Character.effects());
        for e in [ADVANCED_EFFECT, SHADOW_EFFECT] {
            assert!(Family::Object.effects().contains(&effect_stem(e)), "{e}");
        }
        assert_eq!([effect_stem(FOREGROUND_EFFECT)], Family::Foreground.effects());
        assert_eq!([effect_stem(TERRAIN_EFFECT)], Family::Terrain.effects());
        assert_eq!([effect_stem(MIDGROUND_EFFECT)], Family::Midground.effects());
        let set = |l: &[&'static str]| l.iter().copied().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(set(&MIDGROUND_TEXTURES), set(Family::Midground.textures()));
        assert_eq!(set(&FE_MIDGROUND_TEXTURES[..6]), set(&MIDGROUND_TEXTURES));
        let foreground = Family::Foreground.textures();
        assert_eq!((&foreground[..5], foreground[5]), (&FOREGROUND_TEXTURES[..], NORMAL_TEXTURE));
    }

    #[test]
    fn the_terrain_names_its_snow_maps_in_lower_case() {
        let maps: Vec<String> = TERRAIN_SNOW_LAYERS.iter().map(|l| terrain_snow_map(l)).collect();
        assert_eq!(
            maps,
            [
                "windsweptNormalMap",
                "crustyNormalMap",
                "wetNormalMap",
                "groomedNormalMap",
                "crudNormalMap",
                "powderNormalMap"
            ]
        );
    }

    #[test]
    fn blocks_go_up_whole_and_in_a_format_the_sampling_takes() {
        assert_eq!(upload_format(Some(BlockFormat::Bc1), (64, 32), Sampling::Texels), "BC1");
        assert_eq!(upload_format(Some(BlockFormat::Bc1), (66, 32), Sampling::Texels), "RGBA8");
        assert_eq!(upload_format(Some(BlockFormat::Bc5), (64, 64), Sampling::NormalXy), "BC5");
        assert_eq!(upload_format(Some(BlockFormat::Bc3), (64, 64), Sampling::NormalXy), "RG8");
        assert_eq!(upload_format(None, (64, 64), Sampling::NormalXy), "RG8");
    }
}
