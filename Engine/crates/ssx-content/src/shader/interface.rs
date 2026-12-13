use naga::{ArraySize, Handle, Module, Scalar, ScalarKind, Type, TypeInner};

use super::HookFamily;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub ty: String,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceType {
    pub name: &'static str,
    pub members: Vec<Member>,
}

pub fn interface(family: HookFamily) -> Result<Vec<InterfaceType>, String> {
    let source = family.types();
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|e| format!("the {} family's interface: {}", family.as_str(), e.emit_to_string(source)))?;
    let mut out = Vec::new();
    for &name in family.interface() {
        let found = module.types.iter().find(|(_, t)| t.name.as_deref() == Some(name));
        let Some((_, Type { inner: TypeInner::Struct { members, .. }, .. })) = found else {
            return Err(format!("the {} family's interface declares no struct {name}", family.as_str()));
        };
        let docs = member_docs(source, name);
        let mut list = Vec::with_capacity(members.len());
        for m in members {
            let member = m.name.clone().unwrap_or_default();
            let ty = wgsl_type(&module, m.ty).map_err(|e| format!("{name}.{member}: {e}"))?;
            let doc = docs.iter().find(|(n, _)| *n == member).map(|(_, d)| d.clone()).unwrap_or_default();
            list.push(Member { name: member, ty, doc });
        }
        out.push(InterfaceType { name, members: list });
    }
    Ok(out)
}

fn wgsl_type(module: &Module, h: Handle<Type>) -> Result<String, String> {
    let t = &module.types[h];
    Ok(match &t.inner {
        TypeInner::Struct { .. } => t.name.clone().ok_or("an unnamed struct")?,
        TypeInner::Scalar(s) => scalar(*s)?.to_string(),
        TypeInner::Vector { size, scalar: s } => format!("vec{}<{}>", *size as u8, scalar(*s)?),
        TypeInner::Matrix { columns, rows, scalar: s } => {
            format!("mat{}x{}<{}>", *columns as u8, *rows as u8, scalar(*s)?)
        }
        TypeInner::Array { base, size: ArraySize::Constant(n), .. } => {
            format!("array<{}, {n}>", wgsl_type(module, *base)?)
        }
        other => return Err(format!("{other:?} is no interface member's type")),
    })
}

fn scalar(s: Scalar) -> Result<&'static str, String> {
    Ok(match (s.kind, s.width) {
        (ScalarKind::Float, 4) => "f32",
        (ScalarKind::Sint, 4) => "i32",
        (ScalarKind::Uint, 4) => "u32",
        (ScalarKind::Bool, _) => "bool",
        (kind, width) => return Err(format!("a {kind:?} scalar of {width} bytes")),
    })
}

fn member_docs(source: &str, name: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let head = format!("struct {name} {{");
    let mut inside = false;
    let (mut comment, mut open) = (Vec::<&str>::new(), false);
    for line in source.lines().map(str::trim) {
        if !inside {
            inside = line == head;
            continue;
        }
        if line.starts_with('}') {
            break;
        }
        if let Some(c) = line.strip_prefix("//") {
            if !open {
                comment.clear();
                open = true;
            }
            comment.push(c.trim());
        } else if line.is_empty() {
            comment.clear();
            open = false;
        } else if let Some((member, _)) = line.split_once(':') {
            open = false;
            out.push((member.trim().to_string(), comment.join(" ")));
        }
    }
    out
}
