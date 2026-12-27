use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;

#[derive(Component, Clone, Copy, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ModelViewCamera;

pub type GameCamera3d = (With<Camera3d>, Without<ModelViewCamera>);

pub type GameViewTargets = (With<bevy::render::view::ViewTarget>, Without<ModelViewCamera>);
