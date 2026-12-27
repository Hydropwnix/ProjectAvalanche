use std::sync::Arc;

use super::*;

fn mixes() -> Mixes {
    Mixes::decode().expect("the intro's mixes")
}

const V28_SAMPLES_SHA256: &str = "57e0bb44e219734f33a79e84bb9799463434a9953ea107d770578dfae1d0a59d";
const LOAD_SAMPLES_SHA256: &str = "861ea40eb928a922b775ae23fae7f712f5b5334b905a95d6787500052310e410";

#[test]
fn the_mixes_decode_bit_exact_to_their_frame_counts() {
    use sha2::{Digest, Sha256};
    let m = mixes();
    assert_eq!(m.original.len(), 2 * 336_000);
    assert_eq!(m.extended.len(), 2 * 1_584_000);
    for (decoded, want) in [(&m.original, V28_SAMPLES_SHA256), (&m.extended, LOAD_SAMPLES_SHA256)] {
        let mut hash = Sha256::new();
        for x in decoded.iter() {
            let s = x * 32768.0;
            assert!(s == s.trunc() && (-32768.0..=32767.0).contains(&s), "{x} is no 16-bit sample");
            hash.update((s as i16).to_le_bytes());
        }
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(got, want);
    }
    assert_eq!(m.original[..2 * 171_360], m.extended[..2 * 171_360]);
}

#[test]
fn the_player_plays_test_cpps_cases() {
    let m = mixes();
    let x = &m.original;
    for ready in [0u32, 171_359, 171_360, 171_361, 300_000, 1_583_999, 1_584_000, 1_584_001, 1_920_000, 4_800_000] {
        let shared = Arc::new(Shared::default());
        let mut p = Player::new(&m, shared.clone());
        let size = if ready <= SPLIT { ORIGINAL_END } else { ready.max(RELEASE_FROM) + RELEASE };
        let mut dst = vec![0.0f32; 2 * size as usize];
        let mut i = 0u32;
        while i < size {
            if i == ready {
                shared.loaded();
            }
            let count = 511.min(if i < ready { ready } else { size } - i);
            p.render(&mut dst[2 * i as usize..2 * (i + count) as usize]);
            i += count;
        }
        assert!(p.is_done(), "{ready}");
        if ready <= SPLIT {
            assert!(dst[..] == x[..], "{ready}: the composed mix");
        } else {
            assert_eq!(dst.last(), Some(&0.0), "{ready}");
            assert!(dst[..2 * SPLIT as usize] == x[..2 * SPLIT as usize], "{ready}: the shared lead-in");
        }
    }
}

#[test]
fn the_playback_adds_its_blocks_and_publishes_its_state() {
    let m = mixes();
    let shared = Arc::new(Shared::default());
    let mut pb = Playback::new(&m, shared.clone(), 256);
    assert_eq!(shared.heard_seconds(5_000_000_000), None, "nothing heard yet");
    let mut out = vec![0.25f32; 6 * 256];
    let heard_end = 2_000_000_000u64;
    pb.mix_into(&mut out, 6, |n| {
        assert_eq!(n, 256);
        heard_end
    });
    for (k, f) in out.as_chunks::<6>().0.iter().enumerate() {
        assert_eq!(f[0], 0.25 + m.original[2 * k]);
        assert_eq!(f[1], 0.25 + m.original[2 * k + 1]);
        assert!(f[2..].iter().all(|v| *v == 0.25));
    }
    let origin = heard_end - 256 * 1_000_000_000 / 48_000;
    assert_eq!(shared.heard_seconds(origin + 1_000_000_000), Some(1.0));
    assert_eq!(shared.path(), PATH_UNDECIDED);
    let mut stereo = vec![0.0f32; 2 * 4096];
    while shared.path() == PATH_UNDECIDED {
        pb.mix_into(&mut stereo, 2, |_| 0);
        stereo.fill(0.0);
    }
    assert_eq!(shared.path(), PATH_LONG);
    shared.loaded();
    while !shared.done() {
        pb.mix_into(&mut stereo, 2, |_| 0);
        stereo.fill(0.0);
    }
    assert_eq!(shared.release_at(), Some(u64::from(RELEASE_FROM)), "the block after the ready flag, at 5.5 s");
    pb.mix_into(&mut stereo, 2, |_| 0);
    assert!(stereo.iter().all(|v| *v == 0.0), "silence once done");
    let shared = Arc::new(Shared::default());
    shared.loaded();
    let mut pb = Playback::new(&m, shared.clone(), 256);
    while !shared.done() {
        pb.mix_into(&mut stereo, 2, |_| 0);
    }
    assert_eq!((shared.path(), shared.release_at()), (PATH_SHORT, None));
}
