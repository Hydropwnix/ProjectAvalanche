use std::io::{Read, Seek};

use ssx_content::movie::Limits;
use ssx_content::user::{FileKind, UserFolder};
use ssx_movie::{Event, MovieDecoder, Threads, Where};

// PORT(choice): a still is decoded on one thread of the decoder's process, each picture given as soon as its unit is
// in (rav1d's frame delay 1, not a batch of frames in flight), and the process is stopped once the first picture is
// back (the decoder dropped: `Isolated`'s drop kills it); a still is one picture, and the game's movie player keeps
// its own threads for the movies it plays. The console had no player files.
const THREADS: Threads = Threads { threads: 1, frame_delay: 1 };

pub(in crate::script::level2) fn first_picture(folder: &UserFolder, file: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let limits = Limits::default();
    let (f, len) = folder.open_file(FileKind::Movie, file, limits.max_file_bytes)?;
    first_picture_of(f, len, &limits, Where::Child).map_err(|why| format!("{file}: {why}"))
}

fn first_picture_of<R: Read + Seek>(r: R, len: u64, limits: &Limits, at: Where) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = MovieDecoder::open(r, len, limits, THREADS, at)?;
    decoder.skip_audio();
    loop {
        match decoder.next_event()? {
            Some(Event::Picture(frame)) => {
                let (w, h) = (frame.width, frame.height);
                if frame.rgba.len() as u64 != u64::from(w) * u64::from(h) * 4 {
                    return Err(format!("its first picture is not {w} × {h} RGBA texels"));
                }
                return Ok((w, h, frame.rgba));
            }
            Some(Event::Audio(_)) => {}
            None => return Err("it has no picture".into()),
        }
    }
}

#[cfg(test)]
mod tests;
