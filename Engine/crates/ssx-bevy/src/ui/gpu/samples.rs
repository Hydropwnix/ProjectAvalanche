use bevy::render::render_resource::{TextureFormat, TextureFormatFeatureFlags, WgpuFeatures};
use bevy::render::renderer::{RenderAdapter, RenderDevice};
use ssx_assets::port_options::UiLevels;

use super::{STENCIL_FORMAT, UI_FORMAT};

pub fn offered(adapter: &RenderAdapter, device: &RenderDevice) -> UiLevels {
    let [color, stencil] = [UI_FORMAT, STENCIL_FORMAT].map(|f| usable(adapter, device, f));
    both(color, stencil)
}

fn usable(adapter: &RenderAdapter, device: &RenderDevice, format: TextureFormat) -> TextureFormatFeatureFlags {
    let below_webgpu =
        !adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::WEBGPU_TEXTURE_FORMAT_SUPPORT);
    if below_webgpu || device.features().contains(WgpuFeatures::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        adapter.get_texture_format_features(format).flags
    } else {
        format.guaranteed_format_features(device.features()).flags
    }
}

fn both(color: TextureFormatFeatureFlags, stencil: TextureFormatFeatureFlags) -> UiLevels {
    if !color.contains(TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE) {
        return UiLevels::NONE;
    }
    let has = |samples| color.sample_count_supported(samples) && stencil.sample_count_supported(samples);
    UiLevels { x2: has(2), x4: has(4), x8: has(8) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_needs_both_targets_and_the_resolve() {
        use TextureFormatFeatureFlags as F;
        let promised = [UI_FORMAT, STENCIL_FORMAT].map(|f| f.guaranteed_format_features(WgpuFeatures::empty()).flags);
        assert_eq!(both(promised[0], promised[1]), UiLevels { x4: true, ..UiLevels::NONE });
        let every = F::MULTISAMPLE_X2 | F::MULTISAMPLE_X4 | F::MULTISAMPLE_X8;
        assert_eq!(both(every | F::MULTISAMPLE_RESOLVE, every), UiLevels::ALL);
        assert_eq!(both(every, every), UiLevels::NONE);
        let no_8 = F::MULTISAMPLE_X2 | F::MULTISAMPLE_X4;
        assert_eq!(both(every | F::MULTISAMPLE_RESOLVE, no_8), UiLevels { x8: false, ..UiLevels::ALL });
        assert_eq!(both(F::MULTISAMPLE_RESOLVE, every), UiLevels::NONE);
    }
}
