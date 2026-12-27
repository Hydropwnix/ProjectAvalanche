use super::*;

#[test]
fn a_network_session_holds_the_switches_back() {
    let s = RuleSwitches { unlimited_rewinds: true, ..RuleSwitches::OFF };
    set(s, "cheats");
    assert_eq!(session(), SessionRules::all_by(s, "cheats"));
    assert_eq!(session().by("rewinds.unlimited"), Some("cheats"));
    hold(true);
    assert_eq!(session(), SessionRules::OFF);
    hold_online(true);
    hold(false);
    assert_eq!(session(), SessionRules::OFF, "a Global Event holds them on its own");
    hold_online(false);
    assert_eq!(current(), s);
    let mut two = SessionRules::OFF;
    two.set("gear.neverWears", RuleValue::Bool(true), "a").unwrap();
    two.set("rewinds.unlimited", RuleValue::Bool(true), "b").unwrap();
    set_session(two.clone());
    assert_eq!(session(), two);
    set(RuleSwitches::OFF, "cheats");
    assert_eq!(session(), SessionRules::OFF, "off names no package");
}
