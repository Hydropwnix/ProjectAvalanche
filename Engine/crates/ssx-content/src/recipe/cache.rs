use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::reads::{MAX_READS, Reads};
use crate::{ContentHash, ContentId, Kind};

const MAGIC: &[u8; 4] = b"AVRC";
const VERSION: u32 = 1;
const HEADER: usize = 4 + 4 + 32 + 8 + 32 + 8;
pub const FOLDER: &str = "Cache/Renders";
const EXTENSION: &str = "avr";

// PORT(choice): 256 MiB of rendered textures; past it the least recently drawn entries go first. Measured: the disc's
// 1 555 equipment icons that picture a model, each rendered once at its own 84 x 48, keep 26 440 274 bytes (25.2 MiB,
// about 17 000 an entry, 16 128 of it texels; 30.4 MiB in the file system's 4 KiB blocks), a tenth of the bound;
// sixty-four 1024 x 1024 renders fill it. The console had no rendered textures.
pub const MAX_BYTES: u64 = 256 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: [u8; 32],
    pub width: u32,
    pub height: u32,
    pub reads: Reads,
    pub signature: ContentHash,
    pub rgba: Vec<u8>,
}

pub fn key(job: &[u8], renderer: &ContentHash, data: &ContentHash) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ava-render-cache\0");
    h.update(&VERSION.to_le_bytes());
    h.update(&renderer.0);
    h.update(&data.0);
    h.update(&(job.len() as u64).to_le_bytes());
    h.update(job);
    *h.finalize().as_bytes()
}

fn put_text(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    let n = u16::try_from(s.len()).map_err(|_| format!("{s}: too long for an entry"))?;
    out.extend(n.to_le_bytes());
    out.extend(s.as_bytes());
    Ok(())
}

pub fn encode(e: &Entry) -> Result<Vec<u8>, String> {
    if e.rgba.len() as u64 != u64::from(e.width) * u64::from(e.height) * 4 {
        return Err(format!("{} bytes of RGBA for {} x {}", e.rgba.len(), e.width, e.height));
    }
    let mut out = Vec::with_capacity(HEADER + e.rgba.len() + 64);
    out.extend(MAGIC);
    out.extend(VERSION.to_le_bytes());
    out.extend(e.key);
    out.extend(e.width.to_le_bytes());
    out.extend(e.height.to_le_bytes());
    out.extend(e.signature.0);
    out.extend((e.reads.ids.len() as u32).to_le_bytes());
    out.extend((e.reads.kinds.len() as u32).to_le_bytes());
    for id in &e.reads.ids {
        put_text(&mut out, id.as_str())?;
    }
    for k in &e.reads.kinds {
        put_text(&mut out, k.as_str())?;
    }
    out.extend(&e.rgba);
    let hash = blake3::hash(&out);
    out.extend(hash.as_bytes());
    Ok(out)
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("ends early".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| "ends early")?))
    }

    fn text(&mut self) -> Result<&'a str, String> {
        let n = u16::from_le_bytes(self.take(2)?.try_into().map_err(|_| "ends early")?);
        std::str::from_utf8(self.take(usize::from(n))?).map_err(|_| "a name is not UTF-8".into())
    }
}

pub fn decode(bytes: &[u8], key: &[u8; 32], width: u32, height: u32) -> Result<Entry, String> {
    let Some(body_len) = bytes.len().checked_sub(32).filter(|&n| n >= HEADER) else {
        return Err(format!("{} bytes: shorter than an entry", bytes.len()));
    };
    let (body, hash) = bytes.split_at(body_len);
    if blake3::hash(body).as_bytes() != hash {
        return Err("its hash does not match its bytes".into());
    }
    let mut c = Cursor(body);
    if c.take(4)? != MAGIC || c.u32()? != VERSION {
        return Err("not an entry of this version".into());
    }
    if c.take(32)? != key {
        return Err("it holds another key".into());
    }
    let (w, h) = (c.u32()?, c.u32()?);
    if (w, h) != (width, height) {
        return Err(format!("{w} x {h} pixels, not {width} x {height}"));
    }
    let signature = ContentHash(c.take(32)?.try_into().map_err(|_| "ends early")?);
    let (ids, kinds) = (c.u32()? as usize, c.u32()? as usize);
    if ids > MAX_READS || kinds > Kind::ALL.len() {
        return Err(format!("{ids} ids and {kinds} kinds read: more than an entry keeps"));
    }
    let mut reads = Reads::default();
    for _ in 0..ids {
        let id: ContentId = c.text()?.parse().map_err(|e| format!("a read id: {e}"))?;
        reads.ids.insert(id);
    }
    for _ in 0..kinds {
        let k: Kind = c.text()?.parse().map_err(|e| format!("a read kind: {e}"))?;
        reads.kinds.insert(k);
    }
    let texels = u64::from(w) * u64::from(h) * 4;
    if c.0.len() as u64 != texels {
        return Err(format!("{} bytes of texels, not {texels}", c.0.len()));
    }
    Ok(Entry { key: *key, width: w, height: h, reads, signature, rgba: c.0.to_vec() })
}

#[derive(Clone, Debug)]
pub struct RenderCache {
    pub dir: PathBuf,
    pub bound: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub files: usize,
    pub bytes: u64,
    pub kept: u64,
}

fn hex(key: &[u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

impl RenderCache {
    pub fn in_app_dir(app_dir: &Path) -> Self {
        RenderCache { dir: app_dir.join(FOLDER), bound: MAX_BYTES }
    }

    pub fn path(&self, key: &[u8; 32]) -> PathBuf {
        self.dir.join(format!("{}.{EXTENSION}", hex(key)))
    }

    pub fn read(&self, key: &[u8; 32], width: u32, height: u32) -> Result<Option<Entry>, String> {
        let path = self.path(key);
        let max = HEADER as u64 + 64 + u64::from(width) * u64::from(height) * 4 + (MAX_READS as u64) * 260;
        let bytes = match ssx_files::open_plain(&path) {
            Ok(None) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Ok(Some(f)) => {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut std::io::Read::take(f, max + 1), &mut bytes)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                bytes
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        match decode(&bytes, key, width, height) {
            Ok(e) => Ok(Some(e)),
            Err(why) => {
                let _ = std::fs::remove_file(&path);
                Err(format!("{}: {why}; deleted", path.display()))
            }
        }
    }

    pub fn write(&self, e: &Entry) -> Result<Pruned, String> {
        let body = encode(e)?;
        ssx_files::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        ssx_files::replace(&self.path(&e.key), &body, &ssx_files::Options::new()).map_err(|e| e.to_string())?;
        Ok(self.prune(&e.key))
    }

    pub fn touch(&self, key: &[u8; 32]) {
        let _ = ssx_files::set_modified_plain(&self.path(key), SystemTime::now());
    }

    pub fn prune(&self, keep: &[u8; 32]) -> Pruned {
        let keep = format!("{}.{EXTENSION}", hex(keep));
        let mut entries: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let Ok(dir) = std::fs::read_dir(&self.dir) else { return Pruned::default() };
        for d in dir.flatten() {
            let name = d.file_name().to_string_lossy().into_owned();
            let Ok(meta) = d.metadata() else { continue };
            if !meta.is_file() || !name.ends_with(&format!(".{EXTENSION}")) {
                continue;
            }
            let used = if name == keep { SystemTime::now() } else { meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) };
            entries.push((used, meta.len(), d.path()));
        }
        let mut out = Pruned { kept: entries.iter().map(|e| e.1).sum(), ..Pruned::default() };
        entries.sort();
        for (_, size, path) in entries {
            if out.kept <= self.bound {
                break;
            }
            if path.file_name().is_some_and(|n| n.to_string_lossy() == keep) {
                continue;
            }
            if std::fs::remove_file(&path).is_ok() {
                out.files += 1;
                out.bytes += size;
                out.kept -= size;
            }
        }
        out
    }
}
