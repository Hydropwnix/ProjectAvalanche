use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ssx_content::ContentHash;

pub const EXPORTS_FILE: &str = "exports.tsv";
pub const HEADER: &str = "blake3\tsize\tid\tfile\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportRow {
    pub hash: ContentHash,
    pub size: u64,
    pub id: String,
    pub file: String,
}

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

// PORT(choice): 256 MiB, about 1.3 million exported files at 200 bytes a row (an export command records 1 to a few
// hundred); a larger file is refused with its path, never trimmed; tuning: the export counts of mod authors; the
// original has no mod tools.
const MAX_EXPORTS_BYTES: u64 = 256 << 20;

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
