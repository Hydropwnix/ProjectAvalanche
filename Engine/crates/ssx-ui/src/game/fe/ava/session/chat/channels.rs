#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Server,
    Event,
    Heat,
    Global,
    Friends,
    Whisper,
}

impl Channel {
    pub fn is_ride(self) -> bool {
        matches!(self, Channel::Server | Channel::Event | Channel::Heat)
    }

    // PORT(choice): one name, "Ride", for the server's, the event's and the heat's chat: to the player each is the chat
    // of the ride they are in, and there is only one of them at a time. The console had no text chat.
    pub fn name_key(self) -> &'static str {
        match self {
            Channel::Server | Channel::Event | Channel::Heat => "TXT_AVA_CHANNEL_RIDE",
            Channel::Global => "TXT_AVA_CHANNEL_GLOBAL",
            Channel::Friends => "TXT_AVA_CHANNEL_FRIENDS",
            Channel::Whisper => "TXT_AVA_CHANNEL_WHISPER",
        }
    }

    // PORT(choice): Global orange, friends green, whispers violet, beside the ride's cyan: on a strip of #061722 at
    // 80 % over white snow each has a contrast above 5.6:1, and the tag's word says the same as its colour. The console
    // had no text chat.
    pub fn colour(self) -> &'static str {
        match self {
            Channel::Server | Channel::Event | Channel::Heat => "#8af2f9",
            Channel::Global => "#ffb870",
            Channel::Friends => "#8fe39a",
            Channel::Whisper => "#d9b3ff",
        }
    }

    pub fn bar(self) -> &'static str {
        match self {
            Channel::Server | Channel::Event | Channel::Heat => "mcRide",
            Channel::Global => "mcGlobal",
            Channel::Friends => "mcFriends",
            Channel::Whisper => "mcWhisper",
        }
    }

    pub fn is_ridernet(self) -> bool {
        self != Channel::Server
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offered {
    pub channel: Channel,
    pub enabled: Option<bool>,
    pub hold_until: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channels {
    offered: Vec<Offered>,
    current: usize,
}

impl Channels {
    pub fn offer(&mut self, channels: &[Channel]) -> bool {
        if self.offered.iter().map(|o| o.channel).eq(channels.iter().copied()) {
            return false;
        }
        let was = self.current().map(|o| o.channel);
        let state = |c: Channel| self.get(c).copied().unwrap_or(Offered { channel: c, enabled: None, hold_until: 0.0 });
        self.offered = channels.iter().map(|&c| state(c)).collect();
        self.current = self.offered.iter().position(|o| Some(o.channel) == was).unwrap_or(0);
        true
    }

    pub fn current(&self) -> Option<&Offered> {
        self.offered.get(self.current)
    }

    pub fn get(&self, channel: Channel) -> Option<&Offered> {
        self.offered.iter().find(|o| o.channel == channel)
    }

    pub fn get_mut(&mut self, channel: Channel) -> Option<&mut Offered> {
        self.offered.iter_mut().find(|o| o.channel == channel)
    }

    pub fn several(&self) -> bool {
        self.offered.len() > 1
    }

    pub fn tabs(&self) -> Vec<(Channel, bool)> {
        if !self.several() {
            return Vec::new();
        }
        self.offered.iter().enumerate().map(|(k, o)| (o.channel, k == self.current)).collect()
    }

    pub fn switch(&mut self, next: bool) {
        if let n @ 1.. = self.offered.len() {
            self.current = (self.current + if next { 1 } else { n - 1 }) % n;
        }
    }

    pub fn select(&mut self, channel: Channel) -> bool {
        let at = self.offered.iter().position(|o| o.channel == channel);
        self.current = at.unwrap_or(self.current);
        at.is_some()
    }

    pub fn first(&mut self) {
        self.current = 0;
    }
}
