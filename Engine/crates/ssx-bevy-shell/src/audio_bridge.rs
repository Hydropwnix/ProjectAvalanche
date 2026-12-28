//! The audio's frames with the ride (pull request #185): the audio's crate is below the world's, which owns the ride,
//! so these systems lend the audio the ride's view (`Ride::audio_view`) and what it reads of the layers above it (the
//! game's UI, the lighting service, the level's particles): the SFX's step gathering and frame, the music's frame,
//! each in the schedule, the set and the order the audio registered it in before.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use ssx_audio::sfx::speech::game::WeatherMsg;
use ssx_bevy_audio::RideAudioView;
use ssx_bevy_audio::music::{Music, MusicFrame};
use ssx_bevy_audio::sfx::{Sfx, SfxGame, SfxUi, SfxWorld, StepMessages};
use ssx_bevy_core::ride_shared::RideStepSet;
use ssx_bevy_render::lighting::GameLighting;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::particles::ParticleWorld;
use ssx_bevy_world::ride::Ride;

/// The ride in `world` as the audio reads it (the audio's level start, `sfx::start_level` and `sfx::insert`).
pub fn ride_view(world: &World) -> Option<RideAudioView<'_>> {
    world.get_resource::<Ride>().map(Ride::audio_view)
}

/// After each ride step (the fixed clock's in `FixedUpdate`, the frame clock's in `Update`): its messages kept.
fn gather_step_messages(ride: Option<Res<Ride>>, sfx: Res<Sfx>, mut messages: ResMut<StepMessages>) {
    let Some(ride) = ride else { return };
    ssx_bevy_audio::sfx::gather_step_messages(&ride.audio_view(), &sfx, &mut messages);
}

/// What the SFX frame reads of the layers above the audio: the ride, the game's UI (the front end's flow manager and
/// the UI value table; the game's shell has it), the lighting service, the level's particle world (its
/// WeatherManager, which the `Weather` audio component reads).
#[derive(SystemParam)]
struct SfxGameParams<'w> {
    ride: Option<Res<'w, Ride>>,
    ui: Option<Res<'w, GameUiRes>>,
    lighting: Option<Res<'w, GameLighting>>,
    particles: Option<ResMut<'w, ParticleWorld>>,
}

/// Per frame: the SFX's frame ([`ssx_bevy_audio::sfx::drive_sfx`]) with the ride and the game's inputs.
fn drive_sfx(game: SfxGameParams, world: SfxWorld) {
    let SfxGameParams { ride, ui, lighting, mut particles } = game;
    let Some(ride) = ride else { return };
    let ui = ui.as_deref().map(|u| SfxUi {
        game_mode: u.fe.as_ref().map(|fe| fe.game_mode as i32),
        // `EQUIPMENT_survival_score`
        survival_score: u.values.int(0x6C),
    });
    let mut weather = || {
        particles
            .as_mut()
            .and_then(|p| p.weather())
            .map(|w| WeatherMsg { wind_speed: w.wind_speed(), precipitation: w.precipitation() })
    };
    let from = SfxGame { ui, lighting: lighting.as_ref().map(|l| l.service.condition), weather: &mut weather };
    ssx_bevy_audio::sfx::drive_sfx(&ride.audio_view(), from, world);
}

/// Per frame: the music's frame ([`ssx_bevy_audio::music::drive_music`]) with the ride.
fn drive_music(ride: Option<Res<Ride>>, frame: MusicFrame) {
    let view = ride.as_deref().map(Ride::audio_view);
    ssx_bevy_audio::music::drive_music(view.as_ref(), frame);
}

/// Registers the audio's frames with the ride, once per app beside `music::register` and `sfx::register` (the game's
/// app at its build, the viewer's after its level's audio is set up): the music's frame while there is music, the
/// SFX's step gathering after the ride's steps and its frame after it while there is SFX.
pub fn register(app: &mut App) {
    let sfx = resource_exists::<Sfx>;
    app.add_systems(Update, drive_music.run_if(resource_exists::<Music>))
        .add_systems(FixedUpdate, gather_step_messages.after(RideStepSet).run_if(sfx))
        .add_systems(Update, (gather_step_messages.after(RideStepSet), drive_sfx).chain().run_if(sfx));
}
