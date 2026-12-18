use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use ssx_update::disk::Files;

pub const FILE: &str = "installed-at.json";
const FORMAT: u64 = 1;
const MAX_NOTE: u64 = 64 << 10;

pub fn read(player_folder: &Path) -> Option<PathBuf> {
    let bytes = ssx_update::disk::bytes(&player_folder.join(FILE), MAX_NOTE).ok()??;
    let note: Value = serde_json::from_slice(&bytes).ok()?;
    let one = note.get("format").and_then(Value::as_u64) == Some(FORMAT);
    let folder = PathBuf::from(note.get("folder").filter(|_| one)?.as_str()?);
    folder.is_absolute().then_some(folder)
}

pub fn write(player_folder: &Path, folder: &Path, files: &dyn Files) -> io::Result<()> {
    let Some(text) = folder.to_str() else { return Ok(()) };
    if read(player_folder).as_deref() == Some(folder) {
        return Ok(());
    }
    let mut bytes = serde_json::to_vec_pretty(&json!({ "format": FORMAT, "folder": text }))?;
    bytes.push(b'\n');
    files.write(&player_folder.join(FILE), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::tests::Scratch;
    use ssx_update::disk::Real;

    #[test]
    fn a_note_is_read_again_and_anything_else_is_none() {
        let s = Scratch::new("note");
        assert_eq!(read(s.path()), None);
        let folder = s.path().join("Spiele \u{dc}bung \u{96ea}");
        write(s.path(), &folder, &Real).unwrap();
        assert_eq!(read(s.path()), Some(folder.clone()));
        let written = std::fs::metadata(s.path().join(FILE)).unwrap().modified().unwrap();
        write(s.path(), &folder, &Real).unwrap();
        assert_eq!(std::fs::metadata(s.path().join(FILE)).unwrap().modified().unwrap(), written, "not written twice");
        for bad in [
            &b""[..],
            b"\xff",
            b"[]",
            b"{}",
            b"{\"format\":2,\"folder\":\"/a\"}",
            b"{\"format\":1,\"folder\":\"a\"}",
            b"{\"format\":1,\"folder\":7}",
        ] {
            s.file(FILE, bad);
            assert_eq!(read(s.path()), None, "{bad:?}");
        }
    }
}
