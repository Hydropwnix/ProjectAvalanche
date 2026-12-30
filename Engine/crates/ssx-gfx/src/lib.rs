//! The port's Scaleform GFx player (`Docs/research/ui.md` §5): runs the game's own `.gfx` movies
//! (`Docs/file-formats/gfx.md`) without an engine dependency — the movie library (`assets`), the display list and
//! timelines ([`display`]), drawing (`draw`: tessellation, the render list, the CPU rasteriser), text (`fonts`), the
//! ActionScript 2 VM ([`avm1`]) and the port's new screens built from layouts ([`author`]). The game's side of the
//! native bridge (the HUD, the front end) and its file sources over the data folder are `ssx-ui`'s; a crate of its own
//! since pull request #184.

mod assets;
pub mod author;
pub mod avm1;
pub mod display;
mod draw;
mod fonts;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

pub use assets::{fs, image, library};
pub use draw::{geom, raster, render, scale9, shape, tess};
pub use fonts::{bidi, fallback, faux, glyph, glyph_filter, ot, text};
