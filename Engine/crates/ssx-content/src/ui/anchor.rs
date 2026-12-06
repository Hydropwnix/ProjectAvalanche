// PORT(choice): paths of at most 256 bytes, 16 segments of 64 bytes each: the disc's 6 212 named clips on its 70
// screens (`ssx-ui`'s `examples/screen_clips --all`) are at most 146 bytes, 11 segments (the equipment's gear prompt
// icon, `mView.mcEquipmentRoot…mcIconXenon.mcImageLoader`) and 31 bytes a segment
// (`mcRecommendationHeaderContainer`); the console had no anchors.
pub const MAX_PATH_BYTES: usize = 256;
pub const MAX_SEGMENTS: usize = 16;
pub const MAX_SEGMENT_BYTES: usize = 64;
pub const FOCUS: &str = "@focus";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Name(String),
    Focus,
}

pub fn parse_path(path: &str) -> Result<Vec<Segment>, String> {
    if path.len() > MAX_PATH_BYTES {
        return Err(format!("a path of {} bytes (at most {MAX_PATH_BYTES})", path.len()));
    }
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for s in path.split('.') {
        if out.len() >= MAX_SEGMENTS {
            return Err(format!("more than {MAX_SEGMENTS} segments"));
        }
        out.push(match s {
            "" => return Err("an empty segment".into()),
            FOCUS if out.is_empty() => return Err(format!("{FOCUS} follows a list or grid, never the root")),
            FOCUS => Segment::Focus,
            s if s.len() > MAX_SEGMENT_BYTES => return Err(format!("a segment of {} bytes", s.len())),
            s => Segment::Name(s.to_string()),
        });
    }
    Ok(out)
}
