use eframe::egui::{self, Id, Painter, Pos2, Rect, Ui, pos2};

use super::settings::scroll;

// PORT(choice): a body scrolls as the approved mockup's `.inner` and `.side` do (the Settings scroller: no fade at the
// edges, the bar 10 wide), its height measured as it is drawn and the pass laid out again at once when it changed; the
// keyboard's focus kept in view. The console had no launcher.
pub fn flow(ui: &mut Ui, salt: &str, rect: Rect, add: impl FnOnce(&mut Ui, Pos2, f32) -> f32) {
    let ctx = ui.ctx().clone();
    let key = Id::new((salt, "measured height"));
    let known = ctx.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
    let width = scroll::content_width(rect.width(), rect.height(), known);
    let mut used = known;
    let follow = scroll::Follow { jump: None, stick: false, instant: true };
    scroll::show(ui, salt, rect, known, follow, |ui, origin| {
        let since = widgets_so_far(ui);
        used = add(ui, origin, width);
        keep_focus_in_view(ui, since);
    });
    if (used - known).abs() > 0.5 {
        ctx.data_mut(|d| d.insert_temp(key, used));
        ctx.request_discard("a scrolled body changed its height");
    }
}

const SOFT_EDGE: f32 = 28.0;

pub(super) fn soft_edges(painter: &Painter, view: Rect, above: bool, below: bool, fill: egui::Color32) {
    let edges = [(above, view.top(), view.top() + SOFT_EDGE), (below, view.bottom(), view.bottom() - SOFT_EDGE)];
    for (cut, at, inner) in edges {
        if !cut || view.height() <= 2.0 * SOFT_EDGE {
            continue;
        }
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(pos2(view.left(), at), fill);
        mesh.colored_vertex(pos2(view.right(), at), fill);
        mesh.colored_vertex(pos2(view.left(), inner), egui::Color32::TRANSPARENT);
        mesh.colored_vertex(pos2(view.right(), inner), egui::Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 3, 2);
        painter.add(mesh);
    }
}

pub fn widgets_so_far(ui: &Ui) -> usize {
    let layer = ui.layer_id();
    ui.ctx().viewport(|v| v.this_pass.widgets.get_layer(layer).count())
}

pub fn focus_in_view(ui: &Ui, since: usize) -> bool {
    let ctx = ui.ctx();
    let focused = ctx.memory(|m| m.focused());
    let seen = ui.id().with("focus in view");
    if ctx.data_mut(|d| d.get_temp::<Option<Id>>(seen).flatten()) == focused {
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(seen, focused));
    let layer = ui.layer_id();
    let widget = focused.and_then(|id| {
        ctx.viewport(|v| v.this_pass.widgets.get_layer(layer).skip(since).find(|w| w.id == id).copied())
    });
    let Some(widget) = widget else {
        return false;
    };
    let view = ui.clip_rect();
    let out = widget.rect.top() < view.top() || widget.rect.bottom() > view.bottom();
    if out {
        ui.scroll_to_rect_animation(widget.rect, None, egui::style::ScrollAnimation::none());
    }
    out
}

// PORT(choice): every scrolled body with controls follows the keys' focus (Settings' sections and rows, Content,
// Hosting, the update drawer, the mod browser's bodies), as round launcher1 had it on every page; the redesign's
// Settings, Content, Hosting and drawer bodies (round launcher2) had lost it: Down onto a row under the window's edge
// left the focus out of sight (Gameplay's toggles at 793..935 at 1280 x 800, round launcher3). The console had no
// launcher.
pub fn keep_focus_in_view(ui: &Ui, since: usize) {
    if focus_in_view(ui, since) {
        ui.ctx().request_discard("the keyboard's focus moved out of view");
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Context, Event, Id, Key, Modifiers, RawInput, Rect, Response, Ui, pos2, vec2};

    use super::flow;

    const ROWS: usize = 40;
    const BODY: Rect = Rect { min: pos2(100.0, 100.0), max: pos2(500.0, 400.0) };
    const NONE: Modifiers = Modifiers::NONE;

    struct Pass {
        controls: Vec<Response>,
        view: Rect,
        gained: Vec<bool>,
        elsewhere: Option<Response>,
        focused: Option<Id>,
    }

    impl Pass {
        fn new() -> Self {
            Self { controls: Vec::new(), view: Rect::NOTHING, gained: Vec::new(), elsewhere: None, focused: None }
        }

        fn focused_control(&self) -> Option<usize> {
            self.controls.iter().position(|r| Some(r.id) == self.focused)
        }

        fn in_view(&self, i: usize) -> bool {
            let r = self.controls[i].rect;
            self.view.top() <= r.top() && r.bottom() <= self.view.bottom()
        }

        fn offset(&self) -> f32 {
            self.view.top() - self.controls[0].rect.top()
        }
    }

    fn capture(ui: &Ui, controls: Vec<Response>, pass: &mut Pass) {
        pass.view = ui.clip_rect();
        pass.gained = controls.iter().map(Response::gained_focus).collect();
        pass.controls = controls;
    }

    struct Window {
        ctx: Context,
        time: f64,
    }

    impl Window {
        fn new() -> Self {
            Self { ctx: Context::default(), time: 0.0 }
        }

        fn frame(&mut self, events: Vec<Event>, mut content: impl FnMut(&mut Ui, &mut Pass)) -> Vec<Pass> {
            self.time += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let mut passes = Vec::new();
            let output = self.ctx.run_ui(input, |ui| {
                let mut pass = Pass::new();
                flow(ui, "test", BODY, |ui, origin, _| {
                    content(ui, &mut pass);
                    pass.controls.last().map_or(0.0, |r| r.rect.bottom() - origin.y)
                });
                pass.focused = ui.ctx().memory(|m| m.focused());
                passes.push(pass);
            });
            output.drop_without_applying_deltas();
            passes
        }

        fn key(&mut self, key: Key, modifiers: Modifiers, content: impl FnMut(&mut Ui, &mut Pass)) -> Vec<Pass> {
            let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame(vec![event(true), event(false)], content)
        }
    }

    fn rows(ui: &mut Ui, pass: &mut Pass) {
        let controls = (0..ROWS).map(|i| ui.button(format!("row {i}"))).collect();
        capture(ui, controls, pass);
    }

    fn shown(passes: &[Pass]) -> &Pass {
        passes.last().expect("a pass ran")
    }

    fn assert_focus_shown(passes: &[Pass]) {
        let pass = shown(passes);
        if let Some(i) = pass.focused_control() {
            assert!(pass.in_view(i), "control {i} focused out of view: {:?} in {:?}", pass.controls[i].rect, pass.view);
        }
    }

    #[test]
    fn a_control_drawn_after_the_body_is_not_scrolled_to() {
        let ctx = Context::default();
        let link = Id::new("link under the body");
        let mut tops = Vec::new();
        for frame in 0..4 {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
            let input =
                RawInput { screen_rect: Some(screen), time: Some(f64::from(frame) / 60.0), ..RawInput::default() };
            let mut top = 0.0;
            let output = ctx.run_ui(input, |ui| {
                flow(ui, "test", BODY, |ui, origin, _| {
                    let rows: Vec<Response> = (0..ROWS).map(|i| ui.button(format!("row {i}"))).collect();
                    top = rows[0].rect.top();
                    rows.last().map_or(0.0, |r| r.rect.bottom() - origin.y)
                });
                let under = Rect::from_min_size(pos2(150.0, BODY.bottom() + 50.0), vec2(80.0, 20.0));
                ui.interact(under, link, egui::Sense::click());
                if frame == 1 {
                    ui.ctx().memory_mut(|m| m.request_focus(link));
                }
            });
            output.drop_without_applying_deltas();
            tops.push(top);
        }
        assert_eq!(ctx.memory(|m| m.focused()), Some(link));
        assert!(tops.windows(2).all(|w| w[0] == w[1]), "the body scrolled: {tops:?}");
    }

    #[test]
    fn tab_shows_each_control_of_a_long_body_in_the_frame_it_moves() {
        let mut w = Window::new();
        let first = w.frame(Vec::new(), rows);
        assert!(!shown(&first).in_view(ROWS - 1), "the body is longer than its view");
        for row in 0..ROWS {
            let passes = w.key(Key::Tab, NONE, rows);
            assert_eq!(shown(&passes).focused_control(), Some(row));
            assert_focus_shown(&passes);
            if shown(&first).in_view(row) {
                assert_eq!(shown(&passes).offset(), 0.0, "row {row}");
            }
        }
        let wrapped = w.key(Key::Tab, NONE, rows);
        assert_eq!(shown(&wrapped).focused, None);
        let passes = w.frame(Vec::new(), rows);
        assert_eq!(shown(&passes).focused_control(), Some(0));
        assert_focus_shown(&passes);
    }

    #[test]
    fn shift_tab_reaches_the_last_control_and_goes_back_in_view() {
        let mut w = Window::new();
        w.frame(Vec::new(), rows);
        let passes = w.key(Key::Tab, Modifiers::SHIFT, rows);
        assert_eq!(shown(&passes).focused_control(), Some(ROWS - 1));
        assert_focus_shown(&passes);
        for row in (0..ROWS - 1).rev() {
            assert_focus_shown(&w.key(Key::Tab, Modifiers::SHIFT, rows));
            let passes = w.frame(Vec::new(), rows);
            assert_eq!(shown(&passes).focused_control(), Some(row));
            assert_focus_shown(&passes);
        }
    }

    #[test]
    fn arrow_moves_report_no_gained_focus_yet_are_shown() {
        let mut w = Window::new();
        w.frame(Vec::new(), rows);
        let tab = w.key(Key::Tab, NONE, rows);
        assert!(tab.iter().any(|p| p.gained[0]));
        for row in 1..ROWS {
            let pressed = w.key(Key::ArrowDown, NONE, rows);
            let next = w.frame(Vec::new(), rows);
            assert!(pressed.iter().chain(&next).all(|p| !p.gained[row]), "row {row}");
            assert_eq!(shown(&next).focused_control(), Some(row));
            assert_focus_shown(&pressed);
            assert_focus_shown(&next);
        }
    }

    #[test]
    fn a_focus_that_stays_does_not_pull_the_view_back() {
        let mut w = Window::new();
        w.frame(Vec::new(), rows);
        w.key(Key::Tab, NONE, rows);
        w.frame(Vec::new(), |ui, pass| {
            rows(ui, pass);
            ui.scroll_with_delta_animation(vec2(0.0, -600.0), egui::style::ScrollAnimation::none());
        });
        let passes = (0..3).map(|_| w.frame(Vec::new(), rows)).last().expect("three frames");
        assert_eq!(shown(&passes).focused_control(), Some(0));
        assert!(!shown(&passes).in_view(0));
        assert!(shown(&passes).offset() > 500.0, "offset {}", shown(&passes).offset());
    }

    #[test]
    fn a_focus_in_another_layer_leaves_the_body_alone() {
        fn content(ui: &mut Ui, pass: &mut Pass) {
            rows(ui, pass);
            let area = egui::Area::new(Id::new("list")).order(egui::Order::Foreground).fixed_pos(pos2(120.0, 520.0));
            pass.elsewhere = Some(area.show(ui.ctx(), |ui| ui.button("in the list")).inner);
        }
        let mut w = Window::new();
        w.frame(Vec::new(), content);
        w.frame(Vec::new(), content);
        let passes = w.key(Key::Tab, Modifiers::SHIFT, content);
        let pass = shown(&passes);
        let button = pass.elsewhere.as_ref().expect("the list was shown");
        assert_eq!(pass.focused, Some(button.id));
        assert_eq!(button.layer_id.order, egui::Order::Foreground);
        assert!(button.rect.top() > BODY.bottom() && button.rect.bottom() < pass.controls[ROWS - 1].rect.top());
        for _ in 0..2 {
            assert_eq!(shown(&w.frame(Vec::new(), content)).offset(), 0.0);
        }
    }
}
