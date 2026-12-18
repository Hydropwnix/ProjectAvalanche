use std::collections::BTreeMap;

use bevy::prelude::{DetectChanges, Local, Query, Ref, ResMut, info};
use ssx_content::data::{SimContentId, SimRow};
use ssx_content::{ContentHash, Layer};

use crate::render::hooks::runtime::{self, HookState};
use crate::rider::look::LookHook;

pub const UNKNOWN: &str = "unknown";

const SESSION_ROW: &str = "session";

// PORT(choice): a ride's result keeps at most 1 024 look hook rows (a look's hook is one of its package's declared
// shader files, a package sets looks at most 8 times a second, and each `--mod-dev` edit is a hook of its own); past
// that the result's id is "unknown", a result ridden with mods that change the ride, as an id that cannot be worked
// out. The console had no looks.
const MAX_LOOK_ROWS: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResultSimId {
    loaded: Option<String>,
    looks: BTreeMap<String, SimRow>,
    over: bool,
    id: Option<String>,
}

impl ResultSimId {
    pub fn loaded(id: Option<String>) -> Self {
        ResultSimId { id: id.clone(), loaded: id, ..ResultSimId::default() }
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub fn reset(&mut self) {
        *self = ResultSimId::loaded(self.loaded.take());
    }

    pub fn has_look(&self, package: &str, file: &str, hash: u64) -> bool {
        self.over || self.looks.contains_key(&look_row_id(package, file, hash))
    }

    pub fn add_look(&mut self, package: &str, file: &str, hash: u64) -> bool {
        if self.has_look(package, file, hash) {
            return false;
        }
        if self.looks.len() >= MAX_LOOK_ROWS {
            self.over = true;
            self.id = Some(UNKNOWN.into());
            return true;
        }
        let id = look_row_id(package, file, hash);
        let row = SimRow {
            id: id.clone(),
            class: ssx_assets::content::view::rows::VIEW_CLASS.into(),
            hash: ContentHash::of(&hash.to_le_bytes()),
            layer: Layer::ClientMods.source_text(package),
        };
        self.looks.insert(id, row);
        self.id = Some(self.combined());
        true
    }

    fn combined(&self) -> String {
        if self.loaded.as_deref() == Some(UNKNOWN) {
            return UNKNOWN.into();
        }
        let session = SimRow {
            id: SESSION_ROW.into(),
            class: SESSION_ROW.into(),
            hash: ContentHash::of(self.loaded.as_deref().unwrap_or_default().as_bytes()),
            layer: Layer::Base.source_text("ssx"),
        };
        let rows: Vec<SimRow> = std::iter::once(session).chain(self.looks.values().cloned()).collect();
        SimContentId::of(&rows).map_or_else(|_| UNKNOWN.into(), |id| id.to_string())
    }
}

fn look_row_id(package: &str, file: &str, hash: u64) -> String {
    format!("look:{package}:{file}:{hash:016x}")
}

fn draws_vertex_hook(state: Option<HookState>) -> bool {
    matches!(state, Some(HookState::Ready { accepted, .. }) if accepted.vertex.is_some())
}

fn add_drawn<'a>(
    id: &mut ResultSimId,
    looks: impl IntoIterator<Item = &'a LookHook>,
    state: impl Fn(u64) -> Option<HookState>,
) -> usize {
    let mut added = 0;
    for hook in looks {
        if id.has_look(&hook.package, &hook.file, hook.hash) || !draws_vertex_hook(state(hook.hash)) {
            continue;
        }
        if id.add_look(&hook.package, &hook.file, hook.hash) {
            added += 1;
            info!(
                "ride: {}'s look hook {} moves the rider's vertices (view): the result's sim content id {}",
                hook.package,
                hook.file,
                id.id().unwrap_or_default()
            );
        }
    }
    added
}

pub(super) fn look_vertex_rows(
    mut seen: Local<(u64, Option<u32>)>,
    ride: Option<ResMut<super::Ride>>,
    looks: Query<Ref<LookHook>>,
) {
    let Some(mut ride) = ride else { return };
    if ride.live.is_some() {
        return;
    }
    let now = runtime::settled();
    let mut fresh = std::mem::replace(&mut seen.0, now) != now || ride.is_added();
    let run = ride.run();
    if seen.1 != Some(run) {
        if seen.1.is_some() && !ride.is_added() {
            ride.sim_content_id.reset();
        }
        seen.1 = Some(run);
        fresh = true;
    }
    let looks: Vec<&LookHook> = looks.iter().filter(|hook| fresh || hook.is_changed()).map(Ref::into_inner).collect();
    if !looks.is_empty() {
        add_drawn(&mut ride.sim_content_id, looks, runtime::state);
    }
}

#[cfg(test)]
mod tests;
