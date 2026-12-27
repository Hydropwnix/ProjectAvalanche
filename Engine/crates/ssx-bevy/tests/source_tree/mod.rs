use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ssx_bevy::hooks::sets::CRATE;

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace crates folder").to_path_buf()
}

pub fn src_dir() -> PathBuf {
    crates_dir().join("ssx-bevy/src")
}

fn src_dirs() -> Vec<PathBuf> {
    vec![
        src_dir(),
        crates_dir().join("ssx-bevy-render/src"),
        crates_dir().join("ssx-bevy-ui/src"),
        crates_dir().join("ssx-bevy-world/src"),
    ]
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

fn logical(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if let Some((_, rel)) = text.split_once("/ssx-bevy-render/src/") {
        let mapped = match rel {
            "materials/character.wesl" => "rider/character.wesl".to_string(),
            "materials/character_normal.wesl" => "rider/character_normal.wesl".to_string(),
            "materials/character_gbuffer.wesl" => "rider/character_gbuffer.wesl".to_string(),
            "materials/ghost.wesl" => "rider/ghost/ghost.wesl".to_string(),
            "materials/heli.wesl" => "ride/heli_translucent.wesl".to_string(),
            "materials/snowball.wesl" => "ride/snowball.wesl".to_string(),
            "materials/shadow_query.wesl" => "particles/shadow_query.wesl".to_string(),
            other => format!("render/{other}"),
        };
        return format!("{CRATE}/{mapped}");
    }
    if let Some((_, rel)) = text.split_once("/ssx-bevy/src/") {
        return format!("{CRATE}/{rel}");
    }
    if let Some((_, rel)) = text.split_once("/ssx-bevy-ui/src/") {
        return format!("{CRATE}/ui/{rel}");
    }
    if let Some((_, rel)) = text.split_once("/ssx-bevy-world/src/") {
        return format!("{CRATE}/{rel}");
    }
    panic!("not below a shader crate's src: {text}");
}

fn resolve_rel(source: &Path, name: &str) -> PathBuf {
    let mut path = source.parent().expect("source parent").to_path_buf();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            other => path.push(other),
        }
    }
    path
}

pub fn shader_files_on_disk() -> BTreeMap<String, PathBuf> {
    let mut files = Vec::new();
    for dir in src_dirs() {
        files_with(&dir, &["wesl", "wgsl"], &mut files);
    }
    files.into_iter().map(|f| (logical(&f), f)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Registration {
    Embedded,
    Library,
    Included,
}

fn literal_after(text: &str, at: usize) -> Option<&str> {
    let tail = &text[at..];
    let open = tail.find('"')?;
    let close = tail[open + 1..].find('"')?;
    Some(&tail[open + 1..open + 1 + close])
}

pub fn shader_files_registered() -> BTreeMap<String, Registration> {
    let mut out = BTreeMap::new();
    for dir in src_dirs() {
        let mut sources = Vec::new();
        files_with(&dir, &["rs"], &mut sources);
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
            let mut add = |path: String, how: Registration| {
                if let Some(other) = out.insert(path.clone(), how) {
                    assert_eq!(other, how, "{path}: registered both ways");
                }
            };
            for (macro_name, how) in [
                ("embedded_asset!(", Registration::Embedded),
                ("load_shader_library!(", Registration::Library),
                ("include_str!(", Registration::Included),
            ] {
                for (at, _) in text.match_indices(macro_name) {
                    let start = at + macro_name.len();
                    if text[..at].ends_with('"') {
                        continue;
                    }
                    let Some(name) = literal_after(&text, start) else { continue };
                    if how == Registration::Included && !(name.ends_with(".wgsl") || name.ends_with(".wesl")) {
                        continue;
                    }
                    let key = logical(&resolve_rel(&file, name));
                    add(key, how);
                }
            }
            for (helper, how) in
                [("embed_asset(", Registration::Embedded), ("load_shader_library(", Registration::Library)]
            {
                for (at, _) in text.match_indices(helper) {
                    let start = at + helper.len();
                    let chunk = &text[start..text.len().min(start + 400)];
                    let Some(name) = literal_after(chunk, 0) else { continue };
                    if !name.starts_with(&format!("{CRATE}/")) {
                        continue;
                    }
                    add(name.to_string(), how);
                }
            }
        }
    }
    out
}
