use ssx_assets::texture_slots as slots;
use ssx_content::texture::{BlockFormat, Sampling};

use crate::render::terrain::look::SnowType;
use crate::render::terrain::textures::{Texels, block_format};
use crate::rider::material::CharacterShading;

#[test]
fn the_upload_takes_the_blocks_the_shared_rule_says() {
    let formats =
        [BlockFormat::Bc1, BlockFormat::Bc2, BlockFormat::Bc3, BlockFormat::Bc4, BlockFormat::Bc5, BlockFormat::Bc7];
    for f in formats {
        assert_eq!(block_format(f, Texels::Linear).is_some(), slots::uploads_blocks(f, Sampling::Texels), "{f:?}");
        assert_eq!(block_format(f, Texels::NormalXy).is_some(), slots::uploads_blocks(f, Sampling::NormalXy), "{f:?}");
    }
    assert_eq!(Texels::Linear.format(), bevy::render::render_resource::TextureFormat::Rgba8Unorm);
    assert_eq!(slots::raw_format(Sampling::Texels), "RGBA8");
    assert_eq!(Texels::NormalXy.format(), bevy::render::render_resource::TextureFormat::Rg8Unorm);
    assert_eq!(slots::raw_format(Sampling::NormalXy), "RG8");
}

#[test]
fn the_terrain_s_snow_layers_and_the_rider_s_effects_are_the_shared_lists() {
    assert_eq!(SnowType::LAYERS.map(SnowType::name), slots::TERRAIN_SNOW_LAYERS);
    for e in slots::CHARACTER_EFFECTS {
        assert!(CharacterShading::of(e).is_some(), "{e}");
    }
    for e in ["object_default.fx", slots::GHOST_EFFECT, slots::FOREGROUND_EFFECT] {
        assert!(CharacterShading::of(e).is_none(), "{e}");
    }
}
