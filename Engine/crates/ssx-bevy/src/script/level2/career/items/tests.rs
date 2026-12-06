use super::*;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("ssx-item-textures-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn look() -> BaseLook {
    BaseLook { rider: "alex".into(), slot: 0, descriptions: [1, 0] }
}

fn materials() -> Mutex<BTreeMap<BaseLook, Arc<BTreeSet<String>>>> {
    let known: BTreeSet<String> = ["board_top".to_string(), "board_base".to_string()].into_iter().collect();
    Mutex::new([(look(), Arc::new(known))].into_iter().collect())
}

fn rgba(side: u32, v: u8) -> Picture {
    let rgba = vec![v; (side * side * 4) as usize];
    Picture::Rgba(Arc::new(ImageData { width: side, height: side, rgba, source: "pkg:generated/x".into() }))
}

fn job(dir: &Dir, asked: Vec<Asked>) -> Job {
    Job {
        content: GameContent::of(&dir.0.join("no-disc")),
        folder: dir.0.join("save.items"),
        base: "ssx:board/test".parse().unwrap(),
        look: look(),
        asked,
        package_named: BTreeSet::new(),
        profile_named: BTreeSet::new(),
    }
}

fn asked(material: &str, picture: Picture) -> Asked {
    Asked { material: material.into(), param: Some(TextureParam::Diffuse), picture }
}

fn mask(material: &str, picture: Picture) -> Asked {
    Asked { material: material.into(), param: None, picture }
}

#[test]
fn pictures_become_copies_in_the_folder() {
    let dir = Dir::new("copies");
    let j = job(&dir, vec![asked("board_top", rgba(4, 200)), asked("board_base", rgba(2, 10))]);
    let c = copy(j, &materials());
    let (textures, masks) = c.textures.unwrap();
    assert_eq!(textures.len(), 2);
    assert!(masks.is_empty());
    assert_eq!(c.written.len(), 2);
    assert_eq!(textures[0].material, "board_top");
    let folder = dir.0.join("save.items");
    let source = copies::ItemTextures::new(&folder, textures.iter().map(|t| t.hash));
    assert_eq!(source.len(), 2);
}

#[test]
fn unknown_materials_and_oversized_pictures_are_refused() {
    let dir = Dir::new("refused");
    let c = copy(job(&dir, vec![asked("board_top", rgba(2, 1)), asked("wheel", rgba(2, 1))]), &materials());
    let e = c.textures.unwrap_err();
    assert!(e.contains("textures[2]") && e.contains("wheel") && e.contains("board_base"), "{e}");
    assert!(c.written.is_empty());
    let c = copy(job(&dir, vec![asked("board_top", rgba(2049, 1))]), &materials());
    let e = c.textures.unwrap_err();
    assert!(e.contains("2049 × 2049") && e.contains("textures[1]"), "{e}");
}

#[test]
fn missing_pictures_are_refused() {
    let dir = Dir::new("missing");
    let tex: ContentId = "pkg:texture/none".parse().unwrap();
    let c = copy(job(&dir, vec![asked("board_top", Picture::Content(tex))]), &materials());
    assert!(c.textures.unwrap_err().contains("textures[1]"));
    let id = UserId::new("pkg", FileKind::Image, "cover").unwrap();
    let user = Picture::User { root: dir.0.join("ModFiles"), id };
    let c = copy(job(&dir, vec![asked("board_top", user)]), &materials());
    assert!(c.textures.unwrap_err().contains("no such file"));
}

#[test]
fn a_looks_masks_become_copies_as_textures_do() {
    let dir = Dir::new("masks");
    let j = job(
        &dir,
        vec![asked("board_top", rgba(4, 200)), mask("board_top", rgba(4, 64)), mask("board_base", rgba(2, 32))],
    );
    let c = copy(j, &materials());
    let (textures, masks) = c.textures.unwrap();
    assert_eq!((textures.len(), masks.len(), c.written.len()), (1, 2, 3));
    assert_eq!((masks[0].material.as_str(), masks[1].material.as_str()), ("board_top", "board_base"));
    let folder = dir.0.join("save.items");
    let source = copies::ItemTextures::new(&folder, masks.iter().map(|m| m.hash));
    assert_eq!(source.len(), 2);
    let j = job(&dir, vec![asked("board_top", rgba(2, 1)), mask("board_top", rgba(2, 1)), mask("wheel", rgba(2, 1))]);
    let e = copy(j, &materials()).textures.unwrap_err();
    assert!(e.starts_with("look.masks[2]: wheel is not a material"), "{e}");
    let e = copy(job(&dir, vec![mask("board_top", rgba(2049, 1))]), &materials()).textures.unwrap_err();
    assert!(e.starts_with("look.masks[1]: ") && e.contains("2049 × 2049"), "{e}");
}

fn made_with(texture: ContentHash, mask: Option<ContentHash>) -> MadeItem {
    use ssx_assets::career::profile::GeneratedItem;
    use ssx_content::item::look::ItemLook;
    let row = GeneratedItem {
        equip_id: 0,
        kind: 1,
        slot: -1,
        level: 0,
        rarity: 1,
        cost: 1000,
        charlock: 0,
        descriptions: [1, 0],
        stats: [(-1, 0); 6],
        name_format: [1, 2, 0, 3],
        wall_id: -1,
        sponsor: 0,
    };
    MadeItem {
        base: "ssx:board/test".parse().unwrap(),
        title: "Kept".into(),
        row,
        textures: vec![MadeTexture { material: "board_top".into(), param: TextureParam::Diffuse, hash: texture }],
        look: mask.map(|hash| ItemLook {
            masks: vec![ItemMask { material: "board_top".into(), hash }],
            ..ItemLook::default()
        }),
        equip_id: None,
        extra: Default::default(),
    }
}

#[test]
fn the_caps_count_textures_and_masks_together() {
    let dir = Dir::new("cap");
    let folder = dir.0.join("save.items");
    std::fs::create_dir_all(&folder).unwrap();
    let picture = rgba(2, 7);
    let Picture::Rgba(image) = &picture else { unreachable!("an RGBA picture") };
    let png = copies::encode(image.width, image.height, &image.rgba).unwrap();
    let room = png.len() as u64;
    let mut left = MAX_PACKAGE_TEXTURE_BYTES - room;
    let mut hashes = Vec::new();
    for n in 0u8.. {
        if left == 0 {
            break;
        }
        let size = left.min(MAX_TEXTURE_FILE);
        let h = ContentHash::of(&[n]);
        std::fs::File::create(folder.join(format!("{h}.png"))).unwrap().set_len(size).unwrap();
        hashes.push(h);
        left -= size;
    }
    let mut made = BTreeMap::new();
    for (i, pair) in hashes.chunks(2).enumerate() {
        made.insert(ItemId::new("pkg", &format!("kept{i}")).unwrap(), made_with(pair[0], pair.get(1).copied()));
    }
    assert!(made.values().filter(|m| m.look.is_some()).count() >= 6, "masks among the copies");
    let new = ItemId::new("pkg", "new").unwrap();
    made.insert(new.clone(), made_with(ContentHash::of(b"own"), Some(ContentHash::of(b"own mask"))));
    let other = made_with(ContentHash::of(b"x1"), Some(ContentHash::of(b"x2")));
    made.insert(ItemId::new("other", "x").unwrap(), other);
    let (package, profile) = named_copies(&made, &new, "pkg");
    assert_eq!(package.len(), hashes.len(), "the package's kept items' textures and masks, not the item's own");
    assert_eq!(profile.len(), hashes.len() + 2, "and the other package's");
    let with = |extra: u8| {
        let mut j = job(&dir, vec![mask("board_top", rgba(2, 7))]);
        j.package_named = package.clone();
        j.profile_named = profile.clone();
        if extra > 0 {
            let h = ContentHash::of(b"one byte");
            std::fs::write(folder.join(format!("{h}.png")), [0u8]).unwrap();
            j.package_named.insert(h);
        }
        copy(j, &materials())
    };
    let c = with(0);
    assert!(c.textures.is_ok(), "{:?}", c.textures.err());
    let e = with(1).textures.unwrap_err();
    assert!(e.starts_with("look.masks[1]: the package's items' textures would hold"), "{e}");
}
