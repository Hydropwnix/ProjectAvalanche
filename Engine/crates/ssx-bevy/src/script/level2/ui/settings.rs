use ssx_content::manifest::ControlKind;
use ssx_content::menu::{Edit, Kind, Page, Row, SETTINGS_PAGE, Value, limits};
use ssx_script::host::settings::PageValues;

// PORT(choice): a settings page's number without a step shows and takes as many decimals as its bounds and the
// manifest's value have, at least 2 (a whole-number setting none), at most 6, and steps by one of its last decimal
// (more when that would be over 1 000 000 steps); the console had no packages' settings.
const MIN_DECIMALS: u8 = 2;

fn row_id(k: usize) -> String {
    format!("s{}", k + 1)
}

fn control_of(row: &str) -> Option<usize> {
    let n: usize = row.strip_prefix('s')?.parse().ok()?;
    n.checked_sub(1)
}

fn number_of(v: &toml::Value) -> Option<f64> {
    match v {
        toml::Value::Integer(i) => Some(*i as f64),
        toml::Value::Float(f) => Some(*f),
        _ => None,
    }
}

fn decimals(v: f64) -> u8 {
    (0..limits::DECIMALS).find(|&d| (v * 10f64.powi(i32::from(d))).fract().abs() < 1e-9).unwrap_or(limits::DECIMALS)
}

pub(super) fn page(p: &PageValues, title: &str, subtitle: &str) -> Page {
    let rows = p.page.controls.iter().enumerate().map(|(k, c)| {
        let value = p.values.iter().find(|(n, _)| *n == c.name).map_or(&c.default, |(_, v)| v);
        let whole = matches!(c.default, toml::Value::Integer(_));
        let kind = match &c.kind {
            ControlKind::Toggle => Kind::Toggle { on: value.as_bool().unwrap_or(false) },
            ControlKind::Choice { choices } => {
                let index = choices.iter().position(|x| Some(x.as_str()) == value.as_str()).unwrap_or(0);
                Kind::Choice { values: choices.clone(), index }
            }
            ControlKind::Slider { min, max, step } => {
                let value = number_of(value).unwrap_or(*min).clamp(*min, *max);
                Kind::Slider { min: *min, max: *max, step: *step, value, text: None }
            }
            ControlKind::Number { min, max, step } => {
                let value = number_of(value).unwrap_or(*min).clamp(*min, *max);
                let shown = [*min, *max, number_of(&c.default).unwrap_or(0.0), step.unwrap_or(1.0)];
                let decimals = match (whole, step) {
                    (true, _) => 0,
                    (false, Some(_)) => shown.iter().map(|v| decimals(*v)).max().unwrap_or(0),
                    (false, None) => shown.iter().map(|v| decimals(*v)).max().unwrap_or(0).max(MIN_DECIMALS),
                };
                let step = step.unwrap_or_else(|| {
                    let unit = 10f64.powi(-i32::from(decimals));
                    let fine = (max - min) / limits::STEPS;
                    if fine <= unit { unit } else { (fine / unit).ceil() * unit }
                });
                Kind::Number { min: *min, max: *max, step, decimals, value }
            }
            ControlKind::Text { max_chars } => {
                Kind::Text { value: value.as_str().unwrap_or_default().to_string(), max_len: *max_chars as usize }
            }
        };
        Row {
            id: row_id(k),
            label: c.label.clone(),
            description: String::new(),
            enabled: true,
            picture: None,
            input: false,
            kind,
        }
    });
    Page {
        id: SETTINGS_PAGE.to_string(),
        title: title.to_string(),
        subtitle: subtitle.to_string(),
        rows: rows.collect(),
    }
}

pub(super) fn edit(p: &PageValues, row: &str, e: &Edit) -> Option<(String, toml::Value)> {
    let c = p.page.controls.get(control_of(row)?)?;
    let v = match (&c.kind, e) {
        (ControlKind::Toggle, Edit::Toggle(b)) => toml::Value::Boolean(*b),
        (ControlKind::Choice { choices }, Edit::Choice(i)) => toml::Value::String(choices.get(*i)?.clone()),
        (ControlKind::Slider { .. }, Edit::Slider(n)) | (ControlKind::Number { .. }, Edit::Number(n)) => {
            toml::Value::Float(*n)
        }
        (ControlKind::Text { .. }, Edit::Text(s)) => toml::Value::String(s.clone()),
        _ => return None,
    };
    Some((c.name.clone(), v))
}

fn value_of(kind: &Kind) -> Option<Value> {
    Some(match kind {
        Kind::Toggle { on } => Value::Bool(*on),
        Kind::Choice { index, .. } => Value::Index(*index),
        Kind::Slider { value, .. } | Kind::Number { value, .. } => Value::Number(*value),
        Kind::Text { value, .. } => Value::Text(value.clone()),
        _ => return None,
    })
}

pub(super) fn changed(old: &PageValues, new: &PageValues) -> Vec<(String, Value)> {
    let (a, b) = (page(old, "", ""), page(new, "", ""));
    a.rows
        .iter()
        .zip(&b.rows)
        .filter(|(x, y)| x.kind != y.kind)
        .filter_map(|(_, y)| Some((y.id.clone(), value_of(&y.kind)?)))
        .collect()
}

pub(super) fn shown(p: &PageValues, row: &str) -> Option<Value> {
    page(p, "", "").rows.iter().find(|r| r.id == row).and_then(|r| value_of(&r.kind))
}

#[cfg(test)]
mod tests {
    use ssx_content::manifest::{SettingControl, SettingsPage};
    use ssx_content::menu::Menu;

    use super::*;

    fn control(name: &str, kind: ControlKind, default: toml::Value) -> SettingControl {
        SettingControl { name: name.into(), label: name.to_uppercase(), kind, default }
    }

    fn page_values() -> PageValues {
        let controls = vec![
            control("hud", ControlKind::Toggle, toml::Value::Boolean(true)),
            control("mode", ControlKind::Choice { choices: vec!["a".into(), "b".into()] }, toml::Value::from("b")),
            control("size", ControlKind::Slider { min: 0.5, max: 2.0, step: 0.1 }, toml::Value::Float(1.0)),
            control("laps", ControlKind::Number { min: 1.0, max: 99.0, step: Some(1.0) }, toml::Value::Integer(3)),
            control("far", ControlKind::Number { min: 0.0, max: 9.0e15, step: None }, toml::Value::Integer(0)),
            control("gain", ControlKind::Number { min: 0.0, max: 1.5, step: None }, toml::Value::Float(0.25)),
            control("name", ControlKind::Text { max_chars: 12 }, toml::Value::from("x")),
        ];
        let values = vec![("size".into(), toml::Value::Float(1.5)), ("name".into(), toml::Value::from("Moby"))];
        let (title, about) = ("Pkg".into(), String::new());
        PageValues { package: "pkg".into(), page: SettingsPage { controls }, values, title, about }
    }

    #[test]
    fn a_settings_page_is_a_page_the_model_takes() {
        let pv = page_values();
        let p = page(&pv, "Settings", "Pkg");
        assert_eq!(p.id, SETTINGS_PAGE);
        let menu = Menu { package: "pkg".into(), title: "Pkg".into(), description: String::new(), pages: vec![p] };
        menu.check().unwrap();
        let rows = &menu.pages[0].rows;
        assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["s1", "s2", "s3", "s4", "s5", "s6", "s7"]);
        assert_eq!(rows[1].kind, Kind::Choice { values: vec!["a".into(), "b".into()], index: 1 });
        assert!(matches!(rows[2].kind, Kind::Slider { value, .. } if value == 1.5), "the player's value");
        assert!(matches!(rows[3].kind, Kind::Number { decimals: 0, step, .. } if step == 1.0));
        assert!(matches!(rows[4].kind, Kind::Number { decimals: 0, step, .. } if step >= 9.0e9 && step.fract() == 0.0));
        assert!(matches!(rows[5].kind, Kind::Number { decimals: 2, step, .. } if (step - 0.01).abs() < 1e-12));
        assert_eq!(rows[6].kind, Kind::Text { value: "Moby".into(), max_len: 12 });
    }

    #[test]
    fn an_edit_names_its_setting() {
        let pv = page_values();
        assert_eq!(edit(&pv, "s1", &Edit::Toggle(false)), Some(("hud".into(), toml::Value::Boolean(false))));
        assert_eq!(edit(&pv, "s2", &Edit::Choice(0)), Some(("mode".into(), toml::Value::from("a"))));
        assert_eq!(edit(&pv, "s4", &Edit::Number(7.0)), Some(("laps".into(), toml::Value::Float(7.0))));
        assert_eq!(edit(&pv, "s7", &Edit::Text("Elise".into())), Some(("name".into(), toml::Value::from("Elise"))));
        for (row, e) in [("s2", Edit::Choice(5)), ("s1", Edit::Text("x".into())), ("s9", Edit::Toggle(true))] {
            assert_eq!(edit(&pv, row, &e), None, "{row}");
        }
        assert_eq!(edit(&pv, "s0", &Edit::Toggle(true)), None);
        assert_eq!(edit(&pv, "x1", &Edit::Toggle(true)), None);
    }

    #[test]
    fn a_changed_value_is_a_row_value() {
        let old = page_values();
        let mut new = old.clone();
        new.values = vec![("hud".into(), toml::Value::Boolean(false)), ("size".into(), toml::Value::Float(1.5))];
        let changed = changed(&old, &new);
        assert_eq!(changed, [("s1".into(), Value::Bool(false)), ("s7".into(), Value::Text("x".into()))]);
    }
}
