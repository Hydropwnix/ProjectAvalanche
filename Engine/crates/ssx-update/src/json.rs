use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, Serializer};

use crate::types::{Hash, Time};

pub const DEPTH: u32 = 32;
pub const LARGEST: u64 = (1 << 53) - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub at: String,
    pub why: String,
}

impl Refused {
    pub fn new(at: impl Into<String>, why: impl Into<String>) -> Self {
        Self { at: at.into(), why: why.into() }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", ssx_core::text::shown_max(&self.at, 200), ssx_core::text::shown_max(&self.why, 300))
    }
}

impl std::error::Error for Refused {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Flag(bool),
    Number(u64),
    Text(String),
    List(Vec<Value>),
    Object(Object),
}

pub type Object = BTreeMap<String, Value>;

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<u64> for Value {
    fn from(number: u64) -> Self {
        Self::Number(number)
    }
}

impl From<bool> for Value {
    fn from(flag: bool) -> Self {
        Self::Flag(flag)
    }
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Flag(v) => v.serialize(s),
            Self::Number(v) => v.serialize(s),
            Self::Text(v) => v.serialize(s),
            Self::List(v) => v.serialize(s),
            Self::Object(v) => v.serialize(s),
        }
    }
}

pub fn read(bytes: &[u8]) -> Result<Object, Refused> {
    let refused = |why: String| Refused::new("the document", why);
    let text = std::str::from_utf8(bytes).map_err(|_| refused("not UTF-8".into()))?;
    let mut from = serde_json::Deserializer::from_str(text);
    let value = Levels(DEPTH).deserialize(&mut from).and_then(|v| from.end().map(|()| v));
    match value.map_err(|e| refused(e.to_string()))? {
        Value::Object(object) => Ok(object),
        _ => Err(refused("not a JSON object".into())),
    }
}

pub fn write(object: &Object) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(object).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

#[derive(Clone, Copy)]
struct Levels(u32);

impl Levels {
    fn below<E: de::Error>(self) -> Result<Self, E> {
        self.0.checked_sub(1).map(Self).ok_or_else(|| E::custom(format!("more than {DEPTH} levels")))
    }
}

impl<'de> DeserializeSeed<'de> for Levels {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<Value, D::Error> {
        from.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Levels {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object, a list, a text, a whole number from 0 to 2^53 - 1, true or false")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Flag(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        if v > LARGEST {
            return Err(E::invalid_value(de::Unexpected::Unsigned(v), &self));
        }
        Ok(Value::Number(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::Text(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::Text(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut from: A) -> Result<Value, A::Error> {
        let below = self.below()?;
        let mut list = Vec::new();
        while let Some(value) = from.next_element_seed(below)? {
            list.push(value);
        }
        Ok(Value::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut from: A) -> Result<Value, A::Error> {
        let below = self.below()?;
        let mut object = Object::new();
        while let Some(name) = from.next_key::<String>()? {
            let value = from.next_value_seed(below)?;
            if object.contains_key(&name) {
                let name = ssx_core::text::shown_max(&name, 60).to_string();
                return Err(de::Error::custom(format!("the member {name} twice")));
            }
            object.insert(name, value);
        }
        Ok(Value::Object(object))
    }
}

#[derive(Clone, Debug)]
pub struct Members<'a> {
    at: String,
    object: &'a Object,
}

impl<'a> Members<'a> {
    pub fn root(object: &'a Object) -> Self {
        Self { at: String::new(), object }
    }

    fn path(&self, name: &str) -> String {
        if self.at.is_empty() { name.to_owned() } else { format!("{}.{name}", self.at) }
    }

    pub fn refused(&self, name: &str, why: impl Into<String>) -> Refused {
        Refused::new(self.path(name), why)
    }

    pub fn get(&self, name: &str) -> Result<Field<'a>, Refused> {
        self.may(name).ok_or_else(|| self.refused(name, "missing"))
    }

    pub fn may(&self, name: &str) -> Option<Field<'a>> {
        self.object.get(name).map(|value| Field { at: self.path(name), value })
    }

    pub fn names(&self) -> impl Iterator<Item = &'a str> {
        self.object.keys().map(String::as_str)
    }
}

#[derive(Clone, Debug)]
pub struct Field<'a> {
    at: String,
    value: &'a Value,
}

impl<'a> Field<'a> {
    pub fn refused(&self, why: impl Into<String>) -> Refused {
        Refused::new(self.at.clone(), why)
    }

    pub fn object(&self) -> Result<Members<'a>, Refused> {
        let Value::Object(object) = self.value else { return Err(self.refused("not an object")) };
        Ok(Members { at: self.at.clone(), object })
    }

    pub fn list(&self, max: usize) -> Result<Vec<Field<'a>>, Refused> {
        let Value::List(list) = self.value else { return Err(self.refused("not a list")) };
        if list.len() > max {
            return Err(self.refused(format!("more than {max} entries")));
        }
        Ok(list.iter().enumerate().map(|(i, value)| Field { at: format!("{}[{i}]", self.at), value }).collect())
    }

    pub fn text(&self) -> Result<&'a str, Refused> {
        let Value::Text(text) = self.value else { return Err(self.refused("not a text")) };
        Ok(text)
    }

    pub fn flag(&self) -> Result<bool, Refused> {
        let Value::Flag(flag) = self.value else { return Err(self.refused("not true or false")) };
        Ok(*flag)
    }

    pub fn number(&self, max: u64) -> Result<u64, Refused> {
        let Value::Number(number) = self.value else { return Err(self.refused("not a whole number")) };
        if *number > max {
            return Err(self.refused(format!("more than {max}")));
        }
        Ok(*number)
    }

    pub fn parsed<T>(&self, read: impl FnOnce(&str) -> Option<T>, what: &str) -> Result<T, Refused> {
        read(self.text()?).ok_or_else(|| self.refused(format!("not {what}")))
    }

    pub fn time(&self) -> Result<Time, Refused> {
        self.parsed(Time::parse, "a time (YYYY-MM-DDThh:mm:ssZ)")
    }

    pub fn hash(&self) -> Result<Hash, Refused> {
        self.parsed(Hash::parse, "a SHA-256 (64 lowercase hex digits)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(text: &str) -> String {
        read(text.as_bytes()).expect_err(text).why
    }

    #[test]
    fn a_document_is_read_whole_or_refused() {
        let object = read(br#" {"a": [1, {"b": "x", "a": true}], "big": 9007199254740991, "e": "\u00e4"} "#).unwrap();
        let root = Members::root(&object);
        assert_eq!(root.get("big").unwrap().number(LARGEST), Ok(LARGEST));
        assert_eq!(root.get("e").unwrap().text(), Ok("ä"));
        let list = root.get("a").unwrap().list(2).unwrap();
        assert_eq!(list[1].object().unwrap().get("c").unwrap_err().at, "a[1].c");
        assert_eq!(read(&write(&object)).unwrap(), object, "written and read again");

        for twice in [r#"{"a":1,"a":1}"#, r#"{"x":[{"a":1,"b":2,"a":3}]}"#, r#"{"a":1,"\u0061":2}"#] {
            assert!(why(twice).contains("twice"), "{twice}");
        }
        for (bad, says) in [
            (r#"{"a":null}"#, "null"),
            (r#"{"a":[null]}"#, "null"),
            (r#"{"a":-1}"#, "-1"),
            (r#"{"a":1.0}"#, "floating point"),
            (r#"{"a":1e3}"#, "floating point"),
            (r#"{"a":9007199254740992}"#, "9007199254740992"),
            (r#"{"a":99999999999999999999}"#, "floating point"),
            (r#"{"a":1} {"b":2}"#, "trailing"),
            (r#"{"a":1},"#, "trailing"),
            (r#"[{"a":1}]"#, "not a JSON object"),
            (r#"{"a":1"#, "EOF"),
            ("", "EOF"),
            ("\u{feff}{}", "expected value"),
            (r#"{"a":"\ud800"}"#, "hex escape"),
        ] {
            assert!(why(bad).contains(says), "{bad}: {}", why(bad));
        }
        assert_eq!(read(b"{\"a\":\"\xff\"}").unwrap_err().why, "not UTF-8");
    }

    #[test]
    fn nesting_has_an_end() {
        let nested = |n: usize| format!("{{\"a\":{}{}}}", "[".repeat(n), "]".repeat(n));
        assert!(read(nested(DEPTH as usize - 1).as_bytes()).is_ok());
        assert!(why(&nested(DEPTH as usize)).contains("more than 32 levels"));
        assert!(why(&nested(1_000_000)).contains("more than 32 levels"));
    }
}
