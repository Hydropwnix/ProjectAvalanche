use std::ffi::OsStr;

pub const OPTION: &str = "--self-check";

fn asked(mut args: impl Iterator<Item = impl AsRef<OsStr>>) -> bool {
    args.next().is_some_and(|first| first.as_ref() == OPTION) && args.next().is_none()
}

pub fn answer() {
    if asked(std::env::args_os().skip(1)) {
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_option_alone_asks() {
        assert!(asked(["--self-check"].iter()));
        let others: [&[&str]; 7] = [
            &[],
            &[""],
            &["--self-check", ""],
            &["--self-check", "--self-check"],
            &["--play", "--self-check"],
            &["--self-check=1"],
            &["--Self-Check"],
        ];
        for args in others {
            assert!(!asked(args.iter()), "{args:?}");
        }
    }
}
