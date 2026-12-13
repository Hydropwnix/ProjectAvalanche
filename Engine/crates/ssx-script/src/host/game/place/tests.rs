use std::time::Duration;

use super::*;

const T: Duration = Duration::from_secs(10);

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn effect() -> PlaceSpec {
    PlaceSpec::Effect(EffectSpec {
        particles: id("ssx:particles/fx/lynx/fx_spray_carve"),
        effect: None,
        place: Place::At([0.0, 10.0, 0.0]),
        node: Node::default(),
    })
}

fn light() -> PlaceSpec {
    PlaceSpec::Light(LightSpec::new(LightKind::Point, Place::Rider { joint: "Board".into() }))
}

fn model() -> PlaceSpec {
    PlaceSpec::Model(ModelSpec {
        object: id("ssx:object/sign_a"),
        at: [1.0, 2.0, 3.0],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ao: 1.0,
    })
}

fn look() -> PlaceSpec {
    PlaceSpec::Look(LookSpec { object: id("ssx:object/tree_a"), near: None, ao: Some(0.5), visible: None })
}

fn in_level() -> Places {
    let mut p = Places::default();
    assert!(p.level(Some(1)).is_empty());
    p
}

fn movie(package: &str, anchor: &str) -> WantedMovie {
    WantedMovie {
        package: package.into(),
        id: 0,
        movie: id("ssx:movie/alps"),
        screen: "ssx:ui/hud/hud_main".into(),
        anchor: anchor.into(),
        looping: false,
        paused: false,
    }
}

#[test]
fn a_placement_lives_in_a_level() {
    let mut p = Places::default();
    assert!(p.make("a", effect(), Switch::On, T).unwrap_err().contains("no level runs"));
    assert!(p.level(Some(7)).is_empty());
    let n = p.make("a", effect(), Switch::On, T).unwrap();
    assert_eq!(p.sync().level, Some(7));
    assert_eq!(p.sync().places.len(), 1);
    p.level(Some(8));
    assert_eq!(p.state("a", n, &PlacedFrame::default()).0, "removed");
    assert!(p.switch("a", n, Switch::On).unwrap_err().contains("removed"));
    assert!(p.set("a", n, effect()).unwrap_err().contains("removed"));
    assert!(!p.remove("a", n));
    let s = p.sync();
    assert!(s.places.is_empty() && s.level == Some(8));
}

#[test]
fn every_cap_refuses_with_its_reason() {
    let mut p = in_level();
    let mut t = T;
    let mut tick = || {
        t += Duration::from_millis(40);
        t
    };
    for _ in 0..MAX_EFFECTS {
        p.make("a", effect(), Switch::On, tick()).unwrap();
    }
    assert!(p.make("a", effect(), Switch::On, tick()).unwrap_err().contains("at most 64 effects"));
    for _ in 0..SCRIPT_EFFECTS - MAX_EFFECTS {
        p.make("b", effect(), Switch::On, tick()).unwrap();
    }
    assert!(p.make("c", effect(), Switch::On, tick()).unwrap_err().contains("128 effects for the scripts"));
    for _ in 0..MAX_LIGHTS {
        p.make("a", light(), Switch::On, tick()).unwrap();
    }
    assert!(p.make("a", light(), Switch::On, tick()).unwrap_err().contains("at most 4 lights"));
    for _ in 0..SCRIPT_LIGHTS - MAX_LIGHTS {
        p.make("b", light(), Switch::On, tick()).unwrap();
    }
    assert!(p.make("c", light(), Switch::On, tick()).unwrap_err().contains("8 light records"));
    for _ in 0..MAX_MODELS {
        p.make("a", model(), Switch::On, tick()).unwrap();
    }
    assert!(p.make("a", model(), Switch::On, tick()).unwrap_err().contains("at most 64 models"));
    for _ in 0..MAX_LOOKS {
        p.make("a", look(), Switch::On, tick()).unwrap();
    }
    assert!(p.make("a", look(), Switch::On, tick()).unwrap_err().contains("at most 32 objects' looks"));
    let mut q = in_level();
    for _ in 0..MAKES_PER_SECOND {
        q.make("a", effect(), Switch::On, T).unwrap();
    }
    assert!(q.make("a", effect(), Switch::On, T).unwrap_err().contains("32 placements a second"));
    q.make("a", effect(), Switch::On, T + Duration::from_secs(1)).unwrap();
}

#[test]
fn the_models_slots_are_every_packages() {
    let mut p = in_level();
    let mut t = T;
    for k in 0..SCRIPT_MODELS {
        t += Duration::from_millis(40);
        p.make(&format!("p{}", k / MAX_MODELS), model(), Switch::On, t).unwrap();
    }
    assert!(p.make("late", model(), Switch::On, t + T).unwrap_err().contains("256 model slots"));
}

#[test]
fn switches_versions_and_states() {
    let mut p = in_level();
    let n = p.make("a", effect(), Switch::On, T).unwrap();
    let w = p.get("a", n).unwrap().clone();
    let mut frame = PlacedFrame::default();
    assert_eq!(p.state("a", n, &frame).0, "loading");
    frame.places.insert(("a".into(), n), (w.version, PlaceReport::Shown));
    assert_eq!(p.state("a", n, &frame).0, "shown");
    p.switch("a", n, Switch::On).unwrap();
    assert_eq!(p.get("a", n).unwrap().serial, 1);
    assert_eq!(p.state("a", n, &frame).0, "loading");
    p.switch("a", n, Switch::Finish).unwrap();
    assert_eq!(p.state("a", n, &frame).0, "finishing");
    let v = p.get("a", n).unwrap().version;
    frame.places.insert(("a".into(), n), (v, PlaceReport::Finished));
    assert_eq!(p.state("a", n, &frame).0, "finished");
    p.switch("a", n, Switch::Off).unwrap();
    assert_eq!(p.state("a", n, &frame).0, "stopped");
    let v = p.get("a", n).unwrap().version;
    frame.places.insert(("a".into(), n), (v, PlaceReport::Failed("the game binds at most 384 effects".into())));
    assert_eq!(p.state("a", n, &frame), ("failed", Some("the game binds at most 384 effects".into())));
    let m = p.make("a", model(), Switch::On, T).unwrap();
    assert!(p.switch("a", m, Switch::Finish).unwrap_err().contains("only an effect finishes"));
    assert!(p.set("a", m, effect()).unwrap_err().contains("stays a model"));
    assert!(p.switch("b", m, Switch::Off).is_err());
    assert!(!p.remove("b", m) && p.remove("a", m));
}

#[test]
fn a_report_counts_until_the_outcome_changes() {
    let mut p = in_level();
    let m = p.make("a", model(), Switch::On, T).unwrap();
    let v = p.get("a", m).unwrap().version;
    let mut frame = PlacedFrame::default();
    frame.places.insert(("a".into(), m), (v, PlaceReport::Shown));
    for i in 1..4 {
        let k = i as f32;
        let moved = ModelSpec {
            object: id("ssx:object/sign_a"),
            at: [k, 2.0, 3.0],
            rotation: [0.0, 10.0 * k, 0.0],
            scale: [1.0; 3],
            ao: 0.5,
        };
        p.set("a", m, PlaceSpec::Model(moved)).unwrap();
        assert_eq!(p.get("a", m).unwrap().version, v + i);
        assert_eq!(p.state("a", m, &frame).0, "shown");
    }
    let on = |joint: &str, up: f32| {
        PlaceSpec::Effect(EffectSpec {
            particles: id("ssx:particles/fx/lynx/fx_spray_carve"),
            effect: None,
            place: Place::Rider { joint: joint.into() },
            node: Node { position: [0.0, up, 0.0], ..Node::default() },
        })
    };
    let e = p.make("a", on("Board", 0.0), Switch::On, T).unwrap();
    let v = p.get("a", e).unwrap().version;
    frame.places.insert(("a".into(), e), (v, PlaceReport::Failed("the local rider's rig has no joint Board".into())));
    p.set("a", e, on("Board", 1.0)).unwrap();
    assert_eq!(p.state("a", e, &frame).0, "failed");
    p.set("a", e, on("Head", 1.0)).unwrap();
    assert_eq!(p.state("a", e, &frame).0, "loading");
    let v = p.get("a", e).unwrap().version;
    frame.places.insert(("a".into(), e), (v, PlaceReport::Shown));
    assert_eq!(p.state("a", e, &frame).0, "shown");
    p.switch("a", e, Switch::On).unwrap();
    assert_eq!(p.state("a", e, &frame).0, "loading");
}

#[test]
fn a_stopped_package_leaves_nothing() {
    let mut p = in_level();
    p.make("a", effect(), Switch::On, T).unwrap();
    p.make("a", model(), Switch::On, T).unwrap();
    let keep = p.make("b", look(), Switch::On, T).unwrap();
    let h = p.hint("a", "Hold A to tuck", true, false).unwrap();
    p.play(movie("a", "mView.a"), T).unwrap();
    p.package_stopped("a");
    let s = p.sync();
    assert_eq!(s.places.len(), 1);
    assert_eq!((s.places[0].package.as_str(), s.places[0].n), ("b", keep));
    assert!(s.hints.is_empty() && s.movies.is_empty());
    assert_eq!(p.hint_state("a", h, &PlacedFrame::default()), "none");
}

#[test]
fn hints_are_one_a_package_in_a_ride_alone() {
    let mut p = Places::default();
    assert!(p.hint("a", "x", true, false).unwrap_err().contains("in a ride"));
    p.level(Some(1));
    assert!(p.hint("a", "x", false, false).unwrap_err().contains("in a ride"));
    assert!(p.hint("a", "x", true, true).unwrap_err().contains("network session"));
    assert!(p.hint("a", "", true, false).unwrap_err().contains("1 to 1024 bytes"));
    assert!(p.hint("a", &"x".repeat(MAX_HINT_BYTES + 1), true, false).is_err());
    let h = p.hint("a", "Hold A to tuck", true, false).unwrap();
    assert!(p.hint("a", "again", true, false).unwrap_err().contains("still queued or up"));
    let other = p.hint("b", "B's", true, false).unwrap();
    let mut frame = PlacedFrame::default();
    assert_eq!(p.hint_state("a", h, &frame), "queued");
    frame.hints.insert(("a".into(), h), HintReport::Shown);
    assert_eq!(p.hint_state("a", h, &frame), "shown");
    frame.hints.insert(("a".into(), h), HintReport::Closed);
    assert_eq!(p.hints_closed(&frame), vec![("a".to_string(), h)]);
    assert_eq!(p.hint_state("a", h, &frame), "closed");
    assert!(p.hints_closed(&frame).is_empty(), "raised once");
    p.hint("a", "next", true, false).unwrap();
    let gone = p.level(None);
    assert_eq!(gone.len(), 2);
    assert!(gone.contains(&("b".to_string(), other)));
    let empty = PlacedFrame::default();
    assert_eq!(p.hint_state("b", other, &empty), "closed");
    assert_eq!(p.hint_state("a", h, &empty), "none");
    p.level(Some(2));
    assert_eq!(p.hint_state("b", other, &empty), "none");
}

#[test]
fn movies_one_an_anchor_and_package() {
    let mut p = Places::default();
    let a = p.play(movie("a", "mView.slot"), T).unwrap();
    assert!(p.play(movie("a", "mView.other"), T).unwrap_err().contains("1 movie at a time"));
    assert!(p.play(movie("b", "mView.slot"), T).unwrap_err().contains("a's movie plays on"));
    let b = p.play(movie("b", "mView.other"), T).unwrap();
    assert!(p.play(movie("c", "mView.third"), T).unwrap_err().contains("2 movies play"));
    assert!(p.movie_pause("a", a, true) && !p.movie_pause("c", a, true));
    let mut frame = PlacedFrame::default();
    frame.movies.insert(("a".into(), a), MovieReport::Playing);
    assert_eq!(p.movie_state("a", a, &frame).0, "paused");
    assert!(p.movie_stop("a", a));
    assert_eq!(p.movie_state("a", a, &frame).0, "stopped");
    assert!(!p.movie_stop("a", a));
    frame.movies.insert(("b".into(), b), MovieReport::Failed("its decoder failed".into()));
    assert_eq!(p.movies_over(&frame), vec![("b".to_string(), b, Some("its decoder failed".to_string()))]);
    assert_eq!(p.movie_state("b", b, &frame), ("failed", Some("its decoder failed".into())));
    assert!(p.movies_over(&frame).is_empty(), "raised once");
    let c = p.play(movie("c", "mView.third"), T).unwrap();
    p.level(Some(3));
    assert_eq!(p.sync().movies.len(), 1);
    frame.movies.insert(("c".into(), c), MovieReport::Ended);
    assert_eq!(p.movies_over(&frame), vec![("c".to_string(), c, None)]);
    let mut q = Places::default();
    for k in 0..MOVIE_STARTS_PER_SECOND {
        let id = q.play(movie("d", "mView.slot"), T).unwrap();
        assert!(q.movie_stop("d", id), "{k}");
    }
    assert!(q.play(movie("d", "mView.slot"), T).unwrap_err().contains("4 movies a second"));
}
