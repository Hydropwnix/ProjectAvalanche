use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use crate::disk::{Folder, Found, Patient, bytes, hash, look, may_run, plain_folders};
use crate::error::Error;
use crate::journal::{Change, Keep, MAX_JOURNAL, Moves};
use crate::list::{BuildList, MAX_LIST};
use crate::path::{FilePath, below};
use crate::record::{Kept, State, Stored, load};
use crate::types::{Hash, Time};

pub const LIST: &str = "list.json";
pub const KEPT: &str = "kept.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovered {
    Nothing,
    Undone,
    Finished(Option<String>),
    SetAside,
}

#[derive(Clone, Copy)]
pub struct Work<'a> {
    pub folder: &'a Folder,
    pub disk: Patient<'a>,
}

impl Work<'_> {
    pub fn perform(&self, change: &Change) -> Result<Option<String>, Error> {
        let folder = self.folder;
        let old = self.fits(change)?;
        let kept = folder.kept().join(change.keep.name());
        self.remove_kept(&kept)?;
        self.disk.run(|f| f.write(&folder.journal(), &change.bytes()))?;
        match self.forward(change, old.as_ref()) {
            Ok(()) => Ok(self.finish(change)),
            Err(why) => match self.journal().and_then(|change| self.committed(&change)) {
                Ok(Some(false)) => match self.undo(change) {
                    Ok(()) => Err(why),
                    Err(undo) => Err(Error::Unfinished(format!("{why}; {undo}"))),
                },
                Ok(_) => Err(Error::Unfinished(why.to_string())),
                Err(unread) => Err(Error::Unfinished(format!("{why}; {unread}"))),
            },
        }
    }

    fn journal(&self) -> Result<Change, Error> {
        let journal = bytes(&self.folder.journal(), MAX_JOURNAL)?;
        Ok(Change::read(&journal.ok_or_else(|| Error::Changed("the journal".into()))?)?)
    }

    fn committed(&self, change: &Change) -> Result<Option<bool>, Error> {
        let Some(launcher) = change.launcher else { return Ok(Some(change.done)) };
        let now = hash(&self.folder.launcher())?;
        Ok(match now {
            Some(now) if now == launcher.new => Some(true),
            Some(now) if now == launcher.old => Some(false),
            _ => None,
        })
    }

    fn fits(&self, change: &Change) -> Result<Option<BuildList>, Error> {
        let (folder, root) = (self.folder, self.folder.root());
        let changed = |what: String| Err(Error::Changed(what));
        if hash(&folder.installed())? != change.before.list {
            return changed("the installed build".into());
        }
        if hash(&folder.stage().join(LIST))? != Some(change.after.list) {
            return changed("the new build's list".into());
        }
        if let Some(launcher) = change.launcher
            && (hash(&folder.launcher())? != Some(launcher.old)
                || hash(&folder.stage().join(folder.platform().launcher()))? != Some(launcher.new))
        {
            return changed("the launcher".into());
        }
        let leaves: BTreeMap<String, Hash> = change.leaves.iter().map(|m| (m.path.key(), m.hash)).collect();
        for file in change.leaves.iter().chain(&change.comes) {
            if let Err(link) = plain_folders(root, &file.path)? {
                return Err(Error::Blocked(link));
            }
        }
        for file in &change.leaves {
            if hash(&folder.at(&file.path))? != Some(file.hash) {
                return changed(file.path.to_string());
            }
        }
        for file in &change.comes {
            self.staged(file)?;
            let place = folder.at(&file.path);
            match look(&place)? {
                Found::File(_) if !leaves.contains_key(&file.path.key()) => return changed(file.path.to_string()),
                Found::Other => return Err(Error::Blocked(place)),
                Found::File(_) | Found::Folder | Found::Nothing => {}
            }
        }
        let old = match bytes(&folder.installed(), MAX_LIST as u64)? {
            Some(list) => Some(BuildList::read(&list)?),
            None => None,
        };
        Ok(old)
    }

    fn staged(&self, file: &Moves) -> Result<(), Error> {
        let place = file.path.under(&self.folder.stage());
        if hash(&place)? != Some(file.hash) || (file.program && !may_run(&place)) {
            return Err(Error::Changed(format!("the prepared {}", file.path)));
        }
        Ok(())
    }

    fn forward(&self, change: &Change, old: Option<&BuildList>) -> Result<(), Error> {
        let (folder, disk) = (self.folder, self.disk);
        let (root, stage) = (folder.root(), folder.stage());
        let listed = old.into_iter().flat_map(|list| &list.files).filter(|f| f.program).map(|f| &f.path);
        for path in listed.chain(change.leaves.iter().filter(|m| m.program).map(|m| &m.path)) {
            if path.as_str() != folder.platform().launcher() && disk.files.runs(&folder.at(path)) {
                return Err(Error::Runs(path.to_string()));
            }
        }
        let kept = folder.kept().join(change.keep.name());
        disk.run(|f| f.make_folder(&kept))?;
        if let Some(list) = old {
            disk.run(|f| f.copy_new(&folder.installed(), &kept.join(LIST)))?;
            if let (Keep::Build(_), Some(hash)) = (change.keep, change.before.list) {
                let channel = change.before.channel;
                let record =
                    Kept { id: list.id, list: hash, channel, replaced_by: change.after.list, made: Time::now() };
                disk.run(|f| f.write(&kept.join(KEPT), &record.bytes()))?;
            }
        }
        for file in &change.leaves {
            self.make_folders(&kept, &file.path)?;
            disk.run(|f| f.move_new(&folder.at(&file.path), &file.path.under(&kept)))?;
        }
        disk.remove_empty(root, change.leaves.iter().flat_map(|m| m.path.folders()))?;
        for file in &change.comes {
            self.staged(file)?;
            let place = folder.at(&file.path);
            if look(&place)? != Found::Nothing {
                return Err(Error::Blocked(place));
            }
            self.make_folders(root, &file.path)?;
            disk.run(|f| f.move_new(&file.path.under(&stage), &place))?;
        }
        let list = bytes(&stage.join(LIST), MAX_LIST as u64)?.filter(|list| Hash::of(list) == change.after.list);
        let list = list.ok_or_else(|| Error::Changed("the new build's list".into()))?;
        disk.run(|f| f.write(&folder.installed(), &list))?;
        self.set_channel(change.after.channel.map(|channel| (channel, change.after.list.to_string())))?;
        match change.launcher {
            Some(launcher) => {
                let name = folder.platform().launcher();
                disk.run(|f| f.copy_new(&folder.launcher(), &kept.join(name)))?;
                if hash(&stage.join(name))? != Some(launcher.new) {
                    return Err(Error::Changed("the prepared launcher".into()));
                }
                disk.run(|f| f.move_over(&stage.join(name), &folder.launcher()))?;
            }
            None => {
                let done = Change { done: true, ..change.clone() };
                disk.run(|f| f.write(&folder.journal(), &done.bytes()))?;
            }
        }
        Ok(())
    }

    fn make_folders(&self, root: &std::path::Path, path: &FilePath) -> io::Result<()> {
        match path.folders().last() {
            Some(last) => {
                let folder = below(root, last);
                if look(&folder)? != Found::Folder {
                    self.disk.run(|f| f.make_folder(&folder))?;
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn set_channel(&self, channel: Option<(crate::types::Channel, String)>) -> Result<(), Error> {
        let path = self.folder.state();
        let mut state = State::load(&path)?.here().unwrap_or_default();
        let channel = channel.as_ref().map(|(channel, of)| (*channel, of.as_str()));
        if state.whose() != channel {
            state.set_channel(channel);
            self.disk.run(|f| state.save(f, &path))?;
        }
        Ok(())
    }

    pub fn recover(&self) -> Result<Recovered, Error> {
        let folder = self.folder;
        match load(&folder.journal(), MAX_JOURNAL)? {
            Stored::Nothing => return Ok(Recovered::Nothing),
            Stored::Damaged(_) => return self.set_aside(None),
            Stored::Here(_) => {}
        }
        let journal = bytes(&folder.journal(), MAX_JOURNAL)?.unwrap_or_default();
        let Ok(change) = Change::read(&journal) else { return self.set_aside(None) };
        if change.platform != folder.platform() {
            return Err(Error::OtherSystem(change.platform));
        }
        let Some(committed) = self.committed(&change)? else { return self.set_aside(Some(&change)) };
        if self.foreign(&change)? {
            return self.set_aside(Some(&change));
        }
        if committed {
            return Ok(Recovered::Finished(self.finish(&change)));
        }
        self.undo(&change)?;
        Ok(Recovered::Undone)
    }

    fn foreign(&self, change: &Change) -> Result<bool, Error> {
        let list = hash(&self.folder.installed())?;
        if list != change.before.list && list != Some(change.after.list) {
            return Ok(true);
        }
        let mut known: BTreeMap<String, Vec<Hash>> = BTreeMap::new();
        for file in change.leaves.iter().chain(&change.comes) {
            known.entry(file.path.key()).or_default().push(file.hash);
        }
        for file in change.leaves.iter().chain(&change.comes) {
            let place = self.folder.at(&file.path);
            let foreign = match look(&place)? {
                Found::Nothing | Found::Folder => false,
                Found::Other => true,
                Found::File(_) => hash(&place)?.is_none_or(|now| !known[&file.path.key()].contains(&now)),
            };
            if foreign {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn set_aside(&self, change: Option<&Change>) -> Result<Recovered, Error> {
        let folder = self.folder;
        let now = hash(&folder.installed())?;
        let ours = change.is_none_or(|change| now == change.before.list || now == Some(change.after.list));
        if now.is_some() && ours {
            self.disk.run(|f| f.move_over(&folder.installed(), &folder.update().join("installed.aside")))?;
        }
        self.disk.run(|f| f.move_over(&folder.journal(), &folder.update().join("journal.aside")))?;
        Ok(Recovered::SetAside)
    }

    fn undo(&self, change: &Change) -> Result<(), Error> {
        let (folder, disk) = (self.folder, self.disk);
        let (root, stage) = (folder.root(), folder.stage());
        let kept = folder.kept().join(change.keep.name());
        let before = &change.before;
        self.set_channel(before.channel.zip(before.of.clone()))?;
        for file in change.comes.iter().rev() {
            let (place, staged) = (folder.at(&file.path), file.path.under(&stage));
            if hash(&place)? != Some(file.hash) {
                continue;
            }
            if look(&staged)? == Found::Nothing {
                self.make_folders(&stage, &file.path)?;
                disk.run(|f| f.move_new(&place, &staged))?;
            } else if !change.leaves.iter().any(|old| old.path.key() == file.path.key() && old.hash == file.hash) {
                disk.run(|f| f.remove(&place))?;
            }
        }
        if hash(&folder.installed())? != before.list {
            match before.list {
                Some(list) => {
                    let old = bytes(&kept.join(LIST), MAX_LIST as u64)?.filter(|bytes| Hash::of(bytes) == list);
                    let old = old.ok_or_else(|| Error::Unfinished("the old build's list is gone".into()))?;
                    disk.run(|f| f.write(&folder.installed(), &old))?;
                }
                None => disk.run(|f| f.remove(&folder.installed()))?,
            }
        }
        disk.remove_empty(root, change.comes.iter().flat_map(|m| m.path.folders()))?;
        for file in &change.leaves {
            let (place, gone) = (folder.at(&file.path), file.path.under(&kept));
            if !matches!(look(&gone)?, Found::File(_)) {
                continue;
            }
            match look(&place)? {
                Found::Nothing => {
                    self.make_folders(root, &file.path)?;
                    disk.run(|f| f.move_new(&gone, &place))?;
                }
                _ => disk.run(|f| f.remove(&gone))?,
            }
        }
        let _ = self.remove_kept(&kept);
        Ok(disk.run(|f| f.remove(&folder.journal()))?)
    }

    fn finish(&self, change: &Change) -> Option<String> {
        let folder = self.folder;
        let mut left = Vec::new();
        let mut gone = |done: io::Result<()>| left.extend(done.err().map(|e| e.to_string()));
        gone(self.disk.remove_tree(&folder.stage()));
        gone(self.disk.remove_tree(&folder.objects()));
        let keep = change.keep.name();
        let others = match change.keep {
            Keep::Repair => vec![folder.kept().join(&keep)],
            Keep::Build(_) | Keep::Unlisted => self.kept_folders(|name| name != keep),
        };
        for other in others {
            gone(self.remove_kept(&other));
        }
        gone(self.disk.run(|f| f.remove(&folder.journal())));
        (!left.is_empty()).then(|| format!("not everything old could be deleted: {}", left.join("; ")))
    }

    fn kept_folders(&self, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(self.folder.kept()).into_iter().flatten().flatten();
        entries.filter(|e| e.file_name().to_str().is_none_or(&wanted)).map(|e| e.path()).collect()
    }

    fn remove_kept(&self, kept: &std::path::Path) -> io::Result<()> {
        if look(kept)? == Found::Folder {
            self.disk.run(|f| f.remove(&kept.join(KEPT)))?;
        }
        self.disk.remove_tree(kept)
    }

    pub fn kept(&self, installed: &Hash) -> Option<(PathBuf, Kept)> {
        let record = |folder: PathBuf| Some((folder.clone(), Kept::load(&folder.join(KEPT)).ok()?.here()?));
        let folders = self.kept_folders(|name| name.parse::<u16>().is_ok());
        let kept = folders.into_iter().filter_map(record).filter(|(_, kept)| kept.replaced_by == *installed);
        kept.max_by_key(|(_, kept)| kept.made)
    }
}

#[cfg(test)]
mod tests;
