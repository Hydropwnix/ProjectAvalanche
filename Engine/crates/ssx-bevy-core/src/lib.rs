//! The lowest layer of the game on Bevy (pull request #185): what every layer above shares and what none of them owns
//! alone — the game's camera projection, the level's scope and startup schedules, the model views' cameras, the
//! renderer's backends, the ride's values the renderer and the audio read, the shell's values the world reads, and the
//! load pool and frame tasks the loading uses. No game data, no systems of its own but the clock's registration.

pub mod camera;
pub mod frame_task;
pub mod level_scope;
pub mod load_pool;
pub mod model_view;
pub mod render_setup;
pub mod ride_shared;
pub mod world_bridge;
