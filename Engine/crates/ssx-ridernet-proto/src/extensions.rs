// PORT(choice): the port's transport carries the client's extensions as a request header on every request, beside its
// build (`build::HEADER`), so a service answers each request for what the client that sent it reads; a request without
// it reads none (a client from before the header). Tokens the service does not know are passed over, so a newer client
// talks to an older service. The console had no extensions: its vocabulary was the build's.
pub const HEADER: &str = "ridernet-extensions";
pub const MAX_TOKENS: usize = 16;
pub const MAX_TOKEN_BYTES: usize = 32;
pub const MAX_HEADER_BYTES: usize = MAX_TOKENS * (MAX_TOKEN_BYTES + 1) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Extension {
    LiveEventRemoved,
    PublicEvents,
    EventChat,
    GlobalChat,
    ChatRiders,
    EmptyPictures,
    EveryDrop,
}

impl Extension {
    pub const ALL: [Self; 7] = [
        Self::LiveEventRemoved,
        Self::PublicEvents,
        Self::EventChat,
        Self::GlobalChat,
        Self::ChatRiders,
        Self::EmptyPictures,
        Self::EveryDrop,
    ];

    pub const fn token(self) -> &'static str {
        match self {
            Self::LiveEventRemoved => "live_event_removed",
            Self::PublicEvents => "public_events",
            Self::EventChat => "event_chat",
            Self::GlobalChat => "global_chat",
            Self::ChatRiders => "chat_riders",
            Self::EmptyPictures => "empty_pictures",
            Self::EveryDrop => "every_drop",
        }
    }

    pub const fn bit(self) -> u32 {
        match self {
            Self::LiveEventRemoved => 1,
            Self::PublicEvents => 2,
            Self::EventChat => 4,
            Self::GlobalChat => 8,
            Self::ChatRiders => 16,
            Self::EmptyPictures => 32,
            Self::EveryDrop => 64,
        }
    }

    pub fn of_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.token() == token)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Extensions(u32);

impl Extensions {
    pub const NONE: Self = Self(0);

    pub const fn all() -> Self {
        let mut bits = 0;
        let mut i = 0;
        while i < Extension::ALL.len() {
            bits |= Extension::ALL[i].bit();
            i += 1;
        }
        Self(bits)
    }

    pub const fn with(self, extension: Extension) -> Self {
        Self(self.0 | extension.bit())
    }

    pub const fn without(self, extension: Extension) -> Self {
        Self(self.0 & !extension.bit())
    }

    pub const fn has(self, extension: Extension) -> bool {
        self.0 & extension.bit() != 0
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & Self::all().0)
    }

    pub fn header(self) -> Option<String> {
        let tokens: Vec<&str> = Extension::ALL.into_iter().filter(|e| self.has(*e)).map(Extension::token).collect();
        (!tokens.is_empty()).then(|| tokens.join(","))
    }

    pub fn from_header(values: &[&[u8]]) -> Result<Self, &'static str> {
        let value = match values {
            [] => return Ok(Self::NONE),
            [value] => *value,
            _ => return Err("more than one extensions header"),
        };
        if value.is_empty() || value.len() > MAX_HEADER_BYTES {
            return Err("not a list of extensions");
        }
        let text = std::str::from_utf8(value).map_err(|_| "not a list of extensions")?;
        let mut seen: Vec<&str> = Vec::new();
        let mut known = Self::NONE;
        for token in text.split(',') {
            let well_formed = !token.is_empty()
                && token.len() <= MAX_TOKEN_BYTES
                && token.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !well_formed {
                return Err("not a list of extensions");
            }
            if seen.contains(&token) {
                return Err("an extension named twice");
            }
            if seen.len() == MAX_TOKENS {
                return Err("too many extensions");
            }
            seen.push(token);
            if let Some(extension) = Extension::of_token(token) {
                known = known.with(extension);
            }
        }
        Ok(known)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ports_client_round_trips_its_header() {
        assert_eq!(Extensions::NONE.header(), None);
        let all = Extensions::all();
        assert!(Extension::ALL.into_iter().all(|e| all.has(e)));
        assert_eq!(
            all.header().as_deref(),
            Some("live_event_removed,public_events,event_chat,global_chat,chat_riders,empty_pictures,every_drop")
        );
        let since_15 = [Extension::ChatRiders, Extension::EmptyPictures, Extension::EveryDrop];
        let build_15 = since_15.into_iter().fold(all, Extensions::without);
        assert_eq!(build_15.header().as_deref(), Some("live_event_removed,public_events,event_chat,global_chat"));
        assert_eq!(since_15.into_iter().fold(build_15, Extensions::with), all);
        assert_eq!(since_15.into_iter().fold(build_15, Extensions::without), build_15);
        let bits: Vec<u32> = Extension::ALL.into_iter().map(Extension::bit).collect();
        assert_eq!(bits, [1, 2, 4, 8, 16, 32, 64], "each its own");
        let before =
            Extensions::from_header(&[b"live_event_removed,public_events"]).expect("a client from before the chat");
        assert!(!before.has(Extension::EventChat));
        assert_eq!(
            Extensions::from_header(&[b"live_event_removed,public_events,event_chat,global_chat"]),
            Ok(build_15),
            "a client from before the riders, the empty pictures and the events on every drop"
        );
        let value = all.header().expect("a header");
        assert_eq!(Extensions::from_header(&[value.as_bytes()]), Ok(all));
        assert_eq!(Extensions::from_header(&[]), Ok(Extensions::NONE));
        assert_eq!(Extensions::from_bits(all.bits() | 0x8000_0000), all, "an unknown bit passed over");
    }

    #[test]
    fn unknown_tokens_are_passed_over_and_malformed_headers_refused() {
        let later = b"newer_thing,live_event_removed,x9";
        assert_eq!(Extensions::from_header(&[later]), Ok(Extensions::NONE.with(Extension::LiveEventRemoved)));
        assert_eq!(Extensions::from_header(&[b"newer_thing"]), Ok(Extensions::NONE));
        for bad in [
            &b""[..],
            b",",
            b"live_event_removed,",
            b" live_event_removed",
            b"live_event_removed, x",
            b"Live_event_removed",
            b"a-b",
            b"\xff",
            b"live_event_removed,live_event_removed",
        ] {
            assert!(Extensions::from_header(&[bad]).is_err(), "{bad:?}");
        }
        let long = "a".repeat(MAX_TOKEN_BYTES + 1);
        assert!(Extensions::from_header(&[long.as_bytes()]).is_err());
        let many: Vec<String> = (0..=MAX_TOKENS).map(|i| format!("t{i}")).collect();
        assert_eq!(Extensions::from_header(&[many.join(",").as_bytes()]), Err("too many extensions"));
        let most: Vec<String> = (0..MAX_TOKENS).map(|i| format!("t{i}")).collect();
        assert_eq!(Extensions::from_header(&[most.join(",").as_bytes()]), Ok(Extensions::NONE));
        assert!(Extensions::from_header(&[b"live_event_removed", b"live_event_removed"]).is_err());
    }
}
