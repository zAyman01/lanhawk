//! SNMPv3 user-based security: HMAC authentication and AES-128 privacy
//! (RFC 3414, 3826, 7860).

use aes::Aes128;
use aes::cipher::{BlockCipherEncrypt, KeyInit};
use hmac::{Hmac, Mac as _};
use lanhawk_core::SnmpAuth;
use sha1::Sha1;
use sha2::{Digest, Sha256};

/// Bytes hashed to stretch a password into a key (RFC 3414 A.2).
const STRETCH: usize = 1_048_576;

/// Password to key, localized to one SNMP engine.
pub fn localized_key(auth: SnmpAuth, password: &[u8], engine: &[u8]) -> Vec<u8> {
    match auth {
        SnmpAuth::Sha1 => localize::<Sha1>(password, engine),
        SnmpAuth::Sha256 => localize::<Sha256>(password, engine),
    }
}

fn localize<D: Digest>(password: &[u8], engine: &[u8]) -> Vec<u8> {
    let mut h = D::new();
    if !password.is_empty() {
        let mut block = [0u8; 64];
        let mut at = 0;
        for _ in 0..STRETCH / 64 {
            for b in &mut block {
                *b = password[at];
                at = (at + 1) % password.len();
            }
            h.update(block);
        }
    }
    let ku = h.finalize();
    let mut h = D::new();
    h.update(&ku);
    h.update(engine);
    h.update(&ku);
    h.finalize().to_vec()
}

/// Length of the truncated MAC on the wire.
pub fn mac_len(auth: SnmpAuth) -> usize {
    match auth {
        SnmpAuth::Sha1 => 12,
        SnmpAuth::Sha256 => 24,
    }
}

pub fn sign(auth: SnmpAuth, key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut tag = match auth {
        SnmpAuth::Sha1 => {
            let mut m = <Hmac<Sha1> as KeyInit>::new_from_slice(key).expect("any key length");
            m.update(msg);
            m.finalize().into_bytes().to_vec()
        }
        SnmpAuth::Sha256 => {
            let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("any key length");
            m.update(msg);
            m.finalize().into_bytes().to_vec()
        }
    };
    tag.truncate(mac_len(auth));
    tag
}

/// Constant-time check of a truncated MAC.
pub fn verify(auth: SnmpAuth, key: &[u8], msg: &[u8], tag: &[u8]) -> bool {
    let want = sign(auth, key, msg);
    want.len() == tag.len() && want.iter().zip(tag).fold(0, |a, (x, y)| a | (x ^ y)) == 0
}

/// AES-128 in CFB-128 mode; the first 16 key bytes are used.
pub fn cfb(key: &[u8], iv: [u8; 16], data: &[u8], encrypt: bool) -> Vec<u8> {
    let cipher = Aes128::new_from_slice(&key[..16]).expect("16-byte key");
    let mut feedback = iv;
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut pad = feedback.into();
        cipher.encrypt_block(&mut pad);
        let start = out.len();
        out.extend(chunk.iter().zip(pad.iter()).map(|(d, p)| d ^ p));
        let cipher_text = if encrypt { &out[start..] } else { chunk };
        feedback[..cipher_text.len()].copy_from_slice(cipher_text);
    }
    out
}

/// IV of one message (RFC 3826 3.1.2.1).
pub fn iv(boots: u32, time: u32, salt: [u8; 8]) -> [u8; 16] {
    let mut v = [0; 16];
    v[..4].copy_from_slice(&boots.to_be_bytes());
    v[4..8].copy_from_slice(&time.to_be_bytes());
    v[8..].copy_from_slice(&salt);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// RFC 3414 A.3.2.
    #[test]
    fn sha1_key_localization_vector() {
        assert_eq!(
            localized_key(
                SnmpAuth::Sha1,
                b"maplesyrup",
                &hex("000000000000000000000002")
            ),
            hex("6695febc9288e36282235fc7151f128497b38f3f")
        );
    }

    /// NIST SP 800-38A F.3.13 (CFB128-AES128).
    #[test]
    fn cfb128_vector() {
        let key = hex("2b7e151628aed2a6abf7158809cf4f3c");
        let iv: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
        let plain = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let cipher = hex("3b3fd92eb72dad20333449f8e83cfb4ac8a64537a0b3a93fcde3cdad9f1ce58b");
        assert_eq!(cfb(&key, iv, &plain, true), cipher);
        assert_eq!(cfb(&key, iv, &cipher, false), plain);
        // A partial last block roundtrips too.
        let short = cfb(&key, iv, &plain[..21], true);
        assert_eq!(cfb(&key, iv, &short, false), &plain[..21]);
    }

    #[test]
    fn verify_rejects_changes() {
        for auth in [SnmpAuth::Sha1, SnmpAuth::Sha256] {
            let mut tag = sign(auth, b"key", b"msg");
            assert_eq!(tag.len(), mac_len(auth));
            assert!(verify(auth, b"key", b"msg", &tag));
            assert!(!verify(auth, b"key", b"msh", &tag));
            tag[0] ^= 1;
            assert!(!verify(auth, b"key", b"msg", &tag));
            assert!(!verify(auth, b"key", b"msg", &[]));
        }
    }
}
