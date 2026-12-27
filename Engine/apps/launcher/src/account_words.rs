use ssx_ridernet_auth::{AuthError, SignOut};

use crate::ui::widgets::shown;

// PORT(choice): the Account section's words (RiderNet's sign-in in the launcher): what RiderNet is in one line, Sign
// in, the wait for the browser with Cancel and "Open the page again", the signed-in name with Manage account and Sign
// out, and each way a step can end. The console signed in through Xbox Live, with no launcher.
pub const LEAD: &str = "Your account for RiderNet, the game's online side (leaderboards, rival ghosts, Global Events): \
     one account at the project's own account server, apart from your profiles. Without it the game plays offline.";

pub const ROW: &str = "RiderNet account";
pub const READING: &str = "Reading the sign-in on this computer\u{2026}";
pub const SIGNED_OUT: &str = "Not signed in. Sign in opens the account server's page in your browser, where you sign \
     in or make an account; the launcher keeps the sign-in on this computer.";
pub const WAITING: &str = "Waiting for your browser: sign in on the page it opened, then come back here. The page \
     stays valid for 30 minutes.";
pub const STARTING: &str = "Asking the account server\u{2026}";
pub const SIGNED_IN: &str = "Manage account opens your account page in your browser: your name, password and devices, \
     and deleting the account. Sign out ends the sign-in here and at the account server.";
pub const SIGNING_OUT: &str = "Signing out\u{2026}";

pub const SIGN_IN: &str = "Sign in";
pub const CANCEL: &str = "Cancel";
pub const OPEN_AGAIN: &str = "Open the page again";
pub const MANAGE: &str = "Manage account";
pub const SIGN_OUT: &str = "Sign out";

pub fn signed_in_as(name: &str) -> String {
    format!("Signed in as {}", shown(name))
}

pub fn no_server(why: &str) -> String {
    format!("Signing in is not possible in this build: {why}")
}

pub fn unreadable(why: &str) -> String {
    format!("The sign-in on this computer cannot be used: {why} Sign in again to replace it.")
}

pub fn signed_in(name: &str) -> String {
    format!("Signed in to RiderNet as {}.", shown(name))
}

pub fn not_signed_in(e: &AuthError) -> String {
    format!("Not signed in: {e}.")
}

pub fn signed_out(result: &Result<SignOut, AuthError>, page: &str, website: bool) -> (bool, String) {
    let section = if website { "Apps with access" } else { "Applications" };
    match result {
        Ok(SignOut::Revoked) => (true, "Signed out, here and at the account server.".to_owned()),
        Ok(SignOut::NotRevoked(e)) => (
            false,
            format!(
                "Signed out on this computer, but the account server was not told ({e}). The sign-in stays valid \
                 there until it goes unused; to end it now, sign in to your account page at {page} and remove \
                 the game's access under {section}."
            ),
        ),
        Ok(SignOut::NotSignedIn) => (true, "Not signed in.".to_owned()),
        Err(e) => (false, format!("Not signed out: {e}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_out_not_revoked_names_the_page_and_its_section() {
        let failed = || Ok(SignOut::NotRevoked(AuthError::Unreachable("no answer".into())));
        let (ok, web) = signed_out(&failed(), "https://projavalanche.com/account/security/#rn-apps", true);
        assert!(!ok);
        assert!(web.contains("https://projavalanche.com/account/security/#rn-apps"), "{web}");
        assert!(web.ends_with("under Apps with access."), "{web}");
        let (_, console) = signed_out(&failed(), "http://127.0.0.1:8080/realms/community/account", false);
        assert!(console.ends_with("under Applications."), "{console}");
        assert!(signed_out(&Ok(SignOut::Revoked), "", true).0);
    }
}
