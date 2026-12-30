use crate::scripts::{ScriptBody, ScriptItem};

const NAME: &str = "avalanche:watch";

// PORT(choice): a player's choice to watch or to ride goes as an event without a package on the script channel, not as
// a client control message: a server of this protocol version that does not know the choice counts such an event as
// refused and goes on, while a control message it does not know ends the connection. The player's status is the answer.
// The original has no spectator.
// TODO(guess): no server of protocol 16 but this port's was tried; settle: at the next protocol version, when every
// server has to be new, the choice becomes a `ClientControl` of its own.
pub fn request(on: bool) -> ScriptItem {
    let body = ScriptBody::Event { name: NAME.into(), source: 1, args: vec![u8::from(on)] };
    ScriptItem { package: None, body }
}

/// The choice an item of a client carries; none for any other item.
pub fn choice(item: &ScriptItem) -> Option<bool> {
    match &item.body {
        ScriptBody::Event { name, args, .. } if item.package.is_none() && name == NAME => match args[..] {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts::Direction;

    #[test]
    fn the_choice_reads_back_and_nothing_else_does() {
        for on in [false, true] {
            let bytes = request(on).encode().expect("encodes");
            let item = ScriptItem::decode(&bytes, Direction::ToServer).expect("a client's item");
            assert_eq!(choice(&item), Some(on));
        }
        let event = |package: Option<&str>, name: &str, args: &[u8]| ScriptItem {
            package: package.map(str::to_string),
            body: ScriptBody::Event { name: name.into(), source: 1, args: args.to_vec() },
        };
        for other in [
            event(Some("mod"), NAME, &[1]),
            event(None, "avalanche:other", &[1]),
            event(None, NAME, &[]),
            event(None, NAME, &[2]),
            event(None, NAME, &[1, 1]),
        ] {
            assert_eq!(choice(&other), None, "{other:?}");
        }
    }
}
