use super::*;

#[test]
fn text_is_cleaned_and_bounded() {
    assert_eq!(clean("  a\u{7}b \n c\t", 10), "ab c");
    assert_eq!(clean(&"x".repeat(500), MAX_TITLE).chars().count(), MAX_TITLE);
    assert_eq!(clean("\u{202e}evil\u{0}", 10), "evil");
}

#[test]
fn a_picture_outside_the_folder_is_refused() {
    let dir = std::env::temp_dir();
    assert!(picture(&dir, "../x.png").is_err());
    assert!(picture(&dir, "/etc/passwd").is_err());
    assert!(picture(&dir, "").is_err());
}

#[test]
fn the_file_keeps_one_pinned_post_and_three_recent() {
    let dir = std::env::temp_dir().join(format!("launcher2-news-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let path = dir.join("news.json");
    let item =
        |t: &str, pinned: bool| format!(r#"{{"kind":"Mods","title":"{t}","date":"1 Dec 2026","pinned":{pinned}}}"#);
    let items: Vec<String> = [("a", false), ("p", true), ("b", false), ("q", true), ("c", false), ("d", false)]
        .iter()
        .map(|(t, p)| item(t, *p))
        .collect();
    std::fs::write(&path, format!(r#"{{"items":[{}]}}"#, items.join(","))).unwrap_or_default();
    let news = News::read(&path);
    let _ = std::fs::remove_dir_all(&dir);
    let news = news.unwrap_or_default();
    assert_eq!(news.pinned.as_ref().map(|p| p.title.as_str()), Some("p"));
    let recent: Vec<&str> = news.recent.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(recent, ["a", "b", "q"]);
}

mod judged {
    use ssx_update::types::Time;
    use url::Url;

    use crate::news::feed::{self, FeedChannel, Origin, parse, plain, rfc3339, select};

    fn website() -> Origin {
        Origin::of(&Url::parse(feed::FEED_URL).unwrap()).unwrap()
    }

    fn time(text: &str) -> Time {
        Time::parse(text).unwrap()
    }

    fn feed(items: &[String]) -> Vec<u8> {
        format!(r#"{{"version":"https://jsonfeed.org/version/1.1","title":"News","items":[{}]}}"#, items.join(","))
            .into_bytes()
    }

    fn item(id: &str, date: &str, launcher: &str) -> String {
        format!(r#"{{"id":"{id}","title":"Post {id}","date_published":"{date}","_launcher":{{{launcher}}}}}"#)
    }

    #[test]
    fn dates_are_rfc_3339_or_nothing() {
        assert_eq!(rfc3339("2026-12-16T09:30:00Z"), Some(time("2026-12-16T09:30:00Z")));
        assert_eq!(rfc3339("2026-12-16t09:30:00z"), Some(time("2026-12-16T09:30:00Z")));
        assert_eq!(rfc3339("2026-12-16T10:30:00.250+01:00"), Some(time("2026-12-16T09:30:00Z")));
        assert_eq!(rfc3339("2026-12-16T00:30:00-09:00"), Some(time("2026-12-16T09:30:00Z")));
        for bad in [
            "2026-12-16",
            "2026-12-16 09:30:00Z",
            "2026-02-30T09:30:00Z",
            "2026-12-16T09:30:60Z",
            "2026-12-16T09:30:00+24:00",
            "2026-12-16T09:30:00+1:00",
            "2026-12-16T09:30:00.Z",
            "2026-12-16T09:30:00.1234567890Z",
            "2026-12-16T09:30:00",
            "16 Dec 2026",
            "2026-12-16T09:30:00Z\u{0}",
            "２０２６-12-16T09:30:00Z",
            "",
        ] {
            assert_eq!(rfc3339(bad), None, "{bad:?}");
        }
        assert_eq!(feed::day(time("2026-12-06T23:59:59Z")), "6 Dec 2026");
    }

    #[test]
    fn text_is_plain_text() {
        let text = "<b>Bold</b> <script>alert(1)</script>\u{7}\u{1b}[31m\u{202e}\u{200b}a\r\n\tb";
        assert_eq!(plain(text, 200), "<b>Bold</b> <script>alert(1)</script>[31ma b");
        assert_eq!(plain(&"é".repeat(500), 160).chars().count(), 160);
    }

    #[test]
    fn a_feed_that_is_not_one_is_refused_whole() {
        let origin = website();
        assert!(parse(b"{not json", &origin).is_err(), "bad JSON");
        assert!(parse(b"[]", &origin).is_err(), "not an object");
        assert!(parse(br#"{"version":"https://jsonfeed.org/version/1.1"}"#, &origin).is_err(), "no items");
        assert!(parse(br#"{"version":"https://example.com/2","items":[]}"#, &origin).is_err(), "another format");
        let big = feed(&[format!(
            r#"{{"id":"1","title":"{}","date_published":"2026-12-16T09:30:00Z"}}"#,
            "x".repeat(1 << 20)
        )]);
        assert!(parse(&big, &origin).unwrap_err().contains("more than"), "oversize");
    }

    #[test]
    fn an_item_that_does_not_read_is_left_out_alone() {
        let items = [
            item("good", "2026-12-16T09:30:00Z", ""),
            item("bad-date", "yesterday", ""),
            r#"{"id":"no-date","title":"t"}"#.to_owned(),
            r#"{"id":"no-title","date_published":"2026-12-16T09:30:00Z"}"#.to_owned(),
            r#"{"id":"   ","title":"t","date_published":"2026-12-16T09:30:00Z"}"#.to_owned(),
            r#"{"id":["array"],"title":"t","date_published":"2026-12-16T09:30:00Z"}"#.to_owned(),
            r#"{"id":"wrong-type","title":7,"date_published":"2026-12-16T09:30:00Z"}"#.to_owned(),
            item("bad-expiry", "2026-12-16T09:30:00Z", r#""expires":"soon""#),
            "42".to_owned(),
            r#"{"id":12,"title":"number id","date_published":"2026-12-16T09:30:00Z"}"#.to_owned(),
        ];
        let read = parse(&feed(&items), &website()).unwrap();
        let ids: Vec<&str> = read.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["good", "12"]);
    }

    #[test]
    fn ten_thousand_items_are_read_as_fifty() {
        let items: Vec<String> = (0..10_000).map(|i| item(&i.to_string(), "2026-12-16T09:30:00Z", "")).collect();
        let bytes = feed(&items);
        assert!(bytes.len() < feed::MAX_FEED_BYTES as usize, "the feed fits the cap: {}", bytes.len());
        let read = parse(&bytes, &website()).unwrap();
        assert_eq!(read.entries.len(), feed::MAX_ITEMS);
        assert_eq!(read.entries.last().map(|e| e.id.as_str()), Some("49"));
    }

    #[test]
    fn pictures_come_from_the_website_alone_links_over_https() {
        let items = [
            r#"{"id":"own","title":"t","date_published":"2026-12-16T09:30:00Z","url":"https://projavalanche.com/news/a","image":"https://projavalanche.com/news/a.png"}"#,
            r#"{"id":"other","title":"t","date_published":"2026-12-16T09:30:00Z","url":"https://other.example/a","image":"https://other.example/a.png"}"#,
            r#"{"id":"http","title":"t","date_published":"2026-12-16T09:30:00Z","url":"http://other.example/a","image":"http://projavalanche.com/a.png"}"#,
            r#"{"id":"user","title":"t","date_published":"2026-12-16T09:30:00Z","url":"javascript:alert(1)","image":"https://x@projavalanche.com/a.png"}"#,
            r#"{"id":"port","title":"t","date_published":"2026-12-16T09:30:00Z","url":"file:///etc/passwd","image":"https://projavalanche.com:8443/a.png"}"#,
        ];
        let read = parse(&feed(&items.map(String::from)), &website()).unwrap();
        let got: Vec<(bool, Option<bool>)> =
            read.entries.iter().map(|e| (e.image.is_some(), e.link.as_ref().map(|l| l.own))).collect();
        assert_eq!(got, [(true, Some(true)), (false, Some(false)), (false, None), (false, None), (false, None)]);
    }

    #[test]
    fn pins_order_expiry_and_channels() {
        let now = time("2026-12-19T12:00:00Z");
        let items = [
            item("old", "2026-12-01T00:00:00Z", ""),
            item("new", "2026-12-18T00:00:00Z", ""),
            item("pin-2", "2026-12-02T00:00:00Z", r#""pin":true,"pin_until":"2027-01-01T00:00:00Z","order":2"#),
            item("pin-1", "2026-12-03T00:00:00Z", r#""pin":true,"pin_until":"2027-01-01T00:00:00Z","order":1"#),
            item("pin-over", "2026-12-17T00:00:00Z", r#""pin":true,"pin_until":"2026-12-18T00:00:00Z","order":0"#),
            item("pin-no-end", "2026-12-04T00:00:00Z", r#""pin":true,"order":0"#),
            item("pin-bad-end", "2026-12-05T00:00:00Z", r#""pin":true,"pin_until":"never","order":0"#),
            item("expired", "2026-12-18T06:00:00Z", r#""expires":"2026-12-19T00:00:00Z""#),
            item("dev-only", "2026-12-18T07:00:00Z", r#""channels":["dev"]"#),
            item("rel-only", "2026-12-18T08:00:00Z", r#""channels":["release","unknown"]"#),
        ];
        let read = parse(&feed(&items), &website()).unwrap();
        let order =
            |channel| -> Vec<String> { select(&read.entries, now, channel, 20).into_iter().map(|e| e.id).collect() };
        assert_eq!(
            order(FeedChannel::Release),
            ["pin-1", "pin-2", "rel-only", "new", "pin-over", "pin-bad-end", "pin-no-end", "old"]
        );
        assert_eq!(order(FeedChannel::Dev)[..4], ["pin-1", "pin-2", "dev-only", "new"]);
        assert_eq!(select(&read.entries, now, FeedChannel::Candidate, 4).len(), 4);
    }
}

mod fetched {
    use std::collections::HashMap;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use url::Url;

    use crate::news::News;
    use crate::news::feed::{FeedChannel, Origin};
    use crate::news::reader::{Loaded, Place, Reader};

    #[derive(Clone)]
    struct Reply(u16, Vec<(&'static str, String)>, Vec<u8>);

    #[derive(Clone, Default)]
    struct Web {
        replies: Arc<Mutex<HashMap<String, Reply>>>,
        heads: Arc<Mutex<Vec<String>>>,
    }

    impl Web {
        fn start() -> (Self, u16) {
            let web = Self::default();
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let served = web.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let served = served.clone();
                    std::thread::spawn(move || {
                        let mut reader = BufReader::new(&stream);
                        let mut head = String::new();
                        while reader.read_line(&mut head).is_ok_and(|n| n > 2) {}
                        let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                        served.heads.lock().unwrap().push(head);
                        let reply = served.replies.lock().unwrap().get(&path).cloned();
                        let Reply(status, headers, body) = reply.unwrap_or(Reply(404, Vec::new(), Vec::new()));
                        let mut out =
                            format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                        for (name, value) in headers {
                            out.push_str(&format!("{name}: {value}\r\n"));
                        }
                        out.push_str("\r\n");
                        let mut stream = &stream;
                        let _ = stream.write_all(out.as_bytes()).and_then(|()| stream.write_all(&body));
                    });
                }
            });
            (web, port)
        }

        fn put(&self, path: &str, reply: Reply) {
            self.replies.lock().unwrap().insert(path.to_owned(), reply);
        }

        fn heads(&self) -> Vec<String> {
            std::mem::take(&mut *self.heads.lock().unwrap())
        }
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("launcher-news-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn place(port: u16, cache: PathBuf) -> Place {
        let feed = Url::parse(&format!("http://127.0.0.1:{port}/news/feed.json")).unwrap();
        Place { origin: Origin::of(&feed).unwrap(), feed, cache, channel: FeedChannel::Release }
    }

    fn read(place: &Place) -> Vec<Loaded> {
        let (send, receive) = std::sync::mpsc::channel();
        crate::news::reader::read(place, &send);
        receive.try_iter().collect()
    }

    fn titles(news: &News) -> (Option<String>, Vec<String>) {
        (news.pinned.as_ref().map(|p| p.title.clone()), news.recent.iter().map(|p| p.title.clone()).collect())
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&vec![200; (width * height * 4) as usize]).unwrap();
        writer.finish().unwrap();
        bytes
    }

    fn png_claiming(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_chunk(png::chunk::IDAT, &[]).unwrap();
        drop(writer);
        bytes
    }

    fn feed_with(images: &[&str]) -> Vec<u8> {
        let items: Vec<String> = images
            .iter()
            .enumerate()
            .map(|(i, image)| {
                let pin = if i == 0 { r#","_launcher":{"pin":true,"pin_until":"2100-01-01T00:00:00Z"}"# } else { "" };
                format!(
                    r#"{{"id":"{i}","title":"Post {i}","date_published":"2026-12-1{i}T09:30:00Z","image":"{image}"{pin}}}"#
                )
            })
            .collect();
        format!(r#"{{"version":"https://jsonfeed.org/version/1.1","items":[{}]}}"#, items.join(",")).into_bytes()
    }

    #[test]
    fn a_feed_is_read_kept_and_asked_for_again_with_its_validators() {
        let (web, port) = Web::start();
        let place = place(port, folder("kept"));
        let base = format!("http://127.0.0.1:{port}");
        let feed = feed_with(&[
            &format!("{base}/news/0.png"),
            &format!("{base}/news/1.webp"),
            "",
            "https://other.example/3.png",
        ]);
        let mut webp = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
            .encode(&[9; 6 * 4 * 4], 6, 4, image::ExtendedColorType::Rgba8)
            .unwrap();
        web.put(
            "/news/feed.json",
            Reply(
                200,
                vec![("ETag", "\"v1\"".into()), ("Last-Modified", "Sat, 19 Dec 2026 09:00:00 GMT".into())],
                feed,
            ),
        );
        web.put("/news/0.png", Reply(200, Vec::new(), png(8, 4)));
        web.put("/news/1.webp", Reply(200, Vec::new(), webp));
        let got = read(&place);
        assert_eq!(got.len(), 1, "nothing kept before: one answer");
        let (news, mips) = &got[0];
        assert_eq!(titles(news), (Some("Post 0".into()), vec!["Post 3".into(), "Post 2".into(), "Post 1".into()]));
        let mut ids: Vec<u64> = mips.keys().copied().collect();
        ids.sort_unstable();
        assert_eq!(ids, [1, 4], "the pinned post's still and Post 1's (third of the recent ones)");
        assert!(news.pinned.iter().chain(&news.recent).all(|p| p.picture.is_none()), "the pixels travel as mips");
        let heads = web.heads();
        assert_eq!(heads.len(), 3, "the feed and its two stills on the website: {heads:?}");
        assert!(heads.iter().all(|h| !h.to_ascii_lowercase().contains("cookie")));
        assert!(heads[0].contains("user-agent: ProjectAvalanche-Launcher/"), "{}", heads[0]);
        web.put("/news/feed.json", Reply(304, Vec::new(), Vec::new()));
        let again = read(&place);
        assert_eq!(again.len(), 2, "the kept feed at once, then the answer");
        assert!(again.iter().all(|(n, m)| titles(n) == titles(news) && m.len() == 2));
        let heads = web.heads();
        assert_eq!(heads.len(), 1, "the stills came from the cache: {heads:?}");
        assert!(heads[0].contains("if-none-match: \"v1\""), "{}", heads[0]);
        assert!(heads[0].contains("if-modified-since: Sat, 19 Dec 2026 09:00:00 GMT"), "{}", heads[0]);
        web.put("/news/feed.json", Reply(500, Vec::new(), Vec::new()));
        assert!(read(&place).iter().all(|(n, _)| titles(n) == titles(news)));
        for reply in [
            Reply(200, Vec::new(), b"{not json".to_vec()),
            Reply(302, vec![("Location", "https://other.example/feed.json".into())], Vec::new()),
            Reply(200, Vec::new(), vec![b' '; 1_000_001]),
        ] {
            web.put("/news/feed.json", reply);
            let got = read(&place);
            assert_eq!(got.len(), 2);
            assert!(got.iter().all(|(n, _)| titles(n) == titles(news)));
        }
        web.put("/news/feed.json", Reply(404, Vec::new(), Vec::new()));
        let gone = read(&place);
        assert!(gone.last().is_some_and(|(n, m)| n.is_empty() && m.is_empty()));
        assert!(!place.cache.join("feed.json").exists());
        assert!(
            std::fs::read_dir(&place.cache)
                .unwrap()
                .flatten()
                .all(|f| !f.file_name().to_string_lossy().starts_with("still-"))
        );
        let _ = std::fs::remove_dir_all(&place.cache);
    }

    #[test]
    fn a_still_beyond_the_limits_is_refused() {
        let (web, port) = Web::start();
        let place = place(port, folder("stills"));
        let base = format!("http://127.0.0.1:{port}");
        let names = ["big.png", "wide.png", "huge.png", "ok.png"];
        let images: Vec<String> = names.iter().map(|n| format!("{base}/news/{n}")).collect();
        web.put(
            "/news/feed.json",
            Reply(200, Vec::new(), feed_with(&images.iter().map(String::as_str).collect::<Vec<_>>())),
        );
        web.put("/news/big.png", Reply(200, Vec::new(), vec![0; 20_000_000]));
        web.put("/news/wide.png", Reply(200, Vec::new(), png(2049, 1)));
        web.put("/news/huge.png", Reply(200, Vec::new(), png_claiming(50_000, 50_000)));
        web.put("/news/ok.png", Reply(200, Vec::new(), png(2048, 2)));
        let got = read(&place);
        let (news, mips) = got.last().unwrap();
        assert_eq!(titles(news), (Some("Post 0".into()), vec!["Post 3".into(), "Post 2".into(), "Post 1".into()]));
        assert_eq!(mips.keys().copied().collect::<Vec<_>>(), [2], "only ok.png, the newest recent post's");
        let kept = std::fs::read_dir(&place.cache)
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("still-"))
            .count();
        assert_eq!(kept, 1);
        let _ = std::fs::remove_dir_all(&place.cache);
    }

    #[test]
    fn a_still_is_a_png_or_a_webp_within_its_sides() {
        use crate::news::decode_still;
        assert!(decode_still(b"<html><img src=x onerror=alert(1)>", 2048, "t").is_err());
        assert!(decode_still(b"GIF89a\x01\x00\x01\x00", 2048, "t").is_err());
        assert!(decode_still(&png(4, 4)[..40], 2048, "cut").is_err());
        let webp = |w: u32, h: u32| {
            let mut bytes = Vec::new();
            let pixels = vec![1; (w * h * 4) as usize];
            image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
                .encode(&pixels, w, h, image::ExtendedColorType::Rgba8)
                .unwrap();
            bytes
        };
        assert_eq!(decode_still(&webp(3, 2), 2048, "t").map(|p| (p.width, p.height)).ok(), Some((3, 2)));
        assert!(decode_still(&webp(2049, 1), 2048, "t").unwrap_err().contains("2049 x 1"));
        assert!(decode_still(&png_claiming(50_000, 50_000), 2048, "t").is_err());
    }

    #[test]
    fn with_the_news_off_nothing_is_asked() {
        let (web, port) = Web::start();
        let ctx = eframe::egui::Context::default();
        let mut reader = Reader::new(Some(place(port, folder("off"))));
        for _ in 0..3 {
            assert!(reader.poll(&ctx, false).is_none());
        }
        assert!(!reader.busy());
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(web.heads().is_empty());
        assert!(reader.poll(&ctx, true).is_none());
        assert!(reader.busy(), "on: a read begins");
    }
}
