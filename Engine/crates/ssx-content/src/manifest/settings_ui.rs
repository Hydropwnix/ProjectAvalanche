use std::collections::BTreeMap;

use serde::Deserialize;
use toml::Spanned;

pub const MAX_CONTROLS: usize = 64;
pub const MAX_LABEL: usize = 64;
pub const MIN_CHOICES: usize = 2;
pub const MAX_CHOICES: usize = 32;
pub const MAX_STEPS: f64 = 10_000.0;
pub const TEXT_CHARS: u32 = 64;
pub const MAX_TEXT_CHARS: u32 = 256;
pub const MAX_NUMBER: f64 = 9_007_199_254_740_992.0;

#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    Toggle,
    Choice { choices: Vec<String> },
    Slider { min: f64, max: f64, step: f64 },
    Number { min: f64, max: f64, step: Option<f64> },
    Text { max_chars: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingControl {
    pub name: String,
    pub label: String,
    pub kind: ControlKind,
    pub default: toml::Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsPage {
    pub controls: Vec<SettingControl>,
}

impl SettingsPage {
    pub fn control(&self, name: &str) -> Option<&SettingControl> {
        self.controls.iter().find(|c| c.name == name)
    }
}

fn whole(n: f64) -> bool {
    n.fract() == 0.0 && n.abs() <= MAX_NUMBER
}

impl SettingControl {
    pub fn check(&self, v: &toml::Value) -> Result<toml::Value, String> {
        let wants_int = matches!(self.default, toml::Value::Integer(_));
        match (&self.kind, v) {
            (ControlKind::Toggle, toml::Value::Boolean(b)) => Ok(toml::Value::Boolean(*b)),
            (ControlKind::Choice { choices }, toml::Value::String(s)) if choices.contains(s) => {
                Ok(toml::Value::String(s.clone()))
            }
            (ControlKind::Choice { .. }, _) => Err("one of the choices expected".into()),
            (ControlKind::Text { max_chars }, toml::Value::String(s)) => {
                if s.chars().count() > *max_chars as usize || s.chars().any(char::is_control) {
                    return Err(format!("one line of at most {max_chars} characters expected"));
                }
                Ok(toml::Value::String(s.clone()))
            }
            (ControlKind::Slider { min, max, step }, v) => number(v, *min, *max, Some(*step), wants_int),
            (ControlKind::Number { min, max, step }, v) => number(v, *min, *max, *step, wants_int),
            (ControlKind::Toggle, _) => Err("true or false expected".into()),
            (ControlKind::Text { .. }, _) => Err("a string expected".into()),
        }
    }
}

fn number(v: &toml::Value, min: f64, max: f64, step: Option<f64>, wants_int: bool) -> Result<toml::Value, String> {
    let n = match v {
        toml::Value::Integer(i) if i.unsigned_abs() <= MAX_NUMBER as u64 => *i as f64,
        toml::Value::Float(f) => *f,
        _ => return Err("a number expected".into()),
    };
    if !n.is_finite() || n < min || n > max {
        return Err(format!("a number from {min} to {max} expected"));
    }
    if let Some(step) = step {
        let k = ((n - min) / step).round();
        if ((n - min) / step - k).abs() > 1e-6 {
            return Err(format!("a number on a step of {step} from {min} expected"));
        }
    }
    if wants_int {
        if !whole(n) {
            return Err("a whole number expected".into());
        }
        return Ok(toml::Value::Integer(n as i64));
    }
    Ok(toml::Value::Float(n))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawKind {
    Toggle,
    Choice,
    Slider,
    Number,
    Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawControl {
    label: String,
    kind: RawKind,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    choices: Option<Vec<String>>,
}

pub(super) type RawPage = BTreeMap<Spanned<String>, Spanned<RawControl>>;

#[derive(Deserialize)]
pub(super) struct UiDoc {
    pub settings: Option<UiSettings>,
}

#[derive(Deserialize)]
pub(super) struct UiSettings {
    pub ui: Option<Spanned<RawPage>>,
}

fn line(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

pub(super) fn build(
    raw: &Spanned<RawPage>,
    settings: &toml::Table,
    err: &mut dyn FnMut(std::ops::Range<usize>, String),
) -> SettingsPage {
    let mut entries: Vec<(&Spanned<String>, &Spanned<RawControl>)> = raw.get_ref().iter().collect();
    if entries.len() > MAX_CONTROLS {
        err(raw.span(), format!("[settings.ui]: {} controls (at most {MAX_CONTROLS})", entries.len()));
        return SettingsPage::default();
    }
    entries.sort_by_key(|(k, _)| k.span().start);
    let mut controls = Vec::new();
    for (key, c) in entries {
        let name = key.get_ref();
        let at = key.span();
        let mut fail = |m: String| err(at.clone(), format!("[settings.ui] {}: {m}", ssx_core::text::quoted(name)));
        let r = c.get_ref();
        if name.is_empty()
            || name.len() > 128
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        {
            fail("a setting on the page is named with 1 to 128 of A-Z a-z 0-9 _ . - (as get reads it)".into());
            continue;
        }
        let Some(default) = settings.get(name.as_str()) else {
            fail("no setting of this name in [settings] (its value is the control's default)".into());
            continue;
        };
        if !line(&r.label, MAX_LABEL) {
            fail(format!("label: 1 to {MAX_LABEL} bytes on one line"));
            continue;
        }
        let range = |fail: &mut dyn FnMut(String)| -> Option<(f64, f64)> {
            match (r.min, r.max) {
                (Some(min), Some(max)) if min.is_finite() && max.is_finite() && min < max => {
                    if min.abs() > MAX_NUMBER || max.abs() > MAX_NUMBER {
                        fail(format!("min and max within ±{MAX_NUMBER}"));
                        return None;
                    }
                    Some((min, max))
                }
                _ => {
                    fail("min and max: finite numbers, min below max".into());
                    None
                }
            }
        };
        let extra = |names: &[(&str, bool)], fail: &mut dyn FnMut(String)| {
            let given: Vec<&str> = names.iter().filter(|(_, g)| *g).map(|(n, _)| *n).collect();
            if given.is_empty() {
                return false;
            }
            fail(format!("this kind takes no {}", given.join(", ")));
            true
        };
        let kind = match r.kind {
            RawKind::Toggle => {
                let given = [("min", r.min.is_some()), ("max", r.max.is_some()), ("step", r.step.is_some())];
                if extra(&given, &mut fail) || extra(&[("choices", r.choices.is_some())], &mut fail) {
                    continue;
                }
                ControlKind::Toggle
            }
            RawKind::Choice => {
                let given = [("min", r.min.is_some()), ("max", r.max.is_some()), ("step", r.step.is_some())];
                if extra(&given, &mut fail) {
                    continue;
                }
                let choices = r.choices.clone().unwrap_or_default();
                let mut sorted: Vec<&String> = choices.iter().collect();
                sorted.sort();
                sorted.dedup();
                if !(MIN_CHOICES..=MAX_CHOICES).contains(&choices.len())
                    || sorted.len() != choices.len()
                    || !choices.iter().all(|c| line(c, MAX_LABEL))
                {
                    fail(format!(
                        "choices: {MIN_CHOICES} to {MAX_CHOICES} different strings of 1 to {MAX_LABEL} bytes on one line"
                    ));
                    continue;
                }
                ControlKind::Choice { choices }
            }
            RawKind::Slider | RawKind::Number => {
                if extra(&[("choices", r.choices.is_some())], &mut fail) {
                    continue;
                }
                let Some((min, max)) = range(&mut fail) else { continue };
                let step = match (r.kind, r.step) {
                    (_, Some(s)) if s.is_finite() && s > 0.0 && (max - min) / s <= MAX_STEPS => Some(s),
                    (RawKind::Number, None) => None,
                    _ => {
                        fail(format!("step: a number above 0, at most {MAX_STEPS} steps from min to max"));
                        continue;
                    }
                };
                match (r.kind, step) {
                    (RawKind::Slider, Some(step)) => ControlKind::Slider { min, max, step },
                    _ => ControlKind::Number { min, max, step },
                }
            }
            RawKind::Text => {
                if extra(&[("min", r.min.is_some()), ("step", r.step.is_some())], &mut fail)
                    || extra(&[("choices", r.choices.is_some())], &mut fail)
                {
                    continue;
                }
                let max_chars = match r.max {
                    None => TEXT_CHARS,
                    Some(m) if whole(m) && (1.0..=f64::from(MAX_TEXT_CHARS)).contains(&m) => m as u32,
                    Some(_) => {
                        fail(format!("max: the most characters, 1 to {MAX_TEXT_CHARS}"));
                        continue;
                    }
                };
                ControlKind::Text { max_chars }
            }
        };
        let mut control = SettingControl { name: name.clone(), label: r.label.clone(), kind, default: default.clone() };
        match control.check(default) {
            Ok(v) => control.default = v,
            Err(e) => {
                fail(format!("its value in [settings]: {e}"));
                continue;
            }
        }
        controls.push(control);
    }
    SettingsPage { controls }
}
