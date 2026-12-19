use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use ssx_assets::content::GameContent;
use ssx_content::ContentId;
use ssx_content::live::{ImageRef, LiveId};
use ssx_content::rider::SLOTS;
use ssx_script::host::game::GameFrame;
use ssx_script::host::game::look::{LookOrders, LookSync, MAX_READ_SIDE, Pixels, ReadDone, ReadOrder, SlotLook};
use ssx_ui::image::ImageData;

use super::view::LiveImage;
use crate::render::hooks::runtime::{self, HookRequest, HookState};
use crate::rider::look::{LookHook, apply, checked_texels, load_mask, mask_image};
use crate::rider::material::{CharacterLook, CharacterMaterial, CharacterParams};
use crate::rider::skin::PartSlot;

// PORT(choice): a package's part masks hold at most 64 MiB of texels in all (its 16 slots' 8 masks could otherwise hold
// 2 GiB at 2 048 a side); a mask past that is not drawn and the package is told. A mask is made when a look names it
// and let go when none does. The console had no looks.
const MAX_MASK_BYTES: u64 = 64 << 20;

struct Mask {
    handle: Handle<Image>,
    bytes: u64,
    package: String,
}

enum ContentMask {
    Loading(Task<Result<Image, String>>),
    Ready(Mask),
    Failed,
}

struct LiveMask {
    picture: Arc<ImageData>,
    mask: Option<Mask>,
}

#[derive(Default)]
pub(in crate::script) struct Looks {
    wanted: Option<Arc<LookSync>>,
    slots: BTreeMap<u32, (u64, Arc<SlotLook>)>,
    serial: u64,
    content: Option<Arc<GameContent>>,
    content_masks: BTreeMap<ContentId, ContentMask>,
    live_masks: BTreeMap<LiveId, LiveMask>,
    started: BTreeSet<u64>,
    reads_wanted: Vec<ReadOrder>,
    reads: Vec<(ReadOrder, Task<Result<Pixels, String>>)>,
    done: Vec<ReadDone>,
    refused: Vec<(String, String)>,
    watch: BTreeMap<(String, u64), String>,
    told: BTreeSet<(String, u64)>,
    clear: bool,
    declared: Vec<u64>,
}

// PORT(choice): of the hooks the running packages declare, the first 4 (by package name, then file) are requested when
// the package starts and their pipelines made at a level's start (`rider::look::warm_looks`); a package may declare
// 256 shader files, and each hook composes on a worker for about 3.5 s (the family's 416 def sets) while the level's
// start waits for it, so the others compose, and their pipelines are made, when a look first names them. The console
// had no looks.
pub(in crate::script) const WARMED_HOOKS: usize = 4;

impl Looks {
    pub(in crate::script) fn take(&mut self, o: &mut LookOrders, content: &Arc<GameContent>) {
        if self.content.is_none() {
            self.content = Some(content.clone());
        }
        if let Some(w) = o.wanted.take() {
            self.want(w);
        }
    }

    fn want(&mut self, w: Arc<LookSync>) {
        if self.wanted.as_ref().is_some_and(|old| Arc::ptr_eq(old, &w)) {
            return;
        }
        let mut slots = BTreeMap::new();
        for (slot, l) in &w.looks {
            let serial = match self.slots.get(slot) {
                Some((serial, old)) if Arc::ptr_eq(old, l) => *serial,
                _ => {
                    self.serial += 1;
                    if let Some((file, text)) = &l.hook {
                        let hash = runtime::request(HookRequest::character(file, text.clone()));
                        self.watch.insert((l.package.clone(), hash), file.clone());
                    }
                    self.serial
                }
            };
            slots.insert(*slot, (serial, l.clone()));
        }
        self.slots = slots;
        self.told.retain(|(package, _)| w.looks.values().any(|l| &l.package == package));
        let listed = |request: u64| w.reads.iter().any(|r| r.request == request);
        self.started.retain(|r| listed(*r));
        self.reads_wanted.retain(|r| listed(r.request));
        self.reads.retain(|(r, _)| listed(r.request));
        for r in &w.reads {
            if self.started.insert(r.request) {
                self.reads_wanted.push(r.clone());
            }
        }
        self.wanted = Some(w);
    }

    pub(in crate::script) fn declare(&mut self, hooks: Vec<ssx_script::host::DeclaredHook>) {
        self.declared.clear();
        for hook in hooks.into_iter().take(WARMED_HOOKS) {
            let hash = runtime::request(HookRequest::character(&hook.file, hook.text));
            if !self.declared.contains(&hash) {
                self.declared.push(hash);
            }
        }
    }

    pub(in crate::script) fn clear(&mut self) {
        self.wanted = None;
        self.slots.clear();
        self.started.clear();
        self.reads_wanted.clear();
        self.reads.clear();
        self.done.clear();
        self.refused.clear();
        self.watch.clear();
        self.told.clear();
        self.clear = true;
    }

    pub(super) fn fill(&mut self, f: &mut GameFrame) {
        f.look.reads = std::mem::take(&mut self.done);
        f.look.refused = std::mem::take(&mut self.refused);
    }

    fn run_reads(&mut self) {
        for order in self.reads_wanted.drain(..) {
            let Some(content) = self.content.clone() else {
                let result = Err("the game has no content".to_string());
                self.done.push(ReadDone { request: order.request, package: order.package, result });
                continue;
            };
            let o = order.clone();
            let task = AsyncComputeTaskPool::get().spawn(async move { read_texture(&content, &o) });
            self.reads.push((order, task));
        }
        let mut i = 0;
        while i < self.reads.len() {
            match block_on(poll_once(&mut self.reads[i].1)) {
                Some(result) => {
                    let (o, _) = self.reads.swap_remove(i);
                    self.done.push(ReadDone { request: o.request, package: o.package, result });
                }
                None => i += 1,
            }
        }
    }

    fn mask_bytes(&self, package: &str) -> u64 {
        let content = self.content_masks.values().filter_map(|m| match m {
            ContentMask::Ready(m) if m.package == package => Some(m.bytes),
            _ => None,
        });
        let live = self.live_masks.values().filter_map(|l| l.mask.as_ref()).filter(|m| m.package == package);
        content.sum::<u64>() + live.map(|m| m.bytes).sum::<u64>()
    }

    fn run_masks(&mut self, views: &super::view::Views, images: &mut Assets<Image>) {
        let mut content = BTreeMap::new();
        let mut live = BTreeMap::new();
        for (_, l) in self.slots.values() {
            for m in &l.look.masks {
                match &m.image {
                    ImageRef::Content(id) => _ = content.insert(id.clone(), l.package.clone()),
                    ImageRef::Live(id) => _ = live.insert(id.clone(), l.package.clone()),
                }
            }
        }
        self.content_masks.retain(|id, _| content.contains_key(id));
        self.live_masks.retain(|id, _| live.contains_key(id));
        for (id, package) in content {
            let polled = match self.content_masks.get_mut(&id) {
                None => {
                    let Some(c) = self.content.clone() else { continue };
                    let i = id.clone();
                    let task = AsyncComputeTaskPool::get().spawn(async move { load_mask(&c, &i) });
                    self.content_masks.insert(id, ContentMask::Loading(task));
                    continue;
                }
                Some(ContentMask::Loading(task)) => match block_on(poll_once(task)) {
                    Some(polled) => polled,
                    None => continue,
                },
                Some(_) => continue,
            };
            let made = polled.and_then(|image| {
                let bytes = u64::from(image.width()) * u64::from(image.height()) * 4;
                self.fits(&package, bytes).map(|()| (image, bytes))
            });
            let state = match made {
                Ok((image, bytes)) => ContentMask::Ready(Mask { handle: images.add(image), bytes, package }),
                Err(why) => {
                    self.refused.push((package, format!("mask {id}: {why}")));
                    ContentMask::Failed
                }
            };
            self.content_masks.insert(id, state);
        }
        for (id, package) in live {
            let picture = match views.resolve(&id) {
                Some(LiveImage::Picture(p)) => p,
                _ => {
                    self.live_masks.remove(&id);
                    continue;
                }
            };
            if self.live_masks.get(&id).is_some_and(|m| Arc::ptr_eq(&m.picture, &picture)) {
                continue;
            }
            self.live_masks.remove(&id);
            let bytes = picture.rgba.len() as u64;
            let made = picture_mask(&picture).and_then(|image| self.fits(&package, bytes).map(|()| image));
            let mask = match made {
                Ok(image) => Some(Mask { handle: images.add(image), bytes, package }),
                Err(why) => {
                    self.refused.push((package, format!("mask {id}: {why}")));
                    None
                }
            };
            self.live_masks.insert(id, LiveMask { picture, mask });
        }
    }

    fn fits(&self, package: &str, bytes: u64) -> Result<(), String> {
        let held = self.mask_bytes(package);
        if held + bytes > MAX_MASK_BYTES {
            return Err(format!(
                "{bytes} bytes over the package's {} MiB of masks ({held} held)",
                MAX_MASK_BYTES >> 20
            ));
        }
        Ok(())
    }

    fn mask(&self, image: &ImageRef) -> Option<Handle<Image>> {
        match image {
            ImageRef::Content(id) => match self.content_masks.get(id) {
                Some(ContentMask::Ready(m)) => Some(m.handle.clone()),
                _ => None,
            },
            ImageRef::Live(id) => self.live_masks.get(id).and_then(|l| l.mask.as_ref()).map(|m| m.handle.clone()),
        }
    }

    fn run_watch(&mut self) {
        let mut settled = Vec::new();
        for ((package, hash), file) in &self.watch {
            match runtime::state(*hash) {
                Some(HookState::Composing) => {}
                Some(HookState::Refused(why)) => {
                    if self.told.insert((package.clone(), *hash)) {
                        self.refused.push((package.clone(), format!("{file}: not drawn: {why}")));
                    }
                    settled.push((package.clone(), *hash));
                }
                _ => settled.push((package.clone(), *hash)),
            }
        }
        for key in settled {
            self.watch.remove(&key);
        }
    }
}

#[derive(Clone, Debug)]
struct Original {
    params: CharacterParams,
    look: CharacterLook,
    part_mask: Handle<Image>,
    hook_wanted: Option<(u64, String)>,
    look_hook: Option<LookHook>,
    alpha: Option<(AlphaMode, Vec4)>,
}

impl Original {
    fn of(m: &CharacterMaterial, look_hook: Option<&LookHook>) -> Self {
        let e = &m.extension;
        Original {
            params: e.params,
            look: e.look,
            part_mask: e.part_mask.clone(),
            hook_wanted: e.hook_wanted.clone(),
            look_hook: look_hook.cloned(),
            alpha: None,
        }
    }

    fn restore(&self, m: &mut CharacterMaterial) {
        let e = &mut m.extension;
        e.params = self.params;
        e.look = self.look;
        e.part_mask = self.part_mask.clone();
        e.hook_wanted = self.hook_wanted.clone();
        e.hook = self.hook_wanted.as_ref().and_then(|(h, key)| runtime::drawn(*h, key));
        e.hook_epoch = e.hook.map_or(0, runtime::epoch);
        if let Some((mode, shadow)) = self.alpha {
            m.base.alpha_mode = mode;
            m.extension.shadow_alpha = shadow;
        }
    }
}

#[derive(Component)]
pub(crate) struct LookShown {
    key: (u64, Option<AssetId<Image>>),
    original: Original,
}

type WornPart = (
    Entity,
    &'static PartSlot,
    &'static MeshMaterial3d<CharacterMaterial>,
    Option<&'static LookShown>,
    Option<&'static LookHook>,
);

pub(in crate::script) fn run(
    mut level2: ResMut<super::Level2>,
    parts: Query<WornPart>,
    mut materials: ResMut<Assets<CharacterMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
    mut warmed: ResMut<crate::rider::look::LookHooks>,
) {
    let l2 = &mut *level2;
    let hooks = if l2.api >= 2 && !l2.shell.session {
        std::iter::once(crate::rider::look::template()).chain(l2.look.declared.iter().copied()).collect()
    } else {
        Vec::new()
    };
    if warmed.0 != hooks {
        warmed.0 = hooks;
    }
    let looks = &mut l2.look;
    if std::mem::take(&mut looks.clear) {
        looks.content_masks.clear();
        looks.live_masks.clear();
    }
    looks.run_reads();
    looks.run_masks(&l2.views, &mut images);
    for (entity, part, material, shown, look_hook) in &parts {
        let want = looks.slots.get(&part.slot);
        let mask = want
            .and_then(|(_, l)| part.diffuse.as_ref().and_then(|d| l.look.mask_of(d)))
            .and_then(|image| looks.mask(image));
        let key = want.map(|(serial, _)| (*serial, mask.as_ref().map(Handle::id)));
        if key == shown.map(|s| s.key) {
            continue;
        }
        let Some(mut m) = materials.get_mut(&material.0) else { continue };
        let mut look_hook = look_hook.cloned();
        if let Some(s) = shown {
            s.original.restore(&mut m);
            look_hook.clone_from(&s.original.look_hook);
        }
        match (want, key) {
            (Some((_, look)), Some(key)) => {
                let diffuse = part.diffuse.as_ref().map_or("no diffuse texture".to_string(), ToString::to_string);
                let masked = if mask.is_some() { "its mask" } else { "no mask" };
                let slot = SLOTS.get(part.slot as usize).copied().unwrap_or("no slot");
                info!("look of {} on {slot}: {diffuse}, {masked}", look.package);
                let mut original = Original::of(&m, look_hook.as_ref());
                let hook = look.hook.as_ref().map(|(file, text)| (file.as_str(), text));
                let applied = apply(&mut m, &look.look, hook, mask, part.slot);
                original.alpha = applied.switched;
                if let Some((hash, file)) = &applied.wanted {
                    looks.watch.insert((look.package.clone(), *hash), file.clone());
                }
                look_hook = LookHook::of(&applied, &look.package);
                commands.entity(entity).insert(LookShown { key, original });
            }
            _ => _ = commands.entity(entity).remove::<LookShown>(),
        }
        match look_hook {
            Some(h) => _ = commands.entity(entity).insert(h),
            None => _ = commands.entity(entity).remove::<LookHook>(),
        }
    }
    looks.run_watch();
}

fn read_texture(content: &GameContent, order: &ReadOrder) -> Result<Pixels, String> {
    let found = content.texture(&order.texture, &ssx_content::texture::Want::PLANE).map_err(|e| e.to_string())?;
    let level = found
        .texture
        .levels
        .iter()
        .find(|l| l.width <= MAX_READ_SIDE && l.height <= MAX_READ_SIDE)
        .ok_or_else(|| format!("{}: no level within {MAX_READ_SIDE} a side", order.texture))?;
    let texels = level.images.first().ok_or("no texels")?;
    let size = u64::from(level.width) * u64::from(level.height) * 4;
    if level.width == 0 || level.height == 0 || texels.len() as u64 != size {
        return Err(format!("{}: not decoded to 8-bit RGBA texels", order.texture));
    }
    Ok(Pixels { width: level.width, height: level.height, rgba: Arc::from(texels.as_slice()) })
}

fn picture_mask(p: &ImageData) -> Result<Image, String> {
    checked_texels(&p.source, p.width, p.height, &p.rgba)?;
    Ok(mask_image(p.width, p.height, p.rgba.clone()))
}

#[cfg(test)]
mod tests;
