use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;
use ssx_content::manifest::{Files, Scripts};
use ssx_script::host::game::place::{HintReport, MovieReport, PlaceReport, PlaceSync, PlacedFrame};
use ssx_script::host::game::{Catalog, ContentMeta, GameFrame, LevelView, LocalState, MarkerBudget, RiderView};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{CommandOrigin, HostConfig, ScriptHost, Side};

fn package(name: &str, src: &str) -> PackageScripts {
    let scripts = Scripts { client: vec!["client/**/*.luau".into()], server: vec![], shared: vec![] };
    let files = [("client/main.luau".to_string(), src.to_string())];
    let limits = HostConfig::new(Side::Client).limits;
    let mut p = PackageScripts::from_memory(
        name,
        Side::Client,
        &scripts,
        &Files::default(),
        toml::Table::new(),
        &files,
        &limits,
    )
    .unwrap();
    p.api = 2;
    p.grants.view = true;
    p
}

fn host() -> ScriptHost {
    let h = ScriptHost::new(HostConfig::new(Side::Client)).unwrap();
    let mut c = Catalog::default();
    for id in ["ssx:particles/fx/lynx/fx_airburst", "ssx:object/sign_a", "ssx:movie/alps", "ssx:ui/views/hud"] {
        let meta = ContentMeta { source: "ssx".into(), layer: "base" };
        c.ids.insert(id.parse::<ContentId>().expect("an id"), meta);
    }
    h.set_catalog(Arc::new(c));
    h
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn rider() -> RiderView {
    let state = LocalState {
        velocity: [0.0, 0.0, 10.0],
        speed: 10.0,
        air: false,
        grind: false,
        trick: None,
        score: 0.0,
        health: 1.0,
        finished: false,
    };
    RiderView { key: 0, name: "Elise".into(), position: [0.0, 0.0, 0.0], local: Some(state), shown: true }
}

fn frame(h: &ScriptHost, t: u64, level: Option<u64>, placed: PlacedFrame) -> Arc<PlaceSync> {
    let budget = MarkerBudget { markers: 1024, vertices: 1_000_000, triangles: 1_000_000 };
    let f = GameFrame {
        now: Duration::from_millis(t * 16),
        level: level.map(|id| LevelView { id, drop: "ssx:drop/alps0101_drop".into(), budget }),
        riders: if level.is_some() { vec![rider()] } else { Vec::new() },
        placed: Arc::new(placed),
        ..GameFrame::default()
    };
    h.frame(f).unwrap().orders.placed.expect("every answer carries the wanted placements")
}

fn all_up(sync: &PlaceSync) -> PlacedFrame {
    let mut f = PlacedFrame::default();
    for p in &sync.places {
        f.places.insert((p.package.clone(), p.n), (p.version, PlaceReport::Shown));
    }
    for h in &sync.hints {
        f.hints.insert((h.package.clone(), h.id), HintReport::Shown);
    }
    for m in &sync.movies {
        f.movies.insert((m.package.clone(), m.id), MovieReport::Playing);
    }
    f
}

fn script(name: &str) -> String {
    format!(
        "local P, H, M = {{}}, nil, nil
        local KINDS = {{ 'effect', 'board', 'light', 'model', 'look' }}
        addCommandHandler('{name}make', function()
            local r = getLocalRider()
            P.effect = place.effect{{ particles = 'ssx:particles/fx/lynx/fx_airburst', at = {{ x = 1, y = 2, z = 3 }} }}
            P.board = place.effect{{ particles = 'ssx:particles/fx/lynx/fx_airburst', rider = r }}
            P.light = place.light{{ kind = 'point', rider = r, outer = 10 }}
            P.model = place.model{{ object = 'ssx:object/sign_a', at = {{ x = 0, y = 0, z = 9 }} }}
            P.look = place.objectLook{{ object = 'ssx:object/sign_a', visible = false }}
            local why
            H, why = hint.popup('a hint')
            print('hint', H ~= nil, why)
            M, why = movie.play{{ movie = 'ssx:movie/alps', screen = 'ssx:ui/views/hud', anchor = 'mView.mcHudFrame' }}
            print('movie', M ~= nil, why)
        end)
        addCommandHandler('{name}states', function()
            local s = {{}}
            for _, k in KINDS do table.insert(s, k .. '=' .. (P[k]:state())) end
            print(table.concat(s, ' '), H and hint.state(H), M and movie.state(M))
        end)
        addEventHandler('onClientHintClosed', root, function(id) print('closed', id == H, hint.state(id)) end)"
    )
}

fn command(h: &ScriptHost, c: &str) {
    h.execute_command(CommandOrigin::Console, c).unwrap();
}

#[test]
fn a_stopped_package_takes_everything_it_placed_down() {
    let h = host();
    h.start(package("a", &script("a"))).unwrap();
    h.start(package("b", &script("b"))).unwrap();
    frame(&h, 1, Some(1), PlacedFrame::default());
    command(&h, "amake");
    command(&h, "bmake");
    assert_eq!(out(&h, "a"), ["hint\ttrue\tnil", "movie\ttrue\tnil"]);
    let b = out(&h, "b");
    assert_eq!(b[0], "hint\ttrue\tnil");
    assert!(b[1].starts_with("movie\tfalse\t") && b[1].contains("plays on"), "{b:?}");
    let sync = frame(&h, 2, Some(1), PlacedFrame::default());
    assert_eq!((sync.level, sync.places.len(), sync.hints.len(), sync.movies.len()), (Some(1), 10, 2, 1));
    command(&h, "astates");
    assert_eq!(
        out(&h, "a"),
        ["effect=loading board=loading light=loading model=loading look=loading\tqueued\tloading"]
    );
    let up = all_up(&sync);
    frame(&h, 3, Some(1), up.clone());
    command(&h, "astates");
    assert_eq!(out(&h, "a"), ["effect=shown board=shown light=shown model=shown look=shown\tshown\tplaying"]);
    h.stop("a", "test");
    let sync = frame(&h, 4, Some(1), up);
    assert!(sync.places.iter().all(|p| p.package == "b") && sync.places.len() == 5, "{:?}", sync.places);
    assert!(sync.hints.iter().all(|x| x.package == "b") && sync.movies.is_empty());
}

#[test]
fn without_view_a_package_places_no_light_effect_or_model() {
    let h = host();
    let src = "addCommandHandler('qmake', function()
            print(type(place.light), type(place.effect), type(place.model), type(place.objectLook))
            local l = place.objectLook{ object = 'ssx:object/sign_a', visible = false }
            print(l ~= nil)
        end)";
    let mut q = package("q", src);
    q.grants.view = false;
    let mut a = package("a", &script("a"));
    a.grants.view = false;
    h.start(q).unwrap();
    h.start(a).unwrap();
    frame(&h, 1, Some(1), PlacedFrame::default());
    command(&h, "qmake");
    assert_eq!(out(&h, "q"), ["nil\tnil\tnil\tfunction", "true"]);
    command(&h, "amake");
    let lines = out(&h, "a");
    assert!(lines.iter().any(|l| l.starts_with("error in ")), "a missing place.effect stops the handler: {lines:?}");
    let errors = h.monitor().packages.iter().find(|m| m.name == "a").map(|m| m.errors);
    assert_eq!(errors, Some(1));
    let sync = frame(&h, 2, Some(1), PlacedFrame::default());
    let kinds: Vec<(&str, u8)> = sync.places.iter().map(|p| (p.package.as_str(), kind(&p.spec))).collect();
    assert_eq!(kinds, [("q", b'o')], "the look of q alone: {:?}", sync.places);
}

fn kind(spec: &ssx_script::host::game::place::PlaceSpec) -> u8 {
    use ssx_script::host::game::place::PlaceSpec;
    match spec {
        PlaceSpec::Effect(_) => b'e',
        PlaceSpec::Light(_) => b'l',
        PlaceSpec::Model(_) => b'm',
        PlaceSpec::Look(_) => b'o',
    }
}

#[test]
fn a_levels_end_takes_its_placements_down() {
    let h = host();
    h.start(package("a", &script("a"))).unwrap();
    frame(&h, 1, Some(1), PlacedFrame::default());
    command(&h, "amake");
    out(&h, "a");
    let sync = frame(&h, 2, Some(1), PlacedFrame::default());
    let up = all_up(&sync);
    frame(&h, 3, Some(1), up);
    let sync = frame(&h, 4, Some(2), PlacedFrame::default());
    assert_eq!((sync.level, sync.places.len(), sync.hints.len(), sync.movies.len()), (Some(2), 0, 0, 1));
    assert_eq!(out(&h, "a"), ["closed\ttrue\tclosed"]);
    command(&h, "astates");
    assert_eq!(
        out(&h, "a"),
        ["effect=removed board=removed light=removed model=removed look=removed\tclosed\tloading"]
    );
    frame(&h, 5, None, PlacedFrame::default());
    command(&h, "amake");
    let lines = out(&h, "a");
    assert!(lines[0].starts_with("hint\tfalse\t"), "{lines:?}");
}
