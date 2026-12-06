use ssx_assets::career::profile::GeneratedItem;
use ssx_assets::career::profile::made::{MadeItem, MadeTexture};
use ssx_content::hash::ContentHash;
use ssx_content::item::look::{ItemLook, ItemMask};
use ssx_content::item::{ItemId, TextureParam};
use ssx_content::live::view::MadeLook;
use ssx_content::shader::look::{Glow, Part};

use super::*;

fn suit() -> MadeItem {
    let look = ItemLook {
        hook: Some("shaders/suit.wgsl".into()),
        masks: vec![ItemMask { material: "zoe_jacket_mat".into(), hash: ContentHash::of(b"mask") }],
        parts: vec![Part { colour: Some(0xff8800), ..Part::default() }],
        whole: Part {
            colour: Some(0x2040ff),
            finish: None,
            glow: Some(Glow { colour: None, intensity: 2.0, always: false }),
        },
    };
    MadeItem {
        base: "ssx:gear/zoe_suit_default".parse().unwrap(),
        title: "Night Suit".into(),
        row: GeneratedItem {
            equip_id: 0,
            kind: 0,
            slot: 12,
            level: 0,
            rarity: 1,
            cost: 1000,
            charlock: 0,
            descriptions: [0x1234_5678, 0x1234_5679],
            stats: [(-1, 0); 6],
            name_format: [1, 2, 0, 3],
            wall_id: -1,
            sponsor: 0,
        },
        textures: vec![MadeTexture {
            material: "zoe_jacket_mat".into(),
            param: TextureParam::Diffuse,
            hash: ContentHash::of(b"design"),
        }],
        look: Some(look.checked().expect("a valid look")),
        equip_id: Some(7),
        extra: Default::default(),
    }
}

#[test]
fn a_view_draws_a_made_item_as_a_ride_does() {
    let id = ItemId::parse("suits:item/night").unwrap();
    for made in [suit(), MadeItem { look: None, ..suit() }, MadeItem { textures: Vec::new(), ..suit() }] {
        let worn = Worn::Made(Box::new(MadeLook {
            id: id.clone(),
            base: made.base.clone(),
            textures: made.looks(),
            look: made.draw(&id).look,
        }));
        assert_eq!(item_draw(&worn), Some(made.draw(&id)));
    }
    assert_eq!(item_draw(&Worn::Content("ssx:gear/zoe_suit_default".parse().unwrap())), None);
}
