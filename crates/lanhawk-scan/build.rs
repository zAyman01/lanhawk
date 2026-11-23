//! Compiles data/oui.csv ("AABBCC,Vendor" lines, sorted) into a static table.

use std::fmt::Write as _;
use std::{env, fs, path::Path};

fn main() {
    let src = Path::new("data/oui.csv");
    println!("cargo::rerun-if-changed={}", src.display());
    let csv = fs::read_to_string(src).expect("read data/oui.csv");
    let mut out = String::from("static OUI: &[([u8; 3], &str)] = &[\n");
    let mut prev = None;
    for line in csv.lines().filter(|l| !l.is_empty()) {
        let (hex, name) = line.split_once(',').expect("prefix,vendor");
        let v = u32::from_str_radix(hex, 16).expect("hex prefix");
        assert!(
            hex.len() == 6 && prev < Some(v),
            "oui.csv must be sorted: {hex}"
        );
        prev = Some(v);
        let [_, a, b, c] = v.to_be_bytes();
        writeln!(out, "    ([{a}, {b}, {c}], {name:?}),").unwrap();
    }
    out.push_str("];\n");
    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("oui_table.rs");
    fs::write(dest, out).unwrap();
}
