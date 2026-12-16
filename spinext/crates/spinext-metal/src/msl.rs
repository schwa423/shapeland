// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The MSL declarations of `spinext_core::layout`, generated from its
//! tables.
//!
//! [`header()`] writes, for every layout struct, an MSL struct with the
//! fields in the table's order and `static_assert`s of its size, alignment
//! and every field's offset as Rust lays them out, so a difference stops
//! the kernel compiling; for every packed integer, each field's shift,
//! width and mask; and every shared constant. Every kernel source starts
//! with it ([`kernel_source()`]).
//!
//! The generator lives here rather than in `spinext-core` because MSL is
//! this backend's language: core keeps the backend-neutral numbers, and
//! another backend would generate its own declarations from the same
//! tables. It is plain Rust, built on every host, so the generated text is
//! checked against the layouts where there is no GPU too.

use core::fmt::Write;

use spinext_core::layout::{
    BATCH_STRUCTS, CONSTANTS, PACKED, PackedLayout, STRUCTS, Scalar, StructLayout,
};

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
/// packed integer and constant of `spinext_core::layout`.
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
    for c in CONSTANTS {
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

/// A kernel source: the generated header, then `body`.
pub fn kernel_source(body: &str) -> String {
    let mut source = header();
    source.push('\n');
    source.push_str(body);
    source
}
