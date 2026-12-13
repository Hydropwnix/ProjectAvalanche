use super::*;

fn lighting(id: &str, blend: f32) -> SceneValue {
    SceneValue::Lighting { id: id.into(), blend }
}

fn weather(p: Option<f32>, s: Option<f32>, d: Option<[f32; 3]>) -> SceneValue {
    SceneValue::Weather(WeatherValues { precipitation: p, wind_speed: s, wind_direction: d })
}

#[test]
fn the_newest_entry_of_a_field_is_in_force_as_on_the_game_s_stacks() {
    let mut s = Scene::default();
    assert!(s.top(SceneField::Lighting).is_none());
    s.set("a", lighting("ssx:lighting/day_sunny", 2.0)).unwrap();
    s.set("b", lighting("ssx:lighting/whiteout", 10.0)).unwrap();
    s.set("a", SceneValue::Sky { id: "a:sky/stars".into() }).unwrap();
    assert_eq!(s.top(SceneField::Lighting).map(|e| e.package.as_str()), Some("b"));
    assert_eq!(s.blend(SceneField::Lighting), 10.0);
    s.set("a", lighting("ssx:lighting/dusk", 4.0)).unwrap();
    assert_eq!(s.top(SceneField::Lighting).unwrap().value, lighting("ssx:lighting/dusk", 4.0));
    assert_eq!(s.entries().len(), 3);
    assert!(s.clear("a", SceneField::Lighting, 3.0));
    assert_eq!(s.top(SceneField::Lighting).unwrap().value, lighting("ssx:lighting/whiteout", 10.0));
    assert_eq!(s.blend(SceneField::Lighting), 3.0);
    assert!(!s.clear("a", SceneField::Lighting, 3.0), "nothing of a's left to clear");
    assert!(s.withdraw("a"));
    assert!(s.top(SceneField::Sky).is_none());
    assert!(s.reset());
    assert!(s.is_empty() && !s.reset());
}

#[test]
fn refusals_name_their_reason() {
    let mut s = Scene::default();
    let refused = |s: &mut Scene, p: &str, v: SceneValue| s.set(p, v).unwrap_err().to_string();
    assert!(refused(&mut s, "Bad Name", lighting("ssx:lighting/day", 0.0)).contains("not a package name"));
    assert!(refused(&mut s, "a", lighting("ssx:sky/day", 0.0)).contains("lighting"));
    assert!(refused(&mut s, "a", lighting("pkg:lighting/day", 0.0)).contains("of the disc"));
    assert!(refused(&mut s, "a", lighting("ssx:lighting/day", 61.0)).contains("blend"));
    assert!(refused(&mut s, "a", lighting("ssx:lighting/day", f32::NAN)).contains("blend"));
    assert!(refused(&mut s, "a", SceneValue::PostFx { id: "ssx:postfx/x".into(), blend: -1.0 }).contains("blend"));
    assert!(refused(&mut s, "a", SceneValue::Sky { id: "a:sky/".into() }).contains("sky"));
    assert!(refused(&mut s, "a", weather(None, None, None)).contains("no channel"));
    assert!(refused(&mut s, "a", weather(Some(1.5), None, None)).contains("precipitation"));
    assert!(refused(&mut s, "a", weather(None, Some(20.5), None)).contains("wind speed"));
    assert!(refused(&mut s, "a", weather(None, Some(f32::INFINITY), None)).contains("wind speed"));
    assert!(refused(&mut s, "a", weather(None, None, Some([1.0, 1.0, 0.0]))).contains("unit vector"));
    assert!(refused(&mut s, "a", weather(None, None, Some([f32::NAN, 0.0, 0.0]))).contains("unit vector"));
    for k in 0..MAX_PACKAGES_PER_FIELD {
        s.set(&format!("p{k}"), weather(Some(0.5), None, None)).unwrap();
    }
    let full = s.set("p9", weather(Some(0.5), None, None)).unwrap_err();
    assert_eq!(full, SceneRefusal::Full(SceneField::Weather));
    assert!(full.to_string().contains("at most 8"));
    s.set("p0", weather(None, Some(5.0), Some([0.0, 0.0, 1.0]))).unwrap();
    assert!(!s.is_empty() && s.entries().len() == MAX_PACKAGES_PER_FIELD);
}

fn full_view() -> SceneView {
    let long = |kind: &str| format!("ssx:{kind}/{}", "x".repeat(MAX_ID - 5 - kind.len()));
    let mut s = Scene::default();
    s.set("a", lighting(&long("lighting"), MAX_BLEND_S)).unwrap();
    s.set("a", SceneValue::Sky { id: long("sky") }).unwrap();
    s.set("a", weather(Some(1.0), Some(20.0), Some([0.0, 1.0, 0.0]))).unwrap();
    s.set("a", SceneValue::PostFx { id: long("postfx"), blend: MAX_BLEND_S }).unwrap();
    s.view()
}

#[test]
fn the_view_round_trips_and_the_largest_is_its_bound() {
    let full = full_view();
    assert_eq!(full.encode().len(), MAX_SCENE_SIZE);
    for v in [SceneView::default(), full] {
        assert_eq!(SceneView::decode(&v.encode()).unwrap(), v);
    }
    let mut s = Scene::default();
    s.set("a", weather(Some(0.25), None, None)).unwrap();
    s.set("b", weather(None, None, Some([-1.0, 0.0, 0.0]))).unwrap();
    s.clear("b", SceneField::Weather, 4.0);
    let v = s.view();
    assert_eq!(v.get(SceneField::Weather), Some(&weather(Some(0.25), None, None)));
    assert_eq!((v.blend(SceneField::Weather), v.get(SceneField::Lighting)), (4.0, None));
    assert_eq!(SceneView::decode(&v.encode()).unwrap(), v);
}

#[test]
fn a_hostile_view_is_refused() {
    let full = full_view().encode();
    for n in 0..full.len() {
        assert!(SceneView::decode(&full[..n]).is_err(), "a view cut at {n}");
    }
    for k in 0..full.len() {
        for bit in [0x01, 0x80, 0xA5] {
            let mut b = full.clone();
            b[k] ^= bit;
            if let Ok(v) = SceneView::decode(&b) {
                assert_eq!(v.encode(), b, "a flipped byte {k} decodes only to its own bytes");
            }
        }
    }
    let one = |v: SceneValue| {
        let mut s = Scene::default();
        s.set("a", v).unwrap();
        s.view().encode()
    };
    let light = one(lighting("ssx:lighting/day", 1.0));
    let mut unknown = light.clone();
    unknown[0] |= 0x10;
    assert!(SceneView::decode(&unknown).unwrap_err().to_string().contains("unknown field"));
    let mut kind = light.clone();
    kind[7..15].copy_from_slice(b"material");
    assert!(SceneView::decode(&kind).is_err(), "an id of another kind");
    let mut package = light.clone();
    package[3..6].copy_from_slice(b"abc");
    assert!(SceneView::decode(&package).unwrap_err().to_string().contains("of the disc"));
    let mut blend = light.clone();
    let at = blend.len() - 16;
    blend[at..at + 4].copy_from_slice(&61.0f32.to_be_bytes());
    assert!(SceneView::decode(&blend).unwrap_err().to_string().contains("blend"));
    let mut tail = light.clone();
    tail.push(0);
    assert!(SceneView::decode(&tail).unwrap_err().to_string().contains("after its end"));
    assert!(SceneView::decode(&vec![0; MAX_SCENE_SIZE + 1]).is_err());
    let wind = one(weather(None, None, Some([0.0, 0.0, 1.0])));
    let mut flags = wind.clone();
    flags[1] |= 8;
    assert!(SceneView::decode(&flags).unwrap_err().to_string().contains("unknown channel"));
    let mut long = wind.clone();
    long[2..6].copy_from_slice(&2.0f32.to_be_bytes());
    assert!(SceneView::decode(&long).unwrap_err().to_string().contains("unit vector"));
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut decoded = 0;
    for _ in 0..200_000 {
        let mut b = Vec::new();
        for _ in 0..(x % 96) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            b.push(x as u8);
        }
        if let Ok(v) = SceneView::decode(&b) {
            assert_eq!(v.encode(), b);
            decoded += 1;
        }
    }
    assert!(decoded < 200_000);
}
