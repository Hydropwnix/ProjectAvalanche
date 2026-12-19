use ssx_assets::port_options::ButtonIcons;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    LeftStick,
    RightStick,
    RightStickClick,
    Start,
    Dpad,
}

impl Pad {
    pub fn name(self, icons: ButtonIcons) -> &'static str {
        let (xbox, playstation) = self.names();
        if icons.is_playstation() { playstation } else { xbox }
    }

    // PORT(choice): with the PlayStation 3's button icons the launcher names the pad's buttons as Sony does: Cross,
    // Circle, Square, Triangle, L1, R1, L2, R2, R3, START (the spellings of the PS3 input names this executable
    // carries, ps3_button_cross 0x821B816C, _circle 0x821B8158, _square 0x821B82F8, _triangle 0x821B8320, _l1
    // 0x821B81F4, _r1 0x821B8290, _l2 0x821B8204, _r2 0x821B82A0, _start 0x821B830C; R3 has no such name and is
    // Sony's), in capitals where the Xbox 360's names are (START); the D-pad and the sticks keep their names; no row of
    // the launcher names the left stick's click or BACK (L3, SELECT). The console's build named the buttons by its
    // platform; this disc is the Xbox 360's.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Pad::A => ("A", "Cross"),
            Pad::B => ("B", "Circle"),
            Pad::X => ("X", "Square"),
            Pad::Y => ("Y", "Triangle"),
            Pad::Lb => ("LB", "L1"),
            Pad::Rb => ("RB", "R1"),
            Pad::Lt => ("LT", "L2"),
            Pad::Rt => ("RT", "R2"),
            Pad::LeftStick => ("left stick", "left stick"),
            Pad::RightStick => ("right stick", "right stick"),
            Pad::RightStickClick => ("right stick click", "R3"),
            Pad::Start => ("START", "START"),
            Pad::Dpad => ("D-pad", "D-pad"),
        }
    }
}

pub fn names(pads: &[Pad], between: &str, icons: ButtonIcons) -> String {
    pads.iter().map(|p| p.name(icons)).collect::<Vec<_>>().join(between)
}

#[cfg(test)]
pub const XBOX_ONLY: [&str; 10] = ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "BACK", "click"];

#[cfg(test)]
pub fn names_an_xbox_button(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || "/(),;:".contains(c)).any(|w| XBOX_ONLY.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Pad; 13] = [
        Pad::A,
        Pad::B,
        Pad::X,
        Pad::Y,
        Pad::Lb,
        Pad::Rb,
        Pad::Lt,
        Pad::Rt,
        Pad::LeftStick,
        Pad::RightStick,
        Pad::RightStickClick,
        Pad::Start,
        Pad::Dpad,
    ];

    #[test]
    fn no_playstation_name_names_an_xbox_button() {
        for pad in ALL {
            let (xbox, ps3) = (pad.name(ButtonIcons::Xbox360), pad.name(ButtonIcons::PlayStation3));
            assert!(!xbox.is_empty() && !ps3.is_empty(), "{pad:?}");
            assert!(!names_an_xbox_button(ps3), "{pad:?}: {ps3}");
            let same = matches!(pad, Pad::LeftStick | Pad::RightStick | Pad::Start | Pad::Dpad);
            assert_eq!(xbox == ps3, same, "{pad:?}: {xbox} / {ps3}");
        }
        let ps3: Vec<&str> = ALL.iter().map(|p| p.name(ButtonIcons::PlayStation3)).collect();
        for name in ["Cross", "Circle", "Square", "Triangle", "L1", "R1", "L2", "R2", "R3", "START"] {
            assert!(ps3.contains(&name), "{name}");
        }
        assert_eq!(names(&[Pad::Lb, Pad::Rb], " / ", ButtonIcons::Xbox360), "LB / RB");
        assert_eq!(names(&[Pad::Lb, Pad::Rb], " / ", ButtonIcons::PlayStation3), "L1 / R1");
        assert_eq!(names(&[Pad::Dpad, Pad::LeftStick], " or ", ButtonIcons::PlayStation3), "D-pad or left stick");
        assert!(names_an_xbox_button("Y / X / B / A") && names_an_xbox_button("right stick click"));
        assert!(!names_an_xbox_button("Triangle / Square / Circle / Cross"));
    }
}
