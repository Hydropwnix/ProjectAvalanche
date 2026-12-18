use anyhow::{Context, Result};
use serde_json::Value as Json;
use ssx_content::ui::flow::patch::{self, Patch, Replaced};
use ssx_content::ui::flow::{caps, json};

#[derive(Clone, Debug)]
pub struct Overlay(pub Patch);

impl Overlay {
    pub fn parse(text: &str) -> Result<Overlay> {
        let root = json::read(text.as_bytes(), &caps::NAV_PATCH, json::Read::Strict)
            .map_err(anyhow::Error::msg)
            .context("the nav overlay")?
            .root;
        Ok(Overlay(patch::port(&root).map_err(anyhow::Error::msg)?))
    }

    pub fn apply(&self, root: &Json) -> Result<Json> {
        self.0.apply(root, ssx_content::PORT_NAMESPACE, &mut Replaced::new()).map_err(anyhow::Error::msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart() -> Json {
        serde_json::json!({"name": "root", "type": "parallel", "states": [
            {"name": "main", "initial": {"targets": ["A"]}, "states": [
                {"name": "A", "transitions": [{"event": "go_b", "targets": ["B"]}]},
                {"name": "B"}
            ]}
        ]})
    }

    #[test]
    fn states_and_transitions_are_added() {
        let o = Overlay::parse(
            r#"{"format": 1,
                "states": [{"parent": "main", "state": {"name": "C", "onEnter": [["loadView", ["c"]]]}}],
                "transitions": [{"state": "main", "transition": {"event": "go_c", "targets": ["C"]}}]}"#,
        )
        .unwrap();
        let j = o.apply(&chart()).unwrap();
        let mut nav = crate::game::nav::Nav::from_json(&j).unwrap();
        while nav.next_action().is_some() {
            nav.complete();
        }
        nav.raise("go_c");
        assert_eq!(nav.next_action().map(|a| a.to_string()), Some("loadView(c)".into()));
        nav.complete();
        assert!(nav.is_active("C"));
    }

    #[test]
    fn the_disc_states_are_only_extended() {
        let dup = r#"{"format": 1, "states": [{"parent": "main", "state": {"name": "A"}}]}"#;
        assert!(Overlay::parse(dup).unwrap().apply(&chart()).is_err());
        let taken = r#"{"format": 1, "transitions": [{"state": "A", "transition": {"event": "go_b", "targets": []}}]}"#;
        assert!(Overlay::parse(taken).unwrap().apply(&chart()).is_err());
        let missing = r#"{"format": 1, "transitions": [{"state": "Z", "transition": {"event": "x"}}]}"#;
        assert!(Overlay::parse(missing).unwrap().apply(&chart()).is_err());
        assert!(Overlay::parse(r#"{"format": 1, "extra": 1}"#).is_err());
        assert!(Overlay::parse(r#"{"format": 2}"#).is_err());
    }

    fn disc_shape(start: &str) -> Json {
        serde_json::json!({"name": "root", "type": "parallel", "states": [
            {"name": "main", "initial": {"targets": [start]}, "states": [
                {"name": "BootFlow", "states": [{"name": "bootlogo"}]},
                {"name": "ActivityFeedEnabled", "states": [
                    {"name": "MainFrontEndGlobe", "states": [{"name": "FrontEndGlobe", "states": [
                        {"name": "MenuHub"},
                        {"name": "Equipment", "initial": {"targets": ["EquipmentUser"]}, "states": [
                            {"name": "EquipmentUser", "transitions": [
                                {"event": "go_to_equipment_inventory", "targets": ["EquipmentInventory"]}
                            ]},
                            {"name": "EquipmentInventory"}
                        ]}
                    ]}]},
                    {"name": "MainActivityFeed", "states": [{"name": "ActivityFeed", "states": [{"name": "ActivityFeedClosed"}]}]}
                ]},
                {"name": "EquipmentLoading"},
                {"name": "Gameplay", "states": [
                    {"name": "HUDLoaded", "states": [{"name": "HUD", "transitions": [
                        {"event": "go_to_quit_stage", "targets": ["QuitStaging"]}
                    ]}, {"name": "PauseMenu"}, {"name": "InGameSettingsMenu"}]},
                    {"name": "HUDUnloaded", "states": [{"name": "QuitStaging"}]}
                ]}
            ]},
            toggled("finishmessage", "finishmessage", "hud_finishmessage"),
            toggled("nisprompt", "nisprompt", "hud_nisprompt"),
            toggled("hintpanel", "hint", "hint"),
            toggled("hudmeters", "hudmeters", "hud_hudmeters")
        ]})
    }

    fn toggled(region: &str, name: &str, view: &str) -> Json {
        let (on, off) = (format!("{name}_on"), format!("{name}_off"));
        serde_json::json!({"name": region, "initial": {"targets": [off]}, "states": [
            {"name": on, "onEnter": [["loadView", [view]]], "onExit": [["unloadView", [view]]],
                "transitions": [{"event": format!("{name}_disable"), "targets": [off]}]},
            {"name": off, "transitions": [{"event": format!("{name}_enable"), "targets": [on]}]}
        ]})
    }

    fn settle(nav: &mut crate::game::nav::Nav) {
        while nav.next_action().is_some() {
            nav.complete();
        }
    }

    #[test]
    fn the_maps_page_is_reached_from_a_quit_a_refused_load_and_the_hub() {
        let text = super::super::read_text(
            &super::super::files::PortFiles,
            &format!("{}nav/overlay.json", super::super::ROOT),
        )
        .unwrap();
        let overlay = Overlay::parse(&text).unwrap();
        for (start, before) in [("HUD", Some("go_to_quit_stage")), ("EquipmentLoading", None), ("MenuHub", None)] {
            let mut nav = crate::game::nav::Nav::from_json(&overlay.apply(&disc_shape(start)).unwrap()).unwrap();
            settle(&mut nav);
            if let Some(e) = before {
                nav.raise(e);
                settle(&mut nav);
                assert!(nav.is_active("QuitStaging"));
            }
            nav.raise("go_to_ava_maps");
            settle(&mut nav);
            assert!(nav.is_active("AvaMaps") && nav.is_active("FrontEndGlobe"), "from {start}");
            assert!(!nav.is_active("Gameplay") && !nav.is_active("EquipmentLoading"), "from {start}");
        }
    }

    #[test]
    fn the_maps_page_goes_to_the_equipment_screen_and_back() {
        let text = super::super::read_text(
            &super::super::files::PortFiles,
            &format!("{}nav/overlay.json", super::super::ROOT),
        )
        .unwrap();
        let overlay = Overlay::parse(&text).unwrap();
        for inventory in [false, true] {
            let mut nav = crate::game::nav::Nav::from_json(&overlay.apply(&disc_shape("MenuHub")).unwrap()).unwrap();
            settle(&mut nav);
            nav.raise("go_to_ava_maps");
            settle(&mut nav);
            nav.raise("go_to_equipment");
            settle(&mut nav);
            assert!(nav.is_active("EquipmentUser") && !nav.is_active("AvaMaps"));
            if inventory {
                nav.raise("go_to_equipment_inventory");
                settle(&mut nav);
                assert!(nav.is_active("EquipmentInventory"));
            }
            nav.raise("go_to_ava_maps");
            settle(&mut nav);
            assert!(nav.is_active("AvaMaps") && !nav.is_active("Equipment"), "inventory {inventory}");
        }
    }

    #[test]
    fn the_hud_layout_screen_loads_its_examples_and_leaves_the_rest() {
        use crate::game::fe::ava::hud_layout::{CLOSE_PAUSE, OPEN_PAUSE};
        let text = super::super::read_text(
            &super::super::files::PortFiles,
            &format!("{}nav/overlay.json", super::super::ROOT),
        )
        .unwrap();
        let overlay = Overlay::parse(&text).unwrap();
        let run = |nav: &mut crate::game::nav::Nav, event: &str| {
            nav.raise(event);
            let mut got = Vec::new();
            while let Some(a) = nav.next_action() {
                got.push(a.to_string());
                nav.complete();
            }
            got
        };
        let mut nav =
            crate::game::nav::Nav::from_json(&overlay.apply(&disc_shape("InGameSettingsMenu")).unwrap()).unwrap();
        settle(&mut nav);
        run(&mut nav, "nisprompt_enable");
        let opened = run(&mut nav, OPEN_PAUSE);
        assert!(nav.is_active("AvaHudLayoutPause") && !nav.is_active("InGameSettingsMenu"));
        for view in ["avahudlayoutpause", "hud_hudmeters", "hud_finishmessage", "hint"] {
            assert!(opened.contains(&format!("loadView({view})")), "{view}: {opened:?}");
        }
        assert!(!opened.iter().any(|a| a.contains("hud_nisprompt")), "{opened:?}");
        assert!(
            nav.is_active("finishmessage_example") && nav.is_active("hint_example") && nav.is_active("nisprompt_on")
        );
        let finish = run(&mut nav, "finishmessage_enable");
        assert_eq!(finish, ["unloadView(hud_finishmessage)", "loadView(hud_finishmessage)"]);
        let closed = run(&mut nav, CLOSE_PAUSE);
        assert!(nav.is_active("InGameSettingsMenu"));
        assert!(
            closed.contains(&"unloadView(hint)".to_string())
                && closed.contains(&"unloadView(hud_hudmeters)".to_string())
        );
        assert!(!closed.iter().any(|a| a.contains("nisprompt") || a.contains("finishmessage")), "{closed:?}");
        assert!(nav.is_active("finishmessage_on") && nav.is_active("nisprompt_on") && nav.is_active("hint_off"));
    }

    #[test]
    fn a_lost_levels_message_comes_up_over_any_screen_and_its_ok_goes_on() {
        let files = super::super::files::PortFiles;
        let pop = super::super::read_text(&files, &format!("{}popups/ava_level_lost.pop", super::super::ROOT)).unwrap();
        let def = crate::game::fe::popup::parse("ava_level_lost", &pop).unwrap();
        assert!(def.use_override, "the reason is the body");
        assert_eq!(def.buttons, [("TXT_OK".to_string(), "ava_level_lost_ok".to_string())]);
        let text = super::super::read_text(&files, &format!("{}nav/overlay.json", super::super::ROOT)).unwrap();
        let overlay = Overlay::parse(&text).unwrap();
        for start in ["EquipmentLoading", "MenuHub", "bootlogo"] {
            let mut nav = crate::game::nav::Nav::from_json(&overlay.apply(&disc_shape(start)).unwrap()).unwrap();
            settle(&mut nav);
            nav.raise(crate::game::fe::level_lost::MESSAGE);
            assert_eq!(nav.next_action().map(|a| a.to_string()), Some("pushPopup(ava_level_lost)".into()), "{start}");
            nav.complete();
            settle(&mut nav);
            nav.raise("ava_level_lost_ok");
            let mut got = Vec::new();
            while let Some(a) = nav.next_action() {
                got.push(a.to_string());
                nav.complete();
            }
            let ok = format!("{}()", crate::game::fe::level_lost::MESSAGE_OK);
            assert_eq!(got, ["popPopup(ava_level_lost)".to_string(), ok], "{start}");
            assert!(nav.is_active(start), "{start}");
        }
    }
}
