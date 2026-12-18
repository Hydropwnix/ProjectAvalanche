use ssx_content::profile_state::StateValue;
use ssx_content::{ContentId, Kind, PORT_NAMESPACE};

use super::Profile;

pub const ENTRY: &str = "globe_memory";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobeLevel {
    Range,
    Peak,
    Drop,
}

impl GlobeLevel {
    pub fn of_child(level: u32) -> Option<Self> {
        match level {
            0 => Some(GlobeLevel::Range),
            1 => Some(GlobeLevel::Peak),
            2 => Some(GlobeLevel::Drop),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            GlobeLevel::Range => "range",
            GlobeLevel::Peak => "peak",
            GlobeLevel::Drop => "drop",
        }
    }
}

pub fn field(game_mode: i64, level: GlobeLevel) -> Option<String> {
    let mode = match game_mode {
        0 => "explore",
        1 => "world_tour",
        2 => "freeride",
        3 => "global_events",
        _ => return None,
    };
    Some(format!("{mode}_{}", level.name()))
}

fn entry() -> ContentId {
    ContentId::new(PORT_NAMESPACE, Kind::Ui, ENTRY).expect("a valid id")
}

impl Profile {
    pub fn globe_memory(&self, game_mode: i64, level: GlobeLevel) -> Option<u32> {
        match self.mod_state.get(&entry(), &field(game_mode, level)?)? {
            StateValue::Int(i) => u32::try_from(*i).ok().filter(|&k| k != 0),
            _ => None,
        }
    }

    pub fn remember_globe(&mut self, game_mode: i64, level: GlobeLevel, node: u32) -> Result<(), String> {
        let Some(f) = field(game_mode, level).filter(|_| node != 0) else { return Ok(()) };
        if self.globe_memory(game_mode, level) == Some(node) {
            return Ok(());
        }
        let id = entry();
        if self.mod_state.set(&id, &f, StateValue::Int(i64::from(node))) {
            Ok(())
        } else {
            Err(format!("{id}.{f} is not kept: the profile's state beside the save is full"))
        }
    }
}

#[cfg(test)]
mod tests {
    use ssx_content::profile_state::{MAX_ENTRIES, ModState};

    use super::*;

    #[test]
    fn the_globe_memory_is_kept_beside_the_save() {
        let mut p = Profile::new();
        assert_eq!(p.globe_memory(0, GlobeLevel::Drop), None);
        p.remember_globe(0, GlobeLevel::Drop, 0xC145_699A).unwrap();
        p.remember_globe(2, GlobeLevel::Range, 0x8000_0001).unwrap();
        assert_eq!(p.globe_memory(0, GlobeLevel::Drop), Some(0xC145_699A));
        assert_eq!(p.globe_memory(1, GlobeLevel::Drop), None, "another mode");
        assert_eq!(p.globe_memory(0, GlobeLevel::Peak), None, "another level");
        let text = p.state_to_write().write();
        assert!(text.contains("[\"ava:ui/globe_memory\"]"), "{text}");
        assert!(text.contains("explore_drop = 3242551706") && text.contains("freeride_range = 2147483649"), "{text}");
        let back = Profile { mod_state: ModState::parse(text.as_bytes()).unwrap(), ..Profile::new() };
        assert_eq!(back.globe_memory(2, GlobeLevel::Range), Some(0x8000_0001));
        assert!(p.disc_view().mod_state.entries.is_empty(), "the console layout never holds it");
        let mut q = Profile::new();
        q.remember_globe(0, GlobeLevel::Range, 0).unwrap();
        q.remember_globe(4, GlobeLevel::Range, 7).unwrap();
        q.remember_globe(-1, GlobeLevel::Range, 7).unwrap();
        assert!(q.mod_state.entries.is_empty());
        assert_eq!((field(4, GlobeLevel::Drop), GlobeLevel::of_child(3)), (None, None));
    }

    #[test]
    fn a_globe_memory_that_is_no_node_key_is_none() {
        for value in ["true", "\"0x1234\"", "0", "-5", "4294967296", "1.5"] {
            let text = format!("[\"ava:ui/globe_memory\"]\nexplore_peak = {value}\n");
            let Ok(state) = ModState::parse(text.as_bytes()) else { continue };
            let mut p = Profile { mod_state: state, ..Profile::new() };
            assert_eq!(p.globe_memory(0, GlobeLevel::Peak), None, "{value}");
            p.remember_globe(0, GlobeLevel::Peak, 9).unwrap();
            assert_eq!(p.globe_memory(0, GlobeLevel::Peak), Some(9), "{value}: replaced");
        }
        let mut full = Profile::new();
        for i in 0..MAX_ENTRIES {
            assert!(full.mod_state.set(&format!("m:ui/e{i}").parse().unwrap(), "f", StateValue::Bool(true)));
        }
        let err = full.remember_globe(0, GlobeLevel::Range, 5).unwrap_err();
        assert!(err.contains("ava:ui/globe_memory.explore_range is not kept"), "{err}");
        assert_eq!(full.globe_memory(0, GlobeLevel::Range), None);
    }
}
