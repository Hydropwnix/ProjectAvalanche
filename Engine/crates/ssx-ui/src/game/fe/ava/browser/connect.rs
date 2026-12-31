//! The browser's connect flow (`multiplayer.md` §10.3): A on a row (a password asked first when the server says it
//! has one), START's direct connect (the keyboard on its numbers for `host:port`), a link's server after the player's
//! yes; the popup "Connecting to …" with the busy icon and Cancel while the host joins; every refusal and every end
//! as a popup with its reason (a `Password` refusal opens the keyboard in password mode); Y a favourite, R3 the search.
//! The join itself is the host's ([`NetRequest`], [`crate::game::GameUi::take_net_requests`]); it tells its progress
//! back ([`progress`]). A server's resources (phase 6) are fetched before the join: the download popup lists each
//! resource with its size and progress, its Cancel stops the join as the connecting popup's does.

use std::fmt;

use ssx_net_join::browse::{ServerAddress, State, parse_search};
use ssx_net_proto::join::RefusalCode;
use zeroize::Zeroizing;

use super::{PROVIDER, rows::selected};
use crate::game::fe::ava::keyboard::{self, Outcome, Page, Requester, TextRequest};
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};

/// The popups' nav events (`popups/ava_connecting.pop`, `ava_browser_message.pop`, `ava_link_confirm.pop`).
pub const CONNECTING: &str = "ava_connecting";
pub const CONNECTING_CLOSE: &str = "ava_connecting_close";
// resources (net6)
pub const DOWNLOADING: &str = "ava_downloading";
pub const DOWNLOADING_CLOSE: &str = "ava_downloading_close";
/// Resources the download popup lists by name at most (the rest counted in one line).
// PORT(choice): 6 lines (the popup's body holds about eight lines of the game's font at 720p); tuning: the popup with a
// server of many resources, looked at; the original has no server browser.
pub const DOWNLOAD_LINES: usize = 6;
pub const MESSAGE: &str = "ava_browser_message";
pub const LINK_CONFIRM: &str = "ava_link_confirm";
/// The search's and a direct connect's longest text.
pub const MAX_SEARCH: usize = 64;
pub const MAX_ADDRESS: usize = 256;

/// What the keyboard was opened for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Search,
    Address,
    Password { address: ServerAddress, name: Option<String>, again: bool, key: Option<ssx_net_proto::keys::ServerKey> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    #[default]
    Idle,
    Keyboard(Asked),
    /// A link's server shown for the player's yes.
    ConfirmLink(ServerAddress),
    /// The host joins; `password`: one was sent (a `Password` refusal then says "wrong").
    Connecting {
        address: ServerAddress,
        name: Option<String>,
        password: bool,
        key: Option<ssx_net_proto::keys::ServerKey>,
    },
    /// The level is up; the browser waits for the session's end.
    InSession {
        address: ServerAddress,
    },
}

/// A join the host makes: the server, the player's name, the password (empty for an open server), and the key a
/// master listed for it (phase 5: the join is sealed to it instead of a key trusted on first use).
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectRequest {
    pub address: ServerAddress,
    pub name: String,
    pub password: Zeroizing<Vec<u8>>,
    pub key: Option<ssx_net_proto::keys::ServerKey>,
    pub watch: bool,
}

impl fmt::Debug for ConnectRequest {
    /// The password as its length only (requests are logged).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = self
            .key
            .map_or_else(|| "trusted on first use".to_string(), |k| format!("listed key {}", &k.to_hex()[..16]));
        let to = if self.watch { "watch" } else { "ride" };
        let bytes = self.password.len();
        write!(f, "Connect {{ {} as {:?} to {to}, password of {bytes} bytes, {key} }}", self.address, self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetRequest {
    Connect(ConnectRequest),
    /// Stop the join (its worker) or the UDP connect; leave nothing behind.
    Cancel,
}

/// What the host tells of a join it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetProgress {
    /// The server granted the join (its name as `/info` gives it): a recent server.
    Joined { name: String },
    /// The drop is launched: the connecting popup closes.
    Launching,
    /// The session ended (before or after its level), with the reason when it was not the player's own leave.
    Ended { reason: Option<String>, refusal: Option<RefusalCode> },
    // resources (net6)
    /// The server's resources are being fetched: each one's line, the bytes fetched of the bytes to fetch, the step
    /// (past the bytes: the files' check, then the content's).
    Downloading {
        lines: Vec<ssx_net_join::resources::ResourceLine>,
        received: u64,
        total: u64,
        step: ssx_net_join::resources::Step,
    },
    // scripts (net7)
    /// The server's scripts hold the join (protocol 12): what the hold waits for, as the server said it (empty: it said
    /// nothing); the connecting popup shows it under its line, as plain text, until the join's next word.
    Held { text: String },
}

/// The player's name for a join ([`crate::game::fe::ava::name_prompt::join_name`]).
pub fn player_name(fe: &FrontEnd) -> String {
    crate::game::fe::ava::name_prompt::join_name(fe)
}

fn ask_keyboard(fe: &mut FrontEnd, env: &mut FeEnv, asked: Asked) {
    let (title, max_len, password, initial, page) = match &asked {
        Asked::Search => {
            ("TXT_AVA_BROWSER_SEARCH_TITLE", MAX_SEARCH, false, fe.ava.browser.search.clone(), Page::Letters)
        }
        Asked::Address => ("TXT_AVA_BROWSER_ADDRESS_TITLE", MAX_ADDRESS, false, String::new(), Page::Numbers),
        Asked::Password { again: false, .. } => ("TXT_AVA_PASSWORD_NEEDED", 64, true, String::new(), Page::Letters),
        Asked::Password { again: true, .. } => ("TXT_AVA_PASSWORD_WRONG", 64, true, String::new(), Page::Letters),
    };
    let req = TextRequest {
        requester: Requester::Provider(PROVIDER),
        title: title.into(),
        max_len,
        password,
        initial,
        page,
        line: false,
    };
    match keyboard::request(fe, env, req) {
        Ok(()) => fe.ava.browser.flow = Flow::Keyboard(asked),
        Err(e) => fe.note(format!("browser: the keyboard: {e}")),
    }
}

/// A message popup (one at a time, in order).
pub fn message(fe: &mut FrontEnd, text: String) {
    fe.note(format!("browser: message: {text}"));
    fe.ava.browser.messages.push_back(text);
}

/// The next message, once no popup is up.
pub fn show_messages(fe: &mut FrontEnd, env: &mut FeEnv) {
    let b = &mut fe.ava.browser;
    if b.message_up || !matches!(b.flow, Flow::Idle) {
        return;
    }
    let Some(text) = b.messages.pop_front() else { return };
    let glyphs = fe.ava.glyphs.clone();
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, crate::game::fe::ava::shown(&text, glyphs.as_ref()));
    env.nav_events.push(MESSAGE.into());
    fe.ava.browser.message_up = true;
}

/// The join asked of the host, the popup with the busy icon.
fn start(
    fe: &mut FrontEnd,
    env: &mut FeEnv,
    address: ServerAddress,
    name: Option<String>,
    password: Zeroizing<Vec<u8>>,
    key: Option<ssx_net_proto::keys::ServerKey>,
) {
    let shown = name.clone().map_or_else(|| address.to_string(), |n| format!("{n} ({address})"));
    let glyphs = fe.ava.glyphs.clone();
    let body = env.loc.format("TXT_AVA_CONNECTING_BODY", &[&shown]);
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, crate::game::fe::ava::shown(&body, glyphs.as_ref()));
    env.nav_events.push(CONNECTING.into());
    fe.busy.set_connecting(env, true);
    let sent = !password.is_empty();
    let req =
        ConnectRequest { address: address.clone(), name: player_name(fe), password, key, watch: fe.ava.browser.watch };
    fe.note(format!("browser: {req:?}"));
    fe.ava.browser.requests.push(NetRequest::Connect(req));
    fe.ava.browser.flow = Flow::Connecting { address, name, password: sent, key };
}

/// A server chosen: a fake entry or one this game cannot join says why; a listed server's key is read (a key no
/// server can hold is refused); a server with a password asks for it.
fn connect_to(fe: &mut FrontEnd, env: &mut FeEnv, address: ServerAddress, name: Option<String>) {
    let entry = fe.ava.browser.entries.iter().find(|e| e.address == address).cloned();
    let key =
        match entry.as_ref().and_then(|e| e.listed.as_ref()).map(|l| ssx_net_proto::keys::ServerKey::from_bytes(l.key))
        {
            Some(Ok(k)) => Some(k),
            Some(Err(_)) => return message(fe, env.loc.text("TXT_AVA_BROWSER_BAD_LISTED_KEY")),
            None => None,
        };
    // resources (net6)
    // title update (tunet1): another title update refused here too
    let over = entry.as_ref().and_then(|e| super::join_refusal(fe, env.loc, e));
    match entry.as_ref().map(|e| (&e.state, e.fake, e.summary())) {
        Some((_, true, _)) => return message(fe, env.loc.text("TXT_AVA_BROWSER_FAKE_ENTRY")),
        Some((State::Incompatible { why, .. }, _, _)) => {
            return message(fe, env.loc.format("TXT_AVA_BROWSER_CANNOT_JOIN", &[why]));
        }
        // (maps, net8: a map is no drop of the disc — the session checks it at the join)
        Some((_, _, Some(s))) if s.map.is_none() && fe.career.event_named(&s.drop).is_none() => {
            return message(fe, env.loc.format("TXT_AVA_BROWSER_DROP_MISSING", &[&s.drop]));
        }
        // resources (net6): a download over the player's limit for certain
        Some(_) if over.is_some() => return message(fe, over.unwrap_or_default()),
        Some((_, _, Some(s))) if s.password => {
            return ask_keyboard(fe, env, Asked::Password { address, name, again: false, key });
        }
        _ => {}
    }
    start(fe, env, address, name, Zeroizing::new(Vec::new()), key);
}

/// The actions of the connect flow.
pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, _param: &ActionParam) {
    if !matches!(fe.ava.browser.flow, Flow::Idle) {
        fe.note(format!("browser: {action} while {:?}: not now", fe.ava.browser.flow));
        return;
    }
    match action {
        "A_AvaBrowserConnect" => {
            let Some(e) = selected(&fe.ava.browser) else { return };
            let (address, name) = (e.address.clone(), Some(e.name()));
            connect_to(fe, env, address, name);
        }
        "A_AvaBrowserDirect" => ask_keyboard(fe, env, Asked::Address),
        "A_AvaBrowserSearch" => ask_keyboard(fe, env, Asked::Search),
        "A_AvaBrowserFavourite" => favourite(fe, env),
        // PORT(choice): the D-pad's left and right change between joining to ride and joining to watch, for every way
        // to a server from here. The original has neither.
        "A_AvaBrowserAs" => {
            fe.ava.browser.watch = !fe.ava.browser.watch;
            fe.publish.push(super::DP.into());
        }
        _ => {}
    }
}

/// Y: the selected server a favourite, or no longer one; `servers.json` written.
fn favourite(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some(e) = selected(&fe.ava.browser).cloned() else { return };
    if e.fake {
        return message(fe, env.loc.text("TXT_AVA_BROWSER_FAKE_ENTRY"));
    }
    let name = e.info().map(|i| i.name.clone()).or(e.saved_name.clone());
    let now = unix_now();
    let file = fe.ava.browser.file.get_or_insert_with(Default::default);
    match file.toggle_favourite(&e.address, name.as_deref(), now) {
        Ok(on) => {
            fe.note(format!("browser: {} {} the favourites", e.address, if on { "added to" } else { "removed from" }));
            save(fe, env);
            if fe.ava.browser.tab == super::Tab::Favourites {
                super::load_tab(fe);
            }
        }
        Err(why) => message(fe, why),
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `servers.json` handed to its writer (`super::saver`); a file broken meanwhile is reported when it is written (it
/// was moved aside), a failure too.
fn save(fe: &mut FrontEnd, env: &mut FeEnv) {
    let (Some(dir), Some(file)) = (fe.ava.browser.app_dir.clone(), fe.ava.browser.file.clone()) else {
        return message(fe, env.loc.text("TXT_AVA_BROWSER_NOT_KEPT"));
    };
    if fe.ava.browser.saver.is_none() {
        match super::saver::ServersWriter::start() {
            Ok(w) => fe.ava.browser.saver = Some(w),
            Err(e) => return message(fe, format!("servers.json's writer (a thread) did not start ({e}): not saved")),
        }
    }
    if !fe.ava.browser.saver.as_ref().is_some_and(|w| w.ask(dir, file)) {
        message(fe, "servers.json's writer has ended: the lists are not saved".into());
    }
}

/// The keyboard's answers for the browser.
pub fn keyboard_results(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some(outcome) = keyboard::take_result(fe, PROVIDER) else { return };
    let Flow::Keyboard(asked) = std::mem::take(&mut fe.ava.browser.flow) else { return };
    let Outcome::Done(text) = outcome else { return };
    match asked {
        Asked::Search => {
            fe.ava.browser.terms = parse_search(&text);
            fe.ava.browser.search = text;
            fe.ava.browser.dirty = true;
            fe.ava.browser.restart = true;
        }
        Asked::Address => match ServerAddress::parse(text.trim(), Some(ssx_net_proto::DEFAULT_PORT)) {
            Ok(address) => connect_to(fe, env, address, None),
            Err(why) => message(fe, env.loc.format("TXT_AVA_BROWSER_BAD_ADDRESS", &[&why])),
        },
        Asked::Password { address, name, key, .. } => {
            start(fe, env, address, name, Zeroizing::new(text.into_bytes()), key);
        }
    }
}

/// The host's word on the join.
pub fn progress(fe: &mut FrontEnd, env: &mut FeEnv, p: NetProgress) {
    fe.note(format!("browser: the host: {p:?}"));
    match p {
        NetProgress::Joined { name } => {
            if let Flow::Connecting { address, .. } = &fe.ava.browser.flow {
                let address = address.clone();
                fe.ava.browser.file.get_or_insert_with(Default::default).joined(&address, Some(&name), unix_now());
                save(fe, env);
            }
        }
        // resources (net6)
        NetProgress::Downloading { lines, received, total, step } => {
            let Flow::Connecting { address, name, .. } = &fe.ava.browser.flow else { return };
            let server = name.clone().unwrap_or_else(|| address.to_string());
            let glyphs = fe.ava.glyphs.clone();
            // each line made safe for the field (the server's names), the lines broken by the field's own rule
            let body: Vec<String> = download_body(env, &server, &lines, received, total, step)
                .iter()
                .map(|l| crate::game::fe::ava::shown(l, glyphs.as_ref()))
                .collect();
            env.values.set_str(crate::game::fe::popup::POPUP_BODY, body.join("\n"));
            if !fe.ava.browser.download_up {
                env.nav_events.push(CONNECTING_CLOSE.into());
                env.nav_events.push(DOWNLOADING.into());
                fe.ava.browser.download_up = true;
            }
            fe.publish.push(crate::game::fe::popup::DP_POPUP.into());
        }
        // scripts (net7): the line under the popup's own, the server's words made safe for the field like its name
        NetProgress::Held { text } => {
            let Flow::Connecting { address, name, .. } = &fe.ava.browser.flow else { return };
            let server = name.clone().map_or_else(|| address.to_string(), |n| format!("{n} ({address})"));
            let held = if text.is_empty() {
                env.loc.text("TXT_AVA_CONNECTING_HELD_QUIET")
            } else {
                env.loc.format("TXT_AVA_CONNECTING_HELD", &[&text])
            };
            let glyphs = fe.ava.glyphs.clone();
            let body = [env.loc.format("TXT_AVA_CONNECTING_BODY", &[&server]), held]
                .iter()
                .map(|l| crate::game::fe::ava::shown(l, glyphs.as_ref()))
                .collect::<Vec<_>>()
                .join("\n");
            env.values.set_str(crate::game::fe::popup::POPUP_BODY, body);
            fe.publish.push(crate::game::fe::popup::DP_POPUP.into());
        }
        NetProgress::Launching => {
            if let Flow::Connecting { address, .. } = std::mem::take(&mut fe.ava.browser.flow) {
                env.nav_events.push(close_popup(fe).into());
                fe.busy.set_connecting(env, false);
                fe.ava.browser.flow = Flow::InSession { address };
            }
        }
        NetProgress::Ended { reason, refusal } => {
            let flow = std::mem::take(&mut fe.ava.browser.flow);
            fe.busy.set_connecting(env, false);
            match flow {
                Flow::Connecting { address, name, password, key } => {
                    env.nav_events.push(close_popup(fe).into());
                    if refusal == Some(RefusalCode::Password) {
                        return ask_keyboard(fe, env, Asked::Password { address, name, again: password, key });
                    }
                    if let Some(r) = reason {
                        message(fe, r);
                    }
                }
                // the session's end after its level (the shell brought the player back here first)
                Flow::InSession { .. } => {
                    if let Some(r) = reason {
                        message(fe, r);
                    }
                }
                other => fe.ava.browser.flow = other,
            }
        }
    }
}

// resources (net6)
/// The event that closes the join's popup up now (the download popup once the download began), noted as closed.
fn close_popup(fe: &mut FrontEnd) -> &'static str {
    if std::mem::take(&mut fe.ava.browser.download_up) { DOWNLOADING_CLOSE } else { CONNECTING_CLOSE }
}

/// Megabytes with one decimal.
fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / f64::from(1 << 20))
}

/// The download popup's status line past the bytes: the files' check, then the content's (the game mounts the
/// resources and compares every level's id with the server's); none while the files are read or fetched.
fn step_key(step: ssx_net_join::resources::Step) -> Option<&'static str> {
    use ssx_net_join::resources::Step;
    match step {
        Step::Reading | Step::Fetching => None,
        Step::CheckingFiles => Some("TXT_AVA_DOWNLOADING_CHECKING_FILES"),
        Step::CheckingContent => Some("TXT_AVA_DOWNLOADING_CHECKING_CONTENT"),
    }
}

/// The download popup's lines: the server and the total, then a line per resource (at most [`DOWNLOAD_LINES`]), then
/// the step past the bytes.
fn download_body(
    env: &mut FeEnv,
    server: &str,
    lines: &[ssx_net_join::resources::ResourceLine],
    received: u64,
    total: u64,
    step: ssx_net_join::resources::Step,
) -> Vec<String> {
    let mut out = vec![env.loc.format("TXT_AVA_DOWNLOADING_BODY", &[server, &mb(received), &mb(total)])];
    // the bytes fetched so far filled into the lines in their order (the download fetches them in that order)
    let mut left = received;
    for l in lines.iter().take(DOWNLOAD_LINES) {
        let name = if l.title.is_empty() { l.name.clone() } else { l.title.clone() };
        let to_fetch = l.bytes - l.cached.min(l.bytes);
        if to_fetch == 0 {
            out.push(env.loc.format("TXT_AVA_DOWNLOADING_CACHED", &[&name, &mb(l.bytes)]));
            continue;
        }
        let got = if l.done { to_fetch } else { left.min(to_fetch) };
        left -= got.min(left);
        out.push(env.loc.format("TXT_AVA_DOWNLOADING_LINE", &[&name, &mb(l.cached + got), &mb(l.bytes)]));
    }
    if lines.len() > DOWNLOAD_LINES {
        out.push(env.loc.format("TXT_AVA_DOWNLOADING_MORE", &[&(lines.len() - DOWNLOAD_LINES).to_string()]));
    }
    if let Some(key) = step_key(step) {
        out.push(env.loc.format(key, &[]));
    }
    out
}

/// The popups' nav actions; whether the name was one.
pub fn nav_action(fe: &mut FrontEnd, env: &mut FeEnv, name: &str) -> bool {
    match name {
        "do_ava_connect_cancel" => {
            if matches!(fe.ava.browser.flow, Flow::Connecting { .. }) {
                fe.note("browser: cancel");
                // resources (net6): the download popup's Cancel popped it
                fe.ava.browser.download_up = false;
                fe.ava.browser.requests.push(NetRequest::Cancel);
                fe.ava.browser.flow = Flow::Idle;
                fe.busy.set_connecting(env, false);
            }
        }
        "do_ava_browser_message_ok" => fe.ava.browser.message_up = false,
        "do_ava_link_yes" | "do_ava_link_no" => {
            if let Flow::ConfirmLink(address) = std::mem::take(&mut fe.ava.browser.flow) {
                if name == "do_ava_link_yes" {
                    fe.note(format!("browser: the link's {address}: yes"));
                    connect_to(fe, env, address, None);
                } else {
                    fe.note(format!("browser: the link's {address}: no (nothing was sent)"));
                }
            }
        }
        _ => return false,
    }
    true
}

/// A link's server (the host read the link strictly): shown for the player's yes once the browser is up; nothing is
/// sent before it.
pub fn open_link(fe: &mut FrontEnd, address: ServerAddress) {
    fe.note(format!("browser: a link names {address}: asking the player"));
    fe.ava.browser.link = Some(address);
}

/// The browser came up: a link waiting is shown (a session's end comes as [`progress`]).
pub fn activated(fe: &mut FrontEnd, env: &mut FeEnv) {
    if !matches!(fe.ava.browser.flow, Flow::Idle) {
        return;
    }
    let Some(address) = fe.ava.browser.link.take() else { return };
    let glyphs = fe.ava.glyphs.clone();
    let body = env.loc.format("TXT_AVA_LINK_BODY", &[&address.to_string()]);
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, crate::game::fe::ava::shown(&body, glyphs.as_ref()));
    env.nav_events.push(LINK_CONFIRM.into());
    fe.ava.browser.flow = Flow::ConfirmLink(address);
}

// resources (net6)
#[cfg(test)]
mod tests {
    use super::*;

    /// Past the bytes the download popup says what it waits for — the files' check, then the content's — in strings
    /// the code fills with nothing.
    #[test]
    fn the_download_popup_says_its_step_past_the_bytes() {
        use ssx_net_join::resources::Step;
        assert_eq!(step_key(Step::Reading), None);
        assert_eq!(step_key(Step::Fetching), None);
        let strings: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../../../../../assets/fe/strings/eng_us.json")).expect("strings");
        for step in [Step::CheckingFiles, Step::CheckingContent] {
            let key = step_key(step).expect("a line");
            let text = strings.get(key).unwrap_or_else(|| panic!("{key}"));
            assert!(!text.contains('%'), "{key}: {text:?}");
        }
    }
}
