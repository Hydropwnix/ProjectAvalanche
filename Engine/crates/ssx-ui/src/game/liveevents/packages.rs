use ssx_ridernet_proto::DropKey;

const MNT_EDDIE: [u32; 14] = [
    0x0aa8_9183,
    0x1877_ce95,
    0x335a_46ac,
    0x422c_f4a3,
    0x545a_1b79,
    0x612e_c252,
    0x7196_7518,
    0x7625_b5d8,
    0x78a9_1405,
    0xb34e_ba76,
    0xe445_72d6,
    0xf37e_d5fa,
    0xf77a_c1b0,
    0xfbc6_e184,
];

const JAPAN: [u32; 9] = [
    0x4038_52c3,
    0x465c_9451,
    0x6f9b_4bf8,
    0x7148_1e54,
    0x8161_2cfd,
    0xa52f_ec76,
    0xb555_2df2,
    0xd534_5f12,
    0xfbd9_824f,
];

pub fn place(track: DropKey) -> Option<&'static str> {
    [("TXT_NM_RNG_MNT_EDDIE", &MNT_EDDIE[..]), ("TXT_NM_RNG_JAPAN", &JAPAN[..])]
        .into_iter()
        .find_map(|(name, drops)| drops.binary_search(&track.0).is_ok().then_some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_s_drop_names_its_place() {
        assert!(MNT_EDDIE.is_sorted() && JAPAN.is_sorted());
        assert!(MNT_EDDIE.iter().all(|&d| place(DropKey(d)) == Some("TXT_NM_RNG_MNT_EDDIE")));
        assert!(JAPAN.iter().all(|&d| place(DropKey(d)) == Some("TXT_NM_RNG_JAPAN")));
        assert_eq!((place(DropKey(0xf62b_df9d)), place(DropKey(1))), (None, None));
    }
}
