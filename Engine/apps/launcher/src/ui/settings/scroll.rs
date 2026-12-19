use eframe::egui::{
    self, Color32, Id, IdSalt, Rect, ScrollArea, Ui, UiBuilder, pos2, scroll_area::ScrollBarVisibility,
};

use crate::ui::style::{CYAN, THUMB, THUMB_HOVER};

// PORT(choice): the scrollbar of the approved mockup, styles.css `.win ::-webkit-scrollbar` 10 px, the thumb's 3 px
// transparent border and 6 px radius (on its 4 px wide visible part: 2), at least 40 long; Chrome places a thumb as
// egui does (the track times the visible share, then the offset's share of the rest). The console had no launcher.
pub const BAR: f32 = 10.0;
const INSET: f32 = 3.0;
const MIN_THUMB: f32 = 40.0;
const THUMB_R: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub top: f32,
    pub bottom: f32,
    pub center: bool,
    pub smooth: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub inner: Rect,
    pub offset: f32,
}

pub fn content_width(width: f32, height: f32, content_h: f32) -> f32 {
    if content_h > height { width - BAR } else { width }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Follow {
    pub jump: Option<Jump>,
    pub stick: bool,
    pub instant: bool,
}

impl From<Option<Jump>> for Follow {
    fn from(jump: Option<Jump>) -> Self {
        Self { jump, stick: false, instant: false }
    }
}

pub fn show(
    ui: &mut Ui,
    salt: &str,
    rect: Rect,
    content_h: f32,
    follow: impl Into<Follow>,
    add: impl FnOnce(&mut Ui, egui::Pos2),
) -> Shown {
    let Follow { jump, stick, instant } = follow.into();
    let overflow = content_h > rect.height();
    let mut outer = ui.new_child(UiBuilder::new().max_rect(rect));
    let saved = outer.style().clone();
    let id = outer.make_persistent_id(IdSalt::new(salt));
    outer.ctx().animate_bool_with_time(id.with("v"), overflow, 0.0);
    {
        let style = outer.style_mut();
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: false,
            content_margin: egui::Margin::ZERO,
            bar_width: BAR,
            handle_min_length: MIN_THUMB,
            bar_inner_margin: 0.0,
            bar_outer_margin: 0.0,
            floating_width: BAR,
            floating_allocated_width: 0.0,
            foreground_color: false,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            dormant_handle_opacity: 0.0,
            active_handle_opacity: 0.0,
            interact_handle_opacity: 0.0,
            fade: egui::style::ScrollFadeStyle { strength: 0.0, size: 0.0 },
        };
        let v = &mut style.visuals;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = Color32::TRANSPARENT;
        }
        v.extreme_bg_color = Color32::TRANSPARENT;
    }
    let visibility = if overflow { ScrollBarVisibility::AlwaysVisible } else { ScrollBarVisibility::AlwaysHidden };
    let inner_w = content_width(rect.width(), rect.height(), content_h);
    let output = ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false])
        .max_height(rect.height())
        .scroll_bar_visibility(visibility)
        .stick_to_bottom(stick)
        .animated(!instant || jump.is_some_and(|j| j.smooth))
        .show(&mut outer, |ui| {
            ui.set_style(saved);
            let origin = ui.max_rect().min;
            ui.set_min_size(egui::vec2(inner_w, content_h));
            if let Some(j) = jump {
                let target = Rect::from_x_y_ranges(origin.x..=origin.x + 1.0, origin.y + j.top..=origin.y + j.bottom);
                let anim = if j.smooth {
                    egui::style::ScrollAnimation::default()
                } else {
                    egui::style::ScrollAnimation::none()
                };
                ui.scroll_to_rect_animation(target, j.center.then_some(egui::Align::Center), anim);
            }
            add(ui, origin);
        });
    let inner = output.inner_rect;
    let offset = output.state.offset.y;
    if overflow {
        thumb(ui, output.id, rect, inner, content_h, offset);
    }
    Shown { inner, offset }
}

fn thumb(ui: &Ui, id: Id, rect: Rect, inner: Rect, content_h: f32, offset: f32) {
    let track = rect.y_range();
    let size = (track.span() * inner.height() / content_h.max(1.0)).max(MIN_THUMB).min(track.span());
    let max_offset = (content_h - inner.height()).max(0.0);
    let start = if max_offset > 0.0 {
        egui::remap_clamp(offset, 0.0..=max_offset, track.min..=track.max - size)
    } else {
        track.min
    };
    let handle = Rect::from_min_max(pos2(rect.max.x - BAR, start), pos2(rect.max.x, start + size));
    let ctx = ui.ctx();
    let held_id = id.with("thumb held");
    let (pressed, down, pos) =
        ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.latest_pos()));
    let mut held = ctx.data(|d| d.get_temp::<bool>(held_id)).unwrap_or(false);
    if pressed {
        held = pos.is_some_and(|p| handle.contains(p)) && ui.clip_rect().contains(pos.unwrap_or_default());
    } else if !down {
        held = false;
    }
    ctx.data_mut(|d| d.insert_temp(held_id, held));
    let hovered = pos.is_some_and(|p| handle.contains(p)) && ui.rect_contains_pointer(handle);
    let colour = if held {
        CYAN
    } else if hovered {
        THUMB_HOVER
    } else {
        THUMB
    };
    let shown = handle.shrink(INSET);
    ui.painter().rect_filled(crate::ui::css::snapped(ctx, shown), THUMB_R, colour);
}
