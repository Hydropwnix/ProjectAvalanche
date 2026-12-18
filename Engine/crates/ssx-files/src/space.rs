use std::path::Path;

use crate::error::{Error, at};
use crate::sys;

pub fn free_space(dir: &Path) -> Result<u64, Error> {
    at(|| dir.to_path_buf(), sys::free_space(dir))
}
