use std::collections::BTreeSet;

use eframe::egui;
use ssx_assets::content::mods::ModFolder;
use ssx_modindex::Media;

use crate::app::Launcher;
use crate::jobs::Background;
use crate::mod_icons::{self, Kept, Read};
use crate::mod_list::Snapshot;
use crate::mods_index::Picture;
use crate::mods_record::Record;

type Fetched = (u64, Media, Result<(Picture, Option<String>), String>);

#[derive(Default)]
pub struct Icons {
    kept: Kept,
    read_for: Option<BTreeSet<u64>>,
    reading: Option<Background<Read>>,
    broken: BTreeSet<u64>,
    tried: BTreeSet<u64>,
    fetching: Option<Background<Fetched>>,
}

impl Icons {
    pub fn working(&self) -> bool {
        self.reading.is_some() || self.fetching.is_some()
    }

    pub fn read_again(&mut self) {
        self.read_for = None;
    }
}

pub fn record_of<'a>(snapshot: &'a Snapshot, row: &ModFolder) -> Option<&'a Record> {
    let record = snapshot.records.get(&row.folder)?;
    let manifest = row.package.as_ref().ok()?;
    let same = manifest.resource.name == record.name && manifest.resource.version.to_string() == record.version;
    same.then_some(record)
}

impl Launcher {
    pub(super) fn mod_picture(&self, snapshot: &Snapshot, row: &ModFolder) -> Option<crate::ui::parts::Picture> {
        let record = record_of(snapshot, row)?;
        let indexed = || {
            let project = self.browse.index()?.project(&record.name)?;
            (project.repo.id == record.repo_id).then_some(project.icon.as_ref()?)
        };
        let media = self.icons.kept.get(record.repo_id).filter(|_| !self.icons.broken.contains(&record.repo_id));
        let media = media.or_else(indexed)?;
        let texture = self.browse.textures.handle(&media.file)?;
        Some(crate::ui::parts::Picture {
            texture: texture.id(),
            size: egui::vec2(media.width as f32, media.height as f32),
        })
    }

    pub(super) fn mod_icons(&mut self, ctx: &egui::Context, fetch: bool) {
        let Some(s) = &self.mods.snapshot else { return };
        let wanted: BTreeSet<u64> = s.rows.iter().filter_map(|row| record_of(s, row)).map(|r| r.repo_id).collect();
        if let Some(read) = self.icons.reading.as_ref().and_then(Background::take) {
            self.icons.reading = None;
            if let Some(note) = &read.note {
                ssx_core::eprintln!("mod icons: none is used, they are fetched again: {note}");
            }
            self.icons.broken.clear();
            for (id, media, picture) in read.pictures {
                match picture {
                    Ok(picture) => self.browse.textures.insert(ctx, &media.file, picture),
                    Err(e) => {
                        ssx_core::eprintln!("mod icons: {} is fetched again: {e}", media.file);
                        self.icons.broken.insert(id);
                    }
                }
            }
            self.icons.kept = read.kept;
        }
        if self.icons.read_for.as_ref() != Some(&wanted) && self.icons.reading.is_none() {
            let app = self.app_dir.clone();
            let ids = wanted.clone();
            self.icons.reading = Some(Background::spawn(ctx, move || mod_icons::read_all(&app, &ids)));
            self.icons.read_for = Some(wanted.clone());
        }
        if let Some((id, media, result)) = self.icons.fetching.as_ref().and_then(Background::take) {
            self.icons.fetching = None;
            match result {
                Ok((picture, note)) => {
                    self.browse.textures.insert(ctx, &media.file, picture);
                    if let Some(note) = note {
                        ssx_core::eprintln!("mod icons: {} is shown but not kept: {note}", media.file);
                    }
                    self.icons.kept.insert(id, media);
                    self.icons.broken.remove(&id);
                }
                Err(e) => ssx_core::eprintln!("mod icons: {} is not shown: {e}", media.file),
            }
        }
        if fetch && self.icons.reading.is_none() && self.icons.fetching.is_none() && self.browse.job.is_none() {
            self.fetch_next_icon(ctx, &wanted);
        }
    }

    fn fetch_next_icon(&mut self, ctx: &egui::Context, wanted: &BTreeSet<u64>) {
        let icons = &self.icons;
        let missing =
            |id: &&u64| (icons.kept.get(**id).is_none() || icons.broken.contains(*id)) && !icons.tried.contains(*id);
        let Some(&id) = wanted.iter().find(missing) else { return };
        self.browse.ensure_started(ctx);
        let Some(loaded) = &self.browse.loaded else { return };
        self.icons.tried.insert(id);
        let Some(Some(media)) = loaded.index.projects.iter().find(|p| p.repo.id == id).map(|p| p.icon.clone()) else {
            return;
        };
        let (app, addresses, keep) = (self.app_dir.clone(), loaded.addresses.clone(), wanted.clone());
        self.icons.fetching = Some(Background::spawn(ctx, move || {
            let got = mod_icons::fetch_and_keep(&crate::mods_index::Ureq, &addresses, &app, (id, &media), &keep);
            (id, media, got)
        }));
    }
}
