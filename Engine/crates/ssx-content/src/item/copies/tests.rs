use super::*;
use crate::item::ItemId;
use crate::profile_state::Fields;
use crate::test_dir::TestDir;

fn picture(w: u32, h: u32) -> Vec<u8> {
    (0..w * h).flat_map(|i| [(i % 251) as u8, 40, 200, 255]).collect()
}

#[test]
fn a_copy_is_read_back_by_its_hash() {
    let d = TestDir::new("item-copies");
    let folder = folder_of(&d.0.join("profile.sav"));
    assert_eq!(folder.file_name().and_then(|n| n.to_str()), Some("profile.sav.items"));
    let png = encode(8, 4, &picture(8, 4)).unwrap();
    let h = write(&folder, &png).unwrap();
    assert_eq!(write(&folder, &png).unwrap(), h, "the same bytes, the same file");
    let src = ItemTextures::new(&folder, [h, ContentHash::of(b"gone")]);
    assert_eq!(src.len(), 1, "a missing copy is not provided");
    let id = texture_id(&h).unwrap();
    let Asset::Value(v) = src.load(&id).unwrap() else { panic!("a texture") };
    let t = v.downcast::<crate::texture::Texture>().unwrap();
    assert_eq!((t.levels[0].width, t.levels[0].height), (8, 4));
    assert_eq!(t.levels[0].images[0], picture(8, 4));
    assert_eq!(src.list(Kind::Texture), vec![id.clone()]);
    std::fs::write(folder.join(file_name(&h)), b"\x89PNG changed").unwrap();
    assert!(src.load(&id).unwrap_err().to_string().contains("changed"));
    assert!(encode(MAX_TEXTURE_SIDE + 1, 1, &picture(MAX_TEXTURE_SIDE + 1, 1)).is_err());
    assert!(encode(0, 1, &[]).is_err());
    assert!(encode(2, 2, &[0; 15]).is_err());
}

#[test]
fn prune_keeps_what_the_state_names() {
    let d = TestDir::new("item-prune");
    let folder = d.0.join("p.sav.items");
    let a = write(&folder, &encode(1, 1, &[1, 2, 3, 4]).unwrap()).unwrap();
    let b = write(&folder, &encode(1, 1, &[5, 6, 7, 8]).unwrap()).unwrap();
    let c = write(&folder, &encode(1, 1, &[9, 9, 9, 9]).unwrap()).unwrap();
    std::fs::write(folder.join("notes.txt"), b"mine").unwrap();
    let mut st = ModState::default();
    let mut f = Fields::new();
    f.insert("texture_1_file".into(), StateValue::Text(a.to_string()));
    f.insert("rarity".into(), StateValue::Int(99));
    assert!(st.set_item(&ItemId::parse("p:item/x").unwrap(), f));
    let mut g = Fields::new();
    g.insert("texture_2_file".into(), StateValue::Text(b.to_string()));
    assert!(st.set_item(&ItemId::parse("p:item/y").unwrap(), g));
    let m = write(&folder, &encode(1, 1, &[3, 3, 3, 3]).unwrap()).unwrap();
    let mut h = Fields::new();
    h.insert("look_mask_1_file".into(), StateValue::Text(m.to_string()));
    assert!(st.set_item(&ItemId::parse("p:item/z").unwrap(), h));
    let d2 = write(&folder, &encode(1, 1, &[7, 7, 7, 7]).unwrap()).unwrap();
    let released: BTreeSet<ContentHash> = [a, c, m].into_iter().collect();
    assert_eq!(prune(&folder, &released, &st), vec![file_name(&c)]);
    assert!(folder.join(file_name(&d2)).is_file(), "a copy not released stays");
    assert!(folder.join(file_name(&a)).is_file() && folder.join(file_name(&b)).is_file());
    assert!(folder.join(file_name(&m)).is_file(), "a mask's copy an item names stays");
    assert!(folder.join("notes.txt").is_file());
}
