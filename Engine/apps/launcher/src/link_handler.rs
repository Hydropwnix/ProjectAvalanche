use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;

use ssx_ridernet_proto::event_links::LinkCode;

#[derive(Debug, PartialEq, Eq)]
pub struct Handler {
    scheme: &'static str,
    #[cfg(not(windows))]
    desktop_file: &'static str,
    title: &'static str,
    words: (&'static str, &'static str),
}

pub const GAME_LINKS: Handler = Handler {
    scheme: "avalanche",
    #[cfg(not(windows))]
    desktop_file: "project-avalanche-link.desktop",
    title: "Project Avalanche links",
    words: ("--link %u", "--link \"%1\""),
};

// PORT(choice): the scheme is the one Discord starts a game by; the command is the launcher's own `--play` and takes
// nothing of the link, so no word of it reaches a command line: Discord hands the event to the game it started over
// the socket the game opens (it keeps the join 180 s). The console had no Discord.
pub const DISCORD_JOIN: Handler = Handler {
    scheme: "discord-1571572936433995906",
    #[cfg(not(windows))]
    desktop_file: "discord-1571572936433995906.desktop",
    title: "Project Avalanche (Discord)",
    words: ("--play", "--play"),
};

#[cfg(not(windows))]
impl Handler {
    fn mime(&self) -> String {
        format!("x-scheme-handler/{}", self.scheme)
    }
}
#[cfg(not(windows))]
const SECTION: &str = "[Default Applications]";
// PORT(choice): 1 MiB (a desktop's list is a few KiB; the specification states no limit), the port's reader; the
// original has no launcher.
#[cfg(not(windows))]
const MAX_LIST_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Ours,
    None,
    Other(String),
    Copy(String),
    Unavailable(String),
}

pub fn exec_quoted(path: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in path.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    let mut out = String::with_capacity(quoted.len());
    for c in quoted.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(not(windows))]
fn launcher_of(links: &Handler, file: &str) -> Option<PathBuf> {
    let exec = file.lines().find_map(|line| line.strip_prefix("Exec="))?;
    let quoted = exec.strip_suffix(links.words.0)?.strip_suffix(' ')?;
    let mut value = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        value.push(match c {
            '\\' => match chars.next()? {
                '\\' => '\\',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                _ => return None,
            },
            c => c,
        });
    }
    let mut path = String::with_capacity(value.len());
    let mut chars = value.strip_prefix('"')?.strip_suffix('"')?.chars();
    while let Some(c) = chars.next() {
        path.push(match c {
            '\\' => chars.next()?,
            '%' => chars.next().filter(|&c| c == '%')?,
            c => c,
        });
    }
    Some(PathBuf::from(path)).filter(|path| path.is_absolute())
}

fn another_program(name: &str) -> String {
    format!("Another program ({})", ssx_core::text::shown_max(name, 200))
}

fn another_copy(launcher: &Path) -> Status {
    if matches!(launcher.try_exists(), Ok(false)) {
        return Status::None;
    }
    Status::Copy(ssx_core::text::shown_max(&launcher.to_string_lossy(), 200).to_string())
}

#[cfg(not(windows))]
pub fn desktop_entry(links: &Handler, exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={} {}\nMimeType={};\nNoDisplay=true\nTerminal=false\n",
        links.title,
        exec_quoted(exe),
        links.words.0,
        links.mime()
    )
}

#[cfg(not(windows))]
pub fn edit_mimeapps(links: &Handler, text: &str, on: bool) -> Option<String> {
    let mime = links.mime();
    let cr = if text.contains("\r\n") { "\r" } else { "" };
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let ended = text.ends_with('\n');
    if ended || text.is_empty() {
        lines.pop();
    }
    let mut section: Option<usize> = None;
    let mut found: Option<usize> = None;
    let mut current = "";
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.starts_with('[') {
            current = if t == SECTION { SECTION } else { "" };
            if current == SECTION && section.is_none() {
                section = Some(i);
            }
            continue;
        }
        if current == SECTION && t.split_once('=').is_some_and(|(k, _)| k.trim() == mime) {
            found = Some(i);
        }
    }
    let ours = format!("{mime}={};", links.desktop_file);
    match (on, found) {
        (true, Some(i)) if lines[i].trim() == ours => return None,
        (true, Some(i)) => lines[i] = format!("{ours}{cr}"),
        (true, None) => match section {
            Some(s) => lines.insert(s + 1, format!("{ours}{cr}")),
            None => {
                if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    lines.push(cr.to_string());
                }
                lines.push(format!("{SECTION}{cr}"));
                lines.push(format!("{ours}{cr}"));
            }
        },
        (false, Some(i)) => {
            let value = lines[i].split_once('=').map_or("", |(_, v)| v).trim().trim_end_matches(';');
            if value.split(';').map(str::trim).any(|d| d == links.desktop_file) {
                lines.remove(i);
            } else {
                return None;
            }
        }
        (false, None) => return None,
    }
    let mut out = lines.join("\n");
    if ended || text.is_empty() {
        out.push('\n');
    }
    Some(out)
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    fn home_dir(var: &str, fallback: &str) -> Option<PathBuf> {
        match std::env::var_os(var).filter(|v| !v.is_empty()) {
            Some(v) => Some(PathBuf::from(v)),
            None => std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(fallback)),
        }
    }

    fn paths(links: &Handler) -> Option<(PathBuf, PathBuf)> {
        let data = home_dir("XDG_DATA_HOME", ".local/share")?;
        let config = home_dir("XDG_CONFIG_HOME", ".config")?;
        Some((data.join("applications").join(links.desktop_file), config.join("mimeapps.list")))
    }

    fn read_capped(path: &Path) -> Result<Option<String>, String> {
        use std::io::Read;
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut bytes = Vec::new();
        file.take(MAX_LIST_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.len() as u64 > MAX_LIST_BYTES {
            return Err(format!("{}: larger than {MAX_LIST_BYTES} bytes", path.display()));
        }
        String::from_utf8(bytes).map(Some).map_err(|_| format!("{}: not UTF-8 text", path.display()))
    }

    fn write_whole(path: &Path, text: &str) -> Result<(), String> {
        let parent = path.parent().ok_or("no folder")?;
        ssx_files::create_dir_all(parent).map_err(|e| e.to_string())?;
        ssx_files::replace(path, text.as_bytes(), &ssx_files::Options::new()).map_err(|e| e.to_string())
    }

    pub fn status(links: &Handler, exe: &Path) -> Status {
        let Some((desktop, mimeapps)) = paths(links) else { return Status::Unavailable("no home folder".into()) };
        status_at(links, &desktop, &mimeapps, &lists(), exe)
    }

    fn lists() -> Vec<PathBuf> {
        let folders = |var: &str, fallback: &str| {
            let all = std::env::var_os(var).filter(|v| !v.is_empty()).unwrap_or_else(|| fallback.into());
            std::env::split_paths(&all).filter(|p| p.is_absolute()).collect::<Vec<_>>()
        };
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let desktops = desktops.split(':').filter(|d| !d.is_empty() && !d.contains('/'));
        let mut names: Vec<String> = desktops.map(|d| format!("{}-mimeapps.list", d.to_ascii_lowercase())).collect();
        names.push("mimeapps.list".into());
        let mut lists = Vec::new();
        let config = home_dir("XDG_CONFIG_HOME", ".config").into_iter().chain(folders("XDG_CONFIG_DIRS", "/etc/xdg"));
        lists.extend(config.flat_map(|dir| names.iter().map(move |name| dir.join(name)).collect::<Vec<_>>()));
        names.push("mimeinfo.cache".into());
        let data = home_dir("XDG_DATA_HOME", ".local/share").into_iter();
        for dir in data.chain(folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share")) {
            lists.extend(names.iter().map(|name| dir.join("applications").join(name)));
        }
        lists
    }

    fn named(links: &Handler, list: &str) -> Option<String> {
        let mime = links.mime();
        let mut counts = true;
        for line in list.lines().map(str::trim) {
            if line.starts_with('[') {
                counts = line != "[Removed Associations]";
            } else if counts
                && let Some((key, value)) = line.split_once('=')
                && key.trim() == mime
                && let Some(name) = value.split(';').map(str::trim).find(|name| !name.is_empty())
                && name != links.desktop_file
            {
                return Some(another_program(name.strip_suffix(".desktop").unwrap_or(name)));
            }
        }
        None
    }

    pub fn status_at(links: &Handler, desktop: &Path, mimeapps: &Path, others: &[PathBuf], exe: &Path) -> Status {
        let (file, list) = match (read_capped(desktop), read_capped(mimeapps)) {
            (Ok(f), Ok(l)) => (f, l.unwrap_or_default()),
            (Err(e), _) | (_, Err(e)) => return Status::Unavailable(e),
        };
        if let Some(other) = named(links, &list) {
            return Status::Other(other);
        }
        if let Some(file) = &file {
            match launcher_of(links, file) {
                Some(launcher) if launcher == exe => {
                    if *file == desktop_entry(links, exe) && edit_mimeapps(links, &list, true).is_none() {
                        return Status::Ours;
                    }
                }
                Some(launcher) => {
                    let copy = another_copy(&launcher);
                    if copy != Status::None {
                        return copy;
                    }
                }
                None => return Status::Other(another_program(links.desktop_file)),
            }
        }
        let other = others.iter().find_map(|path| named(links, &read_capped(path).ok()??));
        other.map_or(Status::None, Status::Other)
    }

    pub fn register(links: &Handler, exe: &Path) -> Result<String, String> {
        let (desktop, mimeapps) = paths(links).ok_or("no home folder")?;
        register_at(links, &desktop, &mimeapps, exe)
    }

    pub fn register_at(links: &Handler, desktop: &Path, mimeapps: &Path, exe: &Path) -> Result<String, String> {
        let list = read_capped(mimeapps)?.unwrap_or_default();
        write_whole(desktop, &desktop_entry(links, exe))?;
        if let Some(text) = edit_mimeapps(links, &list, true) {
            write_whole(mimeapps, &text)?;
        }
        Ok(format!("wrote {} and its line in {}", desktop.display(), mimeapps.display()))
    }

    pub fn unregister(links: &Handler, _exe: &Path) -> Result<String, String> {
        let (desktop, mimeapps) = paths(links).ok_or("no home folder")?;
        unregister_at(links, &desktop, &mimeapps)
    }

    pub fn unregister_at(links: &Handler, desktop: &Path, mimeapps: &Path) -> Result<String, String> {
        let mut done = Vec::new();
        let list = read_capped(mimeapps)?.unwrap_or_default();
        if let Some(text) = edit_mimeapps(links, &list, false) {
            write_whole(mimeapps, &text)?;
            done.push(format!("removed its line from {}", mimeapps.display()));
        }
        match std::fs::remove_file(desktop) {
            Ok(()) => done.push(format!("deleted {}", desktop.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", desktop.display())),
        }
        Ok(if done.is_empty() { "nothing to remove".into() } else { done.join("; ") })
    }
}

#[cfg(windows)]
#[path = "link_handler_windows.rs"]
mod platform;

impl Handler {
    pub fn status(&self) -> Status {
        match std::env::current_exe() {
            Ok(exe) => platform::status(self, &exe),
            Err(e) => Status::Unavailable(format!("the launcher's own path: {e}")),
        }
    }

    // PORT(choice): both kinds of links are on by default (the user's decision, 2026-12-28), registered by the launcher
    // for this user alone at a start: without them a Join on Discord or "Join in game" on the website does nothing on
    // most PCs. A link only opens the event's drop screen (or asks before a server is joined), where the player himself
    // starts and pays. The player's choice is kept apart from the default (`settings.json`'s `game_links` and
    // `discord_starts`) and always wins, and links that another program opens are left to it. The console had no links
    // and no Discord.
    pub fn at_start(&self, choice: Option<bool>) -> Option<Result<String, String>> {
        due(choice, &self.status()).then(|| self.register())
    }

    pub fn register(&self) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("the launcher's own path: {e}"))?;
        platform::register(self, &exe)
    }

    pub fn take_for(&self, exe: &Path) -> Result<String, String> {
        match self.status() {
            Status::None | Status::Ours | Status::Copy(_) => self.register_for(exe),
            Status::Other(who) => Ok(format!("{who} opens these links: left as they are")),
            Status::Unavailable(why) => Err(why),
        }
    }

    pub fn register_for(&self, exe: &Path) -> Result<String, String> {
        platform::register(self, exe)
    }

    pub fn unregister(&self) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("the launcher's own path: {e}"))?;
        platform::unregister(self, &exe)
    }
}

fn due(choice: Option<bool>, status: &Status) -> bool {
    choice != Some(false) && *status == Status::None
}

#[derive(Default)]
pub struct LinkSwitch {
    status: Option<Status>,
    pub note: Option<String>,
}

impl LinkSwitch {
    pub fn status(&mut self, links: &Handler) -> &Status {
        self.status.get_or_insert_with(|| links.status())
    }

    pub fn set(&mut self, links: &Handler, on: bool) {
        let done = if on { links.register() } else { links.unregister() };
        self.status = None;
        self.note = done.err().map(|e| format!("Not changed: {e}"));
    }
}

pub const MAX_LINK: usize = "avalanche://connect/".len() + 262;

pub fn link_start_asked<S: AsRef<std::ffi::OsStr>>(words: &[S]) -> bool {
    words.iter().any(|w| w.as_ref().to_str() == Some("--link"))
}

pub fn link_start(words: &[String]) -> Result<String, String> {
    match words {
        [flag, link] if flag == "--link" => strict_link(link).map(|()| link.clone()),
        _ => Err(format!(
            "a start for a link takes --link and the link and nothing else; this one was given {} words: {}",
            words.len(),
            shown_words(words)
        )),
    }
}

fn shown_words(words: &[String]) -> String {
    let all = words.iter().map(|w| ssx_core::text::quoted_max(w, 400).to_string()).collect::<Vec<_>>().join(" ");
    ssx_core::text::shown_max(&all, 400).to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link<'a> {
    Connect(&'a str),
    Mod(&'a str),
    Event(LinkCode),
}

const SHAPES: &str = "avalanche://connect/host:port, avalanche://event/<code> or avalanche://mod/<name>";

pub fn parse(link: &str) -> Result<Link<'_>, String> {
    if link.len() > MAX_LINK {
        return Err(format!("the link has more than {MAX_LINK} characters"));
    }
    if !link.is_ascii() {
        return Err("the link has a character outside ASCII".into());
    }
    let rest = match link.get(..12) {
        Some(scheme) if scheme.eq_ignore_ascii_case("avalanche://") => &link[12..],
        _ => return Err(format!("the link is not {SHAPES}")),
    };
    if let Some(name) = rest.strip_prefix("mod/") {
        ssx_modindex::valid_package_name(name).map_err(|why| format!("the link's mod name {name:?}: {why}"))?;
        return Ok(Link::Mod(name));
    }
    if let Some(code) = rest.strip_prefix("event/") {
        let code = LinkCode::read(code.strip_suffix('/').unwrap_or(code));
        return code.map(Link::Event).ok_or_else(|| "the link's event code is not a whole one".into());
    }
    let address = rest.strip_prefix("connect/").ok_or_else(|| format!("the link is not {SHAPES}"))?;
    if let Some(c) = address.chars().find(|&c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']')))
    {
        return Err(format!("the link has {c:?} in its address (only host:port may follow connect/)"));
    }
    let port = match address.strip_prefix('[') {
        Some(rest) => {
            let (ip, after) = rest.split_once(']').ok_or("the link's IPv6 address has no closing ]")?;
            if ip.is_empty() || ip.contains('[') {
                return Err("the link's IPv6 address is not one".into());
            }
            after.strip_prefix(':').ok_or("the link's address has no port")?
        }
        None => {
            if address.contains(['[', ']']) {
                return Err("the link's address has a bracket outside an IPv6 address".into());
            }
            let (host, port) = address.split_once(':').ok_or("the link's address has no port")?;
            if host.is_empty() {
                return Err("the link's address has no host".into());
            }
            port
        }
    };
    let ok = !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) && !port.starts_with('0');
    match ok.then(|| port.parse::<u16>().ok()).flatten() {
        Some(_) => Ok(Link::Connect(link)),
        None => Err(format!("the link's port {port:?} is not 1 to 65535")),
    }
}

pub fn strict_link(link: &str) -> Result<(), String> {
    parse(link).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn the_exec_line_quotes_as_the_spec_asks() {
        assert_eq!(
            exec_quoted(Path::new("/opt/Project Avalanche/project-avalanche")),
            "\"/opt/Project Avalanche/project-avalanche\""
        );
        assert_eq!(exec_quoted(Path::new("/a\"b$c`d\\e%f")), r#""/a\\"b\\$c\\`d\\\\e%%f""#);
        assert_eq!(exec_quoted(Path::new("/a\nb\tc")), r#""/a\nb\tc""#);
        assert!(desktop_entry(&GAME_LINKS, Path::new("/x")).contains("Exec=\"/x\" --link %u\n"));
    }

    #[cfg(not(windows))]
    #[test]
    fn mimeapps_keeps_every_other_line() {
        let list = "[Added Associations]\ntext/plain=gedit.desktop;\n\n[Default Applications]\nx-scheme-handler/http=firefox.desktop\n";
        let on = edit_mimeapps(&GAME_LINKS, list, true).expect("added");
        assert_eq!(
            on,
            "[Added Associations]\ntext/plain=gedit.desktop;\n\n[Default Applications]\nx-scheme-handler/avalanche=project-avalanche-link.desktop;\nx-scheme-handler/http=firefox.desktop\n"
        );
        assert_eq!(edit_mimeapps(&GAME_LINKS, &on, true), None, "once");
        assert_eq!(edit_mimeapps(&GAME_LINKS, &on, false).as_deref(), Some(list));
        let empty = edit_mimeapps(&GAME_LINKS, "", true).expect("a section made");
        assert_eq!(empty, "[Default Applications]\nx-scheme-handler/avalanche=project-avalanche-link.desktop;\n");
        let other = "[Default Applications]\nx-scheme-handler/avalanche=someone-else.desktop;\n";
        assert_eq!(edit_mimeapps(&GAME_LINKS, other, false), None, "another program's handler is left");
        assert!(
            edit_mimeapps(&GAME_LINKS, other, true).is_some_and(|t| t.contains(GAME_LINKS.desktop_file)),
            "taken when asked"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn registration_writes_and_removes_exactly_its_own_lines() {
        use super::platform::{register_at, status_at, unregister_at};
        let dir = std::env::temp_dir().join(format!("ava-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (desktop, mimeapps) =
            (dir.join("data/applications").join(GAME_LINKS.desktop_file), dir.join("config/mimeapps.list"));
        std::fs::create_dir_all(mimeapps.parent().unwrap()).unwrap();
        let before = "[Default Applications]\nx-scheme-handler/http=firefox.desktop\n";
        std::fs::write(&mimeapps, before).unwrap();
        let exe = Path::new("/opt/Project Avalanche/project-avalanche");
        assert_eq!(status_at(&GAME_LINKS, &desktop, &mimeapps, &[], exe), Status::None);
        register_at(&GAME_LINKS, &desktop, &mimeapps, exe).unwrap();
        assert_eq!(status_at(&GAME_LINKS, &desktop, &mimeapps, &[], exe), Status::Ours);
        assert_eq!(std::fs::read_to_string(&desktop).unwrap(), desktop_entry(&GAME_LINKS, exe));
        unregister_at(&GAME_LINKS, &desktop, &mimeapps).unwrap();
        assert!(!desktop.exists());
        assert_eq!(std::fs::read_to_string(&mimeapps).unwrap(), before);
        assert_eq!(status_at(&GAME_LINKS, &desktop, &mimeapps, &[], exe), Status::None);
        register_at(&GAME_LINKS, &desktop, &mimeapps, exe).unwrap();
        let on = std::fs::read_to_string(&mimeapps).unwrap();
        std::fs::write(&mimeapps, vec![b'#'; (MAX_LIST_BYTES + 1) as usize]).unwrap();
        assert!(
            matches!(status_at(&GAME_LINKS, &desktop, &mimeapps, &[], exe), Status::Unavailable(e) if e.contains("larger than"))
        );
        assert!(unregister_at(&GAME_LINKS, &desktop, &mimeapps).is_err_and(|e| e.contains("larger than")));
        assert!(desktop.exists(), "the desktop file stays while its line cannot be removed");
        std::fs::write(&mimeapps, [0xff, 0xfe, b'\n']).unwrap();
        assert!(register_at(&GAME_LINKS, &desktop, &mimeapps, exe).is_err_and(|e| e.contains("not UTF-8")));
        std::fs::write(&mimeapps, &on).unwrap();
        unregister_at(&GAME_LINKS, &desktop, &mimeapps).unwrap();
        assert_eq!(std::fs::read_to_string(&mimeapps).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn a_desktop_file_names_its_launcher() {
        for path in
            ["/opt/Project Avalanche/project-avalanche", "/a\"b$c`d\\e%f", "/a\nb\tc\rd", "/\u{dc}bung \u{96ea}"]
        {
            for links in [&GAME_LINKS, &DISCORD_JOIN] {
                assert_eq!(launcher_of(links, &desktop_entry(links, Path::new(path))), Some(path.into()), "{path:?}");
            }
        }
        let exec = |exec: &str| launcher_of(&GAME_LINKS, &format!("[Desktop Entry]\nExec={exec}\n"));
        for other in
            ["foo %u", "\"/foo\" --link", "\"foo\" --link %u", "\"/f%oo\" --link %u", "\"/foo\\\" --link %u", ""]
        {
            assert_eq!(exec(other), None, "{other:?}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn a_start_registers_what_nobody_has_and_nobody_switched_off() {
        use super::platform::{register_at, status_at};
        let dir = std::env::temp_dir().join(format!("ava-links-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, copy) = (dir.join("new/project-avalanche"), dir.join("old/project-avalanche"));
        let (cache, system) = (dir.join("mimeinfo.cache"), dir.join("system.list"));
        for links in [&GAME_LINKS, &DISCORD_JOIN] {
            let (desktop, list) = (dir.join("data").join(links.desktop_file), dir.join("config/mimeapps.list"));
            let status = || status_at(links, &desktop, &list, &[cache.clone(), system.clone()], &exe);
            assert_eq!(status(), Status::None);
            assert!(due(None, &status()) && due(Some(true), &status()) && !due(Some(false), &status()));
            register_at(links, &desktop, &list, &exe).unwrap();
            assert_eq!(status(), Status::Ours);
            assert!(!due(None, &status()) && !due(Some(true), &status()), "nothing written twice");
            register_at(links, &desktop, &list, &copy).unwrap();
            assert_eq!(status(), Status::None, "the old folder is gone");
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::write(&copy, "").unwrap();
            assert!(matches!(status(), Status::Copy(at) if at == copy.to_string_lossy()) && !due(None, &status()));
            std::fs::remove_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::write(&desktop, "[Desktop Entry]\nExec=/usr/bin/other %u\n").unwrap();
            assert!(matches!(status(), Status::Other(_)));
            std::fs::remove_file(&desktop).unwrap();
            let line = format!("{}=someone.else.desktop;\n", links.mime());
            for (at, section) in
                [(&list, "Default Applications"), (&system, "Added Associations"), (&cache, "MIME Cache")]
            {
                std::fs::write(at, format!("[{section}]\n{line}")).unwrap();
                assert_eq!(status(), Status::Other("Another program (someone.else)".into()), "{section}");
                assert!([None, Some(true), Some(false)].iter().all(|choice| !due(*choice, &status())));
                std::fs::write(at, format!("[Removed Associations]\n{line}")).unwrap();
                assert_eq!(status(), Status::None, "{section}");
                std::fs::remove_file(at).unwrap();
            }
        }
        assert!(!due(None, &Status::Unavailable("a list that cannot be read".into())));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn discord_s_start_is_a_handler_of_its_own() {
        let list = edit_mimeapps(&GAME_LINKS, "", true).unwrap();
        let both = edit_mimeapps(&DISCORD_JOIN, &list, true).unwrap();
        assert!(both.contains("x-scheme-handler/discord-1571572936433995906=discord-1571572936433995906.desktop;\n"));
        assert_eq!(edit_mimeapps(&DISCORD_JOIN, &both, false).as_deref(), Some(list.as_str()));
        let entry = desktop_entry(&DISCORD_JOIN, Path::new("/x"));
        assert!(entry.contains("Exec=\"/x\" --play\n") && !entry.contains('%'), "{entry}");
    }

    #[cfg(not(windows))]
    #[test]
    fn mimeapps_keeps_its_line_endings() {
        let crlf = "[Default Applications]\r\nx-scheme-handler/http=firefox.desktop\r\n";
        let on = edit_mimeapps(&GAME_LINKS, crlf, true).expect("added");
        assert_eq!(
            on,
            "[Default Applications]\r\nx-scheme-handler/avalanche=project-avalanche-link.desktop;\r\n\
             x-scheme-handler/http=firefox.desktop\r\n"
        );
        assert_eq!(edit_mimeapps(&GAME_LINKS, &on, false).as_deref(), Some(crlf));
        let open_end = "[Added Associations]\ntext/plain=gedit.desktop;";
        let on = edit_mimeapps(&GAME_LINKS, open_end, true).expect("added");
        assert!(on.ends_with("project-avalanche-link.desktop;") && on.starts_with(open_end), "{on:?}");
    }

    fn windows_argv(line: &str) -> Vec<String> {
        let mut chars = line.chars().peekable();
        let mut out = Vec::new();
        let mut program = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                program.push(c);
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' {
                    break;
                }
                program.push(c);
                chars.next();
            }
        }
        out.push(program);
        let (mut word, mut quoted, mut any) = (String::new(), false, false);
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    let mut n = 1;
                    while chars.peek() == Some(&'\\') {
                        chars.next();
                        n += 1;
                    }
                    if chars.peek() == Some(&'"') {
                        word.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            chars.next();
                            word.push('"');
                        }
                    } else {
                        word.extend(std::iter::repeat_n('\\', n));
                    }
                    any = true;
                }
                '"' if quoted && chars.peek() == Some(&'"') => {
                    chars.next();
                    word.push('"');
                }
                '"' => {
                    quoted = !quoted;
                    any = true;
                }
                ' ' | '\t' if !quoted => {
                    if any {
                        out.push(std::mem::take(&mut word));
                        any = false;
                    }
                }
                c => {
                    word.push(c);
                    any = true;
                }
            }
        }
        if any {
            out.push(word);
        }
        out
    }

    fn windows_words(link: &str) -> Vec<String> {
        let line = format!("\"C:\\Program Files\\Project Avalanche\\project-avalanche.exe\" --link \"{link}\"");
        windows_argv(&line).split_off(1)
    }

    #[test]
    fn the_splitter_follows_the_documented_rules() {
        assert_eq!(windows_argv(r#""C:\a b\x.exe" a "b c" d"#), ["C:\\a b\\x.exe", "a", "b c", "d"]);
        assert_eq!(windows_argv(r#"x.exe a\\"b c" d"#), ["x.exe", "a\\b c", "d"]);
        assert_eq!(windows_argv(r#"x.exe a\\\"b"#), ["x.exe", "a\\\"b"]);
        assert_eq!(windows_argv(r#"x.exe "a""b" c\d"#), ["x.exe", "a\"b", "c\\d"]);
    }

    #[test]
    fn a_link_cannot_carry_other_options() {
        let ok = "avalanche://connect/127.0.0.1:27450";
        assert_eq!(link_start(&windows_words(ok)), Ok(ok.to_string()));
        assert_eq!(link_start(&windows_words("AVALANCHE://connect/[::1]:27450")).map(|_| ()), Ok(()));
        assert!(link_start(&windows_words("avalanche://connect/alps.example.org:27500")).is_ok());
        for link in [
            r#"avalanche://connect/x:1" --install "\\host\share\p.avapkg"#,
            r#"avalanche://connect/x:1" --dump-art "C:\Users\Public"#,
            r#"avalanche://connect/x:1" --screenshot "C:\x.png"#,
            r#"avalanche://connect/x:1" "--print"#,
            r#"avalanche://connect/x:1" --page mods --install "\\h\s\p"#,
            r#"x" --install "\\host\share\p.avapkg" --link "avalanche://connect/x:1"#,
        ] {
            let words = windows_words(link);
            assert!(words.len() > 2, "{link:?} split into {words:?}");
            assert!(link_start_asked(&words), "{words:?}");
            let e = link_start(&words).unwrap_err();
            assert!(e.contains("nothing else"), "{link:?}: {e}");
        }
        for link in [r#"avalanche://connect/x:1\" --print"#, r#"avalanche://connect/x:1"" --print"#] {
            let words = windows_words(link);
            assert!(link_start(&words).is_err(), "{link:?} → {words:?}");
        }
        for link in [
            r#"avalanche://connect/x:1" --install "/tmp/p.avapkg"#,
            "avalanche://connect/x:1 --install /tmp/p.avapkg",
            "avalanche://connect/x:1\n--install",
        ] {
            assert!(link_start(&["--link".to_string(), link.to_string()]).is_err(), "{link:?}");
            let split: Vec<String> = ["--link"].into_iter().chain(link.split(' ')).map(str::to_string).collect();
            assert!(link_start(&split).is_err(), "{split:?}");
        }
        for words in [
            vec!["--install", "/tmp/p.avapkg", "--link", ok],
            vec!["--link", ok, "--screenshot", "x.png"],
            vec!["--link", ok, "--link", ok],
            vec!["--link"],
        ] {
            let words: Vec<String> = words.into_iter().map(str::to_string).collect();
            assert!(link_start_asked(&words) && link_start(&words).is_err(), "{words:?}");
        }
        assert!(!link_start_asked(&["--play".to_string()]));
    }

    #[test]
    fn links_are_checked_strictly_before_they_reach_the_game() {
        for good in [
            "avalanche://connect/127.0.0.1:27450",
            "Avalanche://connect/[2001:db8::1]:1",
            "avalanche://connect/a-b.example:65535",
        ] {
            assert_eq!(strict_link(good), Ok(()), "{good}");
            assert!(matches!(parse(good), Ok(Link::Connect(_))), "{good}");
        }
        for (good, name) in [("avalanche://mod/neon-board", "neon-board"), ("AVALANCHE://mod/a.b_c-d", "a.b_c-d")] {
            assert_eq!(strict_link(good), Ok(()), "{good}");
            assert_eq!(parse(good), Ok(Link::Mod(name)), "{good}");
        }
        let code = LinkCode::read("0123456789abcdef").unwrap();
        for good in ["avalanche://event/0123456789abcdef", "avalanche://event/0123456789abcdef/"] {
            assert_eq!(parse(good), Ok(Link::Event(code)), "{good}");
        }
        for bad in [
            "",
            "avalanche://event/",
            "avalanche://event/0123456789abcde",
            "avalanche://event/0123456789abcdefg",
            "avalanche://event/0123456789ABCDEF",
            "avalanche://event/0123456789abcdeo",
            "avalanche://event/0123456789abcdef//",
            "avalanche://event/0123456789abcdef?x=1",
            "avalanche://event/0123456789abcdef\" --install",
            "avalanche://event/../connect/x:1",
            "avalanche://Event/0123456789abcdef",
            "--password-file /etc/passwd",
            "http://connect/x:1",
            "avalanche://join/x:1",
            "avalanche://Connect/x:1",
            "avalanche://connect/",
            "avalanche://connect/x",
            "avalanche://connect/x:",
            "avalanche://connect/x:0",
            "avalanche://connect/x:01",
            "avalanche://connect/x:65536",
            "avalanche://connect/x:1/",
            "avalanche://connect/x:1?p=1",
            "avalanche://connect/x:1#a",
            "avalanche://connect/u@x:1",
            "avalanche://connect/x%3A1",
            "avalanche://connect/x:1\"",
            "avalanche://connect/x:1 ",
            "avalanche://connect/x:1\\",
            "avalanche://connect/x:1\t",
            "avalanche://connect/x:1\n--seconds",
            "avalanche://connect/\u{e9}.example:1",
            "avalanche://connect/[::1:1",
            "avalanche://connect/[]:1",
            "avalanche://connect/x]:1",
            "avalanche://connect/:1",
            "avalanche://connect/x:1:2",
            "avalanche://mod/",
            "avalanche://mod/Neon",
            "avalanche://mod/a/b",
            "avalanche://mod/a?x=1",
            "avalanche://mod/..",
            "avalanche://mod/con",
            "avalanche://mod/maps",
            "avalanche://mod/a#b",
            "avalanche://mod/x:1",
            "avalanche://mod/x:1\" --install",
            "avalanche://mod/a b",
        ] {
            assert!(strict_link(bad).is_err(), "{bad:?}");
        }
        assert!(strict_link(&format!("avalanche://connect/{}:1", "a".repeat(MAX_LINK))).is_err());
        assert!(strict_link(&format!("avalanche://mod/{}", "a".repeat(65))).is_err());
    }
}
