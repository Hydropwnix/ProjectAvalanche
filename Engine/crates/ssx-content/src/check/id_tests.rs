use super::*;
use crate::test_dir::{TestDir, png_rgba};

const HEAD: &str = "[resource]\nname = \"pack\"\nversion = \"1.0.0\"\napi = 1\n";

fn ids_of(c: &Checked, want: &str) -> Vec<Option<String>> {
    let found: Vec<Option<String>> = c
        .findings
        .iter()
        .filter(|f| format!("{}:{}: {}", f.file, f.line, f.message).contains(want))
        .map(|f| f.id.as_ref().map(ToString::to_string))
        .collect();
    assert!(!found.is_empty(), "{want:?} not in {:#?}", c.findings);
    found
}

fn belongs(c: &Checked, want: &str, id: Option<&str>) {
    for got in ids_of(c, want) {
        assert_eq!(got.as_deref(), id, "{want:?}");
    }
}

#[test]
fn each_finding_belongs_to_the_id_it_was_found_for() {
    let d = TestDir::new("check-ids");
    let manifest = format!(
        "{HEAD}[files]\ninclude = [\"nothing/*.bin\"]\n[shaders]\nfiles = [\"shaders/*.wgsl\"]\n[add]\n\
         \"texture/gone\" = \"textures/gone.png\"\n\"texture/bad\" = \"textures/bad.png\"\n\
         \"material/rock\" = \"materials/rock.toml\"\n\"object/a\" = \"objects/a.toml\"\n\
         \"model/boulder\" = \"models/boulder.glb\"\n\"string/txt_x\" = \"data/s.toml\"\n\"track/t\" = \"data/t.toml\"\n\
         \"anim/air_walk\" = \"anims/air_walk.toml\"\n\"trick/a\" = \"tricks/a.toml\"\n\"trick/b\" = \"tricks/b.toml\"\n\
         [override]\n\"ssx:model/worlds/geometry/x_geo\" = \"models/boulder.glb\"\n\
         [patch]\n\"ssx:postfx/day_sunny_postfx\" = \"postfx/day.toml\"\n\"ssx:tuning/x\" = \"data/x.toml\"\n"
    );
    d.write("resource.toml", &manifest);
    d.write_bytes("textures/bad.png", b"not a png at all");
    d.write(
        "materials/rock.toml",
        "family = \"object\"\neffect = \"object_default\"\n[textures]\ndiffuseTexture = \"pack:texture/none\"\n",
    );
    d.write(
        "objects/a.toml",
        "model = \"pack:model/missing\"\nlod_thresholds = [0.4]\ncontroller = \"ssx:script/scripts/x\"\n",
    );
    d.write_bytes("models/boulder.glb", &super::tests::prop_glb(2));
    d.write("data/s.toml", "x = 1\n");
    d.write("data/t.toml", "x = 1\n");
    d.write("strings/en.toml", "hello = \"a %1d placeholder\"\n");
    d.write("anims/air_walk.toml", crate::trick::template::ANIM_TOML);
    d.write("tricks/a.toml", &crate::trick::template::trick_toml("pack"));
    d.write("tricks/b.toml", &crate::trick::template::trick_toml("pack"));
    d.write("postfx/day.toml", "shader = \"shaders/none.wgsl\"\n");
    d.write("data/x.toml", "a = [\n");
    d.write_bytes("loose/extra.png", &png_rgba(1, 1, [0; 4]));
    let c = check_package(&d.0, &texture::Limits::default());

    belongs(&c, "pack:texture/gone: names \"textures/gone.png\"", Some("pack:texture/gone"));
    belongs(&c, "pack:texture/bad: textures/bad.png", Some("pack:texture/bad"));
    belongs(&c, "data/x.toml:", Some("ssx:tuning/x"));
    belongs(&c, "postfx/day.toml:1: shader \"shaders/none.wgsl\"", Some("ssx:postfx/day_sunny_postfx"));
    belongs(&c, "materials/rock.toml:4: texture pack:texture/none", Some("pack:material/rock"));
    belongs(&c, "objects/a.toml:1: model pack:model/missing", Some("pack:object/a"));
    let refs: Vec<(String, Option<String>)> =
        c.references.iter().map(|r| (r.id.to_string(), r.entry.as_ref().map(ToString::to_string))).collect();
    assert!(refs.contains(&("ssx:script/scripts/x".into(), Some("pack:object/a".into()))), "{refs:?}");
    belongs(&c, "ssx:model/worlds/geometry/x_geo: in place of one disc mesh", Some("ssx:model/worlds/geometry/x_geo"));
    belongs(&c, "pack:string/txt_x: strings come from the tables", Some("pack:string/txt_x"));
    belongs(&c, "strings/en.toml:1: \"hello\": a placeholder", Some("pack:string/hello"));
    belongs(&c, "input: up-up is pack:trick/a's already", Some("pack:trick/b"));
    let named: Vec<_> = ids_of(&c, "no string table of the package has pack:string/air_walk_uber");
    assert_eq!(named, [Some("pack:trick/a".to_string()), Some("pack:trick/b".to_string())]);
    belongs(&c, "loose/extra.png:0: named by no entry", None);
    belongs(&c, "[files.include] \"nothing/*.bin\" matches no file", None);
    belongs(&c, "the game does not read this kind from packages", None);
}
