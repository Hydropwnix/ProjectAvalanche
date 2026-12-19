use eframe::egui::{self, Context, Id, LayerId, Rect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Mouse,
    Keys,
    Pad(PadStyle),
}

impl Device {
    pub fn shown_with(self, icons: ssx_assets::port_options::ButtonIcons) -> Device {
        match self {
            Device::Pad(_) if icons.is_playstation() => Device::Pad(PadStyle::PlayStation),
            device => device,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadStyle {
    Xbox,
    PlayStation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub fn of(key: egui::Key) -> Option<Dir> {
        match key {
            egui::Key::ArrowUp => Some(Dir::Up),
            egui::Key::ArrowDown => Some(Dir::Down),
            egui::Key::ArrowLeft => Some(Dir::Left),
            egui::Key::ArrowRight => Some(Dir::Right),
            _ => None,
        }
    }
}

// PORT(choice): the offset is the leading edges' (left for Up / Down, top for Left / Right), not the centres' as in the
// prototype: down from a full-width row the focus lands on the first of the buttons under it, the reading order
// (Xbox Accessibility Guideline 112: the focus order follows the visual flow); and only the nearest line counts (LINE):
// weighed against the line beyond, a button behind a disabled first one (9 points below, 121 across: 275) lost to the
// row 92 points below (92) and was never reached (Online, Profile & links' Delete… while Make active is off, round
// prof2); the console's menus are the game's.
const ACROSS: f32 = 2.2;
const SLACK: f32 = 2.0;
// PORT(choice): 19 points, from the keys' tuning on the old 38-point rows (round prof2), kept for the redesign's: its
// rows lie at least 42 points apart (Hosting's 289 / 331 at 1280 x 800, the settings' 60), while the controls of one
// row start at most 9 points apart (a 34-point stepper button beside its 17-point value; a 40-point button beside a
// 22-point switch); the console's menus are the game's.
const LINE: f32 = 19.0;

// PORT(choice): the controls in the focused one's beam (overlapping it across the direction) come first, and only
// when none lies past the edge in it do the others count, Android's FocusFinder rule (`beamBeats`): with the redesign's
// two columns (the settings' sections beside their rows, Hosting's two cards) the nearest line was often the other
// column's, and the rows under it were never reached (Display's Frame limit at 1037 -> 857 points across, Hosting's
// Copy, the footer's Discord / GitHub links: 3 of 29 and 1 of 17 controls unreached in the walk before). With none in
// the beam, Left / Right weigh only the controls shown (any of them inside its clip) when one of those lies past the
// edge: with the page at its top a link 860 points down, under the window's bottom, was the nearest column, and Right
// from the settings' search and sections scrolled the page to it (Gameplay's footnote link at 297,972 at 1280 x 800,
// not the first row's dropdown at 857,233; Display's and Graphics' likewise; round launcher3); a row's own controls
// (the beam) count shown or not, and Up / Down keep the rows past the clip, which the page scrolls to. Up / Down from a
// part of a row of parts (a `.seg`'s, [`row`]) take the whole row's beam, where they land the part's own lining up:
// since the chosen part takes the keys (round launcher3), Down from Button icons' Xbox 360 part (891..972 across) found
// nothing in its own beam and went to the sections' Storage & backups, 21 points down, not to Camera order (1037..1077,
// 77 down). The console's menus are the game's.
pub fn next(from: Control, dir: Dir, candidates: impl IntoIterator<Item = Control>) -> Option<Id> {
    let (row, from) = (from.row, from.rect);
    let past: Vec<(Id, f32, f32, bool, bool)> = candidates
        .into_iter()
        .filter(|c| match dir {
            Dir::Down => c.rect.top() >= from.bottom() - SLACK,
            Dir::Up => c.rect.bottom() <= from.top() + SLACK,
            Dir::Right => c.rect.left() >= from.right() - SLACK,
            Dir::Left => c.rect.right() <= from.left() + SLACK,
        })
        .map(|Control { id, rect: r, shown, .. }| {
            let (gap, across) = match dir {
                Dir::Down => (r.top() - from.bottom(), (r.left() - from.left()).abs()),
                Dir::Up => (from.top() - r.bottom(), (r.left() - from.left()).abs()),
                Dir::Right => (r.left() - from.right(), (r.top() - from.top()).abs()),
                Dir::Left => (from.left() - r.right(), (r.top() - from.top()).abs()),
            };
            let beam = match dir {
                Dir::Down | Dir::Up => r.left() < row.right() && row.left() < r.right(),
                Dir::Right | Dir::Left => r.top() < from.bottom() && from.top() < r.bottom(),
            };
            (id, gap, across, beam, shown)
        })
        .collect();
    let beam = past.iter().any(|&(.., beam, _)| beam);
    let shown = !beam && matches!(dir, Dir::Left | Dir::Right) && past.iter().any(|&(.., shown)| shown);
    let past: Vec<(Id, f32, f32)> = past
        .into_iter()
        .filter(|&(.., b, s)| (b || !beam) && (s || !shown))
        .map(|(id, gap, across, ..)| (id, gap, across))
        .collect();
    let nearest = past.iter().map(|&(_, gap, _)| gap).reduce(f32::min)?;
    let mut best = None::<(f32, Id)>;
    for &(id, gap, across) in past.iter().filter(|&&(_, gap, _)| gap <= nearest + LINE) {
        let score = gap + ACROSS * across;
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

pub fn first(candidates: impl IntoIterator<Item = Control>, area: Rect) -> Option<Id> {
    candidates
        .into_iter()
        .filter(|c| area.intersects(c.rect))
        .min_by(|a, b| a.rect.top().total_cmp(&b.rect.top()).then(a.rect.left().total_cmp(&b.rect.left())))
        .map(|c| c.id)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub id: Id,
    pub rect: Rect,
    pub row: Rect,
    pub shown: bool,
}

impl Control {
    pub fn at(ctx: &Context, id: Id, rect: Rect) -> Control {
        Control { id, rect, row: row_of(ctx, id).unwrap_or(rect), shown: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Last,
    This,
}

pub fn controls(ctx: &Context, pass: Pass, layer: LayerId, area: Rect) -> Vec<Control> {
    let through = entered_through(ctx);
    let rows = ctx.data(|d| d.get_temp::<Registry>(registry_key()).map(|r| r.rows).unwrap_or_default());
    ctx.viewport(|v| {
        let widgets = match pass {
            Pass::Last => &v.prev_pass.widgets,
            Pass::This => &v.this_pass.widgets,
        };
        widgets
            .get_layer(layer)
            .filter(|w| w.enabled && w.sense.is_focusable() && area.intersects(w.rect) && !through.contains(&w.id))
            .map(|w| Control {
                id: w.id,
                rect: w.rect,
                row: rows.iter().find(|(id, _)| *id == w.id).map_or(w.rect, |&(_, row)| row),
                shown: w.interact_rect.is_positive(),
            })
            .collect()
    })
}

pub fn placed(ctx: &Context, id: Id) -> Option<(LayerId, Rect)> {
    ctx.viewport(|v| v.prev_pass.widgets.get(id).map(|w| (w.layer_id, w.rect)))
}

#[derive(Clone, Default)]
struct Registry {
    single_line: Vec<Id>,
    caret: Vec<(Id, bool, bool)>,
    radii: Vec<(Id, f32)>,
    through: Vec<Id>,
    rows: Vec<(Id, Rect)>,
}

fn registry_key() -> Id {
    Id::new("nav-registry")
}

pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(registry_key(), Registry::default()));
}

pub fn through(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Registry>(registry_key()).through.push(id));
}

fn entered_through(ctx: &Context) -> Vec<Id> {
    ctx.data(|d| d.get_temp::<Registry>(registry_key()).map(|r| r.through.clone()).unwrap_or_default())
}

pub fn row(ctx: &Context, id: Id, row: Rect) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Registry>(registry_key()).rows.push((id, row)));
}

fn row_of(ctx: &Context, id: Id) -> Option<Rect> {
    ctx.data(|d| {
        d.get_temp::<Registry>(registry_key()).and_then(|r| r.rows.iter().find(|(i, _)| *i == id).map(|r| r.1))
    })
}

pub fn single_line(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Registry>(registry_key()).single_line.push(id));
}

pub fn is_single_line(ctx: &Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<Registry>(registry_key()).is_some_and(|r| r.single_line.contains(&id)))
}

pub fn field_caret(ctx: &Context, id: Id, at_start: bool, at_end: bool) {
    ctx.data_mut(|d| {
        let r = d.get_temp_mut_or_default::<Registry>(registry_key());
        r.caret.retain(|(c, _, _)| *c != id);
        r.caret.push((id, at_start, at_end));
    });
}

pub fn caret_edges(ctx: &Context, id: Id) -> (bool, bool) {
    ctx.data(|d| {
        d.get_temp::<Registry>(registry_key())
            .and_then(|r| r.caret.iter().find(|(c, _, _)| *c == id).map(|(_, s, e)| (*s, *e)))
            .unwrap_or((false, false))
    })
}

fn parked_key() -> Id {
    Id::new("nav-parked")
}

pub fn parked(ctx: &Context) -> Option<Id> {
    ctx.data(|d| d.get_temp::<Id>(parked_key()))
}

pub fn unpark(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Id>(parked_key()));
}

pub fn drawn(ctx: &Context, id: Id) -> Option<Rect> {
    ctx.viewport(|v| v.this_pass.widgets.get(id).map(|w| w.rect))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    As,
    Parked(Id),
    Back(Id),
    Gone,
}

// PORT(choice): a control drawn off keeps the keys' place until it is on again (then egui's `request_focus` gives it
// the focus back), the way a browser keeps the sequential focus navigation starting point of a focused element that
// was disabled (HTML, "focus navigation starting point"); egui 0.36 has no such place. The console had no launcher.
pub fn keep(ctx: &Context, before: Option<Id>) -> Kept {
    if ctx.memory(|m| m.focused()).is_some() {
        unpark(ctx);
        return Kept::As;
    }
    let takes_focus =
        |id: Id| ctx.viewport(|v| v.this_pass.widgets.get(id).map(|w| w.enabled && w.sense.is_focusable()));
    match parked(ctx) {
        Some(id) => match takes_focus(id) {
            Some(true) => {
                unpark(ctx);
                ctx.memory_mut(|m| m.request_focus(id));
                ctx.request_repaint();
                Kept::Back(id)
            }
            Some(false) => Kept::Parked(id),
            None => {
                unpark(ctx);
                Kept::Gone
            }
        },
        None => match before.filter(|&id| takes_focus(id) == Some(false)) {
            Some(id) => {
                ctx.data_mut(|d| d.insert_temp(parked_key(), id));
                ctx.request_repaint();
                Kept::Parked(id)
            }
            None => Kept::As,
        },
    }
}

pub fn radius(ctx: &Context, id: Id, radius: f32) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Registry>(registry_key()).radii.push((id, radius)));
}

// PORT(choice): the focus ring of the approved design and its mockup (`.pad .focus { outline: 2px solid
// var(--cyan); outline-offset: 2px }`): 2 px of --cyan 2 px outside the control that has the keys, its corners the
// control's own plus the offset (Chrome rounds an outline so), drawn while the keys or a pad were used last, never for
// the mouse; a control whose radius is not registered has a button's (6, `--r-sm`). The console had no launcher.
pub const RING_RADIUS: f32 = super::style::R_SM;
const RING_WIDTH: f32 = 2.0;
const RING_OFFSET: f32 = 2.0;

pub fn ring_around(painter: &egui::Painter, rect: Rect, radius: f32) {
    let middle = RING_OFFSET + RING_WIDTH / 2.0;
    let stroke = egui::Stroke::new(RING_WIDTH, super::style::CYAN);
    painter.rect_stroke(rect.expand(middle), radius + middle, stroke, egui::StrokeKind::Middle);
}

pub fn ring(ctx: &Context) {
    let Some(id) = ctx.memory(|m| m.focused()).filter(|id| !entered_through(ctx).contains(id)) else { return };
    let Some((rect, shown, layer)) =
        ctx.viewport(|v| v.this_pass.widgets.get(id).map(|w| (w.rect, w.interact_rect, w.layer_id)))
    else {
        return;
    };
    if !shown.is_positive() {
        return;
    }
    let radius = ctx.data(|d| {
        d.get_temp::<Registry>(registry_key())
            .and_then(|r| r.radii.iter().rev().find(|(c, _)| *c == id).map(|(_, r)| *r))
            .unwrap_or(RING_RADIUS)
    });
    let reach = RING_OFFSET + RING_WIDTH;
    let side = |cut: bool, at: f32, out: f32| if cut { at } else { at + out };
    let clip = Rect::from_min_max(
        egui::pos2(
            side(shown.left() > rect.left(), shown.left(), -reach),
            side(shown.top() > rect.top(), shown.top(), -reach),
        ),
        egui::pos2(
            side(shown.right() < rect.right(), shown.right(), reach),
            side(shown.bottom() < rect.bottom(), shown.bottom(), reach),
        ),
    );
    let painter = ctx.layer_painter(LayerId::new(layer.order, layer.id.with("focus ring"))).with_clip_rect(clip);
    ring_around(&painter, rect, radius);
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Id, Rect, pos2};

    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
    }

    fn section() -> Vec<(Id, Rect)> {
        let mut all: Vec<(Id, Rect)> = (0..4)
            .map(|i| (Id::new(("row", i)), rect(360.0, 248.0 + 40.0 * i as f32, 896.0, 286.0 + 40.0 * i as f32)))
            .collect();
        for (i, x) in [360.0, 480.0, 620.0].into_iter().enumerate() {
            all.push((Id::new(("button", i)), rect(x, 420.0, x + 110.0, 452.0)));
        }
        all
    }

    const WINDOW: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1280.0, 800.0) };

    fn from(all: &[(Id, Rect)], id: Id, dir: Dir) -> Option<Id> {
        let control = |&(id, rect): &(Id, Rect)| Control { id, rect, row: rect, shown: WINDOW.intersects(rect) };
        let at = all.iter().find(|(i, _)| *i == id).map(control).unwrap();
        next(at, dir, all.iter().filter(|(i, _)| *i != id).map(control))
    }

    #[test]
    fn rows_move_one_by_one_and_buttons_side_by_side() {
        let all = section();
        let (row, button) = (|i: usize| Id::new(("row", i)), |i: usize| Id::new(("button", i)));
        assert_eq!(from(&all, row(0), Dir::Down), Some(row(1)));
        assert_eq!(from(&all, row(2), Dir::Up), Some(row(1)));
        assert_eq!(from(&all, row(0), Dir::Up), None, "the top row: nothing above");
        assert_eq!(from(&all, row(3), Dir::Down), Some(button(0)));
        assert_eq!(from(&all, button(0), Dir::Right), Some(button(1)));
        assert_eq!(from(&all, button(2), Dir::Left), Some(button(1)));
        assert_eq!(from(&all, button(1), Dir::Up), Some(row(3)));
        assert_eq!(from(&all, row(1), Dir::Left), None);
        assert_eq!(from(&all, button(0), Dir::Left), None);
    }

    #[test]
    fn a_line_whose_first_button_is_off_is_not_skipped() {
        let item =
            |i: usize| (Id::new(("profile", i)), rect(360.0, 317.0 + 46.0 * i as f32, 886.0, 361.0 + 46.0 * i as f32));
        let delete = (Id::new("delete"), rect(481.0, 416.0, 567.0, 448.0));
        let name = (Id::new("name"), rect(360.0, 499.0, 886.0, 537.0));
        let all = vec![item(0), item(1), delete, name];
        assert_eq!(from(&all, item(1).0, Dir::Down), Some(delete.0), "the line under the list, though 121 across");
        assert_eq!(from(&all, name.0, Dir::Up), Some(delete.0));
        assert_eq!(from(&all, delete.0, Dir::Up), Some(item(1).0));
        assert_eq!(from(&all, delete.0, Dir::Down), Some(name.0));
        assert_eq!(from(&all, item(0).0, Dir::Down), Some(item(1).0));
    }

    #[test]
    fn the_beam_keeps_the_keys_in_their_column() {
        let section =
            |i: usize| (Id::new(("section", i)), rect(57.0, 617.0 + 34.0 * i as f32, 255.0, 651.0 + 34.0 * i as f32));
        let vsync = (Id::new("vsync"), rect(1037.0, 663.0, 1077.0, 685.0));
        let limit = (Id::new("limit"), rect(857.0, 716.0, 1077.0, 752.0));
        let range = (Id::new("range"), rect(857.0, 786.0, 1077.0, 822.0));
        let profile = (Id::new("profile"), rect(1114.0, 43.0, 1239.0, 79.0));
        let discord = (Id::new("discord"), rect(1195.0, 778.0, 1210.0, 792.0));
        let all = vec![section(0), section(1), section(2), section(3), vsync, limit, range, profile, discord];
        assert_eq!(from(&all, vsync.0, Dir::Down), Some(limit.0), "not the section 2 points under the switch");
        assert_eq!(from(&all, limit.0, Dir::Up), Some(vsync.0));
        assert_eq!(from(&all, section(1).0, Dir::Down), Some(section(2).0));
        assert_eq!(from(&all, range.0, Dir::Right), Some(discord.0), "not the profile, nearer across but 700 up");
        assert_eq!(from(&all, limit.0, Dir::Left), Some(section(3).0));
        assert_eq!(from(&all, profile.0, Dir::Down), Some(discord.0));
        assert_eq!(from(&all, section(3).0, Dir::Down), Some(range.0));
        let search = (Id::new("search"), rect(57.0, 113.0, 255.0, 149.0));
        let language = (Id::new("language"), rect(857.0, 233.0, 1077.0, 269.0));
        let link = (Id::new("link"), rect(297.0, 972.0, 489.0, 989.0));
        let page = vec![search, language, link];
        assert_eq!(from(&page, search.0, Dir::Right), Some(language.0), "not the link under the window");
        assert_eq!(from(&page, language.0, Dir::Down), Some(link.0), "the row under the window, scrolled to");
        assert_eq!(from(&[search, link], search.0, Dir::Right), Some(link.0), "none shown: the hidden one");
        let pager =
            |i: usize| (Id::new(("pager", i)), rect(402.0 + 50.0 * i as f32, 878.0, 442.0 + 50.0 * i as f32, 918.0));
        let row = vec![pager(0), pager(1), language];
        assert_eq!(from(&row, pager(0).0, Dir::Right), Some(pager(1).0), "the row's own, shown or not");
    }

    #[test]
    fn the_play_page_moves_between_the_hero_and_the_tiles() {
        let hero = (Id::new("hero"), rect(336.0, 168.0, 1232.0, 456.0));
        let tiles: Vec<_> = (0..3)
            .map(|i| (Id::new(("tile", i)), rect(336.0 + 304.0 * i as f32, 472.0, 624.0 + 304.0 * i as f32, 656.0)))
            .collect();
        let all: Vec<_> = std::iter::once(hero).chain(tiles.iter().copied()).collect();
        assert_eq!(from(&all, hero.0, Dir::Down), Some(tiles[0].0), "under the hero's left edge");
        assert_eq!(from(&all, tiles[0].0, Dir::Right), Some(tiles[1].0));
        assert_eq!(from(&all, tiles[2].0, Dir::Up), Some(hero.0));
        assert_eq!(from(&all, tiles[0].0, Dir::Left), None);
        let area = rect(336.0, 168.0, 1232.0, 656.0);
        let shown = |c: &[(Id, Rect)]| {
            c.iter().map(|&(id, rect)| Control { id, rect, row: rect, shown: true }).collect::<Vec<_>>()
        };
        assert_eq!(first(shown(&all), area), Some(hero.0));
        assert_eq!(first(shown(&tiles), area), Some(tiles[0].0));
        assert_eq!(first(shown(&tiles), rect(0.0, 0.0, 10.0, 10.0)), None);
    }

    #[test]
    fn egui_moves_a_focus_asked_for_in_the_pass_by_its_arrow_unless_called_off() {
        use eframe::egui::{Event, FocusDirection, Key, Modifiers, RawInput, vec2};
        for (called_off, landed) in [(false, 1), (true, 0)] {
            let ctx = eframe::egui::Context::default();
            let right = Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let screen = rect(0.0, 0.0, 400.0, 200.0);
            let mut ids = Vec::new();
            let input = RawInput { events: vec![right], screen_rect: Some(screen), ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| {
                    ids = (0..2)
                        .map(|i| ui.add_sized(vec2(80.0, 30.0), eframe::egui::Button::new(format!("{i}"))).id)
                        .collect()
                });
                ui.memory_mut(|m| {
                    m.request_focus(ids[0]);
                    if called_off {
                        m.move_focus(FocusDirection::None);
                    }
                });
            });
            output.drop_without_applying_deltas();
            assert_eq!(ctx.memory(|m| m.focused()), Some(ids[landed]), "called off: {called_off}");
        }
    }

    #[test]
    fn a_field_entered_through_its_box_is_no_stop_of_its_own() {
        use eframe::egui::{RawInput, Sense, TextEdit};
        for entered in [false, true] {
            let ctx = Context::default();
            begin_frame(&ctx);
            let screen = rect(0.0, 0.0, 400.0, 200.0);
            let (mut outer, mut inner, mut layer) = (Id::NULL, Id::NULL, LayerId::background());
            let input = RawInput { screen_rect: Some(screen), ..Default::default() };
            let output = ctx.run_ui(input, |ui| {
                outer = ui.interact(rect(10.0, 10.0, 210.0, 46.0), Id::new("box"), Sense::click()).id;
                let mut text = String::new();
                let field = Id::new("field");
                if entered {
                    through(ui.ctx(), field);
                }
                inner = ui.put(rect(40.0, 18.0, 140.0, 36.0), TextEdit::singleline(&mut text).id(field)).id;
                layer = ui.layer_id();
            });
            output.drop_without_applying_deltas();
            let ids: Vec<Id> = controls(&ctx, Pass::Last, layer, screen).into_iter().map(|c| c.id).collect();
            let wanted = if entered { vec![outer] } else { vec![outer, inner] };
            assert_eq!(ids, wanted, "entered through the box: {entered}");
        }
    }

    #[test]
    fn a_control_clipped_away_is_not_shown() {
        use eframe::egui::{RawInput, Sense};
        let ctx = Context::default();
        begin_frame(&ctx);
        let screen = rect(0.0, 0.0, 400.0, 300.0);
        let mut layer = LayerId::background();
        let output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            layer = ui.layer_id();
            ui.set_clip_rect(rect(0.0, 0.0, 400.0, 100.0));
            ui.interact(rect(10.0, 10.0, 110.0, 40.0), Id::new("inside"), Sense::click());
            ui.interact(rect(10.0, 90.0, 110.0, 120.0), Id::new("partly"), Sense::click());
            ui.interact(rect(10.0, 150.0, 110.0, 180.0), Id::new("clipped"), Sense::click());
        });
        output.drop_without_applying_deltas();
        let seen: Vec<(Id, bool)> = controls(&ctx, Pass::Last, layer, screen).iter().map(|c| (c.id, c.shown)).collect();
        assert_eq!(seen, vec![(Id::new("inside"), true), (Id::new("partly"), true), (Id::new("clipped"), false)]);
    }

    fn pass(
        ctx: &Context,
        before: &mut Option<Id>,
        shown: Option<bool>,
        egui_off: bool,
        key: Option<egui::Key>,
    ) -> (Kept, Option<Id>) {
        use eframe::egui::{Button, Event, Modifiers, RawInput, Sense, vec2};
        let events = key
            .map(|key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE })
            .into_iter()
            .collect();
        let input = RawInput { events, screen_rect: Some(rect(0.0, 0.0, 400.0, 200.0)), ..Default::default() };
        let (mut kept, mut id) = (Kept::As, None);
        let output = ctx.run_ui(input, |ui| {
            id = shown.map(|on| match egui_off {
                true => ui.add_enabled(on, Button::new("Install")).id,
                false => {
                    ui.allocate_exact_size(vec2(80.0, 30.0), if on { Sense::click() } else { Sense::hover() }).1.id
                }
            });
            kept = keep(ui.ctx(), *before);
            *before = ui.ctx().memory(|m| m.focused());
        });
        output.drop_without_applying_deltas();
        (kept, id)
    }

    #[test]
    fn a_control_off_under_the_focus_keeps_the_keys_and_gets_the_focus_back() {
        for egui_off in [false, true] {
            let ctx = Context::default();
            let mut before = None;
            let (_, id) = pass(&ctx, &mut before, Some(true), egui_off, None);
            let id = id.unwrap();
            ctx.memory_mut(|m| m.request_focus(id));
            assert_eq!(pass(&ctx, &mut before, Some(true), egui_off, None).0, Kept::As);
            assert_eq!(before, Some(id), "premise: the button has the focus");
            assert_eq!(pass(&ctx, &mut before, Some(false), egui_off, None).0, Kept::Parked(id), "{egui_off}");
            assert_eq!((ctx.memory(|m| m.focused()), parked(&ctx)), (None, Some(id)));
            assert_eq!(pass(&ctx, &mut before, Some(false), egui_off, None).0, Kept::Parked(id));
            assert_eq!(pass(&ctx, &mut before, Some(true), egui_off, None).0, Kept::Back(id));
            assert_eq!(pass(&ctx, &mut before, Some(true), egui_off, None).0, Kept::As);
            assert_eq!((ctx.memory(|m| m.focused()), parked(&ctx)), (Some(id), None), "{egui_off}");
            assert_eq!(pass(&ctx, &mut before, Some(true), egui_off, Some(egui::Key::Escape)).0, Kept::As);
            assert_eq!(pass(&ctx, &mut before, Some(true), egui_off, None).0, Kept::As);
            assert_eq!((ctx.memory(|m| m.focused()), parked(&ctx)), (None, None), "{egui_off}");
            ctx.memory_mut(|m| m.request_focus(id));
            pass(&ctx, &mut before, Some(true), egui_off, None);
            assert_eq!(pass(&ctx, &mut before, Some(false), egui_off, None).0, Kept::Parked(id));
            assert_eq!(pass(&ctx, &mut before, None, egui_off, None).0, Kept::Gone);
            assert_eq!(parked(&ctx), None);
        }
    }
}
