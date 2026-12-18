use super::*;
use crate::career::CareerDb;

fn id(s: &str) -> ItemId {
    s.parse().unwrap()
}

fn board() -> MadeItem {
    MadeItem {
        base: "ssx:board/zoe_default".parse().unwrap(),
        title: "Neon Rider".into(),
        row: GeneratedItem {
            equip_id: 0,
            kind: 1,
            slot: -1,
            level: 3,
            rarity: 2,
            cost: 12_300,
            charlock: 0,
            descriptions: [0x1234_5678, 0],
            stats: [(0, 40), (1, 35), (2, 30), (-1, 0), (-1, 0), (-1, 0)],
            name_format: [1, 2, 0, 3],
            wall_id: -1,
            sponsor: 0,
        },
        textures: vec![MadeTexture {
            material: "common_board_mat".into(),
            param: TextureParam::Diffuse,
            hash: ContentHash::of(b"design"),
        }],
        look: None,
        equip_id: None,
        extra: Fields::new(),
    }
}

#[test]
fn a_definition_round_trips_through_its_fields() {
    let mut m = board();
    m.equip_id = Some(41);
    let f = m.to_fields();
    assert!(f.len() <= ssx_content::profile_state::MAX_ITEM_FIELDS, "{} fields", f.len());
    assert_eq!(MadeItem::from_fields(&f).unwrap(), m);
    let broken = |k: &str, v: StateValue| {
        let mut g = f.clone();
        g.insert(k.into(), v);
        MadeItem::from_fields(&g).unwrap_err()
    };
    assert!(broken("rarity", StateValue::Int(5)).contains("rarity"));
    assert!(broken("kind", StateValue::Int(3)).contains("kind"));
    assert!(broken("stat_2", StateValue::Int(256)).contains("stat_2"));
    assert!(broken("stat_type_1", StateValue::Int(37)).contains("stat_type_1"));
    assert!(broken("title", StateValue::Text("a\u{202E}b".into())).contains("title"));
    assert!(broken("base", StateValue::Text("ssx:character/zoe".into())).contains("base"));
    assert!(broken("texture_1_param", StateValue::Text("glowColour".into())).contains("texture_1_param"));
    assert!(broken("texture_1_file", StateValue::Text("x".into())).contains("texture_1_file"));
    assert!(broken("cost", StateValue::Text("1".into())).contains("cost"));
    let mut g = f.clone();
    g.remove("level");
    assert!(MadeItem::from_fields(&g).unwrap_err().contains("level"));
    let mut g = f.clone();
    g.insert("sticker".into(), StateValue::Text("ff8800".into()));
    let read = MadeItem::from_fields(&g).unwrap();
    assert_eq!(read.extra.len(), 1);
    assert_eq!(read.to_fields(), g);
}

#[test]
fn the_row_link_holds_while_the_row_is_the_items() {
    let (a, b) = (id("boards:item/a"), id("boards:item/b"));
    let mut p = Profile::default();
    let mut ma = board();
    ma.equip_id = Some(5);
    let mut mb = board();
    mb.equip_id = Some(5);
    assert!(p.mod_state.set_item(&a, ma.to_fields()));
    assert!(p.mod_state.set_item(&b, mb.to_fields()));
    p.generated.insert(5, GeneratedItem { equip_id: 5, ..ma.row.clone() });
    assert!(p.adopt_made().is_empty());
    assert_eq!(p.made[&a].equip_id, Some(5));
    assert_eq!(p.made[&b].equip_id, None, "a row is one item's");
    assert_eq!(p.made_of_row(5).map(|(i, _)| i), Some(&a));
    p.generated.insert(5, GeneratedItem { equip_id: 5, cost: 1, ..ma.row.clone() });
    p.adopt_made();
    assert_eq!(p.made[&a].equip_id, None);
    p.generated.insert(5, GeneratedItem { equip_id: 5, ..ma.row.clone() });
    p.adopt_made();
    assert!(p.remove_generated_row(5).is_some());
    assert_eq!(p.made[&a].equip_id, None);
    let st = p.state_to_write();
    assert!(!st.items[&a].contains_key("equip_id"));
}

#[test]
fn a_bad_entry_is_kept_and_a_grant_inserts_the_row() {
    let mut p = Profile::default();
    let bad = id("boards:item/bad");
    let mut f = board().to_fields();
    f.insert("rarity".into(), StateValue::Int(9));
    assert!(p.mod_state.set_item(&bad, f.clone()));
    let notes = p.adopt_made();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(!p.made.contains_key(&bad));
    assert_eq!(p.state_to_write().items[&bad], f, "kept as read");
    let good = id("boards:item/good");
    p.put_made(&good, board()).unwrap();
    p.generated.insert(7, GeneratedItem { equip_id: 7, ..GeneratedItem::default() });
    let db = CareerDb::default();
    let mut db = db;
    db.table_caps.generated = 500;
    assert_eq!(p.grant_made(&db, &good), Ok(8));
    assert_eq!(p.generated[&8], GeneratedItem { equip_id: 8, ..board().row });
    assert!(p.grant_made(&db, &good).unwrap_err().contains("owned"));
    assert!(p.grant_made(&db, &id("boards:item/none")).unwrap_err().contains("no such"));
    assert!(p.forget_made(&good).is_some());
    assert!(!p.state_to_write().items.contains_key(&good));
}

fn dressed() -> MadeItem {
    use ssx_content::item::look::{ItemLook, ItemMask};
    use ssx_content::shader::look::{Finish, Glow, MAX_MASKS, MAX_PARTS, Part};
    let mut m = board();
    m.equip_id = Some(9);
    m.textures = (0..ssx_content::item::MAX_TEXTURES)
        .map(|i| MadeTexture {
            material: format!("mat_{}", i / 4),
            param: TextureParam::ALL[i % 4],
            hash: ContentHash::of(&[i as u8]),
        })
        .collect();
    let part = Part {
        colour: Some(0x123456),
        finish: Some(Finish { specular: 1.0 / 3.0, eccentricity: 99.5, rim: 7.25 }),
        glow: Some(Glow { colour: None, intensity: 1e-30, always: true }),
    };
    let masks = (0..MAX_MASKS)
        .map(|i| ItemMask { material: format!("mat_{i}"), hash: ContentHash::of(&[100 + i as u8]) })
        .collect();
    m.look =
        Some(ItemLook { hook: Some("shaders/suit.wgsl".into()), masks, parts: vec![part; MAX_PARTS], whole: part });
    m
}

#[test]
fn a_look_is_kept_with_its_item() {
    let m = dressed();
    let f = m.to_fields();
    assert!(ssx_content::profile_state::ModState::fields_ok(&f), "{} fields", f.len());
    assert_eq!(MadeItem::from_fields(&f).unwrap(), m);
    assert_eq!(m.copies().count(), ssx_content::item::MAX_TEXTURES + ssx_content::shader::look::MAX_MASKS);
    let mut p = Profile::default();
    let item = id("suits:item/neon");
    p.put_made(&item, m.clone()).unwrap();
    assert_eq!(p.made_textures().len(), m.copies().count());
    let mut plain = m.clone();
    plain.set_look(None);
    p.put_made(&item, plain.clone()).unwrap();
    let masks: Vec<_> = m.look.as_ref().unwrap().masks.iter().map(|k| k.hash).collect();
    assert!(masks.iter().all(|h| p.released_copies.contains(h)));
    assert!(plain.to_fields().keys().all(|k| !k.starts_with("look")));
    let d = m.draw(&item);
    assert_eq!(d.textures.len(), ssx_content::item::MAX_TEXTURES);
    assert_eq!(d.look.as_ref().map(|w| (&w.item, &w.look)), Some((&item, m.look.as_ref().unwrap())));
}

#[test]
fn a_refused_look_keeps_its_item() {
    let item = id("suits:item/neon");
    let mut f = MadeItem { equip_id: None, ..dressed() }.to_fields();
    f.insert("look_part_2".into(), StateValue::Text("finish=NaN,1,1".into()));
    let (read, why) = MadeItem::read(&f).unwrap();
    assert_eq!(read.look, None);
    assert!(why.as_deref().is_some_and(|w| w.contains("parts[2].finish.specular: NaN")), "{why:?}");
    assert_eq!(read.to_fields(), f, "kept as read");
    let mut p = Profile::default();
    assert!(p.mod_state.set_item(&item, f.clone()));
    let notes = p.adopt_made();
    assert!(notes.len() == 1 && notes[0].contains("its look is not drawn"), "{notes:?}");
    assert!(p.made.contains_key(&item));
    assert_eq!(p.state_to_write().items[&item], f);
    let mut again = read.clone();
    again.set_look(dressed().look);
    assert_eq!(MadeItem::from_fields(&again.to_fields()).unwrap().look, dressed().look);
}
