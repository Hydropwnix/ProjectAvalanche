use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use ssx_update::keys::{KeyList, MAX_KEYS};
use ssx_update::pointer::{MAX_POINTER, Pointer};
use ssx_update::signed::{MAX_BLOCK, PublicKey, open};
use ssx_update::types::{Channel, Time};

use crate::record::{SERVED_KEYS, bytes, served};
use crate::{ADDRESSES, duties};

pub const MOST: usize = MAX_POINTER + MAX_BLOCK;

pub fn receive(folder: &Path, roots: &[PublicKey], file: &[u8], now: Time) -> Result<Pointer> {
    ensure!(file.len() <= MOST, "larger than a pointer");
    let keys = bytes(&folder.join(SERVED_KEYS), MAX_KEYS + MAX_BLOCK)?;
    let keys = open(&keys, roots, MAX_KEYS).and_then(KeyList::read).context("the key list here")?;
    ensure!(now <= keys.expires, "the key list here ended on {}", keys.expires.day());
    let dev = keys.channel(Channel::Dev).context("the key list here has no key for dev")?;
    let read = |file: &[u8]| Pointer::read(open(file, &dev.keys, MAX_POINTER)?, ADDRESSES);
    let pointer = read(file)?;
    ensure!(pointer.channel == Channel::Dev, "a pointer of {}: only dev's are taken", pointer.channel.name());
    ensure!(pointer.pair.epoch == dev.epoch, "the epoch is {} in the key list here", dev.epoch);
    ensure!(pointer.created <= now.plus_days(1), "made in the future");
    let life = pointer.created.plus_days(duties::life(Channel::Dev));
    ensure!(now < pointer.expires && pointer.expires <= life, "it is over, or lives longer than a dev pointer");
    let path = folder.join(served(Channel::Dev, pointer.platform));
    if path.try_exists()? {
        if let Ok(here) = bytes(&path, MOST).and_then(|here| Ok(read(&here)?)) {
            let (new, old) = (pointer.pair, here.pair);
            ensure!(new > old, "its counter {} is not above the one here, {}", new.counter, old.counter);
        }
    }
    let parent = path.parent().context("no folder")?;
    std::fs::create_dir_all(parent).with_context(|| parent.display().to_string())?;
    ssx_files::replace(&path, file, &ssx_files::Options::new().mode(0o644)).map_err(std::io::Error::from)?;
    Ok(pointer)
}
