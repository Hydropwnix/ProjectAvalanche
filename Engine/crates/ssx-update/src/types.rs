use std::fmt;

use sha2::{Digest as _, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(pub i64);

impl Time {
    pub const DAY: i64 = 86_400;

    pub fn now() -> Self {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        Self(i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        if b.len() != 20 {
            return None;
        }
        let shape = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':'), (19, b'Z')];
        if shape.iter().any(|&(at, c)| b[at] != c) {
            return None;
        }
        let number = |from: usize, to: usize| {
            b[from..to].iter().try_fold(0i64, |n, c| c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0')))
        };
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
        if !(1..=12).contains(&month)
            || day < 1
            || day > days_in(year, month)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        Some(Self(days_before(year, month, day) * Self::DAY + hour * 3600 + minute * 60 + second))
    }

    pub fn plus_days(self, days: i64) -> Self {
        Self(self.0.saturating_add(days.saturating_mul(Self::DAY)))
    }

    pub fn day(self) -> String {
        self.to_string().chars().take_while(|c| *c != 'T').collect()
    }
}

fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in(year: i64, month: i64) -> i64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => 31,
    }
}

fn days_before(year: i64, month: i64, day: i64) -> i64 {
    let years = |y: i64| y * 365 + (y + 3).div_euclid(4) - (y + 99).div_euclid(100) + (y + 399).div_euclid(400);
    years(year) - years(1970) + (1..month).map(|m| days_in(year, m)).sum::<i64>() + day - 1
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (mut days, seconds) = (self.0.div_euclid(Self::DAY), self.0.rem_euclid(Self::DAY));
        let mut year = 1970 + days.div_euclid(if days < 0 { 365 } else { 366 });
        while days_before(year + 1, 1, 1) <= days {
            year += 1;
        }
        days -= days_before(year, 1, 1);
        let mut month = 1;
        while days >= days_in(year, month) {
            days -= days_in(year, month);
            month += 1;
        }
        let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        write!(f, "{year:04}-{month:02}-{:02}T{hour:02}:{minute:02}:{second:02}Z", days + 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub numbers: [u32; 3],
    pub dev: bool,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let (numbers, dev) = match text.strip_suffix("-dev") {
            Some(rest) => (rest, true),
            None => (text, false),
        };
        let mut parts = numbers.split('.');
        let mut number = || {
            let p = parts.next()?;
            let plain = (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
            (plain && (p == "0" || !p.starts_with('0'))).then(|| p.parse().ok()).flatten()
        };
        let numbers = [number()?, number()?, number()?];
        parts.next().is_none().then_some(Self { numbers, dev })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.numbers.cmp(&other.numbers).then(other.dev.cmp(&self.dev))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.numbers;
        write!(f, "{a}.{b}.{c}{}", if self.dev { "-dev" } else { "" })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildId {
    pub version: Version,
    pub build: u16,
}

impl fmt::Display for BuildId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&ssx_core::build::shown_as(&self.version.to_string(), Some(self.build)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash(pub [u8; 32]);

impl Hash {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    pub fn parse(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        if b.len() != 64 {
            return None;
        }
        let digit = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let mut hash = [0; 32];
        for (byte, [high, low]) in hash.iter_mut().zip(b.as_chunks::<2>().0) {
            *byte = digit(*high)? << 4 | digit(*low)?;
        }
        Some(Self(hash))
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    Release,
    Candidate,
    Dev,
}

impl Channel {
    pub const ALL: [Self; 3] = [Self::Release, Self::Candidate, Self::Dev];

    pub fn name(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Candidate => "candidate",
            Self::Dev => "dev",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == text)
    }

    pub fn line(self) -> Line {
        if self == Self::Dev { Line::Dev } else { Line::Stable }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    Stable,
    Dev,
}

impl Line {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Dev => "dev",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Stable, Self::Dev].into_iter().find(|l| l.name() == text)
    }

    pub fn of(version: &Version) -> Self {
        if version.dev { Self::Dev } else { Self::Stable }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    WindowsX64,
    LinuxX64,
}

impl Platform {
    pub const ALL: [Self; 2] = [Self::WindowsX64, Self::LinuxX64];

    pub fn this() -> Option<Self> {
        match (cfg!(windows), cfg!(target_os = "linux"), cfg!(target_arch = "x86_64")) {
            (true, _, true) => Some(Self::WindowsX64),
            (_, true, true) => Some(Self::LinuxX64),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::LinuxX64 => "linux-x64",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == text)
    }

    pub fn launcher(self) -> &'static str {
        match self {
            Self::WindowsX64 => "Project Avalanche.exe",
            Self::LinuxX64 => "project-avalanche",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_in_their_one_form() {
        for (text, seconds) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T12:00:00Z", 951_825_600),
            ("2026-12-17T10:11:12Z", 1_797_502_272),
            ("2099-12-31T23:59:59Z", 4_102_444_799),
            ("0001-01-01T00:00:00Z", -62_135_596_800),
        ] {
            let time = Time::parse(text).unwrap();
            assert_eq!((time.0, time.to_string().as_str()), (seconds, text));
        }
        for bad in [
            "2026-12-17T10:11:12z",
            "2026-12-17 10:11:12Z",
            "2026-12-17T10:11:12+00:00",
            "2026-12-17T10:11:60Z",
            "2026-12-17T24:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-12-00T00:00:00Z",
            "+026-12-17T10:11:12Z",
            "2026-12-17T10:11:12.0Z",
            "",
        ] {
            assert_eq!(Time::parse(bad), None, "{bad}");
        }
        for day in (0..146_097).map(|d| Time(d * Time::DAY + 1)) {
            assert_eq!(Time::parse(&day.to_string()), Some(day));
        }
        assert_eq!(Time::parse("2027-01-15T12:00:00Z").unwrap().day(), "2027-01-15");
    }

    #[test]
    fn versions_are_ordered_as_semantic_versioning_says() {
        let order = ["0.4.4", "0.5.0-dev", "0.5.0", "0.5.2", "0.5.10", "0.6.0-dev", "0.6.0", "1.0.0", "99999.0.0"];
        let versions: Vec<_> = order.iter().map(|v| Version::parse(v).unwrap()).collect();
        assert!(versions.is_sorted_by(|a, b| a < b));
        assert_eq!(versions.iter().map(Version::to_string).collect::<Vec<_>>(), order);
        for bad in
            ["0.5", "0.5.0.1", "v0.5.0", "0.5.0-rc1", "0.5.0-dev.1", "0.05.0", "0.5.", "100000.0.0", "0.-5.0", ""]
        {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        let of = |v: &str, build| BuildId { version: Version::parse(v).unwrap(), build };
        assert!(of("0.5.2", 250) < of("0.6.0", 240) && of("0.5.2", 250) > of("0.5.2", 240));
        assert_eq!(of("0.5.0", 217).to_string(), "0.5.0 (build 217)");
    }

    #[test]
    fn hashes_are_lowercase_hex() {
        let hash = Hash::of(b"");
        let text = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!((hash.to_string().as_str(), Hash::parse(text)), (text, Some(hash)));
        for bad in [&text.to_uppercase(), &text[1..], &format!("{text}0"), &text.replace('e', "g")] {
            assert_eq!(Hash::parse(bad), None);
        }
    }

    #[test]
    fn this_platforms_launcher_is_the_layouts() {
        if let Some(platform) = Platform::this() {
            assert_eq!(platform.launcher(), ssx_core::layout::LAUNCHER);
        }
        for name in Platform::ALL.map(Platform::name) {
            assert_eq!(Platform::parse(name).map(Platform::name), Some(name));
        }
        assert_eq!(Channel::parse("Release"), None);
    }
}
