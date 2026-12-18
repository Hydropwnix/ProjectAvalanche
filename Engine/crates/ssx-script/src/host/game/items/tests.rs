use super::*;

#[test]
fn hostile_ids_are_refused() {
    assert!(own_item("boards", "boards:item/neon").is_ok());
    assert!(own_item("boards", "other:item/neon").unwrap_err().contains("another package"));
    assert!(own_item("boards", "boards:item/Neon").is_err());
    assert!(own_item("boards", "boards:board/neon").is_err());
    assert!(base_id("ssx:board/board_elise_default").is_ok());
    assert!(base_id("boards:board/own").is_err());
    assert!(base_id("ssx:character/elise").is_err());
    assert_eq!(image_ref("boards", "boards:generated/design").unwrap(), ImageRef::Generated("design".into()));
    assert!(matches!(image_ref("boards", "boards:user/image/pic").unwrap(), ImageRef::User(_)));
    let ImageRef::User(still) = image_ref("boards", "boards:user/movie/clip").unwrap() else {
        panic!("not a user file")
    };
    assert_eq!(still.kind(), ssx_content::user::FileKind::Movie, "a movie's first picture");
    assert!(matches!(image_ref("boards", "boards:texture/neon").unwrap(), ImageRef::Content(_)));
    for bad in ["other:generated/design", "boards:user/audio/song", "boards:view/1", "boards:model/x", "ssx:texture/a"]
    {
        assert!(image_ref("boards", bad).is_err(), "{bad}");
    }
}

#[test]
fn counts_and_ranges_are_held() {
    let t = |m: &str, p| TextureSpec { material: m.into(), param: p, image: ImageRef::Generated("a".into()) };
    assert!(
        textures_ok(&[t("common_board_mat", TextureParam::Diffuse), t("common_board_mat", TextureParam::Normal)])
            .is_ok()
    );
    assert!(textures_ok(&[t("m", TextureParam::Diffuse), t("m", TextureParam::Diffuse)]).is_err());
    assert!(textures_ok(&vec![t("m", TextureParam::Diffuse); MAX_TEXTURES + 1]).is_err());
    assert!(textures_ok(&[t("m\u{0}", TextureParam::Diffuse)]).is_err());
    assert_eq!(stats_ok(&[(0, 40), (36, 255)]).unwrap(), vec![(0, 40), (36, 255)]);
    for bad in [vec![(37, 1)], vec![(-1, 1)], vec![(0, 0)], vec![(0, 256)], vec![(0, 1), (0, 2)], vec![(0, 1); 7]] {
        assert!(stats_ok(&bad).is_err(), "{bad:?}");
    }
    let r = |kind| RestockRequest { kind, rarity: 4, level: None, slot: None, rider: None, base: None, stats: None };
    assert!(restock_ok(&vec![r(1); RESTOCK_PER_KIND]).is_ok());
    assert!(restock_ok(&vec![r(1); RESTOCK_PER_KIND + 1]).is_err());
    let base = Some(base_id("ssx:board/board_zoe_default").unwrap());
    let design = RestockRequest { base: base.clone(), stats: Some(vec![(1, 60)]), ..r(1) };
    assert!(restock_ok(&[r(1), design.clone(), RestockRequest { stats: None, ..design }]).is_ok());
    let loose = RestockRequest { stats: Some(vec![(1, 60)]), ..r(1) };
    assert!(restock_ok(&[r(1), loose]).unwrap_err().starts_with("requests[2]: stats are given with a base"));
}

#[test]
fn writes_and_items_are_capped() {
    let mut w = ItemsWindow::default();
    let at = Duration::from_millis;
    for i in 0..WRITES_PER_SECOND as u64 {
        assert!(w.take("p", at(i)).is_ok());
    }
    assert!(w.take("p", at(10)).is_err());
    assert!(w.take("q", at(10)).is_ok());
    assert!(w.take("p", at(1000)).is_ok());
    let view = |n: usize| MadeView {
        id: ItemId::new("p", &format!("i{n}")).unwrap(),
        title: "x".into(),
        base: "ssx:board/b".parse().unwrap(),
        kind: 1,
        slot: -1,
        level: 0,
        rarity: 0,
        cost: 0,
        stats: Vec::new(),
        rider: None,
        owned: false,
        equipped: false,
        offered: false,
        textures: Vec::new(),
        look: None,
    };
    let made: Vec<MadeView> = (0..MAX_ITEMS).map(view).collect();
    assert!(room(&made, "p").unwrap_err().contains("256"));
    assert!(room(&made, "q").is_ok());
}
