use super::*;

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn rider(items: &[&str]) -> ViewSpec {
    let items = items.iter().map(|s| Worn::Content(id(s))).collect();
    let subject = Subject::Rider { rider: id("ssx:character/elise"), items };
    ViewSpec { subject, clip: None, lighting: None, orbit: Orbit::default() }
}

#[test]
fn ids_of_the_wrong_kind_are_refused() {
    assert!(rider(&["ssx:gear/armour/0x1e63714c", "ssx:board/board_elise_default"]).checked().is_ok());
    assert!(rider(&["ssx:material/alex_boots_mat"]).checked().is_err());
    let mut s = rider(&[]);
    s.subject = Subject::Rider { rider: id("ssx:board/board_elise_default"), items: Vec::new() };
    assert!(s.checked().is_err());
    let mut s = rider(&[]);
    s.lighting = Some(id("ssx:character/mac"));
    assert!(s.checked().is_err());
    let too_many: Vec<String> = (0..=MAX_ITEMS).map(|k| format!("ssx:board/b{k}")).collect();
    assert!(rider(&too_many.iter().map(String::as_str).collect::<Vec<_>>()).checked().is_err());
}

#[test]
fn a_clip_needs_a_rig_and_a_time_from_its_start() {
    let clip = |mode| Some(ClipSpec { clip: id("ssx:anim/anim_all/1_air_idle_wiggle"), mode });
    let mut s = rider(&[]);
    s.clip = clip(ClipMode::Hold { seconds: 0.5 });
    assert!(s.clone().checked().is_ok());
    s.clip = clip(ClipMode::Hold { seconds: -1.0 });
    assert!(s.clone().checked().is_err());
    s.clip = clip(ClipMode::Hold { seconds: f32::NAN });
    assert!(s.checked().is_err());
    let s = ViewSpec {
        subject: Subject::Object { object: id("ssx:object/event_start_gate_a_gameobject") },
        clip: clip(ClipMode::Loop),
        lighting: None,
        orbit: Orbit::default(),
    };
    assert!(s.checked().is_err());
}

#[test]
fn the_camera_is_bounded() {
    let ok = Orbit { yaw: 1.0e6, pitch: 89.0, distance: Some(MAX_DISTANCE), target: Some([0.0, 1.0, 0.0]) };
    assert!(ok.checked().is_ok());
    for bad in [
        Orbit { pitch: 89.5, ..ok },
        Orbit { yaw: f32::INFINITY, ..ok },
        Orbit { distance: Some(0.0), ..ok },
        Orbit { distance: Some(MAX_DISTANCE * 2.0), ..ok },
        Orbit { distance: Some(f32::NAN), ..ok },
        Orbit { target: Some([MAX_DISTANCE; 3]), ..ok },
        Orbit { target: Some([f32::NAN, 0.0, 0.0]), ..ok },
    ] {
        assert!(bad.checked().is_err(), "{bad:?}");
    }
}

#[test]
fn a_made_item_is_checked_by_its_base_and_textures() {
    use crate::item::{ItemId, ItemTexture, TextureParam, texture_id};
    let tex = |material: &str, texture: ContentId| ItemTexture {
        material: material.into(),
        param: TextureParam::Diffuse,
        texture,
    };
    let own = texture_id(&crate::hash::ContentHash::of(b"x")).unwrap();
    let made = |base: &str, textures: Vec<ItemTexture>| {
        let item = Worn::Made(Box::new(MadeLook {
            id: ItemId::parse("p:item/neon").unwrap(),
            base: id(base),
            textures,
            look: None,
        }));
        ViewSpec { subject: Subject::Item { item, rider: None }, clip: None, lighting: None, orbit: Orbit::default() }
    };
    assert!(made("ssx:board/board_elise_default", vec![tex("common_board_mat", own.clone())]).checked().is_ok());
    assert!(made("ssx:character/elise", Vec::new()).checked().is_err());
    assert!(made("ssx:board/b", vec![tex("a b", own.clone())]).checked().is_err());
    assert!(made("ssx:board/b", vec![tex("m", id("p:texture/own"))]).checked().is_err());
    assert!(made("ssx:board/b", vec![tex("m", own); MAX_TEXTURES + 1]).checked().is_err());
}
