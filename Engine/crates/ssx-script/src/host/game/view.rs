use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

pub use ssx_content::live::view::{
    ClipMode, ClipSpec, MAX_DISTANCE, MAX_ITEMS, MAX_PENDING_RENDERS, MAX_RENDER_SIDE, MAX_VIEWS, Orbit,
    RENDERS_PER_SECOND, Subject, ViewSpec,
};

// PORT(choice): a package opens at most four model views in a second (an open loads its subject off the main thread)
// and starts at most `RENDERS_PER_SECOND` renders in a second (`ssx_content::live::view`); its generated images hold at
// most 64 MiB of RGBA texels and number at most 256 (the plan's caps for a package's images); the console had no view,
// render or image a package could make.
pub const OPENS_PER_SECOND: usize = 4;
pub const MAX_GENERATED_BYTES: u64 = 64 << 20;
pub const MAX_GENERATED: usize = 256;

// PORT(choice): a package's image of pixels (`image.new`, round modfiles1) is at most 2 048 a side (16 MiB of RGBA8,
// the texture side the UI's images keep), and a package publishes at most ten a second and at most 32 MiB of texels
// a second (a publish copies the picture out of the VM and the game makes its image of it at once; ten 16 MiB images
// a second would copy 160 MiB a second). The console had no image a package could make.
pub const MAX_PIXELS_SIDE: u32 = 2048;
pub const PUBLISHES_PER_SECOND: usize = 10;
pub const PUBLISHED_BYTES_PER_SECOND: u64 = 32 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct WantedView {
    pub package: String,
    pub n: u32,
    pub version: u64,
    pub spec: ViewSpec,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Render { spec: ViewSpec, size: [u32; 2] },
    Pixels { size: [u32; 2], rgba: Rgba },
}

#[derive(Clone, PartialEq)]
pub struct Rgba(pub Arc<Vec<u8>>);

impl std::fmt::Debug for Rgba {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes of RGBA", self.0.len())
    }
}

impl Source {
    pub fn bytes(&self) -> u64 {
        match self {
            Source::Render { size, .. } | Source::Pixels { size, .. } => rgba_bytes(*size),
        }
    }
}

pub fn rgba_bytes(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1]) * 4
}

#[derive(Clone, Debug, PartialEq)]
pub struct WantedImage {
    pub package: String,
    pub name: String,
    pub serial: u64,
    pub source: Source,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewSync {
    pub views: Vec<WantedView>,
    pub images: Vec<WantedImage>,
    pub user_images: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ViewReport {
    Loading,
    Shown,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewsFrame {
    pub views: BTreeMap<(String, u32), (u64, ViewReport)>,
    pub images: BTreeMap<(String, String), ImageOutcome>,
    pub users: BTreeMap<(String, ssx_content::user::FileKind, String), UserImageReport>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UserImageReport {
    Loading,
    Ready([u32; 2]),
    Failed(String),
}

pub type ImageOutcome = (u64, Result<[u32; 2], String>);

#[derive(Default)]
struct PackageViews {
    last: u32,
    opens: VecDeque<Duration>,
    renders: VecDeque<Duration>,
    publishes: VecDeque<(Duration, u64)>,
}

struct OpenView {
    version: u64,
    shown: u64,
    spec: ViewSpec,
}

#[derive(Default)]
pub struct Views {
    views: BTreeMap<(String, u32), OpenView>,
    images: BTreeMap<(String, String), (u64, Source)>,
    packages: BTreeMap<String, PackageViews>,
    serial: u64,
    user_images: BTreeSet<String>,
    sync: Arc<ViewSync>,
    dirty: bool,
}

fn fits(times: &mut VecDeque<Duration>, now: Duration, per_second: usize) -> bool {
    while times.front().is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1)) {
        times.pop_front();
    }
    times.len() < per_second
}

mod ops;
#[cfg(test)]
mod tests;
