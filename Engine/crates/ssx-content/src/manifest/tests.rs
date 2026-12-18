use super::*;
use crate::limits::{MAX_LIST, MAX_MANIFEST_BYTES};
use crate::version::Op;

const EXAMPLE: &str = r#"
[resource]
name = "neon-pack"            # also the namespace of everything it adds: neon-pack:board/neon
version = "1.0.0"
title = "Neon boards"
authors = ["someone"]
description = "Glowing boards and an aurora sky"
api = 1                       # the API_LEVEL it needs
type = "mod"                  # mod | map | gamemode | script | library
priority = 0                  # load order among client mods: higher wins on the same id

[add]                         # new content; ids in this package's namespace (the kind and the name)
"board/neon" = { model = "models/neon_board.glb", data = "data/neon_board.toml" }

[override]                    # replace existing content, any namespace, the whole asset
"ssx:texture/boards/elise_default_d" = "textures/neon_board_d.png"
"ssx:lighting/dawn_lighting" = "data/aurora.toml"

[patch]                       # change fields of data records
"ssx:board/elise_default" = "data/patches/elise_board.toml"

[scripts]                     # Luau; server scripts never leave the server
client = ["client/*.luau"]
server = ["server/*.luau"]
shared = ["shared/*.luau"]

[files]                       # extra files the client scripts read
include = ["ui/*.png"]
lazy = []
server_only = ["server/data/**"]

[dependencies]
require = ["mapmanager >= 1.0, < 2"]   # version ranges are enforced
provide = []

[permissions]
request = []

[settings]
countdown_s = 5
"#;

fn parse(text: &str) -> Result<Manifest, ManifestError> {
    Manifest::parse(text, Path::new("pkg/resource.toml"))
}

fn error(text: &str) -> String {
    let e = parse(text).unwrap_err();
    assert_eq!(e.diagnostics.len(), 1, "{e}");
    let d = &e.diagnostics[0];
    format!("{}:{}: {}", d.line, d.column, d.message)
}

fn minimal(extra: &str) -> String {
    format!("[resource]\nname = \"pkg\"\nversion = \"0.1.0\"\napi = 1\n{extra}")
}

#[test]
fn the_plans_example() {
    let m = parse(EXAMPLE).unwrap();
    assert_eq!(m.resource.name, "neon-pack");
    assert_eq!(m.resource.version, Version::new(1, 0, 0));
    assert_eq!((m.resource.api, m.resource.kind, m.resource.priority), (1, PackageType::Mod, 0));
    let board = ContentId::parse("neon-pack:board/neon").unwrap();
    let Some(Entry::Files(files)) = m.add.get(&board) else { panic!("{:?}", m.add) };
    assert_eq!(files["model"], "models/neon_board.glb");
    assert_eq!(m.overrides.len(), 2);
    assert_eq!(
        m.entry(&"ssx:texture/boards/elise_default_d".parse().unwrap()),
        Some(&Entry::File("textures/neon_board_d.png".into()))
    );
    assert_eq!(m.patches.len(), 1);
    assert_eq!(m.scripts.client, ["client/*.luau"]);
    assert_eq!(m.files.server_only, ["server/data/**"]);
    let dep = &m.dependencies.require[0];
    assert_eq!(dep.name, "mapmanager");
    assert_eq!(dep.req.comparators, [(Op::Ge, Version::new(1, 0, 0)), (Op::Lt, Version::new(2, 0, 0))]);
    assert_eq!(m.settings["countdown_s"].as_integer(), Some(5));
    assert_eq!(m.content_ids().count(), 3);
    assert_eq!(m.ids_of(Kind::Texture).count(), 1);
}

#[test]
fn minimal_defaults() {
    let m = parse(&minimal("")).unwrap();
    assert_eq!((m.resource.kind, m.resource.priority, m.resource.title.as_str()), (PackageType::Mod, 0, ""));
    assert!(m.add.is_empty() && m.dependencies.require.is_empty() && m.settings.is_empty());
}

#[test]
fn unknown_keys_are_errors_with_position() {
    let e = error(&minimal("tittle = \"x\"\n"));
    assert!(e.starts_with("5:1: unknown field `tittle`"), "{e}");
    let e = error(&minimal("[scripts]\nclinet = []\n"));
    assert!(e.starts_with("6:1: unknown field `clinet`"), "{e}");
    let e = error(&minimal("[sound]\nx = 1\n"));
    assert!(e.starts_with("5:2: unknown field `sound`"), "{e}");
    let shown = parse(&minimal("tittle = 1\n")).unwrap_err().to_string();
    assert!(shown.starts_with("pkg/resource.toml:5:1: unknown field `tittle`"), "{shown}");
}

#[test]
fn syntax_and_type_errors_with_position() {
    assert!(error("[resource\nname = 1").starts_with("1:10:"));
    let e = error("[resource]\nname = \"pkg\"\nversion = \"0.1.0\"\napi = \"one\"\n");
    assert!(e.starts_with("4:7:"), "{e}");
    let e = error("[resource]\nname = \"pkg\"\napi = 1\n");
    assert!(e.contains("missing field `version`"), "{e}");
    let e = error(&minimal("type = \"plugin\"\n"));
    assert!(e.starts_with("5:8:") && e.contains("unknown variant `plugin`"), "{e}");
}

#[test]
fn resource_checks() {
    let e = error("[resource]\nname = \"Neon Pack\"\nversion = \"1.0.0\"\napi = 1\n");
    assert!(e.starts_with("2:8: bad package name"), "{e}");
    assert!(error("[resource]\nname = \"ssx\"\nversion = \"1.0.0\"\napi = 1\n").contains("reserved"));
    let e = error("[resource]\nname = \"p\"\nversion = \"1.0\"\napi = 1\n");
    assert!(e.starts_with("3:11: bad version"), "{e}");
    assert!(error("[resource]\nname = \"p\"\nversion = \"1.0.0\"\napi = 0\n").starts_with("4:7: api levels"));
}

#[test]
fn replaces_names_up_to_eight_other_packages() {
    let m = parse(&minimal("replaces = [\"neon-old\", \"aurora_1\", \"ice.boards\"]\n")).unwrap();
    assert_eq!(m.resource.replaces, ["neon-old", "aurora_1", "ice.boards"]);
    assert!(parse(&minimal("")).unwrap().resource.replaces.is_empty());
    let e = error(&minimal("replaces = [\"Neon Old\"]\n"));
    assert_eq!(e, "5:13: replaces: \"Neon Old\" is not a package name (lower case `[a-z0-9_.-]`)");
    let e = error(&minimal("replaces = [\"a\", \"pkg\"]\n"));
    assert!(e.starts_with("5:18: replaces:") && e.ends_with("is this package"), "{e}");
    assert!(error(&minimal("replaces = [\"ssx\"]\n")).ends_with("is the game's own, not a package"));
    assert!(error(&minimal("replaces = [\"ava\"]\n")).ends_with("is the game's own, not a package"));
    assert!(error(&minimal("replaces = [\"a\", \"b\", \"a\"]\n")).ends_with("named twice"));
    let nine: Vec<String> = (1..=9).map(|i| format!("\"p{i}\"")).collect();
    let e = error(&minimal(&format!("replaces = [{}]\n", nine.join(", "))));
    assert_eq!(e, "5:12: replaces: 9 packages (at most 8)");
    let eight: Vec<String> = (1..=8).map(|i| format!("\"p{i}\"")).collect();
    assert_eq!(parse(&minimal(&format!("replaces = [{}]\n", eight.join(", ")))).unwrap().resource.replaces.len(), 8);
    assert!(parse(&minimal("replaces = \"neon-old\"\n")).is_err(), "a list, not a string");
}

#[test]
fn content_section_checks() {
    let e = error(&minimal("[add]\n\"Board/neon\" = \"m.glb\"\n"));
    assert!(e.starts_with("6:1: [add] \"Board/neon\": unknown kind"), "{e}");
    let e = error(&minimal("[add]\n\"texture/neon\" = \"textures/neon.glb\"\n"));
    assert!(e.starts_with("6:18: pkg:texture/neon: \"textures/neon.glb\" is not a texture file"), "{e}");
    let e = error(&minimal("[add]\n\"texture/neon\" = \"../neon.png\"\n"));
    assert!(e.contains("\"..\" segment"), "{e}");
    let e = error(&minimal("[override]\n\"ssx:texture/a\" = \"/etc/a.png\"\n"));
    assert!(e.contains("is absolute"), "{e}");
    let e = error(&minimal("[override]\n\"ssx:texture/a\" = \"C:\\\\a.png\"\n"));
    assert!(e.contains("contains ':'"), "{e}");
    let e = error(&minimal("[override]\n\"pkg:texture/a\" = \"a.png\"\n"));
    assert!(e.contains("goes in [add]"), "{e}");
    let e = error(&minimal("[override]\n\"ssx:movie/intromovie\" = \"a.ogv\"\n"));
    assert!(e.starts_with("6:26: ssx:movie/intromovie: \"a.ogv\" is not a movie file (.webm)"), "{e}");
    let e = error(&minimal("[override]\n\"ssx:texture/a\" = 3\n"));
    assert!(e.contains("expected a file path"), "{e}");
    let e = error(&minimal("[override]\n\"ssx:texture/a\" = \"t/*.png\"\n"));
    assert!(e.contains("names one file"), "{e}");
}

#[test]
fn patch_checks() {
    let e = error(&minimal("[patch]\n\"ssx:texture/rock\" = \"p.toml\"\n"));
    assert!(e.starts_with("6:1: [patch] ssx:texture/rock: `texture` records cannot be patched"), "{e}");
    let e = error(&minimal("[patch]\n\"ssx:board/a\" = \"p.json\"\n"));
    assert!(e.starts_with("6:17: [patch] ssx:board/a: a patch is a .toml file"), "{e}");
    assert!(parse(&minimal("[patch]\n\"other-mod:map/x\" = \"patches/x.toml\"\n")).is_ok());
}

#[test]
fn scripts_files_and_dependencies() {
    assert!(error(&minimal("[scripts]\nclient = [\"client/x.lua\"]\n")).contains("must name `.luau` files"));
    assert!(error(&minimal("[files]\ninclude = [\"../x\"]\n")).contains("\"..\" segment"));
    let e = error(&minimal("[dependencies]\nrequire = [\"lib\", \"other ~1\"]\n"));
    assert!(e.starts_with("6:19: bad version requirement"), "{e}");
    assert!(error(&minimal("[dependencies]\nrequire = [\"pkg >= 1\"]\n")).contains("cannot require itself"));
    assert!(error(&minimal("[dependencies]\nrequire = [\"a\", \"a >= 2\"]\n")).contains("required twice"));
    assert!(error(&minimal("[dependencies]\nprovide = [\"Lib\"]\n")).contains("in provide"));
}

#[test]
fn several_errors_are_reported_together() {
    let e = parse(&minimal("[add]\n\"texture/a\" = \"a.wav\"\n\"sound/b\" = \"b.png\"\n")).unwrap_err();
    assert_eq!(e.diagnostics.iter().map(|d| d.line).collect::<Vec<_>>(), [6, 7]);
}

#[test]
fn positions_count_characters() {
    assert_eq!(line_col("ab\ncdé\nf", 0), (1, 1));
    assert_eq!(line_col("ab\ncdé\nf", 3), (2, 1));
    assert_eq!(line_col("ab\ncdé\nf", 8), (3, 1));
    assert_eq!(line_col("éé", 2), (1, 2));
    assert_eq!(line_col("x", 99), (1, 2));
}

#[test]
fn hostile_manifests() {
    let big = format!("{}\n{}", minimal(""), "#".repeat(MAX_MANIFEST_BYTES));
    assert!(parse(&big).unwrap_err().to_string().contains("bytes"));
    let e = error(&minimal("[add]\n\"texture/a\" = \"T/a.png\"\n\"texture/b\" = \"t/A.png\"\n"));
    assert!(e.starts_with("7:15: folder \"t\" differs only in case from \"T\" at line 6, column 15"), "{e}");
    let e = error(&minimal("[add]\n\"texture/a\" = \"Textures/a.png\"\n\"texture/b\" = \"textures/b.png\"\n"));
    assert!(
        e.starts_with("7:15: folder \"textures\" differs only in case from \"Textures\" at line 6, column 15"),
        "{e}"
    );
    let e = error(&minimal("[add]\n\"texture/a\" = \"t/a.png\"\n\"texture/b\" = \"t/A.png\"\n"));
    assert!(e.starts_with("7:15: path \"t/A.png\" differs only in case from \"t/a.png\" at line 6"), "{e}");
    let e = error(&minimal("[add]\n\"texture/a\" = \"x.png\"\n[patch]\n\"ssx:board/a\" = \"X.png/p.toml\"\n"));
    assert!(e.contains("folder \"X.png\" differs only in case from \"x.png\""), "{e}");
    assert!(parse(&minimal("[add]\n\"texture/a\" = \"t/a.png\"\n\"texture/b\" = \"t/b.png\"\n")).is_ok());
    let e = error(&minimal("[override]\n\"ssx:texture/a\" = \"con.png\"\n"));
    assert!(e.contains("reserved device name"), "{e}");
    let e = error(&minimal("[override]\n\"ssx:texture/a\" = \"a b.png\"\n"));
    assert!(e.contains("contains ' '"), "{e}");
    let e = error(&format!("{}title = \"{}\"\n", minimal(""), "t".repeat(300)));
    assert!(e.starts_with("1:1: title"), "{e}");
    assert!(error(&format!("{}title = \"a\\u0007b\"\n", minimal(""))).contains("title"));
    assert!(error(&format!("{}description = \"a\\u001bb\"\n", minimal(""))).contains("description"));
    assert!(parse(&format!("{}description = \"line\\nline\\ttab\"\n", minimal(""))).is_ok());
    assert!(error(&format!("{}authors = [\"\"]\n", minimal(""))).contains("authors"));
    let deep = format!("[settings]\nx = {}1{}\n", "[".repeat(40), "]".repeat(40));
    assert!(error(&minimal(&deep)).contains("nested deeper than 32"));
    assert!(error(&minimal("[permissions]\nrequest = [\"a b\"]\n")).contains("[permissions]"));
    assert!(parse(&minimal("[permissions]\nrequest = [\"function.fetchRemote\"]\n")).is_ok());
    let e = error(&minimal("[add]\n\"board/x\" = { Model = \"m.glb\" }\n"));
    assert!(e.contains("bad role name"), "{e}");
    let e = error(&minimal("[add]\n\"board/x\" = { model = 3 }\n"));
    assert!(e.contains("must be a file path"), "{e}");
    let many = format!("[scripts]\nclient = [{}]\n", vec!["\"a.luau\""; MAX_LIST + 1].join(","));
    assert!(error(&minimal(&many)).contains("more than 1024"));
    let e = error(&minimal("[resource.extra]\n"));
    assert!(e.contains("duplicate") || e.contains("unknown field"), "{e}");
}

fn level2(extra: &str) -> String {
    format!("[resource]\nname = \"pkg\"\nversion = \"0.1.0\"\napi = 2\n{extra}")
}

#[test]
fn permissions_are_declared_at_level_2() {
    let m = parse(&level2("[permissions]\nfiles = [\"movie\", \"image\"]\ncareer = true\nrules = false\n")).unwrap();
    assert_eq!(m.permissions.files, [FileKind::Image, FileKind::Movie]);
    assert!(m.permissions.career && !m.permissions.rules);
    let d = m.permissions.declarations();
    assert_eq!(d.key(), "files=image+movie;career");
    assert_eq!(d.abilities().len(), 2);
    assert_eq!(m.positions.permissions, (5, 1));
    assert!(parse(&level2("")).unwrap().permissions.declarations().is_empty());
    assert_eq!(Declarations::NONE.key(), "none");
    let e = error(&minimal("[permissions]\ncareer = true\n"));
    assert!(
        e.starts_with("6:10: [permissions] career: a declaration of API level 2 (this package states api = 1)"),
        "{e}"
    );
    let e = error(&minimal("[permissions]\nfiles = [\"audio\"]\n"));
    assert!(e.contains("[permissions] files: a declaration of API level 2"), "{e}");
    let e = error(&level2("[permissions]\nfiles = [\"audio\", \"audio\"]\n"));
    assert!(e.starts_with("6:19: [permissions] files: audio is named twice"), "{e}");
    let e = error(&level2("[permissions]\nfiles = [\"exe\"]\n"));
    assert!(e.starts_with("6:10:") && e.contains("unknown variant"), "{e}");
    let e = error(&level2("[permissions]\nnetwork = true\n"));
    assert!(e.starts_with("6:1:") && e.contains("unknown field"), "{e}");
    let e = error(&level2("[permissions]\ncareer = \"yes\"\n"));
    assert!(e.starts_with("6:10:"), "{e}");
    assert_eq!(parse(&minimal("[permissions]\nrequest = [\"a\"]\n")).unwrap().permissions.request, ["a"]);
    let t = parse(&level2("[permissions]\ntextures = true\nfiles = [\"image\"]\n")).unwrap();
    let d = t.permissions.declarations();
    assert!(d.textures && !d.is_empty());
    assert_eq!(d.key(), "files=image;textures");
    assert!(d.abilities().iter().any(|a| a == "can read the pixels of the game's and other mods' textures"));
    let only_files = parse(&level2("[permissions]\nfiles = [\"image\"]\n")).unwrap().permissions.declarations();
    assert!(!only_files.textures && only_files.key() != d.key());
    let e = error(&minimal("[permissions]\ntextures = true\n"));
    assert!(e.contains("[permissions] textures: a declaration of API level 2"), "{e}");
    let v = parse(&level2("[permissions]\nview = true\n")).unwrap().permissions.declarations();
    assert!(v.view && !v.is_empty() && v.key() == "view");
    assert!(v.abilities().iter().any(|a| a.starts_with(
        "can show what the game keeps dark or hidden in a whiteout: its \
                                                         own lights, effects, models and markers, the ground anywhere"
    )));
    assert!(!parse(&level2("[permissions]\nview = false\n")).unwrap().permissions.declarations().view);
    let e = error(&minimal("[permissions]\nview = true\n"));
    assert!(e.contains("[permissions] view: a declaration of API level 2"), "{e}");
}

#[test]
fn a_settings_page_is_read_at_level_2() {
    let text = level2(
        "[settings]\nsize = 1.0\nloud = true\nmode = \"b\"\nname = \"x\"\ncount = 5\n[settings.ui]\n\
         size = { label = \"Menu size\", kind = \"slider\", min = 0.3, max = 1.5, step = 0.1 }\n\
         loud = { label = \"Loud\", kind = \"toggle\" }\nmode = { label = \"Mode\", kind = \"choice\", choices = [\"a\", \"b\"] }\n\
         name = { label = \"Name\", kind = \"text\", max = 12 }\ncount = { label = \"Count\", kind = \"number\", min = 0, max = 10 }\n",
    );
    let m = parse(&text).unwrap();
    let page = m.settings_ui.as_ref().expect("a page");
    let names: Vec<&str> = page.controls.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["size", "loud", "mode", "name", "count"]);
    assert!(!m.settings.contains_key("ui") && m.settings.len() == 5);
    let size = page.control("size").unwrap();
    assert_eq!(size.kind, ControlKind::Slider { min: 0.3, max: 1.5, step: 0.1 });
    assert_eq!(size.check(&toml::Value::Float(0.3 + 0.1 * 7.0)), Ok(toml::Value::Float(0.3 + 0.1 * 7.0)));
    assert!(size.check(&toml::Value::Float(0.35)).is_err());
    assert!(size.check(&toml::Value::Float(1.6)).is_err());
    assert!(size.check(&toml::Value::Boolean(true)).is_err());
    let count = page.control("count").unwrap();
    assert_eq!(count.check(&toml::Value::Float(3.0)), Ok(toml::Value::Integer(3)));
    assert!(count.check(&toml::Value::Float(3.5)).is_err());
    assert!(page.control("mode").unwrap().check(&toml::Value::String("c".into())).is_err());
    let name = page.control("name").unwrap();
    assert!(name.check(&toml::Value::String("x".repeat(13))).is_err());
    assert!(name.check(&toml::Value::String("a\nb".into())).is_err());
    let old = parse(&minimal("[settings]\nx = 1\n[settings.ui]\nlabel = 3\n")).unwrap();
    assert!(old.settings_ui.is_none() && old.settings.contains_key("ui"));
}

#[test]
fn a_bad_settings_page_is_refused_with_its_line() {
    let page = |s: &str, ui: &str| level2(&format!("[settings]\n{s}\n[settings.ui]\n{ui}\n"));
    let e = error(&page("x = 1", "x = { label = \"X\", kind = \"toggle\" }"));
    assert!(e.starts_with("8:1: [settings.ui] \"x\": its value in [settings]: true or false expected"), "{e}");
    let e = error(&page("x = true", "y = { label = \"Y\", kind = \"toggle\" }"));
    assert!(e.contains("\"y\": no setting of this name"), "{e}");
    let e = error(&page("x = true", "x = { label = \"X\", kind = \"toggle\", colour = 1 }"));
    assert!(e.starts_with("8:") && e.contains("unknown field"), "{e}");
    let e = error(&page("x = true", "x = { label = \"X\", kind = \"button\" }"));
    assert!(e.contains("unknown variant"), "{e}");
    let e = error(&page("x = 1", "x = { label = \"X\", kind = \"slider\", min = 0, max = 10, step = 0.0001 }"));
    assert!(e.contains("at most 10000 steps"), "{e}");
    let e = error(&page("x = 1", "x = { label = \"X\", kind = \"slider\", min = 5, max = 1, step = 1 }"));
    assert!(e.contains("min below max"), "{e}");
    let e = error(&page("x = \"a\"", "x = { label = \"X\", kind = \"choice\", choices = [\"a\"] }"));
    assert!(e.contains("choices: 2 to 32"), "{e}");
    let e = error(&page("x = \"a\"", "x = { label = \"X\", kind = \"choice\", choices = [\"a\", \"a\"] }"));
    assert!(e.contains("different strings"), "{e}");
    let e = error(&page("x = true", "x = { label = \"\", kind = \"toggle\" }"));
    assert!(e.contains("label: 1 to 64 bytes"), "{e}");
    let e = error(&page("x = true", "x = { label = \"X\", kind = \"toggle\", min = 1 }"));
    assert!(e.contains("this kind takes no min"), "{e}");
    let e = error(&page("x = \"a\"", "x = { label = \"X\", kind = \"text\", max = 1000 }"));
    assert!(e.contains("max: the most characters"), "{e}");
    let e = error(&page("\"a b\" = true", "\"a b\" = { label = \"X\", kind = \"toggle\" }"));
    assert!(e.contains("A-Z a-z 0-9 _ . -"), "{e}");
    let e = error(&level2("[settings]\nui = 3\n"));
    assert!(e.contains("[settings.ui]"), "{e}");
    let many: String = (0..65).map(|i| format!("s{i} = true\n")).collect();
    let controls: String = (0..65).map(|i| format!("s{i} = {{ label = \"S\", kind = \"toggle\" }}\n")).collect();
    let e = error(&level2(&format!("[settings]\n{many}[settings.ui]\n{controls}")));
    assert!(e.contains("65 controls (at most 64)"), "{e}");
}

#[test]
fn the_player_is_told_what_a_package_with_scripts_can_do() {
    let scripts = "[scripts]\nclient = [\"client/main.luau\"]\n";
    assert_eq!((parse(&minimal("")).unwrap().told(), parse(&minimal("")).unwrap().told_key()), (None, None));
    let one = parse(&minimal(scripts)).unwrap();
    assert_eq!(one.told().unwrap(), format!("Without asking, it has {DEFAULT_ABILITIES_1}."));
    assert_eq!(one.told_key().unwrap(), "api1:none");
    let two = parse(&level2(scripts)).unwrap();
    assert_eq!(two.told().unwrap(), format!("Without asking, it has {DEFAULT_ABILITIES}."));
    let declared = parse(&level2(&format!("{scripts}[permissions]\ncareer = true\nrules = true\n"))).unwrap();
    let told = declared.told().unwrap();
    assert!(told.ends_with(" It also can change your profile (credits, riders' XP and levels, items) and can change the game's rules in single player (its runs are marked as modded)."), "{told}");
    assert_eq!(declared.told_key().unwrap(), "api2:career;rules");
}

#[test]
fn the_ui_hook_is_a_declared_wgsl_file() {
    let m = parse(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nui = \"shaders/ice.wgsl\"\n")).unwrap();
    assert_eq!(m.shaders.ui.as_deref(), Some("shaders/ice.wgsl"));
    assert!(m.gpu_code());
    let undeclared = error(&minimal("[shaders]\nfiles = [\"shaders/a.wgsl\"]\nui = \"shaders/ice.wgsl\"\n"));
    assert!(undeclared.contains("[shaders] ui: \"shaders/ice.wgsl\" is not one of the files"), "{undeclared}");
    let not_wgsl = error(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nui = \"shaders/ice.glsl\"\n"));
    assert!(not_wgsl.contains("[shaders] ui:") && not_wgsl.contains("a .wgsl file"), "{not_wgsl}");
    let outside = error(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nui = \"../ice.wgsl\"\n"));
    assert!(outside.contains("[shaders] ui:"), "{outside}");
    assert!(parse(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nui = 3\n")).is_err());
}

#[test]
fn the_ribbon_hook_is_a_declared_wgsl_file() {
    let m = parse(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nribbon = \"shaders/trail.wgsl\"\n")).unwrap();
    assert_eq!(m.shaders.ribbon.as_deref(), Some("shaders/trail.wgsl"));
    assert!(m.shaders.ui.is_none() && m.gpu_code());
    let undeclared = error(&minimal("[shaders]\nfiles = [\"shaders/a.wgsl\"]\nribbon = \"shaders/trail.wgsl\"\n"));
    assert!(undeclared.contains("[shaders] ribbon: \"shaders/trail.wgsl\" is not one of the files"), "{undeclared}");
    let not_wgsl = error(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nribbon = \"shaders/trail.glsl\"\n"));
    assert!(not_wgsl.contains("[shaders] ribbon:") && not_wgsl.contains("a .wgsl file"), "{not_wgsl}");
    let outside = error(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nribbon = \"../trail.wgsl\"\n"));
    assert!(outside.contains("[shaders] ribbon:"), "{outside}");
    assert!(parse(&minimal("[shaders]\nfiles = [\"shaders/*.wgsl\"]\nribbon = [1]\n")).is_err());
}
