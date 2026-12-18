pub mod disk;
pub mod docs;
pub mod hostile;
pub mod patches;
pub mod publisher;
pub mod site;
pub mod tree;

use std::hash::{BuildHasher as _, RandomState};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use blake2::digest::consts::U32;
use blake2::{Blake2b, Blake2b512, Digest as _};
use ed25519_dalek::{Signer as _, SigningKey};

use crate::signed::PublicKey;
use crate::types::{Hash, Time};

pub const NOW: Time = Time(1_797_465_600);

pub struct Key {
    id: [u8; 8],
    key: SigningKey,
}

impl Key {
    #[expect(clippy::new_without_default, reason = "a default key would be a known one")]
    pub fn new() -> Self {
        let random = [RandomState::new(), RandomState::new()].map(|s| [s.hash_one(0u64), s.hash_one(1u64)]);
        let seed = Hash::of(&random.concat().iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>());
        let id = RandomState::new().hash_one(0u64).to_le_bytes();
        Self { id, key: SigningKey::from_bytes(&seed.0) }
    }

    pub fn public_text(&self) -> String {
        STANDARD.encode([&b"Ed"[..], &self.id, self.key.verifying_key().as_bytes()].concat())
    }

    pub fn secret_text(&self) -> String {
        let secret = [&self.key.to_bytes()[..], self.key.verifying_key().as_bytes()].concat();
        let sum = Blake2b::<U32>::new().chain_update(b"Ed").chain_update(self.id).chain_update(&secret).finalize();
        STANDARD.encode([&b"Ed\0\0B2"[..], &[0; 48], &self.id, &secret, &sum].concat())
    }

    pub fn public(&self) -> PublicKey {
        PublicKey::parse(&self.public_text()).expect("a key of this kind")
    }

    pub fn sign(&self, document: &[u8]) -> Vec<u8> {
        sign_as(self, b"ED", document)
    }
}

pub fn sign_as(key: &Key, tag: &[u8; 2], document: &[u8]) -> Vec<u8> {
    let signature = match tag {
        b"ED" => key.key.sign(&Blake2b512::digest(document)),
        _ => key.key.sign(document),
    };
    let trusted = "made by a test";
    let global = key.key.sign(&[&signature.to_bytes()[..], trusted.as_bytes()].concat());
    let line = STANDARD.encode([&tag[..], &key.id, &signature.to_bytes()].concat());
    let global = STANDARD.encode(global.to_bytes());
    let block = format!("untrusted comment: a test key\n{line}\ntrusted comment: {trusted}\n{global}\n");
    [block.as_bytes(), document].concat()
}
