use bevy::prelude::*;
use ssx_script::host::game::GameFrame;
use ssx_script::host::game::ui::provider::{ProviderEvent, ProviderFrame, ProviderOrder};
use ssx_ui::game::GameUi;
use ssx_ui::game::scripted::ScriptEvent;

use super::super::screen::{to_bridge, to_net};

#[derive(Default)]
pub(in crate::script) struct Providers {
    orders: Vec<ProviderOrder>,
    cleared: bool,
    frame: ProviderFrame,
}

impl Providers {
    pub(in crate::script) fn take(&mut self, orders: &mut Vec<ProviderOrder>) {
        self.orders.append(orders);
    }

    pub(in crate::script) fn clear(&mut self) {
        self.orders.clear();
        self.frame = ProviderFrame::default();
        self.cleared = true;
    }

    pub(in crate::script) fn fill(&mut self, f: &mut GameFrame) {
        let events = std::mem::take(&mut self.frame.events);
        f.ui.providers = ProviderFrame { events, active: self.frame.active.clone() };
    }

    pub(in crate::script) fn run(&mut self, ui: &mut GameUi) {
        if std::mem::take(&mut self.cleared) {
            ui.script_providers_cleared();
        }
        for o in self.orders.drain(..) {
            let (provider, what, r) = match o {
                ProviderOrder::Register { provider, package } => {
                    let r = ui.script_provider_registered(&provider, &package);
                    (provider, "provider", r)
                }
                ProviderOrder::End { provider } => {
                    ui.script_provider_ended(&provider);
                    continue;
                }
                ProviderOrder::Publish { provider, dp, value } => {
                    let r = to_bridge(&value, 0).and_then(|v| ui.script_publish(&provider, &dp, v));
                    (provider, "publish", r.map_err(|why| format!("{dp}: {why}")))
                }
                ProviderOrder::Raise { provider, event } => {
                    let r = ui.script_raise(&provider, &event);
                    (provider, "raise", r.map_err(|why| format!("{event}: {why}")))
                }
            };
            if let Err(why) = r {
                let line = format!("mods: {provider}: ui.{what} refused by the game: {why}");
                info!("{}", ssx_core::text::Text::new(line));
            }
        }
        for e in ui.take_script_events() {
            self.frame.events.push(match e {
                ScriptEvent::Activate { provider, view_model } => ProviderEvent::Activate { provider, view_model },
                ScriptEvent::Deactivate { provider, view_model } => ProviderEvent::Deactivate { provider, view_model },
                ScriptEvent::Action { provider, action, value, datum } => {
                    ProviderEvent::Action { provider, action, value: to_net(value), datum }
                }
            });
        }
        self.frame.active = ui.script_providers_active();
    }
}
