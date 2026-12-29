use super::*;

fn key(n: u8) -> [u8; 8] {
    [n; 8]
}

fn others(names: &[&str]) -> Vec<([u8; 8], String)> {
    names.iter().map(|n| (key(n.as_bytes()[0]), (*n).to_string())).collect()
}

fn told(r: &mut Roster, now: f64, names: &[&str]) -> Vec<(What, Vec<String>)> {
    let lines = r.step(now, &others(names));
    lines.into_iter().map(|s| (s.what, s.named.into_iter().map(|(n, _)| n).collect())).collect()
}

fn is(what: What, names: &[&str]) -> (What, Vec<String>) {
    (what, names.iter().map(|n| (*n).to_string()).collect())
}

#[test]
fn the_first_roster_says_who_is_there_and_the_next_who_comes_and_goes() {
    let mut r = Roster::default();
    assert_eq!(told(&mut r, 0.0, &["bob"]), [is(What::Here, &["bob"])]);
    assert_eq!(told(&mut r, 1.0, &["bob", "carol"]), [is(What::Joined, &["carol"])]);
    assert_eq!(told(&mut r, 2.0, &["bob", "carol"]), []);
    assert_eq!(told(&mut r, 50.0, &["carol"]), []);
    assert_eq!(told(&mut r, 64.0, &["carol"]), []);
    assert_eq!(told(&mut r, 65.0, &["carol"]), [is(What::Left, &["bob"])]);
    assert_eq!(told(&mut r, 200.0, &["carol"]), []);
    assert_eq!(told(&mut r, 201.0, &["carol", "bob"]), [is(What::Joined, &["bob"])]);
    assert_eq!(told(&mut Roster::default(), 0.0, &[]), [is(What::Alone, &[])]);
}

#[test]
fn a_short_absence_says_nothing_and_one_who_flaps_is_told_once_a_minute() {
    let mut r = Roster::default();
    told(&mut r, 0.0, &["bob"]);
    assert_eq!(told(&mut r, 100.0, &[]), []);
    assert_eq!(told(&mut r, 114.0, &["bob"]), []);
    let mut lines = 0;
    for second in 120..720 {
        let there: &[&str] = if second % 40 < 20 { &["bob"] } else { &[] };
        lines += told(&mut r, f64::from(second), there).len();
    }
    assert!((5..=10).contains(&lines), "{lines} in ten minutes");
}

#[test]
fn a_burst_is_one_line_and_the_lines_are_paced() {
    let mut r = Roster::default();
    told(&mut r, 0.0, &[]);
    let names: Vec<String> = (b'a'..=b'z').map(|c| char::from(c).to_string()).collect();
    let some = |n: usize| names[..n].iter().map(String::as_str).collect::<Vec<_>>();
    for (at, n) in [(1.0, 1), (1.1, 2), (1.2, 3)] {
        assert_eq!(told(&mut r, at, &some(n)).len(), 1);
    }
    for tenth in 13..110 {
        let n = (tenth as usize / 5).min(26);
        assert_eq!(told(&mut r, f64::from(tenth) / 10.0, &some(n.max(3))), [], "at {tenth}");
    }
    let one = told(&mut r, 11.3, &some(26));
    assert_eq!((one.len(), one[0].1.len()), (1, 23), "all who came since, in one line");
    assert_eq!(told(&mut r, 100.0, &[]), []);
    assert_eq!(told(&mut r, 115.0, &[])[0].1.len(), 26);
    for n in 0..5_000_u32 {
        let key = u64::from(n).to_be_bytes();
        r.step(200.0 + f64::from(n), &[(key, "x".into())]);
    }
    assert!(r.told.len() < 100, "{}", r.told.len());
}
