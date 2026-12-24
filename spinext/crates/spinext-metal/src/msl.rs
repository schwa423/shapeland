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
//! source starts with it, followed by the structs of this crate's
//! [`KERNEL_STRUCTS`], its kernels' parameters, declared the same way
//! ([`kernel_source()`]): Rust fills each by field name and the kernel
//! reads it by field name.
//!
//! The generator lives here rather than in `spinext-core` because MSL is
//! this backend's language: core keeps the backend-neutral numbers, and
//! another backend would generate its own declarations from the same
//! tables. It is plain Rust, built on every host, so the generated text is
//! checked against the layouts where there is no GPU too.

use core::fmt::Write;

use core::mem::{align_of, offset_of, size_of};

use spinext_core::layout::{
    BATCH_STRUCTS, CONSTANTS, Constant, Field, PACKED, PackedLayout, STRUCTS, Scalar, StructLayout,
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
pub const RC_WORDS: usize = 11;
/// The counts words the batch and raster kernels' loops may name, as a
/// scan's length or total: [`RC_KEYS`] to [`RC_BASE`]. The flat words
/// from [`RC_FLAT_LEN`] on are never named by them.
pub const RC_LOOP_WORDS: usize = 8;
/// design/017: word of `rc`: a flat chain's segment count, the scan's
/// length, which the CPU writes.
pub const RC_FLAT_LEN: u32 = 8;
/// design/017: word of `rc`: the scan's total over a flat chain's item
/// counts.
pub const RC_FLAT_TOTAL: u32 = 9;
/// design/017: word of `rc`: bit 0 set when `batch_emit` clamped the
/// chain's keys, bit 1 when `flat_expand` clamped its items.
pub const RC_OVERFLOW: u32 = 10;

/// Words per fill of a batch's fill scratch: the least and greatest
/// column of its entries, nonzero when some row's covers do not sum to
/// zero, and the first and one past the last of its entries among the
/// batch's (`batch_header()` writes them, `batch_row_words()` reads
/// them).
pub const FILL_WORDS: usize = 5;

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

/// The layout of a `#[repr(C)]` struct of `u32` fields, its fields listed
/// in the order the generated MSL declares them: `LAYOUT`, as
/// `spinext_core::layout` describes its structs. The offsets, size and
/// alignment are the Rust compiler's.
macro_rules! kernel_layout {
    ($t:ident, [$($name:ident),* $(,)?]) => {
        impl $t {
            /// This type's layout, its fields in declaration order.
            pub const LAYOUT: StructLayout = StructLayout {
                name: stringify!($t),
                size: size_of::<$t>(),
                align: align_of::<$t>(),
                fields: &[$(Field {
                    name: stringify!($name),
                    offset: offset_of!($t, $name),
                    scalar: Scalar::U32,
                }),*],
            };
        }
    };
}

/// The place kernels' parameters (`place.metal`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaceParams {
    /// The candidates: the last item's prefix plus its tile count.
    pub candidates: u32,
    /// The place items.
    pub items: u32,
    /// The most keys and records written.
    pub capacity: u32,
    /// The tile size T.
    pub tile: u32,
    /// D_T's box: its left tile.
    pub tx0: u32,
    /// D_T's box: its top tile.
    pub ty0: u32,
    /// D_T's box: its width in tiles.
    pub box_width: u32,
    /// Scan blocks: ⌈candidates / `SCAN_BLOCK`⌉.
    pub blocks: u32,
    /// The shift of the key's `ty`, at most 63; a field of width 0 holds
    /// 0 there.
    pub ty_shift: u32,
    /// As `ty_shift`, for `tx`.
    pub tx_shift: u32,
    /// As `ty_shift`, for the instance index `k`.
    pub k_shift: u32,
    /// As `ty_shift`, for the slot bit.
    pub slot_shift: u32,
    /// 1 when the key has a slot bit, else 0 (no clip keys).
    pub slot_bits: u32,
    /// The tile the key's `tx` counts from.
    pub key_tx0: u32,
    /// The tile the key's `ty` counts from.
    pub key_ty0: u32,
    /// The surface's width in pixels.
    pub width: u32,
    /// The surface's height in pixels.
    pub height: u32,
    /// 1 when place marks solid records, else 0.
    pub skip: u32,
    /// The counts buffer's word for the keys marked solid, or
    /// [`NO_STATS`].
    pub stats: u32,
    /// Unused: zero.
    pub reserved0: u32,
}
kernel_layout!(
    PlaceParams,
    [
        candidates, items, capacity, tile, tx0, ty0, box_width, blocks, ty_shift, tx_shift,
        k_shift, slot_shift, slot_bits, key_tx0, key_ty0, width, height, skip, stats, reserved0,
    ]
);

/// The segment kernel's parameters (`composite.metal`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SegmentParams {
    /// The sorted keys given: min(total, capacity). `place_given()`
    /// writes it on the GPU.
    pub keys: u32,
    /// D_T's box: its left tile.
    pub tx0: u32,
    /// D_T's box: its top tile.
    pub ty0: u32,
    /// D_T's box: its width in tiles.
    pub width: u32,
    /// D_T's box: its height in tiles.
    pub height: u32,
    /// The lowest bit of a key's tile, 64 when the key has no tile bits.
    /// A key's tile is ((ty - origin_ty) << column_bits) | (tx -
    /// origin_tx).
    pub tile_lo: u32,
    /// The width of a key's column field.
    pub column_bits: u32,
    /// The tile a key's `tx` counts from.
    pub origin_tx: u32,
    /// The tile a key's `ty` counts from.
    pub origin_ty: u32,
    /// The opaque skip (design/007, "The opaque skip (R41)"): T.
    pub tile: u32,
    /// The shift of a key's instance index.
    pub k_shift: u32,
    /// The width of a key's instance index.
    pub instance_bits: u32,
    /// 1 when the opaque skip is on, else 0.
    pub skip: u32,
    /// The counts buffer's word after which the keys skipped are added
    /// (the word before is place's solid count), or [`NO_STATS`] for a
    /// pass that counts nothing.
    pub stats: u32,
}
kernel_layout!(
    SegmentParams,
    [
        keys,
        tx0,
        ty0,
        width,
        height,
        tile_lo,
        column_bits,
        origin_tx,
        origin_ty,
        tile,
        k_shift,
        instance_bits,
        skip,
        stats,
    ]
);

/// The composite kernel's parameters (`composite.metal`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompositeParams {
    /// The tile size T.
    pub tile: u32,
    /// The surface's width: the target buffer is width × height `RGBA8`
    /// words.
    pub width: u32,
    /// The surface's height.
    pub height: u32,
    /// The background colour, `RGBA8`.
    pub background: u32,
    /// The sorted keys given: min(total, capacity). `place_given()`
    /// writes it on the GPU.
    pub keys: u32,
    /// D_T's box: its left tile.
    pub tx0: u32,
    /// D_T's box: its top tile.
    pub ty0: u32,
    /// D_T's box: its width in tiles.
    pub box_width: u32,
    /// The key's slot bit.
    pub slot_shift: u32,
    /// 1 when the key has a slot bit, 0 when every key is an instance
    /// key.
    pub slot_bits: u32,
}
kernel_layout!(
    CompositeParams,
    [
        tile, width, height, background, keys, tx0, ty0, box_width, slot_shift, slot_bits,
    ]
);

/// The batch kernels' parameters (`rasterize.metal`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatchParams {
    /// The batch's fills.
    pub fills: u32,
    /// The batch's row words: the sum over its fills of rows + 1.
    pub row_words: u32,
    /// The lowest sorted bit of a batch piece key; 64 when the key has
    /// no sorted bits.
    pub lo: u32,
    /// The shift of the key's fill field.
    pub fill_shift: u32,
    /// The width of the key's fill field.
    pub fill_bits: u32,
    /// The shift of the key's row field.
    pub row_shift: u32,
    /// The width of the key's row field.
    pub row_bits: u32,
    /// The shift of the key's column field: `lo`, the column being the
    /// key's lowest sorted field.
    pub column_shift: u32,
    /// The width of the key's column field.
    pub column_bits: u32,
    /// The batch's piece bound (at least 1): the length of the chain's
    /// entry fill, entry row and run scratch, to which `batch_prefix()`
    /// clamps the entry count.
    pub pieces_cap: u32,
}
kernel_layout!(
    BatchParams,
    [
        fills,
        row_words,
        lo,
        fill_shift,
        fill_bits,
        row_shift,
        row_bits,
        column_shift,
        column_bits,
        pieces_cap,
    ]
);

/// The reduce kernels' parameters (`rasterize.metal`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterParams {
    /// `RULE_NON_ZERO` or `RULE_EVEN_ODD`, for the header.
    pub rule: u32,
    /// 1: a key is a merge key, its value the partial sum at its index.
    pub from_values: u32,
    /// 1: `raster_compact()` writes merge keys and partial sums, else
    /// entries, the first at the slot word [`RC_BASE`] of the counts
    /// buffer holds.
    pub to_partials: u32,
    /// The row starts the row table's buffer holds.
    pub rows_cap: u32,
    /// The reduce's key bound (at least 1), for which its keys, flags,
    /// positions, run starts, run sums, entries and entry rows are sized:
    /// the kernels clamp the key, run and entry counts to it.
    pub keys_cap: u32,
    /// The partial sums the `values` buffer holds (at least 1): a merge
    /// key's index is clamped below it.
    pub values_cap: u32,
}
kernel_layout!(
    RasterParams,
    [
        rule,
        from_values,
        to_partials,
        rows_cap,
        keys_cap,
        values_cap
    ]
);

/// A rasterize scan's parameters (`rasterize.metal`'s scan kernels).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanParams {
    /// The counts buffer's word holding the scan's length.
    pub len_word: u32,
    /// The counts buffer's word the scan writes its total to.
    pub total_word: u32,
    /// The scan's bound: the most values it scans, from which its block
    /// sums and dispatch are sized; the kernels clamp the length to it.
    pub cap: u32,
}
kernel_layout!(ScanParams, [len_word, total_word, cap]);

/// One held raster of a pool compaction (`pool_compact()`): its slot,
/// where its entries and row words are and go, and how many.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompactRow {
    /// The raster's slot.
    pub slot: u32,
    /// Its first entry in the old entry array.
    pub src_entry: u32,
    /// Its first entry in the new entry array.
    pub dst_entry: u32,
    /// Its entries.
    pub entries: u32,
    /// Its first row word in the old row array.
    pub src_row: u32,
    /// Its first row word in the new row array.
    pub dst_row: u32,
    /// Its row words.
    pub rows: u32,
    /// Unused: zero.
    pub reserved: u32,
}
kernel_layout!(
    CompactRow,
    [
        slot, src_entry, dst_entry, entries, src_row, dst_row, rows, reserved,
    ]
);

/// The pool compaction's parameters (`pool_compact()`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompactParams {
    /// The rows of the compaction table.
    pub rasters: u32,
    /// The entries held, which the new entry array holds.
    pub entries: u32,
    /// The row words held, which the new row array holds.
    pub row_words: u32,
}
kernel_layout!(CompactParams, [rasters, entries, row_words]);

/// Where `raster_into_pool()` places a raster.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntoPool {
    /// Its slot.
    pub slot: u32,
    /// Its row words: its bound's rows + 1.
    pub row_words: u32,
}
kernel_layout!(IntoPool, [slot, row_words]);

/// Which words `raster_link()` adds and where it writes the sum.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkParams {
    /// The source's word always read.
    pub a: u32,
    /// The source's word added to it, or [`NO_WORD`]: add nothing, a
    /// link that carries one word only.
    pub b: u32,
    /// The destination's word written.
    pub dst: u32,
}
kernel_layout!(LinkParams, [a, b, dst]);

/// design/017: `flat_transform()`'s parameters (`flat.metal`), each a
/// count the CPU wrote.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlatTransformParams {
    /// Σ n over the rows: the dense segments, one thread each.
    pub segments: u32,
    /// The rows of the transform table.
    pub rows: u32,
    /// The arena's used words: every arena index is clamped below it.
    pub arena_words: u32,
    /// The slots of the segment, fill-index and item-count buffers: the
    /// output index is clamped below it.
    pub slots: u32,
}
kernel_layout!(FlatTransformParams, [segments, rows, arena_words, slots]);

/// design/017: `flat_expand()`'s parameters for one flat chain, each a
/// count the CPU wrote.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlatExpandParams {
    /// The chain's segments: the scan's positions it searches.
    pub segments: u32,
    /// The chain's item bound I: the item slots, one thread each.
    pub items: u32,
}
kernel_layout!(FlatExpandParams, [segments, items]);

/// design/017: the structs of `flat.metal` with only `u32` fields, declared
/// by [`flat_declarations()`].
pub const FLAT_STRUCTS: &[StructLayout] = &[FlatTransformParams::LAYOUT, FlatExpandParams::LAYOUT];

/// design/017: k of R19b's vertex rule, which `flat_transform()` applies
/// with k fixed (`spinext_core::transform_point`).
pub const FLAT_K: u32 = 39;

/// design/017: the counts words of the flat stage and the overflow word,
/// as MSL constants: the rasterize kernels' source and `flat.metal` start
/// with them. Not among [`KERNEL_CONSTANTS`], so that no other kernel
/// source names them.
pub fn flat_constants() -> String {
    let mut out = String::new();
    for (name, value) in [
        ("RC_FLAT_LEN", RC_FLAT_LEN),
        ("RC_FLAT_TOTAL", RC_FLAT_TOTAL),
        ("RC_OVERFLOW", RC_OVERFLOW),
    ] {
        let _ = writeln!(out, "constant uint {name} = {value:#x}u;");
    }
    out
}

/// design/017: `flat.metal`'s declarations: k, the structs of
/// [`FLAT_STRUCTS`] (generated as [`header()`] generates its structs), and
/// `FlatRow`, the transform table's row (`crate::model::flat::FlatRow`),
/// with `static_assert`s of its size, alignment and every field's offset
/// as Rust lays them out.
pub fn flat_declarations() -> String {
    use crate::model::flat::FlatRow;
    let mut out = String::new();
    let _ = writeln!(out, "constant uint FLAT_K = {FLAT_K}u;\n");
    for s in FLAT_STRUCTS {
        write_struct(&mut out, s);
    }
    let words = [
        "dense_base",
        "out_base",
        "arena_base",
        "segments",
        "ends_base",
        "subpaths",
        "fill",
        "pad",
    ];
    let _ = writeln!(out, "struct FlatRow {{");
    for w in words {
        let _ = writeln!(out, "    uint {w};");
    }
    let _ = writeln!(out, "    long a[4];\n    long c[2];\n}};");
    let _ = writeln!(
        out,
        "static_assert(sizeof(FlatRow) == {}, \"FlatRow: size\");",
        size_of::<FlatRow>()
    );
    let _ = writeln!(
        out,
        "static_assert(alignof(FlatRow) == {}, \"FlatRow: align\");",
        align_of::<FlatRow>()
    );
    let offsets = [
        offset_of!(FlatRow, dense_base),
        offset_of!(FlatRow, out_base),
        offset_of!(FlatRow, arena_base),
        offset_of!(FlatRow, segments),
        offset_of!(FlatRow, ends_base),
        offset_of!(FlatRow, subpaths),
        offset_of!(FlatRow, fill),
        offset_of!(FlatRow, pad),
        offset_of!(FlatRow, a),
        offset_of!(FlatRow, c),
    ];
    for (name, offset) in words.iter().chain(&["a", "c"]).zip(offsets) {
        let _ = writeln!(
            out,
            "static_assert(__builtin_offsetof(FlatRow, {name}) == {offset}, \"FlatRow.{name}: offset\");"
        );
    }
    out.push('\n');
    out
}

/// The structs that only this crate's kernels and its Rust share: the
/// kernels' parameter structs and the compaction table's row. Every
/// kernel source declares them after the generated header
/// ([`kernel_declarations()`]).
pub const KERNEL_STRUCTS: &[StructLayout] = &[
    PlaceParams::LAYOUT,
    SegmentParams::LAYOUT,
    CompositeParams::LAYOUT,
    BatchParams::LAYOUT,
    RasterParams::LAYOUT,
    ScanParams::LAYOUT,
    CompactRow::LAYOUT,
    CompactParams::LAYOUT,
    IntoPool::LAYOUT,
    LinkParams::LAYOUT,
];

/// An image as the image form of composite and the CPU's tables know it
/// (design/024, section 3): where its texels lie in the image pool, in
/// 32-bit words. A colour texel is one word, bytes r, g, b, a; a coverage
/// texel is a byte, four to a word, the first in the low byte, each row
/// padded to a word.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ImageRow {
    /// The pool's word that holds texel (0, 0).
    pub base: u32,
    /// The words of one row.
    pub stride: u32,
    /// The words of the image: the stride times the height.
    pub words: u32,
    /// The page the image is in: 0 on Metal, which has one buffer.
    pub page: u32,
}

kernel_layout!(ImageRow, [base, stride, words, page]);

/// A paint (R50) as the image form of composite reads it (design/024,
/// section 3). [`spinext_core::layout::InstanceRow`]'s `reserved0` holds
/// its index plus one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PaintRow {
    /// Its image's row.
    pub image: u32,
    /// The source rectangle's first texel: u0 in the low 16 bits, v0 above.
    pub first: u32,
    /// The source rectangle's end: u1 in the low 16 bits, v1 above.
    pub end: u32,
    /// The origin's x, an `i32`'s bits.
    pub ax: u32,
    /// The origin's y, an `i32`'s bits.
    pub ay: u32,
    /// m, plus [`PAINT_COVERAGE`] for a coverage image and
    /// [`PAINT_OPAQUE`] for an opaque paint of a colour image.
    pub form: u32,
    /// The instance's colour, `RGBA8`, which a coverage image is drawn in;
    /// the instance row's own colour word is the opaque skip's.
    pub color: u32,
    /// 0.
    pub pad: u32,
}

kernel_layout!(PaintRow, [image, first, end, ax, ay, form, color, pad]);

/// [`PaintRow::form`]'s bit of a coverage image.
pub const PAINT_COVERAGE: u32 = 1 << 8;
/// [`PaintRow::form`]'s bit of an opaque paint of a colour image.
pub const PAINT_OPAQUE: u32 = 1 << 9;

/// What the rows' buffer of the image form of composite starts with:
/// the counts that its reads are clamped to. The image rows follow it,
/// then the paint rows.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageHead {
    /// The image rows.
    pub images: u32,
    /// The paint rows.
    pub paints: u32,
    /// The image pool's words.
    pub pool_words: u32,
    /// 0.
    pub pad: u32,
}

kernel_layout!(ImageHead, [images, paints, pool_words, pad]);

/// A staged word of an upload: one thread of the upload kernel writes
/// `value` to the image pool's word `at`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UploadWord {
    /// The destination.
    pub at: u32,
    /// The texels.
    pub value: u32,
}

kernel_layout!(UploadWord, [at, value]);

/// The upload kernel's parameters.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadParams {
    /// The staged words.
    pub words: u32,
    /// The image pool's words; a staged word whose `at` is not below it is
    /// not written.
    pub pool_words: u32,
}

kernel_layout!(UploadParams, [words, pool_words]);

/// A row of the growth copy's table: a range of the image pool that a live
/// image held when the growth was decided. Its words are the copy's from
/// `first` to the next row's `first`, or to [`CopyParams::words`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyRow {
    /// The words of the rows before it.
    pub first: u32,
    /// The range's first word, in the old pool and in the new one.
    pub base: u32,
}

kernel_layout!(CopyRow, [first, base]);

/// The growth copy's parameters.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyParams {
    /// The table's rows.
    pub rows: u32,
    /// The words copied: the rows' lengths, summed.
    pub words: u32,
    /// The old pool's words; no word at or past it is read or written.
    /// The new pool is longer.
    pub old_words: u32,
    /// 0.
    pub pad: u32,
}

kernel_layout!(CopyParams, [rows, words, old_words, pad]);

/// The structs of images, declared only in image blocks
/// ([`image_declarations()`]), so that every other kernel's source stays
/// what it was without them.
pub const IMAGE_STRUCTS: &[StructLayout] = &[
    ImageRow::LAYOUT,
    PaintRow::LAYOUT,
    ImageHead::LAYOUT,
    UploadWord::LAYOUT,
    UploadParams::LAYOUT,
    CopyRow::LAYOUT,
    CopyParams::LAYOUT,
];

/// The line that starts an image block of a kernel source. The plain form
/// of the source is the source without its image blocks
/// ([`without_images()`]).
pub const IMAGES_BEGIN: &str = "// <images>";
/// The line that ends an image block.
pub const IMAGES_END: &str = "// </images>";

/// `source` without its image blocks: the lines from an [`IMAGES_BEGIN`]
/// to the next [`IMAGES_END`], both included, each alone on its line but
/// for spaces.
///
/// # Panics
///
/// If a block is not closed, or a marker is met out of turn.
pub fn without_images(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut inside = false;
    for line in source.split_inclusive('\n') {
        match line.trim() {
            IMAGES_BEGIN => {
                assert!(!inside, "an image block inside another");
                inside = true;
            }
            IMAGES_END => {
                assert!(inside, "the end of no image block");
                inside = false;
            }
            _ if inside => {}
            _ => out.push_str(line),
        }
    }
    assert!(!inside, "an image block that is not closed");
    out
}

/// The MSL structs of [`IMAGE_STRUCTS`], generated as [`header()`]
/// generates its structs, as one image block.
pub fn image_declarations() -> String {
    let mut out = format!("{IMAGES_BEGIN}\n");
    for s in IMAGE_STRUCTS {
        write_struct(&mut out, s);
    }
    let _ = writeln!(out, "constant uint PAINT_COVERAGE = {PAINT_COVERAGE:#x}u;");
    let _ = writeln!(out, "constant uint PAINT_OPAQUE = {PAINT_OPAQUE:#x}u;");
    let _ = writeln!(out, "{IMAGES_END}");
    out
}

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

/// The MSL structs of [`KERNEL_STRUCTS`], generated as [`header()`]
/// generates its structs.
pub fn kernel_declarations() -> String {
    let mut out = String::new();
    for s in KERNEL_STRUCTS {
        write_struct(&mut out, s);
    }
    out
}

/// A kernel source: the generated header, the structs of
/// [`KERNEL_STRUCTS`] ([`kernel_declarations()`]), then `body`.
pub fn kernel_source(body: &str) -> String {
    let mut source = header();
    source.push('\n');
    source.push_str(&kernel_declarations());
    source.push_str(body);
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    /// design/017: the flat declarations carry the counts words, k and the
    /// two parameter structs, and `FlatRow` at the model's 80 bytes with
    /// `a` at byte 32; k is the one `transform_point` applies.
    ///
    /// Mutation checked: `FLAT_K` 38 fails the identity placement's check.
    #[test]
    fn flat_declarations_carry_the_rows_layout() {
        let c = flat_constants();
        for name in ["RC_FLAT_LEN", "RC_FLAT_TOTAL", "RC_OVERFLOW"] {
            assert!(c.contains(&format!("constant uint {name} = ")), "{name}");
        }
        assert!(c.contains("RC_OVERFLOW = 0xau;"), "{c}");
        let d = flat_declarations();
        assert!(d.contains("struct FlatTransformParams {"));
        assert!(d.contains("struct FlatExpandParams {"));
        assert!(d.contains("static_assert(sizeof(FlatRow) == 80"));
        assert!(d.contains("static_assert(__builtin_offsetof(FlatRow, a) == 32"));
        assert!(d.contains("static_assert(__builtin_offsetof(FlatRow, c) == 64"));
        let unit = spinext_core::Placed {
            a: [1 << FLAT_K, 0, 0, 1 << FLAT_K],
            c: [0, 0],
        };
        assert_eq!(spinext_core::transform_point(&unit, [-7, 9]), [-7, 9]);
    }

    /// `rasterize.metal` names the area bias itself, since the header's
    /// constant of that name is not the one in use
    /// (`spinext_core::layout::PIECE_AREA_BIAS`): the two are equal, and no
    /// kernel's code reads the header's.
    ///
    /// Mutation checked: `AREA_BIAS` 2046, and `raster_run_sums()` reading
    /// `PIECE_AREA_BIAS`, each fail this test.
    #[test]
    fn the_area_bias_is_the_layouts() {
        let raster = include_str!("rasterize.metal");
        let line = format!(
            "constant uint AREA_BIAS = {}u;",
            spinext_core::layout::PIECE_AREA_BIAS
        );
        assert_eq!(raster.matches(&line).count(), 1, "{line}");
        for source in [
            raster,
            include_str!("composite.metal"),
            include_str!("place.metal"),
            include_str!("flat.metal"),
            include_str!("xform.metal"),
            SCAN_SOURCE,
        ] {
            for line in source.lines() {
                let code = line.split("//").next().unwrap_or_default();
                assert!(!code.contains("PIECE_AREA_BIAS"), "{line}");
            }
        }
    }
}
