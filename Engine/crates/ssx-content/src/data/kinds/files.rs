use super::super::schema::{FieldSchema, FieldType, RecordSchema, Scalar};
use super::{P, SIM, f, fields_of, generated, id, s, text};
use crate::id::Kind;

#[cfg(test)]
mod tests;

const F32_MAX: f64 = f32::MAX as f64;

fn float(min: f64, max: f64) -> FieldType {
    s(Scalar::Float { min, max, f32: true })
}

fn above_zero() -> f64 {
    f64::from(f32::from_bits(1))
}

fn one_of(names: &[&str]) -> FieldType {
    text(names.iter().map(|n| n.len()).max().unwrap_or(0), names)
}

fn required(mut x: FieldSchema) -> FieldSchema {
    x.optional = false;
    x
}

fn noted(mut x: FieldSchema, note: &str) -> FieldSchema {
    x.note = note.into();
    x
}

pub fn object() -> RecordSchema {
    use crate::object::{self as o, Bound};
    let mut typed = Vec::new();
    for &(name, n, bound) in &o::RIGID_BODY_FIELDS {
        let (min, max) = match bound {
            Bound::Any => (-F32_MAX, F32_MAX),
            Bound::AboveZero => (above_zero(), F32_MAX),
            Bound::NotNegative => (0.0, F32_MAX),
        };
        let ty = if n == 1 { float(min, max) } else { FieldType::Tuple(vec![float(min, max); n]) };
        let mut x = required(f(ty, SIM, "ssx-physics RigidBodyDef (rigid-bodies.md §2)"));
        if name == o::RIGID_BODY_AXIS {
            x.note = format!("of unit length (within {})", o::AXIS_TOLERANCE);
        }
        typed.push((name, x));
    }
    let body = generated("rigid_body", fields_of::<o::RigidBody>(), typed);
    let (lo, hi) = (*o::AUDIO_NAME_BYTES.start(), *o::AUDIO_NAME_BYTES.end());
    let audio_name = || required(f(text(hi, &[]), P, &format!("{lo} … {hi} letters, digits or _")));
    let audio =
        generated("audio", fields_of::<o::AudioName>(), vec![("type", audio_name()), ("sub_type", audio_name())]);
    let lods = FieldType::List { elem: Box::new(float(0.0, F32_MAX)), min: 1, max: o::MAX_LODS, ascending: false };
    let (lo, hi) = (*o::MATERIAL_NAME_BYTES.start(), *o::MATERIAL_NAME_BYTES.end());
    let key = Scalar::Text { max: hi, one_of: Vec::new() };
    let materials = FieldType::Map { key, value: Box::new(id(Kind::Material)), max: usize::MAX };
    let collision = FieldType::OneOf(vec![one_of(&[o::COLLISION_NONE]), id(Kind::Model)]);
    let with_model = "only with a model";
    generated(
        "object.toml",
        fields_of::<o::RawObject>(),
        vec![
            ("model", f(id(Kind::Model), SIM, "its LODs, and its collision node unless `collision` says otherwise")),
            ("lod_thresholds", noted(f(lods, P, "one per LOD of the model"), "required with a model, refused without")),
            ("material", noted(f(id(Kind::Material), P, "the parts without a glTF material"), with_model)),
            (
                "materials",
                noted(f(materials, P, &format!("a glTF material's name ({lo} … {hi} bytes) = a material")), with_model),
            ),
            ("collision", f(collision, SIM, "\"none\", or a model's collision node (default: the model's own)")),
            ("controller", f(id(Kind::Script), SIM, "the controller script")),
            ("audio", f(FieldType::Table(Box::new(audio)), P, "the audio object's type and sub-type")),
            (
                "rigid_body",
                f(FieldType::Table(Box::new(body)), SIM, "a dynamic cylinder: its frame, mass and material"),
            ),
        ],
    )
}

pub fn sky() -> RecordSchema {
    use crate::sky as k;
    let path = |exts: &[&str], source: &str| {
        let exts: Vec<String> = exts.iter().map(|e| format!(".{e}")).collect();
        f(text(crate::path::MAX_PATH_LEN, &[]), P, &format!("{source}: a package file, {}", exts.join(" ")))
    };
    let faces = FieldType::List {
        elem: Box::new(text(crate::path::MAX_PATH_LEN, &[])),
        min: k::CUBE_FACES,
        max: k::CUBE_FACES,
        ascending: false,
    };
    let face_exts: Vec<String> = k::FACE_FILES.iter().map(|e| format!(".{e}")).collect();
    let sizes: Vec<i64> = (0..32).map(|b| 1i64 << b).take_while(|v| *v <= i64::from(*k::FACE_SIZE.end())).collect();
    let cubemap = "a cubemap's (one of cube, faces, equirect)";
    let dome = "a dome's (required)";
    let rot = k::ROTATION_DEGREES;
    generated(
        "sky.toml",
        fields_of::<k::RawSky>(),
        vec![
            ("type", required(f(one_of(&k::SKY_TYPES), P, "a cubemap or a dome"))),
            ("cube", noted(path(&k::CUBE_FILES, "a cube"), cubemap)),
            ("faces", noted(f(faces, P, &format!("+X, -X, +Y, -Y, +Z, -Z: {}", face_exts.join(" "))), cubemap)),
            ("equirect", noted(path(&k::EQUIRECT_FILES, "an equirectangular image"), cubemap)),
            ("color", noted(f(one_of(&k::COLOR_ENCODINGS), P, "how 8-bit faces and cubes are read"), "not HDR or EXR")),
            ("face_size", noted(f(s(Scalar::IntOf(sizes)), P, "the cube's face"), "an equirectangular image's only")),
            ("model", noted(f(id(Kind::Model), P, "the dome's model"), dome)),
            ("material", noted(f(id(Kind::Material), P, "the dome's material"), dome)),
            ("tint", noted(f(FieldType::Tuple(vec![float(0.0, F32_MAX); 3]), P, "RGB factors"), "not a dome's")),
            ("exposure", noted(f(float(0.0, F32_MAX), P, "a factor"), "not a dome's")),
            ("rotation", f(float(-rot, rot), P, "degrees about the vertical")),
            ("sun", f(s(Scalar::Bool), P, "")),
            ("clouds", f(s(Scalar::Bool), P, "")),
            ("midground", f(s(Scalar::Bool), P, "")),
            ("reflection", noted(f(s(Scalar::Bool), P, ""), "not a dome's")),
        ],
    )
}

pub fn music_song() -> RecordSchema {
    use crate::audio::music::{MAX_DROPS, RawSong};
    use crate::audio::opener::Opener;
    let openers: Vec<&str> = Opener::ALL.iter().map(|o| o.name()).collect();
    let seconds = float(0.0, 86_400.0);
    let list =
        |elem: FieldType, min: usize, max: usize| FieldType::List { elem: Box::new(elem), min, max, ascending: false };
    generated(
        "music.toml: a song",
        fields_of::<RawSong>(),
        vec![
            ("type", f(one_of(&["song"]), P, "a single song's; a playlist's songs leave it out")),
            ("file", required(f(text(crate::path::MAX_PATH_LEN, &[]), P, "a package path: .ogg .flac .wav .mp3 .m4a"))),
            ("Artist", f(text(256, &[]), P, "1 … 256 bytes on one line")),
            ("Title", f(text(256, &[]), P, "1 … 256 bytes on one line; default the file's name")),
            ("RaceIt", f(s(Scalar::Bool), P, "weighed 1000 for Race It events (default true)")),
            ("TrickIt", f(s(Scalar::Bool), P, "weighed 1000 for Trick It events (default true)")),
            ("SurviveIt", f(s(Scalar::Bool), P, "weighed 1000 for Survive It events (default true)")),
            ("menu", f(s(Scalar::Bool), P, "the front end's draws take it too")),
            ("drops", f(list(id(Kind::Drop), 0, MAX_DROPS), P, "only on these drops (default every drop)")),
            ("gain", f(float(0.0, 4.0), P, "on the licensed level")),
            (
                "loop",
                noted(
                    f(FieldType::Tuple(vec![seconds.clone(), seconds]), P, "[start, end] seconds"),
                    "not with opener",
                ),
            ),
            (
                "opener",
                noted(
                    f(one_of(&openers), P, "the ride's first song: the first ride ever, this session or today"),
                    "an added song only; not with loop",
                ),
            ),
        ],
    )
}

pub fn music_playlist() -> RecordSchema {
    use crate::audio::music::{MAX_SONGS, RawPlaylist};
    let song = FieldType::Table(Box::new(music_song()));
    generated(
        "music.toml: a playlist",
        fields_of::<RawPlaylist>(),
        vec![
            ("type", required(f(one_of(&["playlist"]), P, ""))),
            ("replace", f(s(Scalar::Bool), P, "only its songs play, never the game's (default false)")),
            (
                "song",
                required(f(FieldType::List { elem: Box::new(song), min: 1, max: MAX_SONGS, ascending: false }, P, "")),
            ),
        ],
    )
}

pub fn music_action() -> RecordSchema {
    use crate::audio as a;
    let range = |r: &std::ops::RangeInclusive<f64>| float(*r.start(), *r.end());
    let names = *a::NAME_BYTES.end();
    let layers = FieldType::Map {
        key: Scalar::Text { max: names, one_of: Vec::new() },
        value: Box::new(range(&a::LEVEL)),
        max: a::MAX_LAYERS,
    };
    generated(
        "music.toml [control]: an action",
        fields_of::<a::RawAction>(),
        vec![
            ("section", f(text(names, &[]), P, &format!("a section of the score, or \"{}\"", a::HELD))),
            ("when", noted(f(one_of(&a::WHEN), P, "when the section changes"), "bar needs the score's bpm")),
            ("hold", f(s(Scalar::Bool), P, "remembers the section it leaves")),
            ("stinger", f(text(names, &[]), P, "a stinger of the score")),
            ("layers", f(layers, P, "a layer of the score = its level")),
            ("fade", f(range(&a::SECONDS), P, "seconds")),
            ("volume", f(range(&a::LEVEL), P, "")),
            ("pitch", f(range(&a::PITCH), P, "")),
            ("stop", f(range(&a::SECONDS), P, "seconds")),
        ],
    )
}

pub fn texture_settings() -> RecordSchema {
    let kinds: Vec<&str> = crate::texture::TextureKind::ALL.iter().map(|k| k.as_str()).collect();
    generated(
        "textures.toml: a file's table",
        fields_of::<crate::texture::TextureSettings>(),
        vec![("kind", f(one_of(&kinds), P, "absent: the kind the game samples the texture as"))],
    )
}
