//! The BER subset that SNMP (RFC 1157, 1905) and certificates use. Decoding
//! reads router input: no panics, no recursion.

pub const INTEGER: u8 = 0x02;
pub const OCTETS: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const SEQUENCE: u8 = 0x30;

pub type Oid = Vec<u32>;

const MAX_OID: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Integer(i64),
    Octets(Vec<u8>),
    Oid(Oid),
    /// Counter32, Gauge32, TimeTicks and Counter64.
    Unsigned(u64),
    /// Null, noSuchObject, noSuchInstance or endOfMibView.
    Missing,
    Other,
}

pub fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match body.len() {
        n @ 0..=127 => out.push(n as u8),
        n @ 128..=255 => out.extend([0x81, n as u8]),
        n => {
            // SNMP messages here stay far below 64 KiB.
            let n = u16::try_from(n).expect("SNMP message under 64 KiB");
            out.push(0x82);
            out.extend(n.to_be_bytes());
        }
    }
    out.extend_from_slice(body);
    out
}

pub fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

pub fn int(n: i64) -> Vec<u8> {
    let b = n.to_be_bytes();
    // Drop leading bytes that only repeat the sign bit.
    let mut i = 0;
    while i < 7 && ((b[i] == 0 && b[i + 1] < 0x80) || (b[i] == 0xff && b[i + 1] >= 0x80)) {
        i += 1;
    }
    tlv(INTEGER, &b[i..])
}

pub fn oid(arcs: &[u32]) -> Vec<u8> {
    let mut body = Vec::new();
    let first = arcs[0] * 40 + arcs[1];
    for &a in std::iter::once(&first).chain(&arcs[2..]) {
        let mut shift = 28;
        while shift > 0 && a >> shift == 0 {
            shift -= 7;
        }
        while shift > 0 {
            body.push((a >> shift) as u8 & 0x7f | 0x80);
            shift -= 7;
        }
        body.push(a as u8 & 0x7f);
    }
    tlv(OID, &body)
}

/// Reads consecutive elements from a slice.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let (&tag, rest) = self.0.split_first()?;
        let (&len, rest) = rest.split_first()?;
        let (len, rest) = if len < 0x80 {
            (usize::from(len), rest)
        } else {
            let n = usize::from(len & 0x7f);
            // No indefinite lengths; three bytes is more than a datagram.
            if n == 0 || n > 3 || rest.len() < n {
                return None;
            }
            let v = rest[..n]
                .iter()
                .fold(0usize, |a, b| a << 8 | usize::from(*b));
            (v, &rest[n..])
        };
        if rest.len() < len {
            return None;
        }
        let (body, rest) = rest.split_at(len);
        self.0 = rest;
        Some((tag, body))
    }

    pub fn expect(&mut self, want: u8) -> Option<&'a [u8]> {
        self.next().filter(|(t, _)| *t == want).map(|(_, b)| b)
    }

    pub fn int(&mut self) -> Option<i64> {
        parse_int(self.expect(INTEGER)?)
    }

    pub fn seq(&mut self) -> Option<Reader<'a>> {
        self.expect(SEQUENCE).map(Reader)
    }

    pub fn value(&mut self) -> Option<Value> {
        let (tag, b) = self.next()?;
        Some(match tag {
            INTEGER => Value::Integer(parse_int(b)?),
            OCTETS => Value::Octets(b.to_vec()),
            OID => Value::Oid(parse_oid(b)?),
            0x41..=0x43 | 0x46 => Value::Unsigned(parse_unsigned(b)?),
            NULL | 0x80..=0x82 => Value::Missing,
            _ => Value::Other,
        })
    }
}

fn parse_int(b: &[u8]) -> Option<i64> {
    if b.is_empty() || b.len() > 8 {
        return None;
    }
    let start = if b[0] & 0x80 != 0 { -1i64 } else { 0 };
    Some(b.iter().fold(start, |a, x| a << 8 | i64::from(*x)))
}

fn parse_unsigned(b: &[u8]) -> Option<u64> {
    // A leading zero keeps large values positive.
    let b = if b.len() == 9 && b[0] == 0 {
        &b[1..]
    } else {
        b
    };
    if b.is_empty() || b.len() > 8 {
        return None;
    }
    Some(b.iter().fold(0u64, |a, x| a << 8 | u64::from(*x)))
}

pub fn parse_oid(b: &[u8]) -> Option<Oid> {
    let mut out = Oid::new();
    let mut arc: u32 = 0;
    for (i, x) in b.iter().enumerate() {
        if arc >> 25 != 0 {
            return None;
        }
        arc = arc << 7 | u32::from(x & 0x7f);
        if x & 0x80 == 0 {
            if out.is_empty() {
                let top = (arc / 40).min(2);
                out.extend([top, arc - top * 40]);
            } else {
                out.push(arc);
            }
            arc = 0;
        } else if i + 1 == b.len() {
            return None;
        }
        if out.len() > MAX_OID {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn known_encodings() {
        assert_eq!(int(0), [2, 1, 0]);
        assert_eq!(int(127), [2, 1, 127]);
        assert_eq!(int(128), [2, 2, 0, 128]);
        assert_eq!(int(-1), [2, 1, 255]);
        assert_eq!(
            oid(&[1, 3, 6, 1, 2, 1, 1, 1, 0]),
            [6, 8, 0x2b, 6, 1, 2, 1, 1, 1, 0]
        );
        // 1.3.6.1.4.1.311: 311 takes two bytes.
        assert_eq!(
            oid(&[1, 3, 6, 1, 4, 1, 311]),
            [6, 7, 0x2b, 6, 1, 4, 1, 0x82, 0x37]
        );
        assert_eq!(tlv(OCTETS, &[0; 200])[..3], [4, 0x81, 200]);
        assert_eq!(tlv(OCTETS, &[0; 300])[..4], [4, 0x82, 1, 44]);
    }

    #[test]
    fn counter64_with_leading_zero() {
        let mut b = vec![0x46, 9, 0];
        b.extend([0xff; 8]);
        assert_eq!(Reader(&b).value(), Some(Value::Unsigned(u64::MAX)));
    }

    #[test]
    fn bad_lengths_rejected() {
        assert_eq!(Reader(&[4, 5, 1]).next(), None);
        assert_eq!(Reader(&[4, 0x80, 0, 0]).next(), None);
        assert_eq!(Reader(&[4, 0x84, 0, 0, 0, 0]).next(), None);
        assert_eq!(parse_oid(&[0x2b, 0x82]), None);
        assert_eq!(parse_oid(&[0x2b, 0xff, 0xff, 0xff, 0xff, 0x7f]), None);
    }

    proptest! {
        #[test]
        fn int_roundtrip(n in any::<i64>()) {
            prop_assert_eq!(Reader(&int(n)).int(), Some(n));
        }

        #[test]
        fn oid_roundtrip(tail in proptest::collection::vec(any::<u32>(), 0..20)) {
            let mut o = vec![1, 3];
            o.extend(tail);
            let enc = oid(&o);
            prop_assert_eq!(Reader(&enc).value(), Some(Value::Oid(o)));
        }

        #[test]
        fn decode_never_panics(b in proptest::collection::vec(any::<u8>(), 0..200)) {
            let mut r = Reader(&b);
            while r.value().is_some() {}
        }
    }
}
