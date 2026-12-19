use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;

#[derive(Component)]
pub struct WarmUp(u32);

// PORT(choice): a warm-up draw stays 5 frames (a material's pipeline is queued at the first frame the render world sees
// the entity in a view, the compile then runs on Bevy's background tasks) and sits beyond every far plane; the game
// compiles its effects offline (the `.fxo` files).
const FRAMES: u32 = 5;

const NOWHERE: Vec3 = Vec3::splat(-1.0e6);

pub fn draw() -> (Transform, NoFrustumCulling, WarmUp) {
    (Transform::from_translation(NOWHERE).with_scale(Vec3::splat(1.0e-3)), NoFrustumCulling, WarmUp(FRAMES))
}

pub fn spawn_skinned(
    commands: &mut Commands,
    components: impl Bundle,
    inverse_bindposes: Handle<SkinnedMeshInverseBindposes>,
    joints: usize,
) -> Entity {
    let e = commands.spawn(components).id();
    skin(commands, e, inverse_bindposes, joints);
    e
}

pub fn skin(commands: &mut Commands, e: Entity, inverse_bindposes: Handle<SkinnedMeshInverseBindposes>, joints: usize) {
    commands.entity(e).insert((draw(), SkinnedMesh { inverse_bindposes, joints: vec![e; joints] }));
}

pub fn ui_draw() -> (Node, BackgroundColor, WarmUp) {
    let node = Node {
        position_type: PositionType::Absolute,
        left: Val::Px(NOWHERE.x),
        top: Val::Px(NOWHERE.y),
        width: Val::Px(4.0),
        height: Val::Px(4.0),
        ..default()
    };
    (node, BackgroundColor(Color::WHITE), WarmUp(FRAMES))
}

pub fn end(
    commands: Commands,
    draws: Query<(Entity, &mut WarmUp)>,
    uploads: Option<Res<crate::render::uploads::LevelUploads>>,
) {
    if uploads.is_some_and(|u| u.pending()) || crate::render::hooks::runtime::composing() {
        return;
    }
    count_down(commands, draws);
}

fn count_down(mut commands: Commands, mut draws: Query<(Entity, &mut WarmUp)>) {
    for (e, mut w) in &mut draws {
        if w.0 == 0 {
            commands.entity(e).despawn();
        } else {
            w.0 -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    #[test]
    fn a_skinned_warm_up_draw_is_its_own_skin_beyond_every_view() {
        let mut world = World::new();
        let e = spawn_skinned(&mut world.commands(), Name::new("part"), Handle::default(), 7);
        world.flush();
        let skin = world.get::<SkinnedMesh>(e).expect("a skin");
        assert_eq!(skin.joints, vec![e; 7], "every joint the draw itself");
        assert!(world.get::<NoFrustumCulling>(e).is_some() && world.get::<WarmUp>(e).is_some());
        let joint = world.get::<Transform>(e).expect("a transform").compute_affine();
        let inverse_bind = bevy::math::Affine3A::from_scale_rotation_translation(
            Vec3::ONE,
            Quat::from_rotation_y(2.0),
            Vec3::new(-40.0, 3.0, 25.0),
        );
        for v in [Vec3::ZERO, Vec3::new(30.0, -12.0, 45.0), Vec3::splat(-50.0)] {
            let world_pos = (joint * inverse_bind).transform_point3(v);
            assert!(world_pos.distance(NOWHERE) < 1.0, "{v} drawn at {world_pos}");
        }
        assert!(NOWHERE.length() > 1.0e6, "beyond every far plane");
    }

    #[test]
    fn the_warm_up_draws_go_after_their_frames() {
        let mut world = World::new();
        let plain = world.spawn(draw()).id();
        let skinned = spawn_skinned(&mut world.commands(), (), Handle::default(), 3);
        world.flush();
        for _ in 0..FRAMES {
            world.run_system_once(count_down).expect("the count runs");
            assert!(world.get_entity(plain).is_ok() && world.get_entity(skinned).is_ok());
        }
        world.run_system_once(count_down).expect("the count runs");
        assert!(world.get_entity(plain).is_err() && world.get_entity(skinned).is_err());
    }
}
