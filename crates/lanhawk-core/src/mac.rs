use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// An EUI-48 hardware address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mac(pub [u8; 6]);

#[derive(Debug, thiserror::Error)]
#[error("invalid MAC address: {0:?}")]
pub struct ParseMacError(String);

impl Mac {
    /// Locally administered bit: randomized/private addresses.
    pub fn is_private(&self) -> bool {
        self.0[0] & 0x02 != 0
    }

    pub fn is_unicast(&self) -> bool {
        self.0[0] & 0x01 == 0 && self.0 != [0; 6]
    }

    pub fn oui(&self) -> [u8; 3] {
        [self.0[0], self.0[1], self.0[2]]
    }
}

impl FromStr for Mac {
    type Err = ParseMacError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseMacError(s.to_owned());
        let sep = if s.contains(':') { ':' } else { '-' };
        let mut out = [0u8; 6];
        let mut parts = s.split(sep);
        for byte in &mut out {
            let p = parts.next().ok_or_else(err)?;
            if p.len() != 2 {
                return Err(err());
            }
            *byte = u8::from_str_radix(p, 16).map_err(|_| err())?;
        }
        if parts.next().is_some() {
            return Err(err());
        }
        Ok(Mac(out))
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = self.0;
        write!(
            f,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            b[0], b[1], b[2], b[3], b[4], b[5]
        )
    }
}

impl Serialize for Mac {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Mac {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colon_and_dash_forms() {
        let a: Mac = "AA-BB-CC-00-11-22".parse().unwrap();
        assert_eq!(a.to_string(), "aa:bb:cc:00:11:22");
        assert_eq!(a, "aa:bb:cc:00:11:22".parse().unwrap());
    }

    #[test]
    fn rejects_bad_input() {
        for s in [
            "",
            "aa:bb",
            "zz:bb:cc:00:11:22",
            "aa:bb:cc:00:11:22:33",
            "aa:bb:cc-00:11:22",
        ] {
            assert!(s.parse::<Mac>().is_err(), "{s}");
        }
    }

    #[test]
    fn private_bit() {
        assert!("da:00:00:00:00:01".parse::<Mac>().unwrap().is_private());
        assert!(!"d8:00:00:00:00:01".parse::<Mac>().unwrap().is_private());
    }

    #[test]
    fn serde_roundtrip_is_string() {
        let m: Mac = "aa:bb:cc:00:11:22".parse().unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), "\"aa:bb:cc:00:11:22\"");
        assert_eq!(
            serde_json::from_str::<Mac>("\"aa:bb:cc:00:11:22\"").unwrap(),
            m
        );
    }
}
