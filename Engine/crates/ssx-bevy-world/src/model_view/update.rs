use bevy::camera::RenderTarget;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::{block_on, poll_once};

use super::caps::{self, MAX_GPU_BYTES};
use super::gpu::{ReadyBoard, ViewParts};
use super::scene::{SceneAssets, Shared, spawn, target_image};
use super::spec::{ClipMode, Orbit};
use super::{MAX_VIEWS, ModelViews, RENDER_SLOT, SLOTS, Slot};
use crate::rider::anim::world_records;
use ssx_bevy_render::materials::character::CharacterMaterial;
use ssx_bevy_ui::{UiFrame, UiViewImages};

const FIRST_SIZE: UVec2 = UVec2::splat(256);
// PORT(choice): a view's camera has a 30° vertical field of view and, without a distance, stands where the subject's
// bounding sphere fills the narrower side to 90 %; the console had no model view.
const FOV_DEG: f32 = 30.0;
const FILL: f32 = 0.9;

#[derive(SystemParam)]
pub(super) struct Frame<'w, 's> {
    commands: Commands<'w, 's>,
    views: ResMut<'w, ModelViews>,
    ui: Option<Res<'w, UiFrame>>,
    time: Res<'w, Time<Real>>,
    board: Res<'w, ReadyBoard>,
    shown: Option<ResMut<'w, UiViewImages>>,
    assets: SceneAssets<'w>,
    transforms: Query<'w, 's, &'static mut Transform>,
    cameras: Query<
        'w,
        's,
        (&'static mut Camera, &'static mut RenderTarget, &'static mut Projection, &'static mut ViewParts),
    >,
    meshes: Query<'w, 's, &'static Mesh3d>,
    material_changes: MessageReader<'w, 's, AssetEvent<CharacterMaterial>>,
}

pub(super) fn update_views(mut f: Frame) {
    let now = f.time.elapsed_secs_f64();
    let modified: bevy::platform::collections::HashSet<AssetId<CharacterMaterial>> = f
        .material_changes
        .read()
        .filter_map(|e| match e {
            AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    let template = crate::rider::look::template_hash();
    let views = &mut *f.views;
    for scene in views.retired.drain(..) {
        scene.despawn(&mut f.commands);
    }
    if views.slots[RENDER_SLOT].is_none()
        && let Some(r) = views.waiting.pop_front()
    {
        match views.root() {
            Ok(root) => {
                let task = Some(views.spawn_load(&root, &r.job));
                let render = Some((r.id, r.size));
                let (owner, job, serial) = (r.owner, r.job, r.id.0);
                let slot = Slot {
                    owner,
                    serial,
                    job,
                    task,
                    scene: None,
                    previous: None,
                    failed: None,
                    render,
                    clock: now,
                    closing: false,
                    reading: false,
                };
                views.slots[RENDER_SLOT] = Some(slot);
            }
            Err(why) => views.finish(r.id, Err(why)),
        }
    }
    if views.shared.is_none() && views.slots.iter().flatten().any(|s| s.task.is_some()) {
        views.shared = Some(Shared::new(&mut f.assets));
    }
    for k in 0..SLOTS {
        let Some(mut s) = views.slots[k].take() else { continue };
        if s.closing {
            for scene in s.scene.take().into_iter().chain(s.previous.take()) {
                scene.despawn(&mut f.commands);
            }
            continue;
        }
        if s.scene.as_ref().is_some_and(|sc| f.cameras.get(sc.camera).is_err()) {
            for lost in s.scene.take().into_iter().chain(s.previous.take()) {
                lost.despawn(&mut f.commands);
            }
            if s.task.is_none() {
                s.task = views.root().ok().map(|root| views.spawn_load(&root, &s.job));
            }
        }
        let drawn =
            f.ui.as_ref()
                .filter(|_| k < MAX_VIEWS)
                .and_then(|ui| ui.views.iter().find(|(v, _)| *v as usize == k))
                .map(|v| v.1);
        if let Some(result) = s.task.as_mut().and_then(|t| block_on(poll_once(t))) {
            s.task = None;
            let keep = s.scene.as_ref().filter(|o| o.shown()).map_or(0, |o| o.held());
            let loaded = result.and_then(|l| {
                let size = s.render.map(|r| r.1).or(drawn.map(caps::render_size)).unwrap_or(FIRST_SIZE);
                let need = caps::target_bytes(size).saturating_add(l.cost.gpu_bytes());
                match caps::fits_gpu(views.held().saturating_add(keep), need) {
                    Ok(()) => Ok((l, size, true)),
                    Err(_) => caps::fits_gpu(views.held(), need).map(|()| (l, size, false)),
                }
            });
            if let Some(old) = s.previous.take() {
                old.despawn(&mut f.commands);
            }
            if let Some(old) = s.scene.take() {
                if matches!(loaded, Ok((.., true))) && old.shown() {
                    f.commands.entity(old.root).insert(Visibility::Hidden);
                    if let Ok((mut camera, ..)) = f.cameras.get_mut(old.camera) {
                        camera.is_active = false;
                    }
                    s.previous = Some(old);
                } else {
                    old.despawn(&mut f.commands);
                }
            }
            match loaded {
                Ok((l, size, _)) => {
                    let c = l.cost;
                    info!(
                        "model view {k}: {} loaded in {:.2} s ({} triangles, {} bytes of meshes, {} of textures, lit by \
                         {}){}",
                        s.job,
                        l.seconds,
                        c.triangles,
                        c.mesh_bytes,
                        c.texture_bytes,
                        l.light.name,
                        if l.notes.is_empty() { String::new() } else { format!("; {}", l.notes.join("; ")) }
                    );
                    if let Some((id, _)) = s.render {
                        views.keep_reads(id, l.reads.clone());
                        #[cfg(feature = "preview-server")]
                        views.keep_load(id, super::preview::LoadReport::of(&l));
                    }
                    let Some(shared) = views.shared.as_ref() else { continue };
                    s.failed = None;
                    s.scene = Some(spawn(&mut f.commands, &mut f.assets, shared, k, l, size));
                }
                Err(why) => {
                    warn!("model view {k}: {why}");
                    if let Some((id, _)) = s.render {
                        views.finish(id, Err(why));
                        continue;
                    }
                    s.failed = Some(why);
                }
            }
        }
        if let Some(scene) = s.scene.as_mut()
            && let Ok((mut camera, mut target, mut projection, mut parts)) = f.cameras.get_mut(scene.camera)
        {
            let wanted = s.render.map(|r| r.1).or(drawn.map(caps::render_size)).unwrap_or(scene.size);
            let restyled = scene.materials.iter().any(|id| modified.contains(id));
            if restyled && !scene.current() {
                scene.ready_frames = 0;
                scene.serial += 1;
            }
            // PORT(choice): a shown view whose materials change is drawn into a new target, its old picture shown
            // until the render world has the change (its meshes, textures and pipelines ready three frames in a row;
            // a new hook's pipeline compiles meanwhile, and a part whose pipeline is not ready is not drawn), so a
            // still view never shows a half-made change; with no GPU memory left for a second target it is drawn
            // into the shown one until the render world has it, as a changed camera is. The console had no model
            // view.
            let retarget = restyled && scene.current();
            if wanted != scene.size || retarget {
                let shown = scene.shown.as_ref().map_or(0, |(_, s)| caps::target_bytes(*s));
                let room = MAX_GPU_BYTES
                    .saturating_sub(views.held())
                    .saturating_sub(scene.cost.gpu_bytes())
                    .saturating_sub(shown);
                let size = within(wanted, room);
                if (size != scene.size || retarget) && size.min_element() > 0 {
                    scene.target = f.assets.images.add(target_image(size));
                    scene.size = size;
                    scene.ready_frames = 0;
                    scene.serial += 1;
                    *target = RenderTarget::Image(scene.target.clone().into());
                } else if retarget {
                    scene.ready_frames = 0;
                    scene.serial += 1;
                    scene.settling = true;
                }
            }
            let pending = scene.materials.iter().filter_map(|id| f.assets.characters.get(*id)).any(hook_pending)
                || scene.objects.iter().filter_map(|id| f.assets.objects.get(*id)).any(hook_pending);
            if parts.hooks_pending != pending {
                parts.hooks_pending = pending;
            }
            if camera.is_active {
                scene.count_ready(!pending && f.board.ready(scene.camera, scene.serial));
                if scene.ready_frames >= super::scene::READY_FRAMES {
                    scene.settling = false;
                }
            }
            // PORT(choice): a shown view draws again only when its picture changes (a looping clip plays, its camera
            // or size or one of its materials changed, a part draws a package's hook, whose picture may change with
            // the time); a still subject under an unchanged camera keeps the picture its target holds. The console
            // had no model view.
            let looping = scene.clip.is_some() && matches!(s.job.clip().map(|c| c.mode), Some(ClipMode::Loop));
            let hooked = scene.materials.iter().any(|id| {
                let m = f.assets.characters.get(*id);
                m.and_then(|m| m.extension.hook).is_some_and(|h| h != template)
            });
            let now_as = (*s.job.orbit(), scene.size);
            if scene.current() && scene.drawn_as.is_some_and(|d| d != now_as) {
                scene.ready_frames = 0;
                scene.serial += 1;
                scene.settling = true;
            }
            let changed = looping || hooked || scene.settling || scene.drawn_as != Some(now_as);
            let active = s.render.is_some() || !scene.current() || (drawn.is_some() && changed);
            if active && scene.current() {
                scene.drawn_as = Some(now_as);
            }
            if camera.is_active != active {
                camera.is_active = active;
            }
            let aspect = scene.size.x as f32 / scene.size.y.max(1) as f32;
            let (eye, turn, p) = orbit(scene.bounds, s.job.orbit(), aspect);
            *projection = Projection::Perspective(p);
            if let Ok(mut t) = f.transforms.get_mut(scene.camera) {
                *t = eye;
            }
            if let Ok(mut t) = f.transforms.get_mut(scene.root) {
                *t = turn;
            }
            if let Some(rig) = &mut scene.rig {
                let seconds = (now - s.clock) as f32;
                let mode = s.job.clip().map_or(ClipMode::Loop, |c| c.mode);
                let clip = scene.clip.as_ref().map(|c| (c, mode));
                match (&mut rig.pass, clip) {
                    (Some(pass), clip) => pass.records((&rig.graph, &rig.bind), clip, seconds, &mut scene.records),
                    (None, Some((clip, mode))) => {
                        let frame = match mode {
                            ClipMode::Hold { seconds } => clip.frame_at(seconds, false),
                            ClipMode::Loop => clip.frame_at(seconds, true),
                        };
                        scene.pose.clone_from(&rig.bind);
                        clip.sample_into(frame, &mut scene.pose);
                        scene.records = world_records(&rig.graph, &scene.pose, Vec3::ZERO);
                    }
                    (None, None) => scene.records.clear(),
                }
                for (&e, r) in scene.nodes.iter().zip(&scene.records) {
                    if let Ok(mut t) = f.transforms.get_mut(e) {
                        *t = Transform { translation: r.p, rotation: r.q, scale: r.s };
                    }
                }
            }
            if scene.shown()
                && let Some(old) = s.previous.take()
            {
                old.despawn(&mut f.commands);
            }
            if !scene.current() || scene.settling {
                parts.meshes = scene.parts.iter().filter_map(|&e| f.meshes.get(e).ok()).map(|m| m.id()).collect();
                parts.images.clone_from(&scene.images);
                let masks = scene.materials.iter().filter_map(|id| f.assets.characters.get(*id));
                parts.images.extend(masks.map(|m| m.extension.part_mask.id()));
                parts.images.push(scene.target.id());
                parts.serial = scene.serial;
            }
        }
        views.slots[k] = Some(s);
    }
    let shown: Vec<Option<AssetId<Image>>> = (0..MAX_VIEWS)
        .map(|k| {
            let s = views.slots[k].as_ref()?;
            let shown = |sc: &Option<super::scene::Scene>| sc.as_ref()?.shown.as_ref().map(|(h, _)| h.id());
            shown(&s.scene).or_else(|| shown(&s.previous))
        })
        .collect();
    if let Some(mut images) = f.shown
        && images.0.get(..MAX_VIEWS) != Some(&shown[..])
    {
        if images.0.len() < MAX_VIEWS {
            images.0.resize(MAX_VIEWS, None);
        }
        images.0[..MAX_VIEWS].clone_from_slice(&shown);
    }
    if !views.busy() {
        views.shared = None;
    }
}

fn hook_pending<M: ssx_bevy_render::hooks::runtime::HookedMaterial>(m: &M) -> bool {
    m.hook_wanted().is_some_and(|(hash, key)| {
        let drawn = ssx_bevy_render::hooks::runtime::drawn(*hash, key);
        m.hook_drawn() != (drawn, drawn.map_or(0, ssx_bevy_render::hooks::runtime::epoch))
    })
}

fn within(wanted: UVec2, room: u64) -> UVec2 {
    let need = caps::target_bytes(wanted);
    if need <= room {
        return wanted;
    }
    let k = (room as f64 / need as f64).sqrt();
    UVec2::new((wanted.x as f64 * k).floor() as u32, (wanted.y as f64 * k).floor() as u32)
}

// PORT(choice): the yaw turns the subject about the vertical through the target (a turntable under the preset's fixed
// light), the pitch raises the camera over the target and the distance moves it along its line of sight, so a turned
// rider keeps its lighting as a menu's turntable would; the console had no model view.
fn orbit((lo, hi): (Vec3, Vec3), o: &Orbit, aspect: f32) -> (Transform, Transform, PerspectiveProjection) {
    let centre = (lo + hi) * 0.5;
    let radius = ((hi - lo) * 0.5).length().max(0.01);
    let target = o.target.map(Vec3::from_array).unwrap_or(centre);
    let fov = FOV_DEG.to_radians();
    let narrow = fov.min(2.0 * ((fov * 0.5).tan() * aspect).atan());
    let distance = o.distance.unwrap_or(radius / (narrow * 0.5).sin() / FILL);
    let pitch = o.pitch.to_radians();
    let eye = target + Vec3::new(0.0, pitch.sin(), pitch.cos()) * distance;
    let camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    let yaw = Quat::from_rotation_y(o.yaw.to_radians());
    let turn = Transform { translation: target - yaw * target, rotation: yaw, scale: Vec3::ONE };
    let reach = radius + (target - centre).length();
    let near = ((distance - reach) * 0.5).max(distance * 1.0e-3).max(1.0e-3);
    let projection =
        PerspectiveProjection { fov, aspect_ratio: aspect, near, far: distance + reach + 1.0, ..default() };
    (camera, turn, projection)
}
