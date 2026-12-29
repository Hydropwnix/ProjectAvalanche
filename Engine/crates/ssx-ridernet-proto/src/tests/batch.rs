use crate::batch::{
    Entry, MAX_BYTES, MAX_ENTRIES, MAX_PATH, MAX_RECORD_HEAD, Malformed, Record, ends, entry_bytes, read_entries,
    write_entry,
};
use crate::notifications::{Frame, MAX_PUSHED_BYTES};

#[test]
fn a_batch_reads_back_in_its_order() {
    let frame = Frame { connection: 7, ack: 3 };
    let named = frame.header().expect("a connection");
    let mut batch = Vec::new();
    write_entry(&mut batch, "/v1/a/one", None, b"{}");
    write_entry(&mut batch, "/v1/a/two", Some(&named), b"not\njson 5 7 3\n");
    write_entry(&mut batch, "/v1/a/one", None, b"");
    let sizes = [("/v1/a/one", None, 2), ("/v1/a/two", Some(named.as_str()), 15), ("/v1/a/one", None, 0)];
    let counted: usize = sizes.into_iter().map(|(path, frame, body)| entry_bytes(path, frame, body)).sum();
    assert_eq!(batch.len(), counted);
    let entries = read_entries(&batch).expect("reads");
    let one = |body| Entry { path: "/v1/a/one", frame: None, body };
    let two = Entry { path: "/v1/a/two", frame: Some("7 3"), body: b"not\njson 5 7 3\n" };
    assert_eq!(entries, [one(&b"{}"[..]), two, one(&b""[..])]);
    assert_eq!(entries[1].frame.map(|f| Frame::parse(f.as_bytes())), Some(Ok(frame)));
}

#[test]
fn a_batch_that_does_not_say_whose_bytes_are_whose_is_refused_whole() {
    assert_eq!(read_entries(b""), Err(Malformed::Empty));
    for bad in [
        &b"\n"[..],
        b"/v1/a",
        b"/v1/a\n",
        b"/v1/a \n",
        b"/v1/a x\n{}",
        b"/v1/a -2\n{}",
        b"/v1/a +2\n{}",
        b"/v1/a 02\n{}",
        b"/v1/a 2 \n{}",
        b"/v1/a  2\n{}",
        b" 2\n{}",
        b"/v1/\xff 2\n{}",
        b"/v1/\t 2\n{}",
        b"/v1/a 2\r\n{}",
        b"/v1/a 18446744073709551618\n{}",
        b"[{\"path\":\"/v1/a\"}]",
    ] {
        assert_eq!(read_entries(bad), Err(Malformed::Head(0)), "{:?}", String::from_utf8_lossy(bad));
    }
    assert_eq!(read_entries(b"/v1/a 2\n{}/v1/a 3\n{}"), Err(Malformed::Short(1)));
    assert_eq!(read_entries(b"/v1/a 2\n{}}"), Err(Malformed::Head(1)), "bytes after the last request");
    let long = format!("/{} 0\n", "a".repeat(MAX_PATH));
    assert_eq!(read_entries(long.as_bytes()), Err(Malformed::Head(0)));
    let longest = format!("/{} 0 {m} {m}\n", "a".repeat(MAX_PATH - 1), m = i64::MAX);
    assert_eq!(read_entries(longest.as_bytes()).map(|e| e.len()), Ok(1));
}

#[test]
fn a_batch_is_held_to_its_bytes_and_its_count() {
    let mut batch = Vec::new();
    for _ in 0..MAX_ENTRIES {
        write_entry(&mut batch, "/v1/a", None, b"");
    }
    assert_eq!(read_entries(&batch).map(|e| e.len()), Ok(MAX_ENTRIES));
    write_entry(&mut batch, "/v1/a", None, b"");
    assert_eq!(read_entries(&batch), Err(Malformed::TooMany));
    let mut full = Vec::new();
    let room = MAX_BYTES - "/v1/a 262144\n".len();
    write_entry(&mut full, "/v1/a", None, &vec![b' '; room]);
    assert_eq!((full.len(), read_entries(&full).map(|e| e[0].body.len())), (MAX_BYTES, Ok(room)));
    full.push(b' ');
    assert_eq!(read_entries(&full), Err(Malformed::TooLarge));
}

#[test]
fn a_record_says_what_a_single_answer_says() {
    for record in [
        Record { status: 200, retry_after: None, pushed: 0, body: 2 },
        Record { status: 429, retry_after: Some(86_400), pushed: MAX_PUSHED_BYTES, body: 9_999_999 },
    ] {
        let head = record.head();
        assert!(head.len() <= MAX_RECORD_HEAD, "{head}");
        assert_eq!(Record::parse(head.trim_end().as_bytes()), Some(record), "{head}");
    }
    let above = MAX_PUSHED_BYTES + 1;
    for bad in ["", "200 0 0", "200 0 0 2 0", "200 0 0 2 ", "99 0 0 2", "600 0 0 2", "200 -1 0 2", "200 86401 0 2"]
        .map(str::to_owned)
        .into_iter()
        .chain([format!("200 0 {above} 2"), "200 0 0 10000000".into(), "200 0 0 02".into(), "HTTP/1.1 200 OK".into()])
    {
        assert_eq!(Record::parse(bad.as_bytes()), None, "{bad:?}");
    }
}

#[test]
fn only_a_logout_ends_its_batch() {
    assert!(ends("/v1/authentication/logout"));
    assert!(!ends("/v1/usersessions/lookupUsers") && !ends("/v1/authentication/logout/"));
}

struct Draws(u64);

impl Draws {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % below
    }

    fn byte(&mut self) -> u8 {
        let telling = b" \n0123456789/\r\t\0-+\x7f\xff";
        if self.next(4) > 0 { telling[self.next(telling.len())] } else { self.next(256) as u8 }
    }
}

#[test]
fn any_bytes_are_refused_or_are_exactly_the_requests_they_read_as() {
    let mut draws = Draws(0x9E37_79B9_7F4A_7C15);
    let (mut read, mut refused) = (0, 0);
    for _ in 0..60_000 {
        let mut batch = Vec::new();
        for _ in 0..draws.next(5) {
            let path = ["/v1/a", "/", "x", "/v1/b/c?d=%2e%2e"][draws.next(4)];
            let frame = [None, Some("7 3"), Some("0 0"), Some("x  y ")][draws.next(4)];
            let body: Vec<u8> = (0..draws.next(12)).map(|_| draws.byte()).collect();
            write_entry(&mut batch, path, frame, &body);
        }
        for _ in 0..draws.next(4) {
            let at = draws.next(batch.len() + 1);
            match draws.next(4) {
                0 => batch.truncate(at),
                1 => batch.insert(at, draws.byte()),
                2 if at < batch.len() => batch[at] = draws.byte(),
                3 if at < batch.len() => drop(batch.remove(at)),
                _ => {}
            }
        }
        match read_entries(&batch) {
            Ok(entries) => {
                read += 1;
                let mut again = Vec::new();
                for entry in &entries {
                    assert!((1..=MAX_PATH).contains(&entry.path.len()));
                    assert!(entry.path.bytes().all(|b| b.is_ascii_graphic()), "{:?}", entry.path);
                    write_entry(&mut again, entry.path, entry.frame, entry.body);
                }
                assert_eq!(again, batch);
            }
            Err(_) => refused += 1,
        }
    }
    assert!(read > 10_000 && refused > 10_000, "{read} read, {refused} refused");
}

#[test]
fn any_line_is_no_record_or_exactly_the_one_it_reads_as() {
    let mut draws = Draws(0xD1B5_4A32_D192_ED03);
    let mut read = 0;
    for _ in 0..60_000 {
        let status = [200, 404, 429, 599][draws.next(4)];
        let record = Record {
            status,
            retry_after: [None, Some(1), Some(86_400)][draws.next(3)],
            pushed: draws.next(MAX_PUSHED_BYTES + 1),
            body: draws.next(10_000_000),
        };
        let mut line = record.head().into_bytes();
        assert_eq!(line.pop(), Some(b'\n'));
        for _ in 0..draws.next(3) {
            let at = draws.next(line.len());
            line[at] = draws.byte();
        }
        if let Some(record) = Record::parse(&line) {
            read += 1;
            assert_eq!(record.head().as_bytes().split_last(), Some((&b'\n', &line[..])));
        }
    }
    assert!(read > 10_000, "{read} read");
}
