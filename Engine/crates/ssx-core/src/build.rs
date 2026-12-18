use std::io::Write;
use std::sync::OnceLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// PORT(choice): one constant for every program, on since 2026-12-18 (0.5.0-dev), when the two addresses
// (`ssx_update::trusted::ROOTS`), the two root keys and the first signed key list (the launcher's `updater/trust.rs`)
// were in place; a published build with it on and those missing does not compile. The console was updated by its
// dashboard.
pub const NEW_UPDATER: bool = true;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    number: Option<u16>,
    shown: String,
    agent: String,
}

impl Build {
    fn new(version: &str, number: Option<u16>) -> Self {
        let shown = shown_as(version, number);
        Self { number, agent: format!("project-avalanche/{shown}"), shown }
    }

    pub fn number(&self) -> Option<u16> {
        self.number
    }

    pub fn shown(&self) -> &str {
        &self.shown
    }

    pub fn agent(&self) -> &str {
        &self.agent
    }
}

pub fn shown_as(version: &str, number: Option<u16>) -> String {
    match number {
        None => format!("{version} (local)"),
        Some(n) if version.contains('-') => format!("{version}.{n}"),
        Some(n) => format!("{version} (build {n})"),
    }
}

static BUILD: OnceLock<Build> = OnceLock::new();

pub fn this() -> &'static Build {
    BUILD.get_or_init(|| Build::new(VERSION, None))
}

pub fn shown() -> &'static str {
    this().shown()
}

pub fn agent() -> &'static str {
    this().agent()
}

fn set(number: Option<u16>) {
    let build = BUILD.get_or_init(|| Build::new(VERSION, number));
    assert_eq!(build.number, number, "the build number is the first thing a program says");
}

pub fn start(number: Option<u16>) {
    set(number);
    let loaded = if backtraces() { loaded_at() } else { None };
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        before(panic);
        let at = loaded.map(|address| format!(", loaded at {address:#x}")).unwrap_or_default();
        let _ = writeln!(std::io::stderr().lock(), "Project Avalanche {}{at}", shown());
    }));
}

fn backtraces() -> bool {
    std::env::var_os("RUST_BACKTRACE").is_some_and(|value| value != "0")
}

#[cfg(target_os = "linux")]
fn loaded_at() -> Option<u64> {
    file_start(&std::fs::read_to_string("/proc/self/maps").ok()?, loaded_at as *const () as u64)
}

#[cfg(not(target_os = "linux"))]
fn loaded_at() -> Option<u64> {
    None
}

#[cfg(any(target_os = "linux", test))]
fn file_start(maps: &str, address: u64) -> Option<u64> {
    let mappings = || {
        maps.lines().filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let (start, end) = fields.next()?.split_once('-')?;
            let range = u64::from_str_radix(start, 16).ok()?..u64::from_str_radix(end, 16).ok()?;
            let file = (fields.nth(2)?, fields.next()?);
            Some((range, file))
        })
    };
    let (_, file) = mappings().find(|(range, _)| range.contains(&address))?;
    mappings().find(|(_, other)| *other == file).map(|(range, _)| range.start)
}

pub const fn parse_number(text: &str) -> Option<u16> {
    let digits = text.as_bytes();
    if digits.is_empty() || digits.len() > 5 || (digits[0] == b'0' && digits.len() > 1) {
        return None;
    }
    let mut value: u32 = 0;
    let mut i = 0;
    while i < digits.len() {
        if !digits[i].is_ascii_digit() {
            return None;
        }
        value = value * 10 + (digits[i] - b'0') as u32;
        i += 1;
    }
    if value > u16::MAX as u32 { None } else { Some(value as u16) }
}

pub const fn given(text: Option<&str>) -> Option<u16> {
    match text {
        None => None,
        Some(text) => match parse_number(text) {
            Some(number) => Some(number),
            None => panic!("PROJECT_AVALANCHE_BUILD is not a build number (0 to 65535)"),
        },
    }
}

pub const fn given_time(text: Option<&str>) -> Option<u64> {
    let Some(text) = text else { return None };
    let digits = text.as_bytes();
    assert!(digits.len() == 10 && digits[0] != b'0', "PROJECT_AVALANCHE_BUILT is not a time (ten digits)");
    let mut seconds = 0;
    let mut i = 0;
    while i < digits.len() {
        assert!(digits[i].is_ascii_digit(), "PROJECT_AVALANCHE_BUILT is not a time (ten digits)");
        seconds = seconds * 10 + (digits[i] - b'0') as u64;
        i += 1;
    }
    Some(seconds)
}

#[macro_export]
macro_rules! program_build {
    () => {{
        const NUMBER: Option<u16> = $crate::build::given(option_env!("PROJECT_AVALANCHE_BUILD"));
        $crate::build::start(NUMBER);
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_forms() {
        let shown = |version, number| Build::new(version, number).shown;
        assert_eq!(shown("0.5.0-dev", Some(216)), "0.5.0-dev.216");
        assert_eq!(shown("0.5.0", Some(217)), "0.5.0 (build 217)");
        assert_eq!(shown("0.5.0-dev", None), "0.5.0-dev (local)");
        assert_eq!(shown("0.5.0", None), "0.5.0 (local)");
        let longest = Build::new("100.100.100-dev", Some(u16::MAX));
        assert_eq!(longest.agent(), "project-avalanche/100.100.100-dev.65535");
        assert!(longest.agent().len() <= 64 && longest.agent().bytes().all(|b| (0x20..=0x7E).contains(&b)));
    }

    #[test]
    fn a_number_is_0_to_65535_in_digits() {
        for (text, number) in [("0", 0), ("1", 1), ("216", 216), ("65535", u16::MAX)] {
            assert_eq!(parse_number(text), Some(number), "{text}");
        }
        for text in ["", "65536", "99999", "100000", "-1", "+1", " 1", "1 ", "01", "00", "1.0", "0x1", "a", "٣"] {
            assert_eq!(parse_number(text), None, "{text:?}");
        }
        assert_eq!(given(None), None);
        assert_eq!(given(Some("217")), Some(217));
    }

    #[test]
    #[should_panic(expected = "not a build number")]
    fn a_wrong_number_stops_the_build() {
        given(Some(""));
    }

    #[test]
    fn a_time_is_ten_digits() {
        assert_eq!(given_time(None), None);
        assert_eq!(given_time(Some("1797465600")), Some(1_797_465_600));
        for text in ["", "0", "179746560", "17974656000", "0797465600", "+797465600", "1797465 00"] {
            assert!(std::panic::catch_unwind(|| given_time(Some(text))).is_err(), "{text:?}");
        }
    }

    #[test]
    fn the_load_address_is_the_first_mapping_of_the_programs_file() {
        let maps = "\
1000-2000 r--p 00000000 fd:01 77 /lib/libc.so.6
56292daa0000-56292daaa000 r--p 00000000 fd:01 4242 /home/a player/Project Avalanche/avalanche-game
56292daaa000-56292dae9000 r-xp 00009000 fd:01 4242 /home/a player/Project Avalanche/avalanche-game (deleted)
7ffd0000-7ffd1000 rw-p 00000000 00:00 0 [stack]
";
        assert_eq!(file_start(maps, 0x5629_2daa_d98e), Some(0x5629_2daa_0000));
        assert_eq!(file_start(maps, 0x5629_2dae_9000), None, "behind the program's last mapping");
        for broken in ["", "x", "1-", "-2 r", "1-9", "1-9 r--p 0", "1-9 r--p 0 fd:01"] {
            assert_eq!(file_start(broken, 5), None, "{broken:?}");
        }
        if cfg!(target_os = "linux") {
            let start = loaded_at().expect("this test program's file");
            assert!(start <= loaded_at as *const () as u64 && start.is_multiple_of(4096));
        }
    }

    #[test]
    fn without_a_number_the_build_is_local() {
        set(None);
        assert_eq!(this().number(), None);
        assert_eq!(shown(), format!("{VERSION} (local)"));
        assert_eq!(agent(), format!("project-avalanche/{VERSION} (local)"));
    }
}
