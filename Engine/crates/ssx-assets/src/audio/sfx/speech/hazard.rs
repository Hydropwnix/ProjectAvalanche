use ssx_formats::attrib::fnv1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    Upcoming,
    Entered,
    Exited,
}

impl Advice {
    pub fn from_event(hash: u32) -> Option<Self> {
        match hash {
            h if h == fnv1(b"adviseOfupcoming") => Some(Self::Upcoming),
            h if h == fnv1(b"adviseOfEntered") => Some(Self::Entered),
            h if h == fnv1(b"adviseOfExited") => Some(Self::Exited),
            _ => None,
        }
    }

    pub fn trigger(self) -> &'static str {
        match self {
            Self::Upcoming => "trigger_HAZARD_UPCOMING",
            Self::Entered => "trigger_HAZARD_ENTERED",
            Self::Exited => "trigger_HAZARD_EXITED",
        }
    }
}

type Row = (&'static [u8], i32, i32);

const UPCOMING: [Row; 19] = [
    (b"audUPkicker", 1, 1),
    (b"audUPjumpdeath", 2, 2),
    (b"audUPfork", 4, 4),
    (b"audUPforkleft", 8, 0x10),
    (b"audUPforkright", 0x10, 8),
    (b"audUPwallmouth", 0x8_0000, 0x8_0000),
    (b"audUPwallride", 0x4_0000, 0x4_0000),
    (b"audUPhelijump", 0x20, 0x20),
    (b"audUPhelijumpend", 0x40, 0x40),
    (b"audUPice", 0x80, 0x80),
    (b"audUPridgeboth", 0x100, 0x100),
    (b"audUPridgeleft", 0x200, 0x400),
    (b"audUPridgeright", 0x400, 0x200),
    (b"audUProck", 0x2_0000, 0x2_0000),
    (b"audUPtrees", 0x800, 0x800),
    (b"audUPtunnelbyleft", 0x1000, 0x1000),
    (b"audUPtunnelbyright", 0x2000, 0x2000),
    (b"audUPtunnel", 0x4000, 0x4000),
    (b"audUPwingsuit", 0x8000, 0x8000),
];

const ENTERED: [Row; 19] = [
    (b"audINkicker", 1, 1),
    (b"audINjumpdeath", 2, 2),
    (b"audINfork", 4, 4),
    (b"audINforkleft", 8, 0x10),
    (b"audINforkright", 0x10, 8),
    (b"audINwallmouth", 0x8_0000, 0x8_0000),
    (b"audINwallride", 0x4_0000, 0x4_0000),
    (b"audINheligrab", 0x20, 0x20),
    (b"audINheligrabend", 0x40, 0x40),
    (b"audINice", 0x80, 0x80),
    (b"audINridgeboth", 0x100, 0x100),
    (b"audINridgeleft", 0x200, 0x400),
    (b"audINridgeright", 0x400, 0x200),
    (b"audINrock", 0x2_0000, 0x2_0000),
    (b"audINtrees", 0x800, 0x800),
    (b"audINtunnelbyleft", 0x1000, 0x1000),
    (b"audINtunnelbyright", 0x2000, 0x2000),
    (b"audINtunnel", 0x4000, 0x4000),
    (b"audINwingsuit", 0x8000, 0x8000),
];

const EXITED: [Row; 14] = [
    (b"audEXjumpdeath", 2, 2),
    (b"audEXfork", 4, 4),
    (b"audEXforkleft", 8, 8),
    (b"audEXforkright", 0x10, 0x10),
    (b"audEXwallmouth", 0x8_0000, 0x8_0000),
    (b"audEXheligrab", 0x20, 0x20),
    (b"audEXice", 0x80, 0x80),
    (b"audEXridgeboth", 0x100, 0x100),
    (b"audEXridgeleft", 0x200, 0x200),
    (b"audEXridgeright", 0x400, 0x400),
    (b"audEXrock", 0x2_0000, 0x2_0000),
    (b"audEXtrees", 0x800, 0x800),
    (b"audEXtunnel", 0x4000, 0x4000),
    (b"audEXwingsuit", 0x8000, 0x8000),
];

pub fn flags(advice: Advice, parameter: u32, reverse_camera: bool) -> i32 {
    let rows: &[Row] = match advice {
        Advice::Upcoming => &UPCOMING,
        Advice::Entered => &ENTERED,
        Advice::Exited => &EXITED,
    };
    rows.iter()
        .find(|(name, ..)| fnv1(name) == parameter)
        .map_or(0, |&(_, f, reversed)| if reverse_camera { reversed } else { f })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(s: &str) -> u32 {
        fnv1(s.as_bytes())
    }

    #[test]
    fn the_reverse_camera_swaps_forks_and_ridges_before_the_exit() {
        assert_eq!(flags(Advice::Upcoming, h("audUPforkleft"), false), 8);
        assert_eq!(flags(Advice::Upcoming, h("audUPforkleft"), true), 0x10);
        assert_eq!(flags(Advice::Entered, h("audINridgeright"), true), 0x200);
        assert_eq!(flags(Advice::Entered, h("audINtunnelbyleft"), true), 0x1000);
        assert_eq!(flags(Advice::Exited, h("audEXforkleft"), true), 8);
        assert_eq!(flags(Advice::Exited, h("audEXridgeright"), true), 0x400);
    }

    #[test]
    fn an_unknown_name_gives_no_flags() {
        assert_eq!(flags(Advice::Upcoming, h("audINkicker"), false), 0);
        assert_eq!(flags(Advice::Upcoming, h("audupkicker"), false), 0);
        assert_eq!(flags(Advice::Exited, h("audEXkicker"), false), 0);
        assert_eq!(flags(Advice::Upcoming, h("audUPkicker"), false), 1);
        assert_eq!(flags(Advice::Entered, h("audINheligrab"), false), 0x20);
        assert_eq!(flags(Advice::Upcoming, h("audUPhelijump"), false), 0x20);
    }

    #[test]
    fn the_events_by_name() {
        assert_eq!(Advice::from_event(h("adviseOfupcoming")), Some(Advice::Upcoming));
        assert_eq!(Advice::from_event(h("adviseOfEntered")), Some(Advice::Entered));
        assert_eq!(Advice::from_event(h("adviseOfExited")), Some(Advice::Exited));
        assert_eq!(Advice::from_event(h("moveToLocation")), None);
        assert_eq!(Advice::from_event(h("adviseOfUpcoming")), None);
    }
}
