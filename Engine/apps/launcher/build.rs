use std::io::Write as _;

include!("../../assets/branding/exe_icon.rs");

fn main() -> std::io::Result<()> {
    // the launcher's icon: the blue ice triangle (the game's own program has the red one)
    embed_exe_icon(std::path::Path::new("../../assets/branding/launcher-icon.ico"))?;
    let mut out = std::io::stdout();
    let _ = writeln!(out, "cargo::rustc-check-cfg=cfg(ssx_mods_test_registry)");
    let _ = writeln!(out, "cargo::rerun-if-env-changed=CARGO_FEATURE_MODS_TEST_REGISTRY");
    if std::env::var_os("CARGO_FEATURE_MODS_TEST_REGISTRY").is_some() {
        let _ = writeln!(out, "cargo::rustc-cfg=ssx_mods_test_registry");
    }
    Ok(())
}
