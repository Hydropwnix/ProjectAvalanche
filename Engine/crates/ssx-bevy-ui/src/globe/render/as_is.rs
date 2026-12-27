use std::collections::HashMap;

use bevy::prelude::*;
use bevy::render::render_resource::*;
use bevy::render::renderer::RenderDevice;

use super::upload::target_texture;
use super::{DEPTH_FORMAT, HDR_FORMAT};

// PORT(choice): a background of the player's switched off grading (`content.setGraded(id, false)`, only by the package
// whose override fills the slot `ava:movie/fe_background` or the texture `fe_background`, ended with that override) is
// drawn as its texels are: the backdrop pass draws it into a texture of its own; the frame behind the globe's layer
// (mid-ground, earth, halo) is cleared to black, and that layer alone goes through the tone map, FXAA and post-FX (its
// exposure and bloom from the layer: a picture at backGroundIntensity 1 with texels at most 1 adds log2(max(luma, 1)) =
// 0 to the exposure's average anyway); a second frame cleared to s = sqrt(globalLightingMult) (as float16) with the
// same layer gives, per channel, the share of the picture each blend lets through, T = (W² − L²) / s² (1 where no
// layer is drawn, 0 on the mid-ground and inside the earth's disc), the waves' and clouds' blends multiplying it by
// their factor on the frame; the view is G + T·(B − G₀) (G the graded layer, G₀ black graded at the pixel, B the
// texel). Without the switch, and for the disc's background, the pass is the game's unchanged. The console graded the
// whole frame (main.scrape RenderScene_Mono: the Sky bin and RenderGlobe into the HDR frame, then HDRToneMap,
// RenderAA, RenderPostFX) and had no backgrounds of the player's.
pub(super) struct AsIsTargets {
    pub(super) size: UVec2,
    pub(super) white: Texture,
    pub(super) white_view: TextureView,
    pub(super) picture: Texture,
    pub(super) picture_view: TextureView,
    pub(super) through: Texture,
    pub(super) through_view: TextureView,
    pub(super) depth_view: TextureView,
}

pub(super) fn targets(device: &RenderDevice, size: UVec2) -> AsIsTargets {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC;
    let view = |t: &Texture| t.create_view(&TextureViewDescriptor::default());
    let white = target_texture(device, "ssx_globe_as_is_white", size, HDR_FORMAT, usage);
    let picture = target_texture(device, "ssx_globe_as_is_picture", size, HDR_FORMAT, usage);
    let through = target_texture(device, "ssx_globe_as_is_through", size, HDR_FORMAT, usage);
    let depth = device.create_texture(&TextureDescriptor {
        label: Some("ssx_globe_as_is_depth"),
        size: Extent3d { width: size.x.max(1), height: size.y.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    AsIsTargets {
        size,
        white_view: view(&white),
        white,
        picture_view: view(&picture),
        picture,
        through_view: view(&through),
        through,
        depth_view: view(&depth),
    }
}

pub(super) fn level(global_lighting_mult: f32) -> [f32; 4] {
    let z = if global_lighting_mult.is_finite() && global_lighting_mult > 0.0 { global_lighting_mult } else { 1.0 };
    let s = f16_round(z.clamp(1.0e-6, 1.0e6).sqrt());
    [s, s * s, 0.0, 0.0]
}

fn f16_round(x: f32) -> f32 {
    let bits = x.to_bits();
    let dropped = bits & 0x1FFF;
    let kept = bits & !0x1FFF;
    let half = 0x1000;
    let up = dropped > half || (dropped == half && kept & 0x2000 != 0);
    f32::from_bits(if up { kept + 0x2000 } else { kept })
}

pub(super) struct AsIsPipelines {
    pub(super) through_layout: BindGroupLayoutDescriptor,
    pub(super) composite_layout: BindGroupLayoutDescriptor,
    pub(super) through: CachedRenderPipelineId,
    pub(super) wave: CachedRenderPipelineId,
    pub(super) cloud_composite: CachedRenderPipelineId,
    pub(super) composite: HashMap<TextureFormat, CachedRenderPipelineId>,
}

pub(super) struct Ready {
    pub(super) through_p: RenderPipeline,
    pub(super) wave_p: Option<RenderPipeline>,
    pub(super) cloud_p: Option<RenderPipeline>,
    pub(super) composite_p: RenderPipeline,
    pub(super) through_group: BindGroup,
    pub(super) composite_group: BindGroup,
}

pub(super) struct Inputs<'a> {
    pub(super) hdr: &'a TextureView,
    pub(super) ldr_aa: &'a TextureView,
    pub(super) bloom: &'a TextureView,
    pub(super) lut: &'a TextureView,
    pub(super) post_uniform: &'a Buffer,
    pub(super) level_uniform: &'a Buffer,
    pub(super) clamp_linear: &'a Sampler,
}

pub(super) fn ready(
    device: &RenderDevice,
    cache: &PipelineCache,
    p: &AsIsPipelines,
    format: TextureFormat,
    a: &AsIsTargets,
    i: &Inputs,
) -> Option<Ready> {
    let get = |id: CachedRenderPipelineId| cache.get_render_pipeline(id).cloned();
    let through_p = get(p.through)?;
    let composite_p = p.composite.get(&format).and_then(|id| get(*id))?;
    let through_group = device.create_bind_group(
        "ssx_globe_as_is_through",
        &cache.get_bind_group_layout(&p.through_layout),
        &BindGroupEntries::with_indices(((1, i.hdr), (8, i.level_uniform.as_entire_binding()), (9, &a.white_view))),
    );
    let composite_group = device.create_bind_group(
        "ssx_globe_as_is_composite",
        &cache.get_bind_group_layout(&p.composite_layout),
        &BindGroupEntries::with_indices((
            (0, i.post_uniform.as_entire_binding()),
            (1, i.ldr_aa),
            (5, i.clamp_linear),
            (6, i.bloom),
            (7, i.lut),
            (10, &a.through_view),
            (11, &a.picture_view),
        )),
    );
    Some(Ready {
        through_p,
        wave_p: get(p.wave),
        cloud_p: get(p.cloud_composite),
        composite_p,
        through_group,
        composite_group,
    })
}

pub(super) fn clear(encoder: &mut CommandEncoder, label: &'static str, view: &TextureView, colour: [f32; 4]) {
    let [r, g, b, a] = colour;
    let attachment = [Some(RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: Operations { load: LoadOp::Clear(LinearRgba::new(r, g, b, a).into()), store: StoreOp::Store },
    })];
    drop(encoder.begin_render_pass(&super::color_desc(label, &attachment)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_is_a_float16_near_the_multipliers_root() {
        let half = |x: f32| {
            let b = x.to_bits();
            b & 0x1FFF == 0 && (-14..=15).contains(&(((b >> 23) & 0xFF) as i32 - 127))
        };
        for z in [1.0, 1.25, 0.6, 2.0, 3.7, 0.01, 40.0] {
            let [s, s2, ..] = level(z);
            assert!(half(s), "{z}: {s}");
            assert!((s - z.sqrt()).abs() <= z.sqrt() / 1024.0, "{z}: {s}");
            assert_eq!(s2, s * s);
        }
        assert_eq!(level(1.0)[0], 1.0);
        assert_eq!(f16_round(f32::from_bits(0x3F80_1000)), 1.0);
        assert_eq!(f16_round(f32::from_bits(0x3F80_3000)), f32::from_bits(0x3F80_4000));
        assert_eq!(level(0.0)[0], 1.0);
        assert_eq!(level(f32::NAN)[0], 1.0);
    }
}
