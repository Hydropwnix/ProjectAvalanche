pub mod provider;
mod spec;
mod step;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use ssx_content::menu::{Event, Menu, Value};

use super::Draw;
use crate::host::events::Callback;

pub(crate) use spec::parse;

pub const MAX_QUEUE: usize = 256;
// PORT(choice): a package's `ui.menu` takes effect in the game at most every 0.25 s (later calls in that time are
// kept and sent together), so a package rebuilding a large menu every frame cannot make the front end check every
// menu every frame; the console has no packages' menus.
pub const MENU_EVERY: Duration = Duration::from_millis(250);

pub const PAD_INPUTS: &[&str] = &["keyboard", "pad"];
pub const PAD_KINDS: &[&str] = &["none", "xbox", "playstation", "nintendo", "other"];
pub const GLOBE_LEVELS: &[&str] = &["world", "range", "peak", "drop"];

#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub events: Vec<Event>,
    pub shown: Option<(String, String)>,
    pub canvases: Vec<CanvasView>,
    pub pad: PadView,
    pub globe: Option<&'static str>,
    pub resend: bool,
    pub providers: provider::ProviderFrame,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CanvasView {
    pub package: String,
    pub page: String,
    pub row: String,
    pub width: f32,
    pub height: f32,
    pub focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadView {
    pub input: &'static str,
    pub kind: &'static str,
}

impl Default for PadView {
    fn default() -> Self {
        PadView { input: PAD_INPUTS[0], kind: PAD_KINDS[0] }
    }
}

#[derive(Clone, Debug, Default)]
pub struct UiOrders {
    pub menus: Option<Vec<MenuOrder>>,
    pub values: Vec<ValueOrder>,
    pub open: Vec<(String, String)>,
    pub close: Vec<String>,
    pub canvases: Vec<CanvasDraws>,
    pub providers: Vec<provider::ProviderOrder>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuOrder {
    pub package: String,
    pub title: String,
    pub about: String,
    pub menu: Option<Menu>,
    /// Left out of the Options > Mods list (`ui.hideFromMods`).
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ValueOrder {
    pub package: String,
    pub page: String,
    pub row: String,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasDraws {
    pub package: String,
    pub page: String,
    pub row: String,
    pub draws: Vec<Draw>,
}

pub(crate) type RowKey = (String, String);

#[derive(Clone, Default)]
pub(crate) struct Calls {
    pub get: Option<Callback>,
    pub set: Option<Callback>,
    pub run: Option<Callback>,
    pub pick: Option<Callback>,
    pub draw: Option<Callback>,
}

impl Calls {
    fn is_empty(&self) -> bool {
        [&self.get, &self.set, &self.run, &self.pick, &self.draw].iter().all(|c| c.is_none())
    }
}

pub(crate) struct PackageMenu {
    pub menu: Menu,
    pub titled: bool,
    pub calls: BTreeMap<RowKey, Calls>,
    pub refused: BTreeMap<RowKey, String>,
}

#[derive(Default)]
pub(crate) struct UiState {
    pub menus: BTreeMap<String, PackageMenu>,
    /// The packages left out of the Mods list (`ui.hideFromMods`).
    pub hidden: BTreeSet<String>,
    pub changed: bool,
    pub sent_at: Option<Duration>,
    pub sent_pages: BTreeSet<String>,
    pub queue: VecDeque<Event>,
    pub dropped: u64,
    pub refresh: BTreeSet<String>,
    pub next_get: usize,
    pub providers: provider::ProviderState,
}

pub fn shown_of(r: &ssx_content::manifest::Resource) -> (String, String) {
    use ssx_content::menu::limits;
    let clean = |s: &str, max: usize| -> String {
        s.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).take(max).collect()
    };
    let title = clean(if r.title.trim().is_empty() { &r.name } else { &r.title }, limits::TITLE).replace('\n', " ");
    let by = match r.authors.is_empty() {
        true => r.version.to_string(),
        false => format!("{} · {}", r.version, r.authors.join(", ")),
    };
    let mut lines = vec![clean(&by, limits::LABEL).replace('\n', " ")];
    lines.extend(
        r.description
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(limits::DESCRIPTION_LINES - 1)
            .map(|l| clean(l, limits::LABEL)),
    );
    let about = clean(&lines.join("\n"), limits::DESCRIPTION);
    (title, about)
}

impl UiState {
    pub(crate) fn forget(&mut self, package: &str) {
        if self.menus.remove(package).is_some() {
            self.changed = true;
        }
        self.queue.retain(|e| e.package() != package);
        self.refresh.remove(package);
        self.providers.forget(package);
    }
}
