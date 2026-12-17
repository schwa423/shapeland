// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The MSL declarations of `spinext_core::layout`, generated from its
//! tables.
//!
//! [`header()`] writes, for every layout struct, an MSL struct with the
//! fields in the table's order and `static_assert`s of its size, alignment
//! and every field's offset as Rust lays them out, so a difference stops
//! the kernel compiling; for every packed integer, each field's shift,
//! width and mask; and every shared constant: `spinext_core::layout`'s
//! [`CONSTANTS`] and this crate's [`KERNEL_CONSTANTS`], the numbers its
//! kernels and the Rust that dispatches them must agree on. Every kernel
//! source starts with it ([`kernel_source()`]).
//!
//! The generator lives here rather than in `spinext-core` because MSL is
//! this backend's language: core keeps the backend-neutral numbers, and
//! another backend would generate its own declarations from the same
//! tables. It is plain Rust, built on every host, so the generated text is
//! checked against the layouts where there is no GPU too.

use core::fmt::Write;

use spinext_core::layout::{
    BATCH_STRUCTS, CONSTANTS, Constant, PACKED, PackedLayout, STRUCTS, Scalar, StructLayout,
};

/// Threads per threadgroup of every rasterize kernel.
pub const RASTER_THREADS: usize = 256;

/// Threads per threadgroup of every place kernel.
pub const PLACE_THREADS: usize = 256;

/// Values each thread of a block scan takes (`scan.metal`): a block is
/// the threadgroup's threads times this.
pub const SCAN_PER_THREAD: usize = 4;

/// Values per block of the rasterize kernels' scan: `SCAN_BLOCK` in
/// their MSL, `RASTER_THREADS * SCAN_PER_THREAD`.
pub const RASTER_SCAN_BLOCK: usize = RASTER_THREADS * SCAN_PER_THREAD;

/// Flags per block of the place kernels' scan: `SCAN_BLOCK` in their MSL,
/// `PLACE_THREADS * SCAN_PER_THREAD`.
pub const PLACE_SCAN_BLOCK: usize = PLACE_THREADS * SCAN_PER_THREAD;

/// Word of the rasterize kernels' counts buffer `rc`: the keys the
/// reduce takes (the pieces, or the merge keys).
pub const RC_KEYS: u32 = 0;
/// Word of `rc`: the runs of equal pixel among the sorted keys.
pub const RC_RUNS: u32 = 1;
/// Word of `rc`: the runs that do not sum to (0, 0), the entries or
/// partial sums written.
pub const RC_ENTRIES: u32 = 2;
/// Word of `rc`: the least column of the entries, as `int`.
pub const RC_MIN_I: u32 = 3;
/// Word of `rc`: the greatest column of the entries, as `int`.
pub const RC_MAX_I: u32 = 4;
/// Word of `rc`: nonzero when some row's covers do not sum to zero.
pub const RC_OPEN: u32 = 5;
/// Word of `rc`: the cell runs (`BatchItem`, design/008) that count and
/// emit run over.
pub const RC_ITEMS: u32 = 6;
/// Word of `rc`: the first slot `raster_compact()` writes partial sums
/// to.
pub const RC_BASE: u32 = 7;
/// The counts buffer's length in words: one past its last word.
pub const RC_WORDS: usize = 8;

/// Words per fill of a batch's fill scratch: the least and greatest
/// column of its entries, and nonzero when some row's covers do not sum
/// to zero.
pub const FILL_WORDS: usize = 3;

/// The `b` word of `raster_link()`'s parameters that adds nothing: a
/// link that carries one word only.
pub const NO_WORD: u32 = u32::MAX;

/// The stats word of a place or segment pass that counts nothing.
pub const NO_STATS: u32 = u32::MAX;

/// This crate's constants that its kernels share with its Rust, emitted
/// by [`header()`] after `spinext_core::layout`'s [`CONSTANTS`].
pub const KERNEL_CONSTANTS: &[Constant] = &[
    Constant {
        name: "RASTER_THREADS",
        value: RASTER_THREADS as u32,
    },
    Constant {
        name: "PLACE_THREADS",
        value: PLACE_THREADS as u32,
    },
    Constant {
        name: "SCAN_PER_THREAD",
        value: SCAN_PER_THREAD as u32,
    },
    Constant {
        name: "RC_KEYS",
        value: RC_KEYS,
    },
    Constant {
        name: "RC_RUNS",
        value: RC_RUNS,
    },
    Constant {
        name: "RC_ENTRIES",
        value: RC_ENTRIES,
    },
    Constant {
        name: "RC_MIN_I",
        value: RC_MIN_I,
    },
    Constant {
        name: "RC_MAX_I",
        value: RC_MAX_I,
    },
    Constant {
        name: "RC_OPEN",
        value: RC_OPEN,
    },
    Constant {
        name: "RC_ITEMS",
        value: RC_ITEMS,
    },
    Constant {
        name: "RC_BASE",
        value: RC_BASE,
    },
    Constant {
        name: "FILL_WORDS",
        value: FILL_WORDS as u32,
    },
    Constant {
        name: "NO_WORD",
        value: NO_WORD,
    },
    Constant {
        name: "NO_STATS",
        value: NO_STATS,
    },
];

/// The first line of the generated header.
pub const BANNER: &str =
    "// Generated from spinext_core::layout by spinext_metal::msl::header(). Do not edit.";

/// The MSL type of a struct field.
pub fn scalar_type(scalar: Scalar) -> &'static str {
    match scalar {
        Scalar::U32 => "uint",
        Scalar::I32 => "int",
    }
}

/// The MSL type of a packed integer of `bits` bits.
fn word_type(bits: u32) -> &'static str {
    if bits == 64 { "ulong" } else { "uint" }
}

fn write_struct(out: &mut String, s: &StructLayout) {
    let name = s.name;
    let _ = writeln!(out, "struct {name} {{");
    for f in s.fields {
        let _ = writeln!(out, "    {} {};", scalar_type(f.scalar), f.name);
    }
    let _ = writeln!(out, "}};");
    let _ = writeln!(
        out,
        "static_assert(sizeof({name}) == {}, \"{name}: size\");",
        s.size
    );
    let _ = writeln!(
        out,
        "static_assert(alignof({name}) == {}, \"{name}: align\");",
        s.align
    );
    for f in s.fields {
        let _ = writeln!(
            out,
            "static_assert(__builtin_offsetof({name}, {field}) == {offset}, \"{name}.{field}: offset\");",
            field = f.name,
            offset = f.offset
        );
    }
    out.push('\n');
}

fn write_packed(out: &mut String, p: &PackedLayout) {
    let word = word_type(p.bits);
    let suffix = if p.bits == 64 { "ul" } else { "u" };
    let _ = writeln!(out, "// {}: a {}-bit {word}.", p.name, p.bits);
    let _ = writeln!(out, "constant uint {}_BITS = {}u;", p.name, p.bits);
    for f in p.fields {
        let field = f.name.to_ascii_uppercase();
        let _ = writeln!(
            out,
            "constant uint {}_{field}_SHIFT = {}u;",
            p.name, f.shift
        );
        let _ = writeln!(
            out,
            "constant uint {}_{field}_WIDTH = {}u;",
            p.name, f.width
        );
        let _ = writeln!(
            out,
            "constant {word} {}_{field}_MASK = {:#x}{suffix};",
            p.name,
            f.mask()
        );
    }
    out.push('\n');
}

/// The generated MSL header: `metal_stdlib`, then every layout struct,
/// packed integer and constant of `spinext_core::layout`, then
/// [`KERNEL_CONSTANTS`].
pub fn header() -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{BANNER}");
    out.push_str("#include <metal_stdlib>\nusing namespace metal;\n\n");
    for s in STRUCTS {
        write_struct(&mut out, s);
    }
    for p in PACKED {
        write_packed(&mut out, p);
    }
    for c in CONSTANTS.iter().chain(KERNEL_CONSTANTS) {
        let _ = writeln!(out, "constant uint {} = {:#x}u;", c.name, c.value);
    }
    out
}

/// The MSL structs of the batched rasterize stage, generated from
/// `spinext_core::layout`'s [`BATCH_STRUCTS`] as [`header()`] generates
/// its structs: the rasterize kernels' source follows them.
pub fn batch_declarations() -> String {
    let mut out = String::new();
    for s in BATCH_STRUCTS {
        write_struct(&mut out, s);
    }
    out
}

/// The block scan the place and rasterize kernels share (`scan.metal`).
/// It needs `SCAN_THREADS` defined before it ([`with_scan()`]).
pub const SCAN_SOURCE: &str = include_str!("scan.metal");

/// `body` after the block scan ([`SCAN_SOURCE`]), sized for threadgroups
/// of the constant named `threads` (`PLACE_THREADS` or `RASTER_THREADS`,
/// [`KERNEL_CONSTANTS`]): the scan's threadgroup size and block are fixed
/// when the library compiles. Like `body`, the result follows the
/// generated header ([`kernel_source()`]).
pub fn with_scan(threads: &str, body: &str) -> String {
    format!("constant uint SCAN_THREADS = {threads};\n\n{SCAN_SOURCE}\n{body}")
}

/// A kernel source: the generated header, then `body`.
pub fn kernel_source(body: &str) -> String {
    let mut source = header();
    source.push('\n');
    source.push_str(body);
    source
}
