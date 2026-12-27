use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelPreStartup;

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelStartup;

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelPostStartup;

#[derive(Resource, Default)]
pub struct LevelResources(pub Vec<fn(&mut World)>);

pub fn scoped<R: Resource>(app: &mut App) {
    app.world_mut().get_resource_or_init::<LevelResources>().0.push(|w: &mut World| {
        w.remove_resource::<R>();
    });
}
