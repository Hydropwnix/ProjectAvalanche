use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent,
    RawGamepadEvent,
};
use bevy::prelude::*;

use super::Ride;
use super::controls::PadRead;

const MAX_ENTRIES: usize = 4096;
const MAX_STEP: u64 = 3600 * 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Button(GamepadButton),
    Axis(GamepadAxis),
}

const CONTROLS: [(&str, Control); 20] = [
    ("a", Control::Button(GamepadButton::South)),
    ("b", Control::Button(GamepadButton::East)),
    ("x", Control::Button(GamepadButton::West)),
    ("y", Control::Button(GamepadButton::North)),
    ("lb", Control::Button(GamepadButton::LeftTrigger)),
    ("rb", Control::Button(GamepadButton::RightTrigger)),
    ("lt", Control::Button(GamepadButton::LeftTrigger2)),
    ("rt", Control::Button(GamepadButton::RightTrigger2)),
    ("back", Control::Button(GamepadButton::Select)),
    ("start", Control::Button(GamepadButton::Start)),
    ("ls", Control::Button(GamepadButton::LeftThumb)),
    ("rs", Control::Button(GamepadButton::RightThumb)),
    ("up", Control::Button(GamepadButton::DPadUp)),
    ("down", Control::Button(GamepadButton::DPadDown)),
    ("left", Control::Button(GamepadButton::DPadLeft)),
    ("right", Control::Button(GamepadButton::DPadRight)),
    ("lx", Control::Axis(GamepadAxis::LeftStickX)),
    ("ly", Control::Axis(GamepadAxis::LeftStickY)),
    ("rx", Control::Axis(GamepadAxis::RightStickX)),
    ("ry", Control::Axis(GamepadAxis::RightStickY)),
];

fn name(c: Control) -> &'static str {
    CONTROLS.iter().find(|(_, x)| *x == c).map_or("?", |(n, _)| n)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    step: u64,
    control: Control,
    value: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadScript {
    entries: Vec<Entry>,
}

impl PadScript {
    pub fn parse(v: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        for part in v.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (step, sets) = part.split_once(':').ok_or_else(|| format!("{part:?} is no STEP:CONTROL=VALUE"))?;
            let step: u64 = step.trim().parse().map_err(|_| format!("{part:?}: {step:?} is no step"))?;
            if !(1..=MAX_STEP).contains(&step) {
                return Err(format!("{part:?}: the step is 1 … {MAX_STEP}"));
            }
            for set in sets.split('+') {
                let (c, value) = set.split_once('=').ok_or_else(|| format!("{set:?} is no CONTROL=VALUE"))?;
                let c = c.trim().to_ascii_lowercase();
                let control = CONTROLS.iter().find(|(n, _)| *n == c).map(|(_, x)| *x).ok_or_else(|| {
                    format!("{c:?} is no control (a b x y lb rb lt rt back start ls rs up down left right lx ly rx ry)")
                })?;
                let value: f32 = value.trim().parse().map_err(|_| format!("{set:?}: {value:?} is no value"))?;
                let ok = match control {
                    Control::Button(GamepadButton::LeftTrigger2 | GamepadButton::RightTrigger2) => {
                        (0.0..=1.0).contains(&value)
                    }
                    Control::Button(_) => value == 0.0 || value == 1.0,
                    Control::Axis(_) => (-1.0..=1.0).contains(&value),
                };
                if !ok {
                    return Err(format!("{set:?}: a button is 0 or 1, a trigger 0 … 1, an axis −1 … 1"));
                }
                if entries.len() == MAX_ENTRIES {
                    return Err(format!("more than {MAX_ENTRIES} entries"));
                }
                entries.push(Entry { step, control, value });
            }
        }
        if entries.is_empty() {
            return Err("no entries".into());
        }
        entries.sort_by_key(|e| e.step);
        Ok(Self { entries })
    }

    fn controls(&self) -> Vec<Control> {
        CONTROLS.iter().map(|(_, c)| *c).filter(|c| self.entries.iter().any(|e| e.control == *c)).collect()
    }

    fn value(&self, control: Control, step: u64) -> f32 {
        self.entries.iter().rev().find(|e| e.control == control && e.step <= step).map_or(0.0, |e| e.value)
    }

    fn last_step(&self) -> u64 {
        self.entries.last().map_or(0, |e| e.step)
    }
}

#[derive(Resource)]
pub struct RideTest {
    pub pad_script: PadScript,
}

const MAX_MISMATCH_LINES: u32 = 50;

// PORT(choice): a test option (absent in play): a scripted pad connected through Bevy's raw gamepad events, its values
// for a ride step sent before the frame whose steps it is due in, for a check of the game's own input path (the
// pad's settings, the latch, the scheme) against `ride_sim` and the original in Xenia; the console's steps poll the
// player's pad (`XamInputGetState` through 0x8317ACD8 in each step's reader 0x82BD6CF0) and have no such pad.
#[derive(Resource)]
pub(super) struct PadScriptRun {
    pad: Entity,
    sent: Vec<(Control, f32)>,
    checked: u64,
    steps: u64,
    differed: u64,
    lines: u32,
    reported: bool,
}

pub(super) fn send(
    ride: Res<Ride>,
    test: Option<Res<RideTest>>,
    run: Option<ResMut<PadScriptRun>>,
    mut commands: Commands,
    (mut connect, mut raw): (MessageWriter<GamepadConnectionEvent>, MessageWriter<RawGamepadEvent>),
) {
    let Some(script) = test.as_ref().map(|t| &t.pad_script) else { return };
    let Some(mut run) = run else {
        let pad = commands
            .spawn((
                Name::new("test pad"),
                ssx_bevy_core::world_bridge::ScriptPad,
                ssx_bevy_core::level_scope::LevelEntity,
            ))
            .id();
        let connection = GamepadConnection::Connected { name: "test pad".into(), vendor_id: None, product_id: None };
        connect.write(GamepadConnectionEvent::new(pad, connection));
        let sent = script.controls().into_iter().map(|c| (c, 0.0)).collect();
        commands.insert_resource(PadScriptRun {
            pad,
            sent,
            checked: 0,
            steps: 0,
            differed: 0,
            lines: 0,
            reported: false,
        });
        info!(
            "pad script: the test pad connected ({} entries, the last at step {})",
            script.entries.len(),
            script.last_step()
        );
        return;
    };
    let step = ride.steps + 1;
    let pad = run.pad;
    for (control, sent) in run.sent.iter_mut() {
        let value = script.value(*control, step);
        if value == *sent {
            continue;
        }
        info!("Ride step {step}: pad script: {} {value} (was {sent})", name(*control));
        raw.write(match *control {
            Control::Button(b) => RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(pad, b, value)),
            Control::Axis(a) => RawGamepadEvent::Axis(RawGamepadAxisChangedEvent::new(pad, a, value)),
        });
        *sent = value;
    }
}

pub(super) fn check(
    ride: Res<Ride>,
    test: Option<Res<RideTest>>,
    run: Option<ResMut<PadScriptRun>>,
    pads: Query<&Gamepad>,
) {
    let (Some(script), Some(mut run)) = (test.as_ref().map(|t| &t.pad_script), run) else { return };
    let step = ride.steps;
    if step == run.checked || step == 0 {
        return;
    }
    if step < run.checked {
        info!("pad script: the ride began again (step {step} after {}): the script runs from its start", run.checked);
        run.reported = false;
    }
    run.checked = step;
    let Ok(pad) = pads.get(run.pad) else { return };
    let read = ride.latch.pad(run.pad, pad);
    let mut wrong = Vec::new();
    for (control, _) in &run.sent {
        let want = script.value(*control, step);
        let got = match *control {
            Control::Button(b @ (GamepadButton::LeftTrigger2 | GamepadButton::RightTrigger2)) => read.value(b),
            Control::Button(b) => f32::from(u8::from(read.pressed(b))),
            Control::Axis(a) => pad.get(a).unwrap_or(0.0),
        };
        if (got - want).abs() > 1e-3 {
            wrong.push(format!("{} {got} (the script {want})", name(*control)));
        }
    }
    run.steps += 1;
    if !wrong.is_empty() {
        run.differed += 1;
        if run.lines < MAX_MISMATCH_LINES {
            run.lines += 1;
            warn!("Ride step {step}: pad script: the step read {}", wrong.join(", "));
        }
    }
    if !run.reported && step > script.last_step() {
        run.reported = true;
        info!(
            "pad script: {} steps checked to step {step}, {} read other values than the script",
            run.steps, run.differed
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_holds_each_control_from_its_step_until_the_next_entry() {
        let s = PadScript::parse("160:a=1+right=1, 182:a=0,192:right=0+a=1, 270:a=0, 5:lx=-0.5, 5:lt=0.25")
            .expect("a script");
        let a = Control::Button(GamepadButton::South);
        let right = Control::Button(GamepadButton::DPadRight);
        let lx = Control::Axis(GamepadAxis::LeftStickX);
        assert_eq!(s.controls(), vec![a, Control::Button(GamepadButton::LeftTrigger2), right, lx]);
        let at = |c, step| s.value(c, step);
        assert_eq!(
            (at(a, 159), at(a, 160), at(a, 181), at(a, 182), at(a, 192), at(a, 269), at(a, 270)),
            (0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0)
        );
        assert_eq!((at(right, 159), at(right, 191), at(right, 192)), (0.0, 1.0, 0.0));
        assert_eq!((at(lx, 4), at(lx, 5), at(lx, 9999)), (0.0, -0.5, -0.5));
        assert_eq!(s.last_step(), 270);
        let s = PadScript::parse("10:a=1,10:a=0").expect("a script");
        assert_eq!(s.value(a, 10), 0.0);
    }

    #[test]
    fn a_script_refuses_what_it_cannot_send() {
        for bad in [
            "",
            ",",
            "a=1",
            "0:a=1",
            "108001:a=1",
            "-1:a=1",
            "10:a",
            "10:a=0.5",
            "10:lx=1.5",
            "10:lt=-0.1",
            "10:zz=1",
            "10:a=nan",
            "10:lx=inf",
            "x:a=1",
            "10:a=1+",
        ] {
            assert!(PadScript::parse(bad).is_err(), "{bad:?}");
        }
        let long: Vec<String> = (1..=MAX_ENTRIES as u64 + 1).map(|i| format!("{i}:a=1")).collect();
        assert!(PadScript::parse(&long.join(",")).is_err());
        let most: Vec<String> = (1..=MAX_ENTRIES as u64).map(|i| format!("{i}:a=1")).collect();
        assert!(PadScript::parse(&most.join(",")).is_ok());
    }
}
