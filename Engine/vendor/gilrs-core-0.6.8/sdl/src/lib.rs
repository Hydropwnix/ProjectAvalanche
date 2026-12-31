//! Project Avalanche patch T31 (`Engine/vendor/PATCHES.md`): SDL 3's C interface (`sdl3-sys`) with the static library
//! this crate's build script makes behind it. The bindings' own build is not used (their feature `no-link`): it leaves
//! CMake's choice of the C runtime and several of SDL's subsystems to the machine it runs on.

#![no_std]

pub use sdl3_sys::everything as sys;
