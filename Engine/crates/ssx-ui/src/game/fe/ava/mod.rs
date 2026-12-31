//! The providers of the port's own screens (`crate::game::port`): the Project Avalanche menu, its Options, the credits
//! with the port's lines, the on-screen keyboard, the server browser (with the `net` feature only). Reached only
//! through the port's view models, which exist only when a host enables the port's front-end layer. Port feature, not
//! in the original (`Docs/architecture/multiplayer.md` §10).

#[cfg(feature = "net")]
pub mod browser;
pub mod credits;
pub mod events;
pub mod files;
pub mod hub;
// the HUD layout screen (hudlayout1, from PR #166)
pub mod hud_layout;
// the Project Avalanche intro instead of the start screen's wait (paintro1)
pub mod intro;
pub mod keyboard;
// maps (M8b)
pub mod maps;
// the packages' menus (modding API level 2)
pub mod mods;
#[cfg(feature = "net")]
pub mod name_prompt;
pub mod options;
// the photo camera (modcam1)
pub mod chat_settings;
pub mod photo;
pub mod port_settings;
// the profile the game plays (round prof1)
pub mod profile;
// signing in to RiderNet from the game (rnglue1)
pub mod ridernet;
// resources (net6)
#[cfg(feature = "net")]
pub mod resource_settings;
#[cfg(feature = "net")]
pub mod session;
pub mod settings_writer;
// RiderNet's chat outside the events' rooms (rnglobalchat1)
#[cfg(feature = "net")]
pub mod social;
// the pause menu's Spectate and Ride of the online modes
pub mod spectate;

/// The providers' state.
#[derive(Default)]
pub struct Ava {
    pub keyboard: keyboard::Keyboard,
    pub hub: hub::Hub,
    /// The Project Avalanche intro, the game's first picture, over the boot (`intro`).
    pub intro: intro::Intro,
    pub options: options::Options,
    /// The profile the game plays: its name and the lease that holds it (`profile`).
    pub profile: profile::PlayerProfile,
    /// The first start's name prompt (`name_prompt`).
    #[cfg(feature = "net")]
    pub name_prompt: name_prompt::NamePrompt,
    /// The player name confirmed this start (the Options' Player Name, the name prompt): what the profile shows and a
    /// join sends before the file's (`name_prompt::join_name`).
    #[cfg(feature = "net")]
    pub confirmed_name: Option<String>,
    /// A confirmed name the profile does not show yet (`USER_gamertag`, written at the FE update's end).
    #[cfg(feature = "net")]
    pub profile_name_due: bool,
    // maps (M8b)
    pub maps: maps::Maps,
    /// RiderNet's Events page (`events`).
    pub events: events::Events,
    /// The game's sign-in to RiderNet at the offline gate (`ridernet`).
    pub ridernet: ridernet::SignInFlow,
    /// The HUD layout screen and the layout the HUD is drawn with (`hud_layout`).
    pub hud: hud_layout::HudEditor,
    /// The packages' menus (`mods`).
    pub mods: mods::Mods,
    /// The photo camera of an offline ride's pause (`photo`).
    pub photo: photo::Photo,
    #[cfg(feature = "net")]
    pub browser: browser::Browser,
    /// The browser's filters page's copy (`browser::filters`).
    #[cfg(feature = "net")]
    pub filters: browser::filters::Page,
    /// A network session's in-level screens: the pause menu's items, the Players screen, the chat (`session`).
    #[cfg(feature = "net")]
    pub session: session::Session,
    /// The list of riders and runs a spectator picks from, while it is open (`session::standings`).
    #[cfg(feature = "net")]
    pub standings: session::standings::Shown,
    /// RiderNet's chat outside the events' rooms: the Global room, the friends, whispers, blocks (`social`).
    #[cfg(feature = "net")]
    pub social: social::Social,
    /// The pause menu's change between riding and watching (`spectate`).
    pub spectate: spectate::Spectate,
    /// The port's credits (`credits.json`) and the shipped programs' third-party packages (`third_party.json`), read
    /// when the port's layer is enabled.
    pub credits: Vec<credits::Section>,
    pub third_party: credits::ThirdPartyList,
    /// The characters the disc's fonts (both regions' libraries) and the packages' fonts draw (set when the port's views
    /// register); [`shown`] adds the shipped set's.
    pub glyphs: Option<std::collections::BTreeSet<char>>,
}

/// A paged list's window for its scroll bar (`crate::author::ScrollBarDef`'s `window`): the rows the list has and the
/// first one shown, as the disc's paged list gives its own (`activityfeedtracklisting`: `numTotalSongs`).
pub fn window_object(cx: &mut crate::avm1::Ctx, total: usize, first: usize) -> crate::avm1::value::Value {
    use crate::avm1::value::Value;
    let o = Value::Object(cx.new_object());
    let _ = cx.set_member(&o, "total", Value::Number(total as f64));
    let _ = cx.set_member(&o, "first", Value::Number(first as f64));
    o
}

/// The name the profile shows (`USER_gamertag`, UI 0x22B: the dock, the HUD's boards, the player's own records; the
/// sign-in writes it): the player name a join sends (`name_prompt::join_name`); without the `net` feature the
/// profile's name, else the default.
pub fn profile_name(fe: &crate::game::fe::FrontEnd) -> String {
    #[cfg(feature = "net")]
    return name_prompt::join_name(fe);
    #[cfg(not(feature = "net"))]
    {
        fe.ava.profile.name(None).unwrap_or_else(|| port_settings::DEFAULT_PLAYER_NAME.to_string())
    }
}

/// A text as a text field shows it, as its own isolate (`text::isolate`, `Docs/architecture/content.md` §28.5: its
/// directions can never reorder the text round it): the characters the fonts draw — the disc's and the packages'
/// (`Ava::glyphs`) and the shipped set's (`fallback`); printable ASCII before the views registered — any other as `?`;
/// `<`, `>`, `&` as `?` too, so that no text from a server or a file can be read as markup by an HTML field (the
/// popups' bodies); the control and format characters the core rule escapes (`ssx_core::text::is_hidden`: the
/// bidirectional controls among them) and the isolate marks themselves as `?`.
pub fn shown(text: &str, glyphs: Option<&std::collections::BTreeSet<char>>) -> String {
    let plain: String = text.chars().map(|c| if matches!(c, '<' | '>' | '&') { '?' } else { c }).collect();
    spoken(&plain, glyphs)
}

/// [`shown`] for a text its view escapes itself (the chat's lines, `port::feed`): `<`, `>` and `&` stay.
pub fn spoken(text: &str, glyphs: Option<&std::collections::BTreeSet<char>>) -> String {
    let body: String = text
        .chars()
        .map(|c| match c {
            c if c.is_control() || ssx_core::text::is_hidden(c) || crate::text::isolate::is_mark(c) => '?',
            c if glyphs.map_or(c.is_ascii_graphic() || c == ' ', |g| g.contains(&c) || crate::fallback::draws(c)) => c,
            _ => '?',
        })
        .collect();
    crate::text::isolate::wrap(&body)
}

/// `text` as a field shows it: at most `max` characters (a longer one cut, ending in `...`), the fonts' glyphs
/// ([`shown`]). The maps page's texts and, behind the wire's own caps, the session's names and chat lines.
pub fn bounded(text: &str, max: usize, glyphs: Option<&std::collections::BTreeSet<char>>) -> String {
    shown(&cut(text, max), glyphs)
}

/// `text` at most `max` characters, a longer one cut and ending in `...` ([`bounded`] before the glyphs).
pub fn cut(text: &str, max: usize) -> String {
    match text.chars().nth(max) {
        Some(_) => text.chars().take(max.saturating_sub(3)).chain("...".chars()).collect(),
        None => text.to_string(),
    }
}
