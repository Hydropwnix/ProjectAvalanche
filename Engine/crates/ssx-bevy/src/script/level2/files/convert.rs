//! The Enhanced Menus game update: a picked video the game can't play as it is (an MP4, a MOV, a VP9 WebM...) is
//! converted with ffmpeg, when it's installed, to what it plays (AV1 in WebM): its first two minutes, at most
//! 1920 x 1080 and 60 fps, no sound. The picked file is never changed: the converted copy goes into a folder in the
//! system's temporary files and is then taken as a picked WebM would be. Runs on the pick's own thread (the game keeps going).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bevy::log::{info, warn};

/// The videos a picker offers besides WebM (converted first).
pub(super) const OTHER_VIDEOS: &[&str] =
    &["mp4", "m4v", "mov", "mkv", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "3gp", "ogv", "gif"];
/// How much of a converted video is kept, in seconds (a background loops).
const MAX_SECONDS: f64 = 120.0;
/// A conversion's folder, in the system's temporary files (the copy is removed once taken, or on failure).
const WORK: &str = "ProjectAvalanche-converting";

/// The picked video converted for the game: a WebM file to take in its place, removed by the caller once taken.
pub(super) fn to_webm(input: &Path) -> Result<PathBuf, String> {
    let ffmpeg = find_ffmpeg().ok_or(
        "this video needs ffmpeg to be converted (only AV1 WebM plays as it is): install it (PowerShell: winget \
         install ffmpeg), restart the game and pick the video again",
    )?;
    let dir = std::env::temp_dir().join(WORK);
    std::fs::create_dir_all(&dir).map_err(|e| format!("no folder for the conversion ({})", e.kind()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let out = dir.join(format!("{}-{stamp}.webm", std::process::id()));
    let total = duration(&ffmpeg, input).map_or(MAX_SECONDS, |d| d.min(MAX_SECONDS)).max(0.1);
    info!("scripts: converting a picked video with ffmpeg ({total:.0} s of it, AV1 in WebM)");
    // libaom first: its track header matches the one in the pictures (SVT-AV1's may not, which the game refuses).
    // High quality: a background is on screen the whole time in the menus.
    let encoders: [&[&str]; 2] = [
        &[
            "-c:v", "libaom-av1", "-usage", "realtime", "-cpu-used", "7", "-row-mt", "1", "-tiles", "2x2", "-crf", "20",
            "-b:v", "0", "-g", "240",
        ],
        &["-c:v", "libsvtav1", "-preset", "8", "-crf", "22", "-g", "240"],
    ];
    let mut last = String::new();
    for enc in encoders {
        let _ = std::fs::remove_file(&out);
        match convert(&ffmpeg, input, &out, enc) {
            Ok(()) => return Ok(out),
            Err(e) => {
                warn!("scripts: ffmpeg's conversion ({}) failed: {e}", enc[1]);
                last = e;
            }
        }
    }
    let _ = std::fs::remove_file(&out);
    Err(format!("the video couldn't be converted: {last}"))
}

/// The largest side a picture is read with to be scaled down (past it, refused as the game refuses it).
const MAX_SOURCE_SIDE: u32 = 16_384;

/// A picked picture with a side past `max`, scaled down to fit (its shape kept) into a PNG to take in its place,
/// removed by the caller once taken; `None` when it fits as it is (or isn't a picture this can read: the game's own
/// check then says why).
pub(super) fn shrink_picture(input: &Path, max: u32) -> Result<Option<PathBuf>, String> {
    let Ok(reader) = image::ImageReader::open(input).and_then(|r| r.with_guessed_format()) else { return Ok(None) };
    let Ok((w, h)) = reader.into_dimensions() else { return Ok(None) };
    if w <= max && h <= max {
        return Ok(None);
    }
    if w > MAX_SOURCE_SIDE || h > MAX_SOURCE_SIDE {
        return Err(format!("{w} × {h}: too large to scale down (at most {MAX_SOURCE_SIDE} on a side)"));
    }
    let mut reader = image::ImageReader::open(input)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("the picture cannot be read ({e})"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(2 << 30);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| format!("the picture cannot be read ({e})"))?;
    let k = f64::from(max) / f64::from(w.max(h));
    let fit = |side: u32| ((f64::from(side) * k).round() as u32).clamp(1, max);
    let (nw, nh) = (fit(w), fit(h));
    info!("scripts: a picked picture of {w} × {h} scaled down to {nw} × {nh} (the game's pictures are at most {max})");
    let shrunk = picture.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3);
    let dir = std::env::temp_dir().join(WORK);
    std::fs::create_dir_all(&dir).map_err(|e| format!("no folder for the picture ({})", e.kind()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let out = dir.join(format!("{}-{stamp}.png", std::process::id()));
    let saved = if shrunk.color().has_alpha() { shrunk.to_rgba8().save(&out) } else { shrunk.to_rgb8().save(&out) };
    if let Err(e) = saved {
        let _ = std::fs::remove_file(&out);
        return Err(format!("the scaled picture couldn't be written ({e})"));
    }
    Ok(Some(out))
}

/// A still of the video (a frame a second in, or its first), at most 384 wide, as a PNG to take as a picture,
/// removed by the caller once taken.
pub(super) fn still(input: &Path) -> Result<PathBuf, String> {
    let ffmpeg = find_ffmpeg().ok_or("no ffmpeg for the video's still")?;
    let dir = std::env::temp_dir().join(WORK);
    std::fs::create_dir_all(&dir).map_err(|e| format!("no folder for the still ({})", e.kind()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let out = dir.join(format!("{}-{stamp}.png", std::process::id()));
    for at in [&["-ss", "1"][..], &[][..]] {
        let _ = std::fs::remove_file(&out);
        let done = quiet(
            Command::new(&ffmpeg)
                .args(["-y", "-hide_banner", "-nostdin", "-loglevel", "error"])
                .args(at)
                .arg("-i")
                .arg(input)
                .args(["-frames:v", "1", "-vf", "scale='min(384,iw)':-2"])
                .arg(&out)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .status()
        .is_ok_and(|s| s.success());
        if done && std::fs::metadata(&out).is_ok_and(|m| m.len() > 0) {
            return Ok(out);
        }
    }
    let _ = std::fs::remove_file(&out);
    Err("ffmpeg made no still of the video".into())
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    cmd
}

/// ffmpeg on the PATH, or where winget puts it.
pub(super) fn find_ffmpeg() -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("ffmpeg")];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("Microsoft").join("WinGet").join("Links").join("ffmpeg.exe"));
    }
    candidates.into_iter().find(|c| {
        quiet(Command::new(c).arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()))
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// The video's length in seconds, from ffmpeg's look at it.
fn duration(ffmpeg: &Path, path: &Path) -> Option<f64> {
    let out = quiet(Command::new(ffmpeg).args(["-hide_banner", "-nostdin", "-i"]).arg(path).stdin(Stdio::null()))
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let at = text.find("Duration: ")? + "Duration: ".len();
    let t = text.get(at..at + 11)?;
    let mut parts = t.split(':');
    let h: f64 = parts.next()?.trim().parse().ok()?;
    let m: f64 = parts.next()?.trim().parse().ok()?;
    let s: f64 = parts.next()?.trim().parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

/// Converts the video to AV1 in WebM for the game: its first two minutes, at most 1920 x 1080 and 60 fps, no sound.
fn convert(ffmpeg: &Path, input: &Path, out: &Path, encoder: &[&str]) -> Result<(), String> {
    let seconds = format!("{MAX_SECONDS}");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-y", "-hide_banner", "-nostdin", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-t", seconds.as_str(), "-an", "-sn", "-dn", "-map", "0:v:0"])
        .args([
            "-vf",
            "scale=w='min(1920,iw)':h='min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2:\
             flags=lanczos,format=yuv420p",
            "-fpsmax",
            "60",
        ])
        .args(encoder)
        .args(["-f", "webm"])
        .arg(out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = quiet(&mut cmd).spawn().map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    let mut errs = String::new();
    if let Some(e) = child.stderr.take() {
        for line in BufReader::new(e).lines().map_while(Result::ok).take(200) {
            errs.push_str(&line);
            errs.push('\n');
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    if ok && out.is_file() {
        Ok(())
    } else {
        let first = errs.lines().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg failed").trim().to_string();
        Err(first.chars().take(300).collect())
    }
}
