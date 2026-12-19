use super::{DP, HudEditor, SOUND_REFUSED, SOUND_STEP};
use crate::game::fe::FrontEnd;
use crate::game::hud::layout::{Placement, SIZES};
use crate::game::input::reader::PadValues;
use crate::game::input::{KEYBOARD_DEVICE, PADS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Pad,
    Keyboard,
    Mouse,
}

impl Device {
    pub fn of_press(device: u8) -> Option<Device> {
        match device {
            d if usize::from(d) < PADS => Some(Device::Pad),
            KEYBOARD_DEVICE => Some(Device::Keyboard),
            _ => None,
        }
    }
}

const REPEAT_FIRST: f32 = 0.330;
const REPEAT_LESS: f32 = 0.085;
const REPEAT_LEAST: f32 = 0.160;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Repeat {
    way: i8,
    held: f32,
    due: f32,
    gap: f32,
}

impl Repeat {
    pub(super) fn fires(&mut self, way: i8, dt: f32) -> u32 {
        if way == 0 || way != self.way {
            *self = Repeat { way, held: 0.0, due: REPEAT_FIRST, gap: REPEAT_FIRST - REPEAT_LESS };
            return 0;
        }
        self.held += dt.max(0.0);
        let mut n = 0;
        while self.held >= self.due && n < 8 {
            self.due += self.gap.max(REPEAT_LEAST);
            self.gap -= REPEAT_LESS;
            n += 1;
        }
        n
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Repeats {
    fade: Repeat,
    size: Repeat,
}

pub fn held(pads: &[PadValues]) -> [i8; 2] {
    use crate::game::input::reader as r;
    let (mut o, mut z) = ([false; 2], [false; 2]);
    for p in pads {
        o[0] |= p.buttons[r::LEFT_SHOULDER] >= 0.5;
        o[1] |= p.buttons[r::RIGHT_SHOULDER] >= 0.5;
        z[0] |= p.buttons[r::LEFT_TRIGGER] >= 0.5;
        z[1] |= p.buttons[r::RIGHT_TRIGGER] >= 0.5;
    }
    let way = |[less, more]: [bool; 2]| i8::from(more) - i8::from(less);
    [way(o), way(z)]
}

// PORT(choice): on the HUD layout screen a held bumper or trigger keeps fading or sizing the part being edited on the
// schedule the movies' menus repeat a held D-pad with (330 ms, then 85 ms sooner each time down to 160 ms; the D-pad
// and the left stick, which the reader posts as the D-pad, are repeated by the menus themselves); the game's menus
// repeat no bumper or trigger. The console has no layout screen.
pub fn hold(fe: Option<&mut FrontEnd>, [fade, size]: [i8; 2], dt: f32) {
    let Some(fe) = fe else { return };
    let h = &mut fe.ava.hud;
    if !h.open || h.asking || !h.editing {
        h.repeat = Repeats::default();
        return;
    }
    let mut changed = false;
    let mut tried = false;
    for _ in 0..h.repeat.fade.fires(fade, dt) {
        tried = true;
        changed |= h.fade(f32::from(fade));
    }
    for _ in 0..h.repeat.size.fires(size, dt) {
        tried = true;
        changed |= h.grow(f32::from(size));
    }
    if tried {
        fe.play_sound(if changed { SOUND_STEP } else { SOUND_REFUSED });
        fe.publish.push(DP.into());
    }
}

pub fn pressed(fe: Option<&mut FrontEnd>, device: Option<u8>) {
    let Some(fe) = fe else { return };
    let Some(d) = device.and_then(Device::of_press) else { return };
    if fe.ava.hud.device != d {
        fe.ava.hud.device = d;
        if fe.ava.hud.open {
            fe.publish.push(DP.into());
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    pub at: [f32; 2],
    pub moved: bool,
    pub left: [bool; 2],
    pub middle: [bool; 2],
    pub wheel: i32,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Drag {
    Move { from: [f32; 2], start: Placement, moved: bool },
    Fade { from: f32, start: u8 },
    Slider { row: usize },
}

// PORT(choice): the pointer on the HUD layout screen: the part under it is picked out, a left press picks it for
// editing and a drag moves it (on the grid's step), the wheel sizes the part under it, and the middle button held and
// dragged left or right fades it; with no part under the pointer the wheel and the middle button change the part being
// edited, and nothing while none is; the window's sliders follow a press or a drag along them; a press on the window
// elsewhere (its button guide) goes on to the menus. The console has no pointer. Returns whether the read goes on to
// the menus.
pub fn pointer(fe: &mut FrontEnd, m: Pointer) -> bool {
    let h = &mut fe.ava.hud;
    if !h.open {
        return true;
    }
    if m.moved || m.left[0] || m.middle[0] || m.wheel != 0 {
        if h.device != Device::Mouse {
            fe.publish.push(DP.into());
        }
        fe.ava.hud.device = Device::Mouse;
    }
    let h = &mut fe.ava.hud;
    if h.asking {
        h.mouse = None;
        return true;
    }
    let mut publish = false;
    let mut sound = None;
    let inside = |r: [f32; 4], [x, y]: [f32; 2]| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3];
    let on_panel = h.panel_rect().is_some_and(|r| inside(r, m.at));
    if m.left[0] {
        if let Some(row) = h.slider_at(m.at) {
            h.mouse = Some(Drag::Slider { row });
            publish |= h.slide(row, m.at[0]);
        } else if on_panel {
            h.mouse = None;
            return true;
        } else if let Some(k) = h.part_at(m.at) {
            publish |= h.take(k) || !h.editing;
            h.editing = true;
            h.mouse = Some(Drag::Move { from: m.at, start: h.placement(), moved: false });
            sound = Some(SOUND_STEP);
        } else if h.editing {
            h.editing = false;
            h.mouse = None;
            publish = true;
            sound = Some(SOUND_STEP);
        }
    } else if m.middle[0]
        && !on_panel
        && let Some(k) = h.part_at(m.at).or_else(|| h.edited())
    {
        publish |= h.take(k) || !h.editing;
        h.editing = true;
        h.mouse = Some(Drag::Fade { from: m.at[0], start: h.placement().opacity });
    }
    match h.mouse {
        Some(Drag::Move { from, start, moved }) if m.left[1] => {
            let step = h.step();
            let (dx, dy) = (m.at[0] - from[0], m.at[1] - from[1]);
            let moved = moved || dx.abs() >= 3.0 || dy.abs() >= 3.0;
            if moved {
                let snap = |v: f32| (v / step).round() * step;
                let before = h.placement();
                h.set(h.limit_offset(Placement { x: snap(start.x + dx), y: snap(start.y + dy), ..before }));
                publish |= h.placement() != before;
            }
            h.mouse = Some(Drag::Move { from, start, moved });
        }
        Some(Drag::Slider { row }) if m.left[1] => {
            if m.moved {
                publish |= h.slide(row, m.at[0]);
            }
        }
        Some(Drag::Fade { from, start }) if m.middle[1] => {
            let before = h.placement();
            let opacity = (f32::from(start) + (m.at[0] - from) / 2.0).round().clamp(0.0, 100.0) as u8;
            h.set(Placement { opacity, ..before });
            publish |= h.placement() != before;
        }
        Some(Drag::Move { moved: true, .. }) | Some(Drag::Fade { .. }) => {
            h.mouse = None;
            sound = Some(SOUND_STEP);
        }
        Some(_) => h.mouse = None,
        None => {}
    }
    if m.wheel != 0
        && !on_panel
        && let Some(k) = h.part_at(m.at).or_else(|| h.edited())
    {
        publish |= h.take(k) || !h.editing;
        h.editing = true;
        let mut changed = false;
        for _ in 0..m.wheel.unsigned_abs().min(64) {
            changed |= h.grow(m.wheel.signum() as f32);
        }
        publish |= changed;
        sound = Some(if changed { SOUND_STEP } else { SOUND_REFUSED });
    }
    if m.moved
        && h.mouse.is_none()
        && !h.editing
        && let Some(k) = h.part_at(m.at)
    {
        publish |= h.take(k);
    }
    if let Some(s) = sound {
        fe.play_sound(s);
    }
    if publish {
        fe.publish.push(DP.into());
    }
    false
}

impl HudEditor {
    fn edited(&self) -> Option<usize> {
        if self.editing { self.part(self.focus).map(|p| p.element) } else { None }
    }

    pub(super) fn panel_rect(&self) -> Option<[f32; 4]> {
        let (w, h) = super::focus::PANEL;
        (self.editing && !self.asking).then(|| [self.spot[0], self.spot[1], w, h])
    }

    pub(super) fn slider_at(&self, [x, y]: [f32; 2]) -> Option<usize> {
        use super::draw::{ROW_H, ROWS_Y, SLIDER};
        let [px, py, ..] = self.panel_rect()?;
        let (x0, x1) = (px + SLIDER[0] - 12.0, px + SLIDER[0] + SLIDER[1] + 12.0);
        (0..2).find(|&row| {
            let top = py + ROWS_Y + ROW_H * row as f32;
            x >= x0 && x <= x1 && y >= top && y < top + ROW_H
        })
    }

    pub(super) fn slide(&mut self, row: usize, x: f32) -> bool {
        use super::draw::SLIDER;
        let f = ((x - self.spot[0] - SLIDER[0]) / SLIDER[1]).clamp(0.0, 1.0);
        let p = self.placement();
        let q = if row == 0 {
            Placement { opacity: (f * 100.0).round() as u8, ..p }
        } else {
            Placement { size: SIZES.0 + (f * f32::from(SIZES.1 - SIZES.0)).round() as u16, ..p }
        };
        self.set(q);
        self.placement() != p
    }
}
