//! HTTP digest login (RFC 7616), the only one a FRITZ!Box offers for TR-064.
//! It is defined with MD5, which protects nothing here by itself: the
//! encrypted connection does. MD5 is used for nothing else.

use crate::RouterError;
use crate::net::hex;
use hyper::Request;
use hyper::header::{AUTHORIZATION, HeaderValue};
use lanhawk_core::Secret;
use std::hash::{BuildHasher, Hasher};

/// RFC 1321.
fn md5(input: &[u8]) -> [u8; 16] {
    const SHIFT: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    #[rustfmt::skip]
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut data = input.to_vec();
    data.push(0x80);
    data.resize(data.len().next_multiple_of(64), 0);
    // The length needs the last eight bytes of a block.
    if input.len() % 64 >= 56 {
        data.resize(data.len() + 64, 0);
    }
    let at = data.len() - 8;
    data[at..].copy_from_slice(&(input.len() as u64 * 8).to_le_bytes());

    let mut state: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in data.as_chunks::<64>().0 {
        let word = |i: usize| {
            u32::from_le_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ])
        };
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(word(g));
            let next = b.wrapping_add(sum.rotate_left(SHIFT[i / 16][i % 4]));
            (a, d, c, b) = (d, c, b, next);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0; 16];
    for (o, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *o = s.to_le_bytes();
    }
    out
}

fn md5_hex(text: String) -> String {
    hex(md5(text.as_bytes()))
}

/// What the router asks for in `WWW-Authenticate`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Challenge {
    realm: String,
    nonce: String,
    opaque: Option<String>,
}

/// Splits `name=value, name="quoted, value"` pairs.
fn parameters(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.trim_matches([',', ' ', '\t']).to_ascii_lowercase();
        let mut value = String::new();
        let used = if let Some(quoted) = after.strip_prefix('"') {
            let mut escaped = false;
            let mut end = quoted.len();
            for (i, c) in quoted.char_indices() {
                match c {
                    _ if escaped => {
                        value.push(c);
                        escaped = false;
                    }
                    '\\' => escaped = true,
                    '"' => {
                        end = i + 1;
                        break;
                    }
                    _ => value.push(c),
                }
            }
            end + 1
        } else {
            let end = after.find(',').unwrap_or(after.len());
            value.push_str(after[..end].trim());
            end
        };
        rest = &after[used..];
        out.push((name, value));
    }
    out
}

impl Challenge {
    /// `None` unless this is a digest with MD5 and `qop=auth`.
    fn parse(header: &str) -> Option<Challenge> {
        let (scheme, rest) = header.trim_start().split_once(' ')?;
        let all = parameters(rest);
        let get = |name: &str| all.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        let md5 = get("algorithm").is_none_or(|a| a.eq_ignore_ascii_case("md5"));
        let auth = get("qop")?.split(',').any(|q| q.trim() == "auth");
        (scheme.eq_ignore_ascii_case("digest") && md5 && auth).then_some(Challenge {
            realm: get("realm")?,
            nonce: get("nonce")?,
            opaque: get("opaque"),
        })
    }
}

fn quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// A login, answering the router's latest challenge.
#[derive(Debug)]
pub struct Login {
    username: String,
    password: Secret,
    challenge: Option<Challenge>,
    /// Requests signed for this challenge.
    count: u32,
}

impl Login {
    pub fn new(username: String, password: Secret) -> Login {
        Login {
            username,
            password,
            challenge: None,
            count: 0,
        }
    }

    /// Takes over a new challenge; false when it is not one we can answer.
    pub fn challenged(&mut self, header: &str) -> bool {
        self.challenge = Challenge::parse(header);
        self.count = 0;
        self.challenge.is_some()
    }

    /// Signs a request, once the router has sent a challenge.
    pub fn sign(&mut self, req: &mut Request<String>) -> Result<(), RouterError> {
        let nonce = std::hash::RandomState::new().build_hasher().finish();
        self.sign_with(req, &format!("{nonce:016x}"))
    }

    fn sign_with(&mut self, req: &mut Request<String>, cnonce: &str) -> Result<(), RouterError> {
        let Some(c) = &self.challenge else {
            return Ok(());
        };
        self.count += 1;
        let nc = format!("{:08x}", self.count);
        let uri = req.uri().to_string();
        let who = md5_hex(format!("{}:{}:{}", self.username, c.realm, self.password.0));
        let what = md5_hex(format!("{}:{uri}", req.method()));
        let response = md5_hex(format!("{who}:{}:{nc}:{cnonce}:auth:{what}", c.nonce));
        let mut header = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", \
             response=\"{response}\", qop=auth, nc={nc}, cnonce=\"{cnonce}\", algorithm=MD5",
            quoted(&self.username),
            quoted(&c.realm),
            quoted(&c.nonce),
        );
        if let Some(o) = &c.opaque {
            header.push_str(&format!(", opaque=\"{}\"", quoted(o)));
        }
        let mut value = HeaderValue::from_bytes(header.as_bytes())
            .map_err(|e| RouterError::Protocol(e.to_string()))?;
        value.set_sensitive(true);
        req.headers_mut().insert(AUTHORIZATION, value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http;
    use proptest::prelude::*;

    /// The test suite of RFC 1321.
    #[test]
    fn md5_vectors() {
        for (text, want) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("a", "0cc175b9c0f1b6a831c399e269772661"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            (
                "abcdefghijklmnopqrstuvwxyz",
                "c3fcd3d76192e4007dfb496cca67e13b",
            ),
            (
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                "d174ab98d277d9f5a5611c2c9f419d9f",
            ),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ] {
            assert_eq!(md5_hex(text.into()), want, "{text}");
        }
    }

    /// The length no longer fits into the last block from 56 bytes on.
    #[test]
    fn md5_around_the_end_of_a_block() {
        for (n, want) in [
            (55, "ef1772b6dff9a122358552954ad0df65"),
            (56, "3b0c8ac703f828b04c6c197006d17218"),
            (64, "014842d480b571495a4a0363793f7367"),
        ] {
            assert_eq!(md5_hex("a".repeat(n)), want, "{n}");
        }
    }

    const CHALLENGE: &str = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
        nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";

    /// The example of RFC 2617 3.5.
    #[test]
    fn signs_like_the_standard() {
        let mut login = Login::new("Mufasa".into(), Secret("Circle Of Life".into()));
        let mut req = http::get("/dir/index.html").unwrap();
        login.sign(&mut req).unwrap();
        assert!(req.headers().get(AUTHORIZATION).is_none());
        assert!(login.challenged(CHALLENGE));
        login.sign_with(&mut req, "0a4f113b").unwrap();
        let sent = req.headers()[AUTHORIZATION].to_str().unwrap().to_owned();
        for part in [
            "response=\"6629fae49393a05397450978507c4ef1\"",
            "nc=00000001",
            "opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"",
        ] {
            assert!(sent.contains(part), "{sent}");
        }
        login.sign_with(&mut req, "0a4f113b").unwrap();
        let sent = req.headers()[AUTHORIZATION].to_str().unwrap();
        assert!(sent.contains("nc=00000002"), "{sent}");
    }

    #[test]
    fn a_new_challenge_starts_the_count_again() {
        let mut login = Login::new("a".into(), Secret("b".into()));
        for _ in 0..2 {
            assert!(login.challenged(CHALLENGE));
            let mut req = http::get("/").unwrap();
            login.sign(&mut req).unwrap();
            let sent = req.headers()[AUTHORIZATION].to_str().unwrap();
            assert!(sent.contains("nc=00000001"), "{sent}");
        }
    }

    #[test]
    fn password_never_appears() {
        let mut login = Login::new("me\"x".into(), Secret("hunter2".into()));
        login.challenged(CHALLENGE);
        let mut req = http::get("/").unwrap();
        login.sign(&mut req).unwrap();
        let sent = req.headers()[AUTHORIZATION].to_str().unwrap();
        assert!(sent.contains("username=\"me\\\"x\"") && !sent.contains("hunter2"));
        assert!(!format!("{login:?} {req:?}").contains("hunter2"));
    }

    #[test]
    fn only_digests_we_can_answer() {
        for bad in [
            "Basic realm=\"x\"",
            "Digest realm=\"x\", nonce=\"y\"",
            "Digest realm=\"x\", nonce=\"y\", qop=\"auth-int\"",
            "Digest realm=\"x\", nonce=\"y\", qop=\"auth\", algorithm=SHA-256",
            "Digest realm=\"x\", qop=\"auth\"",
            "",
        ] {
            let mut login = Login::new("a".into(), Secret("b".into()));
            assert!(!login.challenged(bad), "{bad}");
        }
    }

    #[test]
    fn auth_may_stand_anywhere_in_the_choice() {
        for qop in ["auth", "auth,auth-int", "auth-int, auth"] {
            let header = format!("Digest realm=\"x\", nonce=\"y\", qop=\"{qop}\"");
            assert!(Challenge::parse(&header).is_some(), "{qop}");
        }
    }

    #[test]
    fn quoted_values_may_hold_commas_and_quotes() {
        let c = Challenge::parse("digest nonce=\"a,b\\\"c=\",realm=r,qop=auth").unwrap();
        assert_eq!((c.nonce.as_str(), c.realm.as_str()), ("a,b\"c=", "r"));
    }

    proptest! {
        #[test]
        fn challenges_never_panic(s in "[a-z=\", \\\\é]{0,80}") {
            let _ = Challenge::parse(&s);
        }

        #[test]
        fn md5_takes_any_length(b in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = md5(&b);
        }
    }
}
