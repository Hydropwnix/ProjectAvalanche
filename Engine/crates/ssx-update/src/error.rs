use std::fmt;
use std::io;
use std::path::PathBuf;

use ssx_core::text::shown_max;

use crate::types::Platform;

#[derive(Debug)]
pub enum Error {
    Disk(io::Error),
    Newer(String),
    OtherSystem(Platform),
    Busy,
    Runs(String),
    Blocked(PathBuf),
    Changed(String),
    Space { need: u64, free: u64 },
    Stopped,
    SelfCheck { program: String, why: String },
    Download { object: String, tries: Vec<String> },
    Refused(String),
    Unfinished(String),
    Local,
    Unconfirmed,
    Old,
    BackUp(String),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::Unsupported => Self::Newer(error.to_string()),
            _ => Self::Disk(error),
        }
    }
}

impl From<crate::json::Refused> for Error {
    fn from(refused: crate::json::Refused) -> Self {
        Self::Refused(refused.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disk(e) => write!(f, "{e}"),
            Self::Newer(what) => write!(f, "{what}"),
            Self::OtherSystem(platform) => write!(f, "this folder holds the build for {}", platform.name()),
            Self::Busy => f.write_str("another launcher is working in this folder"),
            Self::Runs(program) => write!(f, "{program} is running: close it first"),
            Self::Blocked(path) => {
                let path = path.display().to_string();
                write!(f, "a folder or a link is where a file of the build must go: {}", shown_max(&path, 400))
            }
            Self::Changed(what) => write!(f, "changed since the update was prepared: {}", shown_max(what, 400)),
            Self::Space { need, free } => {
                let mb = |bytes: &u64| bytes.div_ceil(1_000_000);
                write!(f, "not enough free space: {} MB are needed, {} MB are free", mb(need), free / 1_000_000)
            }
            Self::Stopped => f.write_str("paused"),
            Self::SelfCheck { program, why } => write!(f, "{program} of the new build does not start here: {why}"),
            Self::Download { object, tries } => {
                write!(f, "{object} could not be downloaded")?;
                tries.iter().try_for_each(|why| write!(f, "; {}", shown_max(why, 200)))
            }
            Self::Refused(what) => write!(f, "{}", shown_max(what, 500)),
            Self::Unfinished(why) => write!(f, "an interrupted update could not be put right: {why}"),
            Self::Local => f.write_str("a launcher built on this PC has no updates"),
            Self::Unconfirmed => f.write_str("no update can be confirmed at the moment"),
            Self::Old => f.write_str("the other channel's news are too old"),
            Self::BackUp(why) => write!(f, "your saves could not be backed up: {}", shown_max(why, 400)),
        }
    }
}

impl std::error::Error for Error {}
