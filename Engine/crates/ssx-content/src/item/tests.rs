use super::*;

#[test]
fn item_ids_are_checked() {
    let id = ItemId::parse("boards:item/neon-1_b").unwrap();
    assert_eq!((id.package(), id.name()), ("boards", "neon-1_b"));
    assert_eq!(id.to_string(), "boards:item/neon-1_b");
    assert_eq!(ItemId::new("boards", "neon-1_b").unwrap(), id);
    for bad in [
        "",
        "boards",
        "boards:item",
        "boards:item/",
        "boards:item/Neon",
        "boards:item/_neon",
        "boards:item/a/b",
        "boards:item/a b",
        "Boards:item/neon",
        "boards:board/neon",
        "boards:items/neon",
    ] {
        assert!(ItemId::parse(bad).is_err(), "{bad}");
    }
    assert!(ItemId::parse(&format!("p:item/{}", "a".repeat(MAX_NAME))).is_ok());
    assert!(ItemId::parse(&format!("p:item/{}", "a".repeat(MAX_NAME + 1))).is_err());
    assert!(ItemId::is_item_text("p:item/x") && ItemId::is_item_text("p:item/X y"));
    assert!(!ItemId::is_item_text("p:board/x") && !ItemId::is_item_text("item/x"));
}

#[test]
fn titles_are_checked() {
    assert!(check_title("Neon Board").is_ok());
    assert!(check_title("Planche néon ☃").is_ok());
    assert!(check_title(&"é".repeat(MAX_TITLE_CHARS)).is_ok() || MAX_TITLE_CHARS * 2 > MAX_TITLE_BYTES);
    for bad in ["", "   ", "a\nb", "a\u{7}b", " lead", "trail ", "a\u{202E}b", "a\u{200B}b", "\u{FEFF}a"] {
        assert!(check_title(bad).is_err(), "{bad:?}");
    }
    assert!(check_title(&"a".repeat(MAX_TITLE_CHARS + 1)).is_err());
}

#[test]
fn texture_ids_name_their_hash() {
    let h = ContentHash::of(b"pixels");
    let id = texture_id(&h).unwrap();
    assert_eq!(id.to_string(), format!("ava:texture/item/{h}"));
    assert_eq!(texture_hash(&id), Some(h));
    for other in ["ava:texture/items/00", "ssx:texture/item/00", "ava:model/item/00"] {
        assert_eq!(texture_hash(&other.parse().unwrap()), None, "{other}");
    }
    let upper: ContentId = "ava:texture/item/x".parse().unwrap();
    assert_eq!(texture_hash(&upper), None);
    assert_eq!(parse_hash(&"A".repeat(64)), None);
    assert_eq!(TextureParam::from_name("normalTexture"), Some(TextureParam::Normal));
    assert_eq!(TextureParam::from_name("glowColour"), None);
}
