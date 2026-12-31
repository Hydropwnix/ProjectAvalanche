//! The port's own flow files (`Engine/assets/fe/`, served to the UI at `ava/fe/…` by `ssx_ui::game::port`): its view
//! models, data definitions, popups, nav overlays, the providers it adds to the disc's view models and its built
//! views' layouts. Compiled in here
//! as well so `mod check` knows the port's names a package may use (`ssx_ui`'s own list is held to this one by its
//! tests). Port feature, not in the original.

/// One file: its path below `Engine/assets/fe/`, its text, whether only the `net` feature's game has it.
pub type PortFile = (&'static str, &'static str, bool);

macro_rules! port_flow {
    ($($net:literal $path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../../../../assets/fe/", $path)), $net)),*]
    };
}

pub const FILES: &[PortFile] = port_flow![
    false "views/ava_keyboard.json",
    false "views/ava_hub.json",
    false "views/ava_maps.json",
    false "views/ava_events.json",
    false "views/ava_feedevents.json",
    false "views/ava_shareevent.json",
    false "views/ava_options.json",
    false "views/ava_modmenu.json",
    false "viewmodels/avamodmenu.vm",
    false "viewmodels/avamodmenupause.vm",
    false "views/ava_hudlayout.json",
    false "viewmodels/avahudlayout.vm",
    false "viewmodels/avahudlayoutpause.vm",
    false "viewmodels/datadefinitions/avahudlayout.dd",
    false "viewmodels/avakeyboard.vm",
    false "viewmodels/avahub.vm",
    false "viewmodels/avamaps.vm",
    false "viewmodels/avaevents.vm",
    false "viewmodels/avafeedevents.vm",
    false "viewmodels/avashareevent.vm",
    false "viewmodels/avacredits.vm",
    false "viewmodels/avaoptions.vm",
    false "viewmodels/avaoptionspage.vm",
    false "viewmodels/avaoptionsgame.vm",
    false "viewmodels/avaoptionscalibration.vm",
    false "viewmodels/extensions.json",
    false "viewmodels/datadefinitions/avamodmenu.dd",
    false "viewmodels/datadefinitions/avamodspause.dd",
    false "viewmodels/datadefinitions/avaphotopause.dd",
    false "viewmodels/datadefinitions/avaspectatepause.dd",
    false "popups/ava_spectate_confirm.pop",
    false "popups/ava_spectate_message.pop",
    false "viewmodels/datadefinitions/avascreenback.dd",
    false "views/ava_quitback.json",
    false "viewmodels/avaquitback.vm",
    false "viewmodels/datadefinitions/avakeyboard.dd",
    false "viewmodels/datadefinitions/avahub.dd",
    false "viewmodels/datadefinitions/avamaps.dd",
    false "viewmodels/datadefinitions/avaevents.dd",
    false "viewmodels/datadefinitions/avafeedevents.dd",
    false "viewmodels/datadefinitions/avashareevent.dd",
    false "viewmodels/datadefinitions/avamainmenu.dd",
    false "viewmodels/datadefinitions/avacredits.dd",
    false "viewmodels/datadefinitions/avaoptions.dd",
    false "popups/ava_mods_confirm.pop",
    false "popups/ava_mods_message.pop",
    false "popups/ava_mods_notice.pop",
    false "popups/ava_exit.pop",
    false "popups/ava_options_reset.pop",
    false "popups/ava_net_message.pop",
    false "popups/ava_maps_message.pop",
    false "popups/ava_level_lost.pop",
    false "popups/ava_settings_broken.pop",
    false "popups/ava_settings_newer.pop",
    false "popups/ava_hud_settings_broken.pop",
    false "popups/ava_hud_settings_newer.pop",
    // the game's RiderNet sign-in at the offline gate (rnglue1)
    false "popups/ava_ridernet_signin.pop",
    false "popups/ava_ridernet_wait.pop",
    false "popups/ava_ridernet_message.pop",
    // a suspended RiderNet account's popup (rnmod1)
    false "popups/ava_ridernet_account.pop",
    // RiderNet's friends on the friends screen (rnfriends2)
    false "popups/ava_friends_card_friend.pop",
    false "popups/ava_friends_card_pending.pop",
    false "popups/ava_friends_card_sent.pop",
    false "popups/ava_friends_card_potential.pop",
    false "popups/ava_friends_message.pop",
    // a ride in a withdrawn custom event: its message (rnwithdrawtell1)
    false "popups/ava_event_removed.pop",
    // a live event joined from outside its screens (rnjoin1)
    false "popups/ava_join_confirm.pop",
    false "popups/ava_join_message.pop",
    false "nav/overlay.json",
    true "viewmodels/avaserverbrowser.vm",
    true "viewmodels/avabrowserfilters.vm",
    true "viewmodels/avaplayers.vm",
    true "viewmodels/avachat.vm",
    true "viewmodels/avachatentry.vm",
    true "viewmodels/avastandings.vm",
    true "viewmodels/avaquickchat.vm",
    true "viewmodels/extensions_net.json",
    true "viewmodels/datadefinitions/avaserverbrowser.dd",
    true "viewmodels/datadefinitions/avabrowserfilters.dd",
    true "viewmodels/datadefinitions/avaplayers.dd",
    true "viewmodels/datadefinitions/avachat.dd",
    true "viewmodels/datadefinitions/avastandings.dd",
    true "viewmodels/datadefinitions/avaquickchat.dd",
    true "viewmodels/datadefinitions/avapausemenu.dd",
    true "popups/ava_connecting.pop",
    true "popups/ava_downloading.pop",
    true "popups/ava_browser_message.pop",
    true "popups/ava_link_confirm.pop",
    true "popups/ava_options_message.pop",
    true "popups/ava_name_refused.pop",
    true "popups/ava_name_settings_broken.pop",
    true "popups/ava_name_settings_newer.pop",
    true "popups/ava_leave_server.pop",
    true "nav/overlay_net.json",
    true "views/ava_browser.json",
    true "views/ava_players.json",
    true "views/ava_chat.json",
    true "views/ava_chat_entry.json",
    true "views/ava_standings.json",
    true "views/ava_quickchat.json",
];

/// Whether `id` is one of the port's flow files a package may replace: a view model, a data definition or a popup
/// (`ava:ui/popups/ava_exit`); the port's nav overlays and view-model extensions are its own mechanism, not content.
pub fn has(id: &crate::id::ContentId) -> bool {
    id.namespace() == crate::id::PORT_NAMESPACE
        && id.kind() == crate::id::Kind::Ui
        && FILES.iter().any(|(path, _, _)| {
            path.rsplit_once('.').is_some_and(|(stem, ext)| matches!(ext, "vm" | "dd" | "pop") && stem == id.path())
        })
}
