//! A level's schedules and scope as every layer names them (pull request #185: out of the shell's `level` module,
//! which loads, starts and tears a level down, `Docs/architecture/game-shell.md` §1).

use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::{App, Component, Resource, World};

/// Run once after a level's data is inserted, before [`LevelStartup`].
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelPreStartup;

/// Run once after a level's data is inserted: spawns the entities.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelStartup;

/// Run once after [`LevelStartup`].
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelPostStartup;

#[derive(Component)]
pub struct LevelEntity;

/// The removers of the resource types a level inserts ([`scoped`]).
#[derive(Resource, Default)]
pub struct LevelResources(Vec<fn(&mut World)>);

/// Declares `R` a level's resource, removed by the level's teardown (`ssx_bevy_shell::shell::level`).
pub fn scoped<R: Resource>(app: &mut App) {
    app.world_mut().get_resource_or_init::<LevelResources>().0.push(|w: &mut World| {
        w.remove_resource::<R>();
    });
}

impl LevelResources {
    /// The removers, in the order the resource types were declared.
    pub fn removers(&self) -> &[fn(&mut World)] {
        &self.0
    }
}
