use mlua::Lua;

use super::place::{WHY, refused};
use super::{ApiError, Args, Ctx, NameKind, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::place::WantedMovie;

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const ID: Ty = Ty::Int { min: 1, max: 1 << 53 };
const ID_PARAM: &[Param] = &[Param { name: "id", ty: ID }];
const OPT_ID: Ty = Ty::Opt(&Ty::Name(NameKind::ContentId));
const MOVIE_STATES: &[&str] = &["loading", "playing", "paused", "ended", "failed", "stopped", "none"];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[(
    "MoviePlay",
    &[
        ("movie", OPT_ID),
        ("screen", OPT_ID),
        ("anchor", Ty::Opt(&Ty::Str { max: ssx_content::ui::anchor::MAX_PATH_BYTES })),
        ("loop", Ty::Opt(&Ty::Bool)),
        ("paused", Ty::Opt(&Ty::Bool)),
    ],
)];

pub static SPECS: &[Spec] = &[
    spec("movie.play", &[Param { name: "options", ty: Ty::Record("MoviePlay") }], &[Ty::Opt(&ID), WHY], play),
    spec("movie.pause", ID_PARAM, &[Ty::Bool], pause),
    spec("movie.resume", ID_PARAM, &[Ty::Bool], resume),
    spec("movie.stop", ID_PARAM, &[Ty::Bool], stop),
    spec("movie.state", ID_PARAM, &[Ty::Enum(MOVIE_STATES), WHY], state),
];

fn wanted<'a>(
    package: &str,
    field: impl Fn(&str) -> Option<&'a super::Arg>,
    catalog: &crate::host::game::Catalog,
) -> Result<WantedMovie, String> {
    let text = |name: &str| match field(name) {
        Some(super::Arg::Str(s)) => Ok(s.clone()),
        _ => Err(format!("{name}: not given")),
    };
    let flag = |name: &str| matches!(field(name), Some(super::Arg::Bool(true)));
    let movie: ssx_content::ContentId = text("movie")?.parse().map_err(|e| format!("movie: {e}"))?;
    if movie.kind() != ssx_content::Kind::Movie {
        return Err(format!("movie: {movie} is not a movie id"));
    }
    if !catalog.ids.contains_key(&movie) {
        return Err(format!("movie: {movie}: no such id in the content"));
    }
    let screen = text("screen")?;
    if !screen.parse::<ssx_content::ContentId>().is_ok_and(|id| id.kind() == ssx_content::Kind::Ui) {
        return Err(format!("screen: {screen} is no ui content id (ns:ui/path)"));
    }
    let anchor = text("anchor")?;
    ssx_content::ui::anchor::parse_path(&anchor).map_err(|why| format!("anchor: {why}"))?;
    Ok(WantedMovie {
        package: package.to_string(),
        id: 0,
        movie,
        screen,
        anchor,
        looping: flag("loop"),
        paused: flag("paused"),
    })
}

fn play(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let (now, catalog) = (w.now, w.game.catalog.clone());
    Ok(match wanted(&ctx.package, |name| a.field(0, name), &catalog).and_then(|m| w.game.places.play(m, now)) {
        Ok(id) => vec![Ret::Num(id as f64), Ret::Nil],
        Err(why) => refused(&why),
    })
}

fn id(a: &Args) -> Result<u64, ApiError> {
    Ok(u64::try_from(a.int(0).ok_or("no id")?).map_err(|_| "no movie id")?)
}

fn pause(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = id(&a)?;
    Ok(vec![Ret::Bool(ctx.host()?.lock().game.places.movie_pause(&ctx.package, id, true))])
}

fn resume(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = id(&a)?;
    Ok(vec![Ret::Bool(ctx.host()?.lock().game.places.movie_pause(&ctx.package, id, false))])
}

fn stop(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = id(&a)?;
    Ok(vec![Ret::Bool(ctx.host()?.lock().game.places.movie_stop(&ctx.package, id))])
}

fn state(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = id(&a)?;
    let host = ctx.host()?;
    let w = host.lock();
    let (s, why) = w.game.places.movie_state(&ctx.package, id, &w.game.frame.placed);
    Ok(vec![Ret::Str(s.into()), why.map_or(Ret::Nil, Ret::Str)])
}

#[cfg(test)]
mod tests {
    use super::super::Arg;
    use super::*;
    use crate::host::game::{Catalog, ContentMeta};

    fn play(fields: &[(&str, Arg)]) -> Result<WantedMovie, String> {
        let mut c = Catalog::default();
        let meta = ContentMeta { source: "ssx".into(), layer: "base" };
        c.ids.insert("ssx:movie/alps".parse().expect("an id"), meta);
        wanted("a", |name| fields.iter().find(|(k, _)| *k == name).map(|(_, v)| v), &c)
    }

    fn s(v: &str) -> Arg {
        Arg::Str(v.into())
    }

    #[test]
    fn a_movie_names_a_movie_a_screen_and_an_anchor() {
        let ok = play(&[("movie", s("ssx:movie/alps")), ("screen", s("ssx:ui/hud/hud_main")), ("anchor", s("mView"))]);
        assert!(ok.is_ok_and(|m| m.package == "a" && !m.looping && !m.paused));
        let refused = |fields: &[(&str, Arg)], why: &str| {
            let e = play(fields).expect_err("refused");
            assert!(e.contains(why), "{e:?} has no {why:?}");
        };
        let hud = || ("screen", s("ssx:ui/hud/hud_main"));
        refused(&[("movie", s("ssx:movie/none")), hud(), ("anchor", s("mView"))], "no such id");
        refused(&[("movie", s("ssx:texture/alps")), hud(), ("anchor", s("mView"))], "not a movie id");
        refused(&[("movie", s("ssx:movie/alps")), ("screen", s("ssx:movie/alps")), ("anchor", s("mView"))], "no ui");
        refused(&[("movie", s("ssx:movie/alps")), hud(), ("anchor", s("mList..item"))], "anchor: an empty segment");
        refused(&[("movie", s("ssx:movie/alps")), hud()], "anchor: not given");
    }
}
