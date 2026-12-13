use std::collections::BTreeMap;
use std::sync::Arc;

use ssx_script::host::game::reads::{HIDDEN_FIELDS, HudView, MAX_ENTRIES, MAX_TEXT, Tier, tier};
use ssx_script::value::NetValue;
use ssx_ui::game::GameUi;
use ssx_ui::game::plain::Plain;
use ssx_ui::game::value_names::UI_VALUE_NAMES;
use ssx_ui::game::values::UiValues;

#[derive(Default)]
pub(super) struct HudRead {
    view: Option<Arc<HudView>>,
    seen: Option<(u64, u64)>,
}

impl HudRead {
    pub(super) fn view(&self) -> Option<Arc<HudView>> {
        self.view.clone()
    }

    pub(super) fn observe(&mut self, ui: &GameUi) {
        let seen = (ui.values.writes(), ui.published.serial());
        if self.seen == Some(seen) && self.view.is_some() {
            return;
        }
        self.view = Some(Arc::new(view_of(&ui.values, ui.published.objects())));
        self.seen = Some(seen);
    }
}

pub(super) fn view_of<'a>(values: &UiValues, objects: impl Iterator<Item = (&'static str, &'a Plain)>) -> HudView {
    let values = values
        .slots()
        .filter(|&(id, _)| UiValues::name(id).is_some_and(|n| tier(n) != Tier::Never))
        .map(|(id, v)| (id, net(&v.plain())))
        .collect();
    let objects: BTreeMap<_, _> = objects.map(|(n, p)| (n, net(p))).collect();
    HudView { names: UI_VALUE_NAMES, values, objects }
}

pub(super) fn net(p: &Plain) -> NetValue {
    match p {
        Plain::Bool(b) => NetValue::Bool(*b),
        Plain::Num(n) => NetValue::Number(if n.is_finite() { *n } else { 0.0 }),
        Plain::Str(s) => NetValue::String(cut(s).as_bytes().to_vec()),
        Plain::List(items) => NetValue::Table(
            items
                .iter()
                .take(MAX_ENTRIES)
                .enumerate()
                .map(|(i, v)| (NetValue::Number((i + 1) as f64), net(v)))
                .collect(),
        ),
        Plain::Record(fields) => NetValue::Table(
            fields
                .iter()
                .filter(|(k, _)| !HIDDEN_FIELDS.contains(k))
                .take(MAX_ENTRIES)
                .map(|(k, v)| (NetValue::String(k.as_bytes().to_vec()), net(v)))
                .collect(),
        ),
    }
}

fn cut(s: &str) -> &str {
    if s.len() <= MAX_TEXT {
        return s;
    }
    let end = (0..=MAX_TEXT).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
    &s[..end]
}
