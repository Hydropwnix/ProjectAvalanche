use bevy::clipboard::ClipboardError;
use bevy::prelude::{info, warn};
use ssx_ui::game::fe::ava::keyboard::{MAX_LEN, TextInput};

use super::{Asked, SystemClipboard};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) enum Typed {
    Input(TextInput),
    Paste,
}

// PORT(choice): the keys typed after Ctrl+V wait for the clipboard's text, 2 s at most, so Enter right after it sends the
// pasted text and no key overtakes it; Ctrl+V again meanwhile is the same wish. The console had no text entry on a
// keyboard and no clipboard.
#[derive(Default)]
pub(in super::super) struct Pasting {
    asked: Option<Asked<String>>,
    after: Vec<TextInput>,
}

impl Pasting {
    pub fn frame(&mut self, clipboard: &mut SystemClipboard, typed: Vec<Typed>) -> Vec<TextInput> {
        let mut out = Vec::new();
        for press in typed {
            match press {
                Typed::Paste if self.asked.is_none() => self.asked = Some(clipboard.text()),
                Typed::Paste => {}
                Typed::Input(input) if self.asked.is_none() => out.push(input),
                Typed::Input(input) => self.after.push(input),
            }
        }
        let Some(answer) = self.asked.as_mut().and_then(Asked::poll) else { return out };
        self.asked = None;
        match answer {
            Ok(text) => out.extend(pasted(&text)),
            Err(ClipboardError::ContentNotAvailable) => info!("shell: Ctrl+V: the clipboard has no text"),
            Err(e) => warn!("shell: Ctrl+V: the clipboard: {e}"),
        }
        out.append(&mut self.after);
        out
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }
}

fn pasted(text: &str) -> Vec<TextInput> {
    text.chars().filter(|c| !c.is_control()).take(MAX_LEN).map(TextInput::Char).collect()
}

#[cfg(test)]
mod tests;
