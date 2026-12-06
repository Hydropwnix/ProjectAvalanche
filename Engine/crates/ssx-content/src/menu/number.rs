use super::limits;

pub fn stepped(value: f64, min: f64, max: f64, step: f64, up: bool) -> Option<f64> {
    let k = (value - min) / step;
    let next = if up { (k + 1e-9).floor() + 1.0 } else { (k - 1e-9).ceil() - 1.0 };
    let places = places(min).max(places(step));
    let v = rounded(min + next * step, places).clamp(min, max);
    ((v - value).abs() > step * 1e-9).then_some(v)
}

const MAX_PLACES: usize = 17;

fn places(x: f64) -> usize {
    format!("{x}").split_once('.').map_or(0, |(_, f)| f.len()).min(MAX_PLACES)
}

fn rounded(x: f64, places: usize) -> f64 {
    format!("{x:.places$}").parse().unwrap_or(x)
}

pub fn number_text(v: f64, decimals: u8) -> String {
    let s = format!("{:.*}", usize::from(decimals.min(limits::DECIMALS)), v);
    match s.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_string(),
        _ => s,
    }
}

pub fn parse_number(text: &str, min: f64, max: f64, decimals: u8) -> Result<f64, String> {
    let t = text.trim().replace(',', ".");
    let ok = !t.is_empty() && t.len() <= 32 && t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'));
    let v: f64 = match t.parse() {
        Ok(v) if ok && f64::is_finite(v) => v,
        _ => return Err(format!("\"{}\" is not a number", text.chars().take(32).collect::<String>())),
    };
    let scale = 10f64.powi(i32::from(decimals.min(limits::DECIMALS)));
    let v = (v * scale).round() / scale;
    if v < min || v > max {
        return Err(format!(
            "{} is outside {} … {}",
            number_text(v, decimals),
            number_text(min, decimals),
            number_text(max, decimals)
        ));
    }
    Ok(v)
}
