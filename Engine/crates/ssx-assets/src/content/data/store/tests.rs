use super::*;

#[test]
fn the_info_fields_are_the_readers() {
    let info: BTreeSet<u32> = FIELDS.iter().filter(|d| d.part == Part::Info).map(|d| d.key).collect();
    let mut read: BTreeSet<u32> = crate::career::data::STORE_INFO_KEYS.into_iter().collect();
    read.extend([0x69BB_AD40, 0x665F_A517, 0x446D_D69D, 0x2CDB_E895]);
    assert_eq!(info, read);
    let all: BTreeSet<u32> = FIELDS.iter().map(|d| d.key).collect();
    assert_eq!(all.len(), FIELDS.len());
}

#[test]
fn the_template_fields_are_the_readers() {
    let template: BTreeSet<u32> = FIELDS.iter().filter(|d| d.part == Part::Template).map(|d| d.key).collect();
    let read: BTreeSet<u32> = [
        0xCE9C_0603,
        0x972C_8CB2,
        0x0A78_9FA7,
        0xB862_10C3,
        0x2E98_BC3F,
        0xE120_8475,
        0x5CAD_E5A0,
        0xDEF5_B19A,
        0xEC0D_8C05,
        0x57CE_9BD3,
        0xD867_E313,
        0x20BF_EB89,
        0xB251_4A1A,
    ]
    .into_iter()
    .collect();
    assert_eq!(template, read);
    let group: Vec<u32> = FIELDS.iter().filter(|d| d.part == Part::Group).map(|d| d.key).collect();
    assert_eq!(group, [MEMBERS]);
    for d in &FIELDS {
        if let Some((min, max)) = d.count {
            assert!(min <= max && max <= ssx_content::limits::MAX_LIST, "0x{:08x}", d.key);
        }
    }
}

#[test]
fn field_types_follow_the_layout() {
    use ssx_content::data::schema::{FieldType, Scalar};
    let by = |key: u32| FIELDS.iter().find(|d| d.key == key).unwrap();
    match fields::field_type(by(0x1FEF_6756), &[]) {
        FieldType::List { elem, min: 1, max: 51, .. } => {
            assert!(matches!(*elem, FieldType::Tuple(ref t) if t.len() == 2))
        }
        t => panic!("{t:?}"),
    }
    match fields::field_type(by(0x446D_D69D), &[]) {
        FieldType::List { elem, .. } => assert!(matches!(*elem, FieldType::Tuple(ref t) if t.len() == 5)),
        t => panic!("{t:?}"),
    }
    let groups = fields::field_type(by(0x1A3F_D5C3), &["equipment/0x155da562".to_string()]);
    match groups {
        FieldType::List { elem, min: 5, max: 5, .. } => {
            assert!(matches!(*elem, FieldType::Scalar(Scalar::Text { ref one_of, .. }) if one_of.len() == 1))
        }
        t => panic!("{t:?}"),
    }
}
