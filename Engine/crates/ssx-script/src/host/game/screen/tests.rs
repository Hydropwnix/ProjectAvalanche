use super::*;

fn key(path: &str) -> AnchorKey {
    ("ssx:ui/views/equipment".into(), path.into())
}

fn view() -> AnchorView {
    AnchorView {
        stage: [10.0, 20.0, 300.0, 40.0],
        window: None,
        visible: true,
        alpha: 1.0,
        kind: "list",
        transition: "shown",
        focus: Some((2, [10.0, 60.0, 300.0, 40.0])),
    }
}

fn get<'a>(t: &'a NetValue, k: &str) -> Option<&'a NetValue> {
    let NetValue::Table(t) = t else { return None };
    t.iter().find(|(n, _)| *n == NetValue::String(k.as_bytes().to_vec())).map(|(_, v)| v)
}

#[test]
fn reads_and_watches_are_capped_per_package() {
    let mut s = ScreenState::default();
    for _ in 0..READS_PER_FRAME {
        s.count_read("a").unwrap();
    }
    assert!(s.count_read("a").unwrap_err().contains("64 anchor reads"));
    s.count_read("b").unwrap();
    for n in 0..MAX_WATCHES {
        assert_eq!(s.watch("a", key(&format!("c{n}"))).unwrap(), None);
    }
    assert!(s.watch("a", key("c0")).is_ok(), "the same anchor again");
    assert!(s.watch("a", key("more")).unwrap_err().contains("32 anchors"));
    assert!(s.watch("b", key("more")).is_ok());
    assert!(s.forget("a", &key("c0")) && !s.forget("a", &key("c0")));
    assert_eq!(s.wanted().len(), MAX_WATCHES, "a's 31, b's 1");
}

#[test]
fn calls_go_only_to_the_packages_own_movie_within_the_cap() {
    let mut s = ScreenState::default();
    let mut o = ScreenOrders::default();
    let movies = [("pkg:ui/shop".to_string(), "pkg".to_string()), ("ssx:ui/views/equipment".into(), "pkg".into())];
    assert!(s.call(&mut o, &movies, "other", "pkg:ui/shop", "f", vec![]).is_err(), "another package's movie");
    assert!(s.call(&mut o, &movies, "pkg", "pkg:ui/gone", "f", vec![]).is_err(), "not on the screen");
    let first = s.call(&mut o, &movies, "pkg", "ssx:ui/views/equipment", "f", vec![NetValue::Bool(true)]).unwrap();
    for _ in 1..CALLS_PER_FRAME {
        s.call(&mut o, &movies, "pkg", "pkg:ui/shop", "f", vec![]).unwrap();
    }
    assert!(s.call(&mut o, &movies, "pkg", "pkg:ui/shop", "f", vec![]).unwrap_err().contains("64 movie calls"));
    assert_eq!(o.calls.len(), CALLS_PER_FRAME);
    assert_eq!(o.calls[0].id, first);
    assert_eq!(o.calls.last().map(|c| c.id), Some(first + CALLS_PER_FRAME as u64 - 1));
}

#[test]
fn an_anchor_record_stays_within_its_type() {
    let v = anchor_value(&view());
    for k in ["stage", "visible", "alpha", "kind", "transition", "item", "cell"] {
        assert!(get(&v, k).is_some(), "{k}");
    }
    assert!(get(&v, "window").is_none());
    assert_eq!(get(&v, "item"), Some(&NetValue::Number(2.0)));
    let wild = AnchorView {
        stage: [f32::NAN, -1.0e30, 1.0e30, f32::INFINITY],
        alpha: 2.5,
        focus: None,
        window: Some([0.0, 0.0, 1920.0, 1080.0]),
        ..view()
    };
    let v = anchor_value(&wild);
    assert_eq!(get(&v, "alpha"), Some(&NetValue::Number(1.0)));
    let stage = get(&v, "stage").unwrap();
    let n = |k| get(stage, k).cloned();
    assert_eq!(
        [n("x"), n("y"), n("width"), n("height")],
        [0.0, -MAX_COORD, MAX_COORD, 0.0].map(|x| Some(NetValue::Number(x)))
    );
    assert!(get(&v, "window").is_some() && get(&v, "item").is_none() && get(&v, "cell").is_none());
}
