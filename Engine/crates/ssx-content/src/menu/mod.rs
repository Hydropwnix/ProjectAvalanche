mod check;
mod event;
mod number;
#[cfg(test)]
mod tests;

use std::fmt;

pub use event::{CanvasKey, Edit, Event, InputKind};
pub use number::{number_text, parse_number, stepped};
pub type Picture = crate::live::ImageRef;

pub const SETTINGS_PAGE: &str = "_settings";
pub const CONTROLS_PAGE: &str = "_controls";

// PORT(choice): a package's menu is capped (128 menus, 32 pages of 128 rows, 64 choices, 8 tabs, 10 000 items, 16
// places open, 64-character titles and labels, 256-character descriptions of 4 lines, 6 decimals, 1 000 000 steps,
// bounds within ±2^53, 32 swatches, canvases of 1 to 6 rows) far above what a settings page holds and below what a
// frame lays out; the console has no mods.
pub mod limits {
    pub const MENUS: usize = 128;
    pub const PAGES: usize = 32;
    pub const ROWS: usize = 128;
    pub const CHOICES: usize = 64;
    pub const TABS: usize = 8;
    pub const ITEMS: usize = 10_000;
    pub const STACK: usize = 16;
    pub const ID: usize = 64;
    pub const TITLE: usize = 64;
    pub const SUBTITLE: usize = 128;
    pub const LABEL: usize = 64;
    pub const VALUE: usize = 64;
    pub const DESCRIPTION: usize = 256;
    pub const DESCRIPTION_LINES: usize = 4;
    pub const TEXT: usize = 256;
    pub const DECIMALS: u8 = 6;
    pub const STEPS: f64 = 1_000_000.0;
    pub const MAGNITUDE: f64 = crate::manifest::settings_ui::MAX_NUMBER;
    pub const SWATCHES: usize = 32;
    pub const CANVAS_ROWS: u8 = 6;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub at: String,
    pub why: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.at.is_empty() { f.write_str(&self.why) } else { write!(f, "{}: {}", self.at, self.why) }
    }
}

impl std::error::Error for Refusal {}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menu {
    pub package: String,
    pub title: String,
    pub description: String,
    pub pages: Vec<Page>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
    pub picture: Option<Picture>,
    pub input: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Header,
    Label { value: String },
    Action { confirm: Option<String> },
    Toggle { on: bool },
    Choice { values: Vec<String>, index: usize },
    Slider { min: f64, max: f64, step: f64, value: f64, text: Option<String> },
    Number { min: f64, max: f64, step: f64, decimals: u8, value: f64 },
    Text { value: String, max_len: usize },
    Page { target: String },
    List { tabs: Vec<Tab>, search: bool, tiles: bool },
    Colour { value: u32, swatches: Vec<u32>, wheel: bool },
    Canvas { rows: u8 },
    Binding,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub id: String,
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub value: String,
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Index(usize),
    Number(f64),
    Text(String),
    SliderText(Option<String>),
    Tabs(Vec<Tab>),
    Colour(u32),
}
