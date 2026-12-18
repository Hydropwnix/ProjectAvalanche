use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use ssx_content::Kind;
use ssx_content::data::schema::{Class, FieldSchema, FieldType, RecordSchema, Scalar};

use super::LIGHTING_SIM_FIELDS;
use crate::content::GameContent;

fn field(ty: FieldType, class: Class, source: &str) -> FieldSchema {
    FieldSchema { ty, class, source: source.into(), note: String::new(), optional: true }
}

fn float() -> FieldType {
    let m = f64::from(f32::MAX);
    FieldType::Scalar(Scalar::Float { min: -m, max: m, f32: true })
}

const FINITE: &str = "any finite 32-bit float (the record's reader)";
const SIM_SOURCE: &str = "ssx-physics world/spawn.rs 594-602: the sun normalised by try_normalize (a zero or \
                          non-finite direction: no sun), the night flag compared > 0, the lamp's scale a factor";
const VIEW_NOTE: &str = "view on the presets where darkness or a whiteout is play (the night flag set, or a preset the \
                         whiteout triggers or the survive fog switch to); presentation on the others";

const VERTEX_HOOK_NOTE: &str = "view when the hook defines vertex_offset (it moves the rider's vertices: a shape drawn \
                                 anywhere shows the course's edges in the dark); a surface hook alone is presentation";

pub fn lighting(content: &GameContent) -> Result<RecordSchema, String> {
    use ssx_content::lighting::FieldType as L;
    let mut rs = RecordSchema::new("lighting");
    let disc = content.lighting_schema()?;
    if let Some(k) = crate::content::view::LIGHTING_VIEW_FIELDS.iter().find(|k| !disc.contains_key(**k)) {
        return Err(format!("the view field {k} is no field of the disc's lighting presets"));
    }
    for (name, ty) in disc.iter() {
        let view = crate::content::view::LIGHTING_VIEW_FIELDS.contains(&name.as_str());
        let (class, source) = if LIGHTING_SIM_FIELDS.contains(&name.as_str()) {
            (Class::Simulation, SIM_SOURCE)
        } else if view {
            (Class::View, FINITE)
        } else {
            (Class::Presentation, FINITE)
        };
        let ty = match ty {
            L::Float => float(),
            L::Vector4 => FieldType::Tuple(vec![float(); 4]),
            L::Texture => FieldType::Scalar(Scalar::Id(Kind::Texture)),
        };
        let mut f = field(ty, class, source);
        if view {
            f.note = VIEW_NOTE.into();
        }
        rs.fields.insert(name.clone(), f);
    }
    let sky = field(FieldType::Scalar(Scalar::Id(Kind::Sky)), Class::Presentation, "the sky it draws");
    rs.fields.insert(ssx_content::lighting::SKY_KEY.into(), sky);
    let node = FieldType::Scalar(Scalar::Text { max: 10, one_of: Vec::new() });
    rs.fields
        .insert(ssx_content::lighting::SUN_NODE_KEY.into(), field(node, Class::Presentation, "\"0x<8 hex digits>\""));
    Ok(rs)
}

pub fn postfx(big_root: &Path) -> Result<RecordSchema> {
    let ids = super::super::records::record_ids(big_root, &[(super::super::records::CLASS_POSTFX, Kind::Postfx)])?;
    let mut floats = std::collections::BTreeSet::new();
    let mut vectors: BTreeMap<String, std::collections::BTreeSet<usize>> = BTreeMap::new();
    for (&(_, key), id) in &ids {
        let p = crate::postfx::load_preset_by_key(big_root, key, id.path())?;
        floats.extend(p.floats.keys().cloned());
        for (k, v) in &p.vectors {
            vectors.entry(k.clone()).or_default().insert(v.len());
        }
    }
    let p = Class::Presentation;
    let class = |k: &str| if crate::content::view::postfx_view_key(k) { Class::View } else { p };
    let mut rs = RecordSchema::new("postfx");
    for name in floats {
        let c = class(&name);
        rs.fields.insert(name, field(float(), c, FINITE));
    }
    for (name, lens) in vectors {
        let ty = match (lens.first(), lens.last()) {
            (Some(&a), Some(&b)) if a == b => FieldType::Tuple(vec![float(); a]),
            _ => FieldType::List { elem: Box::new(float()), min: 2, max: 4, ascending: false },
        };
        let c = class(&name);
        rs.fields.insert(name, field(ty, c, "the disc's presets' length"));
    }
    let name = || FieldType::Scalar(Scalar::Text { max: 63, one_of: Vec::new() });
    rs.fields.insert(ssx_content::postfx::LAYER_KEY.into(), field(name(), Class::View, "a postfx_layers name"));
    let mut blend = RecordSchema::new("ColourCubeBlend");
    let int = |max| FieldType::Scalar(Scalar::Int { min: 0, max });
    for (k, ty) in [
        ("stack", int(255)),
        ("mode", int(2)),
        ("group", name()),
        ("weight", FieldType::Scalar(Scalar::Float { min: 0.0, max: 1.0, f32: false })),
    ] {
        let mut f = field(ty, Class::View, "");
        f.optional = false;
        blend.fields.insert(k.into(), f);
    }
    let blends =
        FieldType::List { elem: Box::new(FieldType::Table(Box::new(blend))), min: 0, max: 64, ascending: false };
    rs.fields
        .insert(ssx_content::postfx::BLENDS_KEY.into(), field(blends, Class::View, "the colour-cube stacks' groups"));
    let cube = field(FieldType::Scalar(Scalar::Id(Kind::Postfx)), Class::View, "a 1024 × 32 PNG strip");
    rs.fields.insert(ssx_content::postfx::CUBE_KEY.into(), cube);
    let hook = FieldType::Scalar(Scalar::Text { max: ssx_content::path::MAX_PATH_LEN, one_of: Vec::new() });
    rs.fields.insert(ssx_content::shader::SHADER_KEY.into(), field(hook, Class::View, "a .wgsl file of the package"));
    Ok(rs)
}

pub fn material(family: ssx_content::material::Family) -> RecordSchema {
    use ssx_content::material::{VECTOR_LEN, VECTOR_PARAMETERS};
    const READER: &str = "material::parse_toml";
    let text = |one_of: &[&str]| {
        let max = one_of.iter().map(|s| s.len()).max().unwrap_or(0);
        FieldType::Scalar(Scalar::Text { max, one_of: one_of.iter().map(|s| s.to_string()).collect() })
    };
    let required = |ty, source: &str| FieldSchema { optional: false, ..field(ty, Class::Presentation, source) };
    let mut rs = RecordSchema::new(&format!("material ({} family)", family.as_str()));
    rs.fields.insert("family".into(), required(text(&[family.as_str()]), "the family"));
    rs.fields.insert("effect".into(), required(text(family.effects()), "the family's effects"));
    if family != ssx_content::material::Family::Sky {
        let techniques = field(text(family.techniques()), Class::Presentation, "the family's techniques");
        rs.fields.insert("technique".into(), techniques);
    }
    rs.fields.insert("double_sided".into(), field(FieldType::Scalar(Scalar::Bool), Class::Presentation, READER));
    let mut textures = RecordSchema::new("textures");
    for t in family.textures() {
        let ty = FieldType::Scalar(Scalar::Id(Kind::Texture));
        textures.fields.insert(t.to_string(), field(ty, Class::Presentation, "the family's textures"));
    }
    rs.fields.insert(
        "textures".into(),
        field(FieldType::Table(Box::new(textures)), Class::Presentation, "the family's textures, by texture id"),
    );
    let mut parameters = RecordSchema::new("parameters");
    let view = family == ssx_content::material::Family::Object;
    for p in family.parameters() {
        let ty = if VECTOR_PARAMETERS.contains(p) {
            FieldType::List {
                elem: Box::new(float()),
                min: *VECTOR_LEN.start(),
                max: *VECTOR_LEN.end(),
                ascending: false,
            }
        } else {
            float()
        };
        let class = if view && crate::content::view::MATERIAL_VIEW_PARAMETERS.contains(p) {
            Class::View
        } else {
            Class::Presentation
        };
        parameters.fields.insert(p.to_string(), field(ty, class, FINITE));
    }
    rs.fields.insert(
        "parameters".into(),
        field(FieldType::Table(Box::new(parameters)), Class::Presentation, "the family's parameters"),
    );
    if let Some(hooks) = family.hooks() {
        let ty = FieldType::Scalar(Scalar::Text { max: ssx_content::path::MAX_PATH_LEN, one_of: Vec::new() });
        let class = if crate::content::view::view_vertex_hook(hooks) { Class::View } else { Class::Presentation };
        let mut f = field(ty, class, "a .wgsl file of the package");
        if !crate::content::view::view_hook(hooks) && crate::content::view::view_vertex_hook(hooks) {
            f.note = VERTEX_HOOK_NOTE.into();
        }
        rs.fields.insert(ssx_content::shader::SHADER_KEY.into(), f);
    }
    rs
}
