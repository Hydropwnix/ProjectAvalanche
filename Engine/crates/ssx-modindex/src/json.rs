use serde_json::{Map, Value};
use ssx_core::text::{self, Text};

pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    path: String,
    reason: Text,
}

impl Error {
    pub fn at(path: impl Into<String>, reason: impl std::fmt::Display) -> Self {
        Error { path: path.into(), reason: Text::new(reason) }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", text::shown_max(&self.path, text::PATH_CHARS), self.reason)
    }
}

impl std::error::Error for Error {}

pub fn fail<T>(path: &str, reason: impl std::fmt::Display) -> Result<T, Error> {
    Err(Error::at(path, reason))
}

fn quote(s: &str) -> String {
    text::quoted_max(s, text::VALUE_CHARS).to_string()
}

pub fn object<'a>(v: &'a Value, path: &str, keys: &[&str], optional: &[&str]) -> Result<&'a Map<String, Value>, Error> {
    let Value::Object(o) = v else { return fail(path, "expected an object") };
    for k in o.keys() {
        if !keys.contains(&k.as_str()) && !optional.contains(&k.as_str()) {
            return fail(path, format!("unknown key {}", quote(k)));
        }
    }
    for k in keys {
        if !o.contains_key(*k) {
            return fail(path, format!("missing {}", quote(k)));
        }
    }
    Ok(o)
}

pub fn array<'a>(v: &'a Value, path: &str, max: u64) -> Result<&'a Vec<Value>, Error> {
    let Value::Array(a) = v else { return fail(path, "expected an array") };
    if a.len() as u64 > max {
        return fail(path, format!("more than {max} entries"));
    }
    Ok(a)
}

pub fn hidden_in_line(c: char) -> bool {
    let u = u32::from(c);
    u <= 0x1f
        || (0x7f..=0x9f).contains(&u)
        || u == 0x61c
        || (0x200b..=0x200f).contains(&u)
        || (0x2028..=0x202e).contains(&u)
        || (0x2060..=0x2069).contains(&u)
        || u == 0xfeff
}

pub fn hidden_in_text(c: char) -> bool {
    let u = u32::from(c);
    u <= 0x8
        || (0x0b..=0x1f).contains(&u)
        || (0x7f..=0x9f).contains(&u)
        || u == 0x61c
        || (0x200b..=0x200f).contains(&u)
        || (0x2028..=0x202e).contains(&u)
        || (0x2060..=0x2069).contains(&u)
        || u == 0xfeff
}

pub fn line(v: &Value, path: &str, max: usize, min: usize) -> Result<String, Error> {
    let Value::String(s) = v else { return fail(path, "expected a string") };
    if s.chars().any(hidden_in_line) {
        return fail(path, "holds control, bidirectional or zero-width characters");
    }
    if s.len() > max {
        return fail(path, format!("longer than {max} bytes"));
    }
    if min > 0 && s.trim().is_empty() {
        return fail(path, "empty");
    }
    Ok(s.clone())
}

pub fn text(v: &Value, path: &str, max: usize) -> Result<String, Error> {
    let Value::String(s) = v else { return fail(path, "expected a string") };
    if s.chars().any(hidden_in_text) {
        return fail(path, "holds control, bidirectional or zero-width characters");
    }
    if s.len() > max {
        return fail(path, format!("longer than {max} bytes"));
    }
    Ok(s.clone())
}

pub fn int(v: &Value, path: &str, min: u64, max: u64) -> Result<u64, Error> {
    let whole = match v {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite() && f.fract() == 0.0),
        _ => None,
    };
    let Some(f) = whole.filter(|f| *f >= min as f64 && *f <= max as f64) else {
        return fail(path, format!("expected a whole number from {min} to {max}"));
    };
    Ok(f as u64)
}

pub fn one_of<T: Copy>(v: &Value, path: &str, allowed: &[&str], value: impl Fn(&str) -> Option<T>) -> Result<T, Error> {
    match v {
        Value::String(s) => value(s),
        _ => None,
    }
    .ok_or_else(|| Error::at(path, format!("expected one of {}", allowed.join(", "))))
}

pub fn set_of<T: Copy + PartialEq>(
    v: &Value,
    path: &str,
    allowed: &[&str],
    value: impl Fn(&str) -> Option<T>,
    min: usize,
    max: usize,
) -> Result<Vec<T>, Error> {
    let list = array(v, path, max as u64)?;
    let mut out = Vec::with_capacity(list.len());
    for (i, x) in list.iter().enumerate() {
        out.push(one_of(x, &format!("{path}[{i}]"), allowed, &value)?);
    }
    if out.len() < min {
        return fail(path, format!("expected at least {min}"));
    }
    for i in 1..out.len() {
        if out[..i].contains(&out[i]) {
            return fail(path, "an entry twice");
        }
    }
    Ok(out)
}

pub fn hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

pub fn sha(v: &Value, path: &str) -> Result<[u8; 32], Error> {
    let s = line(v, path, 64, 1)?;
    hex32(&s).ok_or_else(|| Error::at(path, "expected 64 hex digits"))
}

fn iso_shape(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 20 && !(b.len() >= 22 && b.len() <= 24) {
        return false;
    }
    let digits = |at: usize, n: usize| at + n <= b.len() && b[at..at + n].iter().all(u8::is_ascii_digit);
    if !(digits(0, 4) && b[4] == b'-' && digits(5, 2) && b[7] == b'-' && digits(8, 2) && b[10] == b'T') {
        return false;
    }
    if !(digits(11, 2) && b[13] == b':' && digits(14, 2) && b[16] == b':' && digits(17, 2)) {
        return false;
    }
    if b.len() == 20 {
        return b[19] == b'Z';
    }
    let n = b.len() - 21;
    b[19] == b'.' && digits(20, n) && b[20 + n] == b'Z'
}

pub fn date(v: &Value, path: &str) -> Result<String, Error> {
    let expected = "expected a UTC date like 2026-12-01T09:40:00Z";
    let Value::String(s) = v else { return fail(path, expected) };
    if !iso_shape(s) {
        return fail(path, expected);
    }
    let n = |at: usize, len: usize| s[at..at + len].parse::<u32>().unwrap_or(0);
    let (month, day, hour, minute, second) = (n(5, 2), n(8, 2), n(11, 2), n(14, 2), n(17, 2));
    let last_of_day =
        hour == 24 && minute == 0 && second == 0 && (s.len() == 20 || s[20..s.len() - 1].trim_matches('0').is_empty());
    let ok = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (hour <= 23 || last_of_day)
        && minute <= 59
        && second <= 59;
    if ok { Ok(s.clone()) } else { fail(path, expected) }
}

fn semver_shape(s: &str) -> bool {
    let mut parts = s.split('.');
    let mut n = 0;
    for part in parts.by_ref() {
        n += 1;
        let digits = !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit());
        if !digits || (part.len() > 1 && part.starts_with('0')) {
            return false;
        }
    }
    n == 3
}

pub fn semver(v: &Value, path: &str) -> Result<String, Error> {
    match v {
        Value::String(s) if semver_shape(s) => Ok(s.clone()),
        _ => fail(path, "expected MAJOR.MINOR.PATCH"),
    }
}

pub fn check_package_name(s: &str) -> Result<(), &'static str> {
    const RESERVED: [&str; 11] =
        ["maps", "gamemodes", "scripts", "libraries", "check", "publish", "page", "v1", "media", "ssx", "ava"];
    if s.is_empty() || s.len() > 64 {
        return Err("not a package name");
    }
    if !s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')) {
        return Err("not a package name");
    }
    let stem = s.split('.').next().unwrap_or(s);
    let device = matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if device || s == "." || s == ".." {
        return Err("not a package name");
    }
    if RESERVED.contains(&s) {
        return Err("a reserved name");
    }
    Ok(())
}

pub fn package_name(v: &Value, path: &str) -> Result<String, Error> {
    let Value::String(s) = v else { return fail(path, "not a package name") };
    match check_package_name(s) {
        Ok(()) => Ok(s.clone()),
        Err("a reserved name") => fail(path, format!("{} is reserved", quote(s))),
        Err(why) => fail(path, why),
    }
}

pub fn https(v: &Value, path: &str, hosts: Option<&[&str]>) -> Result<String, Error> {
    let s = line(v, path, 2_048, 1)?;
    let url = url::Url::parse(&s).map_err(|_| Error::at(path, "not a URL"))?;
    let rest = &s[s.find("://").map_or(0, |i| i + 3)..];
    let authority_has_at = rest.split(['/', '?', '#']).next().is_some_and(|a| a.contains('@'));
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || authority_has_at
    {
        return fail(path, "expected a plain https URL");
    }
    if let Some(hosts) = hosts {
        let host = url.host_str().unwrap_or_default();
        let matches = hosts.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
        if !matches {
            return fail(path, format!("expected a link to {}", hosts.join(" or ")));
        }
    }
    Ok(url.as_str().to_string())
}
