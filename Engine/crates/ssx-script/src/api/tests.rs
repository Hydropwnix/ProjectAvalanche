use std::collections::BTreeSet;

use mlua::MultiValue;

use super::*;

#[test]
fn the_committed_definitions_are_the_generated_ones() {
    for api in 1..=API_LEVEL {
        for side in [Side::Server, Side::Client] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("defs").join(defs::file_name(side, api));
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                committed == defs::generate(side, api),
                "{} differs from the registry: run `cargo run -p ssx-script --example api_defs`",
                path.display()
            );
        }
        if api >= 2 {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("defs").join(defs::view_file_name(api));
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                committed == defs::generate_view(api),
                "{} differs from the registry: run `cargo run -p ssx-script --example api_defs`",
                path.display()
            );
        }
    }
}

#[test]
fn the_definitions_are_luau_lsps_grammar_with_every_alias_exported() {
    let mut all = Declarations::NONE;
    all.files = ssx_content::manifest::FileKind::ALL.into_iter().collect();
    (all.career, all.rules, all.textures, all.view) = (true, true, true, true);
    for api in 1..=API_LEVEL {
        for side in [Side::Server, Side::Client] {
            for grants in [&Declarations::NONE, &all] {
                let text = defs::generate_for(side, api, grants);
                for line in text.lines() {
                    let rest_colon = without_literals(line).contains("...:");
                    assert!(!rest_colon || line.starts_with("declare function "), "{api} {side:?}: {line}");
                    assert!(!line.starts_with("type "), "{api} {side:?}: {line}");
                }
            }
        }
    }
    let client = defs::generate_for(Side::Client, API_LEVEL, &all);
    assert!(client.contains("    new: (options: ViewOptions) -> View,"), "view.new returns its handle");
    assert!(client.contains("    new: (width: number, height: number) -> Image,"), "image.new returns its handle");
    assert!(client.contains("declare extern type View with\n    function set(self, options: ViewOptions): boolean\n"));
    assert!(client.contains("    function publish(self, name: string): string\n"));
}

fn without_literals(text: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in text.chars() {
        match (quoted, escaped, c) {
            (true, true, _) => escaped = false,
            (true, false, '\\') => escaped = true,
            (true, false, '"') => quoted = false,
            (true, false, _) => {}
            (false, _, '"') => quoted = true,
            (false, _, c) => out.push(c),
        }
    }
    out
}

#[test]
fn every_type_the_definitions_name_is_declared() {
    let handles = registry().flat_map(|s| s.returns.iter()).filter_map(|t| match t {
        Ty::Handle(name) | Ty::Opt(Ty::Handle(name)) if !handle_methods(name).is_empty() => Some(*name),
        _ => None,
    });
    let declared: BTreeSet<&str> = ["nil", "boolean", "number", "string", "any", "NetValue"]
        .into_iter()
        .chain(defs::HANDLE_TYPES)
        .chain(handles)
        .chain(records_at(API_LEVEL).map(|(n, _)| *n))
        .collect();
    let mut named = BTreeSet::new();
    let mut add = |t: &Ty| {
        let text = without_literals(&defs::type_text(t));
        for word in text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
            named.insert(word.to_string());
        }
    };
    let methods = ["View", "Image", "Placed"].into_iter().flat_map(handle_methods);
    for s in registry().chain(methods) {
        s.params.iter().for_each(|p| add(&p.ty));
        s.returns.iter().for_each(&mut add);
        s.rest.iter().for_each(&mut add);
    }
    for (_, fields) in records_at(API_LEVEL) {
        fields.iter().for_each(|(_, t)| add(t));
    }
    let unknown: Vec<&String> = named.iter().filter(|n| !declared.contains(n.as_str())).collect();
    assert!(unknown.is_empty(), "types named but not declared: {unknown:?}");
}

#[test]
fn names_are_unique_and_every_spec_has_a_side() {
    for s in registry() {
        assert!(s.api >= 1 && s.api <= API_LEVEL, "{}", s.name);
    }
    for api in 1..=API_LEVEL {
        for side in [Side::Server, Side::Client] {
            let mut seen = BTreeSet::new();
            for s in specs(side, api) {
                assert!(seen.insert(s.name), "{} twice at level {api}", s.name);
            }
        }
    }
    let at = |api| specs(Side::Client, api).find(|s| s.name == "playSound").map(|s| s.api);
    assert_eq!((at(1), at(2)), (Some(1), Some(2)));
}

fn valid(lua: &Lua, ty: &Ty) -> Value {
    match ty {
        Ty::Bool => Value::Boolean(true),
        Ty::Number { min, .. } => Value::Number(*min),
        Ty::Int { min, .. } => Value::Number(*min as f64),
        Ty::Name(NameKind::ContentId) => Value::String(lua.create_string("ava:marker/ring").unwrap()),
        Ty::Name(NameKind::Sound) => Value::String(lua.create_string("move").unwrap()),
        Ty::Str { .. } | Ty::Name(_) => Value::String(lua.create_string("a").unwrap()),
        Ty::Enum(options) => Value::String(lua.create_string(options[0]).unwrap()),
        Ty::Element | Ty::Elements => {
            Value::UserData(lua.create_userdata(lua::ElementRef(crate::value::ElementId(1))).unwrap())
        }
        Ty::Function => Value::Function(lua.create_function(|_, ()| Ok(())).unwrap()),
        Ty::Timer => Value::UserData(lua.create_userdata(lua::TimerRef(1)).unwrap()),
        Ty::Latent => Value::UserData(lua.create_userdata(lua::LatentRef(1)).unwrap()),
        Ty::Vec3 { .. } => {
            let t = lua.create_table().unwrap();
            for k in ["x", "y", "z"] {
                t.raw_set(k, 1.0).unwrap();
            }
            Value::Table(t)
        }
        Ty::Record(_) => Value::Table(lua.create_table().unwrap()),
        _ => Value::Nil,
    }
}

#[test]
fn the_checker_refuses_extra_arguments_wrong_types_and_ranges() {
    let lua = Lua::new();
    for s in registry() {
        if s.rest.is_none() {
            let mut args: Vec<Value> = s.params.iter().map(|p| valid(&lua, &p.ty)).collect();
            args.push(Value::Boolean(true));
            let e = check_args(s, args.into_iter().collect()).err().unwrap_or_default();
            assert!(e.contains("arguments expected"), "{}: {e}", s.name);
        }
        let good: Vec<Value> = s.params.iter().map(|p| valid(&lua, &p.ty)).collect();
        assert!(check_args(s, good.iter().cloned().collect()).is_ok(), "{}: a valid call is refused", s.name);
        for (i, p) in s.params.iter().enumerate() {
            let wrong = match p.ty {
                Ty::Opt(_) | Ty::Value | Ty::Any => continue,
                Ty::Str { .. } | Ty::Name(_) | Ty::Enum(_) => Value::Boolean(true),
                _ => Value::String(lua.create_string("x").unwrap()),
            };
            let mut args = good.clone();
            args[i] = wrong;
            let e = check_args(s, args.into_iter().collect()).err().unwrap_or_default();
            assert!(e.contains(&format!("bad argument #{}", i + 1)), "{} #{}: {e}", s.name, i + 1);
        }
    }
    let timer = registry().find(|s| s.name == "setTimer").unwrap();
    let f = lua.create_function(|_, ()| Ok(())).unwrap();
    let call = |interval: f64, times: f64| {
        let args: MultiValue =
            [Value::Function(f.clone()), Value::Number(interval), Value::Number(times)].into_iter().collect();
        check_args(timer, args).err().unwrap_or_default()
    };
    assert!(call(f64::NAN, 1.0).contains("bad argument #2"));
    assert!(call(1e12, 1.0).contains("bad argument #2"));
    assert!(call(100.0, 1.5).contains("whole number"));
    assert!(call(100.0, -1.0).contains("bad argument #3"));
    assert!(call(100.0, 1.0).is_empty());
    let name = registry().find(|s| s.name == "addEvent").unwrap();
    let long = Value::String(lua.create_string("e".repeat(200)).unwrap());
    assert!(check_args(name, [long].into_iter().collect()).err().unwrap_or_default().contains("at most 128 bytes"));
    let ctrl = Value::String(lua.create_string("a\u{1b}b").unwrap());
    assert!(check_args(name, [ctrl].into_iter().collect()).err().unwrap_or_default().contains("made of"));
}

#[test]
fn a_vm_gets_exactly_the_registrys_functions() {
    for side in [Side::Server, Side::Client] {
        let host = crate::host::ScriptHost::new(crate::host::HostConfig::new(side)).unwrap();
        let path = if side == Side::Server { "server/a.luau" } else { "client/a.luau" };
        let scripts = ssx_content::manifest::Scripts {
            client: vec!["client/*.luau".into()],
            server: vec!["server/*.luau".into()],
            shared: vec![],
        };
        let libraries: BTreeSet<&str> = specs_for(side, API_LEVEL, &ssx_content::manifest::Declarations::NONE)
            .filter_map(|s| s.name.split_once('.').map(|(lib, _)| lib))
            .collect();
        let named = libraries.iter().map(|l| format!("k == '{l}'")).collect::<Vec<_>>().join(" or ");
        let src = format!(
            "local out = {{}} for k, v in pairs(_G) do if type(v) == 'function' then out[#out + 1] = k \
             elseif type(v) == 'table' and ({named}) then for m in pairs(v) do out[#out + 1] = k .. '.' .. m end end end \
             table.sort(out) print(table.concat(out, ' '))"
        );
        let files = [(path.to_string(), src)];
        let pkg = crate::host::package::PackageScripts::from_memory(
            "probe",
            side,
            &scripts,
            &ssx_content::manifest::Files::default(),
            toml::Table::new(),
            &files,
            host.limits(),
        )
        .unwrap();
        host.start(pkg).unwrap();
        let line = host.take_output("probe").unwrap().lines.remove(0);
        let got: BTreeSet<&str> = line.split(' ').collect();
        let base = crate::ScriptVm::new(crate::FileMap::new(), crate::Limits::CLIENT).unwrap();
        let plain: String = base
            .eval("local out = {} for k, v in pairs(_G) do if type(v) == 'function' then out[#out + 1] = k end end table.sort(out) return table.concat(out, ' ')")
            .unwrap();
        let plain: BTreeSet<&str> = plain.split(' ').collect();
        let api: BTreeSet<&str> = got.difference(&plain).copied().collect();
        let want: BTreeSet<&str> =
            specs_for(side, API_LEVEL, &ssx_content::manifest::Declarations::NONE).map(|s| s.name).collect();
        assert_eq!(api, want, "{side:?}");
    }
}

fn nothing(_: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    Ok(vec![])
}

const fn gated(name: &'static str, needs: Need) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params: &[], rest: None, returns: &[], needs, call: nothing }
}

static GATED: [Spec; 6] = [
    gated("files.list", Need::Files),
    gated("career.addCredits", Need::Career),
    gated("rules.set", Need::Rules),
    gated("image.fromTexture", Need::Textures),
    gated("place.light", Need::View),
    gated("open", Need::None),
];

#[test]
fn a_declared_power_is_the_only_way_to_its_functions() {
    use ssx_content::manifest::{Declarations, FileKind};
    let names = |side, api, grants: &Declarations| -> Vec<&str> {
        filter_for(GATED.iter(), side, api, grants).map(|s| s.name).collect()
    };
    assert_eq!(names(Side::Client, 2, &Declarations::NONE), ["open"]);
    let career = Declarations { career: true, ..Declarations::NONE };
    assert_eq!(names(Side::Client, 2, &career), ["career.addCredits", "open"]);
    let files = Declarations { files: [FileKind::Audio].into(), ..Declarations::NONE };
    assert_eq!(names(Side::Client, 2, &files), ["files.list", "open"]);
    let textures = Declarations { textures: true, ..Declarations::NONE };
    assert_eq!(names(Side::Client, 2, &textures), ["image.fromTexture", "open"]);
    let view = Declarations { view: true, ..Declarations::NONE };
    assert_eq!(names(Side::Client, 2, &view), ["place.light", "open"]);
    let all = Declarations {
        files: [FileKind::Image].into(),
        career: true,
        rules: true,
        textures: true,
        view: true,
        world: true,
    };
    assert_eq!(names(Side::Client, 2, &all).len(), 6);
    assert!(names(Side::Client, 1, &all).is_empty(), "a level-1 package gets no level-2 function");
    assert!(names(Side::Server, 2, &all).is_empty(), "nor the other side");
    let provider = |n: &str| matches!(n, "ui.provider" | "ui.publish" | "ui.raise");
    let library = |s: &Spec| match s.needs {
        Need::None => {
            ["rules.", "files.", "items.", "equipment."].iter().all(|l| !s.name.starts_with(l)) && !provider(s.name)
        }
        Need::Player => s.name.starts_with("equipment.") || provider(s.name),
        Need::Career => {
            (s.name.starts_with("career.") || s.name.starts_with("items.")) && s.name != "career.getProfile"
        }
        Need::Rules => s.name.starts_with("rules."),
        Need::Files => s.name.starts_with("files."),
        Need::Textures => s.name == "image.fromTexture",
        Need::View => matches!(
            s.name,
            "place.light" | "place.effect" | "place.model" | "getGroundHeight" | "createMarker" | "setMarkerPosition"
        ),
        Need::World => s.sides == Sides::Server && s.api == 1 && WORLD_CALLS.contains(&s.name),
    };
    assert!(registry().all(library));
    for name in ["getGroundHeight", "createMarker", "setMarkerPosition"] {
        let client: Vec<&Spec> = registry().filter(|s| s.name == name && s.sides.has(Side::Client)).collect();
        assert!(client.len() == 1 && client[0].api == 2 && client[0].needs == Need::View, "{name}");
    }
    for name in ["createMarker", "setMarkerPosition"] {
        assert!(registry().any(|s| s.name == name && s.sides == Sides::Server && s.needs == Need::None), "{name}");
    }
    assert!(registry().any(|s| s.name == "career.getProfile" && s.needs == Need::None), "the profile's read is free");
    for name in WORLD_CALLS {
        assert_eq!(registry().filter(|s| s.name == name && s.needs == Need::World).count(), 1, "{name}");
    }
    let world_calls = |side, api, grants: &Declarations| {
        filter_for(registry(), side, api, grants).filter(|s| s.needs == Need::World).count()
    };
    let world = Declarations { world: true, ..Declarations::NONE };
    assert_eq!(world_calls(Side::Server, 1, &Declarations::NONE), 0);
    assert_eq!(world_calls(Side::Server, 1, &world), WORLD_CALLS.len());
    assert_eq!(world_calls(Side::Client, 2, &world), 0, "the client's side has none");
}

const WORLD_CALLS: [&str; 14] = [
    "spawnRider",
    "respawnRider",
    "freezeRider",
    "setRiderCharacter",
    "createInstance",
    "setPlayerInstance",
    "startCountdown",
    "setLighting",
    "setSky",
    "setWeather",
    "setPostFx",
    "createProp",
    "moveProp",
    "removeProp",
];

#[test]
fn every_handled_event_is_one_overload_of_add_event_handler() {
    use crate::host::events::{HOST_EVENTS, host_event, host_events_at};
    for api in 1..=API_LEVEL {
        for side in [Side::Server, Side::Client] {
            let handled: BTreeSet<&str> =
                HOST_EVENTS.iter().map(|e| e.name).filter(|n| host_event(n, side, api).is_some()).collect();
            assert!(!handled.is_empty(), "{api} {side:?}");
            let text = defs::generate(side, api);
            let line = text.lines().find(|l| l.starts_with("declare addEventHandler: ")).expect("the declaration");
            for name in &handled {
                let overload = format!("((name: {name:?}, element: Element, handler: ");
                assert_eq!(line.matches(overload.as_str()).count(), 1, "{api} {side:?}: {name}");
            }
            assert_eq!(line.matches("((name: \"").count(), handled.len(), "{api} {side:?}");
            let at: BTreeSet<&str> = host_events_at(side, api).map(|e| e.name).collect();
            assert_eq!(at, handled, "{api} {side:?}");
        }
    }
}

#[test]
fn an_event_and_a_level_name_one_statement() {
    let all = crate::host::events::HOST_EVENTS;
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            let shared = [Side::Server, Side::Client].into_iter().any(|s| a.side.has(s) && b.side.has(s));
            assert!(!(a.name == b.name && a.api == b.api && shared), "{} is stated twice at level {}", a.name, a.api);
        }
    }
}
