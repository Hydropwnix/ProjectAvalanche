pub mod compose;
pub mod headless;
pub mod runtime;
pub mod sets;

use bevy::prelude::*;
use bevy::shader::Shader;
use ssx_content::shader::{HookFamily, composed_source};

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
    ]
}

#[derive(Resource)]
struct SupportModules {
    _handles: Vec<Handle<Shader>>,
}

pub struct HooksPlugin;

impl Plugin for HooksPlugin {
    fn build(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else { return };
        let handles =
            support_modules().into_iter().map(|(path, source)| shaders.add(Shader::from_wesl(source, path))).collect();
        app.insert_resource(SupportModules { _handles: handles });
        app.init_resource::<runtime::HookQueue>().add_systems(Update, (runtime::start, runtime::finish).chain());
    }
}
