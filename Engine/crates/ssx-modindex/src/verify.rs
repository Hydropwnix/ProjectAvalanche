use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};

use super::json::Error;
use crate::types::Index;

pub const SIGNATURE_BYTES: usize = 64;

pub fn decode_signature(text: &str) -> Result<[u8; SIGNATURE_BYTES], Error> {
    let t = text.trim();
    let decoded = STANDARD.decode(t).or_else(|_| STANDARD_NO_PAD.decode(t));
    let bytes = decoded.map_err(|_| Error::at("index.json.sig", "not base64"))?;
    let len = bytes.len();
    <[u8; SIGNATURE_BYTES]>::try_from(bytes)
        .map_err(|_| Error::at("index.json.sig", format!("{len} bytes, not {SIGNATURE_BYTES}")))
}

// PORT(choice): the signature is checked with Ed25519's strict form (`verify_strict`: the key must be a real point, R
// and S canonical); the website's Node check is OpenSSL's, which refuses the same malformed encodings; the console had
// no mods index and no launcher.
pub fn verify(index_bytes: &[u8], signature_text: &str, public_key: &[u8; 32]) -> Result<(), Error> {
    let bytes = decode_signature(signature_text)?;
    let key = VerifyingKey::from_bytes(public_key)
        .map_err(|_| Error::at("the mod index's key", "not an Ed25519 public key"))?;
    key.verify_strict(index_bytes, &Signature::from_bytes(&bytes))
        .map_err(|_| Error::at("index.json.sig", "the signature does not verify"))
}

pub fn verify_and_read(index_bytes: &[u8], signature_text: &str, public_key: &[u8; 32]) -> Result<Index, Error> {
    verify(index_bytes, signature_text, public_key)?;
    crate::read_index(index_bytes)
}
