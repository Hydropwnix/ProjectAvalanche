#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Opened { package: String, page: String },
    Closed { package: String },
    Edit { package: String, page: String, row: String, edit: Edit },
    RowInput { package: String, page: String, row: String, dx: f32, dy: f32, kind: InputKind },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Toggle(bool),
    Choice(usize),
    Slider(f64),
    Number(f64),
    Text(String),
    Action,
    Pick { tab: String, item: String },
    Colour(u32),
    Canvas(CanvasKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasKey {
    Left,
    Right,
    Accept,
}

impl CanvasKey {
    pub fn name(self) -> &'static str {
        match self {
            CanvasKey::Left => "left",
            CanvasKey::Right => "right",
            CanvasKey::Accept => "accept",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Drag,
    Stick,
}

impl InputKind {
    pub fn name(self) -> &'static str {
        match self {
            InputKind::Drag => "drag",
            InputKind::Stick => "stick",
        }
    }
}

impl Event {
    pub fn package(&self) -> &str {
        match self {
            Event::Opened { package, .. }
            | Event::Closed { package }
            | Event::Edit { package, .. }
            | Event::RowInput { package, .. } => package,
        }
    }
}
