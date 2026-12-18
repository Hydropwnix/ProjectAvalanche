use serde_json::{Value, json};
use ssx_core::text::Text;

use crate::types::{Channel, Contains, Online};
use crate::{Error, read_index, verify};

fn good() -> Value {
    json!({
        "format": 1,
        "generated": "2026-12-01T12:00:00Z",
        "checker": "0.4.0",
        "projects": [{
            "name": "neon-board",
            "type": "mod",
            "title": "Neon board",
            "summary": "Elise's first board in neon green.",
            "description": "A board.\nWith a tab\tand a line break.",
            "authors": ["Your Name"],
            "repo": { "id": 123456789u64, "full_name": "someone/neon-board", "default_branch": "main" },
            "owner": { "login": "someone", "id": 42 },
            "categories": ["cosmetic"],
            "licence": "MIT",
            "downloads": 12340,
            "published": "2026-11-30T18:02:11Z",
            "updated": "2026-12-01T09:40:00Z",
            "icon": { "file": hex() + ".webp", "width": 256, "height": 256 },
            "gallery": [],
            "links": { "issues": "https://github.com/someone/neon-board/issues" },
            "versions": [{
                "version": "1.2.0",
                "channel": "release",
                "api": 1,
                "date": "2026-12-01T09:40:00Z",
                "asset": {
                    "url": "https://github.com/someone/neon-board/releases/download/v1.2.0/neon-board-1.2.0.zip",
                    "size": 1828,
                    "sha256": "ab".repeat(32),
                },
                "contains": ["boards", "textures", "scripts"],
                "online": "looks",
                "needs": ["client-scripts"],
                "requires": [],
                "changes": { "replaces": 1, "adds": 0, "patches": 0 },
                "checked": { "with": "0.4.0", "warnings": 0 },
                "downloads": 8000,
            }],
        }],
        "extras": {
            "site": { "file": "site-abc.json", "sha256": "cd".repeat(32) },
            "refused": { "file": "refused-abc.json", "sha256": "ef".repeat(32) },
        },
    })
}

fn hex() -> String {
    "3f".repeat(32)
}

fn good_bytes() -> Vec<u8> {
    serde_json::to_vec(&good()).expect("the fixture is JSON")
}

#[track_caller]
fn refused(v: &Value) -> Error {
    let bytes = serde_json::to_vec(v).expect("the fixture is JSON");
    read_index(&bytes).expect_err("the index is refused")
}

#[track_caller]
fn refused_at(v: &Value, path: &str, reason: &str) {
    let e = refused(v);
    assert_eq!(e.path(), path, "{e}: {v}");
    assert!(e.reason().contains(reason), "{e}: expected {reason:?}");
}

#[track_caller]
fn accepted(v: &Value) {
    let bytes = serde_json::to_vec(v).expect("the fixture is JSON");
    if let Err(e) = read_index(&bytes) {
        panic!("refused: {e}: {v}");
    }
}

fn version(v: &mut Value) -> &mut Value {
    &mut v["projects"][0]["versions"][0]
}

fn versions(v: &mut Value, n: usize) {
    let one = v["projects"][0]["versions"][0].clone();
    let list = (1..=n)
        .map(|i| {
            let mut x = one.clone();
            x["version"] = json!(format!("{i}.0.0"));
            x
        })
        .collect();
    v["projects"][0]["versions"] = Value::Array(list);
}

fn projects(v: &mut Value, n: usize) {
    let one = v["projects"][0].clone();
    let list = (0..n)
        .map(|i| {
            let mut x = one.clone();
            let name = format!("p{i}");
            x["name"] = json!(name);
            x["repo"]["full_name"] = json!(format!("someone/{name}"));
            x["versions"][0]["asset"]["url"] =
                json!(format!("https://github.com/someone/{name}/releases/download/v1.2.0/{name}.zip"));
            x
        })
        .collect();
    v["projects"] = Value::Array(list);
}

#[test]
fn a_good_index_is_read() {
    let index = read_index(&good_bytes()).expect("accepted");
    assert_eq!((index.checker.as_str(), index.projects.len()), ("0.4.0", 1));
    let p = &index.projects[0];
    assert_eq!((p.name.as_str(), p.title.as_str(), p.authors.len()), ("neon-board", "Neon board", 1));
    assert_eq!((p.repo.id, p.owner.login.as_str(), p.licence.as_deref()), (123456789, "someone", Some("MIT")));
    assert_eq!(p.description, "A board.\nWith a tab\tand a line break.", "text keeps its breaks and tabs");
    let v = &p.versions[0];
    assert_eq!((v.channel, v.online), (Channel::Release, Online::Looks));
    assert_eq!(v.contains, [Contains::Boards, Contains::Textures, Contains::Scripts]);
    assert_eq!((v.asset.size, v.asset.sha256[0], v.downloads), (1828, 0xab, 8000));
    assert_eq!(p.latest().map(|v| v.version.as_str()), Some("1.2.0"));
    assert_eq!(p.newer_beta().map(|v| v.version.as_str()), None);
    assert_eq!(index.extras.site.file, "site-abc.json");
    assert_eq!(index.extras.refused.sha256[0], 0xef);
}

#[test]
fn every_rule_is_refused_with_its_path() {
    type Change = (&'static str, &'static str, fn(&mut Value));
    let cases: &[Change] = &[
        ("unknown key at the root", "index", |v| v["surprise"] = json!(1)),
        ("a missing key", "index", |v| _ = v.as_object_mut().unwrap().remove("checker")),
        ("another format", "index.format", |v| v["format"] = json!(2)),
        ("format not a number", "index.format", |v| v["format"] = json!("1")),
        ("extras not an object", "index.extras", |v| v["extras"] = json!([])),
        ("an unknown key in extras", "index.extras", |v| v["extras"]["other"] = json!(1)),
        ("a missing extras key", "index.extras", |v| _ = v["extras"].as_object_mut().unwrap().remove("site")),
        ("an extras file not a name", "index.extras.site.file", |v| v["extras"]["site"]["file"] = json!("Site.json")),
        ("an extras file of the wrong kind", "index.extras.site.file", |v| {
            v["extras"]["site"]["file"] = json!("site-a.txt")
        }),
        ("an extras hash not hex", "index.extras.refused.sha256", |v| {
            v["extras"]["refused"]["sha256"] = json!("zz".repeat(32))
        }),
        ("projects not an array", "index.projects", |v| v["projects"] = json!({})),
        ("two projects of one name", "index.projects", |v| {
            let p = v["projects"][0].clone();
            v["projects"] = json!([p.clone(), p]);
        }),
        ("a generated date without Z", "index.generated", |v| v["generated"] = json!("2026-12-01T12:00:00")),
        ("a checker that is not a version", "index.checker", |v| v["checker"] = json!("0.4")),
        ("a project not an object", "index.projects[0]", |v| v["projects"][0] = json!([])),
        ("an unknown key in a project", "index.projects[0]", |v| v["projects"][0]["extra"] = json!(true)),
        ("a project name not a package name", "index.projects[0].name", |v| {
            v["projects"][0]["name"] = json!("Neon-Board")
        }),
        ("a reserved name", "index.projects[0].name", |v| v["projects"][0]["name"] = json!("maps")),
        ("a device name", "index.projects[0].name", |v| v["projects"][0]["name"] = json!("con.txt")),
        ("the name `.`", "index.projects[0].name", |v| v["projects"][0]["name"] = json!(".")),
        ("an empty name", "index.projects[0].name", |v| v["projects"][0]["name"] = json!("")),
        ("a repository not owner/name", "index.projects[0].repo.full_name", |v| {
            v["projects"][0]["repo"]["full_name"] = json!("nope")
        }),
        ("a repository owner of 40", "index.projects[0].repo.full_name", |v| {
            v["projects"][0]["repo"]["full_name"] = json!(format!("{}/neon-board", "a".repeat(40)))
        }),
        ("a repository name of 101", "index.projects[0].repo.full_name", |v| {
            v["projects"][0]["repo"]["full_name"] = json!(format!("someone/{}", "a".repeat(101)))
        }),
        ("a repository owner with a dot", "index.projects[0].repo.full_name", |v| {
            v["projects"][0]["repo"]["full_name"] = json!("some.one/neon-board")
        }),
        ("an owner that is not the repository's", "index.projects[0].owner.login", |v| {
            v["projects"][0]["owner"]["login"] = json!("else")
        }),
        ("a login with a bad character", "index.projects[0].owner.login", |v| {
            v["projects"][0]["owner"]["login"] = json!("some_one")
        }),
        ("a branch with ..", "index.projects[0].repo.default_branch", |v| {
            v["projects"][0]["repo"]["default_branch"] = json!("a..b")
        }),
        ("a branch with a space", "index.projects[0].repo.default_branch", |v| {
            v["projects"][0]["repo"]["default_branch"] = json!("a b")
        }),
        ("an issues link that is not https", "index.projects[0].links.issues", |v| {
            v["projects"][0]["links"]["issues"] = json!("http://github.com/x")
        }),
        ("a discord link of another host", "index.projects[0].links.discord", |v| {
            v["projects"][0]["links"]["discord"] = json!("https://example.com/invite")
        }),
        ("an unknown link", "index.projects[0].links", |v| {
            v["projects"][0]["links"]["home"] = json!("https://github.com/x")
        }),
        ("a licence that is not an SPDX id", "index.projects[0].licence", |v| {
            v["projects"][0]["licence"] = json!("MIT license")
        }),
        ("a licence of 65", "index.projects[0].licence", |v| v["projects"][0]["licence"] = json!("a".repeat(65))),
        ("a type not in the list", "index.projects[0].type", |v| v["projects"][0]["type"] = json!("plugin")),
        ("a title of blanks", "index.projects[0].title", |v| v["projects"][0]["title"] = json!("   ")),
        ("a title of 257 bytes", "index.projects[0].title", |v| v["projects"][0]["title"] = json!("x".repeat(257))),
        ("a summary of 481 bytes", "index.projects[0].summary", |v| {
            v["projects"][0]["summary"] = json!("x".repeat(481))
        }),
        ("a description of 4 097 bytes", "index.projects[0].description", |v| {
            v["projects"][0]["description"] = json!("x".repeat(4097))
        }),
        ("a description with a carriage return", "index.projects[0].description", |v| {
            v["projects"][0]["description"] = json!("a\rb")
        }),
        ("a description with a C1 character", "index.projects[0].description", |v| {
            v["projects"][0]["description"] = json!("a\u{85}b")
        }),
        ("more than 1 024 authors", "index.projects[0].authors", |v| {
            v["projects"][0]["authors"] = json!(vec!["a"; 1025])
        }),
        ("an author of 257 bytes", "index.projects[0].authors[0]", |v| {
            v["projects"][0]["authors"] = json!(["x".repeat(257)])
        }),
        ("no category", "index.projects[0].categories", |v| v["projects"][0]["categories"] = json!([])),
        ("four categories", "index.projects[0].categories", |v| {
            v["projects"][0]["categories"] = json!(["cosmetic", "fun", "utility", "realism"])
        }),
        ("a category not in the list", "index.projects[0].categories[0]", |v| {
            v["projects"][0]["categories"] = json!(["shiny"])
        }),
        ("an icon not named by its hash", "index.projects[0].icon.file", |v| {
            v["projects"][0]["icon"]["file"] = json!("icon.webp")
        }),
        ("an icon hash with a capital", "index.projects[0].icon.file", |v| {
            v["projects"][0]["icon"]["file"] = json!(format!("{}.webp", "AB".repeat(32)))
        }),
        ("an icon of 15 px", "index.projects[0].icon.width", |v| v["projects"][0]["icon"]["width"] = json!(15)),
        ("an icon of 4 097 px", "index.projects[0].icon.height", |v| v["projects"][0]["icon"]["height"] = json!(4097)),
        ("a gallery of 13", "index.projects[0].gallery", |v| {
            let g = json!({"image": {"file": hex() + ".webp", "width": 16, "height": 16}, "thumb": {"file": hex() + ".webp", "width": 16, "height": 16}, "caption": ""});
            v["projects"][0]["gallery"] = json!(vec![g; 13]);
        }),
        ("a gallery caption of 201 bytes", "index.projects[0].gallery[0].caption", |v| {
            v["projects"][0]["gallery"] = json!([{"image": {"file": hex() + ".webp", "width": 16, "height": 16}, "thumb": {"file": hex() + ".webp", "width": 16, "height": 16}, "caption": "x".repeat(201)}]);
        }),
        ("a gallery caption with a line separator", "index.projects[0].gallery[0].caption", |v| {
            v["projects"][0]["gallery"] = json!([{"image": {"file": hex() + ".webp", "width": 16, "height": 16}, "thumb": {"file": hex() + ".webp", "width": 16, "height": 16}, "caption": "a\u{2028}b"}]);
        }),
        ("no version", "index.projects[0].versions", |v| v["projects"][0]["versions"] = json!([])),
        ("versions not newest first", "index.projects[0].versions", |v| {
            let v1 = v["projects"][0]["versions"][0].clone();
            let mut older = v1.clone();
            older["version"] = json!("1.1.0");
            older["date"] = json!("2026-11-01T00:00:00Z");
            let mut newer = v1.clone();
            newer["date"] = json!("2026-12-02T00:00:00Z");
            v["projects"][0]["versions"] = json!([older, newer]);
        }),
        ("a version twice", "index.projects[0].versions", |v| {
            let v1 = v["projects"][0]["versions"][0].clone();
            v["projects"][0]["versions"] = json!([v1.clone(), v1]);
        }),
        ("an unknown key in a version", "index.projects[0].versions[0]", |v| version(v)["extra"] = json!(1)),
        ("a missing version key", "index.projects[0].versions[0]", |v| {
            _ = version(v).as_object_mut().unwrap().remove("api")
        }),
        ("a version that is not MAJOR.MINOR.PATCH", "index.projects[0].versions[0].version", |v| {
            version(v)["version"] = json!("1.2")
        }),
        ("a version with a leading zero", "index.projects[0].versions[0].version", |v| {
            version(v)["version"] = json!("01.2.0")
        }),
        ("a version part of 10 digits", "index.projects[0].versions[0].version", |v| {
            version(v)["version"] = json!("1000000000.0.0")
        }),
        ("an asset that is not an object", "index.projects[0].versions[0].asset", |v| version(v)["asset"] = json!("x")),
        ("an unknown key in the asset", "index.projects[0].versions[0].asset", |v| {
            version(v)["asset"]["name"] = json!("a.zip")
        }),
        ("an asset of another repository", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] = json!("https://github.com/other/neon-board/releases/download/v1.2.0/a.zip")
        }),
        ("an asset that moves out of the release folder", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] =
                json!("https://github.com/someone/neon-board/releases/download/../../other/x.zip")
        }),
        ("an asset that is not a URL", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] = json!("not a url")
        }),
        ("an asset that is not https", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] = json!("http://github.com/someone/neon-board/releases/download/v1.2.0/a.zip")
        }),
        ("an asset with another host", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] = json!("https://example.com/someone/neon-board/releases/download/v1.2.0/a.zip")
        }),
        ("an asset with a port", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] =
                json!("https://github.com:8443/someone/neon-board/releases/download/v1.2.0/a.zip")
        }),
        ("an asset with a user", "index.projects[0].versions[0].asset.url", |v| {
            version(v)["asset"]["url"] = json!("https://u@github.com/someone/neon-board/releases/download/v1.2.0/a.zip")
        }),
        ("a SHA-256 of 63 digits", "index.projects[0].versions[0].asset.sha256", |v| {
            version(v)["asset"]["sha256"] = json!("ab".repeat(31) + "a")
        }),
        ("a SHA-256 with a capital", "index.projects[0].versions[0].asset.sha256", |v| {
            version(v)["asset"]["sha256"] = json!("AB".repeat(32))
        }),
        ("a size of 21 bytes", "index.projects[0].versions[0].asset.size", |v| version(v)["asset"]["size"] = json!(21)),
        ("a size over 2^31", "index.projects[0].versions[0].asset.size", |v| {
            version(v)["asset"]["size"] = json!(2u64.pow(31) + 1)
        }),
        ("an API level of 0", "index.projects[0].versions[0].api", |v| version(v)["api"] = json!(0)),
        ("an API level of 1 001", "index.projects[0].versions[0].api", |v| version(v)["api"] = json!(1001)),
        ("a date without a time", "index.projects[0].versions[0].date", |v| version(v)["date"] = json!("2026-12-01")),
        ("an impossible month", "index.projects[0].versions[0].date", |v| {
            version(v)["date"] = json!("2026-13-01T00:00:00Z")
        }),
        ("a day of 0", "index.projects[0].versions[0].date", |v| version(v)["date"] = json!("2026-12-00T00:00:00Z")),
        ("a day of 32", "index.projects[0].versions[0].date", |v| version(v)["date"] = json!("2026-12-32T00:00:00Z")),
        ("a second of 60", "index.projects[0].versions[0].date", |v| {
            version(v)["date"] = json!("2026-12-01T00:00:60Z")
        }),
        ("the hour 24 with a minute", "index.projects[0].versions[0].date", |v| {
            version(v)["date"] = json!("2026-12-01T24:00:01Z")
        }),
        ("a channel not in the list", "index.projects[0].versions[0].channel", |v| {
            version(v)["channel"] = json!("stable")
        }),
        ("a contains entry twice", "index.projects[0].versions[0].contains", |v| {
            version(v)["contains"] = json!(["boards", "boards"])
        }),
        ("a contains entry not in the list", "index.projects[0].versions[0].contains[0]", |v| {
            version(v)["contains"] = json!(["zones"])
        }),
        ("an unknown need", "index.projects[0].versions[0].needs[0]", |v| version(v)["needs"] = json!(["gpu"])),
        ("a need twice", "index.projects[0].versions[0].needs", |v| {
            version(v)["needs"] = json!(["shader-code", "shader-code"])
        }),
        ("an unknown online value", "index.projects[0].versions[0].online", |v| {
            version(v)["online"] = json!("everything")
        }),
        ("a requirement without its range", "index.projects[0].versions[0].requires[0]", |v| {
            version(v)["requires"] = json!([{"name": "neon"}])
        }),
        ("a requirement not a package name", "index.projects[0].versions[0].requires[0].name", |v| {
            version(v)["requires"] = json!([{"name": "Neon", "range": "*"}])
        }),
        ("a range of 129 bytes", "index.projects[0].versions[0].requires[0].range", |v| {
            version(v)["requires"] = json!([{"name": "neon", "range": "x".repeat(129)}])
        }),
        ("more than 1 024 requirements", "index.projects[0].versions[0].requires", |v| {
            let r = json!({"name": "neon", "range": "*"});
            version(v)["requires"] = Value::Array(vec![r; 1025]);
        }),
        ("more than 16 384 changes", "index.projects[0].versions[0].changes.replaces", |v| {
            version(v)["changes"]["replaces"] = json!(16385)
        }),
        ("a negative count", "index.projects[0].versions[0].downloads", |v| version(v)["downloads"] = json!(-1)),
        ("a fractional number", "index.projects[0].versions[0].downloads", |v| version(v)["downloads"] = json!(1.5)),
        ("a number over 2^53", "index.projects[0].versions[0].downloads", |v| {
            version(v)["downloads"] = json!(9007199254740992u64)
        }),
        ("a checker that is not a version", "index.projects[0].versions[0].checked.with", |v| {
            version(v)["checked"]["with"] = json!("0.4")
        }),
        ("more than 100 000 warnings", "index.projects[0].versions[0].checked.warnings", |v| {
            version(v)["checked"]["warnings"] = json!(100001)
        }),
        ("a negative repository id", "index.projects[0].repo.id", |v| v["projects"][0]["repo"]["id"] = json!(0)),
        ("a negative owner id", "index.projects[0].owner.id", |v| v["projects"][0]["owner"]["id"] = json!(0)),
        ("a negative project count", "index.projects[0].downloads", |v| v["projects"][0]["downloads"] = json!(-5)),
    ];
    for (why, path, change) in cases {
        let mut v = good();
        change(&mut v);
        let e = refused(&v);
        assert_eq!(e.path(), *path, "{why}: {e}");
    }
}

#[test]
fn every_limit_is_read_at_its_bound() {
    type Bound = (&'static str, fn(&mut Value));
    let cases: &[Bound] = &[
        ("10 000 projects", |v| projects(v, 10_000)),
        ("500 versions", |v| versions(v, 500)),
        ("1 024 authors", |v| v["projects"][0]["authors"] = json!(vec!["a"; 1024])),
        ("12 gallery pictures", |v| {
            let g = json!({"image": {"file": hex() + ".webp", "width": 16, "height": 16}, "thumb": {"file": hex() + ".webp", "width": 16, "height": 16}, "caption": ""});
            v["projects"][0]["gallery"] = json!(vec![g; 12]);
        }),
        ("a description of 4 096 bytes", |v| v["projects"][0]["description"] = json!("x".repeat(4096))),
        ("a title of 256 bytes", |v| v["projects"][0]["title"] = json!("x".repeat(256))),
        ("a summary of 480 bytes", |v| v["projects"][0]["summary"] = json!("x".repeat(480))),
        ("an author of 256 bytes", |v| v["projects"][0]["authors"] = json!(["x".repeat(256)])),
        ("a caption of 200 bytes", |v| {
            v["projects"][0]["gallery"] = json!([{"image": {"file": hex() + ".webp", "width": 16, "height": 16}, "thumb": {"file": hex() + ".webp", "width": 16, "height": 16}, "caption": "x".repeat(200)}]);
        }),
        ("a URL of 2 048 bytes", |v| {
            let head = "https://github.com/someone/neon-board/releases/download/v1.2.0/";
            let url = format!("{head}{}.zip", "a".repeat(2048 - head.len() - 4));
            assert_eq!(url.len(), 2048);
            version(v)["asset"]["url"] = json!(url);
        }),
        ("a range of 128 bytes", |v| version(v)["requires"] = json!([{"name": "neon", "range": "x".repeat(128)}])),
        ("an empty range", |v| version(v)["requires"] = json!([{"name": "neon", "range": ""}])),
        ("1 024 requirements", |v| {
            let r = json!({"name": "neon", "range": "*"});
            version(v)["requires"] = Value::Array(vec![r; 1024]);
        }),
        ("a name of 64 bytes", |v| {
            let name = "a".repeat(64);
            v["projects"][0]["name"] = json!(name);
            v["projects"][0]["repo"]["full_name"] = json!(format!("someone/{name}"));
            version(v)["asset"]["url"] =
                json!(format!("https://github.com/someone/{name}/releases/download/v1/{name}.zip"));
        }),
        ("a repository owner of 39 and a name of 100", |v| {
            let owner = "a".repeat(39);
            let name = format!("{}{}", "b".repeat(99), "c");
            let full = format!("{owner}/{name}");
            assert_eq!(full.len(), 140);
            v["projects"][0]["repo"]["full_name"] = json!(full);
            v["projects"][0]["owner"]["login"] = json!(owner);
            version(v)["asset"]["url"] = json!(format!("https://github.com/{owner}/{name}/releases/download/v1/a.zip"));
        }),
        ("a login of 39", |v| {
            let login = "a".repeat(39);
            v["projects"][0]["repo"]["full_name"] = json!(format!("{login}/neon-board"));
            v["projects"][0]["owner"]["login"] = json!(login);
            version(v)["asset"]["url"] =
                json!(format!("https://github.com/{login}/neon-board/releases/download/v1/a.zip"));
        }),
        ("a branch of 255", |v| v["projects"][0]["repo"]["default_branch"] = json!("a".repeat(255))),
        ("an SPDX id of 64", |v| v["projects"][0]["licence"] = json!("a".repeat(64))),
        ("a media file of 16 px", |v| {
            v["projects"][0]["icon"]["width"] = json!(16);
            v["projects"][0]["icon"]["height"] = json!(16);
        }),
        ("a media file of 4 096 px", |v| {
            v["projects"][0]["icon"]["width"] = json!(4096);
            v["projects"][0]["icon"]["height"] = json!(4096);
        }),
        ("no downloads", |v| v["projects"][0]["downloads"] = json!(0)),
        ("downloads of 2^53-1", |v| v["projects"][0]["downloads"] = json!(9007199254740991u64)),
        ("a size of 22 bytes", |v| version(v)["asset"]["size"] = json!(22)),
        ("a size of 2^31", |v| version(v)["asset"]["size"] = json!(2u64.pow(31))),
        ("an API level of 1 000", |v| version(v)["api"] = json!(1000)),
        ("16 384 changes", |v| version(v)["changes"]["replaces"] = json!(16384)),
        ("100 000 warnings", |v| version(v)["checked"]["warnings"] = json!(100000)),
        ("a repository id of 1", |v| v["projects"][0]["repo"]["id"] = json!(1)),
        ("all 22 contents", |v| {
            version(v)["contains"] = json!(Contains::NAMES);
        }),
        ("all 3 needs", |v| version(v)["needs"] = json!(crate::Need::NAMES)),
        ("three categories", |v| v["projects"][0]["categories"] = json!(["cosmetic", "fun", "utility"])),
        ("a beta version", |v| version(v)["channel"] = json!("beta")),
        ("no authors", |v| v["projects"][0]["authors"] = json!([])),
        ("no links", |v| v["projects"][0]["links"] = json!({})),
        ("no licence", |v| v["projects"][0]["licence"] = json!(null)),
        ("no icon", |v| v["projects"][0]["icon"] = json!(null)),
        ("no gallery", |v| v["projects"][0]["gallery"] = json!([])),
        ("no contains, needs or requirements", |v| {
            version(v)["contains"] = json!([]);
            version(v)["needs"] = json!([]);
            version(v)["requires"] = json!([]);
        }),
        ("the hour 24 as the day's end", |v| version(v)["date"] = json!("2026-12-01T24:00:00Z")),
        ("the hour 24 with .000", |v| version(v)["date"] = json!("2026-12-01T24:00:00.000Z")),
        ("a day the month does not have", |v| version(v)["date"] = json!("2026-02-30T00:00:00Z")),
        ("a date with .fff", |v| version(v)["date"] = json!("2026-12-01T09:40:00.123Z")),
    ];
    for (why, change) in cases {
        let mut v = good();
        change(&mut v);
        let bytes = serde_json::to_vec(&v).expect("the fixture is JSON");
        if let Err(e) = read_index(&bytes) {
            panic!("{why} is refused: {e}");
        }
    }
}

#[test]
fn whole_numbers_are_read_as_javascript_reads_them() {
    let mut v = good();
    v["projects"][0]["downloads"] = json!(1.0);
    assert_eq!(read_index(&serde_json::to_vec(&v).unwrap()).unwrap().projects[0].downloads, 1);
    let mut v = good();
    v["projects"][0]["downloads"] = json!(-0.0);
    accepted(&v);
    let mut v = good();
    v["projects"][0]["downloads"] = json!("1");
    refused_at(&v, "index.projects[0].downloads", "whole number");
}

#[test]
fn hostile_characters_are_refused_where_read_ts_refuses_them() {
    for c in [
        '\0', '\u{7}', '\u{b}', '\u{1b}', '\u{7f}', '\u{9b}', '\u{61c}', '\u{200b}', '\u{200e}', '\u{202a}',
        '\u{202e}', '\u{2060}', '\u{2066}', '\u{feff}', '\u{2028}', '\u{2029}', '\t', '\n', '\r',
    ] {
        let mut v = good();
        v["projects"][0]["summary"] = json!(format!("a{c}b"));
        refused_at(&v, "index.projects[0].summary", "control, bidirectional or zero-width");
        let mut v = good();
        v["projects"][0]["description"] = json!(format!("a{c}b"));
        if matches!(c, '\t' | '\n') {
            accepted(&v);
        } else {
            refused_at(&v, "index.projects[0].description", "control, bidirectional or zero-width");
        }
    }
}

#[test]
fn the_asset_url_is_the_one_a_browser_normalises() {
    for (why, url, expected) in [
        (
            "an uppercase host",
            "https://GitHub.com/someone/neon-board/releases/download/v1.2.0/a.zip",
            "https://github.com/someone/neon-board/releases/download/v1.2.0/a.zip",
        ),
        (
            "a dot segment",
            "https://github.com/someone/neon-board/releases/download/v1.2.0/./a.zip",
            "https://github.com/someone/neon-board/releases/download/v1.2.0/a.zip",
        ),
        (
            "a dot-dot inside the release folder",
            "https://github.com/someone/neon-board/releases/download/v1.2.0/../a.zip",
            "https://github.com/someone/neon-board/releases/download/a.zip",
        ),
        (
            "a query",
            "https://github.com/someone/neon-board/releases/download/v1.2.0/a.zip?x=1",
            "https://github.com/someone/neon-board/releases/download/v1.2.0/a.zip?x=1",
        ),
    ] {
        let mut v = good();
        version(&mut v)["asset"]["url"] = json!(url);
        let index = read_index(&serde_json::to_vec(&v).unwrap()).unwrap_or_else(|e| panic!("{why}: {e}"));
        assert_eq!(index.projects[0].versions[0].asset.url, expected, "{why}");
    }
}

#[test]
fn the_signature_is_the_indexs_bytes_under_the_projects_key() {
    use base64::Engine as _;
    use ed25519_dalek::{Signer, SigningKey};
    let key = SigningKey::from_bytes(&[7u8; 32]);
    let public = key.verifying_key().to_bytes();
    let bytes = good_bytes();
    let sig = key.sign(&bytes);
    let text = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
    verify(&bytes, &text, &public).expect("the good signature");
    assert_eq!(crate::decode_signature(&text).unwrap(), sig.to_bytes());
    assert!(crate::decode_signature(text.trim_end_matches('=')).is_ok(), "padding left out, as a browser takes it");
    let other = SigningKey::from_bytes(&[9u8; 32]).verifying_key().to_bytes();
    assert!(verify(&bytes, &text, &other).is_err_and(|e| e.reason().contains("does not verify")));
    let mut flipped = sig.to_bytes();
    flipped[10] ^= 1;
    assert!(verify(&bytes, &base64::engine::general_purpose::STANDARD.encode(flipped), &public).is_err());
    let mut changed = bytes.clone();
    changed[10] ^= 1;
    assert!(verify(&changed, &text, &public).is_err());
    let short = base64::engine::general_purpose::STANDARD.encode(&sig.to_bytes()[..63]);
    assert!(verify(&bytes, &short, &public).is_err_and(|e| e.reason().contains("63 bytes")));
    assert!(verify(&bytes, "not base64 !", &public).is_err_and(|e| e.reason().contains("not base64")));
    let index = crate::verify_and_read(&bytes, &text, &public).expect("signed and read");
    assert_eq!(index.projects[0].name, "neon-board");
    assert!(crate::verify_and_read(&changed, &text, &public).is_err(), "read only behind the signature");
}

#[test]
fn the_projects_key_is_an_ed25519_key() {
    use base64::Engine as _;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&ssx_core::MODS_INDEX_PUBLIC_KEY).expect("the project's key");
    assert_eq!(key.to_bytes(), ssx_core::MODS_INDEX_PUBLIC_KEY);
    assert!(!key.is_weak(), "the project's key is not a weak key");
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(key.to_bytes()),
        "r/WNg/RNsIvr061SLz2RsYodcPX3HK3CY5CqGzXQAC8=",
        "the base64 the indexer publishes is these bytes"
    );
}

#[test]
fn no_cut_or_mutated_index_panics() {
    let bytes = good_bytes();
    for cut in 0..bytes.len() {
        let _ = read_index(&bytes[..cut]);
    }
    let mut v = good();
    v["projects"][0]["gallery"] = json!([{"image": {"file": hex() + ".webp", "width": 16, "height": 16}, "thumb": {"file": hex() + ".webp", "width": 16, "height": 16}, "caption": "a"}]);
    let bytes = serde_json::to_vec(&v).unwrap();
    for at in 0..bytes.len() {
        for mask in [0x01u8, 0x20, 0xff] {
            let mut changed = bytes.clone();
            changed[at] ^= mask;
            let _ = read_index(&changed);
        }
    }
    for bad in ["", "=", "!!!!", "AAAA", "a".repeat(200).as_str()] {
        let _ = crate::decode_signature(bad);
    }
    let _ = read_index(&[b'{'; 100]);
    let _ = read_index(&[0xff, 0xfe, b'{', b'}']);
    let _ = read_index(b"\xef\xbb\xbf{\"format\":1}");
}

#[test]
fn an_index_over_its_cap_is_refused() {
    let big = vec![b' '; crate::MAX_INDEX_BYTES as usize + 1];
    let e = read_index(&big).expect_err("too large");
    assert!(Text::new(&e).contains("larger than"), "{e}");
}

#[test]
fn a_byte_order_mark_is_taken_off() {
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend(good_bytes());
    assert!(read_index(&bytes).is_ok());
}
