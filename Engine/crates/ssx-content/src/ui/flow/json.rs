use serde_json::{Map, Number, Value as Json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub bytes: usize,
    pub depth: usize,
    pub values: usize,
    pub string: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Disc,
    Strict,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub root: Json,
    pub stopped: Option<String>,
}

enum Frame {
    Array(Vec<Json>, ArrAt),
    Object(Map<String, Json>, Option<String>, ObjAt),
}

#[derive(Clone, Copy, PartialEq)]
enum ArrAt {
    ValueOrEnd,
    Value,
    CommaOrEnd,
}

#[derive(Clone, Copy, PartialEq)]
enum ObjAt {
    KeyOrEnd,
    Key,
    Colon,
    Value,
    CommaOrEnd,
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
    lim: &'a Limits,
    values: usize,
}

enum Stop {
    Syntax(String),
    Hard(String),
}

impl P<'_> {
    fn at(&self) -> String {
        let done = &self.b[..self.i.min(self.b.len())];
        let line = done.iter().filter(|&&c| c == b'\n').count() + 1;
        let col = done.iter().rev().take_while(|&&c| c != b'\n').count() + 1;
        format!("line {line}, column {col}")
    }

    fn syntax(&self, what: &str) -> Stop {
        Stop::Syntax(format!("{} ({what})", self.at()))
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.b.get(self.i) {
            self.i += 1;
        }
    }

    fn count(&mut self) -> Result<(), Stop> {
        self.values += 1;
        if self.values > self.lim.values {
            return Err(Stop::Hard(format!("{}: more than {} values", self.at(), self.lim.values)));
        }
        Ok(())
    }

    fn string(&mut self, mode: Read) -> Result<String, Stop> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let Some(&c) = self.b.get(self.i) else { return Err(self.syntax("the file ends in a string")) };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { return Err(self.syntax("the file ends in a string")) };
                    self.i += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' if mode == Read::Disc => {
                            return Err(Stop::Hard(format!(
                                "{}: a \\u escape (none of the disc's 180 flow files has one; how the game stores it \
                                 was not decoded)",
                                self.at()
                            )));
                        }
                        b'u' => self.unicode(&mut out)?,
                        _ => return Err(self.syntax("an unknown escape")),
                    }
                }
                0..=0x1f => return Err(self.syntax("a control character in a string")),
                _ => out.push(c),
            }
            if out.len() > self.lim.string {
                return Err(Stop::Hard(format!("{}: a string of more than {} bytes", self.at(), self.lim.string)));
            }
        }
        String::from_utf8(out).map_err(|_| Stop::Hard(format!("{}: a string that is not UTF-8", self.at())))
    }

    fn unicode(&mut self, out: &mut Vec<u8>) -> Result<(), Stop> {
        let hex = |p: &mut Self| -> Result<u32, Stop> {
            let h = p.b.get(p.i..p.i + 4).and_then(|h| std::str::from_utf8(h).ok());
            let v = h.and_then(|h| u32::from_str_radix(h, 16).ok()).ok_or_else(|| p.syntax("a bad \\u escape"))?;
            p.i += 4;
            Ok(v)
        };
        let hi = hex(self)?;
        let c = if (0xD800..0xDC00).contains(&hi) {
            if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                return Err(self.syntax("a lone surrogate"));
            }
            self.i += 2;
            let lo = hex(self)?;
            if !(0xDC00..0xE000).contains(&lo) {
                return Err(self.syntax("a lone surrogate"));
            }
            0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
        } else {
            hi
        };
        let c = char::from_u32(c).ok_or_else(|| self.syntax("a lone surrogate"))?;
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        Ok(())
    }
}

impl P<'_> {
    fn number(&mut self) -> Result<Json, Stop> {
        let start = self.i;
        let digits = |p: &mut Self| {
            let s = p.i;
            while p.b.get(p.i).is_some_and(u8::is_ascii_digit) {
                p.i += 1;
            }
            p.i - s
        };
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        match self.b.get(self.i) {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => _ = digits(self),
            _ => return Err(self.syntax("a bad number")),
        }
        let mut int = true;
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            int = false;
            if digits(self) == 0 {
                return Err(self.syntax("a bad number"));
            }
        }
        if let Some(b'e' | b'E') = self.b.get(self.i) {
            self.i += 1;
            int = false;
            if let Some(b'+' | b'-') = self.b.get(self.i) {
                self.i += 1;
            }
            if digits(self) == 0 {
                return Err(self.syntax("a bad number"));
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).unwrap_or_default();
        let n = match text.parse::<i64>() {
            Ok(v) if int => Number::from(v),
            _ => text.parse::<f64>().ok().and_then(Number::from_f64).ok_or_else(|| self.syntax("a bad number"))?,
        };
        Ok(Json::Number(n))
    }

    fn literal(&mut self) -> Result<Json, Stop> {
        for (word, v) in [(&b"true"[..], Json::Bool(true)), (b"false", Json::Bool(false)), (b"null", Json::Null)] {
            if self.b[self.i..].starts_with(word) {
                self.i += word.len();
                return Ok(v);
            }
        }
        Err(self.syntax("an unexpected character"))
    }
}

pub fn read(bytes: &[u8], lim: &Limits, mode: Read) -> Result<Parsed, String> {
    if bytes.len() > lim.bytes {
        return Err(format!("{} bytes (at most {})", bytes.len(), lim.bytes));
    }
    let b = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut p = P { b, i: 0, lim, values: 0 };
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Json> = None;
    let stop = match run(&mut p, mode, &mut stack, &mut root) {
        Ok(()) => None,
        Err(Stop::Hard(why)) => return Err(why),
        Err(Stop::Syntax(why)) if mode == Read::Strict || (stack.is_empty() && root.is_none()) => return Err(why),
        Err(Stop::Syntax(why)) => Some(why),
    };
    while let Some(f) = stack.pop() {
        let v = close(f);
        match stack.last_mut() {
            Some(Frame::Array(a, _)) => a.push(v),
            Some(Frame::Object(m, key, _)) => {
                if let Some(k) = key.take() {
                    m.insert(k, v);
                }
            }
            None => root = Some(v),
        }
    }
    let root = root.ok_or("no root")?;
    Ok(Parsed { root, stopped: stop })
}

fn close(f: Frame) -> Json {
    match f {
        Frame::Array(a, _) => Json::Array(a),
        Frame::Object(m, _, _) => Json::Object(m),
    }
}

fn value(p: &mut P<'_>, mode: Read, stack: &mut Vec<Frame>) -> Result<Option<Json>, Stop> {
    p.count()?;
    match p.b.get(p.i) {
        Some(b'{' | b'[') => {
            if stack.len() >= p.lim.depth {
                return Err(Stop::Hard(format!("{}: nested deeper than {}", p.at(), p.lim.depth)));
            }
            let obj = p.b[p.i] == b'{';
            p.i += 1;
            stack.push(if obj {
                Frame::Object(Map::new(), None, ObjAt::KeyOrEnd)
            } else {
                Frame::Array(Vec::new(), ArrAt::ValueOrEnd)
            });
            Ok(None)
        }
        Some(b'"') => p.string(mode).map(|s| Some(Json::String(s))),
        Some(b'-' | b'0'..=b'9') => p.number().map(Some),
        Some(_) => p.literal().map(Some),
        None => Err(p.syntax("the file ends where a value is expected")),
    }
}

fn attach(p: &P<'_>, stack: &mut [Frame], root: &mut Option<Json>, v: Json) -> Result<(), Stop> {
    match stack.last_mut() {
        Some(Frame::Array(a, _)) => a.push(v),
        Some(Frame::Object(m, key, _)) => {
            let k = key.take().unwrap_or_default();
            if m.contains_key(&k) {
                return Err(Stop::Hard(format!(
                    "{}: the key {k:?} twice (none of the disc's files repeats a key)",
                    p.at()
                )));
            }
            m.insert(k, v);
        }
        None => *root = Some(v),
    }
    Ok(())
}

fn run(p: &mut P<'_>, mode: Read, stack: &mut Vec<Frame>, root: &mut Option<Json>) -> Result<(), Stop> {
    p.ws();
    match p.b.get(p.i) {
        Some(b'{' | b'[') => {}
        _ => return Err(p.syntax("the root is not an object or an array")),
    }
    value(p, mode, stack)?;
    let mut pending: Option<Json> = None;
    while !stack.is_empty() {
        p.ws();
        let Some(&c) = p.b.get(p.i) else { return Err(p.syntax("the file ends inside a container")) };
        if matches!(c, b',' | b']' | b'}')
            && let Some(v) = pending.take()
        {
            attach(p, stack, root, v)?;
        }
        let top = stack.len() - 1;
        let begin_value = match &mut stack[top] {
            Frame::Array(_, at) => match (*at, c) {
                (ArrAt::ValueOrEnd | ArrAt::CommaOrEnd, b']') => {
                    p.i += 1;
                    let f = stack.pop().map(close).unwrap_or_default();
                    attach(p, stack, root, f)?;
                    false
                }
                (ArrAt::CommaOrEnd, b',') => {
                    p.i += 1;
                    *at = ArrAt::Value;
                    false
                }
                (ArrAt::Value, b']') => return Err(p.syntax("a comma before `]`")),
                (ArrAt::ValueOrEnd | ArrAt::Value, _) => {
                    *at = ArrAt::CommaOrEnd;
                    true
                }
                _ => return Err(p.syntax("`,` or `]` expected")),
            },
            Frame::Object(_, key, at) => match (*at, c) {
                (ObjAt::KeyOrEnd | ObjAt::CommaOrEnd, b'}') => {
                    p.i += 1;
                    let f = stack.pop().map(close).unwrap_or_default();
                    attach(p, stack, root, f)?;
                    false
                }
                (ObjAt::KeyOrEnd | ObjAt::Key, b'"') => {
                    let k = p.string(mode)?;
                    if let Frame::Object(_, key, at) = &mut stack[top] {
                        *key = Some(k);
                        *at = ObjAt::Colon;
                    }
                    false
                }
                (ObjAt::Colon, b':') => {
                    p.i += 1;
                    *at = ObjAt::Value;
                    false
                }
                (ObjAt::CommaOrEnd, b',') => {
                    p.i += 1;
                    *at = ObjAt::Key;
                    *key = None;
                    false
                }
                (ObjAt::Key, b'}') => return Err(p.syntax("a comma before `}`")),
                (ObjAt::Value, _) => {
                    *at = ObjAt::CommaOrEnd;
                    true
                }
                (ObjAt::KeyOrEnd | ObjAt::Key, _) => return Err(p.syntax("a key expected")),
                (ObjAt::Colon, _) => return Err(p.syntax("`:` expected")),
                (ObjAt::CommaOrEnd, _) => return Err(p.syntax("`,` or `}` expected")),
            },
        };
        if begin_value {
            match value(p, mode, stack)? {
                Some(v @ Json::String(_)) => attach(p, stack, root, v)?,
                Some(v) => pending = Some(v),
                None => {}
            }
        }
    }
    p.ws();
    if p.i < p.b.len() {
        return Err(p.syntax("something after the root"));
    }
    Ok(())
}
