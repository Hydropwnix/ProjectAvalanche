pub mod closure;
pub mod compose;
pub mod follow;
pub mod runtime;
pub mod sets;

use bevy::prelude::*;
use bevy::shader::Shader;
use ssx_content::shader::{HookFamily, composed_source};

pub fn embed_shaders(app: &mut App) {
    crate::load_shader_library(app, "ssx_bevy/render/hooks/guard.wesl", include_bytes!("guard.wesl"));
}

pub fn support_modules() -> Vec<(String, String)> {
    use compose::hook_imports;
    let identity = |f: HookFamily| composed_source(hook_imports(f), f.identity());
    vec![
        ("embedded://ssx_bevy/render/objects/hook_types.wesl".into(), ssx_content::shader::OBJECT_TYPES.into()),
        ("embedded://ssx_bevy/render/sky/hook_types.wesl".into(), ssx_content::shader::SKY_TYPES.into()),
        ("embedded://ssx_bevy/rider/hook_types.wesl".into(), ssx_content::shader::CHARACTER_TYPES.into()),
        ("embedded://ssx_bevy/render/objects/hook.wesl".into(), identity(HookFamily::Object)),
        ("embedded://ssx_bevy/render/lighting/hook.wesl".into(), identity(HookFamily::Object)),
        ("embedded://ssx_bevy/render/sky/hook.wesl".into(), identity(HookFamily::Sky)),
        ("embedded://ssx_bevy/rider/hook.wesl".into(), identity(HookFamily::Character)),
        ("embedded://ssx_bevy/render/terrain/hook_types.wesl".into(), ssx_content::shader::TERRAIN_TYPES.into()),
        ("embedded://ssx_bevy/render/terrain/hook.wesl".into(), identity(HookFamily::Terrain)),
        (
            "embedded://ssx_bevy/render/sky/midground/hook_types.wesl".into(),
            ssx_content::shader::MIDGROUND_TYPES.into(),
        ),
        ("embedded://ssx_bevy/render/sky/midground/hook.wesl".into(), identity(HookFamily::Midground)),
        ("embedded://ssx_bevy/particles/render/hook_types.wesl".into(), ssx_content::shader::PARTICLES_TYPES.into()),
        ("embedded://ssx_bevy/particles/render/hook.wesl".into(), identity(HookFamily::Particles)),
        ("embedded://ssx_bevy/render/post/hook_types.wesl".into(), ssx_content::shader::POST_TYPES.into()),
        ("embedded://ssx_bevy/render/post/hook.wesl".into(), identity(HookFamily::Post)),
        ("embedded://ssx_bevy/ui/gpu/hook_types.wesl".into(), ssx_content::shader::UI_TYPES.into()),
        ("embedded://ssx_bevy/ui/gpu/hook.wesl".into(), identity(HookFamily::Ui)),
        ("embedded://ssx_bevy/rider/ghost/hook_types.wesl".into(), ssx_content::shader::GHOST_TYPES.into()),
        ("embedded://ssx_bevy/rider/ghost/hook.wesl".into(), identity(HookFamily::Ghost)),
        ("embedded://ssx_bevy/render/geotag/hook_types.wesl".into(), ssx_content::shader::GEOTAG_TYPES.into()),
        ("embedded://ssx_bevy/render/geotag/hook.wesl".into(), identity(HookFamily::Geotag)),
        ("embedded://ssx_bevy/render/ribbon/hook_types.wesl".into(), ssx_content::shader::RIBBON_TYPES.into()),
        ("embedded://ssx_bevy/render/ribbon/hook.wesl".into(), identity(HookFamily::Ribbon)),
        ("embedded://ssx_bevy/ui/globe/render/hook_types.wesl".into(), ssx_content::shader::GLOBE_TYPES.into()),
        ("embedded://ssx_bevy/ui/globe/render/hook.wesl".into(), identity(HookFamily::Globe)),
    ]
}

#[derive(Resource)]
struct SupportModules {
    _handles: Vec<Handle<Shader>>,
}

pub struct HooksPlugin {
    pub included_entries: compose::IncludedEntries,
}

impl Plugin for HooksPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<Assets<Shader>>() {
            return;
        }
        embed_shaders(app);
        let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
        let handles =
            support_modules().into_iter().map(|(path, source)| shaders.add(Shader::from_wesl(source, path))).collect();
        app.insert_resource(SupportModules { _handles: handles });
        app.insert_resource(runtime::HookQueue::new(self.included_entries))
            .add_systems(Update, (runtime::start, runtime::finish).chain());
    }
}

#[cfg(test)]
mod tests {
    fn guard() -> &'static str {
        include_str!("guard.wesl")
    }

    fn constant(name: &str) -> f32 {
        let guard = guard();
        let line = guard.lines().find(|l| l.starts_with(&format!("const {name}: f32 = "))).expect(name);
        line.trim_end_matches(';').rsplit(' ').next().and_then(|v| v.parse().ok()).expect(name)
    }

    #[test]
    fn the_guards_bounds_are_the_decoded_ones() {
        let largest_7e3 = 2f32.powi(7 - 3) * (1.0 + 127.0 / 128.0);
        assert_eq!(largest_7e3, 31.875);
        assert_eq!(constant("HDR_TARGET_MAX"), largest_7e3 * largest_7e3);
        assert_eq!(constant("HALF_MAX"), (2.0 - 2f32.powi(-10)) * 2f32.powi(15), "f16's largest finite value");
        assert_eq!(constant("OFFSET_REACH"), ssx_bevy_core::camera::GAME_FAR);
        use ssx_content::shader::look;
        assert_eq!(constant("ECCENTRICITY_MAX"), look::MAX_ECCENTRICITY);
        assert_eq!(constant("SPECULAR_INTENSITY_MAX"), look::MAX_SPECULAR);
        assert_eq!(constant("RIM_MAX"), look::MAX_RIM);
        assert_eq!(constant("GLOW_MAX"), look::MAX_GLOW);
        assert!(guard().contains("const EXPONENT: u32 = 0x7f800000u;"), "an f32's exponent bits");
    }
}
