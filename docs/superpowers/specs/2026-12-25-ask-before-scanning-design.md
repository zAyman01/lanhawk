# Ask once per network before scanning it

Status: built. Approach and behavior approved by the owner on 2026-12-25. Part of M6.

## Why

The helper scanned every network this PC joined, also at work or in a hotel, where that may not be allowed. Everything it found there landed in the device list and raised alerts. NF-2 allows active scanning only on the user's own subnet, and only the user knows which one that is.

## Goals

- Nothing is scanned without the user's yes, given once per network and remembered.
- The user always sees when a network is not scanned, so monitoring never stops unnoticed.

## Not goals

- Device lists or settings per network. Multi-network profiles stay out of scope.
- A list of all answers. Settings changes the answer for the network this PC is on.

## Approaches

1. **A gate inside the scanner (chosen).** Everything that sends into the network gets its adapters from there, for the service and for the app's fallback mode.
2. Checks in the two loops that start sweeps. Smaller, but mDNS and SSDP started with the scanner itself and the router check sent its own ARP request, so both would slip past.
3. Windows' public or private mark. Windows 11 marks each new network as public at first, home networks too, so the mark says nothing.

## Decided by the owner

- **Very first start:** the setup guide asks. Nothing is scanned before the answer. Skipping the guide leaves the banner.
- **Existing installations:** asked once too, also at home. History stays; scanning pauses until the answer.

## Behavior

- **Known by:** the default gateway's MAC address and IP address together. A company switch can use one MAC address for all its subnets. Saved router logins stay bound to the MAC address alone.
- **Without a yes:** no sweep, mDNS, SSDP, NetBIOS, router check or router login. Pings, DNS lookups, speed tests, per-app usage and Wi-Fi details go on.
- **Yes:** the scan starts at once. Its first complete sweep raises no "new device" alerts, like the first start (D20).
- **No:** a running sweep stops, Lanhawk signs out of the router, and the devices show as offline. Changing it later is a switch in Settings.
- **Two networks at once** (cable and Wi-Fi): each has its own answer, and only adapters on an allowed one send anything.
- **Banner** on every page while a network has no answer. After a no, the Devices page, the router panel, the security page, the status bar and the tray say that the network is not scanned.
- **One Windows notification** per unanswered network and app run, when the window is hidden.
- **Fallback mode** uses the answers the service told the app since it started, or asks. An answer given there lasts until the app closes, and goes to the service if that comes back first, in place of its own older answer.
- **Wake-on-LAN and "Open router page"** work everywhere: the user starts them.

## How a network is recognized

The gateway's MAC address is read from Windows' neighbor table; Lanhawk sends nothing for it. Windows keeps old entries (an unplugged adapter still had one), so after any change of an adapter only an entry that Windows has confirmed since then counts. The same holds after a pause of over 30 seconds between two looks, because the PC may have slept and woken up elsewhere. The pings to the gateway keep the entry fresh.

An adapter whose gateway Windows never confirms, such as an idle second one, is neither asked about nor scanned.

While the gateway is not known, for a few seconds after joining or while the router restarts, scanning pauses: nothing is sent, and no device is marked as gone.

Known limit: Lanhawk looks at its networks every 5 seconds and right before each sweep and SSDP search. mDNS keeps its own timing, so a question of it could go out in the seconds after a switch to another network, and only if this PC has the same address there.

## Left to the builder

Names, file layout, storage (a JSON value in the settings table, no migration), exact wording and layout in the existing design system.
