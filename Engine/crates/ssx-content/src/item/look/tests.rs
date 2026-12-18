use super::*;
use crate::shader::look::{MAX_ECCENTRICITY, MAX_GLOW};

fn hash(b: u8) -> ContentHash {
    ContentHash([b; 32])
}

fn full() -> ItemLook {
    let finish = Finish { specular: 1.5, eccentricity: 20.0, rim: 0.3 };
    ItemLook {
        hook: Some("shaders/suit.wgsl".into()),
        masks: vec![
            ItemMask { material: "zoe_jacket_mat".into(), hash: hash(1) },
            ItemMask { material: "zoe_pants_mat".into(), hash: hash(2) },
        ],
        parts: vec![
            Part { colour: Some(0xff8800), finish: Some(finish), glow: None },
            Part::default(),
            Part { colour: None, finish: None, glow: Some(Glow { colour: None, intensity: 2.5, always: true }) },
        ],
        whole: Part {
            colour: Some(0x00ff00),
            finish: None,
            glow: Some(Glow { colour: Some(0x0000ff), intensity: 1e-30, always: false }),
        },
    }
}

fn fields_of(l: &ItemLook) -> Fields {
    let mut f = Fields::new();
    l.to_fields(&mut f);
    f
}

#[test]
fn a_look_reads_back_as_written() {
    let l = full().checked().unwrap();
    let f = fields_of(&l);
    assert_eq!(f.len(), 1 + 1 + 3 + 2 * 2);
    assert_eq!(f[FIELD], StateValue::Text("colour=00ff00 glow=0000ff,1e-30".into()));
    assert_eq!(f["look_part_1"], StateValue::Text("colour=ff8800 finish=1.5,20,0.3".into()));
    assert_eq!(f["look_part_2"], StateValue::Text(String::new()));
    assert_eq!(f["look_part_3"], StateValue::Text("glow=own,2.5,always".into()));
    assert_eq!(ItemLook::from_fields(&f), Some(Ok(l)));
    assert_eq!(ItemLook::from_fields(&Fields::new()), None);
    assert!(fields_of(&full()).keys().all(|k| is_look_field(k)));
    assert!(!is_look_field("lookout") && !is_look_field("texture_1_file"));
}

#[test]
fn every_value_reads_back_exactly() {
    for v in [0.0, f32::MIN_POSITIVE, 1e-45, 0.1, 1.0 / 3.0, 7.999_999, MAX_ECCENTRICITY, MAX_GLOW] {
        let g = Glow { colour: Some(0xffffff), intensity: v.min(MAX_GLOW), always: true };
        let f = Finish { specular: v.min(8.0), eccentricity: v.min(MAX_ECCENTRICITY), rim: v.min(8.0) };
        let p = Part { colour: Some(0xffffff), finish: Some(f), glow: Some(g) };
        let t = part_text(&p);
        assert!(t.len() <= MAX_TEXT, "{t}");
        assert_eq!(parse_part(&t, "p").unwrap(), p, "{t}");
    }
}

#[test]
fn hostile_texts_are_refused_with_their_reason() {
    let base = fields_of(&full());
    let with = |k: &str, v: &str| {
        let mut f = base.clone();
        f.insert(k.into(), StateValue::Text(v.into()));
        ItemLook::from_fields(&f).unwrap().unwrap_err()
    };
    let cases = [
        ("look", "shine=1", "no key \"shine\""),
        ("look", "colour=00ff00 colour=00ff00", "twice or out of order"),
        ("look", "glow=0000ff,1 colour=00ff00", "twice or out of order"),
        ("look", "colour=00ff00  glow=0000ff,1", "is not key=value"),
        ("look", " colour=00ff00", "is not key=value"),
        ("look", "colour=00ff00 ", "is not key=value"),
        ("look", "colour=0f0", "not a colour of six hex digits"),
        ("look", "colour=+0ff00", "not a colour of six hex digits"),
        ("look_part_1", "finish=NaN,1,1", "NaN"),
        ("look_part_1", "finish=inf,1,1", "inf"),
        ("look_part_1", "finish=9,1,1", "parts[1].finish.specular: 9"),
        ("look_part_1", "finish=1,1,-1", "parts[1].finish.rim: -1"),
        ("look_part_1", "finish=1,1,1,", "three numbers expected"),
        ("look_part_1", "finish=1,1", "three numbers expected"),
        ("look_part_1", "finish=1,,1", "\"\" is not a number"),
        ("look_part_3", "glow=own,2.5,always,", "perhaps always expected"),
        ("look_part_3", "glow=own,2.5,sometimes", "perhaps always expected"),
        ("look_part_3", "glow=own,101", "parts[3].glow.intensity: 101"),
        ("look_part_3", "glow=red,1", "not a colour of six hex digits"),
        ("look_hook", "shaders/suit.txt", "is not a .wgsl file"),
        ("look_hook", "../suit.wgsl", "hook:"),
        ("look_mask_1_file", "xyz", "look_mask_1_file: 64 hex digits"),
        ("look_mask_2_material", "zoe_jacket_mat", "has a mask already"),
        ("look_mask_2_material", "bad name", "masks[2].material"),
    ];
    for (k, v, why) in cases {
        let e = with(k, v);
        assert!(e.contains(why), "{k} = {v:?}: {e}");
    }
    let long = format!("finish=1.{},1,1", "0".repeat(MAX_TEXT));
    assert!(with("look_part_1", &long).contains("a text of at most 256 bytes"));
    let mut f = base.clone();
    f.insert("look_part_2".into(), StateValue::Int(3));
    assert!(ItemLook::from_fields(&f).unwrap().unwrap_err().contains("look_part_2: a text"));
    let mut f = base.clone();
    f.remove("look_mask_2_file");
    assert!(ItemLook::from_fields(&f).unwrap().unwrap_err().contains("both"));
    let mut f = base.clone();
    for n in 4..=MAX_PARTS + 1 {
        f.insert(part_field(n), StateValue::Text(String::new()));
    }
    assert!(ItemLook::from_fields(&f).unwrap().unwrap_err().contains("more than 8 parts"));
    let mut f = base.clone();
    for n in 3..=MAX_MASKS + 1 {
        let (m, h) = mask_fields(n);
        f.insert(m, StateValue::Text(format!("m{n}")));
        f.insert(h, StateValue::Text(hash(9).to_string()));
    }
    assert!(ItemLook::from_fields(&f).unwrap().unwrap_err().contains("more than 8 masks"));
    let mut f = base.clone();
    f.insert(FIELD.into(), StateValue::Bool(true));
    assert!(ItemLook::from_fields(&f).unwrap().is_err());
    let long_hook = ItemLook { hook: Some(format!("{}.wgsl", "a".repeat(MAX_TEXT))), ..full() };
    assert!(long_hook.checked().unwrap_err().contains("at most 256"));
}

#[test]
fn a_gap_ends_the_parts_and_masks_read() {
    let mut f = fields_of(&full());
    f.remove("look_part_2");
    let l = ItemLook::from_fields(&f).unwrap().unwrap();
    assert_eq!(l.parts.len(), 1);
}
