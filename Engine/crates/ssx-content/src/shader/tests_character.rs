use super::*;

fn check(src: &str) -> Result<Accepted, Vec<Problem>> {
    check_hook(HookFamily::Character, src.as_bytes(), &Limits::default())
}

fn refused(src: &str, want: &str) {
    match check(src) {
        Ok(a) => panic!("accepted ({}), wanted a refusal with {want:?}:\n{src}", a.summary()),
        Err(p) => assert!(p.iter().any(|(_, _, m)| m.contains(want)), "{p:?} has no {want:?}\n{src}"),
    }
}

const HEAD: &str = "fn surface(input: SurfaceIn, base: Surface, look: Look, diffuse: texture_2d<f32>, \
                    diffuse_sampler: sampler, normal_map: texture_2d<f32>, specular_map: texture_2d<f32>, \
                    part_mask: texture_2d<f32>, map_sampler: sampler) -> Surface {";

fn surface(body: &str) -> String {
    format!("{HEAD}\n    var out = base;\n{body}\n    return out;\n}}\n")
}

#[test]
fn the_template_and_the_identity_pass_with_their_worst_case() {
    let t = check(CHARACTER_TEMPLATE).expect("the character template");
    let s = t.surface.expect("a surface hook");
    assert!(t.vertex.is_some());
    assert_eq!(s.texture_reads, 1, "{}", t.summary());
    assert!(s.operations > 0 && s.operations < Limits::default().max_operations, "{}", t.summary());
    let i = check(CHARACTER_IDENTITY).expect("the identity");
    assert_eq!(i.surface.map(|c| c.texture_reads), Some(0));
    assert_eq!(HookFamily::parse("character"), Some(HookFamily::Character));
    assert_eq!(HookFamily::parse("terrain"), Some(HookFamily::Terrain));
    assert_eq!(HookFamily::parse("weather"), None);
}

#[test]
fn the_signature_is_the_familys() {
    let object = "fn surface(input: SurfaceIn, base: Surface, diffuse: texture_2d<f32>, diffuse_sampler: sampler, \
                  normal_map: texture_2d<f32>, specular_map: texture_2d<f32>, map_sampler: sampler) -> Surface {\n    \
                  return base;\n}\n";
    refused(object, "look: Look");
    let swapped = HEAD.replace("look: Look", "look: SurfaceIn");
    refused(&format!("{swapped}\n    return base;\n}}\n"), "`surface` must be");
    refused(&format!("struct Look {{ x: f32 }}\n{}", surface("")), "not valid WGSL");
    let vertex = "fn vertex_offset(input: VertexIn) -> vec3<f32> {\n    return input.normal * 0.01;\n}\n";
    assert!(check(vertex).expect("a vertex hook").vertex.is_some());
}

#[test]
fn a_look_value_bounds_no_loop_and_nothing_binds() {
    refused(
        &surface("    for (var i = 0.0; i < look.info.x; i += 1.0) { out.rim += 0.1; }"),
        "bound is not a constant",
    );
    refused(&surface("    loop { out.rim += 1.0; }"), "loops must be");
    refused(&surface("    while out.rim < 2.0 { out.rim += 1.0; }"), "loops must be");
    let parts = check(&surface(
        "    for (var k = 1u; k < 9u; k++) { if look.colour[k].a > 0.5 { out.base_color = look.colour[k]; } }",
    ))
    .expect("a loop over the parts");
    assert!(parts.surface.is_some());
    refused(
        &format!("@group(2) @binding(108) var<uniform> mine: vec4<f32>;\n{}", surface("    out.rim = mine.x;")),
        "a binding",
    );
    refused(&format!("var<private> kept: f32;\n{}", surface("")), "a module-scope variable");
    refused(&format!("@fragment fn main() {{}}\n{}", surface("")), "entry point");
    refused(
        &surface(
            "    for (var i = 0; i < 65; i++) {\n        out.base_color += textureSampleLevel(part_mask, map_sampler, \
             input.uv, 0.0);\n    }",
        ),
        "texture reads per invocation, over the cap",
    );
    let big = format!("{}// {}\n", surface(""), "x".repeat(Limits::default().max_bytes));
    refused(&big, "over the shader cap");
}

#[test]
fn the_vertex_input_is_the_object_familys() {
    let vertex_in = |types: &'static str| {
        let at = types.find("struct VertexIn {").expect("a VertexIn");
        let end = types[at..].find('}').expect("its end") + at;
        types[at..=end].lines().map(|l| l.split("//").next().unwrap_or("").trim()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(vertex_in(CHARACTER_TYPES), vertex_in(OBJECT_TYPES));
    assert_eq!(HookFamily::Character.interface(), ["SurfaceIn", "Surface", "Look", "VertexIn"]);
}

#[test]
fn a_vertex_hook_is_told_apart_as_the_check_reads_it() {
    let c = HookFamily::Character;
    assert_eq!(defines_vertex_hook(c, CHARACTER_IDENTITY), Some(true));
    let surface_only = CHARACTER_IDENTITY.split("fn vertex_offset").next().unwrap();
    assert!(check_hook(c, surface_only.as_bytes(), &Limits::default()).is_ok_and(|a| a.vertex.is_none()));
    assert_eq!(defines_vertex_hook(c, surface_only), Some(false));
    let commented =
        format!("{surface_only}// fn vertex_offset(input: VertexIn) -> vec3<f32>\n/* fn vertex_offset */\n");
    assert_eq!(defines_vertex_hook(c, &commented), Some(false));
    assert_eq!(defines_vertex_hook(c, "fn surface(\n  oops"), None);
    assert_eq!(defines_vertex_hook(c, &" ".repeat(Limits::default().max_bytes + 1)), None);
}
