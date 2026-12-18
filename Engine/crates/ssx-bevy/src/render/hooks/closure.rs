use std::collections::HashSet;
use std::sync::Arc;

use bevy::shader::{Shader, ShaderImport, Source};
use wesl::pass::{Visit, retarget_idents};
use wesl::syntax::{Ident, ImportContent, ModulePath, PathOrigin, TranslationUnit, TypeExpression};

pub fn registered_module(shader: &Shader) -> Option<ModulePath> {
    if !matches!(shader.source, Source::Wesl(_)) {
        return None;
    }
    match &shader.import_path {
        ShaderImport::Custom(name) => {
            let mut segments = name.split("::");
            let package = segments.next().filter(|s| !s.is_empty())?;
            let components = segments.map(|s| (!s.is_empty()).then(|| s.to_string())).collect::<Option<Vec<_>>>()?;
            Some(ModulePath::new(PathOrigin::Package(package.to_string()), components))
        }
        ShaderImport::AssetPath(path) => {
            let components: Vec<String> = path.split('/').filter(|c| !c.is_empty()).map(str::to_string).collect();
            (!components.is_empty()).then(|| ModulePath::new(PathOrigin::Absolute, components))
        }
    }
}

fn canonical(path: ModulePath) -> ModulePath {
    match &path.origin {
        PathOrigin::Package(p) if p.contains('/') => {
            let own = p.rsplit('/').next().unwrap_or(p).to_string();
            ModulePath::new(PathOrigin::Package(own), path.components)
        }
        _ => path,
    }
}

fn is_constants(path: &ModulePath) -> bool {
    path.origin == PathOrigin::Package("constants".into()) && path.components.is_empty()
}

struct Imported {
    ident: Ident,
    module: ModulePath,
    item: String,
}

fn imported(unit: &TranslationUnit, path: &ModulePath) -> Vec<Imported> {
    fn leaves(content: &ImportContent, module: ModulePath, out: &mut Vec<Imported>) {
        match content {
            ImportContent::Item(item) => {
                let ident = item.rename.as_ref().unwrap_or(&item.ident).clone();
                out.push(Imported { ident, module, item: item.ident.name().to_string() });
            }
            ImportContent::Collection(imports) => {
                for import in imports {
                    leaves(&import.content, module.clone().join(import.path.iter().cloned()), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for statement in &unit.imports {
        match &statement.path {
            Some(p) => leaves(&statement.content, path.join_path(p), &mut out),
            None => {
                if let ImportContent::Collection(imports) = &statement.content {
                    for import in imports {
                        let mut components = import.path.iter().cloned();
                        if let Some(package) = components.next() {
                            let module = ModulePath::new(PathOrigin::Package(package), components.collect());
                            leaves(&import.content, module, &mut out);
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn named_modules(path: &ModulePath, source: &str) -> HashSet<ModulePath> {
    let Ok(mut unit) = source.parse::<TranslationUnit>() else { return HashSet::new() };
    retarget_idents(&mut unit);
    let imports = imported(&unit, path);
    let mut out = HashSet::new();
    Visit::<TypeExpression>::visit_rec(&unit, &mut |ty: &TypeExpression| {
        let named: Vec<ModulePath> = match &ty.path {
            None => imports.iter().filter(|i| i.ident == ty.ident).map(|i| i.module.clone()).collect(),
            Some(p) => {
                let through: Vec<ModulePath> = match &p.origin {
                    PathOrigin::Package(first) => imports
                        .iter()
                        .filter(|i| *i.ident.name() == *first)
                        .map(|i| {
                            let mut module = i.module.clone();
                            module.push(&i.item);
                            module.join(p.components.iter().cloned())
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                if through.is_empty() { vec![path.join_path(p)] } else { through }
            }
        };
        for module in named {
            let module = canonical(module);
            if !is_constants(&module) {
                out.insert(module);
            }
        }
    });
    out
}

#[derive(Debug, Default)]
pub struct Reach {
    pub present: HashSet<ModulePath>,
    pub absent: HashSet<ModulePath>,
}

pub fn reach(roots: &[ModulePath], named: &mut dyn FnMut(&ModulePath) -> Option<Arc<HashSet<ModulePath>>>) -> Reach {
    let mut out = Reach::default();
    let mut seen: HashSet<ModulePath> = roots.iter().cloned().collect();
    let mut todo: Vec<ModulePath> = roots.to_vec();
    while let Some(module) = todo.pop() {
        match named(&module) {
            Some(names) => {
                for n in names.iter() {
                    if seen.insert(n.clone()) {
                        todo.push(n.clone());
                    }
                }
                out.present.insert(module);
            }
            None => {
                out.absent.insert(module);
            }
        }
    }
    out
}

pub fn asset_path(module: &ModulePath) -> Option<String> {
    match &module.origin {
        PathOrigin::Package(package) => {
            let parts: Vec<&str> =
                std::iter::once(package.as_str()).chain(module.components.iter().map(String::as_str)).collect();
            Some(format!("embedded://{}.wesl", parts.join("/")))
        }
        PathOrigin::Absolute if !module.components.is_empty() => Some(format!("{}.wesl", module.components.join("/"))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(path: &str) -> ModulePath {
        path.parse().expect("a module path")
    }

    fn names(set: &HashSet<ModulePath>) -> Vec<String> {
        let mut out: Vec<String> = set.iter().map(ToString::to_string).collect();
        out.sort();
        out
    }

    #[test]
    fn a_module_names_the_modules_of_the_items_it_uses() {
        let source = "import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::view};
import package::render::lighting::game_lighting as gl;
@if(SSX_HOOK_SURFACE)
import super::hook;
@if(SSX_HOOK_SURFACE)
import package::render::objects::hook_types::{SurfaceIn, Surface};
import package::render::unused::thing;
@if(SSX_A) import package::render::a::weight;
@if(!SSX_A) import package::render::b::weight;
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> tint: vec4<f32>;
fn kept(game: vec4<f32>, hook: vec4<f32>) -> vec4<f32> {
    return select(game, hook, hook.x > weight);
}
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var c = gl::shade(view.world_position) * tint;
    @if(SSX_HOOK_SURFACE) {
        let s = hook::surface(SurfaceIn(c), Surface(c));
        c = s.color;
    }
    return c * bevy_render::maths::PI;
}
";
        let named = named_modules(&module("ssx_bevy::render::objects::object"), source);
        assert_eq!(
            names(&named),
            [
                "bevy_pbr::render::forward_io",
                "bevy_pbr::render::mesh_view_bindings",
                "bevy_render::maths",
                "ssx_bevy::render::a",
                "ssx_bevy::render::b",
                "ssx_bevy::render::lighting::game_lighting",
                "ssx_bevy::render::objects::hook",
                "ssx_bevy::render::objects::hook_types",
            ]
        );
    }

    #[test]
    fn a_text_that_does_not_parse_names_nothing() {
        assert!(named_modules(&module("ssx_bevy::a"), "import a::b::{;\nfn f( {").is_empty());
    }

    #[test]
    fn the_walk_lists_the_modules_reached_and_those_absent() {
        let (a, b, c, d) = (module("p::a"), module("p::b"), module("p::c"), module("p::d"));
        let known = [(a.clone(), vec![b.clone(), c.clone()]), (b.clone(), vec![a.clone()]), (d.clone(), vec![])];
        let reached = reach(std::slice::from_ref(&a), &mut |m| {
            known.iter().find(|(k, _)| k == m).map(|(_, n)| Arc::new(n.iter().cloned().collect()))
        });
        assert_eq!(names(&reached.present), ["p::a", "p::b"]);
        assert_eq!(names(&reached.absent), ["p::c"]);
    }

    #[test]
    fn a_shader_is_registered_under_its_module_path() {
        for path in ["embedded://bevy_pbr/render/forward_io.wesl", "embedded://ssx_bevy/hooks/h00ff/rider/hook.wesl"] {
            let shader = Shader::from_wesl("fn f() {}", path);
            let registered = registered_module(&shader).expect("a WESL shader's module path");
            assert_eq!(asset_path(&registered).as_deref(), Some(path), "{registered}");
        }
        assert_eq!(
            registered_module(&Shader::from_wesl("fn f() {}", "embedded://bevy_pbr/render/forward_io.wesl"))
                .map(|m| m.to_string()),
            Some("bevy_pbr::render::forward_io".to_string())
        );
        assert!(registered_module(&Shader::from_wgsl("fn f() {}", "ui/gpu/ui_post.wgsl")).is_none());
        assert_eq!(asset_path(&module("super::hook")), None);
    }
}
