use ssx_assets::musicbox::opener;
use ssx_content::audio::opener::{Day, Marks, mark};
use ssx_content::profile_state::ModState;

pub fn today() -> Day {
    if let Ok(v) = std::env::var("SSX_OPENER_DAY") {
        match Day::parse(v.trim()) {
            Some(d) => return d,
            None => ssx_core::eprintln!("warning: SSX_OPENER_DAY={v:?} is no day (YYYY-MM-DD); the PC's day is taken"),
        }
    }
    // PORT(choice): the `day` rule's day is the PC's local calendar date (chrono's `Local`: the TZ variable or the
    // system's zone on Unix, the time zone settings on Windows), read once per level's load; the console's MusicBox
    // has no opener.
    use chrono::Datelike;
    let now = chrono::Local::now().date_naive();
    let (y, m, d) = (u16::try_from(now.year()).ok(), u8::try_from(now.month()).ok(), u8::try_from(now.day()).ok());
    y.zip(m).zip(d).and_then(|((y, m), d)| Day::new(y, m, d)).unwrap_or_else(|| {
        ssx_core::eprintln!("warning: the PC's date {now} is outside the years 1 to 9999; 0001-01-01 is taken");
        Day::MIN
    })
}

pub fn marks(state: &ModState) -> Marks {
    Marks::read(state, today(), opener::session_openers())
}

pub fn mark_profile(state: &mut ModState, started: &[opener::Opener]) -> Vec<String> {
    started
        .iter()
        .map(|o| match mark(state, &o.key, o.rule, o.day) {
            true => format!("music: opener {} ({}) marked on {}", o.key, o.rule.name(), o.day),
            false => format!(
                "music: WARNING: opener {} ({}) not marked: the profile's state of mod content is at its caps",
                o.key,
                o.rule.name()
            ),
        })
        .collect()
}
