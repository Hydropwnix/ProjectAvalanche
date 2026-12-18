pub mod attest;
pub mod check;
pub mod documents;
pub mod duties;
pub mod finished;
pub mod make;
pub mod package;
pub mod receive;
pub mod record;
pub mod show;
pub mod sign;
pub mod upkeep;

use ssx_update::pointer::Addresses;

#[cfg(not(ssx_update_test_server))]
pub const ADDRESSES: Addresses = Addresses::Https;
#[cfg(ssx_update_test_server)]
pub const ADDRESSES: Addresses = Addresses::HttpsOrThisPc;

pub const MAX_OBJECTS: usize = 900;

#[cfg(test)]
mod tests;
