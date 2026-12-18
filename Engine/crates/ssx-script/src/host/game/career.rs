use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use ssx_content::ContentId;
use ssx_content::item::ItemId;
use ssx_content::rules::SessionRules;

use super::GameState;
use crate::host::ScriptHost;
use crate::host::call::{Dispatch, dispatch};
use crate::value::NetValue;

#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    Content(ContentId),
    Item(ItemId),
    Generated(ssx_content::item::generated::GeneratedId),
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Named::Content(id) => id.fmt(f),
            Named::Item(id) => id.fmt(f),
            Named::Generated(id) => id.fmt(f),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CareerOp {
    SetCredits(i64),
    AddCredits(i64),
    SetRiderXp { rider: Option<ContentId>, xp: i64 },
    SetRiderLevel { rider: Option<ContentId>, level: i64 },
    Grant(Named),
    Remove(Named),
    Equip { item: Named, slot: i64 },
    Buy(Named),
    Sell(Named),
    BuyLevel { rider: Option<ContentId> },
    CreateItem(Box<super::items::ItemSpec>),
    UpdateItem(Box<super::items::ItemUpdate>),
    RemoveMade(ItemId),
    OfferItem(ItemId),
    Restock(Vec<super::items::RestockRequest>),
}

impl CareerOp {
    pub fn name(&self) -> &'static str {
        match self {
            CareerOp::SetCredits(_) => "career.setCredits",
            CareerOp::AddCredits(_) => "career.addCredits",
            CareerOp::SetRiderXp { .. } => "career.setRiderXp",
            CareerOp::SetRiderLevel { .. } => "career.setRiderLevel",
            CareerOp::Grant(_) => "career.grantItem",
            CareerOp::Remove(_) => "career.removeItem",
            CareerOp::Equip { .. } => "career.equip",
            CareerOp::Buy(_) => "career.buy",
            CareerOp::Sell(_) => "career.sell",
            CareerOp::BuyLevel { .. } => "career.buyLevel",
            CareerOp::CreateItem(_) => "items.create",
            CareerOp::UpdateItem(_) => "items.update",
            CareerOp::RemoveMade(_) => "items.remove",
            CareerOp::OfferItem(_) => "items.offer",
            CareerOp::Restock(_) => "items.restock",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CareerOrder {
    pub package: String,
    pub id: u64,
    pub op: CareerOp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CareerDone {
    pub package: String,
    pub id: u64,
    pub ok: bool,
    pub value: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CareerOrders {
    pub writes: Vec<CareerOrder>,
    pub rules: Option<SessionRules>,
}

// PORT(choice): a package gives at most 20 profile writes and 20 switch changes a second (a menu's presses are a few a
// second; a loop cannot queue thousands of front-end writes for one frame); a write past it is refused with its reason.
// The console had no scripts.
pub const PER_SECOND: usize = 20;
pub const MAX_RAISED: usize = 256;
pub const MAX_REASON: usize = 256;

#[derive(Default)]
pub struct CareerState {
    next_id: u64,
    pub(crate) rules: SessionRules,
    window: BTreeMap<(String, bool), VecDeque<Duration>>,
    waiting: VecDeque<CareerDone>,
    pub(crate) items: super::items::ItemsWindow,
}

impl CareerState {
    pub(crate) fn take(&mut self, package: &str, rules: bool, now: Duration) -> Result<(), String> {
        let q = self.window.entry((package.to_string(), rules)).or_default();
        while q.front().is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1)) {
            q.pop_front();
        }
        if q.len() >= PER_SECOND {
            let what = if rules { "rule changes" } else { "profile writes" };
            return Err(format!("at most {PER_SECOND} {what} a second per package"));
        }
        q.push_back(now);
        Ok(())
    }

    pub(crate) fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

pub(crate) fn package_stopped(game: &mut GameState, name: &str) {
    game.orders.career.writes.retain(|o| o.package != name);
    game.career.window.retain(|(p, _), _| p != name);
    game.career.items.forget(name);
    game.career.waiting.retain(|d| d.package != name);
    if game.career.rules.drop_package(name) {
        game.orders.career.rules = Some(game.career.rules.clone());
    }
}

fn text(s: &str) -> NetValue {
    NetValue::String(crate::env::cap(s, MAX_REASON).into_bytes())
}

impl ScriptHost {
    pub(crate) fn career_results(&self) {
        let raised: Vec<(CareerDone, crate::value::ElementId)> = {
            let mut w = self.shared.lock();
            let new = std::mem::take(&mut w.game.frame.career);
            w.game.career.waiting.extend(new);
            let n = w.game.career.waiting.len().min(MAX_RAISED);
            let list: Vec<CareerDone> = w.game.career.waiting.drain(..n).collect();
            list.into_iter().filter_map(|d| w.running(&d.package).map(|p| p.root).map(|r| (d, r))).collect()
        };
        for (d, root) in raised {
            let args = [
                NetValue::Number(d.id as f64),
                NetValue::Bool(d.ok),
                d.value.map_or(NetValue::Nil, |v| NetValue::Number(v as f64)),
                d.reason.as_deref().map_or(NetValue::Nil, text),
            ];
            let e = Dispatch {
                name: "onClientCareerResult",
                source: root,
                args: &args,
                only: Some(&d.package),
                client: None,
            };
            let _ = dispatch(&self.shared, &e);
            self.settle();
        }
    }
}
