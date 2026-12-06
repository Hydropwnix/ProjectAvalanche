use super::*;

fn s(v: &str) -> NetValue {
    NetValue::String(v.as_bytes().to_vec())
}

fn n(v: f64) -> NetValue {
    NetValue::Number(v)
}

fn t(fields: Vec<(&str, NetValue)>) -> NetValue {
    NetValue::Table(fields.into_iter().map(|(k, v)| (s(k), v)).collect())
}

fn suit() -> NetValue {
    t(vec![
        ("hook", s("shaders/suit.wgsl")),
        (
            "masks",
            seq(vec![t(vec![
                ("texture", s("ssx:texture/zoe_jacket_00_diffuse")),
                ("image", s("suits:generated/mask")),
            ])]),
        ),
        (
            "parts",
            seq(vec![t(vec![
                ("colour", n(f64::from(0xFF8000u32))),
                ("finish", t(vec![("specular", n(1.0)), ("eccentricity", n(40.0)), ("rim", n(2.0))])),
                (
                    "glow",
                    t(vec![
                        ("colour", n(f64::from(0x00FFFFu32))),
                        ("intensity", n(60.0)),
                        ("always", NetValue::Bool(true)),
                    ]),
                ),
            ])]),
        ),
        ("glow", t(vec![("intensity", n(80.0))])),
    ])
}

#[test]
fn a_look_reads_and_comes_back_as_given() {
    let look = look_of(&suit()).and_then(|l| l.checked("suits")).expect("the suit");
    assert_eq!(look.parts.len(), 1);
    assert_eq!(look.whole.glow.map(|g| (g.colour, g.intensity, g.always)), Some((None, 80.0, false)));
    assert_eq!(look_of(&look_value(&look)), Ok(look));
}

#[test]
fn every_value_is_checked() {
    let refused = |v: NetValue, want: &str| {
        let e = look_of(&v).and_then(|l| l.checked("suits")).expect_err("refused");
        assert!(e.contains(want), "{e} has no {want:?}");
    };
    refused(t(vec![("shader", s("x.wgsl"))]), "has no field \"shader\"");
    refused(t(vec![("parts", NetValue::Table(vec![(n(2.0), t(vec![]))]))]), "keys 1 to n");
    refused(t(vec![("parts", seq(vec![t(vec![]); 9]))]), "at most 8");
    refused(
        t(vec![("finish", t(vec![("specular", n(f64::NAN)), ("eccentricity", n(1.0)), ("rim", n(1.0))]))]),
        "finite",
    );
    refused(t(vec![("glow", t(vec![("intensity", n(f64::INFINITY))]))]), "look.glow.intensity");
    refused(t(vec![("glow", t(vec![("intensity", n(1e9))]))]), "look.glow.intensity");
    refused(t(vec![("colour", n(f64::from(0x100_0000u32)))]), "0xRRGGBB");
    refused(t(vec![("colour", n(0.5))]), "0xRRGGBB");
    refused(t(vec![("finish", t(vec![("rim", n(2.0))]))]), "look.finish.specular");
    refused(t(vec![("glow", t(vec![("colour", n(1.0))]))]), "look.glow.intensity");
    refused(
        t(vec![("masks", seq(vec![t(vec![("texture", s("ssx:texture/a")), ("image", s("other:generated/m"))])]))]),
        "package's images",
    );
    refused(t(vec![("hook", s("../x.wgsl"))]), "hook");
    refused(n(1.0), "a table expected");
}
