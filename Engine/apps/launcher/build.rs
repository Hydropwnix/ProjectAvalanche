use std::io::Write as _;

fn main() {
    let mut out = std::io::stdout();
    for (feature, cfg) in
        [("MODS_TEST_REGISTRY", "ssx_mods_test_registry"), ("UPDATE_TEST_SERVER", "ssx_update_test_server")]
    {
        let _ = writeln!(out, "cargo::rustc-check-cfg=cfg({cfg})");
        let _ = writeln!(out, "cargo::rerun-if-env-changed=CARGO_FEATURE_{feature}");
        if std::env::var_os(format!("CARGO_FEATURE_{feature}")).is_some() {
            let _ = writeln!(out, "cargo::rustc-cfg={cfg}");
        }
    }
    ssx_winres::version_data(&[ssx_winres::Program {
        bin: "project-avalanche",
        file: "Project Avalanche.exe",
        description: "Project Avalanche launcher",
        // PORT(choice): the launcher's icon is the project's own (`assets/branding/launcher_icon.ico`, the crystal of
        // the maintainer's logo of 2026-12-20, 9 sizes from 16 to 256 pixels, made by `launcher_icon.py`); the console
        // showed the game's tile on its dashboard.
        icon: Some("../../assets/branding/launcher_icon.ico"),
    }]);
}
