use ssx_net_proto::InstanceState;

use super::{Instance, Progress};
use crate::round::{Role, Run};

// PORT(choice): a player chooses to watch or to ride. Watching begins at once: a run under way is given up and stays in
// the standings as one of a rider who left. Riding begins at once in freeride and while the next round gathers its
// riders; with a round's start set, everyone who is not one of its riders watches it to its end. The original has no
// spectator.
impl Instance {
    /// The player's choice; whether its part in the instance is another now.
    pub fn watch(&mut self, rider: u16, on: bool) -> bool {
        let Some(m) = self.members.get_mut(&rider) else { return false };
        m.watches = on;
        if on {
            if m.role == Role::Spectator {
                return false;
            }
            if let Some(c) = self.cycle.as_mut() {
                c.left(rider, m);
            }
            (m.role, m.gave_up, m.run) = (Role::Spectator, true, Run::default());
            (m.frozen, m.rerun, m.rerun_waits) = (false, None, false);
            if let Progress::Ready(a) = m.progress {
                m.progress = Progress::Loaded(a);
            }
            return true;
        }
        let gathers = matches!(self.state, InstanceState::Lobby | InstanceState::Loading);
        if m.role == Role::Rider || (self.cycle.is_some() && !gathers) {
            return false;
        }
        (m.role, m.gave_up) = (Role::Rider, false);
        true
    }

    pub fn watches(&self, rider: u16) -> bool {
        self.members.get(&rider).is_some_and(|m| m.watches)
    }
}
