use super::*;

fn tu(version: u32, byte: u8) -> TitleUpdate {
    TitleUpdate::new(version, [byte; 32]).unwrap()
}

#[test]
fn the_json_form_has_one_spelling() {
    let a = tu(0x0302, 0xA1);
    let json = serde_json::to_string(&a).unwrap();
    assert_eq!(json, format!("{{\"version\":770,\"id\":\"{}\"}}", "a1".repeat(32)));
    assert_eq!(serde_json::from_str::<TitleUpdate>(&json).unwrap(), a);
    let refused = [
        format!("{{\"version\":0,\"id\":\"{}\"}}", "a1".repeat(32)),
        format!("{{\"version\":770,\"id\":\"{}\"}}", "A1".repeat(32)),
        format!("{{\"version\":770,\"id\":\"{}\"}}", "a1".repeat(31)),
        format!("{{\"version\":770,\"id\":\"{}\",\"extra\":1}}", "a1".repeat(32)),
        "{\"version\":770}".to_string(),
        format!("{{\"version\":-1,\"id\":\"{}\"}}", "a1".repeat(32)),
        format!("{{\"version\":4294967296,\"id\":\"{}\"}}", "a1".repeat(32)),
        format!("{{\"version\":\"3.02\",\"id\":\"{}\"}}", "a1".repeat(32)),
    ];
    for text in refused {
        assert!(serde_json::from_str::<TitleUpdate>(&text).is_err(), "{text}");
    }
}

#[test]
fn the_label_tells_two_builds_of_one_version_apart() {
    assert_eq!(tu(0x0302, 0xA1).label(), "3.02 (a1a1a1a1)");
    assert_eq!(tu(0x0102, 0x0F).label(), "1.02 (0f0f0f0f)");
    assert_ne!(tu(0x0302, 1).label(), tu(0x0302, 2).label());
    assert_eq!(state_text(None), "none");
}

#[test]
fn a_state_on_the_wire_reads_back_or_is_refused() {
    for state in [None, Some(tu(0x0302, 7)), Some(tu(u32::MAX, 0))] {
        let mut out = Vec::new();
        put_state(&mut out, state.as_ref());
        let mut r = Cursor(&out);
        assert_eq!(read_state(&mut r).unwrap(), state);
        assert!(r.0.is_empty());
        assert!(out.len() <= MAX_STATE_SIZE);
        for cut in 0..out.len() {
            assert!(read_state(&mut Cursor(&out[..cut])).is_err(), "cut at {cut}");
        }
    }
    for first in 2..=255u8 {
        assert!(read_state(&mut Cursor(&[first; MAX_STATE_SIZE])).is_err());
    }
    let mut zero = vec![1u8, 0, 0, 0, 0];
    zero.extend_from_slice(&[9; 32]);
    assert!(read_state(&mut Cursor(&zero)).is_err(), "the version 0");
}

#[test]
fn a_mismatch_is_two_states_that_differ() {
    let (a, b, c) = (tu(0x0302, 1), tu(0x0302, 2), tu(0x0102, 1));
    assert_eq!(TitleUpdateMismatch::of(None, None), None);
    assert_eq!(TitleUpdateMismatch::of(Some(a), Some(a)), None);
    for (server, client) in [(Some(a), None), (None, Some(a)), (Some(a), Some(b)), (Some(a), Some(c))] {
        let m = TitleUpdateMismatch::of(server, client).unwrap();
        let mut out = Vec::new();
        m.put(&mut out);
        let mut r = Cursor(&out);
        assert_eq!(TitleUpdateMismatch::read(&mut r).unwrap(), m);
        assert!(r.0.is_empty());
    }
    let mut equal = Vec::new();
    TitleUpdateMismatch { server: Some(a), client: Some(a) }.put(&mut equal);
    assert!(TitleUpdateMismatch::read(&mut Cursor(&equal)).is_err());
    assert!(TitleUpdateMismatch::read(&mut Cursor(&[0, 0])).is_err());
}

#[test]
fn the_servers_text_names_both_states() {
    let a = tu(0x0302, 0xA1);
    let has = TitleUpdateMismatch::of(Some(a), None).unwrap().text();
    assert!(has.contains("plays with title update 3.02 (a1a1a1a1)") && has.contains("without it"), "{has}");
    let none = TitleUpdateMismatch::of(None, Some(a)).unwrap().text();
    assert!(none.contains("without a title update") && none.contains("3.02 (a1a1a1a1)"), "{none}");
    let other = TitleUpdateMismatch::of(Some(a), Some(tu(0x0302, 0xB2))).unwrap().text();
    assert!(other.contains("a1a1a1a1") && other.contains("b2b2b2b2"), "{other}");
}
