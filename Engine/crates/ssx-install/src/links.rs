use std::path::Path;

use serde_json::Value;

pub const MEMBER: &str = "game_links";
const FILE: &str = "settings.json";
const MAX_FILE: u64 = 1 << 20;

pub fn wanted(player_folder: &Path) -> bool {
    match ssx_update::disk::bytes(&player_folder.join(FILE), MAX_FILE) {
        Ok(None) => true,
        Ok(Some(bytes)) => match serde_json::from_slice(&bytes) {
            Ok(Value::Object(settings)) => matches!(settings.get(MEMBER), None | Some(Value::Null | Value::Bool(true))),
            _ => false,
        },
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::tests::Scratch;

    #[test]
    fn on_until_the_player_says_no() {
        let s = Scratch::new("links");
        assert!(wanted(s.path()) && wanted(&s.path().join("not there")), "a new install");
        for on in ["{}", r#"{"vsync": false}"#, r#"{"game_links": true}"#, r#"{"game_links": null}"#] {
            s.file(FILE, on.as_bytes());
            assert!(wanted(s.path()), "{on}");
        }
        for off in [r#"{"game_links": false}"#, r#"{"game_links": "yes"}"#, r#"{"game_links": tr"#, "[]", ""] {
            s.file(FILE, off.as_bytes());
            assert!(!wanted(s.path()), "{off}");
        }
    }
}
