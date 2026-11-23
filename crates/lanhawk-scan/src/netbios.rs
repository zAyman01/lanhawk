//! NetBIOS node status (NBSTAT, RFC 1002 4.2.17/4.2.18): asks a host for its
//! name table. Reads LAN input: no panics, no `unsafe`.

use lanhawk_core::Mac;

/// `*` padded with NULs, first-level encoded (RFC 1001 14.1).
const WILDCARD_NAME: &[u8; 32] = b"CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const TYPE_NBSTAT: [u8; 2] = [0x00, 0x21];
const CLASS_IN: [u8; 2] = [0x00, 0x01];
const ENTRY_LEN: usize = 18;
const GROUP_FLAG: u16 = 0x8000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NbstatInfo {
    pub name: Option<String>,
    pub group: Option<String>,
    pub mac: Option<Mac>,
}

pub fn build_nbstat_query(txid: u16) -> [u8; 50] {
    let mut q = [0u8; 50];
    q[..2].copy_from_slice(&txid.to_be_bytes());
    q[5] = 1; // QDCOUNT
    q[12] = 0x20;
    q[13..45].copy_from_slice(WILDCARD_NAME);
    // q[45] = 0 terminates the name.
    q[46..48].copy_from_slice(&TYPE_NBSTAT);
    q[48..50].copy_from_slice(&CLASS_IN);
    q
}

pub fn parse_nbstat(resp: &[u8], txid: u16) -> Option<NbstatInfo> {
    if resp.get(..2)? != txid.to_be_bytes() || resp.get(2)? & 0x80 == 0 {
        return None;
    }
    let ancount = u16::from_be_bytes([*resp.get(6)?, *resp.get(7)?]);
    if ancount == 0 {
        return None;
    }
    let mut off = skip_name(resp, 12)?;
    if resp.get(off..off + 2)? != TYPE_NBSTAT {
        return None;
    }
    off += 8; // type, class, ttl
    let rdlen = usize::from(u16::from_be_bytes([*resp.get(off)?, *resp.get(off + 1)?]));
    off += 2;
    let rdata = resp.get(off..off + rdlen)?;
    let count = usize::from(*rdata.first()?);
    let table = rdata.get(1..1 + count * ENTRY_LEN)?;

    let mut info = NbstatInfo::default();
    for entry in table.as_chunks::<ENTRY_LEN>().0 {
        let suffix = entry[15];
        let flags = u16::from_be_bytes([entry[16], entry[17]]);
        if suffix != 0x00 {
            continue;
        }
        let slot = if flags & GROUP_FLAG != 0 {
            &mut info.group
        } else {
            &mut info.name
        };
        if slot.is_none() {
            *slot = decode_name(&entry[..15]);
        }
    }
    info.mac = rdata
        .get(1 + count * ENTRY_LEN..1 + count * ENTRY_LEN + 6)
        .and_then(|b| <[u8; 6]>::try_from(b).ok())
        .map(Mac)
        .filter(Mac::is_unicast);
    Some(info)
}

/// Returns the offset just past an encoded name (labels or a pointer).
fn skip_name(buf: &[u8], mut off: usize) -> Option<usize> {
    for _ in 0..64 {
        let len = *buf.get(off)?;
        if len & 0xC0 == 0xC0 {
            return Some(off + 2);
        }
        off += 1 + usize::from(len);
        if len == 0 {
            return Some(off);
        }
    }
    None
}

fn decode_name(raw: &[u8]) -> Option<String> {
    let s: String = raw
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '?'
            }
        })
        .collect();
    let s = s.trim_end();
    (!s.is_empty()).then(|| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn name_entry(name: &str, suffix: u8, group: bool) -> Vec<u8> {
        let mut n = format!("{name:<15}").into_bytes();
        n.push(suffix);
        n.extend_from_slice(&(if group { 0x8400u16 } else { 0x0400u16 }).to_be_bytes());
        n
    }

    fn response(txid: u16, entries: &[Vec<u8>], unit: [u8; 6]) -> Vec<u8> {
        let mut r = Vec::new();
        r.extend_from_slice(&txid.to_be_bytes());
        r.extend_from_slice(&[0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 0]);
        r.push(0x20);
        r.extend_from_slice(b"CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        r.push(0);
        r.extend_from_slice(&[0x00, 0x21, 0x00, 0x01, 0, 0, 0, 0]);
        let mut rdata = vec![entries.len() as u8];
        for e in entries {
            rdata.extend_from_slice(e);
        }
        rdata.extend_from_slice(&unit);
        rdata.extend_from_slice(&[0; 40]);
        r.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        r.extend_from_slice(&rdata);
        r
    }

    #[test]
    fn nbstat_query_bytes() {
        let q = build_nbstat_query(0x1234);
        assert_eq!(&q[..12], &[0x12, 0x34, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(q[12], 0x20);
        assert_eq!(&q[13..45], b"CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(&q[45..], &[0x00, 0x00, 0x21, 0x00, 0x01]);
    }

    #[test]
    fn nbstat_parses_fixture() {
        let r = response(
            7,
            &[
                name_entry("DESKTOP-ABC", 0x20, false),
                name_entry("DESKTOP-ABC", 0x00, false),
                name_entry("WORKGROUP", 0x00, true),
            ],
            [0, 0x11, 0x22, 0x33, 0x44, 0x55],
        );
        let i = parse_nbstat(&r, 7).unwrap();
        assert_eq!(i.name.as_deref(), Some("DESKTOP-ABC"));
        assert_eq!(i.group.as_deref(), Some("WORKGROUP"));
        assert_eq!(i.mac, Some("00:11:22:33:44:55".parse().unwrap()));
    }

    #[test]
    fn nbstat_wrong_txid_or_truncated() {
        let r = response(7, &[name_entry("PC", 0, false)], [0, 1, 2, 3, 4, 5]);
        assert!(parse_nbstat(&r, 8).is_none());
        assert!(parse_nbstat(&r[..60], 7).is_none());
    }

    #[test]
    fn nbstat_zero_unit_id_is_none() {
        let r = response(7, &[name_entry("PC", 0, false)], [0; 6]);
        let i = parse_nbstat(&r, 7).unwrap();
        assert_eq!(i.name.as_deref(), Some("PC"));
        assert_eq!(i.mac, None);
    }

    proptest! {
        #[test]
        fn nbstat_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2048), txid: u16) {
            let _ = parse_nbstat(&bytes, txid);
        }

        #[test]
        fn nbstat_prefix_never_panics(cut in 0usize..200) {
            let r = response(1, &[name_entry("PC", 0, false)], [0, 1, 2, 3, 4, 5]);
            let _ = parse_nbstat(&r[..cut.min(r.len())], 1);
        }
    }
}
