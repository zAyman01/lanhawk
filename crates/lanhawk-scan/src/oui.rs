//! MAC vendor lookup from the bundled IEEE MA-L registry (data/README.md).

use lanhawk_core::Mac;

include!(concat!(env!("OUT_DIR"), "/oui_table.rs"));

/// Vendor that owns the MAC's prefix. Private (randomized) MACs have none.
pub fn vendor(mac: &Mac) -> Option<&'static str> {
    if mac.is_private() {
        return None;
    }
    let key = mac.oui();
    OUI.binary_search_by(|(p, _)| p.cmp(&key))
        .ok()
        .map(|i| OUI[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_known_prefix() {
        let m: Mac = "00:00:0c:12:34:56".parse().unwrap();
        assert!(vendor(&m).unwrap().contains("Cisco"));
    }

    #[test]
    fn vendor_none_for_private() {
        let m: Mac = "02:00:0c:12:34:56".parse().unwrap();
        assert_eq!(vendor(&m), None);
    }

    #[test]
    fn vendor_none_for_unassigned() {
        let m: Mac = "fc:ff:fe:00:00:01".parse().unwrap();
        assert_eq!(vendor(&m), None);
    }
}
