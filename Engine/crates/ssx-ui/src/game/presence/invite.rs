use ssx_ridernet_proto::DropKey;

use crate::game::fe::FrontEnd;

// PORT(choice): an invite shows the mountain of the event's drop (the user's wish, 2026-12-28): the website's plate of
// its peak, else of its range, by the disc's `peak` and `range` keys; a drop without either (a package's own peak) has
// none here and keeps the logo. The names are fixed addresses on the website, never a text of a player's, a package's
// or the service's. The console had no Discord.
const BASE: &str = "https://projavalanche.com/discord/invite/";

// PORT(choice): an invite to an event on a DLC mountain shows that mountain too, as the disc's do: Mount Eddie's peak
// 0x20F6F5FC in the range 0xF7A4D172, Mount Fuji 0xA8D938D3 in Japan 0x1FB5DE13, the keys of the packages' own records.
// Both have a drop screen like the disc's, with a mountain model, a camera and lighting of their own. A game without
// the package has no such drop. The console had no Discord.
const PEAKS: [(u32, &str); 30] = [
    (0x04A8_1A84, "new-zealand-aoraki"),
    (0x04A8_1A85, "new-zealand-mount-tasman"),
    (0x04A8_1A87, "new-zealand-mount-wakefield"),
    (0x20F6_F5FC, "mount-eddie-eddie-s-peak"),
    (0x8945_6F54, "africa-kilimanjaro"),
    (0x8945_6F55, "africa-mawenzi"),
    (0x8945_6F57, "africa-meru"),
    (0x89E6_E130, "rockies-mount-robson"),
    (0x89E6_E131, "rockies-extinguisher-tower"),
    (0x89E6_E133, "rockies-whitehorn-mountain"),
    (0x8ABA_EFB4, "siberia-boris"),
    (0x8ABA_EFB6, "siberia-kara-oiuk"),
    (0x8ABA_EFB7, "siberia-mount-belukha-east"),
    (0xA68C_9D8D, "antarctica-vinson-massif"),
    (0xA68C_9D8E, "antarctica-mount-slaughter"),
    (0xA68C_9D8F, "antarctica-mount-craddock"),
    (0xA71B_BA8C, "alaska-silverthrone"),
    (0xA71B_BA8E, "alaska-foraker"),
    (0xA71B_BA8F, "alaska-denali"),
    (0xA8D9_38D3, "japan-mount-fuji"),
    (0xAE88_0B75, "patagonia-cerro-pollone"),
    (0xAE88_0B76, "patagonia-fitz-roy"),
    (0xAE88_0B77, "patagonia-cerro-torre"),
    (0xB02F_BB35, "alps-vorassay"),
    (0xB02F_BB36, "alps-mont-blanc"),
    (0xB02F_BB37, "alps-grand-golliat"),
    (0xCA56_8ED8, "himalayas-chomo-lonzo"),
    (0xCA56_8ED9, "himalayas-mount-everest"),
    (0xCA56_8EDA, "himalayas-makalu"),
    (0xCA56_8EDE, "himalayas-lhotse"),
];

const RANGES: [(u32, &str); 11] = [
    (0x0C50_6F77, "new-zealand"),
    (0x113F_EF1C, "himalayas"),
    (0x1FB5_DE13, "japan"),
    (0xA348_49CE, "alaska"),
    (0xB133_82C5, "patagonia"),
    (0xBAD9_F705, "alps"),
    (0xC163_B9A7, "africa"),
    (0xE96B_E6DD, "antarctica"),
    (0xF51B_8616, "siberia"),
    (0xF78F_F173, "rockies"),
    (0xF7A4_D172, "mount-eddie"),
];

pub fn plate(peak: u32, range: u32) -> Option<&'static str> {
    let find = |of: &[(u32, &'static str)], key: u32| of.iter().find(|(k, _)| *k == key).map(|(_, name)| *name);
    find(&PEAKS, peak).or_else(|| find(&RANGES, range))
}

pub fn plate_of(fe: &FrontEnd, drop: DropKey) -> Option<&'static str> {
    let event = fe.career.event(drop.0)?;
    let (peak, range) = fe.career.peak_and_range(event);
    plate(peak, range)
}

pub fn address(plate: &str) -> String {
    format!("{BASE}{plate}.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVED: &str = include_str!("invite_plates.txt");

    #[test]
    fn every_plate_is_one_the_website_serves() {
        let mut named: Vec<&str> = PEAKS.iter().chain(&RANGES).map(|(_, name)| *name).collect();
        named.sort_unstable();
        assert_eq!(named, SERVED.lines().collect::<Vec<_>>());
    }

    #[test]
    fn a_peak_goes_before_its_range_and_an_unknown_one_has_none() {
        assert_eq!(plate(0xA71B_BA8F, 0xA348_49CE), Some("alaska-denali"));
        assert_eq!(plate(1, 0xA348_49CE), Some("alaska"));
        assert_eq!(plate(1, 2), None);
        assert_eq!(plate(0x20F6_F5FC, 0xF7A4_D172), Some("mount-eddie-eddie-s-peak"));
        assert_eq!(plate(0xA8D9_38D3, 0x1FB5_DE13), Some("japan-mount-fuji"));
        assert_eq!(address("alaska-denali"), "https://projavalanche.com/discord/invite/alaska-denali.png");
    }
}
