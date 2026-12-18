use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};

use bzip2::read::BzDecoder;
use sha2::{Digest as _, Sha256};

use crate::list::{File, Patch};
use crate::types::Hash;

const MAX_MEMORY: u64 = 1 << 30;
pub const HEADER: usize = 32;
pub const LIMIT: Duration = Duration::from_secs(120);
const PIECE: usize = 256 * 1024;
const FIRST: usize = 8 * 1024;
const MAX_EMPTY: u32 = 4096;

pub fn usable(file: &File, here: impl Fn(&Patch) -> Option<u64>) -> Option<&Patch> {
    let fits = |patch: &&Patch| {
        patch.object.size < file.whole.size
            && here(patch).and_then(|old| old.checked_add(patch.object.size)).is_some_and(|both| both <= MAX_MEMORY)
    };
    file.patches.iter().filter(fits).min_by_key(|patch| patch.object.size)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocks {
    difference: u64,
    extra: u64,
}

fn number(bytes: &[u8]) -> Option<u64> {
    let value = bytes.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
    (value >> 63 == 0).then_some(value)
}

pub fn judge(header: &[u8], length: u64, size: u64) -> Result<Blocks, &'static str> {
    let Some((magic, lengths)) = header.get(..HEADER).map(|h| h.split_at(8)) else { return Err("cut short") };
    if magic != b"BSDIFF40" {
        return Err("no patch of bsdiff 4");
    }
    let mut numbers = [0; 3];
    for (to, bytes) in numbers.iter_mut().zip(lengths.as_chunks::<8>().0) {
        *to = number(bytes).ok_or("a negative length")?;
    }
    let [steps, difference, new] = numbers;
    let at = steps.checked_add(HEADER as u64);
    let blocks = at.and_then(|at| Some(Blocks { difference: at, extra: at.checked_add(difference)? }));
    let blocks = blocks.filter(|blocks| blocks.extra <= length).ok_or("lengths beyond its end")?;
    if new != size {
        return Err("a file of another size");
    }
    Ok(blocks)
}

pub struct Patching<'a, O, P> {
    pub old: O,
    pub old_size: u64,
    pub patch: &'a dyn Fn() -> io::Result<P>,
    pub patch_size: u64,
    pub size: u64,
    pub hash: &'a Hash,
    pub limit: Duration,
    pub stop: &'a dyn Fn() -> bool,
}

pub fn apply<O: Read + Seek, P: Read + Seek>(of: Patching<'_, O, P>, to: &mut impl Write) -> io::Result<()> {
    let Patching { old, old_size, patch, patch_size, size, hash, limit, stop } = of;
    let began = Instant::now();
    let opened = || patch().map_err(|e| bad(format!("the patch does not open: {e}")));
    let mut file = opened()?;
    let mut header = Vec::with_capacity(HEADER);
    (&mut file).take(HEADER as u64).read_to_end(&mut header).map_err(reading("the patch"))?;
    let blocks = judge(&header, patch_size, size).map_err(bad)?;
    let block = |mut file: P, from: u64, to: u64| -> io::Result<_> {
        file.seek(SeekFrom::Start(from)).map_err(reading("the patch"))?;
        Ok(BufReader::with_capacity(PIECE / 4, BzDecoder::new(file.take(to.saturating_sub(from)))))
    };
    let mut steps = block(file, HEADER as u64, blocks.difference)?;
    let mut differences = block(opened()?, blocks.difference, blocks.extra)?;
    let mut news = block(opened()?, blocks.extra, patch_size)?;
    let mut old = Old { file: old, size: old_size, at: 0, buffer: vec![0; PIECE], from: 0, there: 0, next: FIRST };
    let (mut made, mut digest, mut empty) = (0u64, Sha256::new(), 0u32);
    let (mut piece, mut added) = (vec![0; PIECE], vec![0; PIECE]);
    let wait = || match () {
        () if stop() => Err(io::ErrorKind::Interrupted.into()),
        () if began.elapsed() > limit => Err(bad(format!("longer than {} seconds", limit.as_secs()))),
        () => Ok(()),
    };
    while made < size {
        let mut step = [0; 24];
        steps.read_exact(&mut step).map_err(reading("the steps"))?;
        let (lengths, jump) = step.split_at(16);
        let (add, copy) = lengths.split_at(8);
        let lengths = number(add).zip(number(copy)).ok_or_else(|| bad("a negative length in a step"))?;
        let (add, copy) = lengths;
        let both = add.checked_add(copy).filter(|both| *both <= size - made);
        let both = both.ok_or_else(|| bad("steps beyond the file's size"))?;
        if both == 0 {
            empty += 1;
            if empty > MAX_EMPTY {
                return Err(bad("too many steps that bring nothing"));
            }
            if empty.is_multiple_of(64) {
                wait()?;
            }
        }
        for (mut left, from_old) in [(add, true), (copy, false)] {
            while left > 0 {
                wait()?;
                let here = piece.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                let piece = &mut piece[..here];
                if from_old {
                    let added = &mut added[..here];
                    differences.read_exact(added).map_err(reading("the differences"))?;
                    old.read(piece)?;
                    piece.iter_mut().zip(added).for_each(|(byte, add)| *byte = byte.wrapping_add(*add));
                } else {
                    news.read_exact(piece).map_err(reading("the new bytes"))?;
                }
                digest.update(&*piece);
                to.write_all(piece)?;
                (left, made) = (left - here as u64, made + here as u64);
            }
        }
        old.jump(jump)?;
    }
    if Hash(digest.finalize().into()) != *hash {
        return Err(bad("other bytes than the file's"));
    }
    Ok(())
}

struct Old<O> {
    file: O,
    size: u64,
    at: u64,
    buffer: Vec<u8>,
    from: u64,
    there: usize,
    next: usize,
}

impl<O: Read + Seek> Old<O> {
    fn read(&mut self, mut to: &mut [u8]) -> io::Result<()> {
        if self.at.checked_add(to.len() as u64).is_none_or(|end| end > self.size) {
            return Err(bad("a step beyond the old file's end"));
        }
        while !to.is_empty() {
            let into = self.at.checked_sub(self.from).and_then(|n| usize::try_from(n).ok()).filter(|n| *n < self.there);
            let Some(into) = into else {
                self.fill()?;
                continue;
            };
            let here = to.len().min(self.there - into);
            let (now, rest) = to.split_at_mut(here);
            now.copy_from_slice(&self.buffer[into..into + here]);
            (to, self.at) = (rest, self.at + here as u64);
        }
        Ok(())
    }

    fn fill(&mut self) -> io::Result<()> {
        let on = self.there > 0 && self.at == self.from + self.there as u64;
        self.next = if on { (self.next * 2).min(PIECE) } else { FIRST };
        self.from = if on { self.at } else { self.at - self.at % (FIRST as u64 / 4) };
        self.there = 0;
        self.file.seek(SeekFrom::Start(self.from)).map_err(reading("the old file"))?;
        while self.there < self.next {
            match self.file.read(&mut self.buffer[self.there..self.next]) {
                Ok(0) => break,
                Ok(read) => self.there += read,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(reading("the old file")(e)),
            }
        }
        let there = self.from + self.there as u64 > self.at;
        there.then_some(()).ok_or_else(|| bad("the old file is shorter than it was"))
    }

    fn jump(&mut self, by: &[u8]) -> io::Result<()> {
        let far = number(by).map(|ahead| self.at.checked_add(ahead)).unwrap_or_else(|| {
            let back = by.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b)) & !(1 << 63);
            self.at.checked_sub(back)
        });
        self.at = far.filter(|at| *at <= self.size).ok_or_else(|| bad("a jump out of the old file"))?;
        Ok(())
    }
}

fn bad(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

fn reading(what: &str) -> impl Fn(io::Error) -> io::Error {
    move |e| bad(format!("{what}: {e}"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use qbsdiff::{Bsdiff, ParallelScheme};

    use super::*;
    use crate::list::{Method, Object};
    use crate::path::FilePath;
    use crate::types::Platform;

    #[test]
    fn a_header_is_judged_before_a_library_sees_it() {
        let header = |control: u64, difference: u64, new: u64| {
            let numbers = [control, difference, new].map(u64::to_le_bytes).concat();
            [&b"BSDIFF40"[..], &numbers].concat()
        };
        assert_eq!(judge(&header(10, 20, 5), 62, 5), Ok(Blocks { difference: 42, extra: 62 }));
        assert_eq!(judge(&header(10, 20, 5), 61, 5), Err("lengths beyond its end"));
        assert_eq!(judge(&header(10, 20, 6), 62, 5), Err("a file of another size"));
        for negative in [header(1 << 63, 0, 5), header(0, 1 << 63 | 1, 5), header(0, 0, u64::MAX)] {
            assert_eq!(judge(&negative, 1000, 5), Err("a negative length"));
        }
        assert_eq!(judge(&header(u64::MAX >> 1, u64::MAX >> 1, 5), 1000, 5), Err("lengths beyond its end"));
        assert_eq!(judge(&header(10, 20, 5)[..31], 62, 5), Err("cut short"));
        assert_eq!(judge(&header(10, 20, 5).to_ascii_lowercase(), 62, 5), Err("no patch of bsdiff 4"));
    }

    fn run(old: &[u8], patch: &[u8], new: &[u8], limit: Duration) -> (io::Result<()>, Vec<u8>) {
        let mut out = Vec::new();
        let of = Patching {
            old: Cursor::new(old),
            old_size: old.len() as u64,
            patch: &|| Ok(Cursor::new(patch)),
            patch_size: patch.len() as u64,
            size: new.len() as u64,
            hash: &Hash::of(new),
            limit,
            stop: &|| false,
        };
        (apply(of, &mut out), out)
    }

    fn another(from: &[u8], seed: u32) -> Vec<u8> {
        let word =
            |i: u32| u32::from_le_bytes(*Hash::of(&[seed, i].map(u32::to_le_bytes).concat()).0.first_chunk().unwrap());
        let mut to = Vec::new();
        for i in 0..40 {
            let (at, long, what) = (word(3 * i) as usize, word(3 * i + 1) as usize % 70_000, word(3 * i + 2) % 4);
            let at = at % from.len().max(1);
            let piece = &from[at..(at + long).min(from.len())];
            match what {
                0 => to.extend((0..long as u32 / 8).flat_map(|n| word(1000 + n).to_le_bytes())),
                1 => {
                    to.extend(piece.iter().enumerate().map(|(n, b)| if n % 211 == 0 { b.wrapping_add(8) } else { *b }))
                }
                _ => to.extend(piece),
            }
        }
        to
    }

    #[test]
    fn what_another_program_made_is_applied() {
        let first = another(&[7; 1000], 1);
        for seed in 2..8 {
            let (old, new) = (another(&first, seed), another(&first, seed + 1));
            for scheme in [ParallelScheme::Never, ParallelScheme::ChunkSize(256 * 1024)] {
                let mut patch = Vec::new();
                Bsdiff::new(&old, &new).parallel_scheme(scheme).compare(Cursor::new(&mut patch)).unwrap();
                let (ended, out) = run(&old, &patch, &new, LIMIT);
                ended.unwrap();
                assert_eq!(out, new);
                let (ended, out) = run(&first, &patch, &new, LIMIT);
                assert!(ended.is_err() && out.len() <= new.len());
            }
        }
        for (old, new) in [(&b""[..], &first[..]), (&first, b""), (b"", b"")] {
            let mut patch = Vec::new();
            Bsdiff::new(old, new).compare(Cursor::new(&mut patch)).unwrap();
            assert_eq!(run(old, &patch, new, LIMIT).1, new);
        }
    }

    #[test]
    fn a_patch_works_no_longer_than_it_may() {
        let new = another(&[7; 100_000], 3);
        let patch = crate::testkit::patches::made(b"old", &new);
        let (ended, out) = run(b"old", &patch, &new, Duration::ZERO);
        assert_eq!((ended.unwrap_err().to_string().as_str(), out.len()), ("longer than 0 seconds", 0));
        let raw = crate::testkit::patches::raw(b"old", &new);
        let with = |empty: u32| {
            let mut raw = raw.clone();
            drop(raw.steps.splice(0..0, std::iter::repeat_n([0, 0, 0], empty as usize)));
            raw.steps.push([0, 0, i64::MAX]);
            raw.patch()
        };
        assert_eq!(run(b"old", &with(MAX_EMPTY), &new, LIMIT).1, new);
        let (ended, out) = run(b"old", &with(MAX_EMPTY + 1), &new, LIMIT);
        assert!(ended.unwrap_err().to_string().contains("bring nothing") && out.is_empty());
    }

    #[test]
    fn the_smallest_patch_that_saves_something_fits() {
        let hash = |n: u8| Hash([n; 32]);
        let patch =
            |n: u8, size| Patch { from: hash(n), object: Object { method: Method::Bsdiff, hash: hash(100 + n), size } };
        let mut file = File {
            path: FilePath::launcher(Platform::LinuxX64),
            part: "core".into(),
            size: 1000,
            hash: hash(0),
            program: false,
            check: false,
            whole: Object { method: Method::Zst, hash: hash(99), size: 500 },
            patches: vec![patch(1, 400), patch(2, 300), patch(3, 100), patch(4, 500)],
        };
        let here = |patch: &Patch| match patch.from.0[0] {
            1 | 2 | 4 => Some(900),
            _ => None,
        };
        assert_eq!(usable(&file, here).map(|p| p.object.size), Some(300));
        assert_eq!(usable(&file, |_| None), None);
        file.patches = vec![patch(4, 500)];
        assert_eq!(usable(&file, here), None);
        file.patches = vec![patch(1, 400)];
        assert_eq!(usable(&file, |_| Some(MAX_MEMORY - 400)).map(|p| p.object.size), Some(400));
        assert_eq!(usable(&file, |_| Some(MAX_MEMORY - 399)), None);
        assert_eq!(usable(&file, |_| Some(u64::MAX)), None);
    }
}
