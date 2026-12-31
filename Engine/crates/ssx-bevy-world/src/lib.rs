//! The game's world on Bevy (pull request #185: out of `ssx-bevy`): a ride on a loaded track (`ride`), the riders'
//! models, looks and animation and the ghosts (`rider`), the cameras (`camera`), the particles (`particles`), the
//! avalanche (`avalanche`) and the model views the front end draws riders and gear in (`model_view`). Over the
//! renderer, the UI's drawing and the audio; the game shell (`ssx-bevy-shell`) puts its levels together.

pub mod avalanche;
pub mod camera;
pub mod model_view;
pub mod particles;
pub mod ride;
pub mod rider;
#[cfg(test)]
mod testutil;
