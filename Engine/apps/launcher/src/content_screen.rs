mod details;
mod icons;
mod rows;

pub use details::{Details, below_mods};
pub use icons::Icons;
pub use rows::{load_summary, shown, tile};

use std::path::{Path, PathBuf};

use eframe::egui;
use ssx_assets::content::mods::MODS_DIR;

use crate::app::Launcher;
use crate::ui::content;
use crate::ui::css::{self, Type};
use crate::ui::frame::Frame;
use crate::ui::settings::table::Button;
use crate::ui::shell::Open;
use crate::ui::style::{FG_2, FG_3, FG_STRONG};
use crate::ui::{ContentTab, ModsView};

const LEAD: &str =
    "Mods, maps and your own DLC and title updates. Switched-on mods load from top to bottom; a lower one wins.";

const INSTALL: &str = "Install from file\u{2026}";
const OPEN_MODS: &str = "Open mods folder";
const OPEN_DLC: &str = "Open DLC folder";
const LOAD_LINK: &str = "What the game will load \u{2192}";

const MODS_EMPTY: &str = "A mod is a package \u{2014} a folder or a .zip with a resource.toml \u{2014} made of your own files: \
     textures, models, skies, sounds, music, riders, screens, strings, maps, gamemodes, scripts and more. It is checked \
     as it is installed. To make one, see \"Making a Mod\" in the Project Avalanche wiki; the game's --mod-dev <folder> \
     shows your package live while you edit it.";
const DLC_EMPTY: &str = "SSX's DLC packages (the Japan range, Mount Eddie, the Presell Pack, the Eddie and Mac packs) \
     and its title updates, from your own Xbox 360's dump: install its folder, .zip or title update package here. \
     Nothing is downloaded, and no game content is shared.";

#[derive(Clone, Debug, PartialEq)]
pub enum Pop {
    Row(String, egui::Rect),
    Install(egui::Rect),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    ModZip,
    ModFolder,
    DlcZip,
    DlcFolder,
    TuZip,
    TuFolder,
    TuPackage,
}

impl Launcher {
    pub fn refresh_mods(&mut self, ctx: &egui::Context) {
        let big = self.data_ready.then(|| self.settings.big_root());
        self.mods.refresh(ctx, self.app_dir.clone(), big);
    }

    pub fn content_page(&mut self, ui: &mut egui::Ui, f: &Frame) {
        let ctx = ui.ctx().clone();
        if self.browse.poll(&ctx) {
            self.refresh_mods(&ctx);
            self.icons.read_again();
        }
        self.mod_icons(&ctx, self.content_tab == ContentTab::Installed);
        let view = content::View {
            tab: self.content_tab,
            lead: LEAD,
            counts: self.content_counts(),
            toolbar: self.content_toolbar(),
            body: self.content_body(),
        };
        let asked = content::page(ui, f, &view);
        if let Some(tab) = asked.tab {
            self.content_tab = tab;
            self.mods_view = ModsView::Installed;
            self.redesign.content_pop = None;
        }
        if let Some((i, at)) = asked.toolbar {
            self.content_toolbar_click(&ctx, i, at);
        }
        if let Some((i, at)) = asked.empty {
            match (self.content_tab, i) {
                (ContentTab::Installed, 0) => self.content_tab = ContentTab::Browse,
                _ => self.redesign.content_pop = Some(Pop::Install(at)),
            }
        }
        if asked.notice_link {
            self.mods_view = ModsView::Mount;
        }
        if asked.back {
            self.mods_view = ModsView::Installed;
        }
        if let Some((id, on)) = asked.switched {
            self.content_switch(&ctx, &id, on);
        }
        if let Some((id, at)) = asked.more {
            let open = Pop::Row(id, at);
            self.redesign.content_pop =
                if self.redesign.content_pop.as_ref() == Some(&open) { None } else { Some(open) };
        }
        if let Some(rect) = asked.browse {
            self.browse_in(ui, rect);
        }
        let first_more = asked.first_more.filter(|_| self.content_read());
        if self.redesign.open_menu == Some(Open::Remove)
            && let Some((id, _)) = first_more.clone()
        {
            self.redesign.open_menu = None;
            self.remove_row(&ctx, id);
        }
        let opened = match self.redesign.open_menu {
            Some(Open::RowMenu) => first_more.map(|(id, at)| Pop::Row(id, at)),
            Some(Open::InstallMenu) => asked.install_at.map(Pop::Install),
            _ => None,
        };
        if let Some(pop) = opened {
            self.redesign.content_pop = Some(pop);
            self.redesign.open_menu = None;
        }
        self.content_pops(ui);
        self.content_questions(ui);
    }

    fn content_read(&self) -> bool {
        match self.content_tab {
            ContentTab::Dlc => {
                self.dlc.snapshot.is_some() && self.tu.snapshot.is_some() && !self.dlc.busy() && !self.tu.busy()
            }
            _ => self.mods.snapshot.is_some() && !self.mods.busy(),
        }
    }

    fn content_counts(&self) -> [Option<usize>; 3] {
        let mods = self.mods.snapshot.as_ref().map(|s| s.rows.len());
        let dlc = self.dlc.snapshot.as_ref().map_or(0, |s| s.set.packages.len());
        let tu = self.tu.snapshot.as_ref().map_or(0, |s| s.set.entries.len());
        let both = (self.dlc.snapshot.is_some() || self.tu.snapshot.is_some()).then_some(dlc + tu);
        [mods, None, both]
    }

    fn content_toolbar(&self) -> Vec<Button> {
        let busy = match self.content_tab {
            ContentTab::Dlc => self.dlc.install.is_some() || self.tu.install.is_some() || !self.data_ready,
            _ => self.mods.install.is_some() || self.browse.job.is_some(),
        };
        let open = if self.content_tab == ContentTab::Dlc { OPEN_DLC } else { OPEN_MODS };
        vec![Button::new(INSTALL).enabled(!busy), Button::new(open)]
    }

    fn content_toolbar_click(&mut self, ctx: &egui::Context, i: usize, at: egui::Rect) {
        match (i, self.content_tab) {
            (0, _) => {
                let open = Pop::Install(at);
                self.redesign.content_pop =
                    if self.redesign.content_pop == Some(open.clone()) { None } else { Some(open) };
            }
            (_, ContentTab::Dlc) => self.dlc.message = open_folder(&self.dlc_root).err().map(|e| (false, e)),
            _ => self.mods.message = open_folder(&self.app_dir.join(MODS_DIR)).err().map(|e| (false, e)),
        }
        ctx.request_repaint();
    }
}

fn open_folder(dir: &Path) -> Result<(), String> {
    ssx_assets::setup::open_folder(dir)
}

fn picked(pick: Pick) -> Option<PathBuf> {
    let zip =
        |title: &str, what: &str| rfd::FileDialog::new().set_title(title).add_filter(what, &["zip", "ZIP"]).pick_file();
    match pick {
        Pick::ModZip => zip("Install a mod package (.zip)", "Mod package"),
        Pick::ModFolder => rfd::FileDialog::new().set_title("Install a mod package folder").pick_folder(),
        Pick::DlcZip => zip("Install SSX DLC packages (.zip)", "DLC dump"),
        Pick::DlcFolder => rfd::FileDialog::new().set_title("Install a folder of SSX DLC packages").pick_folder(),
        Pick::TuZip => zip("Install an SSX title update (.zip)", "Title update"),
        Pick::TuFolder => {
            rfd::FileDialog::new().set_title("Install a folder holding an SSX title update").pick_folder()
        }
        Pick::TuPackage => rfd::FileDialog::new().set_title("Install an SSX title update package").pick_file(),
    }
}

// PORT(choice): a project's place above the browser's page, "Browse mods › Maps › Alaska Night Rails", in the sub-tabs'
// type (14 px, --fg-2, the open level --fg-strong, the "›" --fg-3) with 16 below it; each level a click back to it. The
// mockup has no Browse page; before the redesign these were the panel head's breadcrumbs. The console had no launcher.
const CRUMB: Type = Type::sans(400, 14.0);
const CRUMB_GAP: f32 = 8.0;
const CRUMB_BELOW: f32 = 16.0;

impl Launcher {
    fn browse_in(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let ctx = ui.ctx().clone();
        let mut body = rect;
        let crumbs = self.browse_crumbs();
        if crumbs.len() > 1 {
            let painter = ui.painter().clone();
            let line = css::line_height(&ctx, "Browse mods", &CRUMB);
            let mut x = rect.min.x;
            let mut up = None;
            for (i, crumb) in crumbs.iter().enumerate() {
                let last = i + 1 == crumbs.len();
                let w = css::width(&ctx, crumb, &CRUMB);
                let r = egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(w, line));
                if last {
                    css::text(&painter, "crumb.on", r.min, crumb, &CRUMB, FG_STRONG);
                } else {
                    let response = ui.interact(r, egui::Id::new(("crumb", i)), egui::Sense::click());
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    css::text(&painter, "crumb", r.min, crumb, &CRUMB, FG_2);
                    if response.hovered() || response.has_focus() {
                        css::underline(&painter, r, &CRUMB, line, FG_2);
                    }
                    if response.clicked() {
                        up = Some(i);
                    }
                    let sep = egui::pos2(r.max.x + CRUMB_GAP, rect.min.y);
                    let sep_w = css::text(&painter, "crumb.sep", sep, "\u{203a}", &CRUMB, FG_3).width();
                    x = sep.x + sep_w + CRUMB_GAP;
                    continue;
                }
                x = r.max.x;
            }
            if let Some(level) = up {
                self.browse_up_to(level);
            }
            body.min.y += line + CRUMB_BELOW;
        }
        self.mods_browse(ui, body);
    }
}
