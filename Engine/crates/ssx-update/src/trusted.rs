pub const ROOT_KEYS: [&str; 2] = [
    "RWRZX6ulmitBMwH++AWIGqwwGbpX8lfsGUaU2xYUwUZvJ2reJujYJx5Z",
    "RWRijyFxO4qpavtUc52HpvbaaBh1R6sI1wpyjcX0DFDAgQI5giuw3Gm8",
];
// PORT(choice): two update addresses of the port's, one on the maintainer's server and one on GitHub Pages, so that
// one lost domain, account or host cannot freeze the updates; the console was updated through its dashboard.
pub const ROOTS: [&str; 2] =
    ["https://updates.projavalanche.com", "https://mnkyarts.github.io/ProjectAvalanche-Builds"];

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use super::{ROOT_KEYS, ROOTS};
    use crate::signed::PublicKey;

    fn key_id(text: &str) -> String {
        let bytes = STANDARD.decode(text).expect("base64");
        let id: [u8; 8] = bytes[2..10].try_into().expect("eight bytes");
        format!("{:016X}", u64::from_le_bytes(id))
    }

    #[test]
    fn the_root_keys_read_and_differ() {
        let [a, b] = ROOT_KEYS.map(|text| PublicKey::parse(text).expect("a minisign Ed25519 public key"));
        assert!(a != b, "two keys, not one twice");
        assert_eq!(ROOT_KEYS.map(key_id), ["33412B9AA5AB5F59", "6AA98A3B71218F62"]);
    }

    #[test]
    fn the_roots_are_https_and_share_no_host() {
        let [a, b] = ROOTS.map(|text| url::Url::parse(text).expect("an address"));
        for (text, url) in ROOTS.iter().zip([&a, &b]) {
            assert!(crate::pointer::Addresses::Https.allow(url), "{text}: https");
            assert!(!text.ends_with('/') && url.query().is_none() && url.fragment().is_none(), "{text}: a bare root");
        }
        let (one, two) = (a.host_str().expect("a host"), b.host_str().expect("a host"));
        let below = |host: &str, other: &str| host == other || host.ends_with(&format!(".{other}"));
        let domain = |host: &str| {
            let mut last_two: Vec<&str> = host.rsplitn(3, '.').take(2).collect();
            last_two.reverse();
            last_two.join(".")
        };
        assert_eq!((domain(one).as_str(), domain(two).as_str()), ("projavalanche.com", "github.io"));
        assert!(!below(one, &domain(two)) && !below(two, &domain(one)), "{one} and {two} share a domain");
    }
}
