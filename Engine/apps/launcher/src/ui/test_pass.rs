use eframe::egui::{Context, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Ui, pos2};

use super::nav::{self, Dir, Pass};
use super::theme;

pub const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1280.0, 800.0) };

pub fn ctx() -> Context {
    let ctx = Context::default();
    theme::install(&ctx);
    ctx.run_ui(RawInput::default(), |_| {}).drop_without_applying_deltas();
    ctx
}

pub fn frame<T>(ctx: &Context, events: Vec<Event>, mut draw: impl FnMut(&mut Ui) -> T) -> Vec<T> {
    let mut out = Vec::new();
    let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
    ctx.run_ui(input, |ui| out.push(draw(ui))).drop_without_applying_deltas();
    out
}

pub fn painted(ctx: &Context, events: Vec<Event>, mut draw: impl FnMut(&mut Ui)) -> String {
    let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
    let output = ctx.run_ui(input, |ui| draw(ui));
    let shapes = format!("{:?}", output.shapes);
    output.drop_without_applying_deltas();
    shapes
}

#[derive(Clone, Debug)]
pub struct Painted {
    pub text: String,
    pub rect: Rect,
    pub clip: Rect,
}

pub fn texts(ctx: &Context, events: Vec<Event>, mut draw: impl FnMut(&mut Ui)) -> Vec<Painted> {
    fn walk(shape: &Shape, clip: Rect, out: &mut Vec<Painted>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, clip, out)),
            Shape::Text(t) => {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                out.push(Painted { text: t.galley.text().to_owned(), rect, clip });
            }
            _ => {}
        }
    }
    let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
    let output = ctx.run_ui(input, |ui| draw(ui));
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, clipped.clip_rect, &mut out);
    }
    output.drop_without_applying_deltas();
    out
}

pub fn point(at: Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(at)]
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

pub fn press(at: Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(at), button(at, true)]
}

pub fn release(at: Pos2) -> Vec<Event> {
    vec![button(at, false)]
}

pub fn key(key: Key) -> Vec<Event> {
    let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    vec![event(true), event(false)]
}

pub fn rect(ctx: &Context, id: Id) -> Option<Rect> {
    nav::placed(ctx, id).map(|(_, rect)| rect)
}

pub fn arrow(ctx: &Context, dir: Dir) {
    let Some(id) = ctx.memory(|m| m.focused()) else { return };
    let Some((layer, from)) = nav::placed(ctx, id) else { return };
    let candidates = nav::controls(ctx, Pass::Last, layer, Rect::EVERYTHING).into_iter().filter(|c| c.id != id);
    if let Some(to) = nav::next(nav::Control::at(ctx, id, from), dir, candidates) {
        ctx.memory_mut(|m| m.request_focus(to));
    }
}

pub fn focused(ctx: &Context) -> Option<Id> {
    ctx.memory(|m| m.focused())
}

pub fn long_log() -> String {
    let path = "/home/player/.local/share/project-avalanche/Mods/a-very-long-package-name-that-goes-on-and-on/\
                textures/terrain/alps0101/snow_detail_normal_map_0003.xpr";
    let words = "error: the game closed with exit code 101 after the drop had loaded; the device was lost while it \
                 drew the terrain of the third patch and nothing more came";
    let url = "https://example.org/releases/download/v0.5.0/project-avalanche-linux-x64.tar.zst?from=launcher&try=2";
    format!("a short line\n{path}\n{words}\n{url}\n    indented: {words}")
}
