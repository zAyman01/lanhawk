//! Native WiFi (WLAN) API calls.

use crate::{
    WifiLink, WifiNetwork, WifiSnapshot, WifiStatus, channel_of, congestion, quality_to_dbm,
    ssid_text, status_for_error,
};
use std::collections::HashSet;
use std::ffi::c_void;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_BSS_ENTRY, WLAN_BSS_LIST, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO,
    WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetNetworkBssList, WlanOpenHandle, WlanQueryInterface, WlanScan, dot11_BSS_type_any,
    wlan_interface_state_connected, wlan_intf_opcode_current_connection,
};
use windows::core::GUID;

const CLIENT_VERSION: u32 = 2;
const ERROR_SUCCESS: u32 = 0;
/// No WLAN interface: reported as "no Wi-Fi adapter".
const ERROR_SERVICE_NOT_ACTIVE: u32 = 1062;
/// Capability bit: the network requires encryption.
const CAP_PRIVACY: u16 = 0x10;

struct Client(HANDLE);

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful WlanOpenHandle and is
        // closed once, here.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

/// Memory the WLAN API allocated for us.
struct WlanMem<T>(*mut T);

impl<T> Drop for WlanMem<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer was returned by a WLAN call and is freed once.
            unsafe { WlanFreeMemory(self.0 as *const c_void) };
        }
    }
}

fn check(code: u32) -> Result<(), u32> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(code)
    }
}

fn mac(b: &[u8; 6]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Human name for a DOT11_PHY_TYPE value.
fn phy_name(t: i32) -> &'static str {
    match t {
        4 => "802.11a",
        5 => "802.11b",
        6 => "802.11g",
        7 => "Wi-Fi 4 (802.11n)",
        8 => "Wi-Fi 5 (802.11ac)",
        9 => "802.11ad",
        10 => "Wi-Fi 6 (802.11ax)",
        11 => "Wi-Fi 7 (802.11be)",
        _ => "Unknown",
    }
}

/// The current link, nearby networks and channel load. With `scan`, also
/// asks the adapter for a fresh scan, whose results show on a later call.
pub fn snapshot(scan: bool) -> WifiStatus {
    match read(scan) {
        Ok(s) => WifiStatus::Ready(s),
        Err(code) => status_for_error(code),
    }
}

fn read(scan: bool) -> Result<WifiSnapshot, u32> {
    let mut version = 0u32;
    let mut handle = HANDLE::default();
    // SAFETY: both out-pointers point to live locals.
    check(unsafe { WlanOpenHandle(CLIENT_VERSION, None, &mut version, &mut handle) })?;
    let client = Client(handle);

    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    // SAFETY: the client handle is open; `list` receives WLAN-owned memory.
    check(unsafe { WlanEnumInterfaces(client.0, None, &mut list) })?;
    let list = WlanMem(list);
    // SAFETY: on success the API returns a valid list whose entries number
    // `dwNumberOfItems`, laid out contiguously from `InterfaceInfo`.
    let ifaces: &[WLAN_INTERFACE_INFO] = unsafe {
        let l = &*list.0;
        std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize)
    };
    let Some(iface) = ifaces
        .iter()
        .find(|i| i.isState == wlan_interface_state_connected)
        .or_else(|| ifaces.first())
    else {
        return Err(ERROR_SERVICE_NOT_ACTIVE);
    };
    let guid = iface.InterfaceGuid;

    if scan {
        // SAFETY: open handle, valid GUID. The scan completes asynchronously;
        // failure only means older results, so it is ignored.
        let _ = unsafe { WlanScan(client.0, &guid, None, None, None) };
    }

    let nearby_entries = bss_list(&client, &guid)?;
    let mut seen = HashSet::new();
    let mut nearby = Vec::new();
    for e in &nearby_entries.entries() {
        let bssid = mac(&e.dot11Bssid);
        let Some((band, channel)) = channel_of(e.ulChCenterFrequency) else {
            continue;
        };
        if !seen.insert(bssid.clone()) {
            continue;
        }
        nearby.push(WifiNetwork {
            ssid: ssid_text(e.dot11Ssid.uSSIDLength, &e.dot11Ssid.ucSSID),
            bssid,
            band,
            channel,
            rssi_dbm: e.lRssi,
            secured: e.usCapabilityInformation & CAP_PRIVACY != 0,
        });
    }
    nearby.sort_by_key(|n| std::cmp::Reverse(n.rssi_dbm));

    let link = if iface.isState == wlan_interface_state_connected {
        current_link(&client, &guid, &nearby)?
    } else {
        None
    };
    let congestion = congestion(&nearby);
    Ok(WifiSnapshot {
        link,
        nearby,
        congestion,
    })
}

struct BssList(WlanMem<WLAN_BSS_LIST>);

impl BssList {
    fn entries(&self) -> Vec<WLAN_BSS_ENTRY> {
        // SAFETY: the pointer is a valid list from WlanGetNetworkBssList
        // with `dwNumberOfItems` contiguous entries.
        unsafe {
            let l = &*(self.0).0;
            std::slice::from_raw_parts(l.wlanBssEntries.as_ptr(), l.dwNumberOfItems as usize)
                .to_vec()
        }
    }
}

fn bss_list(client: &Client, guid: &GUID) -> Result<BssList, u32> {
    let mut list: *mut WLAN_BSS_LIST = std::ptr::null_mut();
    // SAFETY: open handle, valid GUID, `list` receives WLAN-owned memory.
    check(unsafe {
        WlanGetNetworkBssList(
            client.0,
            guid,
            None,
            dot11_BSS_type_any,
            false,
            None,
            &mut list,
        )
    })?;
    Ok(BssList(WlanMem(list)))
}

fn current_link(
    client: &Client,
    guid: &GUID,
    nearby: &[WifiNetwork],
) -> Result<Option<WifiLink>, u32> {
    let mut size = 0u32;
    let mut data: *mut c_void = std::ptr::null_mut();
    // SAFETY: open handle, valid GUID, out-pointers to live locals.
    let code = unsafe {
        WlanQueryInterface(
            client.0,
            guid,
            wlan_intf_opcode_current_connection,
            None,
            &mut size,
            &mut data,
            None,
        )
    };
    let data = WlanMem(data as *mut WLAN_CONNECTION_ATTRIBUTES);
    // ERROR_INVALID_STATE: disconnected between the enumeration and now.
    if code == 5023 {
        return Ok(None);
    }
    check(code)?;
    if data.0.is_null() || (size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
        return Ok(None);
    }
    // SAFETY: non-null and at least one WLAN_CONNECTION_ATTRIBUTES long.
    let attrs = unsafe { &*data.0 };
    let a = &attrs.wlanAssociationAttributes;
    let bssid = mac(&a.dot11Bssid);
    let bss = nearby.iter().find(|n| n.bssid == bssid);
    Ok(Some(WifiLink {
        ssid: ssid_text(a.dot11Ssid.uSSIDLength, &a.dot11Ssid.ucSSID),
        band: bss.map(|n| n.band),
        channel: bss.map(|n| n.channel),
        bssid,
        signal_dbm: quality_to_dbm(a.wlanSignalQuality),
        signal_quality: a.wlanSignalQuality.min(100),
        rx_mbps: (a.ulRxRate > 0).then_some(a.ulRxRate / 1000),
        tx_mbps: (a.ulTxRate > 0).then_some(a.ulTxRate / 1000),
        phy: phy_name(a.dot11PhyType.0).to_owned(),
    }))
}
