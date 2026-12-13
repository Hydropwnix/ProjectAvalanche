use std::fmt::Write as _;

use ssx_content::manifest::Declarations;

use super::{Ty, records_at, specs_for};
use crate::host::Side;
use crate::host::game::keys::{BINDABLE, BINDABLE_2, keys_at};

pub const HANDLE_TYPES: [&str; 3] = ["Element", "Timer", "LatentHandle"];

pub fn type_text(ty: &Ty) -> String {
    match ty {
        Ty::Nil => "nil".into(),
        Ty::Bool => "boolean".into(),
        Ty::Number { .. } | Ty::Int { .. } => "number".into(),
        Ty::Str { .. } | Ty::Name(_) => "string".into(),
        Ty::Enum(options) => options.iter().map(|o| format!("{o:?}")).collect::<Vec<_>>().join(" | "),
        Ty::Element => "Element".into(),
        Ty::Elements => "Element | { Element }".into(),
        Ty::Function => "(...any) -> ...any".into(),
        Ty::Timer => "Timer".into(),
        Ty::Latent => "LatentHandle".into(),
        Ty::Value => "NetValue".into(),
        Ty::Any => "any".into(),
        Ty::Opt(inner) => {
            let t = type_text(inner);
            if t.contains(' ') { format!("({t})?") } else { format!("{t}?") }
        }
        Ty::List(inner) => format!("{{ {} }}", type_text(inner)),
        Ty::Record(name) => (*name).into(),
        Ty::Vec3 { .. } => "Vec3".into(),
        Ty::Handle(name) => (*name).into(),
    }
}

fn bindable_keys(options: &[&str]) -> bool {
    options == BINDABLE || options == BINDABLE_2
}

fn named_text(ty: &Ty) -> String {
    match ty {
        Ty::Enum(options) if bindable_keys(options) => "BindableKey".into(),
        Ty::Opt(inner @ Ty::Enum(options)) if bindable_keys(options) => format!("{}?", named_text(inner)),
        other => type_text(other),
    }
}

fn handler_alias(event: &str) -> String {
    let mut c = event.chars();
    c.next().map_or(String::new(), |f| f.to_ascii_uppercase().to_string() + c.as_str() + "Handler")
}

fn host_events(side: Side, api: u32) -> impl Iterator<Item = &'static crate::host::events::HostEvent> {
    crate::host::events::host_events_at(side, api)
}

fn add_event_handler(side: Side, api: u32) -> String {
    let mut overloads: Vec<String> = host_events(side, api)
        .map(|e| {
            format!(
                "((name: {:?}, element: Element, handler: {}, propagate: boolean?) -> boolean)",
                e.name,
                handler_alias(e.name)
            )
        })
        .collect();
    overloads
        .push("((name: string, element: Element, handler: (...any) -> ...any, propagate: boolean?) -> boolean)".into());
    format!("declare addEventHandler: {}\n", overloads.join(" & "))
}

#[derive(Clone, Copy, PartialEq)]
enum Params {
    Declaration,
    Type,
}

fn params(spec: &super::Spec, at: Params) -> String {
    let mut ps: Vec<String> = spec.params.iter().map(|p| format!("{}: {}", p.name, named_text(&p.ty))).collect();
    if let Some(rest) = &spec.rest {
        ps.push(match at {
            Params::Declaration => format!("...: {}", type_text(rest)),
            Params::Type => format!("...{}", type_text(rest)),
        });
    }
    ps.join(", ")
}

fn returns(spec: &super::Spec) -> String {
    match spec.returns {
        [] => "()".into(),
        [one] => type_text(one),
        many => format!("({})", many.iter().map(type_text).collect::<Vec<_>>().join(", ")),
    }
}

pub fn generate(side: Side, api: u32) -> String {
    generate_for(side, api, &Declarations::NONE)
}

pub fn generate_for(side: Side, api: u32, grants: &Declarations) -> String {
    let mut out = String::new();
    for h in HANDLE_TYPES {
        let _ = writeln!(out, "declare extern type {h} with\nend\n");
    }
    out.push_str("export type NetValue = nil | boolean | number | string | Element | { [any]: any }\n");
    if side == Side::Client {
        let _ = writeln!(out, "export type BindableKey = {}", type_text(&Ty::Enum(keys_at(api))));
    }
    for (name, fields) in records_at(api) {
        let fs: Vec<String> = fields.iter().map(|(f, t)| format!("{f}: {}", named_text(t))).collect();
        let _ = writeln!(out, "export type {name} = {{ {} }}", fs.join(", "));
    }
    for e in host_events(side, api) {
        let ps: Vec<String> = e
            .params
            .iter()
            .map(|p| match p.name {
                "..." => format!("...{}", named_text(&p.ty)),
                name => format!("{name}: {}", named_text(&p.ty)),
            })
            .collect();
        let _ = writeln!(out, "export type {} = ({}) -> ()", handler_alias(e.name), ps.join(", "));
    }
    out.push('\n');
    let all: Vec<_> = specs_for(side, api, grants).collect();
    handles(&mut out, &all);
    let mut globals = vec![
        ("root", "Element"),
        ("resourceRoot", "Element"),
        ("source", "Element"),
        ("this", "Element"),
        ("eventName", "string"),
    ];
    match side {
        Side::Server => globals.push(("client", "Element?")),
        Side::Client => globals.push(("localPlayer", "Element?")),
    }
    for (name, ty) in globals {
        let _ = writeln!(out, "declare {name}: {ty}");
    }
    out.push_str(
        "declare exports: ((name: string, fn: (...any) -> ...any) -> ()) & { [string]: { [string]: (self: any, ...any) -> ...any } }\n\n",
    );
    for spec in all.iter().filter(|s| !s.name.contains('.')) {
        if spec.name == "addEventHandler" {
            out.push_str(&add_event_handler(side, api));
            continue;
        }
        let _ =
            writeln!(out, "declare function {}({}): {}", spec.name, params(spec, Params::Declaration), returns(spec));
    }
    libraries(&mut out, &all);
    out
}

fn handles(out: &mut String, all: &[&super::Spec]) {
    let mut names: Vec<&str> = all
        .iter()
        .flat_map(|s| s.returns.iter())
        .filter_map(|t| match t {
            Ty::Handle(name) | Ty::Opt(Ty::Handle(name)) => Some(*name),
            _ => None,
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        let _ = writeln!(out, "declare extern type {name} with");
        for m in super::handle_methods(name) {
            let method = m.name.split_once(':').map_or(m.name, |(_, k)| k);
            let rest: Vec<String> =
                m.params.iter().skip(1).map(|p| format!("{}: {}", p.name, named_text(&p.ty))).collect();
            let ps = std::iter::once("self".to_string()).chain(rest).collect::<Vec<_>>().join(", ");
            let _ = writeln!(out, "    function {method}({ps}): {}", returns(m));
        }
        out.push_str("end\n\n");
    }
}

fn libraries(out: &mut String, all: &[&super::Spec]) {
    let mut libs: Vec<&str> = all.iter().filter_map(|s| s.name.split_once('.').map(|(l, _)| l)).collect();
    libs.sort_unstable();
    libs.dedup();
    for lib in libs {
        let members: Vec<String> = all
            .iter()
            .filter_map(|s| {
                let (l, m) = s.name.split_once('.')?;
                (l == lib).then(|| format!("    {m}: ({}) -> {},", params(s, Params::Type), returns(s)))
            })
            .collect();
        let _ = writeln!(out, "\ndeclare {lib}: {{\n{}\n}}", members.join("\n"));
    }
}

pub fn file_name(side: Side, api: u32) -> String {
    format!("ssx-api{api}-{}.d.luau", side.name())
}

pub fn view_file_name(api: u32) -> String {
    format!("ssx-api{api}-client-view.d.luau")
}

pub fn generate_view(api: u32) -> String {
    generate_for(Side::Client, api, &Declarations { view: true, ..Declarations::NONE })
}
