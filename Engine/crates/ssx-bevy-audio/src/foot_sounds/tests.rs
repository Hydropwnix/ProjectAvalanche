use super::*;
use bevy::math::Vec3;

#[test]
fn the_sounds_are_short_heard_and_end_in_silence() {
    assert_eq!(takes().len(), MOVES.len() * STUFFS.len());
    for (tag, of) in takes() {
        let set = set(of);
        assert_eq!(set.len(), TAKES);
        for s in set {
            let peak = s.samples.iter().fold(0.0f32, |a, b| a.max(b.abs()));
            assert!((0.25..=1.0).contains(&peak), "{tag}: {peak}");
            assert!(s.samples.len() < 90_000 && s.samples.last().is_some_and(|x| x.abs() < 0.01), "{tag}");
        }
        assert_ne!(set[0].samples, set[1].samples, "{tag}");
    }
    assert!(takes().contains_key("OnFoot_Hit_Snow") && takes().contains_key("OnFoot_Burst_Snow"));
    let w = whoosh();
    assert!(w.channels == 1 && w.samples.len() == (WHOOSH_TIME * RATE) as usize);
    assert!(w.samples.last().is_some_and(|x| x.abs() < 0.01));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Owner {
    Foot { handed: bool },
    Other,
}

#[derive(Clone, Copy, Debug)]
struct Voice {
    owner: Owner,
    left: f32,
    paused: bool,
}

#[derive(Default)]
struct Handles {
    voices: Vec<Option<Voice>>,
    wrong: Vec<String>,
    whooshes: usize,
    one_shots: usize,
}

impl Handles {
    fn take_slot(&mut self, v: Voice) -> u32 {
        let i = self.voices.iter().position(Option::is_none).unwrap_or(self.voices.len());
        if i == self.voices.len() {
            self.voices.push(None);
        }
        self.voices[i] = Some(v);
        i as u32 + 1
    }

    fn ours(&mut self, h: u32, what: &str) -> Option<usize> {
        let i = (h as usize).checked_sub(1)?;
        match self.voices.get(i).copied().flatten() {
            Some(v) if v.owner == (Owner::Foot { handed: false }) => Some(i),
            other => {
                self.wrong.push(format!("{what} {h}: {other:?}"));
                None
            }
        }
    }

    fn other(&mut self) {
        self.take_slot(Voice { owner: Owner::Other, left: 0.1, paused: false });
    }

    fn play(&mut self, dt: f32) {
        for slot in &mut self.voices {
            if let Some(v) = slot {
                if !v.paused {
                    v.left -= dt;
                }
                if v.left <= 0.0 && v.owner != (Owner::Foot { handed: false }) {
                    *slot = None;
                }
            }
        }
    }

    fn foot_voices(&self) -> usize {
        self.voices.iter().flatten().filter(|v| v.owner != Owner::Other).count()
    }
}

impl Voices for Handles {
    fn voice(&self) -> Option<(String, String)> {
        Some(("fe_patch".into(), VOICE.into()))
    }
    fn start(&mut self, _: &(String, String), sample: Arc<Samples48>, _: f32, _: f32, label: &str) -> Option<u32> {
        if label == "OnFoot_Throw" {
            self.whooshes += 1;
        } else {
            self.one_shots += 1;
        }
        let left = sample.frames() as f32 / RATE;
        Some(self.take_slot(Voice { owner: Owner::Foot { handed: false }, left, paused: false }))
    }
    fn route(&mut self, h: u32, _: &str) -> bool {
        self.ours(h, "route").is_some()
    }
    fn hand_over(&mut self, h: u32) {
        if let Some(i) = self.ours(h, "hand over")
            && let Some(v) = &mut self.voices[i]
        {
            v.owner = Owner::Foot { handed: true };
        }
    }
    fn handed_over(&self) -> usize {
        self.voices.iter().flatten().filter(|v| v.owner == (Owner::Foot { handed: true })).count()
    }
    fn remaining(&mut self, h: u32) -> Option<f32> {
        let i = self.ours(h, "poll")?;
        let left = self.voices[i]?.left;
        if left > 0.0 {
            return Some(left);
        }
        self.voices[i] = None;
        None
    }
    fn fade(&mut self, h: u32, secs: f32) {
        if let Some(i) = self.ours(h, "fade")
            && let Some(v) = &mut self.voices[i]
        {
            v.left = v.left.min(secs);
        }
    }
    fn pause(&mut self, h: u32, paused: bool) {
        if let Some(i) = self.ours(h, "pause")
            && let Some(v) = &mut self.voices[i]
        {
            v.paused = paused;
        }
    }
}

fn ball(number: u32, burst: Option<f32>) -> Snowball {
    Snowball {
        position: Vec3::new(number as f32, 1.0, -5.0),
        velocity: if burst.is_some() { Vec3::ZERO } else { Vec3::new(0.0, 2.0, -18.0) },
        age: 0.0,
        burst: burst.map(|t| (Vec3::Y, t)),
        on: Struck::Ground(ssx_physics::foot::Ground::Snow),
        number,
    }
}

#[test]
fn no_handle_is_used_once_it_is_not_the_sounds_own() {
    const DT: f32 = 1.0 / 60.0;
    let (mut sounds, mut h) = (FootSounds::default(), Handles::default());
    for step in 0..600 {
        let t = step as f32 * DT;
        let mut f = FootFrame { feet: [0.0; 3], balls: [None; MAX_BALLS], rewinding: false };
        f.balls[0] = match t {
            t if t < 0.5 => Some(ball(1, None)),
            t if t < 1.0 => Some(ball(1, Some(t - 0.5))),
            t if t < 3.5 => Some(ball(3, None)),
            _ => None,
        };
        f.balls[1] = match t {
            t if (0.2..3.3).contains(&t) => Some(ball(2, None)),
            t if (3.3..3.5).contains(&t) => Some(ball(2, Some(t - 3.3))),
            _ => None,
        };
        f.rewinding = (5.0..5.5).contains(&t);
        f.balls[2] = f.rewinding.then(|| ball(4, if t < 5.2 { None } else { Some(t - 5.2) }));
        let paused = (1.5..2.0).contains(&t);
        if (3.5..3.5 + DT).contains(&t) {
            sounds.let_go(&mut h);
        }
        sounds.voices(&mut h, (!paused).then_some(&f), paused);
        h.play(DT);
        if step % 3 == 0 {
            h.other();
        }
    }
    assert!(h.wrong.is_empty(), "{:#?}", h.wrong);
    assert_eq!((h.whooshes, h.one_shots), (3, 2), "balls 1 to 3 whoosh, balls 1 and 2 burst heard");
    assert_eq!(h.foot_voices(), 0, "every sound on foot ended and left the mixer");
    assert!(sounds.fading.is_empty() && sounds.balls.iter().all(Option::is_none));
}

#[test]
fn the_sounds_handed_over_are_bounded() {
    let mut h = Handles::default();
    let mut sounds = FootSounds::default();
    for _ in 0..3 * MAX_VOICES {
        sounds.start(&mut h, "OnFoot_Burst_Snow", 1);
    }
    assert_eq!(h.handed_over(), MAX_VOICES);
    assert!(h.wrong.is_empty(), "{:#?}", h.wrong);
}
