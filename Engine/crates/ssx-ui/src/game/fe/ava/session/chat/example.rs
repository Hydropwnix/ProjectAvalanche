use super::channels::Channel;
use super::rows::{Row, time_of_day};
use super::{By, Foot, IDLE_ROWS, PadKey, QUICK_KEYS, Shown};
use crate::game::fe::FeEnv;
use crate::game::fe::ava::chat_settings::ChatSettings;
use crate::game::fe::ava::name_prompt::USER_GAMERTAG;

const LINES: [(&str, Channel); IDLE_ROWS] = [
    ("Kaori", Channel::Event),
    ("PowderMountainMaster", Channel::Global),
    ("Griff", Channel::Friends),
    ("Elise", Channel::Event),
];
const LONG: usize = 240;

// PORT(choice): on the HUD layout screen the chat shows four lines of two rows each and the line that names its keys, the
// most it draws over a ride; the texts are the quick chat's, which every language has. The console had no text chat and
// its HUD no layout screen.
pub(super) fn shown(env: &mut FeEnv, settings: ChatSettings, key: PadKey) -> Shown {
    let quick: Vec<String> = QUICK_KEYS.iter().map(|k| env.loc.text(k)).collect();
    let own = Some(env.values.str(USER_GAMERTAG)).filter(|n| !n.trim().is_empty()).map(str::to_string);
    let time = if settings.times { time_of_day(0.0) } else { String::new() };
    let row = |(k, &(name, channel)): (usize, &(&str, Channel))| {
        let mine = k + 1 == LINES.len();
        let mut text = String::new();
        for line in quick.iter().cycle().skip(2 * k).take(LONG) {
            if text.chars().count() >= LONG {
                break;
            }
            text = if text.is_empty() { line.clone() } else { format!("{text} \u{b7} {line}") };
        }
        Row {
            id: None,
            name: own.clone().filter(|_| mine).unwrap_or_else(|| name.to_string()),
            text,
            channel: Some(channel),
            by: if mine { By::Own } else { By::Player([0; 8]) },
            alpha: 100,
            time: time.clone(),
            card: None,
            riders: None,
        }
    };
    Shown { rows: LINES.iter().enumerate().map(row).collect(), foot: Foot::Hint(key), settings, ..Shown::default() }
}
