use super::*;

#[derive(Clone, Copy, Debug)]
enum Step {
    Entry(i32, &'static str),
    Load,
}

const STEPS: [Step; 11] = [
    Step::Entry(SET, "none"),
    Step::Entry(SET, "left"),
    Step::Entry(SET, "full"),
    Step::Entry(SET, "hud"),
    Step::Entry(PUSH, "left"),
    Step::Entry(PUSH, "full"),
    Step::Entry(PUSH, "hud"),
    Step::Entry(PUSH, "glow"),
    Step::Entry(POP, ""),
    Step::Entry(3, "full"),
    Step::Load,
];

fn run(steps: &[Step]) -> Shown {
    let mut s = Shown::default();
    for step in steps {
        match *step {
            Step::Entry(a, state) => s.publish(a, state),
            Step::Load => s.update_state(),
        }
    }
    s
}

#[test]
fn the_dimmer_class_publish_and_update_state() {
    use Step::*;
    let s = run(&[Entry(SET, "left")]);
    assert_eq!((s.stack.as_slice(), s.current.as_str(), &s.label), (&["left".to_string()][..], "none", &None));
    let s = run(&[Entry(SET, "left"), Load, Entry(SET, "full"), Load]);
    assert_eq!((s.current.as_str(), s.label.clone()), ("full", Some(("left".into(), "full".into()))));
    let s = run(&[Entry(PUSH, "full"), Entry(POP, ""), Entry(POP, ""), Entry(PUSH, "glow"), Entry(SET, "glow")]);
    assert_eq!((s.stack, s.current.as_str()), (vec!["none".to_string()], "none"));
    assert_eq!(s.label, Some(("full".into(), "none".into())));
    let s = run(&[Entry(PUSH, "full"), Entry(PUSH, "hud")]);
    assert_eq!((s.current.as_str(), s.label.clone()), ("hud", Some(("none".into(), "full".into()))));
}

#[test]
fn every_state_the_game_makes_is_rebuilt() {
    let mut seqs: Vec<Vec<Step>> = vec![Vec::new()];
    let mut checked = 0;
    for _ in 0..5 {
        let mut next = Vec::new();
        for seq in &seqs {
            for step in STEPS {
                let mut s = seq.clone();
                s.push(step);
                let target = run(&s);
                let mut fresh = Shown::default();
                for (a, state) in entries_for(&target) {
                    fresh.publish(a, &state);
                }
                assert_eq!(fresh, target, "{s:?}");
                checked += 1;
                next.push(s);
            }
        }
        seqs = next;
    }
    assert_eq!(checked, 11 + 121 + 1331 + 14641 + 161051);
}

#[test]
fn a_state_no_entries_reach_gets_its_stack() {
    let odd = Shown { stack: vec!["full".into()], current: "none".into(), label: Some(("none".into(), "full".into())) };
    assert_eq!(entries_for(&odd), vec![(SET, "full".to_string())]);
    assert_eq!(unlabelled_way("full", "left"), Some(vec!["hud", "left"]));
    assert_eq!(unlabelled_way("left", "left"), Some(vec![]));
    assert_eq!(unlabelled_way("full", "none"), None);
    assert_eq!(unlabelled_way("glow", "none"), None);
}
