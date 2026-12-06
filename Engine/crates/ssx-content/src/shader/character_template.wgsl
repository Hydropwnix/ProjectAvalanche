fn part_at(part_mask: texture_2d<f32>, uv: vec2<f32>) -> u32 {
    let size = vec2<f32>(textureDimensions(part_mask, 0));
    let texel = vec2<i32>(min(floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * size), size - 1.0));
    let red = textureLoad(part_mask, texel, 0).r * 255.0;
    return u32(clamp(round(red / 32.0), 0.0, 8.0));
}

fn apply(s: Surface, look: Look, k: u32) -> Surface {
    var out = s;
    let colour = look.colour[k];
    if colour.a > 0.5 {
        let shade = 2.0 * dot(s.base_color.rgb, vec3<f32>(0.299, 0.587, 0.114));
        out.base_color = vec4<f32>(saturate(colour.rgb * shade), s.base_color.a);
    }
    let finish = look.finish[k];
    if finish.w > 0.5 {
        out.specular_intensity = finish.x;
        out.eccentricity = finish.y;
        out.rim = finish.z;
    }
    let glow = look.glow[k];
    let flags = u32(round(glow.w));
    if (flags & 1u) != 0u {
        out.glow = vec4<f32>(glow.rgb, select(0.0, 1.0, (flags & 4u) != 0u));
        if (flags & 2u) != 0u {
            out.glow_mult = 1.0;
        }
        if k > 0u {
            out.base_color.a = 1.0;
        }
    }
    return out;
}

fn surface(
    input: SurfaceIn,
    base: Surface,
    look: Look,
    diffuse: texture_2d<f32>,
    diffuse_sampler: sampler,
    normal_map: texture_2d<f32>,
    specular_map: texture_2d<f32>,
    part_mask: texture_2d<f32>,
    map_sampler: sampler,
) -> Surface {
    var out = apply(base, look, 0u);
    if look.info.y > 0.5 {
        let part = part_at(part_mask, input.uv);
        if part > 0u && f32(part) <= look.info.x {
            out = apply(out, look, part);
        }
    }
    return out;
}

fn vertex_offset(input: VertexIn) -> vec3<f32> {
    return vec3<f32>(0.0);
}
