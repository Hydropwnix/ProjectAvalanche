#[cfg(feature = "shader")]
mod analysis;
#[cfg(feature = "shader")]
mod check;
#[cfg(feature = "shader")]
pub mod interface;
pub mod look;
#[cfg(feature = "shader")]
mod terminate;

use std::collections::BTreeMap;

#[cfg(feature = "shader")]
pub use check::{check_composed, check_hook, defines_vertex_hook};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HookFamily {
    Object,
    Sky,
    Character,
    Terrain,
    Midground,
    Particles,
    Post,
    Ui,
    Globe,
    Ghost,
    Geotag,
    Ribbon,
}

pub const HOOK_FAMILIES: [HookFamily; 12] = [
    HookFamily::Object,
    HookFamily::Sky,
    HookFamily::Character,
    HookFamily::Terrain,
    HookFamily::Midground,
    HookFamily::Particles,
    HookFamily::Post,
    HookFamily::Ui,
    HookFamily::Globe,
    HookFamily::Ghost,
    HookFamily::Geotag,
    HookFamily::Ribbon,
];

pub const OBJECT_TYPES: &str = include_str!("object_types.wgsl");
pub const SKY_TYPES: &str = include_str!("sky_types.wgsl");
pub const CHARACTER_TYPES: &str = include_str!("character_types.wgsl");
pub const TERRAIN_TYPES: &str = include_str!("terrain_types.wgsl");
pub const MIDGROUND_TYPES: &str = include_str!("midground_types.wgsl");
pub const PARTICLES_TYPES: &str = include_str!("particles_types.wgsl");
pub const POST_TYPES: &str = include_str!("post_types.wgsl");
pub const UI_TYPES: &str = include_str!("ui_types.wgsl");
pub const GLOBE_TYPES: &str = include_str!("globe_types.wgsl");
pub const GHOST_TYPES: &str = include_str!("ghost_types.wgsl");
pub const GEOTAG_TYPES: &str = include_str!("geotag_types.wgsl");
pub const RIBBON_TYPES: &str = include_str!("ribbon_types.wgsl");
pub const OBJECT_TEMPLATE: &str = include_str!("object_template.wgsl");
pub const SKY_TEMPLATE: &str = include_str!("sky_template.wgsl");
pub const CHARACTER_TEMPLATE: &str = include_str!("character_template.wgsl");
pub const TERRAIN_TEMPLATE: &str = include_str!("terrain_template.wgsl");
pub const MIDGROUND_TEMPLATE: &str = include_str!("midground_template.wgsl");
pub const PARTICLES_TEMPLATE: &str = include_str!("particles_template.wgsl");
pub const POST_TEMPLATE: &str = include_str!("post_template.wgsl");
pub const UI_TEMPLATE: &str = include_str!("ui_template.wgsl");
pub const GLOBE_TEMPLATE: &str = include_str!("globe_template.wgsl");
pub const GHOST_TEMPLATE: &str = include_str!("ghost_template.wgsl");
pub const GEOTAG_TEMPLATE: &str = include_str!("geotag_template.wgsl");
pub const RIBBON_TEMPLATE: &str = include_str!("ribbon_template.wgsl");
pub const OBJECT_IDENTITY: &str = include_str!("object_identity.wgsl");
pub const SKY_IDENTITY: &str = include_str!("sky_identity.wgsl");
pub const CHARACTER_IDENTITY: &str = include_str!("character_identity.wgsl");
pub const TERRAIN_IDENTITY: &str = include_str!("terrain_identity.wgsl");
pub const MIDGROUND_IDENTITY: &str = include_str!("midground_identity.wgsl");
pub const PARTICLES_IDENTITY: &str = include_str!("particles_identity.wgsl");
pub const POST_IDENTITY: &str = include_str!("post_identity.wgsl");
pub const UI_IDENTITY: &str = include_str!("ui_identity.wgsl");
pub const GLOBE_IDENTITY: &str = include_str!("globe_identity.wgsl");
pub const GHOST_IDENTITY: &str = include_str!("ghost_identity.wgsl");
pub const GEOTAG_IDENTITY: &str = include_str!("geotag_identity.wgsl");
pub const RIBBON_IDENTITY: &str = include_str!("ribbon_identity.wgsl");

pub const INTERFACE_TYPES: [&str; 3] = ["SurfaceIn", "Surface", "VertexIn"];
pub const SURFACE_TYPES: [&str; 2] = ["SurfaceIn", "Surface"];

impl HookFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            HookFamily::Object => "object",
            HookFamily::Sky => "sky",
            HookFamily::Character => "character",
            HookFamily::Terrain => "terrain",
            HookFamily::Midground => "midground",
            HookFamily::Particles => "particles",
            HookFamily::Post => "post",
            HookFamily::Ui => "ui",
            HookFamily::Globe => "globe",
            HookFamily::Ghost => "ghost",
            HookFamily::Geotag => "geotag",
            HookFamily::Ribbon => "ribbon",
        }
    }

    pub fn parse(name: &str) -> Option<HookFamily> {
        HOOK_FAMILIES.into_iter().find(|f| f.as_str() == name)
    }

    pub fn identity(self) -> &'static str {
        match self {
            HookFamily::Object => OBJECT_IDENTITY,
            HookFamily::Sky => SKY_IDENTITY,
            HookFamily::Character => CHARACTER_IDENTITY,
            HookFamily::Terrain => TERRAIN_IDENTITY,
            HookFamily::Midground => MIDGROUND_IDENTITY,
            HookFamily::Particles => PARTICLES_IDENTITY,
            HookFamily::Post => POST_IDENTITY,
            HookFamily::Ui => UI_IDENTITY,
            HookFamily::Globe => GLOBE_IDENTITY,
            HookFamily::Ghost => GHOST_IDENTITY,
            HookFamily::Geotag => GEOTAG_IDENTITY,
            HookFamily::Ribbon => RIBBON_IDENTITY,
        }
    }

    pub fn template(self) -> &'static str {
        match self {
            HookFamily::Object => OBJECT_TEMPLATE,
            HookFamily::Sky => SKY_TEMPLATE,
            HookFamily::Character => CHARACTER_TEMPLATE,
            HookFamily::Terrain => TERRAIN_TEMPLATE,
            HookFamily::Midground => MIDGROUND_TEMPLATE,
            HookFamily::Particles => PARTICLES_TEMPLATE,
            HookFamily::Post => POST_TEMPLATE,
            HookFamily::Ui => UI_TEMPLATE,
            HookFamily::Globe => GLOBE_TEMPLATE,
            HookFamily::Ghost => GHOST_TEMPLATE,
            HookFamily::Geotag => GEOTAG_TEMPLATE,
            HookFamily::Ribbon => RIBBON_TEMPLATE,
        }
    }

    pub fn types(self) -> &'static str {
        match self {
            HookFamily::Object => OBJECT_TYPES,
            HookFamily::Sky => SKY_TYPES,
            HookFamily::Character => CHARACTER_TYPES,
            HookFamily::Terrain => TERRAIN_TYPES,
            HookFamily::Midground => MIDGROUND_TYPES,
            HookFamily::Particles => PARTICLES_TYPES,
            HookFamily::Post => POST_TYPES,
            HookFamily::Ui => UI_TYPES,
            HookFamily::Globe => GLOBE_TYPES,
            HookFamily::Ghost => GHOST_TYPES,
            HookFamily::Geotag => GEOTAG_TYPES,
            HookFamily::Ribbon => RIBBON_TYPES,
        }
    }

    pub fn interface(self) -> &'static [&'static str] {
        match self {
            HookFamily::Object | HookFamily::Sky | HookFamily::Midground => &INTERFACE_TYPES,
            HookFamily::Character => &["SurfaceIn", "Surface", "Look", "VertexIn"],
            HookFamily::Terrain
            | HookFamily::Particles
            | HookFamily::Post
            | HookFamily::Ui
            | HookFamily::Globe
            | HookFamily::Ghost
            | HookFamily::Geotag
            | HookFamily::Ribbon => &SURFACE_TYPES,
        }
    }

    pub fn has_vertex(self) -> bool {
        matches!(self, HookFamily::Object | HookFamily::Sky | HookFamily::Character | HookFamily::Midground)
    }

    pub fn may_discard(self) -> bool {
        matches!(self, HookFamily::Object | HookFamily::Sky | HookFamily::Character)
    }

    pub fn surface_signature(self) -> &'static str {
        match self {
            HookFamily::Object => {
                "fn surface(input: SurfaceIn, base: Surface, diffuse: texture_2d<f32>, diffuse_sampler: sampler, \
                 normal_map: texture_2d<f32>, specular_map: texture_2d<f32>, map_sampler: sampler) -> Surface"
            }
            HookFamily::Sky => {
                "fn surface(input: SurfaceIn, base: Surface, sky_texture: texture_2d<f32>, sky_sampler: sampler) \
                 -> Surface"
            }
            HookFamily::Character => {
                "fn surface(input: SurfaceIn, base: Surface, look: Look, diffuse: texture_2d<f32>, \
                 diffuse_sampler: sampler, normal_map: texture_2d<f32>, specular_map: texture_2d<f32>, \
                 part_mask: texture_2d<f32>, map_sampler: sampler) -> Surface"
            }
            HookFamily::Terrain => {
                "fn surface(input: SurfaceIn, base: Surface, base_diffuse_1: texture_2d<f32>, base_normal_1: \
                 texture_2d<f32>, base_diffuse_2: texture_2d<f32>, base_normal_2: texture_2d<f32>, snow_normal: \
                 texture_2d_array<f32>, scatter_normal: texture_2d<f32>, terrain_sampler: sampler) -> Surface"
            }
            HookFamily::Midground => {
                "fn surface(input: SurfaceIn, base: Surface, mask_texture: texture_2d<f32>, base_channel: \
                 texture_2d<f32>, red_channel: texture_2d<f32>, green_channel: texture_2d<f32>, ao_texture: \
                 texture_2d<f32>, normal_texture: texture_2d<f32>, mg_sampler: sampler) -> Surface"
            }
            HookFamily::Particles => {
                "fn surface(input: SurfaceIn, base: Surface, particle_texture: texture_2d<f32>, particle_sampler: \
                 sampler) -> Surface"
            }
            HookFamily::Post => "fn surface(input: SurfaceIn, base: Surface) -> Surface",
            HookFamily::Ui => {
                "fn surface(input: SurfaceIn, base: Surface, paint_texture: texture_2d<f32>, paint_sampler: sampler) \
                 -> Surface"
            }
            HookFamily::Globe => {
                "fn surface(input: SurfaceIn, base: Surface, diffuse: texture_2d<f32>, relief: texture_2d<f32>, \
                 globe_sampler: sampler) -> Surface"
            }
            HookFamily::Ghost => {
                "fn surface(input: SurfaceIn, base: Surface, normal_map: texture_2d<f32>, map_sampler: sampler) \
                 -> Surface"
            }
            HookFamily::Geotag => {
                "fn surface(input: SurfaceIn, base: Surface, diffuse: texture_2d<f32>, diffuse_sampler: sampler) \
                 -> Surface"
            }
            HookFamily::Ribbon => "fn surface(input: SurfaceIn, base: Surface) -> Surface",
        }
    }
}

pub const SHADER_KEY: &str = "shader";

pub fn check_hook_file(file: &str) -> Result<(), String> {
    crate::path::check_package_path(file, false).map_err(|e| e.to_string())?;
    if !file.to_ascii_lowercase().ends_with(".wgsl") {
        return Err(format!("{}: a .wgsl file", ssx_core::text::quoted(file)));
    }
    Ok(())
}

pub fn record_hook_file(v: &toml::Value) -> Result<String, String> {
    let file = v.as_str().ok_or("shader: the package path of a .wgsl file")?;
    check_hook_file(file).map_err(|e| format!("shader: {e}"))?;
    Ok(file.to_string())
}

pub const VERTEX_SIGNATURE: &str = "fn vertex_offset(input: VertexIn) -> vec3<f32>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_trips: u64,
    pub max_operations: u64,
    pub max_texture_reads: u64,
    pub max_frame_bytes: u64,
    pub max_value_bytes: u64,
}

pub const WGSL_FUNCTION_MEMORY: u64 = 8192;

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_bytes: 64 << 10,
            max_trips: 256,
            max_operations: 32_768,
            max_texture_reads: 64,
            max_frame_bytes: 2048,
            max_value_bytes: 2048,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub operations: u64,
    pub texture_reads: u64,
    pub frame_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub family: HookFamily,
    pub surface: Option<Cost>,
    pub vertex: Option<Cost>,
}

impl Accepted {
    pub fn max(&self, other: &Accepted) -> Accepted {
        let pick = |a: Option<Cost>, b: Option<Cost>| match (a, b) {
            (Some(a), Some(b)) => Some(Cost {
                operations: a.operations.max(b.operations),
                texture_reads: a.texture_reads.max(b.texture_reads),
                frame_bytes: a.frame_bytes.max(b.frame_bytes),
            }),
            (a, b) => a.or(b),
        };
        Accepted {
            family: self.family,
            surface: pick(self.surface, other.surface),
            vertex: pick(self.vertex, other.vertex),
        }
    }

    pub fn summary(&self) -> String {
        let one = |name: &str, c: &Option<Cost>| {
            c.map(|c| {
                format!(
                    "{name}: at most {} scalar operations, {} texture reads, {} bytes of function memory",
                    c.operations, c.texture_reads, c.frame_bytes
                )
            })
        };
        let parts: Vec<String> =
            [one("surface", &self.surface), one("vertex_offset", &self.vertex)].into_iter().flatten().collect();
        format!("{} family hooks, {}", self.family.as_str(), parts.join("; "))
    }
}

pub type Problem = (usize, usize, String);

pub const NOT_CHECKED: &str = "not checked: this program is built without the shader checker (the game, the launcher \
                               and the mod tools check shader hooks; a server refuses GPU code)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composed {
    pub accepted: Accepted,
    pub entry_frames: BTreeMap<String, u64>,
    pub entry_work: BTreeMap<String, u64>,
}

pub fn composed_source(imports: &[(&str, &[&str])], text: &str) -> String {
    let mut out = String::new();
    for (module, names) in imports {
        out.push_str(&format!("import {module}::{{{}}};\n", names.join(", ")));
    }
    out.push_str(text);
    out
}

#[cfg(all(test, feature = "shader"))]
mod tests;
#[cfg(all(test, feature = "shader"))]
mod tests_character;
#[cfg(all(test, feature = "shader"))]
mod tests_premises;
