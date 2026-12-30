//! `install` against the player's list of packages (out of `ssx-assets`' `content::mods` tests when the mod tools
//! became a crate of their own, pull request #184).

use ssx_assets::content::mods::{ENABLED_FILE, MODS_DIR};

use super::install;

/// A temporary app folder, removed on drop.
struct App(std::path::PathBuf);

impl App {
    fn new(tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("ssx-modtool-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join(MODS_DIR)).unwrap();
        App(p)
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// A package `Mods/<folder>/` named `name` overriding `rock` with a 1×1 PNG of `v`.
    fn package(&self, folder: &str, name: &str, v: u8) {
        let manifest = format!(
            "[resource]\nname = \"{name}\"\nversion = \"1.0.0\"\napi = 1\npriority = 0\n\n[override]\n\
             \"ssx:texture/worlds/textures/rock\" = \"t/rock.png\"\n"
        );
        self.write(&format!("{MODS_DIR}/{folder}/resource.toml"), manifest.as_bytes());
        self.write(&format!("{MODS_DIR}/{folder}/t/rock.png"), &png1(v));
    }

    fn list(&self, entries: &[(&str, bool)]) {
        let rows: String =
            entries.iter().map(|(f, e)| format!("[[mods]]\nfolder = \"{f}\"\nenabled = {e}\n\n")).collect();
        self.write(ENABLED_FILE, format!("format = 1\n\n{rows}").as_bytes());
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png1(v: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 1, 1);
    e.set_color(png::ColorType::Rgba);
    let mut w = e.write_header().unwrap();
    w.write_image_data(&[v, v, v, 255]).unwrap();
    w.finish().unwrap();
    out
}

/// A list that cannot be read refuses an install before a file is changed: the installed version stays where it is, a
/// new one is not left unlisted beside it.
#[test]
fn an_install_waits_for_a_list_that_reads() {
    let (t, other) = (App::new("install-newer"), App::new("install-newer-source"));
    t.package("neon", "neon", 1);
    other.package("neon", "neon", 2);
    let source = other.0.join(MODS_DIR).join("neon");
    let installed = t.0.join(MODS_DIR).join("neon/t/rock.png");
    for list in ["format = 2\n", "format = \n"] {
        t.write(ENABLED_FILE, list.as_bytes());
        assert!(install(&source, &t.0, true, false).is_err(), "{list}");
        assert_eq!(std::fs::read(&installed).unwrap(), png1(1), "{list}");
        assert_eq!(std::fs::read_dir(t.0.join(MODS_DIR)).unwrap().count(), 1, "{list}");
        assert_eq!(std::fs::read_to_string(t.0.join(ENABLED_FILE)).unwrap(), list);
    }
    t.list(&[("neon", true)]);
    install(&source, &t.0, true, false).unwrap();
    assert_eq!(std::fs::read(&installed).unwrap(), png1(2));
}
