use super::super::schema::{FieldType, RecordSchema, Scalar};

const F32_MAX: f64 = f32::MAX as f64;

fn outside(ty: &FieldType) -> Vec<toml::Value> {
    use toml::Value as V;
    match ty {
        FieldType::Scalar(Scalar::Float { min, max, .. }) => {
            let mut v = Vec::new();
            if *min > -F32_MAX {
                v.push(V::Float(if *min > 0.0 { 0.0 } else { min - 1.0 }));
            }
            if *max < F32_MAX {
                v.push(V::Float(max + 1.0));
            }
            v
        }
        FieldType::Scalar(Scalar::Int { min, max }) => {
            [min.checked_sub(1), max.checked_add(1)].into_iter().flatten().map(V::Integer).collect()
        }
        FieldType::Scalar(Scalar::IntOf(values)) => {
            let first = values.iter().min().copied().unwrap_or(0);
            (first..).find(|v| !values.contains(v)).map(V::Integer).into_iter().collect()
        }
        FieldType::Scalar(Scalar::Text { one_of, .. }) if !one_of.is_empty() => {
            vec![V::String("not_one_of_these".into())]
        }
        FieldType::Scalar(Scalar::Text { max, .. }) if *max < 1 << 16 => vec![V::String("a".repeat(max + 1))],
        FieldType::Tuple(items) => match items.first() {
            Some(first) if items.iter().all(|i| i == first) => {
                outside(first).into_iter().map(|x| V::Array(vec![x; items.len()])).collect()
            }
            _ => Vec::new(),
        },
        FieldType::List { elem, .. } => outside(elem).into_iter().map(|x| V::Array(vec![x])).collect(),
        _ => Vec::new(),
    }
}

fn at<'a>(t: &'a toml::Table, path: &[&str]) -> Option<&'a toml::Value> {
    let (last, up) = path.split_last()?;
    let mut here = t;
    for k in up {
        here = here.get(*k)?.as_table()?;
    }
    here.get(*last)
}

fn set(t: &mut toml::Table, path: &[&str], v: toml::Value) -> Option<()> {
    let (last, up) = path.split_last()?;
    let mut here = t;
    for k in up {
        here = here.get_mut(*k)?.as_table_mut()?;
    }
    here.insert(last.to_string(), v);
    Some(())
}

pub fn refused_outside(
    rs: &RecordSchema,
    sample: &str,
    prefix: &[&str],
    reader: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let base: toml::Table = toml::from_str(sample).map_err(|e| format!("the sample: {e}"))?;
    if !reader(sample) {
        return Err(format!("{}: the reader refuses the sample", rs.name));
    }
    let mut given = Vec::new();
    for (path, f) in rs.flat() {
        if path.contains("[]") {
            continue;
        }
        let keys: Vec<&str> = prefix.iter().copied().chain(path.split('.')).collect();
        let Some(here) = at(&base, &keys) else { continue };
        given.push(path.clone());
        let mut cases = outside(&f.ty);
        match &f.ty {
            FieldType::List { min, max, .. } => {
                if let Some(first) = here.as_array().and_then(|a| a.first()) {
                    cases.push(toml::Value::Array(vec![first.clone(); max + 1]));
                }
                if *min > 0 {
                    cases.push(toml::Value::Array(Vec::new()));
                }
            }
            FieldType::Map { value, .. } => {
                if let Some((k, _)) = here.as_table().and_then(|t| t.iter().next()) {
                    for v in outside(value) {
                        let mut t = here.as_table().cloned().unwrap_or_default();
                        t.insert(k.clone(), v);
                        cases.push(toml::Value::Table(t));
                    }
                }
            }
            _ => {}
        }
        for v in cases {
            let mut t = base.clone();
            set(&mut t, &keys, v.clone()).ok_or_else(|| format!("{path}: not settable in the sample"))?;
            let text = toml::to_string(&t).map_err(|e| format!("{path}: {e}"))?;
            if reader(&text) {
                return Err(format!("{}: {path} = {v} is taken by the reader (the schema states {})", rs.name, f.ty));
            }
        }
    }
    Ok(given)
}

pub fn paths(rs: &RecordSchema) -> Vec<String> {
    rs.flat().into_iter().map(|(p, _)| p).filter(|p| !p.contains("[]")).collect()
}
