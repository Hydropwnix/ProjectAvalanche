use std::io::Write as _;

fn main() {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "cargo::rustc-check-cfg=cfg(ssx_mods_test_registry)");
    let _ = writeln!(out, "cargo::rerun-if-env-changed=CARGO_FEATURE_MODS_TEST_REGISTRY");
    if std::env::var_os("CARGO_FEATURE_MODS_TEST_REGISTRY").is_some() {
        let _ = writeln!(out, "cargo::rustc-cfg=ssx_mods_test_registry");
    }
}
