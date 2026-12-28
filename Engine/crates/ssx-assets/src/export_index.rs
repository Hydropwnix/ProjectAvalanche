//! The export index `<app dir>/exports.tsv`: every file `ssx-assets content export` wrote, by its BLAKE3, so that
//! `mod check` and `mod pack` refuse it. Port feature, not in the original (`Docs/architecture/content.md` §10,
//! `modding.md` §12 / §13). Here, below the mod tools, since pull request #184 moved the exports into `ssx-modtool`:
//! the app folder's copy-in names the file, and `ssx-audio`'s sound and music exports record their rows too.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ssx_content::ContentHash;

/// The export index in the app folder.
pub const EXPORTS_FILE: &str = "exports.tsv";
const HEADER: &str = "blake3\tsize\tid\tfile\n";

/// One exported file: its hash and size, the id, where it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportRow {
    pub hash: ContentHash,
    pub size: u64,
    pub id: String,
    pub file: String,
}

/// Parses `exports.tsv` strictly: the header, then rows of a 64-digit hash, a plain decimal size, an id, a file path
/// without tabs or line breaks.
pub fn parse_exports(text: &str) -> Result<Vec<ExportRow>, String> {
    let mut lines = text.split('\n');
    if lines.next() != Some(HEADER.trim_end()) {
        return Err(format!("{EXPORTS_FILE}: not an export index (header {:?})", HEADER.trim_end()));
    }
    let mut rows = Vec::new();
    for (n, line) in lines.enumerate() {
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("{EXPORTS_FILE}:{}: {what}", n + 2);
        let f: Vec<&str> = line.split('\t').collect();
        let [hash, size, id, file] = f[..] else { return Err(bad("not four columns")) };
        let size_ok =
            !size.is_empty() && size.bytes().all(|b| b.is_ascii_digit()) && (size == "0" || !size.starts_with('0'));
        if !size_ok {
            return Err(bad("a size that is not a plain number"));
        }
        let hash = hash.parse().map_err(|e| bad(&format!("{e}")))?;
        let size = size.parse().map_err(|_| bad("a size out of range"))?;
        rows.push(ExportRow { hash, size, id: id.to_string(), file: file.to_string() });
    }
    Ok(rows)
}

/// Bytes of `exports.tsv` at most (read whole to add rows).
// PORT(choice): 256 MiB, about 1.3 million exported files at 200 bytes a row (an export command records 1 to a few
// hundred); a larger file is refused with its path, never trimmed; tuning: the export counts of mod authors; the
// original has no mod tools.
const MAX_EXPORTS_BYTES: u64 = 256 << 20;

/// Adds `rows` to `<app dir>/exports.tsv` (made with its header when missing): the index read, checked and replaced
/// whole with the rows after it (`ssx_files::update`, one writer at a time), so a crash leaves it before or after them.
pub fn record_exports(app_dir: &Path, rows: &[ExportRow]) -> Result<PathBuf> {
    ssx_files::create_dir_all(app_dir).with_context(|| format!("creating {}", app_dir.display()))?;
    let path = app_dir.join(EXPORTS_FILE);
    let mut text = String::new();
    for r in rows {
        if r.file.contains(['\t', '\n', '\r']) || r.id.contains(['\t', '\n', '\r']) {
            bail!("{:?}: a tab or line break in the path", r.file);
        }
        text += &format!("{}\t{}\t{}\t{}\n", r.hash, r.size, r.id, r.file);
    }
    ssx_files::update(&path, &ssx_files::Options::new(), MAX_EXPORTS_BYTES, |old| -> Result<Vec<u8>> {
        let mut index = match old {
            Some(bytes) => {
                String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{}: not UTF-8 text", path.display()))?
            }
            None => HEADER.to_string(),
        };
        parse_exports(&index).map_err(|e| anyhow::anyhow!("{e} ({})", path.display()))?;
        index += &text;
        Ok(index.into_bytes())
    })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ssx-export-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn the_export_index_records_and_parses() {
        let app = temp("index");
        let row = |n: u8| ExportRow {
            hash: ContentHash::of(&[n]),
            size: n as u64,
            id: "ssx:texture/a".into(),
            file: format!("/x/{n}.png"),
        };
        record_exports(&app, &[row(1)]).unwrap();
        record_exports(&app, &[row(2), row(3)]).unwrap();
        let rows = parse_exports(&std::fs::read_to_string(app.join(EXPORTS_FILE)).unwrap()).unwrap();
        assert_eq!(rows, [row(1), row(2), row(3)]);
        let bad = format!("{HEADER}{}\t01\tx\ty\n", ContentHash::of(b"a"));
        assert!(parse_exports(&bad).unwrap_err().contains(":2:"));
        assert!(parse_exports("nope\n").is_err());
        let tab = ExportRow { file: "a\tb".into(), ..row(4) };
        assert!(record_exports(&app, &[tab]).is_err());
        let _ = std::fs::remove_dir_all(&app);
    }
}
