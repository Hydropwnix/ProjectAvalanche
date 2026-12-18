use std::io::Write as _;

use bzip2::Compression;
use bzip2::write::BzEncoder;

#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub steps: Vec<[i64; 3]>,
    pub differences: Vec<u8>,
    pub news: Vec<u8>,
    pub size: i64,
}

pub fn number(n: i64) -> [u8; 8] {
    let sign = if n < 0 { 1 << 63 } else { 0 };
    (n.unsigned_abs() | sign).to_le_bytes()
}

fn block(bytes: &[u8]) -> Vec<u8> {
    let mut to = BzEncoder::new(Vec::new(), Compression::best());
    to.write_all(bytes).and_then(|()| to.finish()).expect("memory takes every byte")
}

impl Raw {
    pub fn patch(&self) -> Vec<u8> {
        let steps: Vec<u8> = self.steps.iter().flatten().flat_map(|n| number(*n)).collect();
        let (steps, differences, news) = (block(&steps), block(&self.differences), block(&self.news));
        let lengths = [steps.len() as i64, differences.len() as i64, self.size];
        [header(lengths), steps, differences, news].concat()
    }
}

pub fn header(lengths: [i64; 3]) -> Vec<u8> {
    [&b"BSDIFF40"[..], &lengths.map(number).concat()].concat()
}

pub fn raw(old: &[u8], new: &[u8]) -> Raw {
    let both = old.len().min(new.len());
    Raw {
        steps: vec![[both as i64, (new.len() - both) as i64, 0]],
        differences: new.iter().zip(old).map(|(new, old)| new.wrapping_sub(*old)).collect(),
        news: new[both..].to_vec(),
        size: new.len() as i64,
    }
}

pub fn made(old: &[u8], new: &[u8]) -> Vec<u8> {
    raw(old, new).patch()
}
