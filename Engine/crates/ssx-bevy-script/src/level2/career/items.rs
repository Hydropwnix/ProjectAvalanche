use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};

use ssx_assets::career::profile::made::{MadeItem, MadeTexture};
use ssx_assets::content::GameContent;
use ssx_content::hash::ContentHash;
use ssx_content::item::ItemId;
use ssx_content::item::TextureParam;
use ssx_content::item::copies;
use ssx_content::item::look::{ItemLook, ItemMask};
use ssx_content::item::{MAX_PACKAGE_TEXTURE_BYTES, MAX_PROFILE_TEXTURE_BYTES, MAX_TEXTURE_FILE, MAX_TEXTURE_SIDE};
use ssx_content::texture::{TextureSettings, Want, decode_file};
use ssx_content::user::{FileKind, UserFolder, UserId};
use ssx_content::{ContentId, Kind};
use ssx_gfx::image::ImageData;
use ssx_script::host::game::items::{ImageRef, LookSpec, MaskSpec, TextureSpec};
use ssx_ui::game::fe::setup::drawn_item;

pub(super) enum Picture {
    Content(ContentId),
    User { root: PathBuf, id: UserId },
    Rgba(Arc<ImageData>),
}

pub(super) struct Asked {
    pub material: String,
    pub param: Option<TextureParam>,
    pub picture: Picture,
}

pub(super) fn picture_of(
    views: &super::super::view::Views,
    package: &str,
    image: &ImageRef,
    at: &str,
) -> Result<Picture, String> {
    Ok(match image {
        ImageRef::Content(id) => Picture::Content(id.clone()),
        ImageRef::User(id) => {
            let root = super::super::files::roots(None).user.ok_or("there is no folder of user files")?;
            Picture::User { root, id: id.clone() }
        }
        ImageRef::Generated(name) => {
            let (_, image) = views
                .picture(package, name)
                .ok_or_else(|| format!("{at}: the generated image {name} is not made (draw it first)"))?;
            Picture::Rgba(image)
        }
    })
}

pub(super) fn asked(
    views: &super::super::view::Views,
    package: &str,
    textures: &[TextureSpec],
    masks: &[MaskSpec],
) -> Result<Vec<Asked>, String> {
    let mut out = Vec::new();
    for (i, t) in textures.iter().enumerate() {
        let picture = picture_of(views, package, &t.image, &format!("textures[{}]", i + 1))?;
        out.push(Asked { material: t.material.clone(), param: Some(t.param), picture });
    }
    for (i, m) in masks.iter().enumerate() {
        let picture = picture_of(views, package, &m.image, &format!("look.masks[{}]", i + 1))?;
        out.push(Asked { material: m.material.clone(), param: None, picture });
    }
    Ok(out)
}

pub(super) fn look_of(spec: &LookSpec) -> ItemLook {
    let v = &spec.values;
    ItemLook { hook: v.hook.clone(), masks: Vec::new(), parts: v.parts.clone(), whole: v.whole }
}

pub(super) fn with_masks(look: Option<ItemLook>, masks: Vec<ItemMask>) -> Option<ItemLook> {
    look.map(|l| ItemLook { masks, ..l })
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct BaseLook {
    pub rider: String,
    pub slot: i64,
    pub descriptions: [u32; 2],
}

pub(super) struct Job {
    pub content: Arc<GameContent>,
    pub folder: PathBuf,
    pub base: ContentId,
    pub look: BaseLook,
    pub asked: Vec<Asked>,
    pub package_named: BTreeSet<ContentHash>,
    pub profile_named: BTreeSet<ContentHash>,
}

pub(super) fn named_copies<'a>(
    made: impl IntoIterator<Item = (&'a ItemId, &'a MadeItem)>,
    item: &ItemId,
    package: &str,
) -> (BTreeSet<ContentHash>, BTreeSet<ContentHash>) {
    let (mut of_package, mut of_profile) = (BTreeSet::new(), BTreeSet::new());
    for (id, m) in made.into_iter().filter(|(id, _)| *id != item) {
        if id.package() == package {
            of_package.extend(m.copies());
        }
        of_profile.extend(m.copies());
    }
    (of_package, of_profile)
}

pub(super) struct Copied {
    pub textures: Result<(Vec<MadeTexture>, Vec<ItemMask>), String>,
    pub written: Vec<ContentHash>,
}

#[derive(Default)]
pub(super) struct Worker {
    running: Option<Mutex<Receiver<Copied>>>,
    materials: Arc<Mutex<BTreeMap<BaseLook, Arc<BTreeSet<String>>>>>,
}

impl Worker {
    pub(super) fn busy(&self) -> bool {
        self.running.is_some()
    }

    pub(super) fn start(&mut self, job: Job) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let materials = self.materials.clone();
        std::thread::Builder::new()
            .name("item-textures".into())
            .spawn(move || {
                let _ = tx.send(copy(job, &materials));
            })
            .map_err(|e| format!("no thread for the item's textures ({e})"))?;
        self.running = Some(Mutex::new(rx));
        Ok(())
    }

    pub(super) fn poll(&mut self) -> Option<Copied> {
        let rx = self.running.as_mut()?.get_mut().unwrap_or_else(PoisonError::into_inner);
        let copied = match rx.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(c) => c,
            Err(TryRecvError::Disconnected) => {
                Copied { textures: Err("the textures' thread ended without an answer".into()), written: Vec::new() }
            }
        };
        self.running = None;
        Some(copied)
    }
}

fn copy(job: Job, materials: &Mutex<BTreeMap<BaseLook, Arc<BTreeSet<String>>>>) -> Copied {
    let mut written = Vec::new();
    let textures = copy_into(&job, materials, &mut written);
    Copied { textures, written }
}

fn copy_into(
    job: &Job,
    materials: &Mutex<BTreeMap<BaseLook, Arc<BTreeSet<String>>>>,
    written: &mut Vec<ContentHash>,
) -> Result<(Vec<MadeTexture>, Vec<ItemMask>), String> {
    let known = materials.lock().unwrap_or_else(PoisonError::into_inner).get(&job.look).cloned();
    let known = match known {
        Some(m) => m,
        None => {
            let item =
                drawn_item(job.look.slot).ok_or_else(|| format!("{}: a rider wears nothing of its slot", job.base))?;
            let read = ssx_assets::content::characters::dress::look_materials(
                job.content.big_root(),
                &job.look.rider,
                item,
                job.look.descriptions,
            )
            .map_err(|e| format!("{}: its look does not read: {e:#}", job.base))?;
            let read = Arc::new(read);
            materials.lock().unwrap_or_else(PoisonError::into_inner).insert(job.look.clone(), read.clone());
            read
        }
    };
    for (i, a) in job.asked.iter().enumerate() {
        if !known.contains(&a.material) {
            let names: Vec<&str> = known.iter().map(String::as_str).collect();
            return Err(format!(
                "{}: {} is not a material of {}'s look ({})",
                named_at(&job.asked, i),
                a.material,
                job.base,
                names.join(", ")
            ));
        }
    }
    let sum = |m: &BTreeMap<ContentHash, u64>| m.values().sum::<u64>();
    let mut package = copies::sizes(&job.folder, job.package_named.iter().copied());
    let mut profile = copies::sizes(&job.folder, job.profile_named.iter().copied());
    let (mut out, mut masks) = (Vec::new(), Vec::new());
    for (i, a) in job.asked.iter().enumerate() {
        let at = |e: String| format!("{}: {e}", named_at(&job.asked, i));
        let (width, height, rgba) = picture(&job.content, &a.picture).map_err(at)?;
        let png = copies::encode(width, height, &rgba).map_err(at)?;
        let hash = ContentHash::of(&png);
        let size = png.len() as u64;
        package.entry(hash).or_insert(size);
        profile.entry(hash).or_insert(size);
        if sum(&package) > MAX_PACKAGE_TEXTURE_BYTES {
            return Err(at(format!(
                "the package's items' textures would hold {} bytes (at most {MAX_PACKAGE_TEXTURE_BYTES})",
                sum(&package)
            )));
        }
        if sum(&profile) > MAX_PROFILE_TEXTURE_BYTES {
            return Err(at(format!(
                "the profile's item textures would hold {} bytes (at most {MAX_PROFILE_TEXTURE_BYTES})",
                sum(&profile)
            )));
        }
        let hash = copies::write(&job.folder, &png).map_err(at)?;
        written.push(hash);
        match a.param {
            Some(param) => out.push(MadeTexture { material: a.material.clone(), param, hash }),
            None => masks.push(ItemMask { material: a.material.clone(), hash }),
        }
    }
    Ok((out, masks))
}

fn named_at(asked: &[Asked], i: usize) -> String {
    let (kind, before) = match asked[i].param {
        Some(_) => ("textures", asked[..i].iter().filter(|a| a.param.is_some()).count()),
        None => ("look.masks", asked[..i].iter().filter(|a| a.param.is_none()).count()),
    };
    format!("{kind}[{}]", before + 1)
}

fn picture(content: &GameContent, p: &Picture) -> Result<(u32, u32, Vec<u8>), String> {
    let side = |w: u32, h: u32, what: &str| {
        if w == 0 || h == 0 || w > MAX_TEXTURE_SIDE || h > MAX_TEXTURE_SIDE {
            return Err(format!("{what} is {w} × {h}; an item's texture is 1 to {MAX_TEXTURE_SIDE} pixels a side"));
        }
        Ok(())
    };
    match p {
        Picture::Rgba(image) => {
            side(image.width, image.height, &image.source)?;
            Ok((image.width, image.height, image.rgba.clone()))
        }
        Picture::Content(id) => {
            if id.kind() != Kind::Texture {
                return Err(format!("{id} is not a texture"));
            }
            let found = content.texture(id, &Want::PLANE).map_err(|e| e.to_string())?;
            let level = found.texture.levels.first().ok_or_else(|| format!("{id}: no texels"))?;
            side(level.width, level.height, &id.to_string())?;
            let rgba = level.images.first().cloned().ok_or_else(|| format!("{id}: no texels"))?;
            Ok((level.width, level.height, rgba))
        }
        Picture::User { root, id } => {
            let folder = UserFolder::open(root, id.package())?;
            let listing = folder.list(id.kind())?;
            let file = listing.find(id.name()).ok_or_else(|| format!("{id}: no such file"))?;
            if id.kind() == FileKind::Movie {
                let (w, h, rgba) =
                    super::super::files::still::first_picture(&folder, &file.file).map_err(|e| format!("{id}: {e}"))?;
                side(w, h, &id.to_string())?;
                return Ok((w, h, rgba));
            }
            if id.kind() != FileKind::Image {
                return Err(format!("{id} is not a picture"));
            }
            let bytes = folder.read(FileKind::Image, &file.file, MAX_TEXTURE_FILE)?;
            let texture = decode_file(&file.file, &bytes, &TextureSettings::default(), &copies::limits())
                .map_err(|e| format!("{id}: {e}"))?;
            let level = texture.levels.first().ok_or_else(|| format!("{id}: no texels"))?;
            side(level.width, level.height, &id.to_string())?;
            let rgba = level.images.first().cloned().ok_or_else(|| format!("{id}: no texels"))?;
            Ok((level.width, level.height, rgba))
        }
    }
}

#[cfg(test)]
mod tests;
