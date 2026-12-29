use super::super::tests::Fake;
use super::*;
use std::time::{Duration, Instant};

fn chars(text: &str) -> Vec<TextInput> {
    text.chars().map(TextInput::Char).collect()
}

fn keys(text: &str) -> Vec<Typed> {
    let press = |c| match c {
        '^' => Typed::Paste,
        '~' => Typed::Input(TextInput::Enter),
        c => Typed::Input(TextInput::Char(c)),
    };
    text.chars().map(press).collect()
}

fn until_over(pasting: &mut Pasting, clipboard: &mut SystemClipboard) -> Vec<TextInput> {
    let start = Instant::now();
    loop {
        let out = pasting.frame(clipboard, Vec::new());
        if pasting.asked.is_none() {
            return out;
        }
        assert!(out.is_empty() && start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_paste_keeps_its_place_among_the_keys() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    *fake.text.lock().unwrap() = Some("two\r\nthree\t".into());
    let mut pasting = Pasting::default();
    let slow = fake.hangs.lock().unwrap();
    assert_eq!(pasting.frame(&mut clipboard, keys("one")), chars("one"));
    assert_eq!(pasting.frame(&mut clipboard, keys("-^+")), chars("-"));
    assert_eq!(pasting.frame(&mut clipboard, keys("!")), []);
    assert_eq!(pasting.frame(&mut clipboard, keys("~^")), []);
    drop(slow);
    let mut want = chars("twothree+!");
    want.push(TextInput::Enter);
    assert_eq!(until_over(&mut pasting, &mut clipboard), want);
    assert_eq!(pasting.frame(&mut clipboard, keys("x")), chars("x"));
    assert_eq!(*fake.asked.lock().unwrap(), 1);
}

#[test]
fn a_failed_paste_loses_no_key() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    for refusal in [None, Some(ClipboardError::ClipboardNotSupported)] {
        fake.says.lock().unwrap().extend(refusal);
        let mut pasting = Pasting::default();
        let mut out = pasting.frame(&mut clipboard, keys("^a"));
        out.extend(pasting.frame(&mut clipboard, keys("b")));
        if pasting.asked.is_some() {
            out.extend(until_over(&mut pasting, &mut clipboard));
        }
        assert_eq!(out, chars("ab"));
    }
}

#[test]
fn a_paste_ends_with_its_field() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    *fake.text.lock().unwrap() = Some("for the last field".into());
    let mut pasting = Pasting::default();
    assert_eq!(pasting.frame(&mut clipboard, keys("^")), []);
    pasting.stop();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(pasting.frame(&mut clipboard, keys("n")), chars("n"));
}

#[test]
fn a_pasted_text_is_bounded() {
    assert_eq!(pasted(&"\u{0}\u{1b}x".repeat(1_000_000)), chars(&"x".repeat(MAX_LEN)));
    assert_eq!(pasted("\r\n"), []);
}
