pub mod view;

use std::fmt;

use crate::id::{ContentId, IdError, MAX_ID_LEN, check_path, valid_namespace};
use crate::user::{FileKind, USER, UserId};

pub const VIEW: &str = "view";
pub const GENERATED: &str = "generated";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LiveId {
    View { package: String, n: u32 },
    Generated { package: String, name: String },
    User { package: String, kind: FileKind, name: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageRef {
    Content(ContentId),
    Live(LiveId),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    #[error(transparent)]
    Id(#[from] IdError),
    #[error("a view's number {0:?} is not a whole number in 1..=4294967295 written without leading zeros")]
    ViewNumber(String),
    #[error("{0:?} is not a user file's id (<package>:user/<kind>/<name>, a name of a-z 0-9 _ -)")]
    UserId(String),
    #[error("{0} is not an image (a user file of the kind image is, and a movie's first picture)")]
    NotAnImage(String),
}

impl LiveId {
    pub fn view(package: &str, n: u32) -> Result<LiveId, LiveError> {
        Self::parse(&format!("{package}:{VIEW}/{n}"))
    }

    pub fn generated(package: &str, name: &str) -> Result<LiveId, LiveError> {
        Self::parse(&format!("{package}:{GENERATED}/{name}"))
    }

    pub fn user(package: &str, kind: FileKind, name: &str) -> Result<LiveId, LiveError> {
        Self::parse(&format!("{package}:{USER}/{}/{name}", kind.name()))
    }

    pub fn parse(s: &str) -> Result<LiveId, LiveError> {
        let (package, kind, path) = split(s)?;
        match kind {
            VIEW => match path.parse::<u32>() {
                Ok(n) if n > 0 && path.bytes().all(|b| b.is_ascii_digit()) && !path.starts_with('0') => {
                    Ok(LiveId::View { package: package.to_string(), n })
                }
                _ => Err(LiveError::ViewNumber(path.to_string())),
            },
            GENERATED => {
                check_path(path, package.len() + 1 + kind.len() + 1)?;
                Ok(LiveId::Generated { package: package.to_string(), name: path.to_string() })
            }
            USER => {
                let id = UserId::parse(s).ok_or_else(|| LiveError::UserId(s.to_string()))?;
                if id.kind() == FileKind::Audio {
                    return Err(LiveError::NotAnImage(id.to_string()));
                }
                Ok(LiveId::User { package: package.to_string(), kind: id.kind(), name: id.name().to_string() })
            }
            other => Err(IdError::UnknownKind(other.to_string()).into()),
        }
    }

    pub fn package(&self) -> &str {
        match self {
            LiveId::View { package, .. } | LiveId::Generated { package, .. } | LiveId::User { package, .. } => package,
        }
    }
}

fn split(s: &str) -> Result<(&str, &str, &str), IdError> {
    if s.is_empty() {
        return Err(IdError::Empty);
    }
    if s.len() > MAX_ID_LEN {
        return Err(IdError::TooLong(s.len()));
    }
    let (ns, rest) = s.split_once(':').ok_or(IdError::NoNamespace)?;
    if !valid_namespace(ns) {
        return Err(IdError::BadNamespace(ns.to_string()));
    }
    let (kind, path) = rest.split_once('/').unwrap_or((rest, ""));
    Ok((ns, kind, path))
}

impl ImageRef {
    pub fn parse(s: &str) -> Result<ImageRef, LiveError> {
        match split(s)? {
            (_, VIEW | GENERATED | USER, _) => LiveId::parse(s).map(ImageRef::Live),
            _ => Ok(ImageRef::Content(ContentId::parse(s)?)),
        }
    }
}

impl fmt::Display for LiveId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LiveId::View { package, n } => write!(f, "{package}:{VIEW}/{n}"),
            LiveId::Generated { package, name } => write!(f, "{package}:{GENERATED}/{name}"),
            LiveId::User { package, kind, name } => write!(f, "{package}:{USER}/{}/{name}", kind.name()),
        }
    }
}

impl fmt::Display for ImageRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageRef::Content(id) => id.fmt(f),
            ImageRef::Live(id) => id.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_ids_round_trip_and_are_checked() {
        let v = LiveId::view("shop", 3).unwrap();
        assert_eq!(v.to_string(), "shop:view/3");
        assert_eq!(LiveId::parse("shop:view/3").unwrap(), v);
        let g = LiveId::generated("shop", "icons/zoe_1").unwrap();
        assert_eq!(g.to_string(), "shop:generated/icons/zoe_1");
        assert_eq!(g.package(), "shop");
        for bad in
            ["shop:view/0", "shop:view/03", "shop:view/+3", "shop:view/4294967296", "shop:view/", "shop:view/1/2"]
        {
            assert!(matches!(LiveId::parse(bad), Err(LiveError::ViewNumber(_))), "{bad}");
        }
        for bad in ["Shop:view/1", "shop:generated/", "shop:generated/a//b", "shop:generated/../x", "shop:generated/A"]
        {
            assert!(matches!(LiveId::parse(bad), Err(LiveError::Id(_))), "{bad}");
        }
        assert!(LiveId::parse("shop:texture/a").is_err());
        assert!(LiveId::generated("shop", &"a".repeat(MAX_ID_LEN)).is_err());
    }

    #[test]
    fn an_image_is_a_texture_or_a_live_image() {
        assert_eq!(ImageRef::parse("ssx:texture/fe/logo").unwrap().to_string(), "ssx:texture/fe/logo");
        assert!(matches!(ImageRef::parse("shop:view/1"), Ok(ImageRef::Live(LiveId::View { n: 1, .. }))));
        assert!(matches!(ImageRef::parse("shop:generated/icon"), Ok(ImageRef::Live(_))));
        assert!(ImageRef::parse("shop:view/x").is_err());
        assert!(ImageRef::parse("shop:nothing/x").is_err());
        assert!(ImageRef::parse("").is_err());
    }

    #[test]
    fn a_user_image_is_a_live_image_of_the_kind_image_or_a_movies_first_picture() {
        let u = LiveId::user("shop", FileKind::Image, "cover_2").unwrap();
        assert_eq!(u.to_string(), "shop:user/image/cover_2");
        assert_eq!(u.package(), "shop");
        assert_eq!(LiveId::parse("shop:user/image/cover_2").unwrap(), u);
        assert!(matches!(ImageRef::parse("shop:user/image/cover_2"), Ok(ImageRef::Live(LiveId::User { .. }))));
        let m = LiveId::parse("shop:user/movie/intro").unwrap();
        assert_eq!(m, LiveId::User { package: "shop".into(), kind: FileKind::Movie, name: "intro".into() });
        assert_eq!(m.to_string(), "shop:user/movie/intro");
        assert_ne!(m, LiveId::user("shop", FileKind::Image, "intro").unwrap(), "a movie and a picture of one name");
        assert!(matches!(LiveId::parse("shop:user/audio/song"), Err(LiveError::NotAnImage(_))));
        assert!(matches!(LiveId::user("shop", FileKind::Audio, "song"), Err(LiveError::NotAnImage(_))));
        for bad in
            ["shop:user/image/", "shop:user/image/a/b", "shop:user/image/A", "shop:user/image/a.png", "shop:user/x/a"]
        {
            assert!(matches!(ImageRef::parse(bad), Err(LiveError::UserId(_))), "{bad}");
        }
        assert!(matches!(LiveId::parse("shop:user/image/con"), Err(LiveError::UserId(_))), "a Windows device name");
    }
}
