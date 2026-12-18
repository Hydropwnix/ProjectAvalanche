mod anchor;
pub mod clips;
#[cfg(test)]
mod tests;

use ssx_content::{ContentId, Kind};

use crate::display::{InstanceId, Player};
use crate::library::{Library, MovieId};

pub use anchor::{AnchorState, ClipKind, Focus, Transition, read};
pub use ssx_content::ui::anchor::{FOCUS, MAX_PATH_BYTES, MAX_SEGMENT_BYTES, MAX_SEGMENTS, Segment, parse_path};

const MAX_VISITS: usize = 50_000;

pub fn movie_of(lib: &Library, id: &ContentId) -> Option<MovieId> {
    if id.kind() != Kind::Ui {
        return None;
    }
    let ns = id.namespace();
    let rel = if ns == ssx_content::BASE_NAMESPACE || ns == ssx_content::PORT_NAMESPACE {
        format!("{}.gfx", id.path())
    } else {
        format!("mods/{ns}/{}.gfx", id.path())
    };
    lib.movie_by_path(&rel)
}

pub fn roots(player: &Player, movie: MovieId) -> Vec<InstanceId> {
    let mut out = Vec::new();
    let mut stack: Vec<InstanceId> = player.levels.values().rev().copied().collect();
    let mut visits = 0;
    while let Some(id) = stack.pop() {
        visits += 1;
        if visits > MAX_VISITS {
            break;
        }
        let Some(inst) = player.get(id) else { continue };
        if inst.movie == movie && inst.character.is_none() && inst.placed_frame.is_none() {
            out.push(id);
            continue;
        }
        for (_, c) in player.children(id).into_iter().rev() {
            stack.push(c);
        }
    }
    out
}

impl crate::game::GameUi {
    pub fn screen_transition(&self, player: &Player, root: InstanceId) -> Transition {
        let Some(name) = player.get(root).map(|i| i.name.as_str()) else { return Transition::Shown };
        match &self.nav_wait {
            Some(crate::game::NavWait::Exit { view, .. }) if view == name => Transition::Leaving,
            _ if self.loading_view_names().contains(&name) => Transition::Entering,
            _ => Transition::Shown,
        }
    }

    pub fn anchor(
        &self,
        vm: &mut crate::avm1::Vm,
        lib: &mut Library,
        player: &mut Player,
        movie: &ContentId,
        path: &str,
    ) -> Result<AnchorState, String> {
        let segs = parse_path(path)?;
        let m = movie_of(lib, movie).ok_or("the movie is not loaded")?;
        let root = *roots(player, m).first().ok_or("the screen is not on the display list")?;
        let mut cx = vm.ctx(lib, player);
        let mut state = read(&mut cx, root, &segs)?;
        state.transition = self.screen_transition(cx.player, root);
        Ok(state)
    }
}
