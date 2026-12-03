use serde::Deserialize;

use crate::id::{BASE_NAMESPACE, ContentId, Kind};
use crate::manifest::line_col;
use crate::material::Problem;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    Race,
    Trick,
    Freeride,
    Survive,
    Death,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Race, Mode::Trick, Mode::Freeride, Mode::Survive, Mode::Death];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Race => "race",
            Mode::Trick => "trick",
            Mode::Freeride => "freeride",
            Mode::Survive => "survive",
            Mode::Death => "death",
        }
    }

    pub fn event_type(self) -> ssx_rules::events::EventType {
        use ssx_rules::events::EventType;
        match self {
            Mode::Race => EventType::RaceClock,
            Mode::Trick => EventType::TrickScore,
            Mode::Freeride => EventType::FreeRide,
            Mode::Survive => EventType::SurviveToBottom,
            Mode::Death => EventType::SurviveToDeath,
        }
    }

    pub fn needs_finish(self) -> bool {
        self != Mode::Freeride
    }

    pub fn parse(s: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.name() == s)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intro {
    #[default]
    Spawn,
    Heli,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapToml {
    pub title: String,
    pub scene: String,
    pub base: Option<ContentId>,
    pub modes: Vec<Mode>,
    pub lighting: Option<ContentId>,
    pub sky: Option<ContentId>,
    pub postfx: Option<ContentId>,
    pub music: Option<ContentId>,
    pub time_limit_s: Option<f32>,
    pub intro: Intro,
    pub midground: Option<ContentId>,
    pub countdown: Option<Countdown>,
    /// Whether the race music's remix follows the rider's carving (its "Carve Amount", which pans the music left and
    /// right with the turns); `music_carve = false` keeps the music centred. On unless turned off.
    pub music_carve: bool,
    /// A start gate's two handles the riders hold through the countdown (`gate_handles`), each in its spawn's frame:
    /// metres to its left (x), up (y) and ahead (z) of the spawn. Drawn only: the riders' poses, not the ride.
    pub gate_handles: Option<[[f32; 3]; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Countdown {
    pub seconds: f32,
    pub tick_sound: Option<ContentId>,
    pub go_sound: Option<ContentId>,
    /// Pictures shown for the count (`countdown_images`): GO first, then 1, 2, 3 and on; a count with no picture is
    /// drawn as text.
    pub images: Vec<ContentId>,
}

impl MapToml {
    pub fn ids(&self) -> Vec<ContentId> {
        let ids = [&self.base, &self.lighting, &self.sky, &self.postfx, &self.music, &self.midground];
        let sounds = self.countdown.iter().flat_map(|c| [&c.tick_sound, &c.go_sound]);
        let images = self.countdown.iter().flat_map(|c| c.images.iter());
        ids.into_iter().chain(sounds).flatten().chain(images).cloned().collect()
    }
}

pub const MAX_TIME_LIMIT_S: f64 = 3_599.999;
pub const MAX_TITLE_CHARS: usize = 64;
pub const MAX_COUNTDOWN_S: f64 = 10.0;
pub const MAX_GATE_HANDLE_M: f64 = 3.0;
/// GO and one picture for each second of the longest countdown.
pub const MAX_COUNTDOWN_IMAGES: usize = MAX_COUNTDOWN_S as usize + 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawMapTable {
    pub(crate) title: Option<toml::Spanned<String>>,
    pub(crate) scene: Option<toml::Spanned<String>>,
    pub(crate) base: Option<toml::Spanned<String>>,
    pub(crate) modes: Option<toml::Spanned<Vec<toml::Spanned<String>>>>,
    pub(crate) lighting: Option<toml::Spanned<String>>,
    pub(crate) sky: Option<toml::Spanned<String>>,
    pub(crate) postfx: Option<toml::Spanned<String>>,
    pub(crate) music: Option<toml::Spanned<String>>,
    pub(crate) time_limit_s: Option<toml::Spanned<f64>>,
    pub(crate) intro: Option<toml::Spanned<String>>,
    pub(crate) midground: Option<toml::Spanned<String>>,
    pub(crate) countdown_s: Option<toml::Spanned<f64>>,
    pub(crate) countdown_sound: Option<toml::Spanned<String>>,
    pub(crate) go_sound: Option<toml::Spanned<String>>,
    pub(crate) countdown_images: Option<toml::Spanned<Vec<toml::Spanned<String>>>>,
    pub(crate) music_carve: Option<bool>,
    pub(crate) gate_handles: Option<toml::Spanned<Vec<[f64; 3]>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawMap {
    pub(crate) map: Option<toml::Spanned<RawMapTable>>,
}

fn id_of(
    s: &toml::Spanned<String>,
    kind: Kind,
    what: &str,
    at: &mut dyn FnMut(std::ops::Range<usize>, String),
) -> Option<ContentId> {
    match s.get_ref().parse::<ContentId>() {
        Ok(id) if id.kind() == kind => Some(id),
        Ok(id) => {
            at(s.span(), format!("{what}: {id} is not a {kind} id"));
            None
        }
        Err(e) => {
            at(s.span(), format!("{what}: {e}"));
            None
        }
    }
}

pub fn parse_toml(bytes: &[u8]) -> Result<MapToml, Vec<Problem>> {
    crate::package::parse_record_at(bytes).map_err(|p| vec![p])?;
    let text = std::str::from_utf8(bytes).map_err(|e| vec![(0, 0, format!("not UTF-8: {e}"))])?;
    let raw: RawMap = ::toml::from_str(text).map_err(|e| {
        let (line, column) = e.span().map_or((0, 0), |s| line_col(text, s.start));
        vec![(line, column, ssx_core::text::message(e.message()).into_string())]
    })?;
    let mut problems = Vec::new();
    let mut at = |span: std::ops::Range<usize>, m: String| {
        let (line, column) = line_col(text, span.start);
        problems.push((line, column, m));
    };
    let Some(table) = raw.map else {
        return Err(vec![(0, 0, "a map.toml has a [map] table".into())]);
    };
    let span = table.span();
    let m = table.into_inner();
    let title = match &m.title {
        Some(t)
            if (1..=MAX_TITLE_CHARS).contains(&t.get_ref().chars().count())
                && !t.get_ref().chars().any(char::is_control) =>
        {
            t.get_ref().clone()
        }
        Some(t) => {
            at(t.span(), format!("title: 1 to {MAX_TITLE_CHARS} characters, no control characters"));
            String::new()
        }
        None => {
            at(span.clone(), "the map has no title".into());
            String::new()
        }
    };
    let scene = match &m.scene {
        Some(s) => {
            let lower = s.get_ref().to_ascii_lowercase();
            if !(lower.ends_with(".glb") || lower.ends_with(".gltf")) {
                at(s.span(), "scene: a package path to a .glb or .gltf file".into());
            } else if let Err(e) = crate::path::check_package_path(s.get_ref(), false) {
                at(s.span(), format!("scene: {e}"));
            }
            s.get_ref().clone()
        }
        None => {
            at(span.clone(), "the map has no scene (a new track's world, or a layout's additions)".into());
            String::new()
        }
    };
    let base = m.base.as_ref().and_then(|b| {
        let id = id_of(b, Kind::Drop, "base", &mut at)?;
        if id.namespace() != BASE_NAMESPACE {
            at(b.span(), "base: a layout sits on a drop of the disc (ssx:drop/<ui_drop name>)".into());
            return None;
        }
        Some(id)
    });
    let mut modes = Vec::new();
    match &m.modes {
        Some(list) if !list.get_ref().is_empty() && list.get_ref().len() <= Mode::ALL.len() => {
            for s in list.get_ref() {
                match Mode::parse(s.get_ref()) {
                    Some(x) if !modes.contains(&x) => modes.push(x),
                    Some(_) => at(s.span(), format!("modes: {} twice", s.get_ref())),
                    None => at(s.span(), "modes: race, trick, survive, death or freeride".into()),
                }
            }
        }
        Some(list) => at(list.span(), "modes: one to five of race, trick, survive, death, freeride".into()),
        None => at(span.clone(), "the map names no modes (race, trick, survive, death, freeride)".into()),
    }
    let lighting = m.lighting.as_ref().and_then(|s| {
        let id = id_of(s, Kind::Lighting, "lighting", &mut at)?;
        if id.namespace() != BASE_NAMESPACE {
            at(s.span(), "lighting: a preset of the disc (ssx:lighting/<name>)".into());
            return None;
        }
        Some(id)
    });
    let sky = m.sky.as_ref().and_then(|s| id_of(s, Kind::Sky, "sky", &mut at));
    let postfx = m.postfx.as_ref().and_then(|s| {
        let id = id_of(s, Kind::Postfx, "postfx", &mut at)?;
        if id.namespace() != BASE_NAMESPACE {
            at(s.span(), "postfx: a preset of the disc (ssx:postfx/<name>)".into());
            return None;
        }
        Some(id)
    });
    let music = m.music.as_ref().and_then(|s| {
        let id = id_of(s, Kind::Music, "music", &mut at)?;
        if id.namespace() == BASE_NAMESPACE && !id.path().starts_with("licensed/") {
            at(s.span(), "music: a song of the disc (ssx:music/licensed/<id>) or a package's song or playlist".into());
            return None;
        }
        Some(id)
    });
    let time_limit_s = match &m.time_limit_s {
        Some(t) if t.get_ref().is_finite() && *t.get_ref() > 0.0 && *t.get_ref() <= MAX_TIME_LIMIT_S => {
            Some(*t.get_ref() as f32)
        }
        Some(t) => {
            at(t.span(), format!("time_limit_s: above 0, at most {MAX_TIME_LIMIT_S} (the event clock's ceiling)"));
            None
        }
        None => None,
    };
    let intro = match m.intro.as_ref().map(|s| (s.get_ref().as_str(), s.span())) {
        None | Some(("spawn", _)) => Intro::Spawn,
        Some(("heli", _)) => Intro::Heli,
        Some((_, span)) => {
            at(span, "intro: \"spawn\" or \"heli\"".into());
            Intro::Spawn
        }
    };
    if modes.contains(&Mode::Death) && intro != Intro::Heli && m.intro.as_ref().is_none_or(|s| s.get_ref() == "spawn") {
        let span = m.intro.as_ref().map_or_else(|| m.modes.as_ref().map_or(span.clone(), |l| l.span()), |s| s.span());
        at(
            span,
            "a death map starts in the helicopter (intro = \"heli\"): survive to death loops through the helicopter's \
             pickup at the finish"
                .into(),
        );
    }
    let midground = m.midground.as_ref().and_then(|s| {
        let id = id_of(s, Kind::Track, "midground", &mut at)?;
        if id.namespace() != BASE_NAMESPACE {
            at(s.span(), "midground: a track of the disc (ssx:track/<name>), whose mid-ground the map shows".into());
            return None;
        }
        if base.is_some() {
            at(s.span(), "midground: a layout shows its drop's mid-ground; only a new track names one".into());
            return None;
        }
        Some(id)
    });
    let countdown_seconds = match &m.countdown_s {
        Some(t) if t.get_ref().is_finite() && *t.get_ref() >= 1.0 && *t.get_ref() <= MAX_COUNTDOWN_S => {
            Some(*t.get_ref() as f32)
        }
        Some(t) => {
            at(t.span(), format!("countdown_s: 1 to {MAX_COUNTDOWN_S} seconds"));
            None
        }
        None => None,
    };
    let tick_sound = m.countdown_sound.as_ref().and_then(|s| id_of(s, Kind::Sound, "countdown_sound", &mut at));
    let go_sound = m.go_sound.as_ref().and_then(|s| id_of(s, Kind::Sound, "go_sound", &mut at));
    if m.countdown_s.is_none()
        && let Some(s) = m.countdown_sound.as_ref().or(m.go_sound.as_ref())
    {
        at(s.span(), "countdown_sound and go_sound play with a countdown: set countdown_s".into());
    }
    let mut images = Vec::new();
    if let Some(list) = &m.countdown_images {
        if m.countdown_s.is_none() {
            at(list.span(), "countdown_images show with a countdown: set countdown_s".into());
        } else if list.get_ref().len() > MAX_COUNTDOWN_IMAGES {
            at(list.span(), format!("countdown_images: at most {MAX_COUNTDOWN_IMAGES} (GO, then 1, 2, 3 and on)"));
        } else {
            images =
                list.get_ref().iter().filter_map(|s| id_of(s, Kind::Texture, "countdown_images", &mut at)).collect();
        }
    }
    if intro == Intro::Heli
        && let Some(t) = &m.countdown_s
    {
        at(t.span(), "countdown_s: a map starting in the helicopter has the drop, not a countdown".into());
    }
    let countdown = countdown_seconds.map(|seconds| Countdown { seconds, tick_sound, go_sound, images });
    let gate_handles = m.gate_handles.as_ref().and_then(|h| {
        let ok = h.get_ref().len() == 2
            && h.get_ref().iter().flatten().all(|v| v.is_finite() && v.abs() <= MAX_GATE_HANDLE_M);
        if !ok {
            at(
                h.span(),
                format!("gate_handles: two [left, up, ahead] points within {MAX_GATE_HANDLE_M} m of the spawn"),
            );
            return None;
        }
        if countdown.is_none() {
            at(h.span(), "gate_handles: the riders hold a gate through a countdown: set countdown_s".into());
            return None;
        }
        let p = |k: usize| h.get_ref()[k].map(|v| v as f32);
        Some([p(0), p(1)])
    });
    if problems.is_empty() {
        Ok(MapToml {
            title,
            scene,
            base,
            modes,
            lighting,
            sky,
            postfx,
            music,
            time_limit_s,
            intro,
            midground,
            countdown,
            music_carve: m.music_carve.unwrap_or(true),
            gate_handles,
        })
    } else {
        problems.sort();
        Err(problems)
    }
}

pub fn from_table(table: &::toml::Table) -> Result<MapToml, Vec<Problem>> {
    let text = ::toml::to_string(table).map_err(|e| vec![(0, 0, format!("the record cannot be written: {e}"))])?;
    parse_toml(text.as_bytes())
}
