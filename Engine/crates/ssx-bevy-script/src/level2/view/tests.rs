use ssx_script::host::game::view::{Orbit, Source, Subject, ViewReport, WantedImage, WantedView};

use super::*;

fn spec() -> ViewSpec {
    let subject = Subject::Object { object: "ssx:object/flag_pole_prayer_blua_gameobject".parse().unwrap() };
    ViewSpec { subject, clip: None, lighting: None, orbit: Orbit::default() }
}

fn wanted(version: u64, serial: u64) -> ViewSync {
    let views = vec![WantedView { package: "shop".into(), n: 1, version, spec: spec() }];
    let source = Source::Render { spec: spec(), size: [8, 8] };
    let images = vec![WantedImage { package: "shop".into(), name: "icon".into(), serial, source }];
    ViewSync { views, images, user_images: Vec::new() }
}

#[test]
fn refusals_are_reported_once_and_what_goes_lets_go() {
    let (mut v, mut engine) = (Views::default(), ModelViews::default());
    let step = |v: &mut Views, engine: &mut ModelViews, w: &ViewSync| {
        converge::views(v, w, engine, 0.0);
        converge::images(v, w, engine);
        converge::report(v, engine)
    };
    let r = step(&mut v, &mut engine, &wanted(3, 4));
    let why = "model views: no data folder is set".to_string();
    assert_eq!(r.views[&("shop".into(), 1)], (3, ViewReport::Failed(why.clone())));
    assert_eq!(r.images[&("shop".into(), "icon".into())], (4, Err(why.clone())));
    assert_eq!(step(&mut v, &mut engine, &wanted(3, 4)), r, "the same state: nothing asked again");
    let r = step(&mut v, &mut engine, &wanted(5, 6));
    assert_eq!(r.views[&("shop".into(), 1)].0, 5);
    assert_eq!(r.images[&("shop".into(), "icon".into())].0, 6);
    assert!(v.resolve(&LiveId::view("shop", 1).unwrap()).is_none(), "a view that did not open draws nothing");
    let r = step(&mut v, &mut engine, &ViewSync::default());
    assert!(r.views.is_empty() && r.images.is_empty());
    assert!(v.open.is_empty() && v.pictures.is_empty() && v.running.is_empty());
}

#[test]
fn a_view_opened_as_another_closes_takes_its_slot() {
    bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
    let (mut v, mut engine) = (Views::default(), ModelViews::default());
    engine.set_data_root(&std::env::temp_dir().join(format!("ssx-no-disc-{}", std::process::id())));
    let wanted = |ns: &[u32]| {
        let view = |n: u32| WantedView { package: "shop".into(), n, version: u64::from(n), spec: spec() };
        ViewSync { views: ns.iter().map(|&n| view(n)).collect(), images: Vec::new(), user_images: Vec::new() }
    };
    converge::views(&mut v, &wanted(&[1, 2]), &mut engine, 0.0);
    converge::views(&mut v, &wanted(&[1, 3]), &mut engine, 0.0);
    let r = converge::report(&v, &engine);
    assert_eq!(r.views.keys().map(|k| k.1).collect::<Vec<_>>(), [1, 3]);
    assert!(r.views.values().all(|(_, s)| *s == ViewReport::Loading), "{r:?}");
    assert!(v.resolve(&LiveId::view("shop", 3).unwrap()).is_some(), "the new view has a slot to draw");
}

#[test]
fn a_packages_pixels_are_its_image_at_once() {
    use ssx_script::host::game::view::Rgba;
    let (mut v, mut engine) = (Views::default(), ModelViews::default());
    let wanted = |serial: u64, rgba: &[u8]| {
        let source = Source::Pixels { size: [2, 1], rgba: Rgba(std::sync::Arc::new(rgba.to_vec())) };
        let images = vec![WantedImage { package: "chart".into(), name: "bars".into(), serial, source }];
        ViewSync { views: Vec::new(), images, user_images: Vec::new() }
    };
    let id = LiveId::generated("chart", "bars").unwrap();
    let texels = |v: &Views| match v.resolve(&id) {
        Some(LiveImage::Picture(p)) => (p.width, p.height, p.rgba.clone()),
        _ => (0, 0, Vec::new()),
    };
    converge::images(&mut v, &wanted(7, &[255, 0, 0, 255, 0, 0, 255, 255]), &mut engine);
    assert_eq!(converge::report(&v, &engine).images[&("chart".into(), "bars".into())], (7, Ok([2, 1])));
    assert_eq!(texels(&v), (2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]));
    assert_eq!(v.picture("chart", "bars").map(|(serial, _)| serial), Some(7));
    assert_eq!(engine.waiting("chart"), 0, "no render started");
    converge::images(&mut v, &wanted(9, &[0, 255, 0, 255, 0, 255, 0, 255]), &mut engine);
    assert_eq!(texels(&v).2, vec![0, 255, 0, 255, 0, 255, 0, 255]);
    converge::images(&mut v, &ViewSync::default(), &mut engine);
    assert!(v.resolve(&id).is_none() && v.picture("chart", "bars").is_none());
}

fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut writer = e.write_header().unwrap();
    writer.write_image_data(&rgba.repeat((w * h) as usize)).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn a_user_image_is_made_when_drawn_and_let_go() {
    use ssx_script::host::game::view::UserImageReport;
    use std::time::Duration;
    let root = std::env::temp_dir().join(format!("ssx-user-images-{}", std::process::id()));
    let folder = root.join("shop").join("image");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("cover.png"), png(3000, 6, [10, 20, 30, 255])).unwrap();
    std::fs::write(folder.join("bad.png"), b"not a picture").unwrap();
    let mut v = Views::default();
    v.users.set_root(root.clone());
    let readers = vec!["shop".to_string()];
    let image = |p: &str, n: &str| LiveId::user(p, ssx_content::user::FileKind::Image, n).unwrap();
    let (cover, bad, other) = (image("shop", "cover"), image("shop", "bad"), image("other", "cover"));
    let mut t = Duration::ZERO;
    fn frames(v: &mut Views, t: &mut Duration, ids: &[&LiveId], readers: &[String], done: &dyn Fn(&Views) -> bool) {
        for _ in 0..1000 {
            ids.iter().for_each(|id| _ = v.resolve(id));
            v.users.run(readers, *t);
            if done(v) {
                return;
            }
            *t += Duration::from_millis(10);
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("not done in 10 s: {:?}", v.users.report());
    }
    let key = |id: &LiveId| match id {
        LiveId::User { package, kind, name } => (package.clone(), *kind, name.clone()),
        _ => unreachable!(),
    };
    let size = |v: &Views, id: &LiveId| match v.resolve(id) {
        Some(LiveImage::Picture(p)) => Some((p.width, p.height, p.rgba[..4].to_vec())),
        _ => None,
    };
    assert!(v.resolve(&cover).is_none(), "nothing before it is made");
    v.users.run(&readers, t);
    assert_eq!(v.users.report().get(&key(&cover)), Some(&UserImageReport::Loading));
    frames(&mut v, &mut t, &[&cover, &bad, &other], &readers, &|v| {
        v.resolve(&cover).is_some() && matches!(v.users.report().get(&key(&bad)), Some(UserImageReport::Failed(_)))
    });
    assert_eq!(size(&v, &cover), Some((1500, 3, vec![10, 20, 30, 255])), "level 1 of 3 000 × 6");
    assert_eq!(v.users.report().get(&key(&cover)), Some(&UserImageReport::Ready([1500, 3])));
    let Some(UserImageReport::Failed(why)) = v.users.report().get(&key(&bad)) else { panic!("{:?}", v.users.report()) };
    assert!(why.contains("bad.png") && !why.contains(root.to_str().unwrap()), "{why}");
    assert!(v.users.report().get(&key(&other)).is_none(), "a package the host does not name makes none");
    std::fs::write(folder.join("cover.png"), png(2, 2, [200, 0, 0, 255])).unwrap();
    frames(&mut v, &mut t, &[&cover], &readers, &|v| size(v, &cover).is_some_and(|s| s.0 == 2));
    assert_eq!(size(&v, &cover), Some((2, 2, vec![200, 0, 0, 255])), "the changed file made again");
    v.users.run(&readers, t);
    t += super::user::IDLE;
    v.users.run(&readers, t);
    assert!(v.resolve(&cover).is_none() && v.users.report().is_empty(), "not asked for 5 s: let go");
    frames(&mut v, &mut t, &[&cover], &readers, &|v| v.resolve(&cover).is_some());
    v.users.run(&[], t);
    assert!(v.resolve(&cover).is_none() && v.users.report().is_empty(), "its package no longer named: let go");
    for _ in 0..1000 {
        if !v.users.busy() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        v.users.run(&[], t);
    }
    assert!(!v.users.busy(), "the workers came back within 10 s");
    std::fs::remove_dir_all(&root).unwrap();
    assert!(!root.exists(), "nothing made again after the removal");
}
