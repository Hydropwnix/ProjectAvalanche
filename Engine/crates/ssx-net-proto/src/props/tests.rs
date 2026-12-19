use super::*;

const T: PropTransform = PropTransform { position: [1.0, 2.0, 3.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: 1.0 };

fn span(prop: u32, object: u8, from: u32, until: Option<u32>) -> PropSpan {
    PropSpan { prop, object, transform: T, from, until }
}

fn view() -> PropsView {
    let objects = vec!["ssx:object/worlds/geometry/box_a".to_string(), "gm:object/rail".to_string()];
    let spans = vec![span(1, 0, 10, Some(40)), span(1, 0, 40, None), span(2, 1, 12, Some(13))];
    PropsView::new(objects, spans).expect("a view")
}

#[test]
fn a_span_is_present_from_the_step_nearest_its_start_to_the_one_before_its_end() {
    let v = view();
    let at = |t: f64| v.present(t).map(|s| (s.prop, s.from)).collect::<Vec<_>>();
    assert!(at(9.0).is_empty());
    assert_eq!(at(9.5), [(1, 10)], "within half a tick of the start");
    assert_eq!(at(12.0), [(1, 10), (2, 12)]);
    assert_eq!(at(12.4), [(1, 10), (2, 12)]);
    assert_eq!(at(12.5), [(1, 10)], "the step nearest the end is the first without it");
    assert_eq!(at(39.0), [(1, 10)]);
    assert_eq!(at(39.5), [(1, 40)], "a move: the next span at the same step");
    assert_eq!(at(1.0e9), [(1, 40)]);
}

#[test]
fn a_view_reads_back_and_the_largest_stays_within_its_bound() {
    let v = view();
    let bytes = v.encode();
    assert_eq!(PropsView::decode(&bytes), Ok(v));
    let objects: Vec<String> = (0..MAX_PROP_OBJECTS).map(|i| format!("p{i:02}:object/{}", "x".repeat(53))).collect();
    assert_eq!(objects.iter().map(String::len).sum::<usize>(), MAX_PROP_OBJECT_BYTES);
    let spans: Vec<PropSpan> =
        (0..MAX_PROP_SPANS as u32).map(|i| span(i, (i % 16) as u8, u32::MAX - 2, Some(u32::MAX - 1))).collect();
    let big = PropsView::new(objects, spans).expect("the largest view");
    let bytes = big.encode();
    assert_eq!(bytes.len(), MAX_PROPS_SIZE);
    assert_eq!(PropsView::decode(&bytes), Ok(big));
    assert_eq!(MAX_PROPS_SIZE, 4738);
}

#[test]
fn every_rule_refuses_its_breach() {
    let o = || vec!["a:object/box".to_string()];
    let bad = |objects: Vec<String>, spans: Vec<PropSpan>| PropsView::new(objects, spans).unwrap_err();
    assert!(bad(vec!["a:model/box".into()], vec![span(1, 0, 1, None)]).contains("object"));
    assert!(bad(vec!["a:object/box".into(), "a:object/box".into()], vec![span(1, 0, 1, None)]).contains("twice"));
    assert!(bad(vec!["a:object/box".into(), "a:object/b".into()], vec![span(1, 0, 1, None)]).contains("no span"));
    assert!(bad(o(), vec![span(1, 1, 1, None)]).contains("no object 1"));
    let mut far = span(1, 0, 1, None);
    far.transform.position[1] = 2.0e5;
    assert!(bad(o(), vec![far]).contains("position"));
    far.transform.position[1] = f32::NAN;
    assert!(bad(o(), vec![far]).contains("position"));
    let mut turned = span(1, 0, 1, None);
    turned.transform.rotation = [0.0, 0.0, 0.0, 1.01];
    assert!(bad(o(), vec![turned]).contains("unit quaternion"));
    let mut big = span(1, 0, 1, None);
    big.transform.scale = 16.5;
    assert!(bad(o(), vec![big]).contains("scale"));
    big.transform.scale = 0.0;
    assert!(bad(o(), vec![big]).contains("scale"));
    assert!(bad(o(), vec![span(1, 0, 5, Some(5))]).contains("ends before"));
    assert!(bad(o(), vec![span(2, 0, 1, None), span(1, 0, 1, None)]).contains("not after"));
    assert!(bad(o(), vec![span(1, 0, 1, Some(9)), span(1, 0, 5, None)]).contains("before the prop's span"));
    assert!(bad(o(), vec![span(1, 0, 1, None), span(1, 0, 5, None)]).contains("before the prop's span"));
    let many: Vec<PropSpan> = (0..=MAX_PROPS as u32).map(|i| span(i, 0, 1, None)).collect();
    assert!(bad(o(), many).contains("props"));
    let bytes = view().encode();
    let mut flags = bytes.clone();
    let at = 1 + 2 + 32 + 2 + 14 + 1 + 4 + 1;
    assert_eq!(flags[at], F_UNTIL);
    flags[at] |= 2;
    assert!(PropsView::decode(&flags).is_err());
    let mut long = bytes.clone();
    long.push(0);
    assert!(PropsView::decode(&long).is_err());
    for n in 0..bytes.len() {
        assert!(PropsView::decode(&bytes[..n]).is_err(), "cut at {n}");
    }
    assert!(PropsView::decode(&vec![0; MAX_PROPS_SIZE + 1]).is_err());
    assert_eq!(PropsView::decode(&[0, 0]), Ok(PropsView::default()));
}
