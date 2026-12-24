//! Checks the detached signatures `gpg` makes with an Ed25519 key, against a public key file. Only
//! what those two files hold is read: version 4 packets, SHA-256 or SHA-512, one key.

use graviola_quic::hashing::{Hash, HashContext, Sha256, Sha512};
use graviola_quic::signing::eddsa::Ed25519VerifyingKey;

const PUBLIC_KEY: u8 = 6;
const SIGNATURE: u8 = 2;
/// EdDSA in OpenPGP, and the signature of a file.
const EDDSA: u8 = 22;
const BINARY: u8 = 0;

/// Whether `signature` is one of `data` by the key in `keyring`.
pub(crate) fn verify(keyring: &[u8], signature: &[u8], data: &[u8]) -> Result<(), String> {
    let key = public_key(keyring).ok_or("the signing key can't be read")?;
    let good = check(&key, signature, data).unwrap_or(false);
    good.then_some(())
        .ok_or_else(|| "the parts list is not signed by TessOS".into())
}

fn check(key: &[u8; 32], signature: &[u8], data: &[u8]) -> Option<bool> {
    let body = packet(signature, SIGNATURE)?;
    let [4, BINARY, EDDSA, hash, high, low, ..] = *body else {
        return None;
    };
    let hashed = 6 + usize::from(u16::from_be_bytes([high, low]));
    let signed = body.get(..hashed)?;
    let rest = body.get(hashed..)?;
    let unhashed = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
    // Two bytes of the digest come before the two numbers.
    let (r, rest) = integer(rest.get(2 + unhashed + 2..)?)?;
    let (s, _) = integer(rest)?;
    let trailer = [&[4, 0xff], &u32::try_from(hashed).ok()?.to_be_bytes()[..]].concat();
    let digest = match hash {
        8 => digest::<Sha256>(&[data, signed, &trailer]),
        10 => digest::<Sha512>(&[data, signed, &trailer]),
        _ => return None,
    };
    let key = Ed25519VerifyingKey::from_bytes(key).ok()?;
    Some(key.verify(&[r, s].concat(), &digest).is_ok())
}

fn digest<H: Hash>(parts: &[&[u8]]) -> Vec<u8> {
    let mut context = H::new();
    for part in parts {
        context.update(part);
    }
    context.finish().as_ref().to_vec()
}

/// The first key of a public key file.
fn public_key(keyring: &[u8]) -> Option<[u8; 32]> {
    let body = packet(keyring, PUBLIC_KEY)?;
    // The version, four bytes of time, the algorithm, and the curve behind its length.
    if *body.first()? != 4 || *body.get(5)? != EDDSA {
        return None;
    }
    let curve = usize::from(*body.get(6)?);
    let point = body.get(7 + curve..)?;
    // A point starts with 0x40, so it always has 263 bits.
    match point {
        [1, 7, 0x40, key @ ..] => key.get(..32)?.try_into().ok(),
        _ => None,
    }
}

/// The body of the first packet, which has to be of `kind`.
fn packet(data: &[u8], kind: u8) -> Option<&[u8]> {
    let [head, a, rest @ ..] = data else {
        return None;
    };
    let old = head & 0xc0 == 0x80;
    let (found, length, body) = match (old, head & 3) {
        (true, 0) => ((head >> 2) & 15, usize::from(*a), rest),
        (true, 1) => {
            let length = u16::from_be_bytes([*a, *rest.first()?]);
            ((head >> 2) & 15, usize::from(length), rest.get(1..)?)
        }
        (false, _) if head & 0xc0 == 0xc0 && *a < 192 => (head & 63, usize::from(*a), rest),
        _ => return None,
    };
    (found == kind).then(|| body.get(..length)).flatten()
}

/// A number of up to 256 bits, filled up to 32 bytes, and what follows it.
fn integer(data: &[u8]) -> Option<([u8; 32], &[u8])> {
    let bits = usize::from(u16::from_be_bytes([*data.first()?, *data.get(1)?]));
    let length = bits.div_ceil(8);
    let bytes = data.get(2..2 + length)?;
    let mut out = [0; 32];
    out.get_mut(32usize.checked_sub(length)?..)?
        .copy_from_slice(bytes);
    Some((out, &data[2 + length..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with `gpg --quick-generate-key test ed25519` and `gpg --detach-sign`.
    const KEY: &[u8] = include_bytes!("../testdata/key.gpg");
    const SIGNED: &[u8] = include_bytes!("../testdata/hello.sig");
    const HELLO: &[u8] = b"hello\n";

    #[test]
    fn takes_only_what_the_key_signed() {
        assert_eq!(verify(KEY, SIGNED, HELLO), Ok(()));
        assert!(verify(KEY, SIGNED, b"hello").is_err());
        assert!(verify(crate::releases::STABLE_KEY, SIGNED, HELLO).is_err());
        assert!(verify(b"", SIGNED, HELLO).is_err());
    }

    #[test]
    fn a_damaged_signature_is_refused_without_a_panic() {
        for end in 0..SIGNED.len() {
            assert!(verify(KEY, &SIGNED[..end], HELLO).is_err());
        }
        for at in 0..SIGNED.len() {
            let mut bytes = SIGNED.to_vec();
            bytes[at] ^= 0x41;
            let _ = verify(KEY, &bytes, HELLO);
            let _ = public_key(&bytes);
        }
    }

    #[test]
    fn reads_the_key_that_signs_releases() {
        assert!(public_key(crate::releases::STABLE_KEY).is_some());
    }
}
