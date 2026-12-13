use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ssx_bevy::hooks::sets::CRATE;

pub fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

pub fn files_with(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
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

pub fn below_src(path: &Path) -> String {
    path.strip_prefix(src_dir()).expect("below src").to_string_lossy().replace('\\', "/")
}

pub fn shader_files_on_disk() -> BTreeMap<String, PathBuf> {
    let mut files = Vec::new();
    files_with(&src_dir(), &["wesl", "wgsl"], &mut files);
    files.into_iter().map(|f| (format!("{CRATE}/{}", below_src(&f)), f)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Registration {
    Embedded,
    Library,
    Included,
}

pub fn shader_files_registered() -> BTreeMap<String, Registration> {
    let mut sources = Vec::new();
    files_with(&src_dir(), &["rs"], &mut sources);
    let mut out = BTreeMap::new();
    for file in sources {
        let source = std::fs::read_to_string(&file).expect("rust source");
        let lines: Vec<&str> = source.lines().collect();
        let end = lines
            .windows(2)
            .position(|w| w[0].trim() == "#[cfg(test)]" && w[1].trim_start().starts_with("mod tests"))
            .unwrap_or(lines.len());
        let text: String = lines[..end]
            .iter()
            .map(|l| if l.trim_start().starts_with("//") { "" } else { l })
            .collect::<Vec<_>>()
            .join("\n");
        let dir = below_src(file.parent().expect("parent"));
        for (mac, how) in [
            ("embedded_asset!(", Registration::Embedded),
            ("load_shader_library!(", Registration::Library),
            ("include_str!(", Registration::Included),
        ] {
            for (at, _) in text.match_indices(mac) {
                if text[..at].ends_with('"') {
                    continue;
                }
                let args = &text[at + mac.len()..];
                let Some(open) = args.find('"') else { continue };
                let Some(len) = args[open + 1..].find('"') else { continue };
                let name = &args[open + 1..open + 1 + len];
                if how == Registration::Included && !(name.ends_with(".wgsl") || name.ends_with(".wesl")) {
                    continue;
                }
                let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
                for part in name.split('/') {
                    match part {
                        ".." => drop(parts.pop()),
                        "." => {}
                        _ => parts.push(part),
                    }
                }
                let path = format!("{CRATE}/{}", parts.join("/"));
                if let Some(other) = out.insert(path.clone(), how) {
                    assert_eq!(other, how, "{path}: registered both ways");
                }
            }
        }
    }
    out
}
