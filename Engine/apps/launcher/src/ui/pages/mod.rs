mod about;
mod channels;
mod data_place;
mod display;
mod frame_limit;
mod game_data;
mod host;
mod install_offer;
mod mods;
mod mods_browse;
mod mods_report;
mod options;
mod output;
mod play;
mod profile;
mod setup_offer;
mod tools;
mod updates;

use eframe::egui::Ui;

use crate::app::Launcher;
use crate::ui::details::{self, Detail};
use crate::ui::layout::Layout;
use crate::ui::{ContentTab, ExtrasTab, OnlineTab, Page, Section, SettingsTab, panel};

fn applies(page: Page) -> &'static str {
    match page {
        Page::Online => HOST_APPLIES,
        Page::Extras => details::APPLIES_TOOLS,
        _ => details::APPLIES_GAME,
    }
}

pub const HOST_APPLIES: &str = "Saved in the server's settings; applies when the server starts.";

const PROFILE_IDLE: &str = "Your profiles on this computer, each with its own saves and player name, and the one Play \
                            starts with; whether avalanche:// server links open here; and whether Discord shows what \
                            you play.";

const TOOLS_IDLE: &str = "The asset viewer and its test ride (development tools, not the game), their developer \
                          options, and the benchmark run.";

fn settings_idle(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::Display => {
            "The game's window: its mode, monitor and size, the resolution it renders at, and how its frame rate is \
             paced."
        }
        SettingsTab::Graphics => {
            "How the game looks and how hard it works your graphics card: a preset, or each quality setting and \
             effect on its own."
        }
        SettingsTab::Audio => "The game's music and sound effects: each on or off, and its volume.",
        SettingsTab::Controls => "The controls of the game and of this launcher.",
        SettingsTab::Game => "The game's text and speech language, the movies it plays, and where its menus open.",
    }
}

impl Launcher {
    pub fn panel_page(&mut self, ui: &mut Ui, l: &Layout) {
        let page = self.page;
        let browse = self.browse_shown();
        panel::frame_in(ui.painter(), l, if browse { l.browse } else { l.content }, page.title());
        let device = self.device;
        if !browse {
            match page {
                Page::Play => {}
                Page::Online => {
                    panel::tabs(ui, l, &mut self.online_tab, device);
                }
                Page::Content => {
                    panel::tabs(ui, l, &mut self.content_tab, device);
                }
                Page::Settings => {
                    panel::tabs(ui, l, &mut self.settings_tab, device);
                }
                Page::Extras => {
                    panel::tabs(ui, l, &mut self.extras_tab, device);
                }
            }
        } else {
            let crumbs = self.browse_crumbs();
            if let Some(level) = panel::breadcrumbs(ui, l, page.title(), &crumbs) {
                self.browse_up_to(level);
            }
        }
        let (label, wide) = match page {
            Page::Play => return,
            Page::Online => (self.online_tab.label(), self.online_tab.wide()),
            Page::Content => (self.content_tab.label(), self.content_tab.wide()),
            Page::Settings => (self.settings_tab.label(), self.settings_tab.wide()),
            Page::Extras => (self.extras_tab.label(), self.extras_tab.wide()),
        };
        if page == Page::Online {
            self.poll_host(ui.ctx());
            self.host_script(ui.ctx());
        }
        details::begin(ui.ctx());
        let rect = if browse {
            l.browse_body
        } else if wide {
            l.body_wide
        } else {
            l.body
        };
        let id = if browse {
            match self.browse.project().map(|p| p.name.clone()) {
                Some(name) => format!("{}-browse-project-{name}", page.title()),
                None => format!("{}-browse-list", page.title()),
            }
        } else {
            format!("{}-{label}", page.title())
        };
        panel::body(ui, rect, &id, |ui| {
            if self.shows_settings_notes() {
                self.settings_notes(ui);
            }
            self.section(ui);
        });
        let offered = details::take(ui.ctx());
        if !wide && !browse {
            let detail = offered.unwrap_or_else(|| self.idle_detail());
            details::draw(ui, l.details, l.ppp, &detail);
        }
    }

    fn shows_settings_notes(&self) -> bool {
        match self.page {
            Page::Play => false,
            Page::Online | Page::Settings => true,
            Page::Content => self.content_tab == ContentTab::GameData,
            Page::Extras => self.extras_tab == ExtrasTab::Tools,
        }
    }

    fn section(&mut self, ui: &mut Ui) {
        match self.page {
            Page::Play => {}
            Page::Online => match self.online_tab {
                OnlineTab::Host => self.host_section(ui),
                OnlineTab::Profile => self.profile_section(ui),
            },
            Page::Content => match self.content_tab {
                ContentTab::Mods => self.mods_section(ui),
                ContentTab::Dlc => self.dlc_section(ui),
                ContentTab::TitleUpdate => self.tu_section(ui),
                ContentTab::GameData => self.game_data_section(ui),
            },
            Page::Settings => match self.settings_tab {
                SettingsTab::Display => self.display_section(ui),
                SettingsTab::Graphics => self.graphics_section(ui),
                SettingsTab::Audio => self.audio_section(ui),
                SettingsTab::Controls => self.controls_section(ui),
                SettingsTab::Game => self.game_section(ui),
            },
            Page::Extras => match self.extras_tab {
                ExtrasTab::Tools => self.tools_section(ui),
                ExtrasTab::Log => self.output_section(ui),
                ExtrasTab::Files => self.files_section(ui),
                ExtrasTab::Updates if self.updates.is_some() => self.channels_section(ui),
                ExtrasTab::Updates => self.update_section(ui),
                ExtrasTab::About => self.about_section(ui),
            },
        }
    }

    fn idle_detail(&self) -> Detail {
        let page = self.page;
        let (label, intro, options) = match page {
            Page::Play => return Detail::default(),
            Page::Online => match self.online_tab {
                OnlineTab::Host => ("HOST", host::INTRO, false),
                OnlineTab::Profile => ("PROFILE & LINKS", PROFILE_IDLE, true),
            },
            Page::Content => match self.content_tab {
                ContentTab::Mods => ("MODS", mods::INTRO, false),
                ContentTab::Dlc => ("DLC", game_data::DLC_INTRO, false),
                ContentTab::TitleUpdate => ("TITLE UPDATE", game_data::TU_INTRO, false),
                ContentTab::GameData => ("GAME DATA", game_data::INTRO, false),
            },
            Page::Settings => (self.settings_tab.label(), settings_idle(self.settings_tab), true),
            Page::Extras => match self.extras_tab {
                ExtrasTab::Updates if self.updates.is_some() => ("UPDATES", channels::INTRO, true),
                ExtrasTab::Updates => ("UPDATES", updates::intro(), false),
                tab => (tab.label(), TOOLS_IDLE, true),
            },
        };
        let detail = details::idle(label, intro);
        let detail = if options { detail.text(details::HOW) } else { detail };
        match (page, options) {
            (Page::Content, _) => detail,
            (Page::Extras, false) => detail,
            (Page::Extras, _) if self.extras_tab == ExtrasTab::Updates => detail.applies(channels::APPLIES),
            (Page::Online, _) if self.online_tab == OnlineTab::Profile => detail,
            _ => detail.applies(applies(page)),
        }
    }
}
