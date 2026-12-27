pub(super) fn rational_mhz(numerator: u32, denominator: u32) -> Option<u32> {
    if denominator == 0 {
        return None;
    }
    let (n, d) = (u64::from(numerator), u64::from(denominator));
    u32::try_from((n * 1000 + d / 2) / d).ok()
}

pub(super) fn same_device(a: &[u16], b: &[u16]) -> bool {
    let end = |s: &[u16]| s.iter().position(|&c| c == 0).unwrap_or(s.len());
    a[..end(a)] == b[..end(b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_rates_and_device_names() {
        assert_eq!(rational_mhz(60_000, 1001), Some(59_940));
        assert_eq!(rational_mhz(144_000, 1001), Some(143_856));
        assert_eq!(rational_mhz(180, 1), Some(180_000));
        assert_eq!(rational_mhz(0, 0), None);
        assert_eq!(rational_mhz(u32::MAX, 1), None);
        let name = |s: &str| {
            let mut v: Vec<u16> = s.encode_utf16().collect();
            v.resize(32, 0);
            v
        };
        assert!(same_device(&name(r"\\.\DISPLAY1"), &name(r"\\.\DISPLAY1")));
        assert!(!same_device(&name(r"\\.\DISPLAY1"), &name(r"\\.\DISPLAY10")));
        assert!(same_device(&[0x41; 4], &[0x41, 0x41, 0x41, 0x41, 0, 7]));
    }
}
