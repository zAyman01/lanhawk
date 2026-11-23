# Bundled data

## oui.csv

MAC address prefix to vendor table, `AABBCC,Vendor Name` per line, sorted by prefix.

- Source: IEEE Registration Authority, MA-L public listing, https://standards-oui.ieee.org/oui/oui.csv
- Downloaded: 2026-11-23 (40,535 entries)
- `build.rs` compiles it into a static table; lookup is a binary search.

To refresh: download the CSV, keep only `MA-L` rows, write `Assignment,Organization Name`
(name unquoted, whitespace collapsed), sort by prefix, and replace this file.
