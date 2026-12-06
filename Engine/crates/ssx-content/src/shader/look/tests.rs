use super::*;

fn tex(s: &str) -> ContentId {
    ContentId::parse(s).expect("an id")
}

fn finish(specular: f32, eccentricity: f32, rim: f32) -> Finish {
    Finish { specular, eccentricity, rim }
}

fn glow(colour: Option<u32>, intensity: f32, always: bool) -> Glow {
    Glow { colour, intensity, always }
}

fn suit() -> Look {
    Look {
        hook: Some("shaders/suit.wgsl".into()),
        masks: vec![Mask {
            texture: tex("ssx:texture/characters/zoe/jacket_d"),
            image: ImageRef::parse("suits:generated/mask").expect("a live id"),
        }],
        parts: vec![Part {
            colour: Some(0xFF8000),
            finish: Some(finish(1.0, 40.0, 2.0)),
            glow: Some(glow(Some(0x00FFFF), 2.0, true)),
        }],
        whole: Part { finish: Some(finish(0.5, 20.0, 1.0)), ..Part::default() },
    }
}

#[test]
fn a_look_is_checked_value_by_value() {
    let ok = suit();
    assert_eq!(ok.clone().checked("suits"), Ok(ok.clone()));
    let mut other = ok.clone();
    other.masks[0].image = ImageRef::parse("other:generated/mask").expect("an id");
    assert!(other.checked("suits").unwrap_err().contains("not one of the package's images"));
    let mut view = ok.clone();
    view.masks[0].image = ImageRef::parse("suits:view/1").expect("an id");
    assert!(view.checked("suits").is_err());
    let mut not_texture = ok.clone();
    not_texture.masks[0].texture = tex("ssx:model/characters/zoe");
    assert!(not_texture.checked("suits").unwrap_err().contains("not a texture id"));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, MAX_SPECULAR + 0.01] {
        let mut l = ok.clone();
        l.parts[0].finish = Some(finish(bad, 1.0, 1.0));
        let e = l.checked("suits").unwrap_err();
        assert!(e.contains("parts[1].finish.specular"), "{e}");
    }
    let mut ecc = ok.clone();
    ecc.whole.finish = Some(finish(1.0, MAX_ECCENTRICITY + 1.0, 1.0));
    assert!(ecc.checked("suits").unwrap_err().contains("look.finish.eccentricity"));
    let mut wide = ok.clone();
    wide.whole.glow = Some(glow(Some(0x1_000_000), 1.0, false));
    assert!(wide.checked("suits").unwrap_err().contains("look.glow.colour"));
    let mut strong = ok.clone();
    strong.parts[0].glow = Some(glow(None, MAX_GLOW * 2.0, false));
    assert!(strong.checked("suits").unwrap_err().contains("parts[1].glow.intensity"));
    let mut nan_glow = ok.clone();
    nan_glow.parts[0].glow = Some(glow(None, f32::NAN, false));
    assert!(nan_glow.checked("suits").is_err());
    let mut many = ok.clone();
    many.parts = vec![Part::default(); MAX_PARTS + 1];
    assert!(many.checked("suits").is_err());
    let mut masks = ok.clone();
    masks.masks = (0..=MAX_MASKS)
        .map(|i| Mask {
            texture: tex(&format!("ssx:texture/t{i}")),
            image: ImageRef::parse("suits:generated/mask").expect("an id"),
        })
        .collect();
    assert!(masks.checked("suits").unwrap_err().contains("masks:"));
    let mut twice = ok.clone();
    twice.masks.push(twice.masks[0].clone());
    assert!(twice.checked("suits").unwrap_err().contains("has a mask already"));
    for hook in ["shaders/suit.lua", "../x.wgsl", "/abs.wgsl", "", "a\\b.wgsl"] {
        let mut h = ok.clone();
        h.hook = Some(hook.into());
        assert!(h.checked("suits").is_err(), "{hook}");
    }
}

#[test]
fn the_effects_parameters_take_what_they_have_and_the_uniform_the_rest() {
    let mut look = Look { whole: Part { finish: Some(finish(1.5, 30.0, 2.0)), ..Part::default() }, ..Look::default() };
    let (v, e) = look.effect(EffectGlow::Albedo, true);
    assert_eq!((v.specular, v.eccentricity, v.rim_mult), (Some(1.5), Some(30.0), Some(2.0)));
    assert_eq!(e, [[0.0; 4]; 3]);
    assert!(!look.needs_hook(&e, false));
    let (v, e) = look.effect(EffectGlow::Coloured, false);
    assert_eq!(v.rim_mult, None);
    assert_eq!(e[1], [1.5, 30.0, 2.0, 1.0]);
    assert!(look.needs_hook(&e, false));
    look.whole.finish = Some(finish(1.5, 30.0, 1.0));
    assert_eq!(look.effect(EffectGlow::None, false).1, [[0.0; 4]; 3]);
    look.whole.glow = Some(glow(Some(0xFF0000), 2.0, false));
    let (v, e) = look.effect(EffectGlow::Coloured, false);
    assert_eq!((v.glow, e[2]), (Some([2.0, 0.0, 0.0]), [0.0; 4]));
    let (v, e) = look.effect(EffectGlow::Albedo, true);
    assert_eq!((v.glow, e[2]), (None, [2.0, 0.0, 0.0, 1.0]));
    look.whole.glow = Some(glow(None, 3.0, false));
    let (v, e) = look.effect(EffectGlow::Albedo, true);
    assert_eq!((v.glow, e[2]), (Some([3.0; 3]), [0.0; 4]));
    let (v, e) = look.effect(EffectGlow::None, false);
    assert_eq!((v.glow, e[2]), (None, [3.0, 3.0, 3.0, 5.0]));
    look.whole.glow = Some(glow(None, 3.0, true));
    let (v, e) = look.effect(EffectGlow::Albedo, true);
    assert_eq!((v.glow, e[2]), (Some([3.0; 3]), [3.0, 3.0, 3.0, 7.0]));
}

#[test]
fn the_uniform_is_entry_zero_then_the_parts() {
    let look = Look {
        parts: vec![
            Part { colour: Some(0xFF0000), ..Part::default() },
            Part { glow: Some(glow(Some(0x0000FF), 2.0, true)), ..Part::default() },
        ],
        ..Look::default()
    };
    let (_, e) = look.effect(EffectGlow::Coloured, false);
    assert!(!look.needs_hook(&e, false) && look.needs_hook(&e, true));
    let u = look.uniform(true, &e, 4);
    assert_eq!(u.len(), UNIFORM_VECTORS);
    assert_eq!(u[0], [2.0, 1.0, 4.0, 0.0]);
    assert_eq!(u[1], [0.0; 4]);
    assert_eq!(u[2], [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(u[1 + 2 * ENTRIES + 2], [0.0, 0.0, 2.0, 3.0]);
    let whole = [[0.0; 4], [1.0, 2.0, 3.0, 1.0], [1.0, 1.0, 1.0, 1.0]];
    let u = look.uniform(false, &whole, 99);
    assert_eq!(u[0][1..3], [0.0, NO_SLOT as f32]);
    assert_eq!(u[1 + ENTRIES], [1.0, 2.0, 3.0, 1.0]);
    assert_eq!(u[1 + 2 * ENTRIES], [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(slot_index("snowboard"), Some(15));
    assert_eq!(slot_index("cape"), None);
    assert_eq!(NO_SLOT, 16);
}
