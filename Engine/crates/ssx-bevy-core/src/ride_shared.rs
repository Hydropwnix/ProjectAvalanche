use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RideStepSet;

pub fn viewer_event_choice() -> String {
    std::env::var("SSX_RIDE_EVENT").unwrap_or_else(|_| "race".into())
}

pub fn ground_orientation(n: Vec3) -> Quat {
    let n = n.normalize();
    let reference = if n.z >= n.x { Vec3::X } else { Vec3::Z };
    let z = reference.cross(n).normalize();
    Quat::from_mat3(&Mat3::from_cols(n.cross(z), n, z))
}

pub fn trajectory_rotation(s: &ssx_physics::rider::RiderState) -> Quat {
    (s.traj_orientation * Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2)).normalize()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CasterContact {
    pub orientation: Quat,
    pub prev_orientation: Quat,
    pub position: Vec3,
    pub prev_position: Vec3,
    pub ground: Quat,
    pub spray: Vec3,
    pub depth: f32,
    pub active: bool,
}

impl Default for CasterContact {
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
    pub fn step(held: CasterContact, s: &ssx_physics::rider::RiderState, rewind_backwards: bool) -> CasterContact {
        let ground = s.contact.as_ref().filter(|_| !rewind_backwards).map(|g| (g.contact, g.normal));
        let snow = SnowContact {
            coverage: s.weights[ssx_physics::surface::SNOW_COVERAGE],
            depth: s.depth_below_snow,
            spray: s.spray.carving,
        };
        Self::write(held, trajectory_rotation(s), ground, snow)
    }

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

    pub fn write(
        held: CasterContact,
        orientation: Quat,
        ground: Option<(Vec3, Vec3)>,
        snow: SnowContact,
    ) -> CasterContact {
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
}

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct RideRenderState {
    pub steps: u64,
    pub render_time: f32,
    pub run: u32,
    pub contact: CasterContact,
    pub stream_from_start: Option<Vec3>,
}

pub struct SnowContact {
    pub coverage: f32,
    pub depth: f32,
    pub spray: Vec3,
}

#[derive(Resource, Default)]
pub struct TerrainRipple {
    pub tuning: Option<ssx_physics::controllers::ripple::RippleTuning>,
    pub ripple: ssx_physics::controllers::ripple::Ripple,
    pub seen: u32,
    pub params: ssx_physics::controllers::ripple::RippleParams,
}

#[derive(Component)]
pub struct RiderRoot;

#[derive(Resource)]
pub struct RideBotsPending;

pub const WRAP_NS: i64 = 0x7A0_FBC2_A800;

#[derive(Resource, Clone, Debug, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct GameTime {
    pub newest: i64,
    pub previous: i64,
    pub seconds: f32,
    pub held: Option<f32>,
}

impl GameTime {
    pub fn step(&mut self, sim_dt_s: f32) {
        self.previous = self.newest;
        self.newest = self.newest.wrapping_add(step_ns(sim_dt_s));
    }

    pub fn draw_at(&mut self, t: f32) {
        self.seconds =
            self.held.unwrap_or_else(|| interpolate(view_seconds(self.previous), view_seconds(self.newest), t));
    }

    pub fn seconds(&self) -> f32 {
        self.seconds
    }
}

pub fn step_ns(sim_dt_s: f32) -> i64 {
    (sim_dt_s * 1.0e9_f32) as i64
}

pub fn view_seconds(ns: i64) -> f32 {
    ((ns % WRAP_NS) as f64 * 1e-9) as f32
}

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

pub fn interpolate(a: f32, b: f32, t: f32) -> f32 {
    (b - a).mul_add(t, a)
}

pub fn register_time(app: &mut App) {
    let held = held_from_env();
    app.insert_resource(GameTime { held, ..default() }).add_plugins(ExtractResourcePlugin::<GameTime>::default());
}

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
