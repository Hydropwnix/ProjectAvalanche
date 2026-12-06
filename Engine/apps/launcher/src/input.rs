use eframe::egui::{self, Event, Key, Rangef, Rect};

use crate::app::Launcher;
use crate::ui::layout::Layout;
use crate::ui::nav::{self, Device, Dir, Pass};
use crate::ui::prompts::{Glyph, Prompt};
use crate::ui::{MenuItem, Page};

#[derive(Clone, Debug, Default)]
pub struct NavState {
    pub area: Option<(egui::LayerId, Rect)>,
    pub focus_end: Option<egui::Id>,
    pub in_menu: bool,
    pub browse: Option<(bool, bool, Option<String>)>,
}

impl Launcher {
    pub fn take_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        for event in &raw.events {
            match event {
                Event::Key { pressed: true, .. } => self.device = Device::Keys,
                Event::PointerMoved(_) | Event::PointerButton { .. } | Event::MouseWheel { .. } => {
                    self.device = Device::Mouse
                }
                _ => {}
            }
        }
        let (keys, style) = self.pads.take(ctx, raw.focused, std::time::Instant::now());
        raw.events.extend(keys);
        if let Some(style) = style {
            self.device = Device::Pad(style);
        }
        let parked = nav::parked(ctx).is_some();
        let lets_go = |e: &Event| match e {
            Event::Key { key: Key::Escape, pressed: true, modifiers, .. } => !modifiers.any(),
            Event::PointerButton { pressed, .. } => *pressed,
            _ => false,
        };
        if raw.events.iter().any(lets_go) {
            nav::unpark(ctx);
        }
        let mut at = ctx.memory(|m| m.focused());
        if at.is_none() && !parked && self.nav.focus_end.is_some() && self.device != Device::Mouse {
            self.enter_page = true;
        }
        self.nav.in_menu = at.is_none() && !parked && !self.enter_page;
        let mut events = std::mem::take(&mut raw.events);
        events.retain(|event| !self.page_key(ctx, event, &mut at));
        raw.events = events;
    }

    fn page_key(&mut self, ctx: &egui::Context, event: &Event, at: &mut Option<egui::Id>) -> bool {
        let Event::Key { key, pressed: true, modifiers, .. } = event else { return false };
        if modifiers.any() {
            return false;
        }
        let typing = ctx.text_edit_focused();
        let modal = ctx.memory(|m| m.top_modal_layer());
        if *key == Key::Escape && !typing && modal.is_none() && self.browse_shown() {
            if self.browse.sort_menu {
                self.browse.sort_menu = false;
                self.browse.sort_menu_opened = false;
                if let Some(id) = self.browse.sort_id {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
                return true;
            }
            self.browse_back();
            return true;
        }
        if matches!(key, Key::Q | Key::E) && !typing && modal.is_none() {
            if self.browse_shown() && self.browse.sort_menu {
                return true;
            }
            if !self.turn_section(if *key == Key::Q { -1 } else { 1 }) {
                return false;
            }
            if self.browse_shown() {
                if let Some(id) = at.take() {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                nav::unpark(ctx);
                return true;
            }
            if let Some(id) = at.take() {
                ctx.memory_mut(|m| m.surrender_focus(id));
                self.enter_page = true;
            } else if nav::parked(ctx).is_some() {
                nav::unpark(ctx);
                self.enter_page = true;
            }
            return true;
        }
        let (Some(dir), Some(id)) = (Dir::of(*key), at.or(nav::parked(ctx))) else { return false };
        let (at_start, at_end) = nav::caret_edges(ctx, id);
        if typing && field_keeps_key(dir, nav::is_inner(ctx, id), nav::is_single_line(ctx, id), at_start, at_end) {
            return false;
        }
        if matches!(dir, Dir::Left | Dir::Right) && nav::took_sideways(ctx, id) {
            nav::put_steps(ctx, if dir == Dir::Left { -1 } else { 1 });
            return true;
        }
        let (Some((page, area)), Some((layer, from))) = (self.nav.area, nav::placed(ctx, id)) else { return true };
        let column = match layer == page {
            true => Rect::from_x_y_ranges(area.x_range(), Rangef::EVERYTHING),
            false => Rect::EVERYTHING,
        };
        let candidates = nav::controls(ctx, Pass::Last, layer, column).into_iter().filter(|(c, _)| *c != id);
        match nav::next(from, dir, candidates) {
            Some(to) => {
                ctx.memory_mut(|m| m.request_focus(to));
                nav::unpark(ctx);
                *at = Some(to);
            }
            None if dir == Dir::Left && layer == page && modal.is_none() && !self.browse_shown() => {
                ctx.memory_mut(|m| m.surrender_focus(id));
                nav::unpark(ctx);
                *at = None;
            }
            None => {}
        }
        true
    }

    pub fn after_page(
        &mut self,
        ctx: &egui::Context,
        layer: egui::LayerId,
        l: &Layout,
        drawn: Page,
        view: (bool, bool, Option<String>),
    ) {
        if nav::keep(ctx, self.nav.focus_end) == nav::Kept::Gone && self.device != Device::Mouse {
            self.enter_page = true;
        }
        let area = if drawn == Page::Play {
            l.content
        } else if self.browse_shown() {
            l.browse_body
        } else {
            l.body_wide.union(l.details)
        };
        self.nav.area = Some((layer, area));
        if focus_on_view_change(view.0, view.1, &view.2, &self.nav.browse) {
            self.enter_page = true;
        }
        self.nav.browse = Some(view);
        self.menu_keys(ctx);
        let turned = std::mem::take(&mut self.browse.turned);
        if self.enter_page {
            if self.page == drawn {
                self.enter_page = false;
                let column = Rect::from_x_y_ranges(area.x_range(), Rangef::EVERYTHING);
                if !turned && let Some(id) = nav::first(nav::controls(ctx, Pass::This, layer, column), area) {
                    ctx.memory_mut(|m| {
                        m.request_focus(id);
                        m.move_focus(egui::FocusDirection::None);
                    });
                }
            } else {
                ctx.request_repaint();
            }
        }
        self.nav.focus_end = ctx.memory(|m| m.focused());
    }

    fn menu_keys(&mut self, ctx: &egui::Context) {
        if self.browse_shown() {
            if ctx.memory(|m| m.focused()).is_none() && nav::parked(ctx).is_none() {
                let pressed = |key| ctx.input(|i| i.key_pressed(key));
                if browse_enters_page().iter().any(|k| pressed(*k)) {
                    self.enter_page = true;
                }
            }
            return;
        }
        let modal = ctx.memory(|m| m.top_modal_layer().is_some());
        if !self.nav.in_menu || modal || ctx.memory(|m| m.focused().is_some()) || ctx.any_popup_open() {
            return;
        }
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        let step = pressed(Key::ArrowDown) as isize - pressed(Key::ArrowUp) as isize;
        if step != 0 {
            self.cursor = self.cursor.moved(step);
            if let MenuItem::Page(page) = self.cursor {
                self.page = page;
            }
        }
        if pressed(Key::Enter) {
            match self.cursor {
                MenuItem::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                MenuItem::Page(Page::Play) => self.hero_clicked(ctx),
                MenuItem::Page(page) => {
                    self.go(page);
                    self.enter_page = true;
                }
            }
        } else if pressed(Key::ArrowRight)
            && let MenuItem::Page(page) = self.cursor
        {
            self.go(page);
            self.enter_page = true;
        }
        if pressed(Key::Escape) {
            self.go(Page::Play);
        }
    }

    pub fn nav_report(&self, ctx: &egui::Context) -> String {
        let Some((layer, area)) = self.nav.area else { return "nav: no page drawn\n".to_owned() };
        let column = Rect::from_x_y_ranges(area.x_range(), Rangef::EVERYTHING);
        let all = nav::controls(ctx, Pass::This, layer, column);
        let mut reached: Vec<egui::Id> = nav::first(all.iter().copied(), area).into_iter().collect();
        let mut at = 0;
        while let Some(&id) = reached.get(at) {
            if let Some(&(_, from)) = all.iter().find(|(c, _)| *c == id) {
                for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                    let others = all.iter().copied().filter(|(c, _)| *c != id);
                    if let Some(to) = nav::next(from, dir, others)
                        && !reached.contains(&to)
                    {
                        reached.push(to);
                    }
                }
            }
            at += 1;
        }
        let section = match self.page {
            Page::Play => String::new(),
            Page::Online => format!(" {:?}", self.online_tab),
            Page::Content => format!(" {:?} {:?}", self.content_tab, self.mods_view),
            Page::Settings => format!(" {:?}", self.settings_tab),
            Page::Extras => format!(" {:?}", self.extras_tab),
        };
        let focused = ctx.memory(|m| m.focused());
        let shown = |r: Rect| format!("{:.0},{:.0}..{:.0},{:.0}", r.left(), r.top(), r.right(), r.bottom());
        let focus = match focused.and_then(|id| all.iter().find(|(c, _)| *c == id)) {
            Some(&(_, r)) => shown(r),
            None if focused.is_some() => "a control outside the page".to_owned(),
            None => match nav::parked(ctx).and_then(|id| nav::drawn(ctx, id)) {
                Some(r) => format!("none, parked on the control off at {}", shown(r)),
                None => "none (the menu)".to_owned(),
            },
        };
        let mut out = format!(
            "nav: page {:?}{section} controls {} reached {} focused {focus}\n",
            self.page,
            all.len(),
            reached.len()
        );
        for (id, r) in &all {
            if !reached.contains(id) {
                out += &format!("nav: unreached {}\n", shown(*r));
            }
        }
        out
    }

    pub fn prompts(&self, ctx: &egui::Context) -> Vec<Prompt> {
        const SECTIONS: &[Glyph] = &[Glyph::PrevSection, Glyph::NextSection];
        let focused = ctx.memory(|m| m.focused()).or(nav::parked(ctx));
        let mut out: Vec<Prompt> = Vec::new();
        if self.browse_shown() {
            match focused {
                None => {
                    out.push((&[Glyph::Confirm], "OPEN"));
                    out.push((&[Glyph::Move], "MOVE"));
                    out.push((&[Glyph::Back], "BACK"));
                }
                Some(id) => {
                    let sideways = nav::took_sideways(ctx, id);
                    let next = sideways && !nav::is_switch(ctx, id);
                    out.push((&[Glyph::Confirm], if next { "NEXT" } else { "SELECT" }));
                    if sideways {
                        out.push((&[Glyph::Change], "CHANGE"));
                    }
                    out.push((&[Glyph::Back], "BACK"));
                }
            }
            out.push((SECTIONS, if self.browse.current_project().is_some() { "TABS" } else { "TYPE" }));
            return out;
        }
        match focused {
            None => {
                let open = match self.cursor {
                    MenuItem::Exit => "EXIT",
                    MenuItem::Page(Page::Play) if self.data_ready => "PLAY",
                    MenuItem::Page(Page::Play) => "SET UP",
                    MenuItem::Page(_) => "OPEN",
                };
                out.push((&[Glyph::Confirm], open));
                out.push((&[Glyph::Move], "MOVE"));
                if self.page != Page::Play {
                    out.push((&[Glyph::Back], "PLAY PAGE"));
                }
            }
            Some(id) => {
                let sideways = nav::took_sideways(ctx, id);
                let next = sideways && !nav::is_switch(ctx, id);
                out.push((&[Glyph::Confirm], if next { "NEXT" } else { "SELECT" }));
                if sideways {
                    out.push((&[Glyph::Change], "CHANGE"));
                }
                out.push((&[Glyph::Back], "BACK"));
            }
        }
        if self.page != Page::Play {
            out.push((SECTIONS, "SECTION"));
        }
        out
    }
}

fn field_keeps_key(dir: Dir, inner: bool, single_line: bool, at_start: bool, at_end: bool) -> bool {
    match dir {
        Dir::Left => !single_line || !at_start,
        Dir::Right => !single_line || !at_end,
        Dir::Up | Dir::Down => !inner && !single_line,
    }
}

fn browse_enters_page() -> &'static [Key] {
    &[Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Enter]
}

fn focus_on_view_change(
    now_shown: bool,
    now_loaded: bool,
    now_project: &Option<String>,
    before: &Option<(bool, bool, Option<String>)>,
) -> bool {
    now_shown && before.as_ref() != Some(&(true, now_loaded, now_project.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browse_takes_the_keys_into_the_page_and_the_other_pages_leave_them_to_the_menu() {
        for key in [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Enter] {
            assert!(browse_enters_page().contains(&key), "{key:?}");
        }
        for key in [Key::Space, Key::Tab, Key::Q, Key::E, Key::Escape] {
            assert!(!browse_enters_page().contains(&key), "{key:?}");
        }
    }

    #[test]
    fn a_field_keeps_the_keys_it_needs_and_leaves_the_arrows_it_does_not() {
        assert!(field_keeps_key(Dir::Left, false, true, false, false));
        assert!(field_keeps_key(Dir::Right, false, true, false, false));
        assert!(!field_keeps_key(Dir::Left, false, true, true, false), "Left at the start leaves");
        assert!(!field_keeps_key(Dir::Right, false, true, false, true), "Right at the end leaves");
        assert!(field_keeps_key(Dir::Left, false, true, false, true), "Left at the end moves the caret");
        assert!(field_keeps_key(Dir::Right, false, true, true, false), "Right at the start moves the caret");
        for dir in [Dir::Up, Dir::Down] {
            assert!(!field_keeps_key(dir, false, true, false, false), "{dir:?}");
        }
        assert!(field_keeps_key(Dir::Left, true, false, true, true), "a row's field keeps its arrows");
        for dir in [Dir::Up, Dir::Down] {
            assert!(!field_keeps_key(dir, true, false, false, false), "{dir:?}");
        }
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            assert!(field_keeps_key(dir, false, false, true, true), "{dir:?}");
        }
    }

    #[test]
    fn a_view_the_browser_moved_to_focuses_its_first_control() {
        assert!(focus_on_view_change(true, false, &None, &None));
        assert!(focus_on_view_change(true, false, &None, &Some((false, false, None))), "out of another page");
        assert!(focus_on_view_change(true, true, &None, &Some((true, false, None))));
        assert!(focus_on_view_change(true, true, &Some("neon-board".into()), &Some((true, true, None))));
        assert!(focus_on_view_change(true, true, &None, &Some((true, true, Some("neon-board".into())))));
        assert!(
            focus_on_view_change(true, true, &Some("neon-core".into()), &Some((true, true, Some("neon-board".into())))),
            "another project from a dependency's link"
        );
        assert!(!focus_on_view_change(true, true, &None, &Some((true, true, None))));
        assert!(!focus_on_view_change(
            true,
            true,
            &Some("neon-board".into()),
            &Some((true, true, Some("neon-board".into())))
        ));
        assert!(!focus_on_view_change(false, false, &None, &None));
        assert!(!focus_on_view_change(false, false, &None, &Some((false, false, None))));
    }
}
