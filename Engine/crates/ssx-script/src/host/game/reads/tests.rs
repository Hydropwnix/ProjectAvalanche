use super::*;

#[test]
fn every_registered_name_has_a_tier_and_typed_text_is_never_read() {
    for name in ["HUD_TrickGrabName", "HUD_Score", "HUDMESSAGE_Title", "RESULT_DeathBody", "PAUSE_IsPaused"] {
        assert_eq!(tier(name), Tier::Hud, "{name}");
    }
    for name in ["EQUIPMENT_current_state", "GLOBE_DropPanelData", "FE_BankAmount", "EXPLORE_RivalPanelData"] {
        assert_eq!(tier(name), Tier::FrontEnd, "{name}");
    }
    for name in [
        "KEYBOARD_Text",
        "SSXLOGIN_Email",
        "LOGIN_Password",
        "USER_Gamertag",
        "ACTIVITYFEED_Items",
        "RECOMMENDS_List",
        "LIVEEVENT_Name",
        "POPUP_dialogmsg",
        "FE_PopupBody",
        "HUD_LeaderName",
        "HUDMESSAGE_RIVAL_RivalName",
        "",
        "HUDX_Nothing",
    ] {
        assert_eq!(tier(name), Tier::Never, "{name}");
    }
    for f in HUD_FAMILIES {
        assert!(!FRONT_END_FAMILIES.contains(f), "{f}");
    }
}

#[test]
fn the_reads_a_frame_are_capped_per_package_and_kind() {
    let mut r = ReadsState::default();
    for _ in 0..READS_PER_FRAME {
        r.take("a", false).unwrap();
        r.take("a", true).unwrap();
    }
    let e = r.take("a", false).unwrap_err();
    assert!(e.contains("more than 64 front-end reads"), "{e}");
    assert!(r.take("a", true).unwrap_err().contains("HUD reads"));
    r.take("b", false).unwrap();
    r.new_frame();
    r.take("a", false).unwrap();
    r.take("a", true).unwrap();
}

#[test]
fn the_pad_axes_are_clamped_and_never_nan() {
    let a = PadAxes::checked([1.5, f32::NAN], [-3.0, f32::INFINITY], [f32::NEG_INFINITY, 2.0]);
    assert_eq!(a, PadAxes { left: [1.0, 0.0], right: [-1.0, 0.0], triggers: [0.0, 1.0] });
    let b = PadAxes::checked([0.25, -0.5], [0.0, 1.0], [-0.5, 0.75]);
    assert_eq!(b, PadAxes { left: [0.25, -0.5], right: [0.0, 1.0], triggers: [0.0, 0.75] });
}

#[test]
fn a_value_is_found_by_its_registered_name() {
    static A: &[(u16, &str)] = &[(0x142, "HUD_TrickGrabName"), (0x130, "HUD_Score")];
    static B: &[(u16, &str)] = &[(7, "HUD_Score")];
    let mut r = ReadsState::default();
    assert_eq!(r.id_of(A, "HUD_Score"), Some(0x130));
    assert_eq!(r.id_of(A, "HUD_Nothing"), None);
    assert_eq!(r.id_of(B, "HUD_Score"), Some(7));
}

#[test]
fn the_running_trick_is_raised_when_it_changes() {
    let hud = |name: &str, points: f64| {
        let mut v = BTreeMap::new();
        v.insert(TRICK_NAME, NetValue::String(name.as_bytes().to_vec()));
        v.insert(TRICK_TIER, NetValue::Number(1.0));
        v.insert(COMBO_POINTS, NetValue::Number(points));
        v.insert(COMBO_LEVEL, NetValue::Number(2.0));
        HudView { names: &[], values: v, objects: BTreeMap::new() }
    };
    let mut r = ReadsState::default();
    assert_eq!(r.trick_changed(Some(&HudView::default())), None);
    let t = r.trick_changed(Some(&hud("BS 360 Rocket", 1200.0))).unwrap();
    assert_eq!((t.name.as_str(), t.tier, t.points, t.combo), ("BS 360 Rocket", 1, 1200.0, 2));
    assert_eq!(r.trick_changed(Some(&hud("BS 360 Rocket", 1200.0))), None);
    assert_eq!(r.trick_changed(None), None);
    assert!(r.trick_changed(Some(&hud("BS 360 Rocket", f64::NAN))).is_some_and(|t| t.points == 0.0));
}
