use std::io::Write as _;

fn main() {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "cargo::rustc-check-cfg=cfg(ssx_update_test_server)");
    let _ = writeln!(out, "cargo::rerun-if-env-changed=CARGO_FEATURE_UPDATE_TEST_SERVER");
    if std::env::var_os("CARGO_FEATURE_UPDATE_TEST_SERVER").is_some() {
        let _ = writeln!(out, "cargo::rustc-cfg=ssx_update_test_server");
    }
}
