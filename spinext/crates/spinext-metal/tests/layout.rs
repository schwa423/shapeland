// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The generated MSL header against the Rust layouts, on every host.
//!
//! The test reads the header's text back: each struct's fields as MSL
//! will lay them out (consecutive 4-byte words), the numbers of its
//! `static_assert`s, and the packed integers' and constants' values, and
//! compares them with what the Rust compiler and `spinext_core::layout`
//! say. The GPU test (`tests/gpu.rs`, `layout_on_gpu`) checks the same
//! layouts with the Metal compiler and a kernel.
//!
//! Mutation checked: swapping two fields of `RasterHeader` in its Rust
//! declaration only (its table untouched) fails
//! `structs_match_the_rust_layouts` with the field's offsets named.

use std::collections::BTreeMap;

use spinext_core::layout::{BATCH_STRUCTS, CONSTANTS, PACKED, STRUCTS};
use spinext_metal::msl::{self, scalar_type};

/// A struct as the generated text declares it.
#[derive(Debug, Default)]
struct TextStruct {
    /// (type, name) in declaration order.
    fields: Vec<(String, String)>,
    size: Option<usize>,
    align: Option<usize>,
    offsets: BTreeMap<String, usize>,
}

fn number(text: &str) -> u64 {
    let text = text.trim().trim_end_matches("ul").trim_end_matches('u');
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).expect("a hex number"),
        None => text.parse().expect("a number"),
    }
}

/// The structs of the header, and its `constant` definitions by name.
fn parse(
    header: &str,
) -> (
    BTreeMap<String, TextStruct>,
    BTreeMap<String, (String, u64)>,
) {
    let mut structs: BTreeMap<String, TextStruct> = BTreeMap::new();
    let mut constants = BTreeMap::new();
    let mut open: Option<String> = None;
    for line in header.lines() {
        let line = line.trim();
        if let Some(name) = &open {
            if line == "};" {
                open = None;
            } else {
                let (ty, field) = line
                    .strip_suffix(';')
                    .and_then(|l| l.split_once(' '))
                    .unwrap_or_else(|| panic!("a field declaration: {line}"));
                let s = structs.get_mut(name).unwrap();
                s.fields.push((ty.to_owned(), field.to_owned()));
            }
        } else if let Some(rest) = line.strip_prefix("struct ") {
            let name = rest.strip_suffix(" {").expect("struct NAME {").to_owned();
            structs.insert(name.clone(), TextStruct::default());
            open = Some(name);
        } else if let Some(rest) = line.strip_prefix("static_assert(") {
            let (expr, _) = rest.split_once(", \"").expect("a static_assert message");
            let (lhs, rhs) = expr.split_once(" == ").expect("a comparison");
            let value = number(rhs) as usize;
            let (op, args) = lhs.split_once('(').expect("an operator");
            let args = args.strip_suffix(')').expect("a closing parenthesis");
            match op {
                "sizeof" => structs.get_mut(args).unwrap().size = Some(value),
                "alignof" => structs.get_mut(args).unwrap().align = Some(value),
                "__builtin_offsetof" => {
                    let (name, field) = args.split_once(", ").expect("offsetof(T, f)");
                    let s = structs.get_mut(name).unwrap();
                    s.offsets.insert(field.to_owned(), value);
                }
                _ => panic!("unexpected static_assert: {line}"),
            }
        } else if let Some(rest) = line.strip_prefix("constant ") {
            let (decl, value) = rest
                .strip_suffix(';')
                .and_then(|r| r.split_once(" = "))
                .expect("constant T NAME = V;");
            let (ty, name) = decl.split_once(' ').expect("a type and a name");
            constants.insert(name.to_owned(), (ty.to_owned(), number(value)));
        }
    }
    assert!(open.is_none(), "an unclosed struct");
    (structs, constants)
}

#[test]
fn header_starts_with_the_banner() {
    assert!(msl::header().starts_with(msl::BANNER));
    assert!(msl::kernel_source("kernel void k() {}").ends_with("kernel void k() {}"));
}

#[test]
fn structs_match_the_rust_layouts() {
    let (structs, _) = parse(&msl::header());
    assert_eq!(structs.len(), STRUCTS.len(), "one MSL struct per layout");
    for layout in STRUCTS {
        let text = structs
            .get(layout.name)
            .unwrap_or_else(|| panic!("no MSL struct {}", layout.name));
        // MSL lays the declared fields out one after another; each is a
        // 4-byte, 4-aligned word.
        let mut msl_offsets = BTreeMap::new();
        let mut offset = 0;
        for (ty, name) in &text.fields {
            assert!(
                ty == "uint" || ty == "int",
                "{}.{name}: type {ty}",
                layout.name
            );
            msl_offsets.insert(name.clone(), offset);
            offset += 4;
        }
        assert_eq!(
            offset, layout.size,
            "{}: MSL size against Rust size_of",
            layout.name
        );
        assert_eq!(
            text.size,
            Some(layout.size),
            "{}: asserted size",
            layout.name
        );
        assert_eq!(
            text.align,
            Some(layout.align),
            "{}: asserted align",
            layout.name
        );
        assert_eq!(
            text.fields.len(),
            layout.fields.len(),
            "{}: field count",
            layout.name
        );
        for field in layout.fields {
            let name = field.name;
            let ty = text
                .fields
                .iter()
                .find(|(_, n)| n == name)
                .map(|(t, _)| t.as_str());
            assert_eq!(
                ty,
                Some(scalar_type(field.scalar)),
                "{}.{name}: MSL type",
                layout.name
            );
            assert_eq!(
                msl_offsets.get(name),
                Some(&field.offset),
                "{}.{name}: offset in MSL against Rust offset_of",
                layout.name
            );
            assert_eq!(
                text.offsets.get(name),
                Some(&field.offset),
                "{}.{name}: asserted offset against Rust offset_of",
                layout.name
            );
            assert_eq!(field.scalar.bytes(), 4);
        }
    }
}

#[test]
fn packed_integers_and_constants_match() {
    let (_, constants) = parse(&msl::header());
    for p in PACKED {
        let word = if p.bits == 64 { "ulong" } else { "uint" };
        let bits = &constants[&format!("{}_BITS", p.name)];
        assert_eq!(bits.1, u64::from(p.bits), "{}_BITS", p.name);
        for f in p.fields {
            let prefix = format!("{}_{}", p.name, f.name.to_ascii_uppercase());
            assert_eq!(
                constants[&format!("{prefix}_SHIFT")],
                ("uint".to_owned(), u64::from(f.shift)),
                "{prefix}_SHIFT"
            );
            assert_eq!(
                constants[&format!("{prefix}_WIDTH")],
                ("uint".to_owned(), u64::from(f.width)),
                "{prefix}_WIDTH"
            );
            assert_eq!(
                constants[&format!("{prefix}_MASK")],
                (word.to_owned(), f.mask()),
                "{prefix}_MASK"
            );
        }
    }
    for c in CONSTANTS {
        assert_eq!(
            constants[c.name],
            ("uint".to_owned(), u64::from(c.value)),
            "{}",
            c.name
        );
    }
}

/// The generated header carries each of this crate's kernel constants
/// (`msl::KERNEL_CONSTANTS`) with the value of its Rust constant, so the
/// kernels and the Rust that dispatches them agree on threadgroup sizes,
/// scan blocks, the counts buffer's words and the sentinels.
///
/// Mutation checked: giving `RC_ENTRIES`'s entry in
/// `msl::KERNEL_CONSTANTS` the value `RC_ENTRIES + 1`, the MSL side only,
/// fails this test with `RC_ENTRIES` named.
#[test]
fn kernel_constants_match_the_rust_values() {
    let (_, constants) = parse(&msl::header());
    let expected = [
        ("RASTER_THREADS", msl::RASTER_THREADS as u64),
        ("PLACE_THREADS", msl::PLACE_THREADS as u64),
        ("SCAN_PER_THREAD", msl::SCAN_PER_THREAD as u64),
        ("RC_KEYS", u64::from(msl::RC_KEYS)),
        ("RC_RUNS", u64::from(msl::RC_RUNS)),
        ("RC_ENTRIES", u64::from(msl::RC_ENTRIES)),
        ("RC_MIN_I", u64::from(msl::RC_MIN_I)),
        ("RC_MAX_I", u64::from(msl::RC_MAX_I)),
        ("RC_OPEN", u64::from(msl::RC_OPEN)),
        ("RC_ITEMS", u64::from(msl::RC_ITEMS)),
        ("RC_BASE", u64::from(msl::RC_BASE)),
        ("FILL_WORDS", msl::FILL_WORDS as u64),
        ("NO_WORD", u64::from(msl::NO_WORD)),
        ("NO_STATS", u64::from(msl::NO_STATS)),
    ];
    for (name, value) in expected {
        assert_eq!(
            constants.get(name),
            Some(&("uint".to_owned(), value)),
            "{name}"
        );
    }
    assert_eq!(
        msl::KERNEL_CONSTANTS.len(),
        expected.len(),
        "every kernel constant checked"
    );
    for c in msl::KERNEL_CONSTANTS {
        assert!(
            CONSTANTS.iter().all(|l| l.name != c.name),
            "{} is a layout constant too",
            c.name
        );
    }
    // The counts buffer holds every word the kernels name.
    let last = expected[3..11].iter().map(|&(_, v)| v).max().unwrap();
    assert!(last < msl::RC_WORDS as u64, "RC_WORDS");
    // `scan.metal`'s SCAN_BLOCK is SCAN_THREADS · SCAN_PER_THREAD.
    assert_eq!(
        msl::RASTER_SCAN_BLOCK,
        msl::RASTER_THREADS * msl::SCAN_PER_THREAD
    );
    assert_eq!(
        msl::PLACE_SCAN_BLOCK,
        msl::PLACE_THREADS * msl::SCAN_PER_THREAD
    );
    assert!(
        msl::with_scan("PLACE_THREADS", "")
            .starts_with("constant uint SCAN_THREADS = PLACE_THREADS;")
    );
}

/// The kernel structs (`msl::KERNEL_STRUCTS`: the kernels' parameter
/// structs and the compaction table's row) as the generated MSL declares
/// them against the Rust structs: each struct's field names, in the
/// order MSL lays them out, have the offsets the Rust compiler gives the
/// fields of those names; the sizes and alignments agree; and the fields
/// cover the Rust struct, so that every Rust field is declared. Every
/// kernel source carries the declarations, and no name is a layout
/// struct's too.
///
/// Mutation checked: swapping `tile_lo` and `column_bits` in
/// `SegmentParams`'s entry of its layout table only (its Rust
/// declaration untouched) fails this test with `SegmentParams.column_bits`'s
/// offset named.
#[test]
fn kernel_structs_match_the_rust_layouts() {
    let declarations = msl::kernel_declarations();
    let (structs, constants) = parse(&declarations);
    assert!(constants.is_empty(), "only structs");
    assert_eq!(
        structs.len(),
        msl::KERNEL_STRUCTS.len(),
        "one MSL struct per kernel struct"
    );
    assert!(msl::kernel_source("").contains(&declarations));
    for layout in msl::KERNEL_STRUCTS {
        assert!(
            STRUCTS
                .iter()
                .chain(BATCH_STRUCTS)
                .all(|s| s.name != layout.name),
            "{} is a layout struct too",
            layout.name
        );
        let text = structs
            .get(layout.name)
            .unwrap_or_else(|| panic!("no MSL struct {}", layout.name));
        let declared: Vec<&str> = text.fields.iter().map(|(_, n)| n.as_str()).collect();
        let table: Vec<&str> = layout.fields.iter().map(|f| f.name).collect();
        assert_eq!(declared, table, "{}: field names", layout.name);
        assert_eq!(
            4 * layout.fields.len(),
            layout.size,
            "{}: the fields cover the Rust struct",
            layout.name
        );
        assert_eq!(layout.align, 4, "{}: Rust align", layout.name);
        assert_eq!(
            text.size,
            Some(layout.size),
            "{}: asserted size",
            layout.name
        );
        assert_eq!(text.align, Some(4), "{}: asserted align", layout.name);
        // MSL lays the declared fields out one after another, each a
        // 4-byte, 4-aligned `uint`.
        for (i, ((ty, name), field)) in text.fields.iter().zip(layout.fields).enumerate() {
            assert_eq!(ty, "uint", "{}.{name}: MSL type", layout.name);
            assert_eq!(
                4 * i,
                field.offset,
                "{}.{name}: offset in MSL against Rust offset_of",
                layout.name
            );
            assert_eq!(
                text.offsets.get(name),
                Some(&field.offset),
                "{}.{name}: asserted offset against Rust offset_of",
                layout.name
            );
        }
    }
}
