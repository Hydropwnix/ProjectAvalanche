#!/bin/sh
# project-avalanche-intro.sh SOURCE [OUT]: the game's intro sound (intro/avalanche-v28.flac and
# intro/avalanche-load.flac, beside this script) from the intro's source, the folder its author's `Avalanche/` is in:
# Avalanche_V28.wav (the intro as composed: 336 000 frames, 7.000 s; sha256 4c6f7af74cc09da3…) and Avalanche_Load.wav
# (the same intro whose sounds ring on, for a longer boot: 1 584 000 frames, 33.000 s; sha256 3dd0f7dcba44b107…), both
# 48 kHz stereo 16-bit PCM, mixed by its `Avalanche_V28/audio.py` and `hold.py` from the recordings `fetch.py` names.
# The picture is no longer a file: the game draws it live from the same source's `video.cpp`
# (Engine/crates/ssx-bevy-ui/src/intro); the earlier movie (project-avalanche-intro.webm) is gone.
# Made with flac 1.5.0 on 2026-12-27; the WAVs are not in Git.
#
# Why each step:
# 1. FLAC, lossless: the game plays the mixes sample for sample (its test decodes both and compares their samples with
#    the WAVs' data hashes, below); -8 for the smallest files (384 466 and 1 828 710 bytes for 1 344 044 and
#    6 336 044 of WAV), no padding and no seek table (the game decodes each whole, once, at its start). The same input
#    gives the same bytes on a second run.
# Check: `cargo test -p ssx-audio --lib -- sfx::intro` (the frame counts, the sample hashes, the author's player).
#
# The recordings, and their terms (Engine/assets/licenses/intro-sound.txt, which the notices carry): Mixkit sound
# effects 2282, 2672, 2674, 2900, 2902 under the Mixkit Sound Effects Free License (https://mixkit.co/license/);
# Freesound 252692, 505999, 459981, 35480, 441666, 326868, 754420, 683421, 702903 under CC0 1.0
# (https://creativecommons.org/publicdomain/zero/1.0/). The data chunks' sha256: Avalanche_V28.wav
# 57e0bb44e219734f33a79e84bb9799463434a9953ea107d770578dfae1d0a59d, Avalanche_Load.wav
# 861ea40eb928a922b775ae23fae7f712f5b5334b905a95d6787500052310e410.
set -eu
src=$1/Avalanche
out=${2:-$(dirname "$0")/intro}
mkdir -p "$out"
flac -s -f -8 --no-padding --no-seektable -o "$out/avalanche-v28.flac" "$src/Avalanche_V28.wav"
flac -s -f -8 --no-padding --no-seektable -o "$out/avalanche-load.flac" "$src/Avalanche_Load.wav"
