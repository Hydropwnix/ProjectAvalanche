use std::sync::Arc;

pub mod foot_sounds;
pub mod music;
pub mod sfx;
pub mod sfx_input;

pub struct RideAudioView<'a> {
    pub steps: u64,
    pub state: &'a ssx_physics::rider::RiderState,
    pub session: &'a ssx_physics::session::Session,
    pub world: &'a ssx_physics::rider::World,
    pub heli: Option<&'a ssx_physics::helicopter::Helicopter>,
    pub last_exec: Option<&'a ssx_physics::session::Execution>,
    pub intro: Option<&'a Arc<ssx_physics::nis::IntroAssets>>,
    pub tags: &'a [(u64, ssx_assets::anim_eval::AudioTagEvent)],
    pub hold: bool,
    pub paused: bool,
    pub rewinding: bool,
    pub rewind_backwards: bool,
}

#[derive(Clone, Copy, Default)]
pub struct SfxUi {
    pub game_mode: Option<i32>,
    pub survival_score: i32,
}

pub struct SfxDrive {
    pub dt: f32,
    pub camera: Option<([f32; 3], [f32; 3])>,
    pub reverse_camera: bool,
    pub drop: Option<u32>,
    pub ui: SfxUi,
    pub lighting: Option<u32>,
    pub weather: Option<ssx_audio::sfx::speech::game::WeatherMsg>,
}
