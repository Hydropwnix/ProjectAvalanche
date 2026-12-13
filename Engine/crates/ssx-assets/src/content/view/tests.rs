use std::collections::BTreeMap;
use std::sync::Arc;

use ssx_content::data::Class;
use ssx_content::material::{Family, MaterialDef, ShaderRef};
use ssx_content::policy::ClientMods;
use ssx_content::shader::HookFamily;
use ssx_content::{Asset, ContentId, Layer, MemorySource};
use ssx_lua::game::Binder;
use ssx_lua::game::batch::BatchScript;

use super::roles::{Roles, fog_presets, lighting_conditions, night};
use super::*;
use crate::content::store::GameContent;

#[test]
fn the_view_fields_and_families_are_as_measured() {
    let mut sorted = LIGHTING_VIEW_FIELDS.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, LIGHTING_VIEW_FIELDS.to_vec(), "sorted, unique");
    for k in crate::content::data::LIGHTING_SIM_FIELDS {
        assert!(!LIGHTING_VIEW_FIELDS.contains(&k), "{k} is the simulation's");
    }
    for k in ["skySunIntensity", "atmosMieHeightOffsetSky", "snowSparkleIntensity", "heliInteriorFillIntensity"] {
        assert!(!LIGHTING_VIEW_FIELDS.contains(&k), "{k} is presentation");
    }
    for k in ["cube", "colour_cubes", "shader", "layer", "topogrid_scale", "topogrid_dist_end"] {
        assert!(postfx_view_key(k), "{k} is view");
    }
    for k in ["bloom_blur_x", "vignette_colour", "0x8e581409", "motion_blur"] {
        assert!(!postfx_view_key(k), "{k} is presentation");
    }
    let view: Vec<HookFamily> = ssx_content::shader::HOOK_FAMILIES.into_iter().filter(|&f| view_hook(f)).collect();
    assert_eq!(view, [HookFamily::Object, HookFamily::Terrain, HookFamily::Post]);
    let vertex: Vec<HookFamily> =
        ssx_content::shader::HOOK_FAMILIES.into_iter().filter(|&f| view_vertex_hook(f)).collect();
    assert_eq!(vertex, [HookFamily::Object, HookFamily::Character, HookFamily::Terrain, HookFamily::Post]);
}

#[test]
fn the_view_keys_come_from_the_kept_layers() {
    let all: toml::Table =
        "cube = \"m:postfx/c\"\nvignette_colour = [1.0, 0.0, 0.0, 1.0]\nlayer = \"x\"".parse().unwrap();
    let kept: toml::Table = "layer = \"base\"\nvignette_colour = [0.0, 0.0, 0.0, 1.0]".parse().unwrap();
    let t = with_view_keys(all, &kept, postfx_view_key);
    assert_eq!(t.get("cube"), None);
    assert_eq!(t["layer"].as_str(), Some("base"));
    assert_eq!(t["vignette_colour"][0].as_float(), Some(1.0), "presentation stays the record's");
}

fn material(family: Option<Family>, glow: Option<f32>, hook: Option<&str>) -> MaterialDef {
    MaterialDef {
        name: "m".into(),
        family,
        effect: "object_default.fx".into(),
        technique: None,
        textures: BTreeMap::new(),
        floats: glow
            .map(|g| [("glowEnable".to_string(), 1.0), ("glowIntensity".to_string(), g)].into())
            .unwrap_or_default(),
        vectors: BTreeMap::new(),
        double_sided: None,
        base_colour: None,
        shader: hook.map(|f| ShaderRef { file: f.into(), source: None, hash: None, problem: None }),
    }
}

#[test]
fn a_client_mods_material_keeps_its_look_but_not_its_view_parts() {
    let disc = material(Some(Family::Object), Some(1.0), None);
    let mut moded = material(Some(Family::Object), Some(50.0), Some("shaders/emit.wgsl"));
    moded.textures.insert("diffuse".into(), ssx_content::material::TextureRef::Id("m:texture/t".parse().unwrap()));
    let out = with_view_parts(moded.clone(), Some(&disc));
    assert_eq!(out.floats["glowIntensity"], 1.0);
    assert_eq!(out.shader, None);
    assert_eq!(out.textures, moded.textures, "the look stays");
    let alone = with_view_parts(moded.clone(), None);
    assert!(!alone.floats.contains_key("glowEnable") && alone.shader.is_none(), "no layer below: none");
    assert_eq!(material_view_table(&alone), toml::Table::new());
    let terrain = with_view_parts(material(Some(Family::Terrain), None, Some("shaders/ice.wgsl")), None);
    assert_eq!(terrain.shader, None);
    let mid = material(Some(Family::Midground), Some(9.0), Some("shaders/dusk.wgsl"));
    assert_eq!(with_view_parts(mid.clone(), None), mid, "the mid-ground's hook is presentation");
    let t = material_view_table(&moded);
    assert_eq!(t["glowIntensity"].as_float(), Some(50.0));
    assert_eq!(t["shader"].as_str(), Some("shaders/emit.wgsl"));
}

#[test]
fn the_role_presets_are_the_night_and_the_switched() {
    let night_t: toml::Table = "isNightCondition = 1.0".parse().unwrap();
    let day_t: toml::Table = "isNightCondition = 0.0".parse().unwrap();
    assert!(night(&night_t) && !night(&day_t) && !night(&toml::Table::new()));
    let roles = Roles::Switched([7].into());
    assert!(roles.holds(7, false) && roles.holds(8, true) && !roles.holds(8, false));
    assert!(Roles::Every("unread".into()).holds(8, false));
}

fn run(binder: Binder, src: &str) -> ssx_lua::game::graph::Graph {
    let script = BatchScript::disc("t.lua", Arc::from(src.as_bytes()));
    super::roles::run_alone(binder, script, "t.lua").unwrap()
}

#[test]
fn the_switched_presets_are_read_from_the_scripts() {
    let controller = "local s = CreateStateSet(\"T\")\nlocal st = s:AddState(\"On\")\n\
                      local t = GlobalLightingTrack(\"storm_lighting\", 4.0)\nt:BlendOutTime(2.0)\n\
                      st:AddUpdateTrack(t)\n";
    let keys = lighting_conditions(&run(Binder::StateSets, controller));
    assert_eq!(keys, [ssx_formats::attrib::fnv1(b"storm_lighting")]);
    let fog =
        "BeginObjective(\"F\")\nDO_SurviveUntilYouDieFog(\"a_lighting\", \"b_lighting\", 2.0, 0.25)\nEndObjective()\n";
    let keys = fog_presets(&run(Binder::Objectives, fog)).unwrap();
    assert_eq!(keys, [ssx_formats::attrib::fnv1(b"a_lighting"), ssx_formats::attrib::fnv1(b"b_lighting")]);
}

fn content(key: &str) -> Arc<GameContent> {
    GameContent::of(&std::env::temp_dir().join(format!("ssx-view-{key}-{}-absent", std::process::id())))
}

#[test]
fn a_session_reads_a_client_mods_post_view_content_only_under_any() {
    let id: ContentId = "ssx:postfx/day_sunny_postfx".parse().unwrap();
    let content = content("postfx");
    let disc: toml::Table = "layer = \"base\"\nvignette_colour = [0.0, 0.0, 0.0, 1.0]".parse().unwrap();
    let patch: toml::Table =
        "shader = \"shaders/grade.wgsl\"\ncube = \"grade:postfx/c\"\nvignette_colour = [1.0, 0.0, 0.0, 1.0]"
            .parse()
            .unwrap();
    {
        let mut r = content.registry.write().unwrap();
        r.mount(Layer::Base, 0, Box::new(MemorySource::new("ssx").with(id.clone(), Asset::Record(disc.clone()))));
        r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("grade").with_patch(id.clone(), patch)));
    }
    let read = |p: ClientMods| {
        content.set_sim_policy(p);
        let (all, _, _) = content.routed_record(&id, disc.clone()).unwrap();
        let (kept, _, _) = content.record_for(&id, disc.clone(), Class::View).unwrap();
        with_view_keys(all, &kept, postfx_view_key)
    };
    let any = read(ClientMods::Any);
    assert_eq!(any["cube"].as_str(), Some("grade:postfx/c"));
    let presentation = read(ClientMods::Presentation);
    assert!(!presentation.contains_key("cube") && !presentation.contains_key("shader"));
    assert_eq!(presentation["layer"].as_str(), Some("base"));
    assert_eq!(presentation["vignette_colour"][0].as_float(), Some(1.0), "the mod's vignette stays");
    let package = |f: HookFamily| content.record_hook(&id, f).map(|h| h.package);
    assert_eq!(package(HookFamily::Post), None, "a view family's hook is set aside");
    assert_eq!(package(HookFamily::Particles).as_deref(), Some("grade"));
    content.set_sim_policy(ClientMods::Any);
    assert_eq!(package(HookFamily::Post).as_deref(), Some("grade"));
}

#[test]
fn a_client_mods_material_glow_is_view_content() {
    let id: ContentId = "ssx:material/rock_spire_mat".parse().unwrap();
    let plain: ContentId = "ssx:material/chalet_mat".parse().unwrap();
    let content = content("material");
    let disc = material(Some(Family::Object), Some(1.0), None);
    let moded = material(Some(Family::Object), Some(50.0), Some("shaders/emit.wgsl"));
    let mut retextured = disc.clone();
    retextured
        .textures
        .insert("diffuse".into(), ssx_content::material::TextureRef::Id("tex:texture/t".parse().unwrap()));
    let value = |d: &MaterialDef| Asset::Value(Arc::new(d.clone()));
    {
        let mut r = content.registry.write().unwrap();
        let base = MemorySource::new("ssx").with(id.clone(), value(&disc)).with(plain.clone(), value(&disc));
        r.mount(Layer::Base, 0, Box::new(base));
        r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("glow").with(id.clone(), value(&moded))));
        r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("tex").with(plain.clone(), value(&retextured))));
    }
    content.set_sim_policy(ClientMods::Presentation);
    let drawn = content.view_routed_material(&id, moded.clone(), Layer::ClientMods);
    assert_eq!((drawn.floats["glowIntensity"], drawn.shader.is_none()), (1.0, true));
    assert_eq!(content.client_view_ids(), vec![("glow".to_string(), vec![id.clone()])]);
    assert!(content.view_rows().unwrap().is_empty(), "the session reads the disc's view parts: no row");
    content.set_sim_policy(ClientMods::Any);
    assert_eq!(content.view_routed_material(&id, moded.clone(), Layer::ClientMods), moded);
    let rows = content.view_rows().unwrap();
    assert_eq!(rows.iter().map(|r| (r.id.as_str(), r.class.as_str())).collect::<Vec<_>>(), [(id.as_str(), "view")]);
    assert!(content.view_changed());
}

fn script_package(dir: &std::path::Path, name: &str, permissions: &str) -> std::path::PathBuf {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join("client")).unwrap();
    let manifest = format!(
        "[resource]\nname = \"{name}\"\nversion = \"1.0.0\"\napi = 2\n[scripts]\nclient = [\"client/*.luau\"]\n\
         [permissions]\n{permissions}\n"
    );
    std::fs::write(root.join("resource.toml"), manifest).unwrap();
    std::fs::write(root.join("client/main.luau"), "print(1)").unwrap();
    root
}

#[test]
fn a_client_mods_lights_are_view_content() {
    let dir = std::env::temp_dir().join(format!("ssx-view-lights-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lamp = script_package(&dir, "lamp", "view = true");
    let plain = script_package(&dir, "plain", "");
    let content = content("lights");
    let mount_lamp = || {
        let mut r = content.registry.write().unwrap();
        r.unmount_named(Layer::ClientMods, "lamp");
        r.mount(Layer::ClientMods, 0, Box::new(ssx_content::PackageSource::open(&lamp).unwrap()));
    };
    mount_lamp();
    content.registry.write().unwrap().mount(
        Layer::ClientMods,
        0,
        Box::new(ssx_content::PackageSource::open(&plain).unwrap()),
    );
    content.set_sim_policy(ClientMods::Any);
    assert_eq!(content.client_view_scripts(), ["lamp"]);
    assert!(content.view_changed());
    let rows = content.view_rows().unwrap();
    let of = |r: &ssx_content::data::SimRow| (r.id.clone(), r.class.clone(), r.layer.clone());
    assert_eq!(
        rows.iter().map(of).collect::<Vec<_>>(),
        [("scripts:lamp".into(), "view".into(), "your mod lamp".into())]
    );
    let first = rows[0].hash;
    content.set_sim_policy(ClientMods::Presentation);
    assert!(content.view_rows().unwrap().is_empty(), "the session takes its lights, effects and models: no row");
    let mount = content.mount_session(ClientMods::Presentation, Vec::new());
    assert_eq!(mount.view_scripts, ["lamp"]);
    content.end_session(mount);
    let mount = content.mount_session(ClientMods::Any, Vec::new());
    assert!(mount.view_scripts.is_empty() && mount.switched_off.is_empty());
    content.end_session(mount);
    let mount = content.mount_session(ClientMods::None, Vec::new());
    assert!(mount.view_scripts.is_empty());
    assert!(mount.switched_off.iter().any(|(n, ids)| n == "lamp" && ids.is_empty()), "off whole");
    content.end_session(mount);
    content.set_sim_policy(ClientMods::Any);
    std::fs::write(lamp.join("client/main.luau"), "print(2)").unwrap();
    mount_lamp();
    let rows = content.view_rows().unwrap();
    assert!(rows.len() == 1 && rows[0].hash != first, "{rows:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mod_check_notes_view_content() {
    let note = postfx_check_note("cube = \"m:postfx/c\"\nvignette_colour = [1.0, 0.0, 0.0, 1.0]\ntopogrid_scale = 2.0");
    assert!(
        note.as_deref().is_some_and(|n| n.starts_with("sets cube, topogrid_scale of a post-FX preset: view content"))
    );
    assert_eq!(postfx_check_note("vignette_colour = [1.0, 0.0, 0.0, 1.0]"), None);
    let glow = material_check_note(&material(Some(Family::Object), Some(50.0), None));
    assert!(glow.as_deref().is_some_and(|n| n.starts_with("sets a glow of the object family")));
    assert_eq!(material_check_note(&material(Some(Family::Object), Some(0.0), None)), None, "glow off");
    let hook = material_check_note(&material(Some(Family::Terrain), None, Some("shaders/ice.wgsl")));
    assert!(hook.as_deref().is_some_and(|n| n.starts_with("names a shader hook of the terrain family")));
    assert_eq!(material_check_note(&material(Some(Family::Midground), Some(9.0), Some("shaders/d.wgsl"))), None);
    assert_eq!(shown_names(&["a", "b", "c", "d", "e"]), "a, b, c and 2 more");
}

#[cfg(feature = "shader")]
#[test]
fn a_character_hook_that_moves_the_vertices_is_view() {
    let shell = ssx_content::shader::CHARACTER_IDENTITY;
    let tint = shell.split("fn vertex_offset").next().unwrap();
    let character = |text: &str| {
        let mut m = material(Some(Family::Character), None, Some("shaders/suit.wgsl"));
        m.effect = "player_apparel".into();
        m.shader.as_mut().unwrap().source = Some(Arc::from(text));
        m
    };
    let disc = material(Some(Family::Character), None, None);
    let moved = with_view_parts(character(shell), Some(&disc));
    assert_eq!(moved.shader, None, "a vertex hook is set aside");
    let coloured = character(tint);
    assert_eq!(with_view_parts(coloured.clone(), Some(&disc)), coloured, "a surface hook stays");
    assert_eq!(material_view_table(&coloured), toml::Table::new());
    let t = material_view_table(&character(shell));
    assert_eq!(t["shader"].as_str(), Some("shaders/suit.wgsl"));
    let note = material_check_note(&character(shell));
    assert!(
        note.as_deref().is_some_and(|n| n.starts_with(
            "names a shader hook that moves the rider's vertices of the \
                                                            character family: view content"
        )),
        "{note:?}"
    );
    assert_eq!(material_check_note(&coloured), None);
    let unread = material(Some(Family::Character), None, Some("shaders/suit.wgsl"));
    assert_eq!(material_view_table(&unread), toml::Table::new());
    assert_eq!(material_view_table(&character("fn vertex_offset(")), toml::Table::new());
}

#[cfg(feature = "shader")]
#[test]
fn a_client_mods_vertex_hook_on_a_rider_is_named_and_a_row() {
    let moved: ContentId = "ssx:material/zoe_jacket_00_mat".parse().unwrap();
    let tinted: ContentId = "ssx:material/zoe_pants_00_mat".parse().unwrap();
    let content = content("character");
    let shell = ssx_content::shader::CHARACTER_IDENTITY;
    let tint = shell.split("fn vertex_offset").next().unwrap();
    let hooked = |text: &str| {
        let mut m = material(Some(Family::Character), None, Some("shaders/suit.wgsl"));
        m.effect = "player_apparel".into();
        let hook = m.shader.as_mut().unwrap();
        hook.source = Some(Arc::from(text));
        hook.hash = Some(ssx_content::hash::ContentHash::of(text.as_bytes()));
        m
    };
    let mut disc = material(Some(Family::Character), None, None);
    disc.effect = "player_apparel".into();
    let value = |d: &MaterialDef| Asset::Value(Arc::new(d.clone()));
    {
        let mut r = content.registry.write().unwrap();
        let base = MemorySource::new("ssx").with(moved.clone(), value(&disc)).with(tinted.clone(), value(&disc));
        r.mount(Layer::Base, 0, Box::new(base));
        r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("shell").with(moved.clone(), value(&hooked(shell)))));
        r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("tint").with(tinted.clone(), value(&hooked(tint)))));
    }
    content.set_sim_policy(ClientMods::Presentation);
    let drawn = content.view_routed_material(&moved, hooked(shell), Layer::ClientMods);
    assert!(drawn.shader.is_none(), "the vertex hook is set aside");
    assert_eq!(content.view_routed_material(&tinted, hooked(tint), Layer::ClientMods), hooked(tint));
    assert_eq!(content.client_view_ids(), vec![("shell".to_string(), vec![moved.clone()])]);
    assert!(content.view_rows().unwrap().is_empty(), "the session reads the disc's view parts: no row");
    content.set_sim_policy(ClientMods::Any);
    let rows = content.view_rows().unwrap();
    assert_eq!(rows.iter().map(|r| (r.id.as_str(), r.class.as_str())).collect::<Vec<_>>(), [(moved.as_str(), "view")]);
}
