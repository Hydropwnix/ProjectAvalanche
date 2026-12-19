use std::io::Read;
use std::path::Path;

const MAX_LOOKED_AT: u64 = 16 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Newer {
    pub found: i64,
    pub reads: i64,
}

impl std::fmt::Display for Newer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Newer { found, reads } = self;
        write!(
            f,
            "a newer version of Project Avalanche wrote it (format {found}; this version reads format {reads}): it is \
             left as it is"
        )
    }
}

impl std::error::Error for Newer {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Toml,
    Json,
    Binary([u8; 8]),
}

impl Syntax {
    pub fn number(self, bytes: &[u8]) -> Option<i64> {
        match self {
            Syntax::Toml => {
                let table: toml::Table = std::str::from_utf8(bytes).ok()?.parse().ok()?;
                table.get("format")?.as_integer()
            }
            Syntax::Json => {
                let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
                let format = value.as_object()?.get("format")?;
                format.as_i64().or_else(|| format.as_u64().map(|_| i64::MAX))
            }
            Syntax::Binary(magic) => {
                let number = bytes.strip_prefix(&magic)?.first_chunk::<4>()?;
                Some(i64::from(u32::from_le_bytes(*number)))
            }
        }
    }

    pub fn check(self, bytes: &[u8], reads: i64) -> Result<(), Newer> {
        match self.number(bytes) {
            Some(found) if found > reads => Err(Newer { found, reads }),
            _ => Ok(()),
        }
    }

    pub fn check_file(self, path: &Path, reads: i64) -> Result<(), Newer> {
        match self.number_in(path) {
            Some(found) if found > reads => Err(Newer { found, reads }),
            _ => Ok(()),
        }
    }

    pub fn number_in(self, path: &Path) -> Option<i64> {
        let file = crate::open_plain(path).ok()??;
        let at_most = match self {
            Syntax::Toml | Syntax::Json => MAX_LOOKED_AT,
            Syntax::Binary(magic) => magic.len() as u64 + 4,
        };
        let mut bytes = Vec::new();
        file.take(at_most).read_to_end(&mut bytes).ok()?;
        self.number(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_found_whatever_else_the_file_holds() {
        let newer = Err(Newer { found: 2, reads: 1 });
        for text in ["format = 2\n", "other = [1, 2]\nformat = 2\n[table]\nformat = 1\n"] {
            assert_eq!(Syntax::Toml.check(text.as_bytes(), 1), newer, "{text}");
        }
        for text in [r#"{"format": 2}"#, r#"{"a": {"format": 1}, "format": 2, "b": [null]}"#] {
            assert_eq!(Syntax::Json.check(text.as_bytes(), 1), newer, "{text}");
        }
        let magic = *b"SSXTEST\0";
        let binary = [&magic[..], &2u32.to_le_bytes(), b"what follows"].concat();
        assert_eq!(Syntax::Binary(magic).check(&binary, 1), newer);
        assert_eq!(Syntax::Json.number(br#"{"format": 18446744073709551615}"#), Some(i64::MAX));
    }

    #[test]
    fn a_number_this_version_reads_or_none_is_not_newer() {
        for text in ["", "format = 1", "format = 0", "format = -2", "format = \"2\"", "[format]\na = 2", "format = 2 2"]
        {
            assert_eq!(Syntax::Toml.check(text.as_bytes(), 1), Ok(()), "{text}");
        }
        for text in ["", "{}", "[2]", r#"{"format": 1}"#, r#"{"format": "2"}"#, r#"{"format": 2.5}"#, r#"{"format": 2"#]
        {
            assert_eq!(Syntax::Json.check(text.as_bytes(), 1), Ok(()), "{text}");
        }
        let magic = *b"SSXTEST\0";
        for bytes in [&b""[..], b"SSXTEST\0", b"SSXTEST\0\x02\0\0", b"SSXOTHER\x02\0\0\0"] {
            assert_eq!(Syntax::Binary(magic).check(bytes, 1), Ok(()), "{bytes:?}");
        }
        assert_eq!(Syntax::Toml.check_file(Path::new("/nonexistent/x.toml"), 1), Ok(()));
    }

    #[test]
    fn the_words_name_both_numbers() {
        let text = Newer { found: 3, reads: 1 }.to_string();
        assert!(
            text.contains("format 3") && text.contains("reads format 1") && text.contains("newer version"),
            "{text}"
        );
    }
}
