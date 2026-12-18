use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use blake2::digest::consts::U32;
use blake2::{Blake2b, Blake2b512, Digest as _};
use ed25519_dalek::{Signer as _, SigningKey};
use ssx_update::judge::{self, Answer, Asked, Clock, Installed, Offer};
use ssx_update::keys::{KeyList, MAX_KEYS};
use ssx_update::list::MAX_LIST;
use ssx_update::pointer::{MAX_POINTER, Pointer};
use ssx_update::signed::{MAX_BLOCK, open};
use ssx_update::types::{Channel, Time};
use zeroize::Zeroizing;

use crate::documents::{KEYS, pointer_document};
use crate::record::{
    Listed, Record, RootKeys, SERVED_KEYS, bytes, channels, files, key_list_name, list_name, pointer_name, served,
};
use crate::{ADDRESSES, duties};

pub const DEV_KEY: &str = "AVALANCHE_DEV_KEY";

#[derive(Debug, Default)]
pub struct Signing {
    pub folder: PathBuf,
    pub keys: Option<Vec<u8>>,
    pub pointers: Vec<(Pointer, Vec<u8>)>,
    pub lists: Vec<Listed>,
}

impl Signing {
    pub fn read(folder: &Path) -> Result<Self> {
        let mut signing = Self { folder: folder.to_path_buf(), ..Self::default() };
        let mut known = Vec::new();
        let names =
            channels().map(|(channel, platform)| (pointer_document(channel, platform), Some((channel, platform))));
        for (name, of) in names.chain([(KEYS.to_owned(), None)]) {
            let path = folder.join(&name);
            known.push(name.clone());
            known.push(format!("{name}.minisig"));
            if !path.try_exists().with_context(|| name.clone())? {
                continue;
            }
            let Some(of) = of else {
                signing.keys = Some(bytes(&path, MAX_KEYS)?);
                continue;
            };
            let document = bytes(&path, MAX_POINTER)?;
            let pointer = Pointer::read(&document, ADDRESSES).with_context(|| name.clone())?;
            ensure!((pointer.channel, pointer.platform) == of, "{name}: the pointer of another channel or system");
            signing.pointers.push((pointer, document));
        }
        for entry in std::fs::read_dir(folder).with_context(|| folder.display().to_string())? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            ensure!(
                !name.ends_with(".minisig2"),
                "{name}: a signature of minisign 2's own kind (SLH-DSA). The launchers check Ed25519 alone: sign with \
                 the key made by `minisign -G -E`, which writes {}",
                name.trim_end_matches('2')
            );
            ensure!(known.contains(&name) || name == "lists", "{name}: no document and no signature of one");
        }
        for (name, file) in files(&folder.join("lists"), MAX_LIST)? {
            let listed = Listed::read(file).with_context(|| name.clone())?;
            ensure!(name == list_name(listed.key()), "{name}: the list of another build or system");
            signing.lists.push(listed);
        }
        ensure!(signing.keys.is_some() || !signing.pointers.is_empty(), "{}: nothing to sign", folder.display());
        ensure!(
            signing.keys.is_none() || signing.pointers.is_empty(),
            "a key list is published before the pointers that need it: sign them in two folders"
        );
        Ok(signing)
    }

    pub fn names(&self) -> Vec<String> {
        let pointers = self.pointers.iter().map(|(p, _)| pointer_document(p.channel, p.platform));
        self.keys.iter().map(|_| KEYS.to_owned()).chain(pointers).collect()
    }

    pub fn refused(&self, record: &Record, now: Time) -> Vec<String> {
        let keys = self.keys.iter().flat_map(|document| duties::of_keys(record, document, now));
        let pointers: Vec<Pointer> = self.pointers.iter().map(|(pointer, _)| pointer.clone()).collect();
        let pointers =
            if pointers.is_empty() { Vec::new() } else { duties::of_pointers(record, &pointers, &self.lists, now) };
        keys.chain(pointers).collect()
    }

    fn signed(&self, name: &str, document: &[u8]) -> Result<Vec<u8>> {
        let signature = self.folder.join(format!("{name}.minisig"));
        ensure!(signature.is_file(), "{name} is not signed yet: {} is missing", signature.display());
        Ok([&bytes(&signature, MAX_BLOCK)?[..], document].concat())
    }

    pub fn take(&self, record: &Record, now: Time) -> Result<Vec<String>> {
        let refused = self.refused(record, now);
        ensure!(refused.is_empty(), "{}", refused.join("\n"));
        let mut writes: Vec<(String, Vec<u8>)> = Vec::new();
        if let Some(document) = &self.keys {
            let file = self.signed(KEYS, document)?;
            let list = open(&file, &record.settings.roots(), MAX_KEYS).and_then(KeyList::read).context(KEYS)?;
            let last = record.key_lists.last().map(|(_, file)| &file[..]);
            let clock = Clock { pc: now, built: Time(0) };
            let judged = judge::keys(&record.settings.roots(), clock, &[Answer::File(file.clone())], last, None);
            let counts = judged.keys.is_some_and(|keys| keys.file == file && !keys.expired);
            ensure!(counts, "{KEYS}: a launcher does not take it: {:?}", judged.refused);
            writes.push((format!("record/keys/{}", key_list_name(&list)), file.clone()));
            writes.push((SERVED_KEYS.to_owned(), file));
        }
        for listed in &self.lists {
            writes.push((format!("record/lists/{}", list_name(listed.key())), listed.bytes.clone()));
        }
        let mut now_served = Vec::new();
        for (pointer, document) in &self.pointers {
            let (channel, platform) = (pointer.channel, pointer.platform);
            let name = pointer_document(channel, platform);
            let file = self.signed(&name, document)?;
            record.pointed(channel, platform, file.clone()).with_context(|| name.clone())?;
            a_launcher_takes(record, pointer, &file, now).with_context(|| name.clone())?;
            let (of, system) = (channel.name(), platform.name());
            writes.push((format!("record/pointers/{of}/{system}/{}", pointer_name(pointer.pair)), file.clone()));
            now_served.push((served(channel, platform), file));
        }
        writes.extend(now_served);
        for (name, file) in &writes {
            let path = record.folder.join(name);
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
            }
            ssx_files::replace(&path, file, &ssx_files::Options::new())
                .map_err(std::io::Error::from)
                .with_context(|| path.display().to_string())?;
        }
        let after = Record::read_as(&record.folder, &RootKeys::Pair(record.settings.root_keys.clone()))
            .context("the record after it")?;
        for (pointer, _) in &self.pointers {
            let current = after.current(pointer.channel, pointer.platform);
            ensure!(current == Some(pointer), "the record does not name the new pointer");
        }
        Ok(writes.into_iter().map(|(name, _)| name).collect())
    }

    pub fn sign_dev(&self, key: &SecretKey) -> Result<()> {
        ensure!(self.keys.is_none(), "a key list is signed with a root key, never here");
        for (pointer, document) in &self.pointers {
            ensure!(pointer.channel == Channel::Dev, "{}: signed by hand, never here", pointer.channel.name());
            let name = pointer_document(pointer.channel, pointer.platform);
            let said = format!("{name}, build {}, counter {}", pointer.id.build, pointer.pair.counter);
            let path = self.folder.join(format!("{name}.minisig"));
            std::fs::write(&path, key.sign(document, &said)).with_context(|| path.display().to_string())?;
        }
        Ok(())
    }
}

fn a_launcher_takes(record: &Record, pointer: &Pointer, file: &[u8], now: Time) -> Result<()> {
    let (channel, platform) = (pointer.channel, pointer.platform);
    let keys = record.key_lists.last().map(|(_, file)| Answer::File(file.clone())).context("no key list")?;
    let clock = Clock { pc: now, built: Time(0) };
    let keys = judge::keys(&record.settings.roots(), clock, &[keys], None, None).keys.context("no key list")?;
    let last = record.pointers.get(&(channel, platform)).and_then(|all| all.last()).map(|last| &last.file[..]);
    let asked = Asked { keys: &keys, channel, platform, addresses: ADDRESSES };
    let judged = judge::pointer(asked, &[Answer::File(file.to_vec())], last);
    let news = judged.news.filter(|news| news.file == file && !news.expired);
    ensure!(news.is_some(), "a launcher does not take it: {:?}", judged.refused);
    for named in record.pointers_of(channel, platform) {
        let offer = judge::offer(Installed { id: named.id, list: Some(named.list) }, pointer);
        ensure!(offer != Offer::Newer, "players with build {} would stay on it without a word", named.id.build);
    }
    Ok(())
}

pub struct SecretKey {
    id: [u8; 8],
    key: SigningKey,
}

impl SecretKey {
    pub fn from_environment(name: &str) -> Result<Self> {
        let text = std::env::var(name).map(Zeroizing::new).map_err(|_| anyhow!("{name} is not set"))?;
        Self::read(&text).with_context(|| name.to_owned())
    }

    pub fn read(text: &str) -> Result<Self> {
        let line = text.trim_end().lines().last().unwrap_or_default().trim();
        let bytes = STANDARD.decode(line).map(Zeroizing::new).map_err(|_| anyhow!("no secret key of minisign"))?;
        ensure!(bytes.len() == 158, "no secret key of minisign");
        let (head, rest) = bytes.split_at(54);
        let (id, rest) = rest.split_at(8);
        let (secret, checksum) = rest.split_at(64);
        ensure!(&head[..2] == b"Ed" && &head[4..6] == b"B2", "a key of another kind than minisign's Ed25519");
        ensure!(head[2..4] == [0, 0], "the key has a password: CI's is made with `minisign -G -E -W`");
        let sum = Blake2b::<U32>::new().chain_update(&head[..2]).chain_update(id).chain_update(secret).finalize();
        ensure!(sum[..] == *checksum, "the key is damaged");
        let (seed, public) = secret.split_at(32);
        let seed = Zeroizing::new(<[u8; 32]>::try_from(seed)?);
        let key = SigningKey::from_bytes(&seed);
        ensure!(key.verifying_key().as_bytes() == public, "the key is damaged");
        Ok(Self { id: id.try_into()?, key })
    }

    pub fn public(&self) -> String {
        STANDARD.encode([&b"Ed"[..], &self.id, self.key.verifying_key().as_bytes()].concat())
    }

    fn sign(&self, document: &[u8], said: &str) -> String {
        let signature = self.key.sign(&Blake2b512::digest(document)).to_bytes();
        let global = self.key.sign(&[&signature[..], said.as_bytes()].concat()).to_bytes();
        let line = STANDARD.encode([&b"ED"[..], &self.id, &signature].concat());
        let global = STANDARD.encode(global);
        format!("untrusted comment: Project Avalanche, dev channel\n{line}\ntrusted comment: {said}\n{global}\n")
    }
}

pub fn is_the_dev_key(record: &Record, key: &SecretKey) -> Result<()> {
    let public = ssx_update::signed::PublicKey::parse(&key.public()).context("the key has no public half")?;
    match record.keys().and_then(|keys| keys.channel(Channel::Dev)) {
        Some(of) if of.keys.contains(&public) => Ok(()),
        _ => bail!("{DEV_KEY} is not the key the key list names for dev"),
    }
}
