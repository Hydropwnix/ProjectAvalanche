//! The layers' shader files as their source trees hold them, for the tests (they run where the source is; the game and
//! `ssx-shader-check` never read it, `tests/no_source_tree_at_run_time.rs`): every `.wesl` / `.wgsl` file below the
//! `src` folders of the layers that have shaders ([`LAYERS`]) and how the code registers each (`ssx_bevy_render`'s
//! `embed_asset` and `load_shader_library`, `include_str!`), read from the `.rs` files. A file is known by the path the
//! game holds it at: an embedded file's is the one its registration names (`ssx_bevy/…`, the paths of the one crate
//! the layers came out of, pull request #185), an included file's is its folder in that crate (the layer's folder
//! there, [`LAYERS`], and its path below the layer's `src`). Moved here from `render/hooks/headless.rs` (round
//! modfix2).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ssx_bevy_render::hooks::sets::CRATE;

/// The layers with shader files, and the folder each one's `src` was in the one crate's `src` (`ssx-bevy`'s before
/// pull request #185): its included files' paths.
const LAYERS: [(&str, &str); 3] = [("ssx-bevy-render", "render/"), ("ssx-bevy-ui", "ui/"), ("ssx-bevy-world", "")];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn files_with(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).expect("source dir").map(|e| e.expect("dir entry").path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_with(&path, exts, out);
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e)) {
            out.push(path);
        }
    }
}

/// `path` with its `.` and `..` parts resolved (a registration names its file relative to the source file).
fn resolved(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => drop(out.pop()),
            other => out.push(other),
        }
    }
    out
}

/// How the layers' code hands a shader to Bevy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Registration {
    /// `embed_asset(app, "ssx_bevy/…", include_bytes!("x"))`: loaded by the asset server from `embedded://ssx_bevy/…`
    /// when the code asks for it (an entry module, by its pipelines' creation).
    Embedded,
    /// `load_shader_library(app, "ssx_bevy/…", include_bytes!("x"))`: the same path, loaded at the plugin's build and
    /// kept — a module other modules import (Bevy's `ShaderLoader` loads no `package::` import).
    Library,
    /// `Shader::from_wgsl(include_str!("x"), …)` added to `Assets<Shader>` (the UI's, the globe's, the fade's).
    Included,
}

/// The text of a call's arguments: from the `(` at `open` to its matching `)` (string literals skipped).
fn call_args(text: &str, open: usize) -> &str {
    let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
    for (i, c) in text[open..].char_indices() {
        match c {
            _ if in_str && escaped => escaped = false,
            '\\' if in_str => escaped = true,
            '"' => in_str = !in_str,
            '(' if !in_str => depth += 1,
            ')' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    return &text[open + 1..open + i];
                }
            }
            _ => {}
        }
    }
    panic!("a call without its closing parenthesis: {}", &text[open..text.len().min(open + 80)]);
}

/// The first string literal of `text`.
fn first_literal(text: &str) -> Option<&str> {
    let open = text.find('"')?;
    let len = text[open + 1..].find('"')?;
    Some(&text[open + 1..open + 1 + len])
}

/// Every registration of the layers' code: its path in the game (`ssx_bevy/…`), how, and the file it registers.
fn registrations() -> Vec<(String, Registration, PathBuf)> {
    let mut out = Vec::new();
    for (layer, folder) in LAYERS {
        let src = crates_dir().join(layer).join("src");
        let mut sources = Vec::new();
        files_with(&src, &["rs"], &mut sources);
        for file in sources {
            let source = std::fs::read_to_string(&file).expect("rust source");
            let lines: Vec<&str> = source.lines().collect();
            // a file's test module (`#[cfg(test)]` over `mod tests`) registers nothing: its `include_str!` of a shader
            // reads the file's text for an assertion (the hook guard's bounds)
            let end = lines
                .windows(2)
                .position(|w| w[0].trim() == "#[cfg(test)]" && w[1].trim_start().starts_with("mod tests"))
                .unwrap_or(lines.len());
            // comment lines name the registrations without calling them
            let text: String = lines[..end]
                .iter()
                .map(|l| if l.trim_start().starts_with("//") { "" } else { l })
                .collect::<Vec<_>>()
                .join("\n");
            let dir = file.parent().expect("parent");
            // Bevy's macros embed a file at its own crate's path (`ssx_bevy_render/…`), not at the game's
            for mac in ["embedded_asset!(", "load_shader_library!("] {
                assert!(!text.contains(mac), "{}: `{mac}`: the layers register at `{CRATE}/…`", file.display());
            }
            for (call, how) in
                [("embed_asset(", Registration::Embedded), ("load_shader_library(", Registration::Library)]
            {
                for (at, _) in text.match_indices(call) {
                    // a name inside a string literal, the function's definition, a longer name: no call
                    let before = &text[..at];
                    if before.ends_with('"') || before.ends_with("fn ") || before.ends_with('_') {
                        continue;
                    }
                    let args = call_args(&text, at + call.len() - 1);
                    let Some(bytes) = args.find("include_bytes!(") else {
                        // the one call without a file: `load_shader_library` handing its file to `embed_asset`
                        let helper = file.ends_with("ssx-bevy-render/src/lib.rs") && args == "app, asset_path, bytes";
                        assert!(helper, "{}: `{call}{args})` names no file", file.display());
                        continue;
                    };
                    let path = first_literal(args).expect("the registration's path");
                    let name = first_literal(&args[bytes..]).expect("the registered file's name");
                    assert!(path.starts_with(&format!("{CRATE}/")), "{}: `{path}`", file.display());
                    out.push((path.to_string(), how, resolved(&dir.join(name))));
                }
            }
            for (at, _) in text.match_indices("include_str!(") {
                let Some(name) = first_literal(&text[at..]) else { continue };
                if text[..at].ends_with('"') || !(name.ends_with(".wgsl") || name.ends_with(".wesl")) {
                    continue;
                }
                let disk = resolved(&dir.join(name));
                let below = disk.strip_prefix(resolved(&src)).expect("below the layer's src");
                let path = format!("{CRATE}/{folder}{}", below.to_string_lossy().replace('\\', "/"));
                out.push((path, Registration::Included, disk));
            }
        }
    }
    out
}

/// The shader files the layers' code registers, by their path in the game; a file registered both ways fails.
pub fn shader_files_registered() -> BTreeMap<String, Registration> {
    let mut out = BTreeMap::new();
    for (path, how, _) in registrations() {
        if let Some(other) = out.insert(path.clone(), how) {
            assert_eq!(other, how, "{path}: registered both ways");
        }
    }
    out
}

/// Every shader file below the layers' `src` folders, by its path in the game: the path its registration gives it; a
/// file no code registers by `unregistered: <its path below the crates>` (no path of the game has that form).
pub fn shader_files_on_disk() -> BTreeMap<String, PathBuf> {
    let mut by_file: BTreeMap<PathBuf, String> = BTreeMap::new();
    for (path, _, file) in registrations() {
        if let Some(other) = by_file.insert(file.clone(), path.clone()) {
            assert_eq!(other, path, "{}: registered at two paths", file.display());
        }
    }
    let crates = resolved(&crates_dir());
    let mut out = BTreeMap::new();
    for (layer, _) in LAYERS {
        let mut files = Vec::new();
        files_with(&crates_dir().join(layer).join("src"), &["wesl", "wgsl"], &mut files);
        for file in files.into_iter().map(|f| resolved(&f)) {
            let path = match by_file.get(&file) {
                Some(path) => path.clone(),
                None => format!("unregistered: {}", file.strip_prefix(&crates).unwrap_or(&file).display()),
            };
            out.insert(path, file);
        }
    }
    out
}
