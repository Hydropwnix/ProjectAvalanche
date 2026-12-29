use crate::game::loc::Localization;

// PORT(choice): three, so that a line stays within the two rows a line of the chat has over a ride; four when a fourth
// would be the only one counted. The console had no text chat, and its texts name one friend who entered an event
// (TXT_FRIEND_JOINED_LIVE_EVENT_BODY).
const NAMES: usize = 3;
// PORT(choice): two, three when a third would be the only one counted: a heat's words are longer than an event's, and
// at the largest text of the chat (36 points) a third name with the count needs a third row in five of the six
// languages, which a ride does not show. A heat has five others at most (`ssx_ridernet_proto::heat::MAX_MEMBERS`).
const HEAT_NAMES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Alone,
    Here,
    Joined,
    Left,
}

impl What {
    pub fn is_there(self) -> bool {
        matches!(self, What::Alone | What::Here)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub what: What,
    pub named: Vec<(String, [u8; 8])>,
    pub more: u32,
    // PORT(choice): a heat's lines say "your heat": a rider who entered the event and then the player's heat is told of
    // twice, and with one text for both the chat read "buddy joined", "No other riders are here right now", "buddy
    // joined". The word for a heat is title update 3.02's own in each language ("Heat Timer", "Temps manche",
    // "Lauf-Timer", …); of a rider and a heat it has no text, nor has the disc: the console had no text chat.
    pub heat: bool,
}

fn texts(what: What, all: usize, heat: bool) -> &'static str {
    let [here, of_heat] = match (what, all) {
        (What::Alone, _) => ["TXT_AVA_RIDERS_NOBODY", "TXT_AVA_RIDERS_HEAT_NOBODY"],
        (What::Here, _) => ["TXT_AVA_RIDERS_ALREADY", "TXT_AVA_RIDERS_HEAT_ALREADY"],
        (What::Joined, 1) => ["TXT_AVA_RIDERS_JOINED", "TXT_AVA_RIDERS_HEAT_JOINED"],
        (What::Joined, _) => ["TXT_AVA_RIDERS_JOINED_MANY", "TXT_AVA_RIDERS_HEAT_JOINED_MANY"],
        (What::Left, 1) => ["TXT_AVA_RIDERS_LEFT", "TXT_AVA_RIDERS_HEAT_LEFT"],
        (What::Left, _) => ["TXT_AVA_RIDERS_LEFT_MANY", "TXT_AVA_RIDERS_HEAT_LEFT_MANY"],
    };
    if heat { of_heat } else { here }
}

impl Said {
    pub fn new(what: What, named: Vec<(String, [u8; 8])>, more: u32) -> Self {
        let alone = what == What::Here && named.is_empty() && more == 0;
        let what = if alone { What::Alone } else { what };
        Self { what, named, more, heat: false }
    }

    pub fn of_heat(self, heat: bool) -> Self {
        Self { heat, ..self }
    }

    pub fn tells(&self, hidden: impl Fn(&[u8; 8]) -> bool) -> bool {
        self.what == What::Alone || self.named.iter().any(|(_, key)| !hidden(key))
    }

    pub fn leave_out(&mut self, hidden: impl Fn(&[u8; 8]) -> bool) {
        self.named.retain(|(_, key)| !hidden(key));
    }

    pub fn text(&self, loc: &mut Localization) -> Option<String> {
        if self.what == What::Alone {
            return Some(loc.text(texts(self.what, 0, self.heat)));
        }
        let names: Vec<&str> = self.named.iter().map(|(name, _)| &**name).collect();
        let more = usize::try_from(self.more).unwrap_or(usize::MAX);
        let all = names.len().saturating_add(more);
        let most = if self.heat { HEAT_NAMES } else { NAMES };
        let said = names.len().min(if all == most + 1 { all } else { most });
        let (last, before) = names.get(..said)?.split_last()?;
        let list = match (before.join(&loc.text("TXT_AVA_RIDERS_COMMA")), all - said) {
            (before, 0) if before.is_empty() => (*last).to_string(),
            (before, 0) => loc.format("TXT_AVA_RIDERS_AND", &[&before, last]),
            (_, rest) => {
                let named = names[..said].join(&loc.text("TXT_AVA_RIDERS_COMMA"));
                let key = if rest == 1 { "TXT_AVA_RIDERS_AND_ONE" } else { "TXT_AVA_RIDERS_AND_MORE" };
                loc.format(key, &[&named, &rest.to_string()])
            }
        };
        Some(loc.format(texts(self.what, all, self.heat), &[&list]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::loc::Language;

    fn loc() -> Localization {
        let mut loc = Localization::empty(Language::English);
        for (key, text) in [
            ("TXT_AVA_RIDERS_NOBODY", "nobody"),
            ("TXT_AVA_RIDERS_COMMA", ", "),
            ("TXT_AVA_RIDERS_AND", "%1s and %2s"),
            ("TXT_AVA_RIDERS_AND_ONE", "%1s and one more"),
            ("TXT_AVA_RIDERS_AND_MORE", "%1s and %2s more"),
            ("TXT_AVA_RIDERS_ALREADY", "here: %1s"),
            ("TXT_AVA_RIDERS_JOINED", "%1s has joined"),
            ("TXT_AVA_RIDERS_JOINED_MANY", "%1s have joined"),
            ("TXT_AVA_RIDERS_LEFT", "%1s has left"),
            ("TXT_AVA_RIDERS_LEFT_MANY", "%1s have left"),
            ("TXT_AVA_RIDERS_HEAT_NOBODY", "nobody in the heat"),
            ("TXT_AVA_RIDERS_HEAT_ALREADY", "in the heat: %1s"),
            ("TXT_AVA_RIDERS_HEAT_JOINED", "%1s has joined the heat"),
            ("TXT_AVA_RIDERS_HEAT_JOINED_MANY", "%1s have joined the heat"),
            ("TXT_AVA_RIDERS_HEAT_LEFT", "%1s has left the heat"),
            ("TXT_AVA_RIDERS_HEAT_LEFT_MANY", "%1s have left the heat"),
        ] {
            loc.add_port_string(key, text).expect("a free key");
        }
        loc
    }

    fn said(what: What, names: &[&str], more: u32) -> Said {
        let named = names.iter().map(|n| ((*n).to_string(), [n.as_bytes()[0]; 8])).collect();
        Said::new(what, named, more)
    }

    #[test]
    fn a_line_says_three_names_and_counts_the_rest() {
        let mut loc = loc();
        for (names, more, text) in [
            (&["a"][..], 0, "a has joined"),
            (&["a", "b"], 0, "a and b have joined"),
            (&["a", "b", "c"], 0, "a, b and c have joined"),
            (&["a", "b", "c", "d"], 0, "a, b, c and d have joined"),
            (&["a", "b", "c", "d", "e"], 0, "a, b, c and 2 more have joined"),
            (&["a", "b", "c", "d", "e"], 7, "a, b, c and 9 more have joined"),
            (&["%2s", "%1s"], 0, "%2s and %1s have joined"),
        ] {
            assert_eq!(said(What::Joined, names, more).text(&mut loc).as_deref(), Some(text));
        }
        assert_eq!(said(What::Left, &["a"], 0).text(&mut loc).as_deref(), Some("a has left"));
        assert_eq!(said(What::Here, &["a", "b"], 0).text(&mut loc).as_deref(), Some("here: a and b"));
        assert_eq!(said(What::Here, &[], 0).text(&mut loc).as_deref(), Some("nobody"));
    }

    #[test]
    fn a_heat_has_its_own_texts() {
        let mut loc = loc();
        for (what, names, event, heat) in [
            (What::Here, &[][..], "nobody", "nobody in the heat"),
            (What::Here, &["a"], "here: a", "in the heat: a"),
            (What::Joined, &["a"], "a has joined", "a has joined the heat"),
            (What::Joined, &["a", "b"], "a and b have joined", "a and b have joined the heat"),
            (What::Left, &["a"], "a has left", "a has left the heat"),
            (What::Left, &["a", "b"], "a and b have left", "a and b have left the heat"),
            (What::Here, &["a", "b", "c"], "here: a, b and c", "in the heat: a, b and c"),
            (What::Here, &["a", "b", "c", "d", "e"], "here: a, b, c and 2 more", "in the heat: a, b and 3 more"),
        ] {
            let mut text = |heat| said(what, names, 0).of_heat(heat).text(&mut loc);
            assert_eq!((text(false).as_deref(), text(true).as_deref()), (Some(event), Some(heat)));
        }
    }

    #[test]
    fn a_muted_player_is_left_out_of_the_line() {
        let mut loc = loc();
        let muted = |key: &[u8; 8]| key[0] == b'b';
        let mut shown = |mut line: Said| {
            let tells = line.tells(muted);
            line.leave_out(muted);
            (tells, line.text(&mut loc))
        };
        assert_eq!(shown(said(What::Joined, &["a", "b"], 0)), (true, Some("a has joined".into())));
        for what in [What::Here, What::Joined, What::Left] {
            assert_eq!(shown(said(what, &["b"], 0)), (false, None));
        }
        assert_eq!(shown(said(What::Here, &[], 0)), (true, Some("nobody".into())), "alone is told");
        let left = said(What::Left, &["a", "b", "c", "d", "e"], 1);
        assert_eq!(shown(left), (true, Some("a, c, d and 2 more have left".into())));
    }
}
