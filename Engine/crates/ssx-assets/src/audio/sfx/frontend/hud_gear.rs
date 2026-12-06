use super::{CSIS_EVENTS, SfxEngine, state};
use crate::sfx_game::Vignettes;

pub const BOOST_BAR_FULL: usize = 72;
pub const GAS: usize = 99;
pub const GAS_STOP: usize = 100;
pub const ICE: usize = 112;
pub const ICE_STOP: usize = 113;
pub const OXYGEN: usize = 138;
pub const OXYGEN_STOP: usize = 139;

pub const OXYGEN_LEVEL: (u32, &str) = (0x004D_35D8, "OxygenLevel");
pub const ICE_LEVEL: (u32, &str) = (0x004D_355C, "IceLevel");
pub const HEALTH_LEVEL: (u32, &str) = (0x004D_39D8, "Physical_Health_Level");

#[derive(Clone, Debug, PartialEq)]
pub struct HudGear {
    pub levels: [i32; 3],
    oxygen_loop: bool,
    ice_loop: bool,
    race: bool,
    riding: bool,
    dead: bool,
    gas_loop: bool,
    use_requested: bool,
    oxygen_worn: bool,
    tank: f32,
    tricky_latch: bool,
}

impl Default for HudGear {
    fn default() -> Self {
        Self {
            levels: [100; 3],
            oxygen_loop: false,
            ice_loop: false,
            race: false,
            riding: false,
            dead: false,
            gas_loop: false,
            use_requested: false,
            oxygen_worn: false,
            tank: 1.0,
            tricky_latch: false,
        }
    }
}

fn fctiwz(x: f32) -> i32 {
    if x.is_nan() { i32::MIN } else { x as i32 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Start,
    Stop,
}

impl HudGear {
    pub fn race_start(&mut self, oxygen_worn: bool) {
        self.race = true;
        self.oxygen_worn = oxygen_worn;
    }

    pub fn race_over(&mut self) {
        self.race = false;
    }

    pub fn frame_message(&mut self, v: &Vignettes, tank: f32, use_requested: bool) {
        self.levels = [v.oxygen, v.temperature, v.health].map(|x| fctiwz(x * 100.0));
        self.use_requested = use_requested;
        self.tank = tank;
    }

    fn flags(&mut self, flags: u32) -> bool {
        self.dead = flags >> 19 & 1 != 0;
        if flags >> 4 & 1 != 0 {
            if flags >> 18 & 1 == 0 && !self.tricky_latch {
                self.tricky_latch = true;
                return true;
            }
        } else {
            self.tricky_latch = false;
        }
        false
    }

    fn transitions(&mut self, game_state: i32) -> Vec<usize> {
        let mut out = Vec::new();
        let (race, riding, dead) = (self.race, self.riding, self.dead);
        let mut lp =
            |on: &mut bool, level: i32, start: usize, stop: usize| match loop_edge(*on, race, riding, dead, level) {
                Some(Edge::Start) => {
                    *on = true;
                    out.push(start);
                }
                Some(Edge::Stop) => {
                    *on = false;
                    out.push(stop);
                }
                None => {}
            };
        lp(&mut self.oxygen_loop, self.levels[0], OXYGEN, OXYGEN_STOP);
        lp(&mut self.ice_loop, self.levels[1], ICE, ICE_STOP);
        if self.oxygen_worn {
            if !self.gas_loop {
                if riding && race && self.tank > 0.0 && self.use_requested {
                    self.gas_loop = true;
                    out.push(GAS);
                }
            } else if !(race && riding && self.use_requested && self.tank != 0.0) {
                self.gas_loop = false;
                out.push(GAS_STOP);
            }
        }
        self.riding = (state::RACE..=state::SURVIVE).contains(&game_state);
        out
    }
}

fn loop_edge(on: bool, race: bool, riding: bool, dead: bool, level: i32) -> Option<Edge> {
    if !on {
        (race && (10..100).contains(&level) && riding).then_some(Edge::Start)
    } else {
        (!race || !riding || dead).then_some(Edge::Stop)
    }
}

impl HudGear {
    pub fn update_message(&mut self, sfx: &mut SfxEngine, flags: u32) -> Option<&'static str> {
        self.flags(flags).then(|| fire(sfx, BOOST_BAR_FULL)).flatten()
    }

    pub fn update(&mut self, sfx: &mut SfxEngine, game_state: i32) -> Vec<&'static str> {
        let (csis, name) = CSIS_EVENTS[GAS];
        if sfx.aems.resolve(csis, name).is_none() {
            return Vec::new();
        }
        for ((id, global), level) in [OXYGEN_LEVEL, ICE_LEVEL, HEALTH_LEVEL].into_iter().zip(self.levels) {
            if let Some(key) = sfx.aems.resolve(id, global) {
                sfx.aems.set_global(key, level.clamp(0, 100));
            }
        }
        self.transitions(game_state).into_iter().filter_map(|index| fire(sfx, index)).collect()
    }
}

fn fire(sfx: &mut SfxEngine, index: usize) -> Option<&'static str> {
    let (csis, name) = CSIS_EVENTS[index];
    let key = sfx.aems.resolve(csis, name)?;
    sfx.fire(key, &[0]);
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[usize]) -> Vec<&'static str> {
        v.iter().map(|&k| CSIS_EVENTS[k].1).collect()
    }

    #[test]
    fn the_table_holds_the_modules_events_where_it_reads_them() {
        assert_eq!(CSIS_EVENTS[BOOST_BAR_FULL], (0x0DB2_68C9, "boost_bar_full"));
        assert_eq!(
            names(&[GAS, GAS_STOP, ICE, ICE_STOP, OXYGEN, OXYGEN_STOP]),
            ["Gas", "GasStop", "Ice", "Ice_Stop", "Oxygen", "Oxygen_Stop"]
        );
    }

    #[test]
    fn the_tank_loop_follows_the_request_in_the_race() {
        let mut h = HudGear::default();
        let v = Vignettes::default();
        h.frame_message(&v, 1.0, true);
        assert!(h.transitions(state::RACE).is_empty());
        h.race_start(true);
        assert_eq!(names(&h.transitions(state::RACE)), ["Gas"]);
        assert!(h.transitions(state::RACE).is_empty());
        h.frame_message(&v, 0.9, false);
        assert_eq!(names(&h.transitions(state::RACE)), ["GasStop"]);
        h.frame_message(&v, 0.9, true);
        assert_eq!(names(&h.transitions(state::RACE)), ["Gas"]);
        assert!(h.transitions(state::RACE).is_empty());
        h.frame_message(&v, 0.0, true);
        assert_eq!(names(&h.transitions(state::RACE)), ["GasStop"]);
        assert!(h.transitions(state::RACE).is_empty());
        let mut no_item = HudGear::default();
        no_item.race_start(false);
        no_item.frame_message(&v, 1.0, true);
        no_item.transitions(state::RACE);
        assert!(no_item.transitions(state::RACE).is_empty());
    }

    #[test]
    fn the_pause_and_the_results_stop_the_tank_loop() {
        let mut h = HudGear::default();
        h.race_start(true);
        h.frame_message(&Vignettes::default(), 1.0, true);
        h.transitions(state::RACE);
        assert_eq!(names(&h.transitions(state::PAUSE)), ["Gas"]);
        assert_eq!(names(&h.transitions(state::PAUSE)), ["GasStop"]);
        h.transitions(state::SURVIVE);
        assert_eq!(names(&h.transitions(state::SURVIVE)), ["Gas"]);
        h.race_over();
        assert_eq!(names(&h.transitions(state::SURVIVE)), ["GasStop"]);
    }

    #[test]
    fn the_vignette_loops_start_below_full_and_stop_with_the_race() {
        let mut h = HudGear::default();
        h.race_start(false);
        h.transitions(state::TRICK);
        let low = Vignettes { oxygen: 0.6, temperature: 1.0, health: 1.0 };
        h.frame_message(&low, 1.0, false);
        assert_eq!(h.levels, [60, 100, 100]);
        assert_eq!(names(&h.transitions(state::TRICK)), ["Oxygen"]);
        h.frame_message(&Vignettes::default(), 1.0, false);
        assert!(h.transitions(state::TRICK).is_empty());
        h.flags(1 << 19);
        assert_eq!(names(&h.transitions(state::TRICK)), ["Oxygen_Stop"]);
        h.flags(0);
        h.frame_message(&Vignettes { oxygen: 0.099, temperature: 0.5, health: 1.0 }, 1.0, false);
        assert_eq!(h.levels[0], 9);
        assert_eq!(names(&h.transitions(state::TRICK)), ["Ice"]);
        h.race_over();
        assert_eq!(names(&h.transitions(state::TRICK)), ["Ice_Stop"]);
    }

    #[test]
    fn tricky_sends_the_bar_full_once() {
        let mut h = HudGear::default();
        let (tricky, super_tricky) = (1 << 4, 1 << 18);
        assert!(!h.flags(0));
        assert!(h.flags(tricky));
        assert!(!h.flags(tricky));
        assert!(!h.flags(tricky | super_tricky));
        assert!(!h.flags(tricky));
        assert!(!h.flags(0));
        assert!(!h.flags(tricky | super_tricky));
        assert!(h.flags(tricky));
    }

    #[test]
    fn the_levels_truncate_as_fctiwz() {
        assert_eq!(fctiwz(99.99), 99);
        assert_eq!(fctiwz(-0.5), 0);
        assert_eq!(fctiwz(f32::NAN), i32::MIN);
        assert_eq!(fctiwz(1e20), i32::MAX);
    }
}
