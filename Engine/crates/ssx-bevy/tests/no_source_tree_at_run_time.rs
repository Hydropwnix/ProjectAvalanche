//! The programs never read the tree they were built from: no run-time code of the workspace names cargo's
//! manifest-folder variable (`env!`, `option_env!`, `std::env::var`), which points into the build's source. The game
//! and the mod tools the release ships run where no source is (round modfix2: `ssx-shader-check` read its crate's `src`
//! at run time and stopped with a panic on every machine but the build's). Run-time code: every `.rs` file below a
//! crate's, an app's or a tool's `src` (`Engine/tools/<program>`: the library crates' programs), but test files
//! (`tests.rs`, `*_tests.rs`, a `tests` folder); a test module inside a run-time file is named in [`TEST_MODULES`] and
//! its every mention must come after the file's `#[cfg(test)]`.

use std::path::{Path, PathBuf};

/// The variable, as code names it.
const VAR: &str = "CARGO_MANIFEST_DIR";

/// Run-time files whose test module (after `#[cfg(test)]`) names the variable: the file below `Engine/`, the mentions.
const TEST_MODULES: &[(&str, usize)] = &[
    // the port's views against `Engine/assets/fe/views`
    ("crates/ssx-modtool/src/m6.rs", 1),
    // the third-party list against `Cargo.lock` and the notices
    ("crates/ssx-ui/src/game/fe/ava/credits.rs", 2),
    // the compiled member list against `Game-Data/Manifests/server-files.tsv`
    ("apps/avalanche-server/src/data/manifest.rs", 1),
];

fn engine() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.rs` file below `dir`, as paths below `root`, but test files.
fn run_time_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).expect("a source folder").map(|e| e.expect("a folder entry").path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).expect("a UTF-8 name").to_string();
        if path.is_dir() {
            if name != "tests" {
                run_time_files(root, &path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            let rel = path.strip_prefix(root).expect("below the root").to_string_lossy().replace('\\', "/");
            out.push(rel);
        }
    }
}

#[test]
fn no_run_time_code_reads_the_source_tree() {
    let root = engine();
    let mut files = Vec::new();
    for group in ["crates", "apps", "tools"] {
        let mut members: Vec<PathBuf> = std::fs::read_dir(root.join(group))
            .expect("the workspace's members")
            .map(|e| e.expect("a member").path().join("src"))
            .filter(|src| src.is_dir())
            .collect();
        members.sort();
        for src in members {
            run_time_files(&root, &src, &mut files);
        }
    }
    assert!(files.len() > 1000, "{} run-time files: the walk missed the workspace", files.len());
    assert!(files.iter().any(|f| f == "tools/ssx-shader-check/src/main.rs"));
    let mut found = Vec::new();
    let mut test_modules: Vec<(String, usize)> = Vec::new();
    for rel in &files {
        let text = std::fs::read_to_string(root.join(rel)).expect("a source file");
        let mentions: Vec<usize> = text.lines().enumerate().filter(|(_, l)| l.contains(VAR)).map(|(n, _)| n).collect();
        if mentions.is_empty() {
            continue;
        }
        let tests_from = text.lines().position(|l| l.trim() == "#[cfg(test)]");
        let in_tests =
            TEST_MODULES.iter().any(|(f, _)| f == rel) && tests_from.is_some_and(|t| mentions.iter().all(|&m| m > t));
        if in_tests {
            test_modules.push((rel.clone(), mentions.len()));
        } else {
            found.extend(mentions.iter().map(|m| format!("{rel}:{}", m + 1)));
        }
    }
    assert!(found.is_empty(), "run-time code names {VAR}: {found:?}");
    let listed: Vec<(String, usize)> = TEST_MODULES.iter().map(|(f, n)| (f.to_string(), *n)).collect();
    assert_eq!(test_modules, listed, "the test modules that name {VAR}");
}
