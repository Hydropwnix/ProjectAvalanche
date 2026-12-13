use super::quicktrack::{Row, rows_value};
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{FeEnv, FrontEnd, screens};

#[derive(Clone, Debug, Default)]
pub struct Awards {
    pub active: bool,
    pub rows: Vec<Row>,
}

pub fn activate(fe: &mut FrontEnd) {
    let row = |item: &str, enabled: bool, advance: Option<&'static str>| Row {
        item: item.to_string(),
        enabled,
        focusable: true,
        advance,
        ..Row::default()
    };
    fe.awards.rows =
        vec![row("Awards Screen", false, None), row("Go To Race Results", true, Some("A_GameAdvanceScreen"))];
    fe.awards.active = true;
    fe.publish.extend(["dp_debug_menu".into(), "dp_debug_menu_index".into()]);
}

pub fn deactivate(fe: &mut FrontEnd) {
    fe.awards.active = false;
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    if action == "A_GameAdvanceScreen" {
        fe.go_to_screen(env, screens::id::EXPLORE_RESULTS);
    }
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, dp: &str) -> Option<Value> {
    match dp {
        "dp_debug_menu" => Some(rows_value(cx, &fe.awards.rows)),
        "dp_debug_menu_index" => Some(Value::Number(0.0)),
        _ => None,
    }
}
