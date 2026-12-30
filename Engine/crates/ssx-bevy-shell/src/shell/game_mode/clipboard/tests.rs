use super::*;

#[derive(Clone, Default)]
pub(super) struct Fake {
    pub text: Arc<Mutex<Option<String>>>,
    pub says: Arc<Mutex<Vec<ClipboardError>>>,
    pub hangs: Arc<Mutex<()>>,
    pub opened: Arc<Mutex<u32>>,
    pub asked: Arc<Mutex<u32>>,
}

impl Fake {
    pub fn board(&self) -> SystemClipboard {
        let fake = self.clone();
        SystemClipboard::on(Arc::new(move || {
            *fake.opened.lock().unwrap() += 1;
            Box::new(fake.clone())
        }))
    }

    fn next(&self) -> Result<(), ClipboardError> {
        *self.asked.lock().unwrap() += 1;
        drop(self.hangs.lock().unwrap());
        self.says.lock().unwrap().pop().map_or(Ok(()), Err)
    }
}

impl Board for Fake {
    fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.next()?;
        *self.text.lock().unwrap() = Some(text.into());
        Ok(())
    }

    fn text(&mut self) -> Result<String, ClipboardError> {
        self.next()?;
        self.text.lock().unwrap().clone().ok_or(ClipboardError::ContentNotAvailable)
    }
}

pub(super) fn wait<T>(mut asked: Asked<T>) -> (Result<T, ClipboardError>, Duration) {
    let start = Instant::now();
    loop {
        if let Some(answer) = asked.poll() {
            return (answer, start.elapsed());
        }
        assert!(start.elapsed() < LIMIT * 5, "no answer and no end to the wait");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_text_is_copied_and_read_by_one_open_clipboard() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    wait(clipboard.copy("https://projavalanche.com/event/0123456789abcdef".into())).0.unwrap();
    assert_eq!(fake.text.lock().unwrap().as_deref(), Some("https://projavalanche.com/event/0123456789abcdef"));
    *fake.text.lock().unwrap() = Some("from another program".into());
    assert_eq!(wait(clipboard.text()).0.unwrap(), "from another program");
    assert_eq!(*fake.opened.lock().unwrap(), 1);
}

#[test]
fn a_clipboard_another_program_has_open_is_asked_again() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    fake.says.lock().unwrap().extend([ClipboardError::ClipboardOccupied, ClipboardError::ClipboardOccupied]);
    let (answer, took) = wait(clipboard.copy("a link".into()));
    answer.unwrap();
    assert!(took >= PAUSE * 2, "{took:?}");
    assert_eq!((*fake.asked.lock().unwrap(), fake.text.lock().unwrap().as_deref()), (3, Some("a link")));
    fake.says.lock().unwrap().extend(std::iter::repeat_n(ClipboardError::ClipboardOccupied, 1000));
    let (answer, took) = wait(clipboard.copy("another link".into()));
    assert!(matches!(answer, Err(ClipboardError::ClipboardOccupied)) && took <= LIMIT, "{answer:?} {took:?}");
    assert_eq!(fake.text.lock().unwrap().as_deref(), Some("a link"));
    *fake.says.lock().unwrap() = vec![ClipboardError::ConversionFailure];
    assert!(matches!(wait(clipboard.copy("x".into())).0, Err(ClipboardError::ConversionFailure)));
}

#[test]
fn a_missing_clipboard_is_an_error_and_looked_for_again() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    fake.says.lock().unwrap().extend([ClipboardError::ClipboardNotSupported, ClipboardError::ClipboardNotSupported]);
    assert!(matches!(wait(clipboard.copy("x".into())).0, Err(ClipboardError::ClipboardNotSupported)));
    assert!(matches!(wait(clipboard.text()).0, Err(ClipboardError::ClipboardNotSupported)));
    wait(clipboard.copy("a link".into())).0.unwrap();
    assert_eq!((*fake.opened.lock().unwrap(), fake.text.lock().unwrap().as_deref()), (3, Some("a link")));
}

#[test]
fn a_hanging_program_holds_nobody_but_the_thread() {
    let fake = Fake::default();
    let mut clipboard = fake.board();
    *fake.text.lock().unwrap() = Some("slow".into());
    let hang = fake.hangs.lock().unwrap();
    let (paste, link) = (clipboard.text(), clipboard.copy("a link".into()));
    let (text, took) = wait(paste);
    assert!(text.is_err() && took >= LIMIT, "{text:?} {took:?}");
    assert!(wait(link).0.is_err());
    let end = Instant::now();
    drop(clipboard);
    assert!(end.elapsed() < END * 4, "{:?}", end.elapsed());
    drop(hang);
    let start = Instant::now();
    while Arc::strong_count(&fake.text) > 1 && start.elapsed() < LIMIT {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(Arc::strong_count(&fake.text), 1, "the thread ends once the program answers");
    assert_eq!((*fake.asked.lock().unwrap(), fake.text.lock().unwrap().as_deref()), (1, Some("slow")));
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn bevys_clipboard_is_the_computers() {
    let error = ClipboardError::from(arboard::Error::ClipboardOccupied);
    assert!(matches!(error, ClipboardError::ClipboardOccupied));
}

#[cfg(target_os = "linux")]
#[test]
fn without_a_display_nothing_is_copied() {
    const CHILD: &str = "SSX_TEST_NO_DISPLAY";
    if std::env::var_os(CHILD).is_some() {
        let mut clipboard = SystemClipboard::default();
        let copied = wait(clipboard.copy("a link".into())).0;
        assert!(matches!(copied, Err(ClipboardError::ClipboardNotSupported)), "{copied:?}");
        let text = wait(clipboard.text()).0;
        assert!(matches!(text, Err(ClipboardError::ClipboardNotSupported)), "{text:?}");
        return;
    }
    let name = "shell::game_mode::clipboard::tests::without_a_display_nothing_is_copied";
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
}
