use bevy::prelude::*;
use ssx_assets::anim_eval::AudioTagEvent;

use crate::audio::music::Music;
use crate::audio::music::frontend::FrontEndAudio;
use crate::audio::music::{AudioDrop, GameAudio};
use crate::audio::sfx::{Sfx, SpeechGameVars, StepMessages};
use crate::audio::{RideAudioView, SfxDrive, SfxUi};
use crate::render::lighting::GameLighting;
use crate::ride::Ride;
use crate::shell::game_level::CameraTypeLink;
use crate::shell::game_mode::GameUiRes;

pub fn view_untagged(ride: &Ride) -> RideAudioView<'_> {
    view(ride, &[])
}

fn view<'a>(ride: &'a Ride, tags: &'a [(u64, AudioTagEvent)]) -> RideAudioView<'a> {
    RideAudioView {
        steps: ride.steps,
        state: &ride.state,
        session: &ride.session,
        world: ride.world(),
        heli: ride.heli.as_ref(),
        last_exec: ride.last_exec.as_ref(),
        intro: ride.intro.as_ref(),
        tags,
        hold: ride.hold,
        paused: ride.paused,
        rewinding: ride.rewinding,
        rewind_backwards: ride.rewind_backwards,
    }
}

fn tags_of(ride: &Ride) -> Vec<(u64, AudioTagEvent)> {
    ride.audio_tags_with_steps().map(|(step, tag)| (step, tag.clone())).collect()
}

fn gather_step_messages(ride: Option<Res<Ride>>, sfx: Res<Sfx>, mut messages: ResMut<StepMessages>) {
    let Some(ride) = ride else { return };
    let tags = tags_of(&ride);
    let view = view(&ride, &tags);
    messages.gather(&view, &sfx);
}

#[derive(bevy::ecs::system::SystemParam)]
struct SfxWorld<'w, 's> {
    time: Res<'w, Time>,
    ride: Option<Res<'w, Ride>>,
    cameras: Query<'w, 's, &'static GlobalTransform, ssx_bevy_core::GameCamera3d>,
    drop: Option<Res<'w, AudioDrop>>,
    camera_type: Option<Res<'w, CameraTypeLink>>,
    ui: Option<Res<'w, GameUiRes>>,
    lighting: Option<Res<'w, GameLighting>>,
    game_vars: ResMut<'w, SpeechGameVars>,
    particles: Option<ResMut<'w, crate::particles::ParticleWorld>>,
}

fn drive_sfx(
    world: SfxWorld,
    mut sfx: ResMut<Sfx>,
    mut steps: ResMut<StepMessages>,
    game: Res<GameAudio>,
    mut acc: Local<f32>,
) {
    let SfxWorld { time, ride, cameras, drop, camera_type, ui, lighting, mut game_vars, mut particles } = world;
    let Some(ride) = ride else { return };
    let reverse_camera = match camera_type.and_then(|l| l.current) {
        Some(t) => t == crate::camera::chase::CAMERA_TYPE_REVERSE,
        None => ride.world().survival.avalanche.reverse_cam,
    };
    let tags = tags_of(&ride);
    let view = view(&ride, &tags);
    let camera = cameras.iter().next().map(|t| (t.translation().to_array(), (*t.forward()).to_array()));
    let weather = particles.as_mut().and_then(|p| p.weather()).map(|w| ssx_audio::sfx::speech::game::WeatherMsg {
        wind_speed: w.wind_speed(),
        precipitation: w.precipitation(),
    });
    let ui = SfxUi {
        game_mode: ui.as_ref().and_then(|u| u.fe.as_ref()).map(|fe| fe.game_mode as i32),
        survival_score: ui.as_ref().map_or(0, |u| u.values.int(0x6C)),
    };
    let lighting = lighting.as_ref().map(|l| l.service.condition);
    let drop = drop.as_ref().and_then(|d| d.0);
    let input = SfxDrive { dt: time.delta_secs(), camera, reverse_camera, drop, ui, lighting, weather };
    sfx.drive(&view, input, &mut steps, &mut game_vars, &game, &mut acc);
}

fn drive_music(
    time: Res<Time>,
    mut music: ResMut<Music>,
    ride: Option<Res<Ride>>,
    fe: Option<Res<FrontEndAudio>>,
    mut acc: Local<f32>,
) {
    let tags = ride.as_ref().map(|r| tags_of(r)).unwrap_or_default();
    let view = ride.as_ref().map(|r| view(r, &tags));
    music.drive_frame(time.delta_secs(), view.as_ref(), fe.as_deref(), &mut acc);
}

pub fn register(app: &mut App) {
    let sfx = resource_exists::<Sfx>;
    app.add_systems(FixedUpdate, gather_step_messages.after(ssx_bevy_core::RideStepSet).run_if(sfx))
        .add_systems(Update, (gather_step_messages.after(ssx_bevy_core::RideStepSet), drive_sfx).chain().run_if(sfx))
        .add_systems(Update, drive_music.run_if(resource_exists::<Music>));
}
