use std::collections::VecDeque;

use ssx_net_proto::scene::{SceneField, SceneValue};
use ssx_net_proto::{Answer, InstanceState, Ordered, StandingState};

use super::{Instance, Progress};
use crate::round::{Role, Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    Free,
    Rerun { round: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldRefusal(pub String);

impl std::fmt::Display for WorldRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn refused<T>(why: impl Into<String>) -> Result<T, WorldRefusal> {
    Err(WorldRefusal(why.into()))
}

impl Instance {
    fn run_under_way(&self, rider: u16) -> bool {
        let Some(m) = self.members.get(&rider) else { return false };
        self.cycle.is_some()
            && m.role == Role::Rider
            && match self.state {
                InstanceState::Countdown => true,
                InstanceState::Running => m.run.state.is_some() && !m.run.over(),
                _ => false,
            }
    }

    pub fn place(&mut self, rider: u16, at_start: bool) -> Result<Placed, WorldRefusal> {
        let Some(m) = self.members.get(&rider) else { return refused("the player is not in the instance") };
        if !matches!(m.progress, Progress::Loaded(_) | Progress::Ready(_)) {
            return refused(format!("the player's level is not up (it is {})", m.progress.name()));
        }
        if !self.run_under_way(rider) {
            return Ok(Placed::Free);
        }
        let round = self.round();
        if self.state == InstanceState::Countdown {
            return refused(format!(
                "round {round}'s countdown: its riders wait at their start for the round's GO (respawnRider restarts a \
                 run under way at its start)"
            ));
        }
        if !at_start {
            return refused(format!(
                "the rider's run of round {round} is under way: a round's run is a run of the drop from its start (the \
                 validation checks it there; respawnRider restarts it at its start)"
            ));
        }
        let Some(m) = self.members.get_mut(&rider) else { return refused("the player is not in the instance") };
        m.run = Run { state: Some(StandingState::Racing), ..Run::default() };
        (m.rerun, m.rerun_waits) = (None, true);
        if let Progress::Ready(a) = m.progress {
            m.progress = Progress::Loaded(a);
        }
        if let Some(c) = self.cycle.as_mut() {
            c.rows_changed = true;
        }
        Ok(Placed::Rerun { round })
    }

    pub fn reruns(&self) -> impl Iterator<Item = (u16, u32)> + '_ {
        self.members.iter().filter_map(|(r, m)| Some((*r, m.rerun?)))
    }

    pub fn freeze(&mut self, rider: u16, frozen: bool) -> Result<bool, WorldRefusal> {
        let Some(m) = self.members.get_mut(&rider) else { return refused("the player is not in the instance") };
        if matches!(m.progress, Progress::Joined | Progress::Away) {
            return refused(format!("the player rides no level (it is {})", m.progress.name()));
        }
        let changed = m.frozen != frozen;
        m.frozen = frozen;
        Ok(changed)
    }

    pub fn may_change_character(&self, rider: u16) -> Result<(), WorldRefusal> {
        let Some(m) = self.members.get(&rider) else { return refused("the player is not in the instance") };
        if matches!(m.progress, Progress::Joined | Progress::Away) {
            return refused(format!("the player rides no level (it is {})", m.progress.name()));
        }
        if self.run_under_way(rider) {
            return refused(format!(
                "the rider's run of round {} is under way (a character is set at a launch: after its run)",
                self.round()
            ));
        }
        Ok(())
    }

    pub fn start_countdown(&mut self, round: u16, now: u32) -> Result<(), WorldRefusal> {
        let state = self.state;
        let present = self.members.values().filter(|m| m.progress != Progress::Away).count();
        let current = self.round();
        let Some(c) = self.cycle.as_mut() else { return refused("a freeride has no rounds") };
        if current != round {
            return refused(format!("round {round} is not the instance's (it is on round {current})"));
        }
        if c.stop.is_some() {
            return refused("the server is stopping: no round forms");
        }
        if !c.rules_ready {
            return refused("the level's rules are not loaded yet");
        }
        match state {
            InstanceState::Lobby if present == 0 => refused("no player is present"),
            InstanceState::Lobby | InstanceState::Loading => {
                c.forced = Some(now);
                Ok(())
            }
            s => refused(format!("the round is past its lobby and loading (the instance is in its {})", s.name())),
        }
    }

    pub fn scene(&self) -> &ssx_net_proto::scene::Scene {
        &self.scene
    }

    pub fn set_scene(&mut self, package: &str, value: SceneValue) -> Result<(), WorldRefusal> {
        self.scene.set(package, value).map_err(|e| WorldRefusal(e.to_string()))
    }

    pub fn clear_scene(&mut self, package: &str, field: SceneField, blend: f32) -> bool {
        self.scene.clear(package, field, blend)
    }

    pub fn withdraw_scene(&mut self, package: &str) -> bool {
        self.scene.withdraw(package)
    }

    pub fn frozen(&self, rider: u16) -> bool {
        self.members.get(&rider).is_some_and(|m| m.frozen)
    }

    pub fn run_start(&self, rider: u16) -> Option<u32> {
        match self.members.get(&rider) {
            Some(m) if m.rerun_waits => None,
            m => m.and_then(|m| m.rerun).or_else(|| self.start_tick()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Unanswered<T> {
    waiting: VecDeque<(Ordered, T)>,
}

impl<T> Default for Unanswered<T> {
    fn default() -> Self {
        Self { waiting: VecDeque::new() }
    }
}

// PORT(choice): 16, sixteen orders of one client within its round trip (the host lets the packages give 32 rider orders
// a second together, `RIDER_PER_SECOND_ALL` of `ssx_script::host::server::world`); the console had no scripts.
pub const MAX_UNANSWERED: usize = 16;

// PORT(choice): twice the scripts' bound, room for a move of every instance a package took down while the scripts'
// orders wait; the console had no scripts.
pub const MAX_UNANSWERED_FORCED: usize = 2 * MAX_UNANSWERED;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerRefusal(pub String);

impl<T> Unanswered<T> {
    pub fn has_room(&self) -> Result<(), WorldRefusal> {
        if self.waiting.len() >= MAX_UNANSWERED {
            return refused(format!(
                "the player's client has not answered its last {MAX_UNANSWERED} orders (the newest wait for it)"
            ));
        }
        Ok(())
    }

    pub fn has_forced_room(&self) -> Result<(), WorldRefusal> {
        if self.waiting.len() >= MAX_UNANSWERED_FORCED {
            return refused(format!("the player's client has not answered its last {MAX_UNANSWERED_FORCED} orders"));
        }
        Ok(())
    }

    pub fn push(&mut self, order: Ordered, item: T) -> Result<(), T> {
        if self.waiting.len() >= MAX_UNANSWERED_FORCED {
            return Err(item);
        }
        self.waiting.push_back((order, item));
        Ok(())
    }

    pub fn answer(&mut self, answer: &Answer) -> Result<T, AnswerRefusal> {
        match self.waiting.pop_front() {
            None => Err(AnswerRefusal(format!("an answer to a {} while no order waits for one", answer.order.name()))),
            Some((o, t)) if o == answer.order => Ok(t),
            Some((o, t)) => {
                self.waiting.push_front((o, t));
                Err(AnswerRefusal(format!(
                    "an answer to a {} while its {} waits for one",
                    answer.order.name(),
                    o.name()
                )))
            }
        }
    }

    pub fn take_all(&mut self) -> impl Iterator<Item = (Ordered, T)> + '_ {
        self.waiting.drain(..)
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

#[cfg(test)]
mod tests;
