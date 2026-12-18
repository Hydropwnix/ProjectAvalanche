use ssx_core::build;
use ssx_update::trusted::{ROOT_KEYS, ROOTS};
use ssx_update::types::Time;
use ssx_update::updater::Trust;

pub const IN_USE: bool = build::NEW_UPDATER || cfg!(ssx_update_test_server);

const KEY_LIST: &[u8] = include_bytes!("../../assets/updates/keys.signed");

const NUMBER: Option<u16> = build::given(option_env!("PROJECT_AVALANCHE_BUILD"));
const BUILT: Option<u64> = build::given_time(option_env!("PROJECT_AVALANCHE_BUILT"));

const _: () = assert!(
    may_be_built(
        build::NEW_UPDATER && !cfg!(ssx_update_test_server),
        NUMBER.is_some(),
        all_there(&ROOT_KEYS) && all_there(&ROOTS) && BUILT.is_some()
    ),
    "a published build with the new updater needs both root keys and both addresses in ssx_update::trusted, and the time \
     it is built at in PROJECT_AVALANCHE_BUILT"
);

const fn may_be_built(in_use: bool, published: bool, complete: bool) -> bool {
    !in_use || !published || complete
}

const fn all_there(texts: &[&str; 2]) -> bool {
    !texts[0].is_empty() && !texts[1].is_empty()
}

pub fn built() -> Time {
    Time(BUILT.and_then(|seconds| i64::try_from(seconds).ok()).unwrap_or(0))
}

#[cfg(not(ssx_update_test_server))]
pub fn trust() -> Result<Trust, String> {
    let keys = (!KEY_LIST.is_empty()).then(|| KEY_LIST.to_vec());
    read(&ROOT_KEYS, &ROOTS, keys, Default::default())
}

#[cfg(ssx_update_test_server)]
pub fn trust() -> Result<Trust, String> {
    let words = |name: &str| -> Result<[String; 2], String> {
        let value = std::env::var(name).map_err(|e| format!("{name}: {e}"))?;
        let words: Vec<String> = value.split_whitespace().map(str::to_owned).collect();
        words.try_into().map_err(|_| format!("{name}: not two words"))
    };
    let (keys, roots) = (words("SSX_UPDATE_TEST_KEYS")?, words("SSX_UPDATE_TEST_ROOTS")?);
    let both = |words: &[String; 2]| [words[0].clone(), words[1].clone()];
    let (keys, roots) = (both(&keys), both(&roots));
    let addresses = ssx_update::pointer::Addresses::HttpsOrThisPc;
    let (_, _, _) = (ROOT_KEYS, ROOTS, KEY_LIST);
    read(&[&keys[0], &keys[1]], &[&roots[0], &roots[1]], None, addresses)
}

fn read(
    keys: &[&str; 2],
    roots: &[&str; 2],
    key_list: Option<Vec<u8>>,
    addresses: ssx_update::pointer::Addresses,
) -> Result<Trust, String> {
    if !all_there(keys) || !all_there(roots) {
        return Err("this version of the launcher knows no address for its updates".into());
    }
    let key = |text: &&str| {
        ssx_update::signed::PublicKey::parse(text).ok_or_else(|| "a root key of this launcher does not read".to_owned())
    };
    let root = |text: &&str| {
        let url = url::Url::parse(text).map_err(|e| format!("an address of this launcher does not read: {e}"))?;
        addresses.allow(&url).then_some(url).ok_or_else(|| "an address of this launcher is not https".to_owned())
    };
    Ok(Trust {
        root_keys: keys.iter().map(key).collect::<Result<_, _>>()?,
        roots: roots.iter().map(root).collect::<Result<_, _>>()?,
        keys: key_list,
        addresses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_published_build_needs_its_keys_and_addresses() {
        assert!(may_be_built(false, true, false), "a release made before the new updater is in use");
        assert!(may_be_built(true, false, false), "a local build");
        assert!(may_be_built(true, true, true));
        assert!(!may_be_built(true, true, false));
        assert!(!all_there(&["", ""]) && !all_there(&["a", ""]) && !all_there(&["", "b"]) && all_there(&["a", "b"]));
    }

    #[test]
    fn what_is_compiled_in_reads() {
        let key = ssx_update::testkit::Key::new().public_text();
        let keys = [key.as_str(), key.as_str()];
        let roots = ["https://one.example.org/avalanche", "https://two.example.net"];
        assert_eq!(read(&keys, &roots, None, Default::default()).unwrap().roots.len(), 2);
        for (keys, roots) in [
            ([&key[..], "RWx"], roots),
            (keys, [roots[0], "http://two.example.net"]),
            (keys, [roots[0], "two.example.net"]),
            (["", ""], roots),
            (keys, ["", ""]),
        ] {
            assert!(read(&keys, &roots, None, Default::default()).is_err(), "{keys:?} {roots:?}");
        }
        if IN_USE && cfg!(not(ssx_update_test_server)) {
            trust().expect("this launcher's keys and addresses");
        }
    }

    #[test]
    fn the_key_list_brought_is_signed_by_a_root_key() {
        use ssx_update::keys::{KeyList, MAX_KEYS};
        use ssx_update::signed::{PublicKey, open};
        use ssx_update::types::Channel;
        let roots: Vec<PublicKey> = ROOT_KEYS.iter().map(|text| PublicKey::parse(text).expect("a root key")).collect();
        let list = open(KEY_LIST, &roots, MAX_KEYS).and_then(KeyList::read).expect("key list 1, signed by a root key");
        assert_eq!(list.counter, 1);
        assert!(list.expires.0 - list.created.0 <= 430 * ssx_update::types::Time::DAY, "at most 430 days");
        let release =
            PublicKey::parse("RWTIdAxDwDTJbNw+MSEC6TI5vT31wjNcaOughcWbsXhHU+VoToES5gga").expect("the release key");
        let dev = PublicKey::parse("RWRmBvMeaanb40X/4WWkJLOnx4BA3MY3WjfDB+QX9vBhrvJP9//64SC7").expect("the dev key");
        for (channel, key) in [(Channel::Release, &release), (Channel::Candidate, &release), (Channel::Dev, &dev)] {
            let keys = list.channel(channel).expect("a channel of the list");
            assert_eq!((keys.epoch, keys.keys.as_slice()), (1, std::slice::from_ref(key)), "{}", channel.name());
        }
        let mut changed = KEY_LIST.to_vec();
        let last = changed.len() - 2;
        changed[last] ^= 1;
        assert!(open(&changed, &roots, MAX_KEYS).and_then(KeyList::read).is_err());
    }
}
