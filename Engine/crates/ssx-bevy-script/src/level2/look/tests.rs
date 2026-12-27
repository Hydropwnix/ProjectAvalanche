use ssx_content::shader::look::{Finish, Glow, Look, Part};

use super::*;
use ssx_bevy_render::materials::character::CharacterShading;
use ssx_bevy_render::materials::character::testkit::material;
use ssx_bevy_world::rider::look::LOOK_HOOK;

fn slot_look(look: Look) -> SlotLook {
    SlotLook { package: "suits".into(), look: look.checked("suits").expect("a valid look"), hook: None }
}

fn touched(m: &CharacterMaterial) -> String {
    let e = &m.extension;
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?}",
        e.params, m.base.alpha_mode, e.shadow_alpha, e.look, e.part_mask, e.hook_wanted
    )
}

#[test]
fn apparel_takes_finish_and_glow_in_its_parameters() {
    let jackets = 4;
    let mut m = material(CharacterShading::Apparel, jackets);
    let before = touched(&m);
    let look = slot_look(Look {
        whole: Part {
            finish: Some(Finish { specular: 2.0, eccentricity: 60.0, rim: 1.0 }),
            glow: Some(Glow { colour: Some(0x00FF80), intensity: 40.0, always: false }),
            ..Part::default()
        },
        ..Look::default()
    });
    let mut original = Original::of(&m, None);
    let applied = apply(&mut m, &look.look, None, None, jackets);
    original.alpha = applied.switched;
    assert_eq!((applied.wanted, applied.needs_hook), (None, false));
    let p = m.extension.params;
    assert_eq!((p.shading.y, p.shading.z), (2.0, 60.0));
    let want = ssx_content::shader::look::rgb(0x00FF80).map(|v| v * 40.0);
    assert_eq!(p.glow.truncate(), Vec3::from_array(want));
    assert_eq!(m.base.alpha_mode, AlphaMode::Opaque);
    assert_eq!(m.extension.look.info, Vec4::new(0.0, 0.0, jackets as f32, 0.0));
    original.restore(&mut m);
    assert_eq!(touched(&m), before);
}

#[test]
fn a_colour_asks_for_the_familys_look_hook() {
    let snowboard = 15;
    let mut m = material(CharacterShading::Board, snowboard);
    let before = touched(&m);
    let look = slot_look(Look {
        whole: Part {
            colour: Some(0x204080),
            finish: Some(Finish { specular: 1.0, eccentricity: 8.0, rim: 3.0 }),
            ..Part::default()
        },
        ..Look::default()
    });
    let mut original = Original::of(&m, None);
    let applied = apply(&mut m, &look.look, None, None, snowboard);
    original.alpha = applied.switched;
    let hash = ssx_bevy_world::rider::look::template();
    assert_eq!((applied.wanted, applied.needs_hook), (Some((hash, LOOK_HOOK.to_string())), true));
    assert_eq!(m.extension.hook_wanted, Some((hash, format!("look/{hash:016x}"))));
    assert_eq!(m.extension.params.board.x, 3.0);
    assert_eq!(applied.switched, None, "no glow: the alpha kill stays");
    assert_eq!(m.extension.look.colour[0].w, 1.0);
    assert!(!matches!(runtime::state(hash), Some(HookState::Refused(_))), "{:?}", runtime::refusal(hash));
    original.restore(&mut m);
    assert_eq!(touched(&m), before);
}

#[test]
fn masks_are_capped() {
    let mut looks = Looks::default();
    let picture = Arc::new(ImageData { width: 1, height: 1, rgba: vec![0; 4], source: "m".into() });
    let held = |package: &str, bytes| LiveMask {
        picture: picture.clone(),
        mask: Some(Mask { handle: Handle::default(), bytes, package: package.into() }),
    };
    let id = |name: &str| LiveId::parse(&format!("suits:generated/{name}")).expect("a live id");
    looks.live_masks.insert(id("a"), held("suits", 48 << 20));
    looks.live_masks.insert(id("b"), held("other", 48 << 20));
    assert!(looks.fits("suits", 16 << 20).is_ok());
    assert!(looks.fits("suits", (16 << 20) + 1).is_err());
}

#[test]
fn a_hook_is_checked_as_its_look_comes_and_a_read_starts_once() {
    let endless = "fn surface(input: SurfaceIn, base: Surface, look: Look, diffuse: texture_2d<f32>, \
                   diffuse_sampler: sampler, normal_map: texture_2d<f32>, specular_map: texture_2d<f32>, \
                   part_mask: texture_2d<f32>, map_sampler: sampler) -> Surface {\n    var out = base;\n    \
                   loop { out.rim += 1.0; }\n    return out;\n}\n";
    let mut l = slot_look(Look::default());
    l.hook = Some(("shaders/endless.wgsl".into(), Arc::from(endless)));
    let read =
        ReadOrder { request: 1, package: "suits".into(), texture: "ssx:texture/fe/logo".parse().expect("an id") };
    let w = Arc::new(LookSync { looks: BTreeMap::from([(6, Arc::new(l.clone()))]), reads: vec![read.clone()] });
    let mut looks = Looks::default();
    looks.want(w.clone());
    looks.run_watch();
    assert_eq!(looks.refused.len(), 1, "{:?}", looks.refused);
    let (package, why) = &looks.refused[0];
    assert_eq!(package, "suits");
    assert!(why.starts_with("shaders/endless.wgsl: not drawn: shaders/endless.wgsl:3:"), "{why}");
    assert!(why.contains("loops must be"), "{why}");
    looks.run_watch();
    assert_eq!(looks.refused.len(), 1, "told once");
    let again = Arc::new(LookSync {
        looks: BTreeMap::from([(6, Arc::new(l.clone())), (7, Arc::new(l.clone()))]),
        reads: vec![read.clone()],
    });
    looks.want(again);
    looks.run_watch();
    assert_eq!(looks.refused.len(), 1, "told once while the package has a look");
    assert_eq!(looks.reads_wanted, std::slice::from_ref(&read));
    looks.want(Arc::new(LookSync { looks: w.looks.clone(), reads: vec![read.clone()] }));
    assert_eq!(looks.reads_wanted, std::slice::from_ref(&read));
    assert_eq!(looks.slots.len(), 1);
    looks.want(Arc::new(LookSync::default()));
    assert!(looks.reads_wanted.is_empty() && looks.started.is_empty() && looks.slots.is_empty());
    looks.want(Arc::new(LookSync { looks: BTreeMap::from([(6, Arc::new(l))]), reads: Vec::new() }));
    looks.run_watch();
    assert_eq!(looks.refused.len(), 2, "told again once its package had no look");
}
