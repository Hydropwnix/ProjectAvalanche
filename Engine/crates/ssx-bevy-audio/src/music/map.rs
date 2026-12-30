use ssx_audio::content::AudioContent;
use ssx_audio::musicbox::opener::{MapSong, OpenerChoice};
use ssx_content::ContentId;
use ssx_content::audio::opener::Marks;
use ssx_content::map::{MusicDraw, MusicPlay};

use super::*;

pub struct MapMusic<'a> {
    pub map: Option<&'a ContentId>,
    pub music: Option<&'a ContentId>,
    pub play: MusicPlay,
    pub draw: Option<MusicDraw>,
    pub event_type: i64,
}

pub fn load_map_level(
    big_root: Option<&Path>,
    m: &MapMusic<'_>,
    song_flags: &SongSwitches,
    openers: Option<Marks>,
) -> Option<MusicLevel> {
    let mode = std::env::var("SSX_MUSIC").unwrap_or_default().to_ascii_lowercase();
    if matches!(mode.as_str(), "off" | "0" | "false") {
        return None;
    }
    let Some(big_root) = big_root else {
        ssx_core::eprintln!("warning: music unavailable: no extracted archive root");
        return None;
    };
    let volume = std::env::var("SSX_MUSIC_VOLUME").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32).clamp(0.0, 1.0);
    match load(big_root, m, song_flags, openers) {
        Ok((engine, script, label, remix_type, scope, race)) => {
            let verbose = std::env::var("SSX_MUSIC_LOG").is_ok_and(|v| v == "1");
            Some(MusicLevel { engine, script, label, remix_type, volume, verbose, scope, race })
        }
        Err(e) => {
            ssx_core::eprintln!("warning: music unavailable: {e:#}");
            None
        }
    }
}

fn draw_of(draw: Option<MusicDraw>, kind: i32) -> Option<RaceType> {
    match draw {
        Some(MusicDraw::RaceIt) => Some(RaceType::RaceIt),
        Some(MusicDraw::TrickIt) => Some(RaceType::TrickIt),
        Some(MusicDraw::SurviveIt) => Some(RaceType::SurviveIt),
        Some(MusicDraw::None) => None,
        None => RaceType::from_event(0, kind),
    }
}

fn load(
    big_root: &Path,
    m: &MapMusic<'_>,
    song_flags: &SongSwitches,
    openers: Option<Marks>,
) -> anyhow::Result<Loaded> {
    let scope = AudioScope::Level { drop: None };
    let plan = ssx_assets::content::GameContent::of(big_root).music_plan(&scope);
    let mut mb = MusicBox::load(big_root)?;
    mb.apply_switches(song_flags);
    if !plan.music.is_empty() {
        mb.add_packages(&plan.music);
    }
    let event_type = m.event_type;
    let kind = u32::try_from(event_type).map_or(6, ssx_audio::sfx_game::event_kind);
    let race = draw_of(m.draw, kind);
    let remix_type = ssx_audio::sfx_game::race_event_type(kind);
    let drawn = |race: Option<RaceType>| match race {
        Some(r) => format!("the licensed soundtrack ({r:?})"),
        None => "no music (no draw)".to_string(),
    };
    let rule = match m.play {
        MusicPlay::Opener(rule) => Some(rule),
        MusicPlay::Loop => None,
    };
    let map_song = m.music.zip(m.map).zip(rule).map(|((music, map), rule)| MapSong {
        map: map.clone(),
        rule,
        music: music.clone(),
    });
    let named = m.music.filter(|_| rule.is_none()).map(|id| (id, mb.songs_of_entry(id)));
    let (engine, label) = match named {
        Some((id, Ok(ids))) => {
            let n = ids.len();
            (LicensedMusic::new(mb, Playlist { ids, next: 0 }), format!("the map's music {id} ({n} songs, looped)"))
        }
        named => {
            if let Some((id, Err(why))) = named {
                ssx_core::eprintln!("warning: the map's music {id} does not play ({why}); {}", drawn(race));
            }
            let opening = map_song.is_some() || !mb.package.openers.is_empty();
            let lm = match race {
                Some(r) => LicensedMusic::game(mb, r),
                None if opening && openers.is_some() => LicensedMusic::game_without_draw(mb),
                None => LicensedMusic::new(mb, Playlist { ids: Vec::new(), next: 0 }),
            };
            let lm = match openers {
                Some(marks) => lm.with_opener(OpenerChoice { marks, map: map_song.clone() }, race),
                None => lm,
            };
            let first = map_song
                .as_ref()
                .map_or(String::new(), |s| format!("the map's music {} first ({}), then ", s.music, s.rule.name()));
            (lm, format!("{first}{} (a map's event type {event_type}: kind {kind})", drawn(race)))
        }
    };
    Ok((Engine::Licensed(Box::new(engine)), None, label, remix_type, scope, race))
}
