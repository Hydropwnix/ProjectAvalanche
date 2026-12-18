use ssx_formats::attrib::RefSpec;
use ssx_formats::attrib::collection::{Field, FieldData, FieldSource};
use ssx_formats::attrib::value::{Value, ValueKind};
use toml::Value as Toml;

use super::fields::Layout;

#[derive(Clone, Debug)]
pub struct StoreField {
    pub key: u32,
    pub name: String,
    pub type_hash: u32,
    pub kind: ValueKind,
    pub layout: Layout,
    pub array: bool,
}

pub fn to_toml(f: &StoreField, v: &Value, refs: &dyn Fn(&RefSpec) -> String) -> Option<Toml> {
    let words = |b: &[u8]| -> Vec<Toml> {
        b.as_chunks::<4>().0.iter().map(|w| Toml::Integer(i32::from_be_bytes(*w).into())).collect()
    };
    Some(match (f.layout, v) {
        (Layout::Int, Value::Int8(x)) => Toml::Integer((*x).into()),
        (Layout::Int, Value::UInt8(x)) => Toml::Integer((*x).into()),
        (Layout::Int, Value::Int32(x)) => Toml::Integer((*x).into()),
        (Layout::Int, Value::UInt32(x)) => Toml::Integer((*x).into()),
        (Layout::Float, Value::Float(x)) => Toml::Float(ssx_content::data::ant::float(*x)),
        (Layout::Enum, Value::Raw { bytes, pointers }) if bytes.len() == 4 && pointers.is_empty() => {
            words(bytes).pop()?
        }
        (Layout::MinMax, Value::Raw { bytes, pointers }) if bytes.len() == 8 && pointers.is_empty() => {
            Toml::Array(words(bytes))
        }
        (Layout::Slots, Value::Raw { bytes, pointers }) if bytes.len() == 5 && pointers.is_empty() => {
            Toml::Array(bytes.iter().map(|&b| Toml::Integer(b.into())).collect())
        }
        (Layout::Ref, Value::Ref(r)) => Toml::String(refs(r)),
        _ => return None,
    })
}

pub fn data_to_toml(f: &StoreField, data: &FieldData, refs: &dyn Fn(&RefSpec) -> String) -> Option<Toml> {
    match data {
        FieldData::Single(v) if !f.array => to_toml(f, v, refs),
        FieldData::Single(v) => Some(Toml::Array(vec![to_toml(f, v, refs)?])),
        FieldData::Array(vs) => vs.iter().map(|v| to_toml(f, v, refs)).collect::<Option<Vec<_>>>().map(Toml::Array),
    }
}

pub fn from_toml(f: &StoreField, v: &Toml, refs: &dyn Fn(u32, &str) -> Option<RefSpec>) -> Result<Value, String> {
    let int = |v: &Toml| v.as_integer().ok_or_else(|| "an integer expected".to_string());
    let i32_of =
        |v: &Toml| -> Result<i32, String> { i32::try_from(int(v)?).map_err(|_| "a 32-bit integer expected".into()) };
    Ok(match f.layout {
        Layout::Int => {
            let x = int(v)?;
            let out = |ok: Option<Value>| ok.ok_or_else(|| format!("{x} does not fit the field's {:?}", f.kind));
            match f.kind {
                ValueKind::Int8 => out(i8::try_from(x).ok().map(Value::Int8))?,
                ValueKind::UInt8 => out(u8::try_from(x).ok().map(Value::UInt8))?,
                ValueKind::Int32 => out(i32::try_from(x).ok().map(Value::Int32))?,
                ValueKind::UInt32 => out(u32::try_from(x).ok().map(Value::UInt32))?,
                k => return Err(format!("an integer field of type {k:?}")),
            }
        }
        Layout::Float => {
            let x = ssx_content::data::check::number(v).ok_or("a number expected")?;
            if !x.is_finite() || x.abs() > f64::from(f32::MAX) {
                return Err(format!("{x} is not a finite single-precision number"));
            }
            Value::Float(x as f32)
        }
        Layout::Enum => Value::Raw { bytes: i32_of(v)?.to_be_bytes().to_vec(), pointers: Vec::new() },
        Layout::MinMax => {
            let a = v.as_array().filter(|a| a.len() == 2).ok_or("[min, max] expected")?;
            let mut bytes = i32_of(&a[0])?.to_be_bytes().to_vec();
            bytes.extend(i32_of(&a[1])?.to_be_bytes());
            Value::Raw { bytes, pointers: Vec::new() }
        }
        Layout::Slots => {
            let a = v.as_array().filter(|a| a.len() == 5).ok_or("five counts expected")?;
            let bytes = a
                .iter()
                .map(|x| u8::try_from(int(x)?).map_err(|_| "a count 0 … 255 expected".to_string()))
                .collect::<Result<Vec<u8>, String>>()?;
            Value::Raw { bytes, pointers: Vec::new() }
        }
        Layout::Ref => {
            let class = if let ValueKind::ClassRefSpec(c) = f.kind { c } else { 0 };
            let s = v.as_str().ok_or("a reference (\"<class>/<collection>\") expected")?;
            Value::Ref(refs(class, s).ok_or_else(|| format!("{} names no collection", ssx_core::text::quoted(s)))?)
        }
    })
}

pub fn apply(
    fields: &[StoreField],
    own: &mut Vec<Field>,
    table: &toml::Table,
    refs: &dyn Fn(u32, &str) -> Option<RefSpec>,
) -> Result<(), String> {
    for (name, v) in table {
        let f = fields
            .iter()
            .find(|f| f.name == *name)
            .ok_or_else(|| format!("no field {}", ssx_core::text::quoted(name)))?;
        let data = if f.array {
            let a = v.as_array().ok_or_else(|| format!("{name}: a list expected"))?;
            let items: Result<Vec<Value>, String> = a.iter().map(|x| from_toml(f, x, refs)).collect();
            FieldData::Array(items.map_err(|e| format!("{name}: {e}"))?)
        } else {
            FieldData::Single(from_toml(f, v, refs).map_err(|e| format!("{name}: {e}"))?)
        };
        match own.iter_mut().find(|o| o.key == f.key) {
            Some(o) => o.data = data,
            None => own.push(Field { key: f.key, type_hash: f.type_hash, source: FieldSource::Inline, data }),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
