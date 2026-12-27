//! The saves' audio settings and store (`Docs/file-formats/save.md` §4a): what a profile keeps of the audio system.
//! Here, not in `ssx-audio` with the engines that apply them, since pull request #184: the career's saves read and
//! write them without the audio crate.

pub mod settings;
pub mod store;
