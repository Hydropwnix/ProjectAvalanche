use std::time::Duration;

use ssx_content::live::LiveId;

use super::*;

fn rider(name: &str) -> ViewSpec {
    let subject = Subject::Rider { rider: format!("ssx:character/{name}").parse().unwrap(), items: Vec::new() };
    ViewSpec { subject, clip: None, lighting: None, orbit: Orbit::default() }
}

const T: Duration = Duration::from_secs(10);

#[test]
fn views_are_capped_numbered_and_versioned() {
    let mut v = Views::default();
    let a = v.open("shop", rider("zoe"), T).unwrap();
    assert_eq!(a.to_string(), "shop:view/1");
    let b = v.open("other", rider("mac"), T).unwrap();
    assert_eq!(b.to_string(), "other:view/1");
    assert!(v.open("shop", rider("elise"), T).unwrap_err().contains("at most 2"));
    let s1 = v.sync();
    assert_eq!(s1.views.len(), 2);
    assert!(Arc::ptr_eq(&s1, &v.sync()), "no change, the same state");
    v.set("shop", 1, rider("zoe")).unwrap();
    assert!(Arc::ptr_eq(&s1, &v.sync()), "the same spec is no change");
    v.set("shop", 1, rider("elise")).unwrap();
    let s2 = v.sync();
    assert_ne!(s1.views[1].version, s2.views[1].version);
    assert!(v.close("shop", 1));
    assert!(!v.close("shop", 1));
    assert!(v.set("shop", 1, rider("zoe")).is_err());
    assert!(!v.exists(&a) && v.exists(&b));
    assert_eq!(v.open("shop", rider("zoe"), T).unwrap().to_string(), "shop:view/2", "numbers are not reused");
    let mut bad = rider("zoe");
    bad.orbit.pitch = 120.0;
    assert!(v.set("shop", 2, bad).is_err());
}

#[test]
fn opens_and_renders_are_held_to_their_rates() {
    let mut v = Views::default();
    for k in 0..OPENS_PER_SECOND {
        let id = v.open("shop", rider("zoe"), T).unwrap();
        let LiveId::View { n, .. } = id else { panic!() };
        if k + 1 < OPENS_PER_SECOND {
            v.close("shop", n);
        }
    }
    assert!(v.close("shop", OPENS_PER_SECOND as u32));
    assert!(v.open("shop", rider("zoe"), T).unwrap_err().contains("in a second"));
    assert!(v.open("shop", rider("zoe"), T + Duration::from_secs(1)).is_ok());
    let none = ViewsFrame::default();
    assert!(v.render("shop", "a", rider("zoe"), [64, 64], T, &none).is_ok());
    assert!(v.render("shop", "b", rider("zoe"), [64, 64], T, &none).is_ok());
    assert!(v.render("shop", "c", rider("zoe"), [64, 64], T, &none).unwrap_err().contains("in a second"));
    for bad in [[0, 4], [4, MAX_RENDER_SIDE + 1]] {
        assert!(v.render("shop", "d", rider("zoe"), bad, T + Duration::from_secs(5), &none).is_err());
    }
    assert!(v.render("shop", "Bad Name", rider("zoe"), [4, 4], T + Duration::from_secs(5), &none).is_err());
}

#[test]
fn renders_not_done_and_image_memory_are_capped() {
    let mut v = Views::default();
    let mut frame = ViewsFrame::default();
    let at = |k: u64| T + Duration::from_secs(k);
    for k in 0..MAX_PENDING_RENDERS as u64 {
        v.render("shop", &format!("i{k}"), rider("zoe"), [8, 8], at(k), &frame).unwrap();
    }
    let e = v.render("shop", "late", rider("zoe"), [8, 8], at(10), &frame).unwrap_err();
    assert!(e.contains("not done"), "{e}");
    let id: LiveId = LiveId::generated("shop", "i0").unwrap();
    assert_eq!(v.state(&id, &frame), ("loading", None));
    let serial = v.sync().images.iter().find(|i| i.name == "i0").unwrap().serial;
    frame.images.insert(("shop".into(), "i0".into()), (serial, Ok([8, 8])));
    assert_eq!(v.state(&id, &frame), ("ready", None));
    assert!(v.render("shop", "late", rider("zoe"), [8, 8], at(11), &frame).is_ok());
    let mut v = Views::default();
    let mut frame = ViewsFrame::default();
    let side = MAX_RENDER_SIDE;
    for k in 0..16u64 {
        let name = format!("big{k}");
        v.render("shop", &name, rider("zoe"), [side, side], at(k), &frame).unwrap();
        let serial = v.sync().images.iter().find(|i| i.name == name).unwrap().serial;
        frame.images.insert(("shop".into(), name), (serial, Ok([side, side])));
    }
    assert!(v.render("shop", "big16", rider("zoe"), [side, side], at(20), &frame).unwrap_err().contains("bytes"));
    assert!(v.render("shop", "big3", rider("zoe"), [side, side], at(21), &frame).is_ok());
    assert!(v.render("other", "big0", rider("zoe"), [side, side], at(22), &frame).is_ok(), "per package");
    assert!(v.remove_image("shop", "big3"));
    assert!(!v.exists(&LiveId::generated("shop", "big3").unwrap()));
}

#[test]
fn a_stopped_package_lets_everything_go() {
    let mut v = Views::default();
    let view = v.open("shop", rider("zoe"), T).unwrap();
    let img = v.render("shop", "icon", rider("zoe"), [8, 8], T, &ViewsFrame::default()).unwrap();
    let kept = v.open("other", rider("mac"), T).unwrap();
    v.sync();
    v.package_stopped("shop");
    let s = v.sync();
    assert_eq!((s.views.len(), s.images.len()), (1, 0));
    assert!(!v.exists(&view) && !v.exists(&img) && v.exists(&kept));
    assert_eq!(v.state(&view, &ViewsFrame::default()), ("closed", None));
    assert_eq!(v.state(&img, &ViewsFrame::default()), ("none", None));
}
