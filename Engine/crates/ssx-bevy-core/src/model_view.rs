//! The model views' camera marker and the filters that keep the game's own views apart from them, which the renderer,
//! the particles, the sound and the shell name (pull request #185: out of the world's `model_view` module, the views
//! themselves).

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;

/// A model view's camera (extracted: the render world's view passes skip it, the resolve pass takes it).
#[derive(Component, Clone, Copy, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ModelViewCamera;

/// A filter for the game's own 3-D cameras: every `Camera3d` but a model view's.
pub type GameCamera3d = (With<Camera3d>, Without<ModelViewCamera>);

/// A render-world filter for the game's own views: every view with a target but a model view's.
pub type GameViewTargets = (With<bevy::render::view::ViewTarget>, Without<ModelViewCamera>);
