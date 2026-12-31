//! `avaserverbrowser`, the server browser's provider (`Docs/architecture/multiplayer.md` §10.3, phases F2 and 5) on the
//! generated view `ava_browser`: the tabs Internet (the master's list), LAN (the broadcast search), Favourites and
//! Recent (`servers.json`), every server's UDP query for the ping and `/info` and `/players` on worker threads while
//! the tab is open ([`sources`]), a fake list (a test option) on any tab; the rows paged by the inventory's protocol
//! ([`rows`]), the details pane with the disc's drop panel ([`details`]), the filters and sort on the game's settings
//! page ([`filters`]), search, favourites, refresh, and the connect flow with its popups ([`connect`]). The network
//! work is `ssx_net_join::browse`'s; joining is the host's ([`NetRequest`]). Port feature, not in the original.

// blocklists (net6c)
pub mod blocklists;
pub mod connect;
pub mod details;
pub mod filters;
// operation (net4b)
pub mod icons;
pub mod pointer;
pub mod rows;
pub mod saver;
pub mod sources;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ssx_net_join::browse::refresh::{Ask, Refresher, Reply};
use ssx_net_join::browse::{Entry, Filters, ServersFile, State, Term, fake::fake_servers};

use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::loc::Localization;
pub use connect::{ConnectRequest, Flow, NetProgress, NetRequest};
/// The server address and the link's reader, for the hosts (`--link`).
pub use ssx_net_join::browse::{ServerAddress, parse_link};
/// The join's refusal codes, as the host tells them back ([`NetProgress::Ended`]).
pub use ssx_net_proto::join::RefusalCode;

pub const DP: &str = "dp_ava_browser";
pub const DP_ROWS: &str = "dp_ava_browser_rows";
pub const DP_ROWS_INDEX: &str = "dp_ava_browser_rows_index";
pub const DP_DETAILS: &str = "dp_ava_browser_details";
pub const DP_DROP: &str = "dp_ava_browser_drop";
/// The rows' window for the scroll bar ([`crate::game::fe::ava::window_object`]).
pub const DP_WINDOW: &str = "dp_ava_browser_window";
/// The nav event that opens the browser (the overlay's `FrontEndGlobe` transition).
pub const OPEN: &str = "go_to_ava_browser";
/// The provider's name (the keyboard's requester).
pub const PROVIDER: &str = "avaserverbrowser";

/// How often a server of an open tab is asked again for its `/info` and `/players` (the selected one: every
/// `refresh::MIN_INTERVAL`, 2.5 s, as MTA's details).
// PORT(choice): every 10 s for a tab's rows (MTA refreshes a list on request, FiveM every few minutes); tuning: phase
// 5's measured request load on public servers; the original has no server browser.
pub const LIST_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Internet,
    Lan,
    Favourites,
    Recent,
}

pub const TABS: [(Tab, &str); 4] = [
    (Tab::Internet, "TXT_AVA_BROWSER_TAB_INTERNET"),
    (Tab::Lan, "TXT_AVA_BROWSER_TAB_LAN"),
    (Tab::Favourites, "TXT_AVA_BROWSER_TAB_FAVOURITES"),
    (Tab::Recent, "TXT_AVA_BROWSER_TAB_RECENT"),
];

/// The provider's state.
#[derive(Default)]
pub struct Browser {
    pub active: bool,
    /// The folder of `servers.json`, `identity.key`, `known_servers.txt` (the host names it).
    pub app_dir: Option<PathBuf>,
    /// The fake list's size (a test option: `SSX_FAKE_SERVERS`, `fe_run --fake-servers`).
    pub fake: Option<usize>,
    pub tab: Tab,
    /// The tab's servers.
    pub entries: Vec<Entry>,
    /// `servers.json` as read (once, at the first activation).
    pub file: Option<ServersFile>,
    pub filters: Filters,
    pub search: String,
    pub terms: Vec<Term>,
    /// The rows the view shows, in order (indices into `entries`), and the window on them.
    pub view: Vec<usize>,
    pub window: rows::Window,
    /// The view must be made again (an answer came, a filter or the search changed).
    pub dirty: bool,
    /// The player changed the view (a filter, the sort, the search, the tab): it is made again from its top, not around
    /// the server in focus (which servers' answers keep).
    pub restart: bool,
    pub refresher: Option<Refresher>,
    pub flow: Flow,
    /// The player joins the next server to watch.
    pub watch: bool,
    /// What the host is asked to do (join, cancel); it takes them ([`crate::game::GameUi::take_net_requests`]).
    pub requests: Vec<NetRequest>,
    /// A link's server waiting for the player's yes ([`connect::open_link`]).
    pub link: Option<ServerAddress>,
    /// Messages for the message popup, shown one at a time.
    pub messages: std::collections::VecDeque<String>,
    pub message_up: bool,
    // resources (net6)
    /// The download popup is up in place of the connecting popup.
    pub download_up: bool,
    /// The details pane's drop panel (its drop's name and the panel made for it).
    pub panel: Option<(String, Option<crate::game::values::DropPanel>)>,
    /// Phase 5: the Internet tab's master (fixed, net9), why the LAN targets did not read, the servers the master's
    /// list held twice or unreadable, the pinging thread, the LAN search.
    pub master: Option<ssx_net_join::browse::masters::MasterList>,
    /// Whether the line about an older launcher's `masters` in the player's file was said (once per run).
    pub said_old_masters: bool,
    pub source_problem: Option<String>,
    pub left_out: usize,
    pub pinger: Option<ssx_net_join::browse::ping::Pinger>,
    pub lan: Option<ssx_net_join::browse::lan::LanSearch>,
    // operation (net4b)
    /// The servers' icons of this run (the details pane's).
    pub icons: icons::Icons,
    // blocklists (net6c)
    /// The master's blocklist being refreshed ([`blocklists`]).
    pub blocklists: Option<ssx_net_join::blocklist::Refresh>,
    /// `servers.json`'s writer, from the first write on ([`saver`]).
    pub saver: Option<saver::ServersWriter>,
}

impl Browser {
    /// A fresh entry (the Project Avalanche menu's Multiplayer, a link) opens on Internet, the default; a session's end
    /// comes back to the tab its join was made from ([`activate`] keeps the tab).
    pub fn enter_fresh(&mut self) {
        self.tab = Tab::default();
    }
}

/// The drops the fake list uses: the disc's Explore drops (named `exp_…`).
fn fake_drops(fe: &FrontEnd) -> Vec<String> {
    let mut d: Vec<String> =
        fe.career.events.iter().map(|e| e.name.clone()).filter(|n| n.starts_with("exp_")).collect();
    d.sort();
    d
}

/// The tab's servers: the fake list, else the file's favourites or recent servers, else (Internet, LAN) none until
/// the master or the LAN search answer ([`sources::open_tab`]).
fn load_tab(fe: &mut FrontEnd) {
    let (fake, tab) = (fe.ava.browser.fake, fe.ava.browser.tab);
    let entries = match (fake, tab) {
        (Some(n), _) => fake_servers(n, &fake_drops(fe)),
        (None, Tab::Favourites | Tab::Recent) => {
            let file = fe.ava.browser.file.get_or_insert_with(ServersFile::default);
            let list = if tab == Tab::Favourites { &file.favourites } else { &file.recent };
            list.iter().map(|s| Entry::new(s.address.clone(), s.name.clone())).collect()
        }
        (None, Tab::Internet | Tab::Lan) => Vec::new(),
    };
    fe.ava.browser.entries = entries;
    sources::open_tab(fe, tab);
    fe.ava.browser.window = rows::Window { first: 0, focus: 0, ..fe.ava.browser.window };
    fe.ava.browser.dirty = true;
    fe.ava.browser.restart = true;
}

/// The activation: `servers.json` read the first time (a broken file moved aside and reported), the worker threads
/// started for a real tab, the breadcrumb.
pub fn activate(fe: &mut FrontEnd, env: &mut FeEnv) {
    // the browser stands in the main menu's place, as the Project Avalanche menu (`hub::activate`): the globe's and the
    // front end's systems see the main menu's screen, the boot's or a level's black background goes
    fe.set_game_mode(env, -1);
    fe.set_screen(crate::game::fe::screens::id::MAIN_MENU);
    env.nav_events.push("backgroundcontainer_disable".into());
    env.values.set_str(0x32, env.loc.text("TXT_AVA_HUB_TITLE"));
    env.values.set_str(0x33, env.loc.text("TXT_AVA_BROWSER_TITLE"));
    // the player's name as the launcher's file holds it now (the joins carry it)
    crate::game::fe::ava::options::reload(fe);
    if fe.ava.browser.file.is_none() {
        match fe.ava.browser.app_dir.clone() {
            Some(dir) => {
                let loaded = ServersFile::load(&dir);
                if let Some(p) = loaded.problem {
                    fe.note(format!("browser: {p}"));
                    fe.ava.browser.messages.push_back(p);
                }
                fe.ava.browser.file = Some(loaded.file);
            }
            None => fe.note("browser: no app folder named: favourites and recent servers are not kept"),
        }
    }
    if fe.ava.browser.fake.is_none() && fe.ava.browser.refresher.is_none() {
        // resources (net6): the cache the download of a server with resources is looked up in;
        // blocklists (net6c): and the lists a kept manifest's files are looked up in
        let cache = fe.ava.browser.app_dir.as_ref().map(|d| {
            ssx_net_join::resources::CacheView::new(
                d.join(ssx_net_join::resources::CACHE_FOLDER),
                ssx_content::blocklist::Follow::Player(d.clone()),
            )
        });
        match Refresher::start(cache) {
            Ok(r) => fe.ava.browser.refresher = Some(r),
            Err(e) => fe.note(format!("browser: ERROR the worker threads: {e}")),
        }
    }
    sources::start_pings(fe);
    fe.ava.browser.active = true;
    load_tab(fe);
    fe.note(format!("browser: open on {:?} ({} servers)", fe.ava.browser.tab, fe.ava.browser.entries.len()));
    connect::activated(fe, env);
    fe.publish.extend([DP.into(), DP_ROWS.into(), DP_ROWS_INDEX.into(), DP_DETAILS.into(), DP_DROP.into()]);
}

/// The view unloaded: the worker threads end (each after its question under way), the pings, the master's list and the
/// LAN search stop.
pub fn deactivate(fe: &mut FrontEnd) {
    let b = &mut fe.ava.browser;
    b.active = false;
    b.refresher = None;
    b.pinger = None;
    b.master = None;
    b.lan = None;
    // operation (net4b): the icons asked for are not answered any more
    b.icons.forget_asked();
}

/// One FE update while the browser is up: the keyboard's results, the answers, the questions due, the view.
pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    let notes = fe.ava.browser.saver.as_ref().map(saver::ServersWriter::take_notes).unwrap_or_default();
    for n in notes {
        connect::message(fe, n);
    }
    if !fe.ava.browser.active {
        return;
    }
    connect::keyboard_results(fe, env);
    let now = Instant::now();
    let answers = fe.ava.browser.refresher.as_mut().map(Refresher::take).unwrap_or_default();
    for a in answers {
        // operation (net4b)
        if let Reply::Icon(hash, result) = a.reply {
            let note = fe.ava.browser.icons.answered(hash, result);
            fe.note(note);
            fe.ava.browser.dirty = true;
            continue;
        }
        let b = &mut fe.ava.browser;
        let Some(e) = b.entries.iter_mut().find(|e| e.address == a.address) else { continue };
        if a.socket.is_some() {
            e.socket = a.socket;
        }
        // resources (net6): an `/info` answer's download (none for another answer)
        if matches!(a.reply, Reply::Info(_)) {
            e.need = a.need;
            // blocklists (net6c)
            e.blocked = a.blocked;
        }
        match a.reply {
            Reply::Info(Ok((ssx_net_join::browse::query::InfoAnswer::Info(info), _))) => e.state = State::Info(info),
            Reply::Info(Ok((ssx_net_join::browse::query::InfoAnswer::Incompatible { head, why }, _))) => {
                e.state = State::Incompatible { head, why };
            }
            Reply::Info(Err(why)) => e.state = State::Failed(why),
            Reply::Players(Ok(list)) => {
                e.players = Some(list.players);
                e.players_why = None;
            }
            Reply::Players(Err(why)) => {
                e.players = None;
                e.players_why = Some(why);
            }
            Reply::Icon(..) => {}
        }
        b.dirty = true;
    }
    let selected = rows::selected(&fe.ava.browser).map(|e| e.address.clone());
    if sources::update(fe, env, selected.clone(), now) {
        fe.ava.browser.dirty = true;
    }
    // `/info` and `/players`: every row of a small tab (Favourites, Recent, LAN), the selected one of the Internet's
    // (its rows come with the master's fields and the query's), and a row whose query says its info changed
    let internet = fe.ava.browser.tab == Tab::Internet;
    if let Some(r) = fe.ava.browser.refresher.as_mut() {
        for e in fe.ava.browser.entries.iter().filter(|e| !e.fake) {
            let detail = selected.as_ref() == Some(&e.address);
            let changed = sources::info_changed(e);
            if internet && !detail && !changed {
                continue;
            }
            let interval = if detail || changed { Duration::ZERO } else { LIST_INTERVAL };
            r.ask(&e.address, Ask::Info, interval, now);
            if detail || !internet {
                r.ask(&e.address, Ask::Players, if detail { Duration::ZERO } else { LIST_INTERVAL }, now);
            }
            // operation (net4b): the selected server's icon
            if detail {
                fe.ava.browser.icons.ask(r, e, now);
            }
        }
    }
    if fe.ava.browser.dirty {
        rows::rebuild(fe, env);
    }
    connect::show_messages(fe, env);
}

/// The view's actions.
pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    match action {
        "A_AvaBrowserSetup" | "A_AvaBrowserRequestData" | "A_AvaBrowserPage" => rows::action(fe, env, action, param),
        "A_AvaBrowserTab" => {
            let i = TABS.iter().position(|t| t.0 == fe.ava.browser.tab).unwrap_or(0) as i64;
            let step = if param.number < 0.0 { -1 } else { 1 };
            fe.ava.browser.tab = TABS[(i + step).rem_euclid(TABS.len() as i64) as usize].0;
            load_tab(fe);
            fe.note(format!("browser: tab {:?} ({} servers)", fe.ava.browser.tab, fe.ava.browser.entries.len()));
            fe.publish.push(DP.into());
        }
        "A_AvaBrowserRefresh" => {
            sources::refresh(fe, Instant::now());
            if let Some(r) = fe.ava.browser.refresher.as_mut() {
                let now = Instant::now();
                for e in fe.ava.browser.entries.iter().filter(|e| !e.fake) {
                    r.ask(&e.address, Ask::Info, Duration::ZERO, now);
                    r.ask(&e.address, Ask::Players, Duration::ZERO, now);
                }
            }
            fe.note("browser: refresh");
        }
        "A_AvaBrowserFilters" => filters::open(fe, env),
        "A_AvaBrowserBack" => env.nav_events.push(crate::game::fe::ava::hub::OPEN.into()),
        _ => connect::action(fe, env, action, param),
    }
}

// resources (net6)
/// Why the player cannot join `e` for its resources (the row greyed, the connect refused, the details say so):
/// what joining it fetches for certain is over the player's download limit (Options, `multiplayer.md` §10.6). The
/// content itself (the levels' ids over the server's resources) is compared by the join's own check: it needs the
/// server's resources mounted, which only a join does. Or a list the player follows names a file of its resources
/// (known when its manifest is kept from an earlier join: the join's own reason, `multiplayer.md` §9.4).
pub fn resources_refusal(fe: &FrontEnd, loc: &mut Localization, e: &Entry) -> Option<String> {
    // blocklists (net6c)
    if let Some(why) = &e.blocked {
        return Some(loc.format("TXT_AVA_BROWSER_BLOCKED", &[why]));
    }
    let limit = fe.ava.options.settings.resources.download_limit();
    let need = e.need.filter(|n| n.over(limit))?;
    let least = match need {
        ssx_net_join::resources::Need::Exactly(n) | ssx_net_join::resources::Need::Between { least: n, .. } => n,
    };
    Some(loc.format("TXT_AVA_BROWSER_OVER_LIMIT", &[&rows::megabytes(least), &rows::megabytes(limit)]))
}

// title update (tunet1)
/// The title update this game runs, as its start read it (`None`: none applied); the join reads its folder again and
/// checks it against its package before it states it.
pub fn own_title_update() -> Option<ssx_net_proto::TitleUpdate> {
    let set = ssx_assets::content::title_update::active()?;
    let e = set.mounted()?;
    ssx_net_proto::TitleUpdate::new(e.target_version, e.id).ok()
}

/// The game's title update as its join states it ([`ssx_net_join::browse::TitleUpdateSource`]): the set its start
/// mounted (`GameContent::mount_title_update`), its folder checked against its package on the join's thread.
pub fn title_update_source() -> ssx_net_join::browse::TitleUpdateSource {
    Box::new(|| {
        let set = ssx_assets::content::title_update::active();
        let root = ssx_assets::data_roots::title_update();
        let state = ssx_assets::content::title_update::session_state(set.as_deref(), root.as_deref())?;
        state.map(|(version, id)| ssx_net_proto::TitleUpdate::new(version, id).map_err(str::to_string)).transpose()
    })
}

/// The player's words for a join the title updates keep from happening: the server's state against the game's, or the
/// game's own update that cannot be stated.
pub fn title_update_text(loc: &mut Localization, block: &ssx_net_join::browse::TitleUpdateBlock) -> String {
    use ssx_net_join::browse::TitleUpdateBlock;
    match block {
        TitleUpdateBlock::Damaged(_) => loc.text("TXT_AVA_TU_DAMAGED"),
        TitleUpdateBlock::Mismatch(m) => match (&m.server, &m.client) {
            (Some(s), None) => loc.format("TXT_AVA_TU_SERVER_HAS", &[&s.label()]),
            (None, Some(c)) => loc.format("TXT_AVA_TU_SERVER_NONE", &[&c.label()]),
            (s, c) => {
                let none = loc.text("TXT_AVA_TU_NONE");
                let label = |t: &Option<ssx_net_proto::TitleUpdate>| t.map_or_else(|| none.clone(), |t| t.label());
                loc.format("TXT_AVA_TU_OTHER", &[&label(s), &label(c)])
            }
        },
    }
}

/// Why the player cannot join `e` for the title updates (the row greyed, the connect refused, the details say so): the
/// server plays with another state than `own`.
pub fn title_update_refusal(
    loc: &mut Localization,
    e: &Entry,
    own: Option<ssx_net_proto::TitleUpdate>,
) -> Option<String> {
    let server = e.summary()?.title_update;
    let m = ssx_net_proto::TitleUpdateMismatch::of(server, own)?;
    Some(title_update_text(loc, &ssx_net_join::browse::TitleUpdateBlock::Mismatch(m)))
}

/// Why the player cannot join `e`: another title update ([`title_update_refusal`]) or its resources
/// ([`resources_refusal`]).
pub fn join_refusal(fe: &FrontEnd, loc: &mut Localization, e: &Entry) -> Option<String> {
    title_update_refusal(loc, e, own_title_update()).or_else(|| resources_refusal(fe, loc, e))
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization, dp: &str) -> Option<Value> {
    match dp {
        DP => Some(rows::header(fe, cx, loc)),
        DP_ROWS | DP_ROWS_INDEX => Some(rows::build(fe, cx, loc, dp)),
        DP_DETAILS => Some(details::build(fe, cx, loc)),
        DP_DROP => Some(details::drop_panel(fe, cx)),
        DP_WINDOW => {
            Some(crate::game::fe::ava::window_object(cx, fe.ava.browser.view.len(), fe.ava.browser.window.first))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page starts at Internet (the user, 2026-11-08): the default tab, the tab bar's first, and a fresh entry after
    /// another tab was left open.
    #[test]
    fn a_fresh_entry_opens_on_internet() {
        let mut b = Browser::default();
        assert_eq!((b.tab, TABS[0].0), (Tab::Internet, Tab::Internet));
        b.tab = Tab::Favourites;
        b.enter_fresh();
        assert_eq!(b.tab, Tab::Internet);
    }

    // title update (tunet1)
    /// A Localization with the port's strings (`eng_us.json`).
    fn port_strings() -> Localization {
        let strings: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../../../../../assets/fe/strings/eng_us.json")).expect("strings");
        let mut loc = Localization::empty(crate::game::loc::Language::English);
        for (k, v) in strings.iter().filter(|(k, _)| k.starts_with("TXT_AVA_TU_")) {
            loc.add_port_string(k, v).expect("a port string");
        }
        loc
    }

    /// The player's words name both states, in each direction and between two updates; a damaged update has its own.
    #[test]
    fn the_title_update_refusals_say_both_states() {
        use ssx_net_join::browse::TitleUpdateBlock;
        use ssx_net_proto::{TitleUpdate, TitleUpdateMismatch};
        let mut loc = port_strings();
        let (a, b) = (TitleUpdate::new(0x0302, [0xA1; 32]).unwrap(), TitleUpdate::new(0x0102, [0xB2; 32]).unwrap());
        let say = |loc: &mut Localization, server, client| {
            title_update_text(loc, &TitleUpdateBlock::Mismatch(TitleUpdateMismatch { server, client }))
        };
        let has = say(&mut loc, Some(a), None);
        assert!(has.contains("3.02 (a1a1a1a1)") && has.contains("without it"), "{has}");
        let none = say(&mut loc, None, Some(a));
        assert!(none.contains("without a title update") && none.contains("3.02 (a1a1a1a1)"), "{none}");
        let other = say(&mut loc, Some(a), Some(b));
        assert!(other.contains("3.02 (a1a1a1a1)") && other.contains("1.02 (b2b2b2b2)"), "{other}");
        let damaged = title_update_text(&mut loc, &TitleUpdateBlock::Damaged("data/x.lua".into()));
        assert!(damaged.contains("Reinstall"), "{damaged}");
        assert!(loc.missing.is_empty(), "{:?}", loc.missing);
        // the fake list's every sixth server plays with 3.02: refused for a game without it, the others not
        let entries = ssx_net_join::browse::fake::fake_servers(12, &[]);
        let refused: Vec<bool> = entries.iter().map(|e| title_update_refusal(&mut loc, e, None).is_some()).collect();
        assert_eq!(refused.iter().filter(|r| **r).count(), 2, "{refused:?}");
        assert!(refused[5] && refused[11], "{refused:?}");
        let own = entries[5].summary().and_then(|s| s.title_update);
        assert!(title_update_refusal(&mut loc, &entries[5], own).is_none(), "its own update");
        assert!(title_update_refusal(&mut loc, &entries[0], own).is_some(), "an update the server does not play with");
    }
}
