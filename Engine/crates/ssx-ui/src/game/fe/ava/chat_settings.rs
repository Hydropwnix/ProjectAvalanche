pub trait Choice: Copy + PartialEq + Sized + 'static {
    const MEMBER: &'static str;
    const ALL: &'static [(Self, &'static str, &'static str)];

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|x| x.0 == self).map_or("", |x| x.1)
    }

    fn text_key(self) -> &'static str {
        Self::ALL.iter().find(|x| x.0 == self).map_or("", |x| x.2)
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|x| x.1 == name).map(|x| x.0)
    }

    fn step(self, next: bool) -> Self {
        let (n, at) = (Self::ALL.len(), Self::ALL.iter().position(|x| x.0 == self).unwrap_or(0));
        Self::ALL[if next { at + 1 } else { at + n - 1 } % n].0
    }
}

// PORT(choice): the PC keyboard's line at the chat's foot by default (the player pressed a key of it), or the port's
// on-screen keyboard; a pad always gets the on-screen one, a pad has no keys. The console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Typing {
    #[default]
    PcKeyboard,
    OnScreen,
}

impl Choice for Typing {
    const MEMBER: &'static str = "chat_typing";
    const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::PcKeyboard, "PcKeyboard", "TXT_AVA_OPT_CHAT_TYPING_PC"),
        (Self::OnScreen, "OnScreen", "TXT_AVA_OPT_CHAT_TYPING_SCREEN"),
    ];
}

// PORT(choice): 80 % by default: over pure white snow white text then has a contrast of 10:1 and the chat's colours
// 5.6:1 and more (4.5:1 is the rule for text); 60 % and 100 % for a player who wants to see more, or read better
// (Destiny 2 has five steps, Minecraft a slider). The console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    Light,
    #[default]
    Normal,
    Solid,
}

impl Background {
    pub fn percent(self) -> u8 {
        match self {
            Self::Light => 60,
            Self::Normal => 80,
            Self::Solid => 100,
        }
    }
}

impl Choice for Background {
    const MEMBER: &'static str = "chat_background";
    const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::Light, "Percent60", "TXT_AVA_OPT_CHAT_BACKGROUND_60"),
        (Self::Normal, "Percent80", "TXT_AVA_OPT_CHAT_BACKGROUND_80"),
        (Self::Solid, "Percent100", "TXT_AVA_OPT_CHAT_BACKGROUND_100"),
    ];
}

// PORT(choice): Normal is DIN Engschrift 20 on the 1280 x 720 stage, the disc's own body size (28 pixels from ascender
// to descender in a 1920 x 1080 picture); smaller 18, the smallest text of the game's screens; larger 24, 30 and 36
// (Microsoft's guideline asks for text that scales to 200 %). The console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
    VeryLarge,
    Largest,
}

impl TextSize {
    pub fn points(self) -> u8 {
        match self {
            Self::Small => 18,
            Self::Normal => 20,
            Self::Large => 24,
            Self::VeryLarge => 30,
            Self::Largest => 36,
        }
    }
}

impl Choice for TextSize {
    const MEMBER: &'static str = "chat_text_size";
    const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::Small, "Small", "TXT_AVA_OPT_CHAT_SIZE_SMALL"),
        (Self::Normal, "Normal", "TXT_AVA_OPT_CHAT_SIZE_NORMAL"),
        (Self::Large, "Large", "TXT_AVA_OPT_CHAT_SIZE_LARGE"),
        (Self::VeryLarge, "VeryLarge", "TXT_AVA_OPT_CHAT_SIZE_VERY_LARGE"),
        (Self::Largest, "Largest", "TXT_AVA_OPT_CHAT_SIZE_LARGEST"),
    ];
}

// PORT(choice): 10 s by default: long enough for a glance after a landing; other games' chats keep a line from 3 s
// (Minecraft) to 15 s (Microsoft's example), Source games 12 s. The console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineTime {
    Seconds5,
    #[default]
    Seconds10,
    Seconds15,
    Always,
}

impl LineTime {
    pub fn seconds(self) -> f64 {
        match self {
            Self::Seconds5 => 5.0,
            Self::Seconds10 => 10.0,
            Self::Seconds15 => 15.0,
            Self::Always => f64::INFINITY,
        }
    }
}

impl Choice for LineTime {
    const MEMBER: &'static str = "chat_line_time";
    const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::Seconds5, "Seconds5", "TXT_AVA_OPT_CHAT_TIME_5"),
        (Self::Seconds10, "Seconds10", "TXT_AVA_OPT_CHAT_TIME_10"),
        (Self::Seconds15, "Seconds15", "TXT_AVA_OPT_CHAT_TIME_15"),
        (Self::Always, "Always", "TXT_AVA_OPT_CHAT_TIME_ALWAYS"),
    ];
}

// PORT(choice): none by default: over a ride the player reads the riders beside them; the open chat has every channel.
// Overwatch and Rocket League keep a match's chat to the match too. The console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RideLines {
    #[default]
    Off,
    Friends,
    All,
}

impl Choice for RideLines {
    const MEMBER: &'static str = "chat_ride_lines";
    const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::Off, "Off", "TXT_AVA_OPT_CHAT_RIDE_OFF"),
        (Self::Friends, "Friends", "TXT_AVA_OPT_CHAT_RIDE_FRIENDS"),
        (Self::All, "All", "TXT_AVA_OPT_CHAT_RIDE_ALL"),
    ];
}

// PORT(choice): friends only by default, so a stranger reaches a player through the Global room alone, where the
// moderation's reports and everyone else are; everyone, or nobody, as the player sets it. The console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhispersFrom {
    #[default]
    Friends,
    Everyone,
    Off,
}

#[cfg(feature = "net")]
impl From<WhispersFrom> for ssx_ridernet_proto::social::Whispers {
    fn from(from: WhispersFrom) -> Self {
        match from {
            WhispersFrom::Friends => Self::Friends,
            WhispersFrom::Everyone => Self::Everyone,
            WhispersFrom::Off => Self::Off,
        }
    }
}

impl Choice for WhispersFrom {
    const MEMBER: &'static str = "chat_whispers";
    const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::Friends, "Friends", "TXT_AVA_OPT_CHAT_WHISPERS_FRIENDS"),
        (Self::Everyone, "Everyone", "TXT_AVA_OPT_CHAT_WHISPERS_EVERYONE"),
        (Self::Off, "Off", "TXT_AVA_OPT_CHAT_WHISPERS_OFF"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatSettings {
    pub typing: Typing,
    pub background: Background,
    pub text_size: TextSize,
    pub line_time: LineTime,
    pub global: bool,
    // PORT(choice): shown by default, and each player's own switch, on this screen alone (the service sends them as
    // before). Off, the cards other players share with everyone are nowhere: not in the open chat, over a ride or over
    // a closed menu, not counted as unread, not offered by Quick Join, not in the list of messages. An event sent to the
    // player alone or to the sender's friends stays, and so does the player's own card, which says that it went out. A
    // card is kept while it is hidden, so switching the option on brings it back as it stands then. The console had no
    // text chat.
    pub shared_events: bool,
    // PORT(choice): shown by default, and each player's own switch, on this screen alone: off, the number of the riders
    // and their list stay. A line is kept while it is hidden, as the events are. The console had no text chat.
    pub joins: bool,
    pub ride_lines: RideLines,
    pub whispers: WhispersFrom,
    pub times: bool,
    // PORT(choice): on by default, as World of Warcraft's and Overwatch's chats have it, and each player's own switch.
    // The console had no text chat.
    pub word_filter: bool,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            typing: Typing::default(),
            background: Background::default(),
            text_size: TextSize::default(),
            line_time: LineTime::default(),
            global: true,
            shared_events: true,
            joins: true,
            ride_lines: RideLines::default(),
            whispers: WhispersFrom::default(),
            times: false,
            word_filter: true,
        }
    }
}
