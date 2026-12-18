use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::disk::Real;
use crate::list::Method;
use crate::pointer::Addresses;
use crate::testkit::disk::Scratch;
use crate::testkit::site::{Serve, Site};
use crate::testkit::tree::quick;
use crate::types::Hash;

#[derive(Default)]
struct Counted {
    bytes: Cell<i64>,
    until: Option<i64>,
}

impl Watch for Counted {
    fn stopped(&self) -> bool {
        self.until.is_some_and(|until| self.bytes.get() >= until)
    }

    fn received(&self, bytes: u64) {
        self.bytes.set(self.bytes.get() + bytes as i64);
    }

    fn lost(&self, bytes: u64) {
        self.bytes.set(self.bytes.get() - bytes as i64);
    }
}

type Serves = fn(Vec<u8>) -> Serve;

struct Set {
    scratch: Scratch,
    site: Site,
    bases: Vec<Base>,
    bytes: Vec<u8>,
    object: Object,
    pace: u64,
}

impl Set {
    fn new(serves: [Option<Serves>; 3]) -> Self {
        let bytes: Vec<u8> = (0..300_000u32).map(|n| (n.wrapping_mul(n) >> 7) as u8).collect();
        let object = Object { method: Method::Zst, hash: Hash::of(&bytes), size: bytes.len() as u64 };
        let site = Site::default();
        let base = |n: usize| Base::parse(&format!("https://{n}.test/b-{{build}}/"), Addresses::Https).unwrap();
        for (n, serve) in serves.into_iter().enumerate() {
            if let Some(serve) = serve {
                site.put(format!("{n}.test/b-217/{}", object.name()), serve(bytes.clone()));
            }
        }
        Self { scratch: Scratch::new("fetch"), site, bases: (0..3).map(base).collect(), bytes, object, pace: 0 }
    }

    fn part(&self) -> PathBuf {
        self.scratch.path().join(format!("{}.part", self.object.name()))
    }

    fn fetch(&self, watch: &Counted) -> Result<PathBuf, Error> {
        let (began, looks) = (Instant::now(), AtomicU64::new(0));
        let clock = || began + Duration::from_secs(looks.fetch_add(self.pace, Ordering::Relaxed));
        let objects = Objects {
            net: &self.site,
            bases: &self.bases,
            build: 217,
            folder: self.scratch.path(),
            disk: quick(&Real),
            watch,
            pace: Times::default().pace,
            clock: &clock,
        };
        objects.fetch(&self.object)
    }

    fn came(&self) -> Vec<(u32, u64)> {
        let watch = Counted::default();
        let file = self.fetch(&watch).unwrap();
        assert_eq!(std::fs::read(file).unwrap(), self.bytes);
        assert_eq!(watch.bytes.get(), self.object.size as i64, "counted once");
        assert!(!self.part().exists());
        self.asked()
    }

    fn asked(&self) -> Vec<(u32, u64)> {
        let one = |line: String| {
            let (path, from) = line.split_once(' ').unwrap();
            (path[..1].parse().unwrap(), from.parse().unwrap())
        };
        self.site.asked().into_iter().map(one).collect()
    }

    fn fails(&self) -> (String, Vec<(u32, u64)>) {
        let why = self.fetch(&Counted::default()).unwrap_err();
        assert!(matches!(why, Error::Download { .. }));
        assert!(!self.scratch.path().join(self.object.name()).exists());
        (why.to_string(), self.asked())
    }
}

const GOOD: Option<Serves> = Some(Serve::File);

#[test]
fn an_object_is_whole_or_there_is_none() {
    let good = Set::new([GOOD, None, None]);
    assert_eq!(good.came(), [(0, 0)]);
    assert_eq!(good.came(), [], "it is there");
    let lies: Serves = |mut bytes| {
        bytes[7] ^= 1;
        Serve::File(bytes)
    };
    assert_eq!(Set::new([Some(lies), None, GOOD]).came(), [(0, 0), (1, 0), (2, 0)]);
    assert_eq!(Set::new([Some(|_| Serve::Endless), GOOD, None]).came(), [(0, 0), (1, 0)]);
    assert_eq!(
        Set::new([Some(|_| Serve::Status(500)), Some(|_| Serve::Redirect("http://x.test/".into())), GOOD]).came().len(),
        3
    );
    assert_eq!(Set::new([Some(|_| Serve::Gzip(Vec::new())), Some(|_| Serve::Silent), GOOD]).came().len(), 3);
    let longer: Serves = |mut bytes| {
        bytes.push(0);
        Serve::File(bytes)
    };
    let (why, asked) = Set::new([Some(longer), None, None]).fails();
    assert!(why.contains("another size") && why.contains("1.test: HTTP 404"), "{why}");
    assert_eq!(asked, [(0, 0), (1, 0), (2, 0)], "each base once");
}

#[test]
fn a_download_goes_on_where_it_ended() {
    let cut: Serves = |bytes| Serve::Cut(bytes, 100_000);
    assert_eq!(Set::new([Some(cut), GOOD, None]).came(), [(0, 0), (1, 100_000)]);
    let silently: Serves = |bytes| Serve::CutSilently(bytes, 100_000);
    assert_eq!(Set::new([Some(silently), GOOD, None]).came(), [(0, 0), (1, 100_000)]);
    assert_eq!(Set::new([Some(cut), Some(Serve::Whole), None]).came(), [(0, 0), (1, 100_000)]);
    let shifted = Set::new([Some(cut), Some(Serve::Shifted), GOOD]);
    assert_eq!(shifted.came(), [(0, 0), (1, 100_000), (2, 100_000)]);
    let set = Set::new([GOOD, None, None]);
    let pause = Counted { until: Some(100_000), ..Counted::default() };
    assert!(matches!(set.fetch(&pause), Err(Error::Stopped)));
    let there = std::fs::metadata(set.part()).unwrap().len();
    assert!((100_000..300_000).contains(&there));
    assert_eq!(set.came(), [(0, 0), (0, there)]);
}

#[test]
fn a_spoiled_part_is_fetched_from_the_start() {
    let set = Set::new([GOOD, None, None]);
    std::fs::write(set.part(), vec![0; 100_000]).unwrap();
    assert_eq!(set.came(), [(0, 100_000), (1, 0), (2, 0), (0, 0)]);
    for length in [300_001, 300_000] {
        let set = Set::new([GOOD, None, None]);
        std::fs::write(set.part(), vec![0; length]).unwrap();
        assert_eq!(set.came().last(), Some(&(0, 0)));
    }
    let lies: Serves = |mut bytes| {
        bytes[200_000] ^= 1;
        Serve::File(bytes)
    };
    let set = Set::new([Some(lies), None, None]);
    std::fs::write(set.part(), &set.bytes[..100_000]).unwrap();
    assert_eq!(set.fails().1, [(0, 100_000), (1, 0), (2, 0), (0, 0)]);
    std::fs::create_dir(set.part()).unwrap();
    assert!(set.fails().0.contains("other bytes"));
}

#[test]
fn a_slow_server_is_left() {
    let trickle: Serves = |_| Serve::Trickle;
    let mut set = Set::new([Some(trickle), None, None]);
    set.pace = 1;
    let (why, _) = set.fails();
    assert!(why.contains("too slow"), "{why}");
    assert!(std::fs::metadata(set.part()).unwrap().len() < 100);
    let mut set = Set::new([GOOD, None, None]);
    set.pace = 1;
    assert_eq!(set.came(), [(0, 0)]);
}

#[test]
fn a_document_is_bounded() {
    let site = Site::default();
    let url = Url::parse("https://one.test/a").unwrap();
    let says = |serve: Serve| {
        site.put("one.test/a", serve);
        document(&site, &url, 10, Times::default().pointer)
    };
    let file = |bytes: &[u8]| Answer::File(bytes.to_vec());
    assert_eq!(says(Serve::File(b"0123456789".to_vec())), file(b"0123456789"));
    assert_eq!(says(Serve::Status(404)), Answer::Missing);
    assert!(matches!(says(Serve::Date), Answer::Date(_)));
    for bad in [
        Serve::File(b"0123456789a".to_vec()),
        Serve::Endless,
        Serve::Trickle,
        Serve::Silent,
        Serve::Cut(b"0123".to_vec(), 2),
        Serve::Status(500),
        Serve::Status(206),
        Serve::Redirect("https://one.test/a".into()),
        Serve::Redirect("http://one.test/b".into()),
        Serve::Gzip(b"x".to_vec()),
    ] {
        assert!(matches!(says(bad.clone()), Answer::Failed(_)), "{bad:?}");
    }
    site.put("two.test/v1/x", Serve::File(b"two".to_vec()));
    site.block("one.test", true);
    let roots = ["https://one.test", "https://two.test/"].map(|root| Url::parse(root).unwrap());
    let answers = from_roots(&site, &roots, "v1/x", 10, Times::default().pointer);
    assert!(matches!(&answers[..], [Answer::Failed(_), Answer::File(two)] if two == b"two"));
}
