use crate::avm1::Ctx;
use crate::avm1::value::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Plain {
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Plain>),
    Record(Vec<(&'static str, Plain)>),
}

impl Plain {
    pub fn str(s: &str) -> Plain {
        Plain::Str(s.to_string())
    }

    pub fn int(v: i32) -> Plain {
        Plain::Num(f64::from(v))
    }

    pub fn to_value(&self, cx: &mut Ctx) -> Value {
        match self {
            Plain::Bool(b) => Value::Bool(*b),
            Plain::Num(n) => Value::Number(*n),
            Plain::Str(s) => Value::str(s),
            Plain::List(items) => {
                let items = items.iter().map(|p| p.to_value(cx)).collect();
                Value::Object(cx.new_array(items))
            }
            Plain::Record(fields) => {
                let o = Value::Object(cx.new_object());
                for (k, v) in fields {
                    let v = v.to_value(cx);
                    let _ = cx.set_member(&o, k, v);
                }
                o
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Published {
    objects: std::collections::BTreeMap<&'static str, Plain>,
    serial: u64,
}

impl Published {
    pub fn put(&mut self, name: &'static str, object: Plain) {
        self.objects.insert(name, object);
        self.serial = self.serial.wrapping_add(1);
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn objects(&self) -> impl Iterator<Item = (&'static str, &Plain)> {
        self.objects.iter().map(|(&k, v)| (k, v))
    }
}
