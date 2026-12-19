use eframe::egui::{Color32, CursorIcon, Rect, Sense, Ui, pos2, vec2};

use super::css::{self, Look, Type};
use super::frame::{FOOTER_H, Frame, MARGIN_L, MARGIN_R};
use super::nav::{Device, PadStyle};
use super::style::{FG_2, FG_3};
use super::vector::{self, Icon};

pub fn version() -> String {
    let version = ssx_core::build::shown();
    match option_env!("GITHUB_SHA").filter(|s| s.len() >= 7 && s.is_ascii()) {
        Some(sha) => format!("v{version} · {}", &sha[..7]),
        None => format!("v{version}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Discord,
    GitHub,
}

// PORT(choice): the footer of the approved mockup, styles.css: 28 px high, padding 0 40 0 56, Geist Mono 12 --fg-3;
// the marks 15 px, 14 apart, at the right; the guide's entries 14 apart, each its keys (`.key`: at least 18 wide, 18
// high, padding 0 4, r 9, a 1 px --fg-3 border, mono 600 10 --fg-2, 5 to the right) and its word: "Select", "Back",
// "Pages", "What's new" on A, B, LB + RB, Y (a PlayStation pad's ✕, ○, L1 + R1, △, and every pad's with the
// PlayStation 3's button icons; the keys' Enter, Esc, Q + E, N). The console had no launcher.
const GUIDE_GAP: f32 = 14.0;
const KEY_H: f32 = 18.0;
const ICON: f32 = 15.0;

fn guide(device: Device) -> Vec<(&'static [&'static str], &'static str)> {
    let keys: [&'static [&'static str]; 4] = match device {
        Device::Mouse => return Vec::new(),
        Device::Pad(PadStyle::Xbox) => [&["A"], &["B"], &["LB", "RB"], &["Y"]],
        Device::Pad(PadStyle::PlayStation) => [&["\u{2715}"], &["\u{25CB}"], &["L1", "R1"], &["\u{25B3}"]],
        Device::Keys => [&["Enter"], &["Esc"], &["Q", "E"], &["N"]],
    };
    keys.into_iter().zip(["Select", "Back", "Pages", "What's new"]).collect()
}

pub fn show(ui: &mut Ui, f: &Frame, device: Device) -> Option<Link> {
    let painter = ui.painter().clone();
    let ctx = ui.ctx().clone();
    let bar = f.footer();
    css::record(&ctx, css::Element::area("footer", bar));
    let word = Type::mono(400, 12.0);
    let key = Type::mono(600, 10.0);
    let mut x = MARGIN_L;
    let top = f.h() - FOOTER_H + (FOOTER_H - KEY_H) / 2.0;
    for (i, (keys, label)) in guide(device).into_iter().enumerate() {
        let start = x;
        for k in keys {
            let w = (css::width(&ctx, k, &key) + 8.0 + 2.0).max(KEY_H);
            let rect = f.rect(x, top, w, KEY_H);
            let look = Look::fill(Color32::TRANSPARENT).border(1.0, FG_3).radius(KEY_H / 2.0);
            css::fill_box(&painter, rect, look);
            let h = css::line_height(&ctx, k, &key);
            let tw = css::width(&ctx, k, &key);
            css::draw_text(&painter, pos2(rect.center().x - tw / 2.0, rect.center().y - h / 2.0), k, &key, FG_2);
            css::record(&ctx, css::Element::text(&format!("guide{i}.key"), rect, k, &key, FG_2).with_look(&look));
            x += w + 5.0;
        }
        let h = css::line_height(&ctx, label, &word);
        let r = css::draw_text(&painter, f.at(x, top + (KEY_H - h) / 2.0), label, &word, FG_3);
        x = f.local(r.max).x;
        css::record(
            &ctx,
            css::Element::text(&format!("guide{i}"), f.rect(start, top, x - start, KEY_H), label, &word, FG_3),
        );
        x += GUIDE_GAP;
    }
    if x > MARGIN_L {
        css::record(&ctx, css::Element::area("guide", f.rect(MARGIN_L, top, x - GUIDE_GAP - MARGIN_L, KEY_H)));
    }
    let mut clicked = None;
    let icons = [(Icon::Discord, Link::Discord), (Icon::GitHub, Link::GitHub)];
    let left = f.w() - MARGIN_R - (ICON * 2.0 + 14.0);
    let y = f.h() - FOOTER_H + (FOOTER_H - ICON) / 2.0;
    css::record(&ctx, css::Element::area("footer.icons", f.rect(left, y, ICON * 2.0 + 14.0, ICON)));
    for (i, (icon, link)) in icons.into_iter().enumerate() {
        let rect = Rect::from_min_size(f.at(left + (ICON + 14.0) * i as f32, y), vec2(ICON, ICON));
        vector::draw(&painter, icon, rect, FG_3);
        css::record(&ctx, css::Element::area(&format!("footer.icon{i}"), rect));
        vector::record(&ctx, icon, rect, &format!("footer.icon{i}"));
        let id = ui.id().with(("footer link", i));
        let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            clicked = Some(link);
        }
    }
    clicked
}
