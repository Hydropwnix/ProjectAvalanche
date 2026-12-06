mod json;
mod read;
mod site;
mod types;
mod verify;

pub use read::{Error, MAX_INDEX_BYTES, MAX_SIGNATURE_BYTES, package_name, read_index, valid_package_name};
pub use site::{MAX_NOTES_BYTES, MAX_README_BYTES, MAX_SITE_BYTES, ProjectText, Site, read_site, site_from_value};
pub use types::{
    Asset, Category, Changes, Channel, Checked, Contains, ExtraRef, Extras, GalleryImage, Index, Links, Media, Need,
    Online, Owner, Project, ProjectType, Repo, Requires, Version,
};
pub use verify::{SIGNATURE_BYTES, decode_signature, verify, verify_and_read};

#[cfg(test)]
mod tests;
