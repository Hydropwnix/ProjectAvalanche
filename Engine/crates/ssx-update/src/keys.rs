use crate::json::{self, LARGEST, Members, Refused};
use crate::signed::PublicKey;
use crate::types::{Channel, Time};

pub const MAX_KEYS: usize = 64 * 1024;
const MAX_DAYS: i64 = 430;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelKeys {
    pub epoch: u64,
    pub keys: Vec<PublicKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyList {
    pub counter: u64,
    pub created: Time,
    pub expires: Time,
    channels: Vec<(Channel, ChannelKeys)>,
}

impl KeyList {
    pub fn read(document: &[u8]) -> Result<Self, Refused> {
        let object = json::read(document)?;
        let root = Members::root(&object);
        head(&root, "keys")?;
        let (created, expires) = life(&root, MAX_DAYS)?;
        let named = root.get("channels")?.object()?;
        let mut channels = Vec::new();
        for channel in Channel::ALL {
            let Some(channel_keys) = named.may(channel.name()) else { continue };
            let members = channel_keys.object()?;
            let list = members.get("keys")?;
            let entries = list.list(4)?;
            if entries.is_empty() {
                return Err(list.refused("no key"));
            }
            let keys = entries.iter().filter_map(|e| PublicKey::parse(e.text().ok()?)).collect();
            channels.push((channel, ChannelKeys { epoch: members.get("epoch")?.number(LARGEST)?, keys }));
        }
        Ok(Self { counter: root.get("counter")?.number(LARGEST)?, created, expires, channels })
    }

    pub fn channel(&self, channel: Channel) -> Option<&ChannelKeys> {
        self.channels.iter().find(|(c, _)| *c == channel).map(|(_, keys)| keys)
    }
}

pub(crate) fn head(root: &Members<'_>, kind: &str) -> Result<(), Refused> {
    root.get("format")?.number(1)?.eq(&1).then_some(()).ok_or_else(|| root.refused("format", "not 1"))?;
    for (name, value) in [("type", kind), ("product", "project-avalanche")] {
        if root.get(name)?.text()? != value {
            return Err(root.refused(name, format!("not {value}")));
        }
    }
    Ok(())
}

pub(crate) fn life(root: &Members<'_>, days: i64) -> Result<(Time, Time), Refused> {
    let (created, expires) = (root.get("created")?.time()?, root.get("expires")?.time()?);
    if expires < created || expires > created.plus_days(days) {
        return Err(root.refused("expires", format!("before created, or more than {days} days after it")));
    }
    Ok((created, expires))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Value;
    use crate::testkit::{Key, docs};

    fn changed(change: impl FnOnce(&mut json::Object)) -> Result<KeyList, Refused> {
        let (release, dev) = (Key::new(), Key::new());
        let mut object = docs::keys(3, Time(0), &[(Channel::Release, 1, &[&release]), (Channel::Dev, 2, &[&dev])]);
        change(&mut object);
        KeyList::read(&json::write(&object))
    }

    #[test]
    fn a_key_list_names_the_channels_keys() {
        let list = changed(|o| drop(o.insert("later".into(), "x".into()))).unwrap();
        assert_eq!((list.counter, list.channel(Channel::Dev).unwrap().epoch), (3, 2));
        assert_eq!(list.channel(Channel::Candidate), None);
        for (days, good) in [(430, true), (431, false), (0, true), (-1, false)] {
            let list = changed(|o| drop(o.insert("expires".into(), Time(0).plus_days(days).to_string().into())));
            assert_eq!(list.is_ok(), good, "{days}");
        }
    }

    #[test]
    fn what_is_missing_or_wrong_is_named() {
        for name in ["format", "type", "product", "counter", "created", "expires", "channels"] {
            assert_eq!(changed(|o| drop(o.remove(name))).unwrap_err(), Refused::new(name, "missing"));
        }
        for (name, value) in [
            ("format", Value::Number(2)),
            ("format", Value::Number(0)),
            ("type", "pointer".into()),
            ("product", "other".into()),
            ("counter", "3".into()),
            ("channels", Value::List(Vec::new())),
        ] {
            assert_eq!(changed(|o| drop(o.insert(name.into(), value))).unwrap_err().at, name);
        }
    }

    #[test]
    fn keys_of_another_kind_are_skipped() {
        let with = |keys: Vec<Value>| {
            changed(|o| {
                let channel =
                    json::Object::from([("epoch".into(), Value::Number(1)), ("keys".into(), Value::List(keys))]);
                let channels = json::Object::from([("release".to_owned(), Value::Object(channel))]);
                o.insert("channels".into(), Value::Object(channels));
            })
        };
        let good = || Value::from(Key::new().public_text());
        let kinds = with(vec!["post-quantum:abc".into(), Value::Object(json::Object::new()), good()]).unwrap();
        assert_eq!(kinds.channel(Channel::Release).unwrap().keys.len(), 1);
        assert!(with(vec!["other".into()]).unwrap().channel(Channel::Release).unwrap().keys.is_empty());
        assert!(with(Vec::new()).is_err());
        assert!(with((0..5).map(|_| good()).collect()).is_err());
    }
}
