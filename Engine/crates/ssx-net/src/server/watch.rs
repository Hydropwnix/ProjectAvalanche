//! What the players say of themselves beside the control messages (`ssx_net_proto::watch`): a choice to watch or to ride
//! goes to the player's instance, a rider's level to every other client that told its own.
// Docs/architecture/net-protocol.md §36

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_time::{Real, Time};
use ssx_net_proto::watch::{self, Said};

use super::instance::{Instances, Listening, PlacedIn};
use super::relay::RiderLink;
use super::scripts::{Bucket, ScriptLink};
use super::validation::{Input, ValidationInbox};

// PORT(choice): a player's choices are taken once a second, four at once: each may give up a run and is told to every
// client. The newest of those that come faster waits its turn, so the player ends as what it chose last. The original
// has no spectator.
const CHOICES: (f64, f64) = (1.0, 4.0);
// PORT(choice): the levels go out once a second at most, however often the players' change: 64 clients of 64 riders are
// then 64 lists of 250 bytes a second. The original has no server.
const LEVELS_EVERY: Duration = Duration::from_secs(1);

/// What the player of a link said last.
#[derive(Component, Debug)]
pub(super) struct Heard {
    /// Its choice, until it is taken.
    choice: Option<bool>,
    choices: Bucket,
    /// Its rider's level; the outer none: it never told one, and does not know the levels' event.
    level: Option<Option<u8>>,
}

impl Default for Heard {
    fn default() -> Self {
        Self { choice: None, choices: Bucket::new(CHOICES.0, CHOICES.1), level: None }
    }
}

impl Heard {
    pub fn hear(&mut self, said: Said) {
        match said {
            Said::Watch(on) => self.choice = Some(on),
            Said::Level(level) => self.level = Some(level),
        }
    }
}

/// The choices of this frame, and those that waited.
pub(super) fn take_choices(
    mut links: Query<(&RiderLink, &PlacedIn, &mut Heard), Listening>,
    (instances, mut validation): (Option<ResMut<Instances>>, Option<ResMut<ValidationInbox>>),
    time: Res<Time<Real>>,
) {
    let Some(mut instances) = instances else { return };
    for (rider, placed, mut heard) in &mut links {
        if heard.choice.is_none() || !heard.choices.take(time.elapsed(), 1.0) {
            continue;
        }
        let Some(on) = heard.choice.take() else { continue };
        let rider = rider.rider().0;
        let Some(s) = instances.by_id_mut(placed.0) else { continue };
        // (a run given up is no longer checked)
        if s.instance.watch(rider, on)
            && on
            && let Some(inbox) = validation.as_deref_mut()
        {
            inbox.0.push(Input::Gone { rider });
        }
    }
}

/// The levels as they were last sent.
#[derive(Resource, Default)]
pub(super) struct Levels {
    sent: BTreeMap<u16, u8>,
    at: Option<Duration>,
}

/// The riders' levels, whole, when one is another now, and to a client that has none of them yet.
pub(super) fn share_levels(
    mut links: Query<(&RiderLink, &Heard, &mut ScriptLink), Listening>,
    mut levels: ResMut<Levels>,
    time: Res<Time<Real>>,
) {
    let now = time.elapsed();
    if levels.at.is_some_and(|at| now.saturating_sub(at) < LEVELS_EVERY) {
        return;
    }
    levels.at = Some(now);
    let of: BTreeMap<u16, u8> = links.iter().filter_map(|(r, h, _)| Some((r.rider().0, h.level??))).collect();
    let changed = of != levels.sent;
    let mut item: Option<Arc<[u8]>> = None;
    for (_, heard, mut link) in &mut links {
        if heard.level.is_none() || (link.has_levels && !changed) {
            continue;
        }
        if item.is_none() {
            item = watch::levels(&of).encode().ok().map(Into::into);
        }
        let Some(bytes) = &item else { return };
        // (a full queue: again with the next second's)
        link.has_levels = link.queue(Arc::clone(bytes), 0, now).is_ok();
    }
    levels.sent = of;
}
