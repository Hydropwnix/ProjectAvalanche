use crate::tu_download::Failure;

// PORT(choice): title update 3.02's step in words: what the update is, that it comes from XboxUnity (a community
// archive, named as such) and is checked by its SHA-256 before it is installed, that Microsoft's server no longer has
// it, the fallback of the player's own copy (the file tu00000002_00000000, its folder or a .zip), the button
// "DOWNLOAD 3.02 · 9 MB" with its progress in whole percents, and each way a download can end. The console's
// system downloaded the update from Xbox Live by itself, with no launcher.
pub const HEADING: &str = "Install title update 3.02";

pub const INTRO: &str = "SSX's last update, 3.02 (July 2012), is part of the game Project Avalanche runs: its \
     head-to-head events, texts and fixes. The project includes none of EA's files, so the launcher downloads it from \
     XboxUnity, a community archive of Xbox 360 updates, when you press Download: one file of 9.3 MB, checked against \
     the update's known SHA-256 before it is installed. Microsoft's own server no longer has it. You can also install \
     the update you copied from your console: the file tu00000002_00000000, its folder or a .zip of it.";

pub const OFFER: &str = "From XboxUnity, checked before it is installed. ";

pub const STATUS: &str = "Title update 3.02 needed";

pub const FROM_FILE: &str = "Install from a file\u{2026}";
pub const FROM_FOLDER: &str = "Install from a folder\u{2026}";

pub const INSTALLING: &str = "Checking the package and unpacking its files into the launcher's folder.";

pub const NOT_STARTED: &str = "not started: title update 3.02 is not installed (Play offers the download)";
pub const NOT_READ_YET: &str = "not started: the installed title updates are still being read; try again";

pub const HOST_NEEDS: &str =
    "Title update 3.02 is needed: the server runs as 3.02, as the game. Play offers the download.";

pub fn failure(f: &Failure) -> (String, Option<String>) {
    let file = "Install it from a file instead, or try again later.";
    let none = "Nothing was installed.";
    match f {
        Failure::Unreachable(why) => (
            format!("XboxUnity could not be reached. Check the internet connection and try again. {file}"),
            Some(why.clone()),
        ),
        Failure::Date(why) => (
            "XboxUnity's certificate is not valid at this computer's date. Check the date and time, then try again."
                .into(),
            Some(why.clone()),
        ),
        Failure::Status(404) => (
            "XboxUnity does not have the update at its address any more. Install it from a file \
             instead."
                .into(),
            None,
        ),
        Failure::Status(code) => (format!("XboxUnity answered with an error (HTTP {code}). {file}"), None),
        Failure::TooLong(bytes) | Failure::TooShort(bytes) => (
            format!("XboxUnity sent a file of another size than title update 3.02's (9 318 400 bytes). {none} {file}"),
            Some(format!("{bytes} bytes")),
        ),
        Failure::Hash | Failure::ContentId => (
            format!("XboxUnity sent other bytes than title update 3.02's: the check refused them. {none} {file}"),
            Some(if *f == Failure::Hash { "another SHA-256" } else { "another content id" }.into()),
        ),
        Failure::Broken(why) => {
            (format!("The connection broke during the download. Try again. {file}"), Some(why.clone()))
        }
        Failure::Stalled(why) => (format!("The download stopped moving. Try again. {file}"), Some(why.clone())),
        Failure::Stopped => ("The download was cancelled. Nothing was installed.".into(), None),
        Failure::Disk(why) => (
            "The download could not be written into the launcher's folder. Free some space, then try again.".into(),
            Some(why.clone()),
        ),
        Failure::Install(why) => {
            ("The update was downloaded and checked, but it could not be installed.".into(), Some(why.clone()))
        }
    }
}

pub fn progress(received: u64, total: u64) -> String {
    format!("{:.1} of {:.1} MB", received as f64 / 1e6, total as f64 / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_has_its_words() {
        let cases = [
            Failure::Unreachable("dns".into()),
            Failure::Date("expired".into()),
            Failure::Status(404),
            Failure::Status(503),
            Failure::TooLong(9_318_401),
            Failure::TooShort(12),
            Failure::Hash,
            Failure::ContentId,
            Failure::Broken("reset".into()),
            Failure::Stalled("timed out".into()),
            Failure::Stopped,
            Failure::Disk("full".into()),
            Failure::Install("no title update".into()),
        ];
        for f in &cases {
            let (text, _) = failure(f);
            assert!(text.ends_with('.'), "{f:?}: {text}");
        }
        assert_eq!(
            failure(&Failure::Status(503)).0,
            "XboxUnity answered with an error (HTTP 503). Install it from a file instead, or try again later."
        );
        assert_eq!(failure(&Failure::TooShort(12)).1.as_deref(), Some("12 bytes"));
        assert_eq!(progress(4_650_000, 9_318_400), "4.7 of 9.3 MB");
    }
}
