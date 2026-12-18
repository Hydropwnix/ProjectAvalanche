use super::*;

#[test]
fn the_app_id_is_setups() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/installer/project-avalanche.iss");
    let text = std::fs::read_to_string(script).unwrap();
    let line = text.lines().find(|line| line.starts_with("AppId=")).unwrap();
    assert_eq!(line.strip_prefix("AppId={").unwrap(), APP_ID);
    assert_eq!(
        key(),
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{BC088E2C-8A58-44C6-8DE1-2B556609C9E0}_is1"
    );
}

#[test]
fn a_folder_is_compared_as_windows_does() {
    let root = Path::new(if cfg!(windows) { r"C:\Spiele\Übung 雪" } else { "/spiele/Übung 雪" });
    let listed = |text: &str| same_folder(text, root);
    let shown = root.to_str().unwrap();
    assert!(listed(shown) && listed(&format!("{shown}\\")) && listed(&shown.to_uppercase()));
    assert!(!listed(&format!("{shown} 2")) && !listed(""));
}

#[test]
fn the_program_is_the_launcher_app_and_the_uninstaller() {
    let s = crate::place::tests::Scratch::new("listed");
    let files = [
        (LAUNCHER, 1000),
        ("app/a.exe", 2000),
        ("app/fonts/f.ttf", 30),
        ("unins000.exe", 400),
        ("unins000.dat", 5),
        ("GameData/big/a", 9),
        ("update/kept/1/a", 7),
        ("notes.txt", 3),
        ("Other/save.dat", 100_000),
    ];
    for (path, bytes) in files {
        std::fs::create_dir_all(s.path().join(path).parent().unwrap()).unwrap();
        std::fs::write(s.path().join(path), vec![0u8; bytes]).unwrap();
    }
    crate::place::tests::link(&s.path().join("Other"), &s.path().join("app/out"));
    assert_eq!(program_bytes(s.path()), 3435);
}

#[cfg(windows)]
#[test]
fn only_this_folders_entry_changes() {
    let key = format!(r"Software\ProjectAvalancheTest\listed-{}", std::process::id());
    let reg = |words: &[&str]| std::process::Command::new("reg").args(words).output().unwrap();
    let root = std::env::temp_dir();
    assert!(!bring_up_to_date(&key, &root, "0.5.0", 5000).unwrap(), "no entry: none made");
    assert!(!reg(&["query", &format!(r"HKCU\{key}")]).status.success(), "and none made");
    let shown = format!("{}\\", root.display());
    reg(&["add", &format!(r"HKCU\{key}"), "/v", "InstallLocation", "/d", &shown, "/f"]);
    assert!(bring_up_to_date(&key, &root, "0.5.0-dev+217", 5000).unwrap());
    let said = String::from_utf8_lossy(&reg(&["query", &format!(r"HKCU\{key}")]).stdout).into_owned();
    assert!(said.contains("0.5.0-dev+217") && said.contains("0x5"), "{said}");
    assert!(!bring_up_to_date(&key, &root.join("other"), "9.9.9", 1).unwrap());
    reg(&["delete", r"HKCU\Software\ProjectAvalancheTest", "/f"]);
}
