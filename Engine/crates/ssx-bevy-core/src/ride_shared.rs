//! What the layers share of a ride (pull request #185: out of the world's `ride`, `rider`, `particles` modules): the
//! step's system set, the caster the character's render state keeps, the ground orientation, the game time the shaders
//! read, the landing ripple's terrain state, the rider's root marker, the drop's event a viewer's ride takes, and the
//! ride's values the renderer draws with ([`RideRenderState`]).

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};

/// The ride's simulation step: the game shell's HUD feed runs after it, once per step.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RideStepSet;

/// The caster the character's render state keeps per step (`keylight.md` §11c, `terrain-shader.md` §12.1): the
/// fields of the state (constructor 0x829CD2D8) behind its caster interface (+0x80, vtable 0x82111858), which the
/// contact shadow (`CharacterRenderObj_UpdateShadowBounds` 0x829A8650 → the shadow manager +0x400 / +0x3D0 / +0x3E0
/// / +0x3F0) and the snow tracks' displacement pass (`DisplacementRenderObj_RenderObject` 0x82FBFF58, the getters
/// +0x4…+0x3C) read. `CharacterEntity_RenderObjState` 0x829A3DA8 writes the orientation each step and the rest while
/// the ground-contact component is active and the surface has snow ([`CasterContact::step`]), holding them otherwise;
/// every drawn frame interpolates the last two steps' (0x829CCF88, [`CasterContact::blend`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CasterContact {
    /// +0xD0 / +0xE0: the entity's orientation (`AITrajectory`'s rotation, [`trajectory_rotation`]) of the step and of
    /// the step before.
    pub orientation: Quat,
    pub prev_orientation: Quat,
    /// +0xF0 / +0x100: `VEC_GroundContactPosition` (`ssx_physics::probe::GroundContact::contact`) of the last write
    /// and of the write before it.
    pub position: Vec3,
    pub prev_position: Vec3,
    /// +0x110: the ground orientation of `VEC_GroundNormal` (0x82AC5CD8), its matrix's columns X, N, Z.
    pub ground: Quat,
    /// +0x120: −`VEC_SnowSprayCarving` (the component's slot +0x14 negates key 0x10D; `RiderState::spray.carving`).
    pub spray: Vec3,
    /// +0x130: `FLT_DepthBelowSnow`.
    pub depth: f32,
    /// +0x134: the step wrote the contact (the shadow manager's +0x400: the contact shadow is fitted).
    pub active: bool,
}

impl Default for CasterContact {
    /// The constructor's (0x829CD2D8): the orientations and the ground (0, 0, 0, 1) [0x8212A9E0], the contacts, the
    /// spray and the depth 0, not written.
    fn default() -> Self {
        CasterContact {
            orientation: Quat::IDENTITY,
            prev_orientation: Quat::IDENTITY,
            position: Vec3::ZERO,
            prev_position: Vec3::ZERO,
            ground: Quat::IDENTITY,
            spray: Vec3::ZERO,
            depth: 0.0,
            active: false,
        }
    }
}

impl CasterContact {
    /// 0x829A3DA8's write (0x829A3E30…0x829A401C): the orientation before ← now, now ← `s`'s; then, while the
    /// ground-contact component is active (0x82AC5868: `BLN_GroundContactValid` ∧ ¬`BLN_BackwardsPortionOfRewind`)
    /// and its `FLT_SurfaceWeightSnowCoverage` (slot +0x1C) is above 0, the contact before ← now, now ← `s`'s, the
    /// ground orientation, the spray and `FLT_DepthBelowSnow` of `s` with the flag set; else `held`'s with the flag
    /// cleared.
    pub fn step(held: CasterContact, s: &ssx_physics::rider::RiderState, rewind_backwards: bool) -> CasterContact {
        let ground = s.contact.as_ref().filter(|_| !rewind_backwards).map(|g| (g.contact, g.normal));
        let snow = SnowContact {
            coverage: s.weights[ssx_physics::surface::SNOW_COVERAGE],
            depth: s.depth_below_snow,
            spray: s.spray.carving,
        };
        Self::write(held, trajectory_rotation(s), ground, snow)
    }

    /// [`Self::step`] on its inputs: the entity's orientation, the component's contact and normal while it is active,
    /// its snow values.
    fn write(held: CasterContact, orientation: Quat, ground: Option<(Vec3, Vec3)>, snow: SnowContact) -> CasterContact {
        let held = CasterContact { prev_orientation: held.orientation, orientation, ..held };
        match ground {
            Some((position, normal)) if snow.coverage > 0.0 => CasterContact {
                prev_position: held.position,
                position,
                ground: ground_orientation(normal),
                spray: -snow.spray,
                depth: snow.depth,
                active: true,
                ..held
            },
            _ => CasterContact { active: false, ..held },
        }
    }

    /// 0x829CCF88's interpolation of two steps' at the drawn fraction `f` (the world's `ride::drawn_fraction`: the
    /// render clock's, or 0 / 1 across a warp) and the clock's own `t`: the orientations, the ground (+0xD0, +0xE0,
    /// +0x110) by 0x829CD820 → 0x829CD6A0 ([`blend_rotation`]) at `f`, the contacts `a + (b − a)·f` (+0xF0, +0x100),
    /// the spray `a + (b − a)·t` (+0x120, at 0x829CD1B8 the unsnapped fraction), the depth lerped at `f` (+0x130,
    /// 0x829B9238), the flag `a ∧ b` (+0x134).
    pub fn blend(a: &CasterContact, b: &CasterContact, f: f32, t: f32) -> CasterContact {
        let rotation = blend_rotation;
        CasterContact {
            orientation: rotation(a.orientation, b.orientation, f),
            prev_orientation: rotation(a.prev_orientation, b.prev_orientation, f),
            position: a.position + (b.position - a.position) * f,
            prev_position: a.prev_position + (b.prev_position - a.prev_position) * f,
            ground: rotation(a.ground, b.ground, f),
            spray: a.spray + (b.spray - a.spray) * t,
            depth: a.depth + (b.depth - a.depth) * f,
            active: a.active && b.active,
        }
    }
}

/// The ground-contact component's snow values [`CasterContact::write`] takes: `FLT_SurfaceWeightSnowCoverage` (slot
/// +0x1C), `FLT_DepthBelowSnow` (+0x18) and `VEC_SnowSprayCarving` (+0x14, before its negation).
#[derive(Clone, Copy, Debug)]
struct SnowContact {
    coverage: f32,
    depth: f32,
    spray: Vec3,
}

/// `AITrajectory`'s rotation of `s`, `T·q_y(−π/2)`: the drawn trajectory joint (the world's `ride::Pose::traj_rot`) and
/// the entity's orientation the caster keeps ([`CasterContact::orientation`]).
pub fn trajectory_rotation(s: &ssx_physics::rider::RiderState) -> Quat {
    (s.traj_orientation * Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2)).normalize()
}

/// `GroundContact_GetGroundOrientation` 0x82AC5CD8: the quaternion whose matrix has the columns `X = N × Z`, `N` and
/// `Z = normalize(ref × N)`, `ref` = +X when `N.z ≥ N.x`, else +Z (the game's rows of its row-vector matrix).
pub fn ground_orientation(n: Vec3) -> Quat {
    let n = n.normalize();
    let reference = if n.z >= n.x { Vec3::X } else { Vec3::Z };
    let z = reference.cross(n).normalize();
    Quat::from_mat3(&Mat3::from_cols(n.cross(z), n, z))
}

/// `SSX_RIDE_EVENT` (`race` / `trick` / `survive` / a part of a `ui_drop` name / `none`), default `race`.
// PORT(choice): only the asset viewer rides without a launched `ui_drop` (its `--ride`, its fly camera's ghosts); it
// takes the drop's event `SSX_RIDE_EVENT` names, default `race`. The console always launches one (the FE meta
// manager's +0xFB8, which 0x8239A550 hands `GameMode_StartDrop` 0x82483248), as the game shell does
// (`RideSetup::event_key`).
pub fn viewer_event_choice() -> String {
    std::env::var("SSX_RIDE_EVENT").unwrap_or_else(|_| "race".into())
}

/// The render states' rotation blend (the particles' 0x829BA0A8, the character's 0x829CD6A0, the same code): A's
/// turned into B's hemisphere, then a normalised lerp above cos 5° (0.9961947, [0x8212AA30]) or else a slerp
/// (`XMVectorACos` 0x8249EF98, `VecSinApprox` 0x82559EF8; not normalised).
pub fn blend_rotation(a: Quat, b: Quat, t: f32) -> Quat {
    let (qa, qb) = (Vec4::from(a), Vec4::from(b));
    let d = qa.dot(qb);
    let (qa, d) = if d < 0.0 { (-qa, -d) } else { (qa, d) };
    let q = if d > 0.996_194_7 {
        (qa + (qb - qa) * t).normalize()
    } else {
        let th = ssx_formats::vmx::acos(d);
        let s = ssx_formats::vmx::sin(th);
        qa * (ssx_formats::vmx::sin((1.0 - t) * th) / s) + qb * (ssx_formats::vmx::sin(t * th) / s)
    };
    Quat::from_vec4(q)
}

/// The landing ripple of this frame (`ssx_physics::controllers::ripple`,
/// 0x829698A8): the terrain's `g_fRipple*` (`terrain-shader.md` §8).
#[derive(Resource, Default)]
pub struct TerrainRipple {
    pub tuning: Option<ssx_physics::controllers::ripple::RippleTuning>,
    pub ripple: ssx_physics::controllers::ripple::Ripple,
    pub seen: u32,
    pub params: ssx_physics::controllers::ripple::RippleParams,
}

/// The ride's values the renderer draws a frame with (the world's `ride::Ride`, which the renderer's crate cannot
/// name): the level's run (the snow tracks start over when it changes), the render clock, the drawn caster (the
/// contact shadow, the snow tracks' displacement) and the terrain streaming's own position while it streams from the
/// drop's start. Inserted with the ride and removed with it (`ride::insert`, the level's scope), copied from it each
/// frame in [`RideRenderSync`].
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct RideRenderState {
    /// `Ride::run`: 0 from the level's load, one more at each restart.
    pub run: u32,
    /// `Ride::render_time`: the ride clock of the drawn frame (s; the snow tracks' displacement passes at 60 Hz of it).
    pub render_time: f32,
    /// The drawn frame's caster (`Ride::render`'s, interpolated with the pose).
    pub contact: CasterContact,
    /// `Ride::stream_from_start`.
    pub stream_from_start: Option<Vec3>,
}

/// The copy of the ride's values into [`RideRenderState`], in `PostUpdate`: after the frame's steps, the drawn frame's
/// interpolation and a restart (all in `Update` and before), before the renderer's systems that read the copy, which
/// are ordered after this set — the values they read are the frame's, as when they read the ride itself.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RideRenderSync;

/// The level's racers are loaded and wait for the level's startup to spawn them (the world's `ride::bots::PendingBots`
/// is in the world, inserted and removed with it): the ribbons' startup spawns theirs then.
#[derive(Resource)]
pub struct RideBotsPending;

/// The drawn rider's root entity (the character's model, its board and their skin).
#[derive(Component)]
pub struct RiderRoot;

// The game simulation's clock and the shader constant `gameTime` it gives (`Docs/research/post-fog-sky.md` §6.4):
// `FSGameSimulationBE` (the static object 0x837DC1A0, constructed by 0x837B0848) keeps an i64 nanosecond clock at
// +0x10. Its step (0x823D18B8) adds `fctidz(FLT_SimDeltaTime · 1e9f)` (@0x823D190C–0x823D1938: game state 0xCE times
// the float 1e9 at 0x820083F0, converted toward zero), read before the step's scene, whose time dilation op writes it
// (the execution before's value; `ssx_bevy_world::ride::Ride::advance` returns it) — 0 while the game is paused (+0x22,
// @0x823D18D0–0x823D18EC) — and nothing resets it: it runs on from level to level, standing outside them. After each
// step `FSGameSimulation_WriteViewState` (0x823CFDA8 @0x823CFEEC–0x823CFF40) writes `frsp((clock mod 0x7A0FBC2A800) ·
// 1e-9)` (seconds, wrapping at 8 388 s; the double 1e-9 at 0x8200E3B8) as the view render state's scalar 0; the
// renderer interpolates the scalars of the last two states (`ViewRenderObjState_InterpolateScalars` 0x828C3118:
// `fmadds(b − a, t, a)`) and the shaders read the result as `gameTime` (`terrain_oceanwave.fxo`'s scroll).

/// The clock's wrap: 0x7A0FBC2A800 ns (8 388 s), @0x823CFEEC–0x823CFF0C.
pub const WRAP_NS: i64 = 0x7A0_FBC2_A800;

/// `FSGameSimulationBE`'s clock and the frame's `gameTime`.
#[derive(Resource, Clone, Debug, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct GameTime {
    /// The clock (ns) after the newest step and after the one before it.
    newest: i64,
    previous: i64,
    /// `gameTime` of the frame drawn (s).
    seconds: f32,
    /// `SSX_GAME_TIME`: `gameTime` held at this value.
    held: Option<f32>,
}

impl GameTime {
    /// One step of the simulation adding `sim_dt_s` (`FLT_SimDeltaTime` as the step finds it; 0 in a paused frame).
    pub fn step(&mut self, sim_dt_s: f32) {
        self.previous = self.newest;
        self.newest = self.newest.wrapping_add(step_ns(sim_dt_s));
    }

    /// The frame's `gameTime`: the last two steps' values at the render fraction `t` (or the held value).
    pub fn draw_at(&mut self, t: f32) {
        self.seconds =
            self.held.unwrap_or_else(|| interpolate(view_seconds(self.previous), view_seconds(self.newest), t));
    }

    /// `gameTime` of the frame drawn (s).
    pub fn seconds(&self) -> f32 {
        self.seconds
    }
}

/// The clock's addition of one step (@0x823D1920–0x823D1934: `fmuls` by 1e9f, `fctidz`).
fn step_ns(sim_dt_s: f32) -> i64 {
    (sim_dt_s * 1.0e9_f32) as i64
}

/// The view state's scalar 0 of a clock value (@0x823CFF08–0x823CFF3C: `divd` / `mulld` / `subf`, `fcfid`, `fmul`,
/// `frsp`).
fn view_seconds(ns: i64) -> f32 {
    ((ns % WRAP_NS) as f64 * 1e-9) as f32
}

/// 0x828C3118's blend of two states' scalar: `fmadds(b − a, t, a)`.
fn interpolate(a: f32, b: f32, t: f32) -> f32 {
    (b - a).mul_add(t, a)
}

/// `SSX_GAME_TIME=<seconds>`: a test run's `gameTime` held at a value read from the original (a frame of the console
/// compared with one of the port). Accepted only as a finite number in [0, 8 388]: the range the game's own value has
/// (the clock's last nanosecond before the wrap rounds to 8 388.0 in `frsp`).
// PORT(choice): a test option of the port (`SSX_GAME_TIME=<s>`): `gameTime` held at a value read from the console's
// memory, so a frame of the port shows the waves at the scroll of a frame of the original (Xenia); the console had none.
fn held_from_env() -> Option<f32> {
    let text = std::env::var("SSX_GAME_TIME").ok()?;
    let wrap_s = view_seconds(WRAP_NS - 1);
    match text.trim().parse::<f32>() {
        Ok(v) if v.is_finite() && (0.0..=wrap_s).contains(&v) => Some(v),
        _ => {
            warn!("SSX_GAME_TIME={text:?} ignored: not a number of seconds in [0, {wrap_s}]");
            None
        }
    }
}

/// Registers the clock (the app's: never reset). Only a ride's step moves it: the game's front end and a level's
/// loading leave it standing, as the console's (0 at the first level after boot in Xenia, then on from there: a
/// restart's level went on at 198.9 s).
pub fn register_time(app: &mut App) {
    app.insert_resource(GameTime { held: held_from_env(), ..default() })
        .add_plugins(ExtractResourcePlugin::<GameTime>::default());
}

#[cfg(test)]
mod caster_tests {
    use super::{CasterContact, SnowContact, ground_orientation};
    use bevy::prelude::{Quat, Vec3};

    fn snow(coverage: f32, depth: f32) -> SnowContact {
        SnowContact { coverage, depth, spray: Vec3::new(0.1, -0.2, 0.3) }
    }

    /// 0x829A3DA8: the orientation written every step, the rest while the component is active and the surface has
    /// snow — the contact before from the last write, the spray negated —, else held with the flag clear.
    #[test]
    fn the_caster_is_written_on_snow_and_held_otherwise() {
        let (n, q1, q2) = (Vec3::new(0.2, 0.9, -0.1), Quat::from_rotation_y(0.3), Quat::from_rotation_y(0.5));
        let a = CasterContact::write(CasterContact::default(), q1, Some((Vec3::new(1.0, 2.0, 3.0), n)), snow(0.5, 0.3));
        assert!(a.active && a.position == Vec3::new(1.0, 2.0, 3.0) && a.depth == 0.3);
        assert_eq!((a.orientation, a.prev_orientation, a.prev_position), (q1, Quat::IDENTITY, Vec3::ZERO));
        assert_eq!(a.spray, Vec3::new(-0.1, 0.2, -0.3), "the interface keeps -VEC_SnowSprayCarving");
        assert!((a.ground * Vec3::Y).abs_diff_eq(n.normalize(), 1e-6));
        let elsewhere = Some((Vec3::new(9.0, 9.0, 9.0), Vec3::Y));
        for held in
            [CasterContact::write(a, q2, None, snow(0.5, 0.7)), CasterContact::write(a, q2, elsewhere, snow(0.0, 0.7))]
        {
            let want = CasterContact { orientation: q2, prev_orientation: q1, active: false, ..a };
            assert_eq!(held, want, "held (no contact, or no snow), the orientation still written");
        }
        let b = CasterContact::write(a, q2, elsewhere, snow(1.0, 0.1));
        assert_eq!((b.prev_position, b.position, b.prev_orientation), (a.position, Vec3::splat(9.0), q1));
        let d = CasterContact::default();
        assert_eq!((d.orientation, d.prev_orientation, d.ground), (Quat::IDENTITY, Quat::IDENTITY, Quat::IDENTITY));
    }

    /// 0x829CCF88: the contacts and the depth lerped and the rotations blended at the drawn fraction, the spray at the
    /// clock's own, the flag of both.
    #[test]
    fn the_caster_is_interpolated_with_the_pose() {
        let a = CasterContact {
            orientation: Quat::from_rotation_y(0.2),
            prev_orientation: Quat::IDENTITY,
            position: Vec3::ZERO,
            prev_position: Vec3::new(-1.0, 0.0, 0.0),
            ground: ground_orientation(Vec3::Y),
            spray: Vec3::ZERO,
            depth: 0.2,
            active: true,
        };
        let b = CasterContact {
            orientation: Quat::from_rotation_y(0.4),
            prev_orientation: a.orientation,
            position: Vec3::new(2.0, -1.0, 0.0),
            prev_position: a.position,
            ground: ground_orientation(Vec3::new(0.0, 0.8, 0.6)),
            spray: Vec3::new(4.0, 0.0, 0.0),
            depth: 0.4,
            active: true,
        };
        assert_eq!(CasterContact::blend(&a, &b, 0.0, 0.0), a);
        let end = CasterContact::blend(&a, &b, 1.0, 1.0);
        assert!(end.position == b.position && end.depth == b.depth && end.ground.abs_diff_eq(b.ground, 1e-5));
        let half = CasterContact::blend(&a, &b, 0.5, 0.5);
        assert!(half.position.abs_diff_eq(Vec3::new(1.0, -0.5, 0.0), 1e-6) && (half.depth - 0.3).abs() < 1e-6);
        assert!(half.prev_position.abs_diff_eq(Vec3::new(-0.5, 0.0, 0.0), 1e-6));
        assert!(half.orientation.abs_diff_eq(Quat::from_rotation_y(0.3), 1e-5), "{}", half.orientation);
        // 37° apart: the slerp, half-way
        assert!(half.ground.abs_diff_eq(a.ground.slerp(b.ground, 0.5), 2e-4), "{}", half.ground);
        assert!(!CasterContact::blend(&a, &CasterContact { active: false, ..b }, 0.5, 0.5).active);
        // across a warp: A whole below ½ — but the spray at the clock's fraction (0x829CD1B8)
        let snapped = CasterContact::blend(&a, &b, 0.0, 0.25);
        assert_eq!((snapped.position, snapped.depth, snapped.orientation), (a.position, a.depth, a.orientation));
        assert_eq!(snapped.spray, Vec3::new(1.0, 0.0, 0.0));
    }

    /// The get-up's hop (round small1): the ground joint 1 m up in one step, the contact on the same plane — the
    /// shadow's point stays on it, where moving the contact with the drawn board put it 0.5 m below at half a step.
    #[test]
    fn the_shadow_point_stays_on_the_ground_through_a_hop() {
        let on = |x: f32| {
            let ground = Some((Vec3::new(x, 0.0, 0.0), Vec3::Y));
            CasterContact::write(CasterContact::default(), Quat::IDENTITY, ground, snow(1.0, 0.1))
        };
        let (a, b) = (on(0.0), on(0.4));
        let (board_a, board_b) = (Vec3::new(0.0, 0.1, 0.0), Vec3::new(0.4, 1.1, 0.0));
        for t in [0.25, 0.5, 0.75] {
            let p = CasterContact::blend(&a, &b, t, t).position;
            assert!(p.y.abs() < 1e-6 && (p.x - 0.4 * t).abs() < 1e-6, "{p}");
            let shifted = b.position + board_a.lerp(board_b, t) - board_b;
            assert!((shifted.y + (1.0 - t)).abs() < 1e-6, "the old point {shifted}");
        }
    }
}

#[cfg(test)]
mod time_tests {
    use super::*;

    #[test]
    fn a_step_is_the_delta_in_nanoseconds_toward_zero() {
        // 1/30 s: the f32 product 1/30 · 1e9 rounds to 33 333 336
        assert_eq!(step_ns(1.0 / 30.0), 33_333_336);
        assert_eq!(step_ns(0.0), 0);
        // a dilated step (the rewind's slow motion: half a step)
        assert_eq!(step_ns(1.0 / 60.0), 16_666_668);
    }

    #[test]
    fn the_view_seconds_wrap_at_8388_s() {
        assert_eq!(view_seconds(0), 0.0);
        assert_eq!(view_seconds(WRAP_NS), 0.0);
        assert_eq!(view_seconds(WRAP_NS + 1_500_000_000), 1.5);
        assert_eq!(WRAP_NS, 8_388_000_000_000);
        assert_eq!(view_seconds(WRAP_NS - 1), 8388.0);
    }

    #[test]
    fn the_frame_blends_the_last_two_steps() {
        let mut c = GameTime::default();
        c.step(1.0);
        c.step(1.0);
        c.draw_at(0.25);
        assert_eq!(c.seconds(), 1.25);
        // a paused frame: the same value twice
        c.step(0.0);
        c.draw_at(0.5);
        assert_eq!(c.seconds(), 2.0);
        assert_eq!(interpolate(1.0, 3.0, 0.5), 2.0);
    }

    #[test]
    fn a_held_time_is_drawn_as_is() {
        let mut c = GameTime { held: Some(42.5), ..default() };
        c.step(1.0 / 30.0);
        c.draw_at(0.3);
        assert_eq!(c.seconds(), 42.5);
    }
}
