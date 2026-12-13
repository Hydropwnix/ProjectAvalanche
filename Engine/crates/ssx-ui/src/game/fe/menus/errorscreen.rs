use super::quicktrack::{Row, rows_value};
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::FrontEnd;
use crate::game::values::UiValues;

pub const LAST_ERROR_MESSAGE: u16 = 0x6D;

pub fn rows(fe: &FrontEnd, values: &UiValues) -> Vec<Row> {
    rows_for(fe.screen, values.str(LAST_ERROR_MESSAGE), crate::game::fe::revived::error_back_action(fe))
}

pub fn rows_for(screen: u32, message: &str, back: Option<&'static str>) -> Vec<Row> {
    let quit = match screen {
        0x38 => Some("A_TrackResetToDropSelect"),
        0x39 => Some("Quit"),
        _ => None,
    };
    let row = |item: String, advance: Option<&'static str>| Row {
        item,
        enabled: true,
        focusable: false,
        back,
        advance,
        ..Row::default()
    };
    vec![row("An Error Occurred".to_string(), None), row(message.to_string(), None), row("Quit".to_string(), quit)]
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, values: &UiValues, dp: &str) -> Option<Value> {
    match dp {
        "dp_error_list_data" => Some(rows_value(cx, &rows(fe, values))),
        "dp_error_list_index" => Some(Value::Number(2.0)),
        _ => None,
    }
}

pub fn action(fe: &mut FrontEnd, env: &mut crate::game::fe::FeEnv, action: &str) {
    if action == "ErrorMsg" {
        fe.go_to_screen(env, 0x39);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_are_the_error_lists() {
        let rows = rows_for(0x38, "no connection", None);
        let items: Vec<&str> = rows.iter().map(|r| r.item.as_str()).collect();
        assert_eq!(items, ["An Error Occurred", "no connection", "Quit"]);
        assert!(rows.iter().all(|r| r.enabled && !r.focusable && r.back.is_none() && r.highlight.is_empty()));
        assert_eq!(rows[2].advance, Some("A_TrackResetToDropSelect"));
        assert_eq!(rows_for(0x39, "", None)[2].advance, Some("Quit"));
        assert_eq!(rows_for(0, "", None)[2].advance, None);
        let back = Some(crate::game::fe::revived::SCREEN_BACK);
        assert!(rows_for(0, "", back).iter().all(|r| r.back == back && r.advance.is_none_or(|a| a == "Quit")));
    }
}
