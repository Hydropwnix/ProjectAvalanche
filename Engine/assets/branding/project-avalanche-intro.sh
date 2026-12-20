#!/bin/sh
# project-avalanche-intro.sh MASTER [OUT]: the game's intro movie (project-avalanche-intro.webm, beside this script)
# from its master, Project_Avalanche_V28.mp4 (3840 × 2160, 60 fps, 7.000 s = 420 pictures, H.264 High 8-bit BT.709
# limited range, left chroma siting; AAC LC 48 kHz stereo; sha256 bfdd82d1c88f6ed3…), as the game's movie reader takes a package's movie
# (Docs/architecture/content.md §20: WebM, AV1 Main 8-bit 4:2:0 at most 1920 × 1080 and 60 pictures a second, Vorbis).
# Made with FFmpeg n9.0.2 (zimg, SVT-AV1 4.2.0, libvorbis) on 2026-12-20 (the 5.000 s V9 on 2026-12-19); the master
# is not in Git.
#
# Why each step:
# 1. 3840 × 2160 → 1920 × 1080 with Lanczos in 16 bits, then to 8 bits with error diffusion: the intro is mostly dark
#    gradients (mean luma 6–35 of 255), where a plain 8-bit scale bands; the dither keeps them smooth. Stored lossless
#    (FFV1) for the encoder.
# 2. AV1 with SVT-AV1, preset 3, CRF 14, one key picture (the game plays the intro once from its start, never seeks),
#    no temporal filtering and no film grain (the game's decoder takes no film grain), variance boost (keeps the dark
#    gradients' dither; at CRF 20 the faint contour lines of the moving shots went soft). The sequence header states
#    BT.709 primaries, transfer and matrix, limited range and the master's left chroma siting, so the game converts it
#    as FFmpeg does. 8 bits: the game's decoder decodes 8-bit AV1 only.
# 3. The stream re-muxed from its raw OBUs: SVT-AV1 writes WebM's CodecPrivate from a sequence header made before the
#    encode, which differs from the stream's own in two bytes; the game's reader refuses a movie whose sequence
#    headers differ ("a sequence header other than the track's"). FFmpeg's OBU reader takes the stream's own.
# 4. The master's sound as Vorbis, quality 6, 48 kHz stereo (the mixer's rate: no resampling at the voice).
# Check: `cargo run --release -p ssx-content --example movie_walk -- project-avalanche-intro.webm` (the game's reader)
# and `cargo run --release -p ssx-movie --example movie_decode -- project-avalanche-intro.webm --child` (its decoder).
set -eu
master=$1
out=${2:-project-avalanche-intro.webm}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ffmpeg -hide_banner -loglevel error -y -i "$master" -map 0:v:0 \
  -vf "zscale=w=1920:h=1080:filter=lanczos:rangein=tv:range=tv:matrixin=709:matrix=709:chromal=left:chromalin=left,format=yuv420p16le,zscale=dither=error_diffusion,format=yuv420p" \
  -c:v ffv1 -level 3 "$tmp/scaled.mkv"
ffmpeg -hide_banner -loglevel error -y -i "$tmp/scaled.mkv" -c:v libsvtav1 -preset 3 -crf 14 -g 420 \
  -svtav1-params "tune=0:enable-tf=0:film-grain=0:enable-variance-boost=1:color-primaries=bt709:transfer-characteristics=bt709:matrix-coefficients=bt709:color-range=studio:chroma-sample-position=vertical" \
  -pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv -chroma_sample_location left \
  -an "$tmp/video.webm"
ffmpeg -hide_banner -loglevel error -y -i "$tmp/video.webm" -c copy -f obu "$tmp/video.obu"
ffmpeg -hide_banner -loglevel error -y -framerate 60 -f obu -i "$tmp/video.obu" -i "$master" -map 0:v:0 -map 1:a:0 \
  -c:v copy -c:a libvorbis -q:a 6 -ar 48000 -ac 2 -map_metadata -1 -map_chapters -1 \
  -fflags +bitexact -flags:v +bitexact -flags:a +bitexact \
  -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv -chroma_sample_location left "$out"
