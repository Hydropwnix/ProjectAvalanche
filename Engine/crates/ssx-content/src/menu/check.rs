use super::{Kind, Menu, Page, Refusal, Row, Tab, Value, limits};

fn refuse<T>(at: &str, why: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal { at: at.to_string(), why: why.into() })
}

pub(super) fn id(at: &str, what: &str, s: &str) -> Result<(), Refusal> {
    let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');
    if s.is_empty() || s.len() > limits::ID || !s.bytes().all(ok) {
        return refuse(at, format!("{what} must be 1 to {} of the characters a-z A-Z 0-9 _ . -", limits::ID));
    }
    Ok(())
}

fn text(at: &str, what: &str, s: &str, max: usize, required: bool, lines: bool) -> Result<(), Refusal> {
    if required && s.trim().is_empty() {
        return refuse(at, format!("{what} is empty"));
    }
    if s.chars().nth(max).is_some() {
        return refuse(at, format!("{what} is longer than {max} characters"));
    }
    if s.chars().any(|c| c.is_control() && !(lines && c == '\n')) {
        return refuse(at, format!("{what} holds a control character"));
    }
    if lines && s.split('\n').nth(limits::DESCRIPTION_LINES).is_some() {
        return refuse(at, format!("{what} has more than {} lines", limits::DESCRIPTION_LINES));
    }
    Ok(())
}

fn range(at: &str, min: f64, max: f64, step: f64, equal: bool) -> Result<(), Refusal> {
    let m = limits::MAGNITUDE;
    if ![min, max, step].iter().all(|v| v.is_finite() && v.abs() <= m) {
        return refuse(at, format!("min, max and step must be numbers within ±{m:e}"));
    }
    if min > max || (!equal && min == max) {
        return refuse(at, "min must be below max");
    }
    if step <= 0.0 || (max - min) / step > limits::STEPS {
        return refuse(at, format!("step must be above 0 and at most {} steps long", limits::STEPS));
    }
    Ok(())
}

fn number_in(at: &str, v: f64, min: f64, max: f64) -> Result<(), Refusal> {
    if !(v.is_finite() && v >= min && v <= max) {
        return refuse(at, format!("the value {v} is outside {min} … {max}"));
    }
    Ok(())
}

fn colour(at: &str, c: u32) -> Result<(), Refusal> {
    if c > 0xFF_FFFF {
        return refuse(at, format!("the colour {c:#x} is beyond 0xRRGGBB"));
    }
    Ok(())
}

fn tabs(at: &str, tabs: &[Tab]) -> Result<(), Refusal> {
    if tabs.is_empty() || tabs.len() > limits::TABS {
        return refuse(at, format!("a list has 1 to {} tabs", limits::TABS));
    }
    let total: usize = tabs.iter().map(|t| t.items.len()).fold(0, usize::saturating_add);
    if total > limits::ITEMS {
        return refuse(at, format!("a list has at most {} items ({total})", limits::ITEMS));
    }
    for (k, t) in tabs.iter().enumerate() {
        let at = format!("{at}/{}", if t.id.is_empty() { k.to_string() } else { t.id.clone() });
        id(&at, "a tab's id", &t.id)?;
        text(&at, "a tab's title", &t.title, limits::TITLE, tabs.len() > 1, false)?;
        if tabs[..k].iter().any(|o| o.id == t.id) {
            return refuse(&at, "two tabs have this id");
        }
        let mut seen = std::collections::HashSet::new();
        for i in &t.items {
            let at = format!("{at}/{}", i.id);
            id(&at, "an item's id", &i.id)?;
            text(&at, "an item's label", &i.label, limits::LABEL, true, false)?;
            text(&at, "an item's value", &i.value, limits::VALUE, false, false)?;
            if !seen.insert(i.id.as_str()) {
                return refuse(&at, "two items of the tab have this id");
            }
        }
    }
    Ok(())
}

impl Menu {
    pub fn check(&self) -> Result<(), Refusal> {
        let at = self.package.as_str();
        id("", "the package's id", &self.package)?;
        text(at, "the title", &self.title, limits::TITLE, true, false)?;
        text(at, "the description", &self.description, limits::DESCRIPTION, false, true)?;
        if self.pages.is_empty() || self.pages.len() > limits::PAGES {
            return refuse(at, format!("a menu has 1 to {} pages ({})", limits::PAGES, self.pages.len()));
        }
        for (k, p) in self.pages.iter().enumerate() {
            let at = format!("{at}/{}", p.id);
            id(&at, "a page's id", &p.id)?;
            if self.pages[..k].iter().any(|o| o.id == p.id) {
                return refuse(&at, "two pages have this id");
            }
            self.check_page(&at, p)?;
        }
        Ok(())
    }

    fn check_page(&self, at: &str, p: &Page) -> Result<(), Refusal> {
        text(at, "the page's title", &p.title, limits::TITLE, true, false)?;
        text(at, "the page's subtitle", &p.subtitle, limits::SUBTITLE, false, false)?;
        let cells: usize = p.rows.iter().map(Row::cells).fold(0, usize::saturating_add);
        if p.rows.len() > limits::ROWS || cells > limits::ROWS {
            return refuse(at, format!("a page has at most {} rows ({cells})", limits::ROWS));
        }
        for (j, r) in p.rows.iter().enumerate() {
            let at = format!("{at}/{}", r.id);
            id(&at, "a row's id", &r.id)?;
            if p.rows[..j].iter().any(|o| o.id == r.id) {
                return refuse(&at, "two rows of the page have this id");
            }
            r.check(&at)?;
            if matches!(r.kind, Kind::Binding) && p.id != super::CONTROLS_PAGE {
                return refuse(&at, "an action's binding is on the game's Controls page only");
            }
            if let Kind::Page { target } = &r.kind
                && !self.pages.iter().any(|o| o.id == *target)
            {
                return refuse(&at, format!("no page {target:?}"));
            }
        }
        Ok(())
    }

    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    pub fn row(&self, page: &str, row: &str) -> Option<&Row> {
        self.page(page)?.rows.iter().find(|r| r.id == row)
    }

    pub fn set(&mut self, page: &str, row: &str, value: Value) -> Result<(), Refusal> {
        let at = format!("{}/{page}/{row}", self.package);
        let Some(r) =
            self.pages.iter_mut().find(|p| p.id == page).and_then(|p| p.rows.iter_mut().find(|r| r.id == row))
        else {
            return refuse(&at, "no such row");
        };
        let mut next = r.clone();
        match (&mut next.kind, value) {
            (Kind::Label { value }, Value::Text(t)) | (Kind::Text { value, .. }, Value::Text(t)) => *value = t,
            (Kind::Toggle { on }, Value::Bool(b)) => *on = b,
            (Kind::Choice { index, .. }, Value::Index(i)) => *index = i,
            (Kind::Slider { value, .. }, Value::Number(n)) | (Kind::Number { value, .. }, Value::Number(n)) => {
                *value = n
            }
            (Kind::Slider { text, .. }, Value::SliderText(t)) => *text = t,
            (Kind::List { tabs, .. }, Value::Tabs(t)) => *tabs = t,
            (Kind::Colour { value, .. }, Value::Colour(c)) => *value = c,
            (_, v) => return refuse(&at, format!("{} is no value of this row", v.kind_name())),
        }
        next.check(&at)?;
        *r = next;
        Ok(())
    }
}

impl Value {
    fn kind_name(&self) -> &'static str {
        match self {
            Value::Bool(_) => "a flag",
            Value::Index(_) => "an index",
            Value::Number(_) => "a number",
            Value::Text(_) => "a text",
            Value::SliderText(_) => "a slider's text",
            Value::Tabs(_) => "a list's tabs",
            Value::Colour(_) => "a colour",
        }
    }
}

impl Row {
    fn check(&self, at: &str) -> Result<(), Refusal> {
        text(at, "the label", &self.label, limits::LABEL, true, false)?;
        text(at, "the description", &self.description, limits::DESCRIPTION, false, true)?;
        match &self.kind {
            Kind::Header | Kind::Page { .. } | Kind::Binding => Ok(()),
            Kind::Label { value } => text(at, "the value", value, limits::VALUE, false, false),
            Kind::Action { confirm } => match confirm {
                Some(c) => text(at, "the confirmation", c, limits::DESCRIPTION, true, true),
                None => Ok(()),
            },
            Kind::Toggle { .. } => Ok(()),
            Kind::Choice { values, index } => {
                if values.is_empty() || values.len() > limits::CHOICES {
                    return refuse(at, format!("a choice has 1 to {} values", limits::CHOICES));
                }
                for v in values {
                    text(at, "a value", v, limits::VALUE, true, false)?;
                }
                if *index >= values.len() {
                    return refuse(at, format!("the index {index} is past the {} values", values.len()));
                }
                Ok(())
            }
            Kind::Slider { min, max, step, value, text: t } => {
                range(at, *min, *max, *step, false)?;
                number_in(at, *value, *min, *max)?;
                match t {
                    Some(t) => text(at, "the value's text", t, limits::VALUE, false, false),
                    None => Ok(()),
                }
            }
            Kind::Number { min, max, step, decimals, value } => {
                range(at, *min, *max, *step, true)?;
                if *decimals > limits::DECIMALS {
                    return refuse(at, format!("at most {} decimals", limits::DECIMALS));
                }
                number_in(at, *value, *min, *max)
            }
            Kind::Text { value, max_len } => {
                if !(1..=limits::TEXT).contains(max_len) {
                    return refuse(at, format!("a text's length is 1 to {}", limits::TEXT));
                }
                text(at, "the text", value, *max_len, false, false)
            }
            Kind::List { tabs: t, .. } => tabs(at, t),
            Kind::Colour { value, swatches, wheel } => {
                colour(at, *value)?;
                if swatches.len() > limits::SWATCHES {
                    return refuse(at, format!("a colour has at most {} swatches", limits::SWATCHES));
                }
                if swatches.is_empty() && !wheel {
                    return refuse(at, "a colour without the wheel needs swatches");
                }
                swatches.iter().try_for_each(|&c| colour(at, c))
            }
            Kind::Canvas { rows } => {
                if !(1..=limits::CANVAS_ROWS).contains(rows) {
                    return refuse(at, format!("a canvas covers 1 to {} rows", limits::CANVAS_ROWS));
                }
                Ok(())
            }
        }
    }

    pub fn focusable(&self) -> bool {
        !matches!(self.kind, Kind::Header | Kind::Label { .. })
    }

    pub fn steps(&self) -> bool {
        match &self.kind {
            Kind::Toggle { .. } | Kind::Choice { .. } | Kind::Slider { .. } | Kind::Number { .. } => true,
            Kind::Colour { swatches, .. } => !swatches.is_empty(),
            _ => false,
        }
    }

    pub fn cells(&self) -> usize {
        match self.kind {
            Kind::Canvas { rows } => usize::from(rows.clamp(1, limits::CANVAS_ROWS)),
            _ => 1,
        }
    }

    pub fn hears_input(&self) -> bool {
        self.input || matches!(self.kind, Kind::Canvas { .. })
    }
}
