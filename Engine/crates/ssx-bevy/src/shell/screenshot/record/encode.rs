use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;

use bevy::image::Image;
use bevy::render::render_resource::TextureFormat;

const QUEUED_FRAMES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Bgra,
    Rgba,
}

impl Layout {
    fn pix_fmt(self) -> &'static str {
        match self {
            Layout::Bgra => "bgra",
            Layout::Rgba => "rgba",
        }
    }
}

pub fn pixels(image: Image) -> Result<(u32, u32, Layout, Vec<u8>), String> {
    let (w, h) = (image.width(), image.height());
    let layout = match image.texture_descriptor.format {
        TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => Some(Layout::Bgra),
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => Some(Layout::Rgba),
        _ => None,
    };
    let (layout, data) = match layout {
        Some(l) => (l, image.data.ok_or("a captured frame without pixels")?),
        None => {
            let rgba = image.try_into_dynamic().map_err(|e| format!("converting a captured frame: {e}"))?.to_rgba8();
            (Layout::Rgba, rgba.into_raw())
        }
    };
    if data.len() as u64 != u64::from(w) * u64::from(h) * 4 {
        return Err(format!("a captured frame of {w} x {h} holds {} bytes, not {}", data.len(), w * h * 4));
    }
    Ok((w, h, layout, data))
}

pub fn ffmpeg_args(out: &Path, w: u32, h: u32, layout: Layout, fps: u32, crf: u8) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-n", "-f", "rawvideo", "-pix_fmt"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.push(layout.pix_fmt().into());
    args.extend(["-s".into(), format!("{w}x{h}"), "-framerate".into(), fps.to_string(), "-i".into(), "-".into()]);
    args.extend(
        [
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    args.push(crf.to_string());
    args.extend(["-g".into(), fps.to_string()]);
    for (k, v) in [("-colorspace", "bt709"), ("-color_primaries", "bt709"), ("-color_trc", "bt709")] {
        args.extend([k.to_string(), v.to_string()]);
    }
    args.extend(["-color_range".into(), "tv".into(), "-f".into(), "matroska".into()]);
    args.push(out.to_string_lossy().into_owned());
    args
}

pub struct Encoder {
    tx: Option<SyncSender<Arc<Vec<u8>>>>,
    thread: Option<JoinHandle<Result<(), String>>>,
    pub size: (u32, u32),
    pub layout: Layout,
}

impl Encoder {
    pub fn start(out: &Path, (w, h): (u32, u32), layout: Layout, fps: u32, crf: u8) -> Result<Self, String> {
        if w == 0 || h == 0 || w % 2 == 1 || h % 2 == 1 {
            return Err(format!("a window of {w} x {h}: H.264 in 4:2:0 needs even sides"));
        }
        let log_path = PathBuf::from(format!("{}.ffmpeg.log", out.display()));
        let log = File::create(&log_path).map_err(|e| format!("{}: {e}", log_path.display()))?;
        // PORT(choice): the recording's frames go to the system's `ffmpeg` (found on the PATH), a separate program,
        // as raw BGRA / RGBA through a pipe, encoded by x264 as they come (a test option for the project's videos;
        // nothing of ffmpeg is linked into the game); the console had no recording of its own.
        let mut child = Command::new("ffmpeg")
            .args(ffmpeg_args(out, w, h, layout, fps, crf))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(|e| format!("starting ffmpeg: {e}"))?;
        let stdin = child.stdin.take().ok_or("ffmpeg without an input pipe")?;
        let (tx, rx) = sync_channel::<Arc<Vec<u8>>>(QUEUED_FRAMES);
        let thread = std::thread::Builder::new()
            .name("ssx_record_encode".into())
            .spawn(move || write_frames(rx, stdin, child))
            .map_err(|e| format!("the encoder's thread: {e}"))?;
        Ok(Self { tx: Some(tx), thread: Some(thread), size: (w, h), layout })
    }

    pub fn send(&self, frame: Arc<Vec<u8>>) -> Result<(), String> {
        let tx = self.tx.as_ref().ok_or("the encoder has finished")?;
        tx.send(frame).map_err(|_| "the encoder stopped (its log says why)".to_string())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        self.tx = None;
        match self.thread.take() {
            Some(t) => t.join().map_err(|_| "the encoder's thread panicked".to_string())?,
            None => Ok(()),
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn write_frames(rx: Receiver<Arc<Vec<u8>>>, mut stdin: ChildStdin, mut child: Child) -> Result<(), String> {
    let mut written = Ok(());
    for frame in rx {
        if let Err(e) = stdin.write_all(frame.as_slice()) {
            written = Err(format!("writing a frame to ffmpeg: {e}"));
            break;
        }
    }
    drop(stdin);
    let status = child.wait().map_err(|e| format!("waiting for ffmpeg: {e}"))?;
    written?;
    if status.success() { Ok(()) } else { Err(format!("ffmpeg ended with {status}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_name_the_frames_and_never_overwrite() {
        let a = ffmpeg_args(Path::new("/r/take.mkv"), 2560, 1440, Layout::Bgra, 60, 12);
        let joined = a.join(" ");
        assert!(joined.starts_with("-hide_banner -loglevel warning -n -f rawvideo -pix_fmt bgra -s 2560x1440"));
        assert!(joined.contains("-framerate 60 -i - "));
        assert!(joined.contains("-c:v libx264 -preset veryfast -crf 12 -g 60"));
        assert!(joined.ends_with("-color_range tv -f matroska /r/take.mkv"));
        let rgba = ffmpeg_args(Path::new("t.mkv"), 1080, 1920, Layout::Rgba, 30, 0).join(" ");
        assert!(rgba.contains("-pix_fmt rgba -s 1080x1920 -framerate 30"));
        assert!(rgba.contains("-crf 0 -g 30"));
    }

    #[test]
    fn odd_sides_are_refused_before_ffmpeg_starts() {
        let e = Encoder::start(Path::new("/nonexistent/x.mkv"), (1081, 1920), Layout::Bgra, 60, 12).err();
        assert_eq!(e.as_deref(), Some("a window of 1081 x 1920: H.264 in 4:2:0 needs even sides"));
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_refused() {
        use bevy::asset::RenderAssetUsages;
        use bevy::render::render_resource::{Extent3d, TextureDimension};
        let size = Extent3d { width: 4, height: 2, depth_or_array_layers: 1 };
        let ok = Image::new(size, TextureDimension::D2, vec![7; 32], TextureFormat::Bgra8UnormSrgb, default_usage());
        let (w, h, layout, data) = pixels(ok).unwrap();
        assert_eq!((w, h, layout, data.len()), (4, 2, Layout::Bgra, 32));
        let mut short = Image::new(size, TextureDimension::D2, vec![7; 32], TextureFormat::Rgba8Unorm, default_usage());
        short.data = Some(vec![0; 31]);
        assert!(pixels(short).unwrap_err().contains("holds 31 bytes, not 32"));

        fn default_usage() -> RenderAssetUsages {
            RenderAssetUsages::MAIN_WORLD
        }
    }
}
