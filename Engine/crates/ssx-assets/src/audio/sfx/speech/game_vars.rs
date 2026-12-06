use std::collections::BTreeMap;

use super::vars::id;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameVars {
    game_mode: i32,
    air_ms: u32,
    wingsuit_ms: u32,
    wingsuit_start: [f32; 3],
    wingsuit_distance: f32,
    land_ms: i32,
    lighting: u32,
    sky: (u16, u16),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightingAudio(pub BTreeMap<u32, (i32, i32)>);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GameVarsIn {
    pub game_mode: Option<i32>,
    pub player: Option<PlayerIn>,
    pub survival_score: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerIn {
    pub sim_dt: f32,
    pub paused: bool,
    pub in_air: bool,
    pub wingsuit: bool,
    pub ticks_to_landing: f32,
    pub position: [f32; 3],
}

pub(super) fn fctiwz(x: f32) -> i32 {
    if x.is_nan() { i32::MIN } else { x as i32 }
}

fn count(x: u32, step: i32) -> u32 {
    let room = 0xFFFF_u32.wrapping_sub(step as u32);
    if x & 0xFFFF < room { x.wrapping_add(step as u32) } else { x }
}

impl GameVars {
    pub fn game_mode_var(&self) -> i32 {
        i32::from(self.game_mode as u16)
    }

    pub fn sky_vars(&self) -> (i32, i32) {
        (i32::from(self.sky.0), i32::from(self.sky.1))
    }

    pub fn lighting(&mut self, condition: u32, table: &LightingAudio, out: &mut Vec<(u16, u16)>) {
        if condition != self.lighting {
            let (sky, time) = table.0.get(&condition).copied().unwrap_or((0, 0));
            self.sky = (sky as u16, time as u16);
            out.push((id::SKY_CONDITION as u16, self.sky.0));
            out.push((id::TIME_OF_DAY as u16, self.sky.1));
        }
        self.lighting = condition;
    }

    pub fn frame(&mut self, f: &GameVarsIn, out: &mut Vec<(u16, u16)>) {
        if let Some(mode) = f.game_mode {
            let v = mode.wrapping_add(1);
            if self.game_mode != v {
                out.push((id::GAME_MODE as u16, v as u16));
                self.game_mode = v;
            }
        }
        if let Some(p) = &f.player {
            self.player(p, out);
        }
        out.push((id::SURVIVAL_CHANCE as u16, f.survival_score as u16));
    }

    fn player(&mut self, p: &PlayerIn, out: &mut Vec<(u16, u16)>) {
        let sim_dt = if p.paused { 0.0 } else { p.sim_dt };
        let dt = fctiwz(sim_dt * 1000.0);
        self.air_ms = if p.in_air { count(self.air_ms, dt) } else { 0 };
        out.push((id::RIDER_AIR_TIME_MS as u16, self.air_ms as u16));
        if p.wingsuit {
            if self.wingsuit_ms == 0 {
                self.wingsuit_start = p.position;
            }
            self.wingsuit_ms = count(self.wingsuit_ms, dt);
            let d: [f32; 3] = std::array::from_fn(|k| p.position[k] - self.wingsuit_start[k]);
            let dot = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            self.wingsuit_distance = if dot == 0.0 { 0.0 } else { dot.sqrt() };
        } else {
            self.wingsuit_ms = 0;
        }
        out.push((id::RIDER_WINGSUIT_TIME_MS as u16, self.wingsuit_ms as u16));
        let distance = fctiwz(self.wingsuit_distance * f32::from_bits(0x4120_0000));
        out.push((id::RIDER_WINGSUIT_DISTANCE_COVERED as u16, distance as u16));
        let estimate = fctiwz(p.ticks_to_landing * f32::from_bits(0x4205_5555));
        if p.wingsuit {
            if self.land_ms > dt {
                self.land_ms -= dt / 3;
            }
        } else {
            let x = (self.land_ms as f32)
                .mul_add(f32::from_bits(0x3F66_6666), estimate as f32 * f32::from_bits(0x3DCC_CCCD));
            let x = if -x >= 0.0 { 0.0 } else { x };
            let x = if f32::from_bits(0x477F_F500) - x >= 0.0 { x } else { f32::from_bits(0x477F_F500) };
            self.land_ms = fctiwz(x);
        }
        out.push((id::RIDER_MILLISECONDS_TO_LANDING as u16, self.land_ms as u16));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 30.0;

    fn player(in_air: bool, wingsuit: bool, ticks: f32, position: [f32; 3]) -> GameVarsIn {
        let p = PlayerIn { sim_dt: FRAME, paused: false, in_air, wingsuit, ticks_to_landing: ticks, position };
        GameVarsIn { game_mode: Some(0), player: Some(p), survival_score: 94 }
    }

    fn run(g: &mut GameVars, f: &GameVarsIn) -> Vec<(u16, u16)> {
        let mut out = Vec::new();
        g.frame(f, &mut out);
        out
    }

    fn value(pairs: &[(u16, u16)], var: i32) -> Option<u16> {
        pairs.iter().find(|p| i32::from(p.0) == var).map(|p| p.1)
    }

    #[test]
    fn the_game_mode_is_queued_on_a_change() {
        let mut g = GameVars::default();
        let first = run(&mut g, &player(false, false, 0.0, [0.0; 3]));
        let vars: Vec<i32> = first.iter().map(|p| i32::from(p.0)).collect();
        assert_eq!(vars, [1, 104, 105, 106, 107, 78]);
        assert_eq!((value(&first, id::GAME_MODE), g.game_mode_var()), (Some(1), 1));
        assert_eq!(value(&run(&mut g, &player(false, false, 0.0, [0.0; 3])), id::GAME_MODE), None);
        let campaign = GameVarsIn { game_mode: Some(1), ..player(false, false, 0.0, [0.0; 3]) };
        assert_eq!(value(&run(&mut g, &campaign), id::GAME_MODE), Some(2));
        let mut fresh = GameVars::default();
        let none = GameVarsIn { game_mode: Some(-1), player: None, survival_score: 0 };
        assert_eq!(run(&mut fresh, &none), [(78, 0)]);
        let no_flow = GameVarsIn { game_mode: None, player: None, survival_score: 0x1_0005 };
        assert_eq!(run(&mut g, &no_flow), [(78, 5)], "no flow manager, no player; the score's low half");
    }

    #[test]
    fn the_air_time_counts_the_steps_in_the_air() {
        let mut g = GameVars::default();
        for _ in 0..3 {
            run(&mut g, &player(true, false, 30.0, [0.0; 3]));
        }
        assert_eq!(g.air_ms, 99, "fctiwz(1000 / 30) = 33 per frame");
        let mut paused = player(true, false, 30.0, [0.0; 3]);
        paused.player.as_mut().unwrap().paused = true;
        assert_eq!(value(&run(&mut g, &paused), id::RIDER_AIR_TIME_MS), Some(99));
        g.air_ms = 0xFFFF - 33;
        assert_eq!(value(&run(&mut g, &player(true, false, 30.0, [0.0; 3])), id::RIDER_AIR_TIME_MS), Some(0xFFFF - 33));
        assert_eq!(value(&run(&mut g, &player(false, false, 30.0, [0.0; 3])), id::RIDER_AIR_TIME_MS), Some(0));
    }

    #[test]
    fn the_wingsuit_distance_is_from_the_flights_start() {
        let mut g = GameVars::default();
        run(&mut g, &player(true, false, 0.0, [9.0, 9.0, 9.0]));
        let start = run(&mut g, &player(true, true, 0.0, [1.0, 2.0, 3.0]));
        assert_eq!((value(&start, 105), value(&start, 106)), (Some(33), Some(0)));
        let on = run(&mut g, &player(true, true, 0.0, [4.0, 6.0, 3.0]));
        assert_eq!((value(&on, 105), value(&on, 106)), (Some(66), Some(50)), "|(3, 4, 0)| = 5 m");
        let after = run(&mut g, &player(true, false, 0.0, [40.0, 60.0, 30.0]));
        assert_eq!((value(&after, 105), value(&after, 106)), (Some(0), Some(50)));
        let next = run(&mut g, &player(true, true, 0.0, [40.0, 60.0, 30.0]));
        assert_eq!(value(&next, 106), Some(0));
    }

    #[test]
    fn the_landing_time_blends_and_runs_down_in_the_wingsuit() {
        let mut g = GameVars::default();
        assert_eq!(value(&run(&mut g, &player(true, false, 30.0, [0.0; 3])), 107), Some(99), "0.1 × 999");
        assert_eq!(value(&run(&mut g, &player(false, false, 30.0, [0.0; 3])), 107), Some(189), "no ground branch");
        g.land_ms = 1000;
        assert_eq!(value(&run(&mut g, &player(true, true, 30.0, [0.0; 3])), 107), Some(989), "1000 − 33 / 3");
        g.land_ms = 33;
        assert_eq!(value(&run(&mut g, &player(true, true, 30.0, [0.0; 3])), 107), Some(33), "held at the step");
        g.land_ms = 65525;
        assert_eq!(value(&run(&mut g, &player(true, false, 1.0e6, [0.0; 3])), 107), Some(65525));
        g.land_ms = 0;
        assert_eq!(value(&run(&mut g, &player(true, false, -30.0, [0.0; 3])), 107), Some(0));
        g.land_ms = 500;
        assert_eq!(value(&run(&mut g, &player(true, false, f32::NAN, [0.0; 3])), 107), Some(0));
    }

    #[test]
    fn the_sky_and_the_time_follow_the_lighting_condition() {
        let table = LightingAudio(BTreeMap::from([(0xA1FB_C9C2, (0, 3)), (0xBEEF, (0x1_0004, 2))]));
        let mut g = GameVars::default();
        let mut out = Vec::new();
        g.lighting(0xA1FB_C9C2, &table, &mut out);
        assert_eq!(out, [(206, 0), (209, 3)]);
        out.clear();
        g.lighting(0xA1FB_C9C2, &table, &mut out);
        assert!(out.is_empty(), "no change, nothing queued");
        g.lighting(0xBEEF, &table, &mut out);
        assert_eq!((out.as_slice(), g.sky_vars()), (&[(206, 4), (209, 2)][..], (4, 2)), "the Int32's low half");
        out.clear();
        g.lighting(0x1234, &table, &mut out);
        assert_eq!(out, [(206, 0), (209, 0)]);
        let mut fresh = GameVars::default();
        out.clear();
        fresh.lighting(0, &table, &mut out);
        assert!(out.is_empty());
    }
}
