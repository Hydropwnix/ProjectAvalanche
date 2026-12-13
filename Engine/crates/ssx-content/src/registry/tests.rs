use super::*;

fn bytes(s: &str) -> Asset {
    Asset::Bytes(Arc::from(s.as_bytes()))
}

fn record(s: &str) -> Asset {
    Asset::Record(toml::from_str(s).unwrap())
}

fn table(s: &str) -> toml::Table {
    toml::from_str(s).unwrap()
}

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn base() -> MemorySource {
    MemorySource::new("ssx")
        .with(id("ssx:texture/worlds/textures/rock_02"), bytes("disc rock"))
        .with(id("ssx:texture/worlds/textures/snow"), bytes("disc snow"))
        .with(id("ssx:board/elise_default"), record("name = \"Elise\"\n[stats]\nspeed = 3\nedge = 4"))
        .with(id("ssx:character/elise"), Asset::Value(Arc::new(42u32)))
}

#[test]
fn highest_layer_wins_per_id() {
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(base()));
    r.mount(
        Layer::ClientMods,
        0,
        Box::new(MemorySource::new("rocks").with(id("ssx:texture/worlds/textures/rock_02"), bytes("mod rock"))),
    );
    let rock = r.load(&id("ssx:texture/worlds/textures/rock_02")).unwrap();
    assert_eq!(
        (rock.asset.bytes(), rock.layer, rock.source.as_str()),
        (Some(&b"mod rock"[..]), Layer::ClientMods, "rocks")
    );
    let snow = r.load(&id("ssx:texture/worlds/textures/snow")).unwrap();
    assert_eq!((snow.asset.bytes(), snow.layer), (Some(&b"disc snow"[..]), Layer::Base));
    assert_eq!(r.load(&id("ssx:character/elise")).unwrap().asset.value::<u32>(), Some(&42));
    assert_eq!(r.load(&id("ssx:texture/none")).unwrap_err(), LoadError::Missing(id("ssx:texture/none")));
    r.mount(
        Layer::Server,
        -5,
        Box::new(MemorySource::new("srv").with(id("ssx:texture/worlds/textures/rock_02"), bytes("srv"))),
    );
    assert_eq!(r.winner(&id("ssx:texture/worlds/textures/rock_02")).unwrap().name, "srv");
    assert_eq!(r.unmount(Layer::Server), 1);
    assert_eq!(r.winner(&id("ssx:texture/worlds/textures/rock_02")).unwrap().name, "rocks");
}

#[test]
fn priority_then_mount_order_within_a_layer() {
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(base()));
    let tex = "ssx:texture/worlds/textures/snow";
    r.mount(Layer::ClientMods, 5, Box::new(MemorySource::new("high").with(id(tex), bytes("high"))));
    r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("first").with(id(tex), bytes("first"))));
    r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("second").with(id(tex), bytes("second"))));
    assert_eq!(r.winner(&id(tex)).unwrap().name, "high");
    let names: Vec<&str> = r.mounts().map(|m| m.name).collect();
    assert_eq!(names, ["ssx", "first", "second", "high"]);
    let report = r.report();
    assert_eq!(
        report.conflicts,
        [Conflict {
            id: id(tex),
            layer: Layer::ClientMods,
            winner: "high".into(),
            losers: vec!["second".into(), "first".into()]
        }]
    );
    assert_eq!(report.overrides.len(), 1);
    assert_eq!(report.overrides[0].winner, (Layer::ClientMods, "high".to_string()));
    assert_eq!(report.overrides[0].over, [(Layer::Base, "ssx".to_string())]);
}

#[test]
fn patches_merge_in_layer_and_load_order() {
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(base()));
    let board = "ssx:board/elise_default";
    r.mount(
        Layer::ClientMods,
        0,
        Box::new(MemorySource::new("fast").with_patch(id(board), table("[stats]\nspeed = 9"))),
    );
    r.mount(
        Layer::ClientMods,
        0,
        Box::new(MemorySource::new("grippy").with_patch(id(board), table("[stats]\nedge = 7"))),
    );
    r.mount(
        Layer::Port,
        0,
        Box::new(MemorySource::new("ava").with_patch(id(board), table("[stats]\nspeed = 1\nnew = true"))),
    );
    let got = r.load(&id(board)).unwrap();
    let stats = got.asset.record().unwrap()["stats"].as_table().unwrap();
    assert_eq!(stats["speed"].as_integer(), Some(9), "the client mod's patch comes after the port's");
    assert_eq!(stats["edge"].as_integer(), Some(7), "two mods changing different fields both apply");
    assert_eq!(stats["new"].as_bool(), Some(true));
    assert_eq!(got.asset.record().unwrap()["name"].as_str(), Some("Elise"));
    assert_eq!(got.patched_by, ["ava", "fast", "grippy"]);
    assert_eq!(got.source, "ssx");
    r.mount(
        Layer::Server,
        0,
        Box::new(MemorySource::new("srv").with(id(board), record("name = \"Neon\"\n[stats]\nspeed = 2"))),
    );
    let got = r.load(&id(board)).unwrap();
    let rec = got.asset.record().unwrap();
    assert_eq!(
        (rec["name"].as_str(), rec["stats"]["speed"].as_integer(), got.source.as_str()),
        (Some("Neon"), Some(9), "srv")
    );
}

#[test]
fn patch_problems() {
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(base()));
    r.mount(
        Layer::ClientMods,
        0,
        Box::new(
            MemorySource::new("bad")
                .with_patch(id("ssx:character/elise"), table("x = 1"))
                .with_patch(id("ssx:board/nobody"), table("x = 1")),
        ),
    );
    let e = r.load(&id("ssx:character/elise")).unwrap_err();
    assert_eq!(e, LoadError::NotARecord { id: id("ssx:character/elise"), winner: "ssx".into(), by: "bad".into() });
    assert_eq!(r.report().dangling_patches, [DanglingPatch { id: id("ssx:board/nobody"), source: "bad".into() }]);
}

#[test]
fn lists_merge_sorted_and_unique() {
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(base()));
    r.mount(
        Layer::ClientMods,
        0,
        Box::new(
            MemorySource::new("m")
                .with(id("m:texture/a"), bytes("a"))
                .with(id("ssx:texture/worlds/textures/snow"), bytes("s")),
        ),
    );
    let got: Vec<String> = r.list(Kind::Texture).iter().map(ToString::to_string).collect();
    assert_eq!(got, ["m:texture/a", "ssx:texture/worlds/textures/rock_02", "ssx:texture/worlds/textures/snow"]);
    assert!(r.list(Kind::Sky).is_empty());
    assert!(r.report().conflicts.is_empty());
}

#[test]
fn a_source_beside_a_package_ranks_right_above_it() {
    let rock = id("ssx:texture/worlds/textures/rock_02");
    let snow = id("ssx:texture/worlds/textures/snow");
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(base()));
    r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("low").with(snow.clone(), bytes("low snow"))));
    r.mount(Layer::ClientMods, 5, Box::new(MemorySource::new("pkg").with(rock.clone(), bytes("pkg rock"))));
    r.mount(Layer::ClientMods, 5, Box::new(MemorySource::new("later").with(rock.clone(), bytes("later rock"))));
    r.mount(Layer::ClientMods, 1, Box::new(MemorySource::new("mid").with(snow.clone(), bytes("mid snow"))));
    let run = |rock_text: &str| {
        Box::new(
            MemorySource::new("pkg (run time)")
                .with(rock.clone(), bytes(rock_text))
                .with(snow.clone(), bytes("run snow")),
        )
    };
    assert!(!r.mount_beside(Layer::ClientMods, "nobody", run("x")));
    assert!(r.mount_beside(Layer::ClientMods, "pkg", run("run rock")));
    let winner = |r: &Registry, id: &ContentId| r.load(id).unwrap().source;
    assert_eq!(winner(&r, &rock), "later", "a later mount of the package's priority still outranks it");
    assert_eq!(winner(&r, &snow), "pkg (run time)", "over the packages of lower priority");
    let names: Vec<&str> = r.mounts().map(|m| m.name).collect();
    assert_eq!(names, ["ssx", "low", "mid", "pkg", "pkg (run time)", "later"]);
    assert!(r.mount_beside(Layer::ClientMods, "pkg", run("run rock 2")));
    assert_eq!(r.mounts().filter(|m| m.name == "pkg (run time)").count(), 1, "replaced, not doubled");
    r.unmount_named(Layer::ClientMods, "later");
    assert_eq!(r.load(&rock).unwrap().asset.bytes(), Some(&b"run rock 2"[..]), "over the package's own entry");
    assert!(r.unmount_beside(Layer::ClientMods, "pkg (run time)"));
    assert!(!r.unmount_beside(Layer::ClientMods, "pkg (run time)"));
    assert_eq!(winner(&r, &rock), "pkg");
    assert_eq!(winner(&r, &snow), "mid");
}

#[test]
fn a_record_key_is_named_by_the_strongest_source_that_sets_it() {
    let preset = id("ssx:postfx/day_sunny_postfx");
    let mut r = Registry::new();
    r.mount(Layer::Base, 0, Box::new(MemorySource::new("ssx").with(preset.clone(), record("bloom = 1.0"))));
    assert_eq!(r.record_key_source(&preset, "shader").unwrap(), None);
    let patch = |name: &str, text: &str| Box::new(MemorySource::new(name).with_patch(preset.clone(), table(text)));
    r.mount(Layer::ClientMods, 0, patch("grade", "shader = \"shaders/a.wgsl\""));
    r.mount(Layer::ClientMods, 0, patch("bloom", "bloom = 2.0"));
    let named = |r: &Registry| {
        let (who, layer, v) = r.record_key_source(&preset, "shader").unwrap().unwrap();
        (who, layer, v.as_str().unwrap().to_string())
    };
    assert_eq!(named(&r), ("grade".into(), Layer::ClientMods, "shaders/a.wgsl".into()));
    r.mount(Layer::ClientMods, 5, patch("vignette", "shader = \"shaders/b.wgsl\""));
    assert_eq!(named(&r), ("vignette".into(), Layer::ClientMods, "shaders/b.wgsl".into()));
    let own = MemorySource::new("srv").with(preset.clone(), record("shader = \"shaders/c.wgsl\""));
    r.mount(Layer::Server, 0, Box::new(own));
    assert_eq!(named(&r), ("vignette".into(), Layer::ClientMods, "shaders/b.wgsl".into()));
    let kept = r.record_key_source_in(&preset, "shader", |l| l != Layer::ClientMods).unwrap().unwrap();
    assert_eq!((kept.0.as_str(), kept.1, kept.2.as_str()), ("srv", Layer::Server, Some("shaders/c.wgsl")));
    let mut alone = Registry::new();
    alone.mount(Layer::Base, 0, Box::new(base()));
    alone.mount(
        Layer::Server,
        0,
        Box::new(MemorySource::new("srv").with(preset.clone(), record("shader = \"x.wgsl\""))),
    );
    let (who, layer, _) = alone.record_key_source(&preset, "shader").unwrap().unwrap();
    assert_eq!((who.as_str(), layer), ("srv", Layer::Server));
    assert_eq!(
        alone.record_key_source(&id("ssx:postfx/none"), "shader").unwrap_err(),
        LoadError::Missing(id("ssx:postfx/none"))
    );
}
