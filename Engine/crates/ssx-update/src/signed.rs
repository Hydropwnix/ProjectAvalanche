use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use blake2::{Blake2b512, Digest as _};
use ed25519_dalek::{Signature, VerifyingKey};

use crate::json::Refused;

pub const MAX_BLOCK: usize = 4 * 1024;

const COMMENT: &[u8] = b"untrusted comment: ";
const TRUSTED: &[u8] = b"trusted comment: ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    id: [u8; 8],
    key: VerifyingKey,
}

impl PublicKey {
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: [u8; 42] = STANDARD.decode(text).ok()?.try_into().ok()?;
        let (tag, rest) = bytes.split_at(2);
        let (id, key) = rest.split_at(8);
        if tag != b"Ed" {
            return None;
        }
        let key = VerifyingKey::from_bytes(key.try_into().ok()?).ok()?;
        (!key.is_weak()).then(|| Self { id: id.try_into().unwrap_or_default(), key })
    }
}

pub fn open<'a>(file: &'a [u8], keys: &[PublicKey], limit: usize) -> Result<&'a [u8], Refused> {
    let refused = |why: &str| Err(Refused::new("the signature", why));
    let mut lines = [&file[..0]; 4];
    let mut rest = file;
    for line in &mut lines {
        let left = MAX_BLOCK - (file.len() - rest.len());
        let Some(end) = rest.iter().take(left).position(|&b| b == b'\n') else {
            return refused("not the four lines of a minisign signature");
        };
        (*line, rest) = (&rest[..end], &rest[end + 1..]);
        if line.contains(&b'\r') || std::str::from_utf8(line).is_err() {
            return refused("a carriage return, or no UTF-8, in its lines");
        }
    }
    if rest.len() > limit {
        return refused(&format!("the document is larger than {limit} bytes"));
    }
    let [comment, signature, trusted, global] = lines;
    let Some(trusted) = trusted.strip_prefix(TRUSTED).filter(|_| comment.starts_with(COMMENT)) else {
        return refused("not the four lines of a minisign signature");
    };
    let signature: Option<[u8; 74]> = STANDARD.decode(signature).ok().and_then(|b| b.try_into().ok());
    let global: Option<[u8; 64]> = STANDARD.decode(global).ok().and_then(|b| b.try_into().ok());
    let (Some(signature), Some(global)) = (signature, global) else {
        return refused("no base64 of a signature's length");
    };
    let (tag, signed) = signature.split_at(2);
    let (id, signed) = signed.split_at(8);
    if tag != b"ED" {
        return refused("not of the kind ED (Ed25519 over BLAKE2b-512)");
    }
    let mut allowed = keys.iter().filter(|key| key.id == id).peekable();
    if allowed.peek().is_none() {
        return refused("by a key that may not sign this");
    }
    let mut over = signed.to_vec();
    over.extend_from_slice(trusted);
    let hash = Blake2b512::digest(rest);
    let fits = |key: &PublicKey, message: &[u8], signature: &[u8]| {
        Signature::from_slice(signature).is_ok_and(|s| key.key.verify_strict(message, &s).is_ok())
    };
    if !allowed.any(|key| fits(key, &hash, signed) && fits(key, &over, &global)) {
        return refused("does not fit the document");
    }
    Ok(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Key, sign_as};

    #[test]
    fn a_signature_of_minisign_itself_verifies() {
        let key = PublicKey::parse("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3").unwrap();
        let file = "untrusted comment: signature from minisign secret key\n\
            RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n\
            trusted comment: timestamp:1556193335\tfile:test\n\
            y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==\ntest";
        assert_eq!(open(file.as_bytes(), &[key], 4), Ok(&b"test"[..]));
    }

    #[test]
    fn every_changed_byte_is_refused() {
        let (key, other) = (Key::new(), Key::new());
        let file = key.sign(b"{\"a\":1}");
        let keys = [other.public(), key.public()];
        assert_eq!(open(&file, &keys, 7), Ok(&b"{\"a\":1}"[..]));
        let signed_from = file.iter().position(|&b| b == b'\n').unwrap();
        for at in signed_from..file.len() {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert!(open(&bad, &keys, 100).is_err(), "byte {at}");
        }
        for end in 0..file.len() {
            assert!(open(&file[..end], &keys, 100).is_err(), "cut at {end}");
        }
        let mut named = file.clone();
        named[COMMENT.len()] ^= 1;
        assert!(open(&named, &keys, 100).is_ok());
    }

    #[test]
    fn only_an_allowed_key_of_the_right_kind_signs() {
        let (key, other) = (Key::new(), Key::new());
        let says = |file: &[u8], keys: &[PublicKey]| open(file, keys, 100).unwrap_err().why;
        assert!(says(&key.sign(b"{}"), &[other.public()]).contains("may not sign"));
        assert!(says(&key.sign(b"{}"), &[]).contains("may not sign"));
        let mut posing = other.public();
        posing.id = key.public().id;
        assert!(says(&key.sign(b"{}"), &[posing.clone()]).contains("does not fit"));
        assert!(open(&key.sign(b"{}"), &[posing, key.public()], 100).is_ok(), "two keys of one number");
        assert!(says(&sign_as(&key, b"Ed", b"{}"), &[key.public()]).contains("kind ED"));
    }

    #[test]
    fn the_block_has_one_form() {
        let key = Key::new();
        let keys = [key.public()];
        let text = String::from_utf8(key.sign(b"{}")).unwrap();
        for bad in [
            text.replace('\n', "\r\n"),
            text.replacen('\n', "\r\n", 1),
            text.replacen("trusted comment: ", "trusted comment:", 2),
            text.replacen("untrusted", "unTrusted", 1),
            format!("\n{text}"),
            text.replacen('\n', " \n", 2),
            text.replacen("=\n", "\n", 1),
            format!("untrusted comment: {}{}", "x".repeat(MAX_BLOCK), &text[text.find('\n').unwrap()..]),
            "x".repeat(10 * MAX_BLOCK),
            String::new(),
        ] {
            assert!(open(bad.as_bytes(), &keys, 100).is_err(), "{bad:.60}");
        }
        assert!(open(text.as_bytes(), &keys, 1).unwrap_err().why.contains("larger than 1 bytes"));
    }

    #[test]
    fn other_texts_are_no_keys() {
        let good = Key::new().public_text();
        assert!(PublicKey::parse(&good).is_some());
        let bytes = STANDARD.decode(&good).unwrap();
        let with = |change: fn(&mut Vec<u8>)| {
            let mut bytes = bytes.clone();
            change(&mut bytes);
            STANDARD.encode(bytes)
        };
        for bad in [
            String::new(),
            good[1..].to_owned(),
            format!("{good} "),
            good.trim_end_matches('=').to_owned() + "A",
            with(|b| b[1] = b'D'),
            with(|b| b.truncate(41)),
            with(|b| b.push(0)),
            with(|b| b[10..].fill(0)),
            with(|b| {
                b[10..].fill(0);
                b[10] = 1;
            }),
        ] {
            assert_eq!(PublicKey::parse(&bad), None, "{bad}");
        }
    }
}
