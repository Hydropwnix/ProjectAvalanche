pub mod blocklist;
pub mod browse;
pub mod http;
pub mod identity;
pub mod known;
pub mod resources;

pub use http::{Granted, JoinFailure, JoinParams, fetch_info, join, join_listed};
pub use http::{join_listed_showing, join_showing, join_showing_then_pin};
pub use identity::{IDENTITY_FILE, PlayerIdentity};
pub use known::{KNOWN_SERVERS_FILE, KnownServers, PinWrite, Trust};

#[cfg(test)]
#[test]
fn the_network_files_are_copied_into_a_new_app_folder() {
    let copied: Vec<&str> = ssx_assets::app_folder::copy_in::ITEMS.iter().map(|i| i.name).collect();
    for name in [identity::IDENTITY_FILE, known::KNOWN_SERVERS_FILE, browse::store::SERVERS_FILE] {
        assert!(copied.contains(&name), "{name}");
    }
}
