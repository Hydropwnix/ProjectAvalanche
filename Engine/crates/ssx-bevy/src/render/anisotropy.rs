use std::sync::atomic::{AtomicU16, Ordering};

use anyhow::Result;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{Sampler, SamplerDescriptor};
use bevy::render::renderer::{RenderAdapter, RenderDevice};
use ssx_assets::port_options::AnisotropicFiltering;

use crate::render::fx_states::SamplerStates;

static SAMPLES: AtomicU16 = AtomicU16::new(1);

pub fn set(level: AnisotropicFiltering) {
    SAMPLES.store(level.samples(), Ordering::Relaxed);
}

pub fn supported(adapter: &RenderAdapter) -> bool {
    adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING)
}

// PORT(choice): which samplers the player's level reaches: those of the surfaces' textures (the terrain, the placed
// objects, the riders and their ghosts, the geotags, the markings projected onto the snow, the mid-ground's mountains
// and waves) whose magnification, minification and mip filters are all linear. One that steps between texels or mip
// levels (the snow's sparkle) keeps the game's states: wgpu takes no ratio above 1 on it, and a linear filter in the
// place of the nearest one would change the picture the effect asks for. The sky, the reflection cube, the snow
// tracks' tiles, the shadow maps, the post chain, the particles and the menus never get one. The console filtered
// none of them anisotropically.
fn finer(game: ImageSamplerDescriptor, samples: u16) -> ImageSamplerDescriptor {
    let linear = [game.mag_filter, game.min_filter, game.mipmap_filter].iter().all(|f| *f == ImageFilterMode::Linear);
    if samples <= 1 || !linear {
        return game;
    }
    ImageSamplerDescriptor { anisotropy_clamp: game.anisotropy_clamp.max(samples), ..game }
}

impl SamplerStates {
    pub fn surface_sampler(&self) -> Result<ImageSampler> {
        Ok(ImageSampler::Descriptor(finer(self.descriptor()?, SAMPLES.load(Ordering::Relaxed))))
    }
}

pub struct SurfaceSampler {
    label: &'static str,
    game: ImageSamplerDescriptor,
    samples: u16,
    sampler: Sampler,
}

impl SurfaceSampler {
    pub fn new(device: &RenderDevice, label: &'static str, game: ImageSamplerDescriptor) -> Self {
        let samples = SAMPLES.load(Ordering::Relaxed);
        let sampler = Self::make(device, label, &game, samples);
        Self { label, game, samples, sampler }
    }

    fn make(device: &RenderDevice, label: &'static str, game: &ImageSamplerDescriptor, samples: u16) -> Sampler {
        device.create_sampler(&SamplerDescriptor { label: Some(label), ..finer(game.clone(), samples).as_wgpu() })
    }

    pub fn now(&mut self, device: &RenderDevice) -> Sampler {
        let samples = SAMPLES.load(Ordering::Relaxed);
        if samples != self.samples {
            self.sampler = Self::make(device, self.label, &self.game, samples);
            self.samples = samples;
        }
        self.sampler.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_formats::fxo::state;

    fn states(mag: u32, min: u32, mip: u32) -> SamplerStates {
        SamplerStates { address: [0; 3], mag, min, mip, lod_bias: -1.0, max_mip_level: 2, max_anisotropy: 1 }
    }

    #[test]
    fn a_level_adds_its_samples_to_a_trilinear_sampler_and_nothing_else() {
        let game = states(state::FILTER_LINEAR, state::FILTER_LINEAR, state::FILTER_LINEAR).descriptor().unwrap();
        assert_eq!(game.anisotropy_clamp, 1);
        assert_eq!(finer(game.clone(), AnisotropicFiltering::Off.samples()), game);
        for level in &AnisotropicFiltering::ALL[1..] {
            let d = finer(game.clone(), level.samples());
            assert_eq!(d.anisotropy_clamp, level.samples());
            assert_eq!(ImageSamplerDescriptor { anisotropy_clamp: 1, ..d }, game);
        }
    }

    #[test]
    fn a_sampler_with_a_nearest_filter_stays_the_games() {
        let (l, p, none) = (state::FILTER_LINEAR, state::FILTER_POINT, state::FILTER_NONE);
        for (mag, min, mip) in [(p, l, l), (l, p, l), (l, l, p), (p, p, p), (l, l, none), (p, p, none)] {
            let game = states(mag, min, mip).descriptor().unwrap();
            for level in AnisotropicFiltering::ALL {
                assert_eq!(finer(game.clone(), level.samples()), game, "{mag} {min} {mip} at {level}");
            }
        }
    }

    #[test]
    fn only_a_surfaces_sampler_gets_the_players_level() {
        let game = states(state::FILTER_LINEAR, state::FILTER_LINEAR, state::FILTER_LINEAR);
        let ratio = |s: ImageSampler| match s {
            ImageSampler::Descriptor(d) => d.anisotropy_clamp,
            ImageSampler::Default => 0,
        };
        set(AnisotropicFiltering::X16);
        let at_16 = [game.image_sampler(), game.surface_sampler()].map(|s| ratio(s.unwrap()));
        set(AnisotropicFiltering::Off);
        let off = [game.image_sampler(), game.surface_sampler()].map(|s| ratio(s.unwrap()));
        assert_eq!((at_16, off), ([1, 16], [1, 1]));
    }

    #[test]
    fn an_effects_own_ratio_is_not_lowered() {
        let (l, a) = (state::FILTER_LINEAR, state::FILTER_ANISOTROPIC);
        let game = SamplerStates { max_anisotropy: 8, ..states(a, a, l) }.descriptor().unwrap();
        assert_eq!(game.anisotropy_clamp, 8);
        let at = |level: AnisotropicFiltering| finer(game.clone(), level.samples()).anisotropy_clamp;
        assert_eq!(AnisotropicFiltering::ALL.map(at), [8, 8, 8, 8, 16]);
    }
}
