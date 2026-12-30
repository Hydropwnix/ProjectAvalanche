use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::clip::Clip;
use crate::game::hud::HudProvider;

const CONTAINER: &str = "db_hud_timer_container";
const TITLE: &str = "db_hud_timer_title";
const CLIP: &str = "mcAvaRiders";

// PORT(choice): the title's second row, ending with it, left of the boxes of the time left, in the title's own look (a
// copy of its clip). Under the boxes stands the event's picture from the gear screen on (UI 0xEF, set by 0x825FDA60),
// 97 by 64 pixels, empty or not: beside the boxes the line has one place on every screen, with that picture and without
// it. The console's timer has no such line: its data definition names a number of users beside it
// (`hud_timer_numusers_label` and `_value`), its movie has no field for one and its program no code.
const UNDER: f64 = 28.0;
const WIDTH: f64 = 320.0;

#[derive(Default)]
pub struct Line {
    clip: Option<(Clip, Clip)>,
    text: String,
}

impl Line {
    pub fn draw(&mut self, cx: &mut Ctx, hud: &mut HudProvider, text: Option<&str>) {
        self.clip = self.clip.take().filter(|(_, field)| cx.instance_at_path(&field.path).is_some());
        let Some(text) = text else {
            if let Some((clip, _)) = self.clip.as_mut() {
                clip.set_visible(cx, false);
            }
            return;
        };
        if self.clip.is_none() {
            *self = Self { clip: made(cx, hud), ..Self::default() };
        }
        let Some((clip, field)) = self.clip.as_mut() else { return };
        if self.text != text {
            field.set_text(cx, text);
            self.text = text.to_string();
        }
        clip.set_visible(cx, true);
    }
}

fn part(cx: &mut Ctx, hud: &mut HudProvider, binding: &str) -> Option<Clip> {
    let id = hud.bound_instance(cx, binding)?;
    let path = cx.player.path(id);
    Clip::resolve(cx, &path)
}

fn made(cx: &mut Ctx, hud: &mut HudProvider) -> Option<(Clip, Clip)> {
    let mut container = part(cx, hud, CONTAINER)?;
    let field = part(cx, hud, TITLE)?;
    let (title, name) = field.path.rsplit_once('.')?;
    let (above, _) = title.rsplit_once('.')?;
    if above != container.path {
        return None;
    }
    let mut title = Clip::resolve(cx, title)?;
    let depth = container.invoke(cx, "getNextHighestDepth", &[]);
    title.invoke(cx, "duplicateMovieClip", &[Value::str(CLIP), depth]);
    let mut clip = Clip::resolve(cx, &format!("{}.{CLIP}", container.path))?;
    let mut field = Clip::resolve(cx, &format!("{}.{name}", clip.path))?;
    let end = title.get_number(cx, "_x") + field.get_number(cx, "_width");
    let top = title.get_number(cx, "_y") + UNDER;
    field.set(cx, "_width", Value::Number(WIDTH));
    clip.set_position(cx, end - WIDTH, top);
    Some((clip, field))
}

#[cfg(test)]
mod tests;
