// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `symbol-diff` (design/021 section 8) on hand-made symbols: mangled
//! names put together here by the v0 scheme's grammar, not copied from a
//! binary. Each hash is a disambiguator `s` + base 62 + `_`.

use crate::trace::symbols::{names, spell, symbol_diff};

/// A crate root `name` with the hash `hash`.
fn root(hash: &str, name: &str) -> String {
    format!("Cs{hash}_{}{name}", name.len())
}

/// The function `name` in `path`.
fn value(path: &str, name: &str) -> String {
    format!("Nv{path}{}{name}", name.len())
}

/// The type or module `name` in `path`.
fn item(path: &str, name: &str) -> String {
    format!("Nt{path}{}{name}", name.len())
}

/// A back reference to the offset `at` (from after `_R`).
fn back(at: usize) -> String {
    let mut n = match at {
        0 => return "B_".into(),
        n => n - 1,
    };
    let mut digits = Vec::new();
    loop {
        let d = (n % 62) as u8;
        digits.push(match d {
            0..=9 => b'0' + d,
            10..=35 => b'a' + d - 10,
            _ => b'A' + d - 36,
        } as char);
        n /= 62;
        if n == 0 {
            break;
        }
    }
    format!("B{}_", digits.iter().rev().collect::<String>())
}

fn nm(symbols: &[(&str, char)]) -> String {
    symbols
        .iter()
        .enumerate()
        .map(|(i, (s, t))| format!("{:016x} {t} __R{s}\n", 0x1_0000_0000u64 + 64 * i as u64))
        .collect()
}

fn text(symbols: &[&str]) -> String {
    nm(&symbols.iter().map(|&s| (s, 't')).collect::<Vec<_>>())
}

fn spelled(mangled: &str) -> String {
    let name = |p: &str| spell(&format!("{p}{mangled}")).map(|s| s.name);
    assert_eq!(name("_R"), name("__R"), "Mach-O's underscore");
    name("__R").unwrap_or_else(|| panic!("does not parse: {mangled}"))
}

/// Each production of the module's table, spelled as it says.
#[test]
#[ignore = "t1"]
fn each_production_is_spelled() {
    let core = root("1a", "spinext_core");
    let find = value(&item(&core, "Frame"), "find");
    assert_eq!(spelled(&find), "spinext_core::Frame::find");
    assert_eq!(spelled(&value("C1a", "f")), "a::f");
    // An identifier whose first character is a digit or `_`.
    assert_eq!(spelled(&format!("Nv{core}2_1a")), "spinext_core::1a");
    let u32s = format!("I{find}mE");
    assert_eq!(spelled(&u32s), "spinext_core::Frame::find<u32>");
    let types = [
        ("Rm", "&u32"),
        ("RL_m", "&u32"),
        ("QL0_e", "&mut str"),
        ("Pa", "*const i8"),
        ("Oh", "*mut u8"),
        ("Sd", "[f64]"),
        ("Afj4_", "[f32; 0x4]"),
        ("TjbE", "(usize, bool)"),
        ("u", "()"),
        ("FjEm", "fn(usize) -> u32"),
        ("FG_UKCRL0_jEu", "unsafe extern \"C\" fn(&usize) -> ()"),
        ("Kj4_", "0x4"),
        ("Klna_", "-0xa"),
        ("Kp", "_"),
        ("p", "_"),
    ];
    for (t, want) in types {
        let s = spelled(&format!("I{find}{t}E"));
        assert_eq!(s, format!("spinext_core::Frame::find<{want}>"), "{t}");
    }
    let show = item(&root("9", "core"), "Show");
    let dynamic = format!("I{find}DG_{show}p4Itemm{show}EL_E");
    assert_eq!(
        spelled(&dynamic),
        "spinext_core::Frame::find<dyn core::Show[Item = u32] + core::Show>"
    );
    let two = format!("I{find}L_jmE");
    assert_eq!(spelled(&two), "spinext_core::Frame::find<usize, u32>");
}

/// Closures keep their number, which is their disambiguator's: none is 0,
/// `s_` 1, `s0_` 2; shims likewise.
#[test]
#[ignore = "t1"]
fn closures_keep_their_numbers() {
    let f = value(&root("1a", "spinext_core"), "f");
    assert_eq!(spelled(&format!("NC{f}0")), "spinext_core::f::{closure#0}");
    assert_eq!(
        spelled(&format!("NC{f}s_0")),
        "spinext_core::f::{closure#1}"
    );
    assert_eq!(
        spelled(&format!("NC{f}s0_0")),
        "spinext_core::f::{closure#2}"
    );
    assert_eq!(
        spelled(&format!("NS{f}s_6vtable")),
        "spinext_core::f::{S:vtable#1}"
    );
}

/// An impl is its type and trait; the path it stands in, a crate and
/// disambiguator, is dropped, and its crate is not one of the name's.
#[test]
#[ignore = "t1"]
fn an_impls_own_path_is_dropped() {
    let own = root("1a", "spinext_core");
    let frame = item(&root("7", "other"), "Frame");
    let clone = item(&root("9", "core"), "Clone");
    let inherent = value(&format!("Ms_{own}{frame}"), "len");
    let of_trait = value(&format!("Xs0_{own}{frame}{clone}"), "clone");
    let by_type = value(&format!("Y{frame}{clone}"), "clone");
    assert_eq!(spelled(&inherent), "<other::Frame>::len");
    assert_eq!(spelled(&of_trait), "<other::Frame as core::Clone>::clone");
    assert_eq!(spelled(&by_type), spelled(&of_trait));
    let s = spell(&format!("__R{of_trait}")).unwrap();
    let crates: Vec<_> = s.crates.iter().map(String::as_str).collect();
    assert_eq!(crates, ["core", "other"]);
}

/// A back reference is what stands where it points: the same function
/// mangled with it and written out is one name. Its offset moves with the
/// length of a hash before it, so dropping the hash's characters from the
/// text would not do: two lists that differ in hashes, of different
/// lengths, are equal.
#[test]
#[ignore = "t1"]
fn hashes_and_back_references_do_not_differ() {
    // map::get::<Key, Key>, the second Key a reference to the first.
    let get = |map_hash: &str, own_hash: &str, whole: bool| {
        let f = value(&root(map_hash, "map"), "get");
        let key = item(&root(own_hash, "spinext_timing"), "Key");
        let at = 1 + f.len();
        let second = if whole { key.clone() } else { back(at) };
        format!("I{f}{key}{second}E")
    };
    let want = "map::get<spinext_timing::Key, spinext_timing::Key>";
    for s in [
        get("1", "2", true),
        get("1", "2", false),
        get("7LSQKR1XiKN", "2", false),
        get("1", "a9TkPp3Fv0Q", false),
        get(&"Z".repeat(9), &"0".repeat(10), false),
    ] {
        assert_eq!(spelled(&s), want, "{s}");
    }
    let a = text(&[&get("1", "2", false)]);
    let b = text(&[&get("7LSQKR1XiKN", "a9TkPp3Fv0Q", false)]);
    assert_ne!(a, b);
    assert_eq!(symbol_diff(&a, &b), Vec::<String>::new());
}

/// The crate a generic was instantiated in, after the path, and what
/// follows a point are no part of the name; and that crate alone does not
/// make a symbol count.
#[test]
#[ignore = "t1"]
fn the_instantiating_crate_does_not_count() {
    let f = value(&root("9", "core"), "drop");
    let plain = format!("I{f}jE");
    let of = |own: &str, more: &str| format!("{plain}{}{more}", root("5", own));
    assert_eq!(spelled(&plain), "core::drop<usize>");
    assert_eq!(spelled(&of("spinext_timing", "")), "core::drop<usize>");
    assert_eq!(
        spelled(&of("spinext_timing", ".llvm.123")),
        "core::drop<usize>"
    );
    assert!(names(&text(&[&of("spinext_timing", "")])).is_empty());
}

/// What counts: a workspace crate's own function, and another crate's
/// generic instantiated with a workspace type; not another crate's, not
/// one with `spinext_trace` in it, not a symbol that is not a function's
/// (`d`, `S`, `U`), not a C name; a name that only contains a workspace
/// crate's as a function's name does not either.
#[test]
#[ignore = "t1"]
fn what_counts() {
    let own = value(&root("1", "spinext_core"), "place");
    let shapeland = value(&root("1", "shapeland_scene"), "walk");
    let get = value(&root("3", "hashbrown"), "get");
    let key = item(&root("2", "spinext_timing"), "Key");
    let generic = format!("I{get}{key}E");
    let other = format!("I{get}mE");
    let named = value(&root("3", "hashbrown"), "spinext_core");
    let tracing = value(&root("4", "spinext_trace"), "record");
    let traced = format!("I{get}{}E", item(&root("4", "spinext_trace"), "Slice"));
    let both = format!("I{get}{key}{}E", item(&root("4", "spinext_trace"), "Slice"));
    let data = value(&root("1", "spinext_core"), "TABLE");
    let mut list = nm(&[
        (&own, 't'),
        (&shapeland, 'T'),
        (&generic, 't'),
        (&other, 't'),
        (&named, 't'),
        (&tracing, 't'),
        (&traced, 'T'),
        (&both, 't'),
        (&data, 'd'),
        (&data, 'S'),
    ]);
    list.push_str("0000000100000000 T _spinext_c_name\n");
    list.push_str(&format!("                 U __R{data}\n"));
    list.push_str("0000000100000000 t __ZN12spinext_core3old17h0123456789abcdefE\n");
    let got: Vec<_> = names(&list).into_iter().collect();
    assert_eq!(
        got,
        [
            "hashbrown::get<spinext_timing::Key>",
            "shapeland_scene::walk",
            "spinext_core::place"
        ]
    );
}

/// A name that begins as v0 and does not parse is shown as it is when it
/// names a workspace crate, not lost.
#[test]
#[ignore = "t1"]
fn a_name_that_does_not_parse_is_kept() {
    let odd = format!("Nv{}99cut", root("1", "spinext_core"));
    assert_eq!(spell(&format!("__R{odd}")), None);
    // A back reference to itself ends too.
    assert_eq!(spell("__RNvB1_1f"), None);
    let got: Vec<_> = names(&text(&[&odd, "Nv9"])).into_iter().collect();
    assert_eq!(got, [format!("__R{odd}")]);
}

/// The names of one list and not the other, each with its side, A's
/// first, sorted, once each, and names only: no address.
#[test]
#[ignore = "t1"]
fn the_difference_marks_its_sides() {
    let f = |hash: &str, name: &str| value(&root(hash, "spinext_core"), name);
    let a = text(&[
        &f("1", "zeta"),
        &f("1", "same"),
        &f("1", "alpha"),
        &f("2", "alpha"),
    ]);
    let b = text(&[&f("3", "beta"), &f("3", "same")]);
    assert_eq!(
        symbol_diff(&a, &b),
        [
            "A only: spinext_core::alpha",
            "A only: spinext_core::zeta",
            "B only: spinext_core::beta"
        ]
    );
    assert_eq!(symbol_diff(&a, &a), Vec::<String>::new());
}
