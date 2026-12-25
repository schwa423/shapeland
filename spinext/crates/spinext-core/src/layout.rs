// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The binary layouts of the buffers that cross a stage boundary in a GPU
//! implementation (design/006, "Layouts: one source").
//!
//! Each buffer element is either a `#[repr(C)]` struct of 32-bit words or
//! a packed integer of named bit fields. Every struct comes with a
//! [`StructLayout`] that lists its fields in declaration order with the
//! offsets the Rust compiler gives them, and every packed integer is a
//! [`PackedLayout`] of shifts and widths. A backend generates its shading
//! language's declarations from [`STRUCTS`], [`BATCH_STRUCTS`], [`PACKED`]
//! and [`CONSTANTS`] and checks them against these numbers.
//!
//! This module is data only: it holds no rasterizing or compositing code.
//! All integers are little-endian.
//!
//! | Buffer | Element |
//! |---|---|
//! | segments | [`Segment`] |
//! | piece keys A, B | `u64`, [`PIECE_KEY`] or [`BatchPieceKey`] |
//! | batch fills | [`BatchFill`] |
//! | batch items (cell runs) | [`BatchItem`] |
//! | raster pool: entries | [`Entry`] |
//! | raster pool: row starts | `u32`, relative to the raster's first entry |
//! | raster pool: state | [`PoolState`] |
//! | raster headers | [`RasterHeader`] |
//! | instance table | [`InstanceRow`] |
//! | group table | [`GroupRow`] |
//! | damage bitmask | `u32` words, bit [`damage_bit`] of a tile |
//! | damaged tiles | `u32`, [`TILE`] |
//! | place items | [`PlaceItem`] |
//! | keys A, B | `u64`, [`KEY`] or [`FrameKey`] |
//! | records | [`RecordHead`] then T of [`RecordRow`] |
//! | counts | `u32` words, [`COUNT_TOTAL`], [`COUNT_ERROR`], [`COUNT_ROWS`] |
//! | tile ranges | [`TileRange`] |
//! | target | `u32` pixels, [`RGBA8`] |
//!
//! [`KEY`] and [`PIECE_KEY`] are design/006's fixed-width keys: the
//! model of design/006's pipeline and the stage hooks that run its stages
//! alone use them. The renderer, and the model's functions for its
//! stages, use the packed forms, [`FrameKey`] and [`BatchPieceKey`],
//! whose field widths are chosen per pass or per batch (design/007). The raster pool holds
//! each raster as an untiled entry list, so that one stored raster
//! serves every tile size and every offset (design/006, Q2).

use core::mem::{align_of, offset_of, size_of};

/// The type of one field of a layout struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scalar {
    /// An unsigned 32-bit integer.
    U32,
    /// A signed 32-bit integer.
    I32,
}

impl Scalar {
    /// The scalar's size and alignment in bytes.
    pub const fn bytes(self) -> usize {
        4
    }
}

/// One field of a layout struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// The field's name, the same in Rust and in generated declarations.
    pub name: &'static str,
    /// The field's offset in bytes, as the Rust compiler lays it out.
    pub offset: usize,
    /// The field's type.
    pub scalar: Scalar,
}

/// A `#[repr(C)]` struct that crosses a stage boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructLayout {
    /// The type's name, the same in Rust and in generated declarations.
    pub name: &'static str,
    /// `size_of` the Rust type.
    pub size: usize,
    /// `align_of` the Rust type.
    pub align: usize,
    /// Every field, in declaration order.
    pub fields: &'static [Field],
}

/// A named range of bits in a packed integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitField {
    /// The field's name.
    pub name: &'static str,
    /// The position of the field's lowest bit.
    pub shift: u32,
    /// The number of bits.
    pub width: u32,
}

impl BitField {
    /// The field's mask after shifting down: `width` low bits set.
    pub const fn mask(self) -> u64 {
        if self.width >= 64 {
            u64::MAX
        } else {
            (1 << self.width) - 1
        }
    }

    /// The field's value in `word`.
    pub const fn get(self, word: u64) -> u64 {
        (word >> self.shift) & self.mask()
    }

    /// `value` moved to the field's position. Bits of `value` above the
    /// field's width are dropped.
    pub const fn put(self, value: u64) -> u64 {
        (value & self.mask()) << self.shift
    }
}

/// An integer made of bit fields. Bits no field names are zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedLayout {
    /// The integer's name, a prefix of its generated constants.
    pub name: &'static str,
    /// The integer's width in bits: 32 or 64.
    pub bits: u32,
    /// The fields, from the most significant down.
    pub fields: &'static [BitField],
}

impl PackedLayout {
    /// The field named `name`.
    ///
    /// # Panics
    ///
    /// If there is no such field.
    pub const fn field(&self, name: &str) -> BitField {
        let mut i = 0;
        while i < self.fields.len() {
            if str_eq(self.fields[i].name, name) {
                return self.fields[i];
            }
            i += 1;
        }
        panic!("no such bit field");
    }
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// A named unsigned constant that kernels and the CPU share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constant {
    /// The constant's name.
    pub name: &'static str,
    /// Its value, which fits in 32 bits.
    pub value: u32,
}

macro_rules! field {
    ($t:ty, $name:ident, $scalar:ident) => {
        Field {
            name: stringify!($name),
            offset: offset_of!($t, $name),
            scalar: Scalar::$scalar,
        }
    };
}

macro_rules! layout {
    ($t:ident, [$($name:ident: $scalar:ident),* $(,)?]) => {
        impl $t {
            /// This type's layout, its fields in declaration order.
            pub const LAYOUT: StructLayout = StructLayout {
                name: stringify!($t),
                size: size_of::<$t>(),
                align: align_of::<$t>(),
                fields: &[$(field!($t, $name, $scalar)),*],
            };
        }
    };
}

/// A prepared segment (R20, R21), in subpixels: the rasterize stage's
/// input. 16 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Segment {
    /// Start x.
    pub x0: i32,
    /// Start y.
    pub y0: i32,
    /// End x.
    pub x1: i32,
    /// End y.
    pub y1: i32,
}
layout!(Segment, [x0: I32, y0: I32, x1: I32, y1: I32]);

/// One entry of a stored raster: the summed cover and area of the pixel
/// (`i`, row) and the running cover sum of its row up to and including
/// it. 16 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Entry {
    /// The pixel's column.
    pub i: i32,
    /// The pixel's summed cover.
    pub cover: i32,
    /// The pixel's summed area.
    pub area: i32,
    /// The sum of the covers of this entry and every entry left of it in
    /// its row.
    pub prefix: i32,
}
layout!(Entry, [i: I32, cover: I32, area: I32, prefix: I32]);

/// Where a stored raster lies in the raster pool, and its extent. 32
/// bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RasterHeader {
    /// The raster's first entry in the pool.
    pub entry_base: u32,
    /// The raster's first row start in the pool.
    pub row_base: u32,
    /// The raster's first row.
    pub j0: i32,
    /// The number of rows; the raster has `rows + 1` row starts.
    pub rows: u32,
    /// The leftmost column of its entries.
    pub i0: i32,
    /// The rightmost column of its entries, inclusive.
    pub i1: i32,
    /// [`RULE_NON_ZERO`] or [`RULE_EVEN_ODD`].
    pub rule: u32,
    /// 1 when some row's covers do not sum to zero, else 0.
    pub open: u32,
}
layout!(
    RasterHeader,
    [
        entry_base: U32,
        row_base: U32,
        j0: I32,
        rows: U32,
        i0: I32,
        i1: I32,
        rule: U32,
        open: U32,
    ]
);

/// One instance of the frame (R12), as the per-render stages read it. 48
/// bytes, the last two words reserved and zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct InstanceRow {
    /// The index of its raster's header.
    pub header: u32,
    /// Offset x in pixels.
    pub dx: i32,
    /// Offset y in pixels.
    pub dy: i32,
    /// Its colour, packed as [`RGBA8`].
    pub color: u32,
    /// Its opacity, 0 to 255.
    pub opacity: u32,
    /// Clip rectangle left, inclusive.
    pub clip_x0: i32,
    /// Clip rectangle top, inclusive.
    pub clip_y0: i32,
    /// Clip rectangle right, exclusive.
    pub clip_x1: i32,
    /// Clip rectangle bottom, exclusive.
    pub clip_y1: i32,
    /// Its group's index.
    pub group: u32,
    /// Reserved, zero.
    pub reserved0: u32,
    /// Reserved, zero.
    pub reserved1: u32,
}
layout!(
    InstanceRow,
    [
        header: U32,
        dx: I32,
        dy: I32,
        color: U32,
        opacity: U32,
        clip_x0: I32,
        clip_y0: I32,
        clip_x1: I32,
        clip_y1: I32,
        group: U32,
        reserved0: U32,
        reserved1: U32,
    ]
);

/// One group of the frame (R13); row 0 is the root. 32 bytes, the last
/// word reserved and zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct GroupRow {
    /// The parent group's index (the root's is 0).
    pub parent: u32,
    /// Its opacity, 0 to 255.
    pub opacity: u32,
    /// Its depth: the root's is 0.
    pub depth: u32,
    /// The lowest instance index whose chain contains it.
    pub first_instance: u32,
    /// Its clip raster's header index, or [`NO_CLIP`].
    pub clip_header: u32,
    /// Its clip's offset x in pixels.
    pub clip_dx: i32,
    /// Its clip's offset y in pixels.
    pub clip_dy: i32,
    /// Reserved, zero.
    pub reserved0: u32,
}
layout!(
    GroupRow,
    [
        parent: U32,
        opacity: U32,
        depth: U32,
        first_instance: U32,
        clip_header: U32,
        clip_dx: I32,
        clip_dy: I32,
        reserved0: U32,
    ]
);

/// One instance, or one clipped group with at least one instance, and the
/// tiles where it may have keys. 32 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct PlaceItem {
    /// The instance or group, packed as [`WHO`] with its edge bit zero.
    pub who: u32,
    /// The index of the raster header it places.
    pub header: u32,
    /// The instance index its keys carry in [`KEY`]'s `k`: the instance's
    /// own, or the group's first instance.
    pub k: u32,
    /// The exclusive prefix of the items' tile counts: the first
    /// candidate of this item.
    pub prefix: u32,
    /// Leftmost tile column, inclusive.
    pub tx0: u32,
    /// Top tile row, inclusive.
    pub ty0: u32,
    /// Right tile column, exclusive.
    pub tx1: u32,
    /// Bottom tile row, exclusive.
    pub ty1: u32,
}
layout!(
    PlaceItem,
    [
        who: U32,
        header: U32,
        k: U32,
        prefix: U32,
        tx0: U32,
        ty0: U32,
        tx1: U32,
        ty1: U32,
    ]
);

/// The first word of a record. A record is this, then T of [`RecordRow`];
/// [`record_words`] gives its length. 4 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RecordHead {
    /// The key's instance or group, packed as [`WHO`].
    pub who: u32,
}
layout!(RecordHead, [who: U32]);

/// One of a record's T rows. 12 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RecordRow {
    /// The index in the raster pool of the row's first entry in the tile.
    pub first: u32,
    /// The number of the row's entries in the tile.
    pub n: u32,
    /// The sum of the row's covers left of the tile.
    pub carry: i32,
}
layout!(RecordRow, [first: U32, n: U32, carry: I32]);

/// The mark of a *solid* record (design/007, "The opaque skip"), in its
/// row 0's `first`: place writes `RECORD_SOLID | k0` there, in place of
/// the pool index, when the key is solid in its tile, where `k0`
/// ([`RECORD_SOLID_START`]'s bits) is the instance index at which the
/// tile's range may start: the first instance of the outermost group
/// with a clip on the key's chain, whose clip key composite still needs,
/// or the key's own instance when its chain has no group with a clip.
/// Segment reads it to move the tile's range start up to the first key
/// of the range whose instance index is `k0` (a clip key sorts before
/// the instance keys of its index), at or before the last solid key.
///
/// The word is free in a solid record: a solid key has no entry in any
/// row of its tile on the surface, so every such row has `n` 0 and its
/// `first` is never read, and row 0 is always on the surface. No other
/// record has the bit, since a pool index is below the pool's entry
/// count, which is below 2^31. A record's other words, and every word of
/// a record that is not solid, are as place writes them without the
/// mark.
pub const RECORD_SOLID: u32 = 1 << 31;

/// The bits of a solid record's row 0 `first` below [`RECORD_SOLID`]
/// that hold `k0`, an instance index (below 2^20, `MAX_INSTANCES`).
pub const RECORD_SOLID_START: u32 = RECORD_SOLID - 1;

/// The keys of one tile in the sorted keys: `start..end`. 8 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TileRange {
    /// The first key, inclusive.
    pub start: u32,
    /// The last key, exclusive.
    pub end: u32,
}
layout!(TileRange, [start: U32, end: U32]);

/// Every layout struct.
pub const STRUCTS: &[StructLayout] = &[
    Segment::LAYOUT,
    Entry::LAYOUT,
    RasterHeader::LAYOUT,
    InstanceRow::LAYOUT,
    GroupRow::LAYOUT,
    PlaceItem::LAYOUT,
    RecordHead::LAYOUT,
    RecordRow::LAYOUT,
    TileRange::LAYOUT,
];

/// A key of the place stage, sorted on bits [`KEY_SORT_LO`] to 63 so that
/// a tile's keys come in z-order with a group's clip key first.
pub const KEY: PackedLayout = PackedLayout {
    name: "KEY",
    bits: 64,
    fields: &[
        BitField {
            name: "ty",
            shift: 53,
            width: 11,
        },
        BitField {
            name: "tx",
            shift: 42,
            width: 11,
        },
        BitField {
            name: "k",
            shift: 22,
            width: 20,
        },
        BitField {
            name: "slot",
            shift: 21,
            width: 1,
        },
        BitField {
            name: "record",
            shift: 0,
            width: 21,
        },
    ],
};

/// A piece of the rasterize stage, sorted on bits [`PIECE_SORT_LO`] to 63
/// so that a pixel's pieces are adjacent, rows in order. Each field holds
/// its value plus a bias: [`PIECE_XY_BIAS`], [`PIECE_COVER_BIAS`],
/// [`PIECE_AREA_BIAS`]. Bits 19 to 29 are zero.
pub const PIECE_KEY: PackedLayout = PackedLayout {
    name: "PIECE_KEY",
    bits: 64,
    fields: &[
        BitField {
            name: "py",
            shift: 47,
            width: 17,
        },
        BitField {
            name: "px",
            shift: 30,
            width: 17,
        },
        BitField {
            name: "cover",
            shift: 12,
            width: 7,
        },
        BitField {
            name: "area",
            shift: 0,
            width: 12,
        },
    ],
};

/// A damaged tile: its row and column.
pub const TILE: PackedLayout = PackedLayout {
    name: "TILE",
    bits: 32,
    fields: &[
        BitField {
            name: "ty",
            shift: 16,
            width: 16,
        },
        BitField {
            name: "tx",
            shift: 0,
            width: 16,
        },
    ],
};

/// [`TILE`]'s `ty` field.
pub const TILE_TY: BitField = TILE.field("ty");
/// [`TILE`]'s `tx` field.
pub const TILE_TX: BitField = TILE.field("tx");

/// Whose key: a group's clip key (`clip` set, `index` a group), or an
/// instance key (`index` an instance), with `edge` set for an edge key.
pub const WHO: PackedLayout = PackedLayout {
    name: "WHO",
    bits: 32,
    fields: &[
        BitField {
            name: "clip",
            shift: 31,
            width: 1,
        },
        BitField {
            name: "edge",
            shift: 30,
            width: 1,
        },
        BitField {
            name: "index",
            shift: 0,
            width: 30,
        },
    ],
};

/// [`WHO`]'s `clip` field.
pub const WHO_CLIP: BitField = WHO.field("clip");
/// [`WHO`]'s `edge` field.
pub const WHO_EDGE: BitField = WHO.field("edge");
/// [`WHO`]'s `index` field.
pub const WHO_INDEX: BitField = WHO.field("index");

/// A colour or a target pixel, its bytes in memory r, g, b, a (R6).
pub const RGBA8: PackedLayout = PackedLayout {
    name: "RGBA8",
    bits: 32,
    fields: &[
        BitField {
            name: "a",
            shift: 24,
            width: 8,
        },
        BitField {
            name: "b",
            shift: 16,
            width: 8,
        },
        BitField {
            name: "g",
            shift: 8,
            width: 8,
        },
        BitField {
            name: "r",
            shift: 0,
            width: 8,
        },
    ],
};

/// Every packed integer.
pub const PACKED: &[PackedLayout] = &[KEY, PIECE_KEY, TILE, WHO, RGBA8];

/// The lowest sorted bit of a [`KEY`].
pub const KEY_SORT_LO: u32 = 21;
/// The lowest sorted bit of a [`PIECE_KEY`].
pub const PIECE_SORT_LO: u32 = 30;
/// Added to a piece's pixel column and row.
pub const PIECE_XY_BIAS: u32 = 1 << 15;
/// Added to a piece's cover (R26: |cover| ≤ 32).
pub const PIECE_COVER_BIAS: u32 = 32;
/// Added to a piece's area (R26: |area| ≤ 2047), so that it fills the
/// field's 12 bits but for one value: 0 to 4094.
pub const PIECE_AREA_BIAS: u32 = 2047;
/// The value the kernels' shared header gives the name `PIECE_AREA_BIAS`.
/// No kernel reads it: only the rasterize kernels hold piece keys, and
/// `rasterize.metal` names [`PIECE_AREA_BIAS`] itself (`AREA_BIAS`, which
/// a test of `spinext-metal` compares with it). The header is part of the
/// source of every kernel file, whose hashes are stored, so its line stays
/// until those change for a reason of their own.
const HEADER_AREA_BIAS: u32 = 2016;
/// [`KEY`]'s `slot` for a group's clip key.
pub const SLOT_CLIP: u32 = 0;
/// [`KEY`]'s `slot` for an instance key.
pub const SLOT_INSTANCE: u32 = 1;
/// [`RasterHeader::rule`] for the non-zero rule.
pub const RULE_NON_ZERO: u32 = 0;
/// [`RasterHeader::rule`] for the even-odd rule.
pub const RULE_EVEN_ODD: u32 = 1;
/// [`GroupRow::clip_header`] of a group without a clip.
pub const NO_CLIP: u32 = u32::MAX;
/// The counts buffer's word holding the true number of keys a pass
/// placed, which may exceed the capacity.
pub const COUNT_TOTAL: u32 = 0;
/// The counts buffer's word a kernel sets non-zero on an internal error,
/// such as a stack push beyond [`MAX_LEVELS`].
pub const COUNT_ERROR: u32 = 1;
/// The counts buffer's first per-tile-row word: tile row `ty` of the
/// damage box (counted from the box's top) has its keys at
/// `COUNT_ROWS + ty`.
pub const COUNT_ROWS: u32 = 2;
/// The words of a [`RecordHead`].
pub const RECORD_HEAD_WORDS: u32 = 1;
/// The words of a [`RecordRow`].
pub const RECORD_ROW_WORDS: u32 = 3;
/// The most levels of a pixel's stack: the background and one per group
/// of a chain of at most 32 (R7).
pub const MAX_LEVELS: u32 = 33;
/// The most keys of one pass: the record index's range.
pub const MAX_KEY_CAPACITY: u32 = 1 << 21;

/// Every shared constant.
pub const CONSTANTS: &[Constant] = &[
    Constant {
        name: "KEY_SORT_LO",
        value: KEY_SORT_LO,
    },
    Constant {
        name: "PIECE_SORT_LO",
        value: PIECE_SORT_LO,
    },
    Constant {
        name: "PIECE_XY_BIAS",
        value: PIECE_XY_BIAS,
    },
    Constant {
        name: "PIECE_COVER_BIAS",
        value: PIECE_COVER_BIAS,
    },
    Constant {
        name: "PIECE_AREA_BIAS",
        value: HEADER_AREA_BIAS,
    },
    Constant {
        name: "SLOT_CLIP",
        value: SLOT_CLIP,
    },
    Constant {
        name: "SLOT_INSTANCE",
        value: SLOT_INSTANCE,
    },
    Constant {
        name: "RULE_NON_ZERO",
        value: RULE_NON_ZERO,
    },
    Constant {
        name: "RULE_EVEN_ODD",
        value: RULE_EVEN_ODD,
    },
    Constant {
        name: "NO_CLIP",
        value: NO_CLIP,
    },
    Constant {
        name: "COUNT_TOTAL",
        value: COUNT_TOTAL,
    },
    Constant {
        name: "COUNT_ERROR",
        value: COUNT_ERROR,
    },
    Constant {
        name: "COUNT_ROWS",
        value: COUNT_ROWS,
    },
    Constant {
        name: "RECORD_HEAD_WORDS",
        value: RECORD_HEAD_WORDS,
    },
    Constant {
        name: "RECORD_ROW_WORDS",
        value: RECORD_ROW_WORDS,
    },
    Constant {
        name: "MAX_LEVELS",
        value: MAX_LEVELS,
    },
    Constant {
        name: "MAX_KEY_CAPACITY",
        value: MAX_KEY_CAPACITY,
    },
    Constant {
        name: "RECORD_SOLID",
        value: RECORD_SOLID,
    },
    Constant {
        name: "RECORD_SOLID_START",
        value: RECORD_SOLID_START,
    },
    Constant {
        name: "ITEM_CELLS",
        value: ITEM_CELLS,
    },
];

/// The 32-bit words of one record at tile size `tile` (T): 1 + 3·T.
pub const fn record_words(tile: u32) -> u32 {
    RECORD_HEAD_WORDS + RECORD_ROW_WORDS * tile
}

/// The word and bit of the damage bitmask for the tile at (`tx`, `ty`)
/// of a box `box_width` tiles wide, both counted from the box's top-left
/// tile: the tiles are numbered in row-major order and tile n is bit
/// n mod 32 of word n / 32.
pub const fn damage_bit(tx: u32, ty: u32, box_width: u32) -> (u32, u32) {
    let n = ty * box_width + tx;
    (n / 32, n % 32)
}

// ------------------------------------------------------------ batches

/// The bits of a [`BatchPieceKey`] below its sorted part: cover and area,
/// at the shifts and with the biases of [`PIECE_KEY`].
pub const BATCH_PIECE_LOW_BITS: u32 = 19;

/// The most sorted bits of a [`BatchPieceKey`]: its fill, row and column
/// widths together, 64 − [`BATCH_PIECE_LOW_BITS`]. A batch whose widths
/// would exceed it is cut by the caller before its tables are built.
pub const BATCH_PIECE_MAX_BITS: u32 = 64 - BATCH_PIECE_LOW_BITS;

/// One piece of a batch (design/007, "Rasterize: deferred, batched,
/// written into the pool"): the index of its fill in the batch, its row
/// and column relative to the fill's [`BatchFill`] bound, and its cover
/// and area (R26), unbiased.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct BatchPiece {
    /// The fill's index in the batch.
    pub fill: u32,
    /// `py` minus the fill's [`BatchFill::row0`].
    pub row: u32,
    /// `px` minus the fill's [`BatchFill::column0`].
    pub column: u32,
    /// The piece's cover, |cover| ≤ 32.
    pub cover: i32,
    /// The piece's area, |area| ≤ 2047.
    pub area: i32,
}

/// The packed piece key of one batch: a 64-bit integer whose fields have
/// widths that are data, chosen per batch, so that the sort covers only
/// the bits that vary.
///
/// From the most significant bit down: `fill` (`fill_bits` wide), `row`
/// (`row_bits`), `column` (`column_bits`), then zero bits down to bit
/// [`BATCH_PIECE_LOW_BITS`], then cover plus [`PIECE_COVER_BIAS`] in bits
/// 18 to 12 and area plus [`PIECE_AREA_BIAS`] in bits 11 to 0, as in
/// [`PIECE_KEY`]. The sorted part is bits [`BatchPieceKey::lo`] to 63,
/// so that sorting stably on it orders the pieces by (fill, row,
/// column) and keeps each pixel's pieces in emission order. A field of
/// width 0 holds only the value 0 and occupies no bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct BatchPieceKey {
    /// The width of `fill`.
    fill_bits: u32,
    /// The width of `row`.
    row_bits: u32,
    /// The width of `column`.
    column_bits: u32,
}

impl BatchPieceKey {
    /// The key with the given widths.
    ///
    /// # Panics
    ///
    /// If a width exceeds 32 (a [`BatchPiece`]'s fields are 32-bit) or
    /// the widths sum to more than [`BATCH_PIECE_MAX_BITS`].
    pub fn new(fill_bits: u32, row_bits: u32, column_bits: u32) -> Self {
        assert!(
            fill_bits <= 32 && row_bits <= 32 && column_bits <= 32,
            "a batch piece key field is at most 32 bits"
        );
        assert!(
            fill_bits + row_bits + column_bits <= BATCH_PIECE_MAX_BITS,
            "a batch piece key's widths exceed BATCH_PIECE_MAX_BITS"
        );
        Self {
            fill_bits,
            row_bits,
            column_bits,
        }
    }

    /// The width of `fill`.
    pub fn fill_bits(self) -> u32 {
        self.fill_bits
    }

    /// The width of `row`.
    pub fn row_bits(self) -> u32 {
        self.row_bits
    }

    /// The width of `column`.
    pub fn column_bits(self) -> u32 {
        self.column_bits
    }

    /// Whether the widths meet [`BatchPieceKey::new`]'s bounds.
    fn in_bounds(self) -> bool {
        self.fill_bits <= 32
            && self.row_bits <= 32
            && self.column_bits <= 32
            && self.sorted_bits() <= BATCH_PIECE_MAX_BITS
    }

    /// The narrowest key for a batch of `fills` fills whose tallest
    /// [`BatchFill`] bound has `rows` rows and whose widest has `columns`
    /// columns: each width is the number of bits that hold every value
    /// in 0..n, which is 0 when n ≤ 1 and ⌈log₂ n⌉ otherwise. The Glyph
    /// scene's 385 fills of at most 64 rows and 64 columns give 9, 6 and
    /// 6 bits.
    ///
    /// # Panics
    ///
    /// As [`BatchPieceKey::new`].
    pub fn for_batch(fills: u32, rows: u32, columns: u32) -> Self {
        Self::new(bits_for(fills), bits_for(rows), bits_for(columns))
    }

    /// The number of sorted bits: `fill_bits + row_bits + column_bits`.
    pub fn sorted_bits(self) -> u32 {
        self.fill_bits + self.row_bits + self.column_bits
    }

    /// The lowest sorted bit, the sort's `lo`: 64 minus
    /// [`BatchPieceKey::sorted_bits`]. 64 when every width is 0, and then
    /// the sort has nothing to do.
    ///
    /// # Panics
    ///
    /// If the widths do not meet [`BatchPieceKey::new`]'s bounds (a
    /// struct literal of this module), in release builds too.
    pub fn lo(self) -> u32 {
        assert!(
            self.in_bounds(),
            "a BatchPieceKey's widths exceed BatchPieceKey::new's bounds: {self:?}"
        );
        64 - self.sorted_bits()
    }

    /// The `fill`, `row` and `column` fields, in that order.
    fn sorted_fields(self) -> [BitField; 3] {
        let column = BitField {
            name: "column",
            shift: self.lo(),
            width: self.column_bits,
        };
        let row = BitField {
            name: "row",
            shift: column.shift + column.width,
            width: self.row_bits,
        };
        let fill = BitField {
            name: "fill",
            shift: row.shift + row.width,
            width: self.fill_bits,
        };
        [fill, row, column]
    }

    /// `piece` as a key of this layout.
    ///
    /// # Panics
    ///
    /// If `fill`, `row` or `column` does not fit its width, or cover or
    /// area is outside R26's bounds.
    pub fn pack(self, piece: BatchPiece) -> u64 {
        let cover = PIECE_KEY.field("cover");
        let area = PIECE_KEY.field("area");
        assert!(
            piece.cover.unsigned_abs() <= PIECE_COVER_BIAS
                && piece.area.unsigned_abs() <= PIECE_AREA_BIAS,
            "a piece's cover or area is outside R26's bounds"
        );
        let mut key = cover.put((piece.cover + PIECE_COVER_BIAS as i32) as u64)
            | area.put((piece.area + PIECE_AREA_BIAS as i32) as u64);
        let values = [piece.fill, piece.row, piece.column];
        for (field, value) in self.sorted_fields().into_iter().zip(values) {
            assert!(
                u64::from(value) <= field.mask(),
                "a batch piece's {} does not fit its width",
                field.name
            );
            if field.width > 0 {
                key |= field.put(u64::from(value));
            }
        }
        key
    }

    /// The piece `key` holds: the inverse of [`BatchPieceKey::pack`].
    pub fn unpack(self, key: u64) -> BatchPiece {
        let get = |field: BitField| {
            if field.width == 0 {
                0
            } else {
                field.get(key) as u32
            }
        };
        let [fill, row, column] = self.sorted_fields();
        BatchPiece {
            fill: get(fill),
            row: get(row),
            column: get(column),
            cover: PIECE_KEY.field("cover").get(key) as i32 - PIECE_COVER_BIAS as i32,
            area: PIECE_KEY.field("area").get(key) as i32 - PIECE_AREA_BIAS as i32,
        }
    }
}

/// The bits that hold every value in 0..n: 0 when n ≤ 1, else ⌈log₂ n⌉
/// (the widths [`BatchPieceKey::for_batch`] and [`FrameKey::for_frame`]
/// choose).
pub fn bits_for(n: u32) -> u32 {
    if n <= 1 {
        0
    } else {
        32 - (n - 1).leading_zeros()
    }
}

/// One fill of a batch, as the rasterize kernels read it: its bound, where
/// its row table goes and where its header goes. The CPU writes it from
/// the fill's segments. 32 bytes, the last word reserved and zero.
///
/// The bound covers every segment of the fill that is not horizontal
/// (horizontal segments have no pieces, R23): `row0` is the least
/// ⌊y / 32⌋ and the last row the greatest ⌊y / 32⌋ over their end points,
/// and the same for columns with x. Every piece's `py` and `px` lie in it
/// (R24 to R26: a band piece's ends lie within its segment's, and it adds
/// to columns ⌊xl / 32⌋ to ⌊xr / 32⌋ alone). A fill
/// with no such segment has `row0` and `column0` 0, `rows` and `columns`
/// 0, and no pieces.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct BatchFill {
    /// The bound's first pixel row.
    pub row0: i32,
    /// The bound's first pixel column.
    pub column0: i32,
    /// The bound's number of rows.
    pub rows: u32,
    /// The bound's number of columns.
    pub columns: u32,
    /// The fill's first row word, relative to the pool's row end before
    /// the batch: the exclusive prefix, over the batch's fills in order,
    /// of `rows + 1`. The fill's row table (its raster's `rows + 1` row
    /// starts) is written there; the reserved words after it, up to
    /// `rows + 1` in all, each hold the raster's entry count.
    pub row_base: u32,
    /// The index of the raster header the fill's raster is written to.
    pub header: u32,
    /// [`RULE_NON_ZERO`] or [`RULE_EVEN_ODD`].
    pub rule: u32,
    /// Reserved, zero.
    pub reserved0: u32,
}
layout!(
    BatchFill,
    [
        row0: I32,
        column0: I32,
        rows: U32,
        columns: U32,
        row_base: U32,
        header: U32,
        rule: U32,
        reserved0: U32,
    ]
);

/// The raster pool's state, a small buffer the rasterize kernels read and
/// advance: where the next batch's entries and row words go. 8 bytes.
///
/// A batch's entries are appended at `entry_end`, its fills' row words
/// at `row_end`; after the batch, `entry_end` has grown by the batch's
/// entry count and `row_end` by the sum of its fills' `rows + 1`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct PoolState {
    /// The number of entries in the pool: the next entry's index.
    pub entry_end: u32,
    /// The number of row words in the pool: the next row word's index.
    pub row_end: u32,
}
layout!(PoolState, [entry_end: U32, row_end: U32]);

/// The layout structs of the batched rasterize stage (design/007). Each
/// keeps [`STRUCTS`]'s rules: 32-bit words, contiguous, in declaration
/// order. [`RasterHeader`] is unchanged: a batch writes design/006's
/// headers.
pub const BATCH_STRUCTS: &[StructLayout] =
    &[BatchFill::LAYOUT, PoolState::LAYOUT, BatchItem::LAYOUT];

/// B, the most cells of one [`BatchItem`] (design/008): a segment's
/// cells are cut into runs of `ITEM_CELLS` along its major axis, the last
/// run of a segment holding the 1 to `ITEM_CELLS` cells left. An item has
/// at most 2·`ITEM_CELLS` pieces, and may have none (the derivation is at
/// `spinext_metal::model::rasterize::item_pieces()`).
///
/// 8 is chosen, not measured: it bounds one count or emit thread's work
/// to 16 pieces while keeping the item table small, and is open to
/// change on measurement (D-30). Any value must keep the emit kernel's
/// anchored division in 32 bits, which needs
/// (64·`ITEM_CELLS` + 65)·2^21 < 2^31 (the derivation is at
/// `spinext_metal::model::rasterize::anchored_item_points()`), so
/// `ITEM_CELLS` ≤ 14; the assertion below stops the build otherwise.
pub const ITEM_CELLS: u32 = 8;
const _: () = assert!((64 * ITEM_CELLS as u64 + 65) << 21 < 1 << 31);

/// One item of a batch (design/008, "The item table"): a run of at
/// most [`ITEM_CELLS`] consecutive cells of one segment that is not
/// horizontal, the unit of work of one count or emit thread. 8 bytes.
/// The renderer calls these cell runs, to keep them apart from the
/// place items ([`PlaceItem`]) of a frame.
///
/// A segment's **major axis** is y when |y1 − y0| ≥ |x1 − x0|, else x;
/// the multiples of 32 strictly between its end points' major
/// coordinates are its **major lines**, M of them, which cut it into
/// M + 1 **cells**, cell c running from major line c − 1 (or the start)
/// to major line c (or the end), in travel order. The segment's items
/// have `first` 0, B, 2B and so on, ⌈(M + 1) / B⌉ of them, and a
/// horizontal segment has none. The batch's items come in segment
/// order, so their pieces, concatenated, are the segments' pieces in
/// travel order (R24 to R26).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct BatchItem {
    /// The index in the batch of the item's segment.
    pub segment: u32,
    /// The item's first cell: a multiple of [`ITEM_CELLS`] below the
    /// segment's cell count.
    pub first: u32,
}
layout!(BatchItem, [segment: U32, first: U32]);

// --------------------------------------------------------- frame keys

/// The bits of a [`FrameKey`] below its sorted part: the record index,
/// as in [`KEY`].
pub const FRAME_KEY_RECORD_BITS: u32 = 21;

/// The most sorted bits of a [`FrameKey`]: 64 − [`FRAME_KEY_RECORD_BITS`].
/// [`KEY`]'s widths (11 + 11 + 20 + 1) reach it exactly.
pub const FRAME_KEY_MAX_BITS: u32 = 64 - FRAME_KEY_RECORD_BITS;

/// The fields of one key of a pass, unpacked (design/007, "Keys packed
/// into the bits a frame uses"). `ty` and `tx` count from the top-left
/// tile of the pass's damage box; `k`, `slot` and `record` are
/// [`KEY`]'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FrameKeyFields {
    /// Tile row, minus the box's top row.
    pub ty: u32,
    /// Tile column, minus the box's left column.
    pub tx: u32,
    /// Instance index: the instance's own, or a clipped group's first
    /// instance.
    pub k: u32,
    /// [`SLOT_CLIP`] or [`SLOT_INSTANCE`].
    pub slot: u32,
    /// The record index, below 2^[`FRAME_KEY_RECORD_BITS`].
    pub record: u32,
}

/// The packed key of one render pass: [`KEY`]'s sorted fields with
/// widths that are data, chosen per pass, so that the sort covers only
/// the bits that vary.
///
/// From the most significant bit down: `ty` (`row_bits` wide), `tx`
/// (`column_bits`), `k` (`instance_bits`), `slot` (`slot_bits`, 0 or 1),
/// then zero bits down to bit [`FRAME_KEY_RECORD_BITS`], then the record
/// index in bits 20 to 0. The sorted part is bits [`FrameKey::lo`] to
/// 63, so that sorting stably on it orders the keys by (ty, tx, k, slot)
/// as design/006's sort of [`KEY`] does. A field of width 0 occupies no
/// bits: `ty`, `tx` and `k` then hold only 0, and `slot` holds only
/// [`SLOT_INSTANCE`] (a pass without clip keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FrameKey {
    /// The width of `ty`, at most 11.
    row_bits: u32,
    /// The width of `tx`, at most 11.
    column_bits: u32,
    /// The width of `k`, at most 20.
    instance_bits: u32,
    /// The width of `slot`: 0 or 1.
    slot_bits: u32,
}

impl FrameKey {
    /// The key with the given widths.
    ///
    /// # Panics
    ///
    /// If a width exceeds [`KEY`]'s for its field (11, 11, 20 and 1); the
    /// widths then sum to at most [`FRAME_KEY_MAX_BITS`].
    pub fn new(row_bits: u32, column_bits: u32, instance_bits: u32, slot_bits: u32) -> Self {
        let key = Self {
            row_bits,
            column_bits,
            instance_bits,
            slot_bits,
        };
        assert!(key.in_bounds(), "a frame key field is wider than KEY's");
        key
    }

    /// The width of `ty`, at most 11.
    pub fn row_bits(self) -> u32 {
        self.row_bits
    }

    /// The width of `tx`, at most 11.
    pub fn column_bits(self) -> u32 {
        self.column_bits
    }

    /// The width of `k`, at most 20.
    pub fn instance_bits(self) -> u32 {
        self.instance_bits
    }

    /// The width of `slot`: 0 or 1.
    pub fn slot_bits(self) -> u32 {
        self.slot_bits
    }

    /// Whether no width exceeds [`KEY`]'s for its field, as
    /// [`FrameKey::new`] requires.
    fn in_bounds(self) -> bool {
        const TY: u32 = KEY.field("ty").width;
        const TX: u32 = KEY.field("tx").width;
        const K: u32 = KEY.field("k").width;
        const SLOT: u32 = KEY.field("slot").width;
        self.row_bits <= TY
            && self.column_bits <= TX
            && self.instance_bits <= K
            && self.slot_bits <= SLOT
    }

    /// The narrowest key for a pass over a damage box of `box_rows` tile
    /// rows and `box_columns` tile columns, in a frame of `instances`
    /// instances that has clip keys when `clip_group` (some clipped group
    /// has an instance): each of `row_bits`, `column_bits` and
    /// `instance_bits` is the number of bits that hold every value in
    /// 0..n, which is 0 when n ≤ 1 and ⌈log₂ n⌉ otherwise, and
    /// `slot_bits` is 1 exactly when `clip_group`. The Glyph scene at
    /// T16 over the whole surface (50 rows, 80 columns, 2,223 instances)
    /// gives 6, 7 and 12 bits and the slot's.
    ///
    /// # Panics
    ///
    /// As [`FrameKey::new`]: a box over 2048 tiles a side, or over 2^20
    /// instances.
    pub fn for_frame(box_rows: u32, box_columns: u32, instances: u32, clip_group: bool) -> Self {
        Self::new(
            bits_for(box_rows),
            bits_for(box_columns),
            bits_for(instances),
            u32::from(clip_group),
        )
    }

    /// The number of sorted bits: the four widths' sum.
    pub fn sorted_bits(self) -> u32 {
        self.row_bits + self.column_bits + self.instance_bits + self.slot_bits
    }

    /// The lowest sorted bit, the sort's `lo`: 64 minus
    /// [`FrameKey::sorted_bits`]. 64 when every width is 0, and then the
    /// sort has nothing to do.
    ///
    /// # Panics
    ///
    /// If a width exceeds [`FrameKey::new`]'s bounds (a struct literal of
    /// this module), in release builds too.
    pub fn lo(self) -> u32 {
        assert!(
            self.in_bounds(),
            "a FrameKey's widths exceed FrameKey::new's bounds: {self:?}"
        );
        64 - self.sorted_bits()
    }

    /// The radix passes of a sort on bits [`FrameKey::lo`] to 63:
    /// ⌈[`FrameKey::sorted_bits`] / 8⌉.
    pub fn sort_passes(self) -> u32 {
        self.sorted_bits().div_ceil(8)
    }

    /// The lowest bit of the tile: `lo` plus `instance_bits` plus
    /// `slot_bits`. Two keys of a pass have the same tile exactly when
    /// they agree on every bit from it to 63; 64 when `row_bits` and
    /// `column_bits` are both 0 (a box of one tile).
    pub fn tile_lo(self) -> u32 {
        self.lo() + self.instance_bits + self.slot_bits
    }

    /// The `ty`, `tx`, `k` and `slot` fields, in that order.
    fn sorted_fields(self) -> [BitField; 4] {
        let slot = BitField {
            name: "slot",
            shift: self.lo(),
            width: self.slot_bits,
        };
        let k = BitField {
            name: "k",
            shift: slot.shift + slot.width,
            width: self.instance_bits,
        };
        let tx = BitField {
            name: "tx",
            shift: k.shift + k.width,
            width: self.column_bits,
        };
        let ty = BitField {
            name: "ty",
            shift: tx.shift + tx.width,
            width: self.row_bits,
        };
        [ty, tx, k, slot]
    }

    /// `fields` as a key of this layout.
    ///
    /// # Panics
    ///
    /// If `ty`, `tx` or `k` does not fit its width, `slot` is neither
    /// [`SLOT_CLIP`] nor [`SLOT_INSTANCE`] or is [`SLOT_CLIP`] at
    /// `slot_bits` 0, or `record` is not below 2^[`FRAME_KEY_RECORD_BITS`].
    pub fn pack(self, fields: FrameKeyFields) -> u64 {
        assert!(
            fields.slot == SLOT_CLIP || fields.slot == SLOT_INSTANCE,
            "a frame key's slot is neither SLOT_CLIP nor SLOT_INSTANCE"
        );
        assert!(
            self.slot_bits == 1 || fields.slot == SLOT_INSTANCE,
            "a clip key in a frame key without a slot bit"
        );
        assert!(
            fields.record < 1 << FRAME_KEY_RECORD_BITS,
            "a frame key's record does not fit its width"
        );
        let mut key = u64::from(fields.record);
        let values = [fields.ty, fields.tx, fields.k, fields.slot];
        for (field, value) in self.sorted_fields().into_iter().zip(values) {
            if field.width == 0 {
                assert!(
                    value == 0 || field.name == "slot",
                    "a frame key's {} does not fit its width",
                    field.name
                );
                continue;
            }
            assert!(
                u64::from(value) <= field.mask(),
                "a frame key's {} does not fit its width",
                field.name
            );
            key |= field.put(u64::from(value));
        }
        key
    }

    /// The fields `key` holds: the inverse of [`FrameKey::pack`].
    pub fn unpack(self, key: u64) -> FrameKeyFields {
        let get = |field: BitField| {
            if field.width == 0 {
                0
            } else {
                field.get(key) as u32
            }
        };
        let [ty, tx, k, slot] = self.sorted_fields();
        FrameKeyFields {
            ty: get(ty),
            tx: get(tx),
            k: get(k),
            slot: if self.slot_bits == 0 {
                SLOT_INSTANCE
            } else {
                get(slot)
            },
            record: (key & ((1 << FRAME_KEY_RECORD_BITS) - 1)) as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_fields_are_contiguous_words_in_declaration_order() {
        for s in STRUCTS {
            let mut offset = 0;
            for f in s.fields {
                assert_eq!(f.offset, offset, "{}.{}", s.name, f.name);
                offset += f.scalar.bytes();
            }
            assert_eq!(s.size, offset, "{} size", s.name);
            assert_eq!(s.align, 4, "{} align", s.name);
        }
    }

    #[test]
    fn sizes_match_the_design() {
        let sizes = [
            (Segment::LAYOUT, 16),
            (Entry::LAYOUT, 16),
            (RasterHeader::LAYOUT, 32),
            (InstanceRow::LAYOUT, 48),
            (GroupRow::LAYOUT, 32),
            (PlaceItem::LAYOUT, 32),
            (RecordHead::LAYOUT, 4),
            (RecordRow::LAYOUT, 12),
            (TileRange::LAYOUT, 8),
        ];
        for (layout, size) in sizes {
            assert_eq!(layout.size, size, "{}", layout.name);
        }
        assert_eq!(record_words(16) * 4, 4 + 12 * 16);
    }

    #[test]
    fn packed_fields_fit_and_do_not_overlap() {
        for p in PACKED {
            let mut used = 0u64;
            let mut last_shift = p.bits;
            for f in p.fields {
                assert!(
                    f.width > 0 && f.shift + f.width <= p.bits,
                    "{}.{}",
                    p.name,
                    f.name
                );
                assert!(f.shift < last_shift, "{}.{} out of order", p.name, f.name);
                last_shift = f.shift;
                let bits = f.mask() << f.shift;
                assert_eq!(used & bits, 0, "{}.{} overlaps", p.name, f.name);
                used |= bits;
            }
        }
    }

    #[test]
    fn key_fields_hold_their_ranges() {
        use crate::limits::{MAX_INSTANCES, MAX_SURFACE_DIMENSION};
        let tiles = u64::from(MAX_SURFACE_DIMENSION / 4);
        assert!(KEY.field("ty").mask() >= tiles - 1);
        assert!(KEY.field("tx").mask() >= tiles - 1);
        assert!(KEY.field("k").mask() >= MAX_INSTANCES as u64 - 1);
        assert_eq!(KEY.field("slot").shift, KEY_SORT_LO);
        assert_eq!(KEY.field("record").mask() + 1, u64::from(MAX_KEY_CAPACITY));
        assert_eq!(PIECE_KEY.field("px").shift, PIECE_SORT_LO);
        assert!(PIECE_KEY.field("cover").mask() >= u64::from(2 * PIECE_COVER_BIAS));
        assert!(PIECE_KEY.field("area").mask() >= u64::from(2 * PIECE_AREA_BIAS));
        assert!(PIECE_KEY.field("px").mask() >= u64::from(2 * PIECE_XY_BIAS));
        let key = KEY.field("ty").put(5) | KEY.field("record").put(7);
        assert_eq!(KEY.field("ty").get(key), 5);
        assert_eq!(KEY.field("record").get(key), 7);
    }

    /// A `FrameKey` literal one bit past `new`'s bound for `ty` panics
    /// in `lo`, naming the type.
    ///
    /// Mutation checked: with `FrameKey::lo`'s assert removed, `lo`
    /// returns 52 and the test fails ("test did not panic as expected").
    #[test]
    #[should_panic(expected = "a FrameKey's widths exceed FrameKey::new's bounds")]
    fn a_frame_key_literal_past_the_bounds_panics_in_lo() {
        let key = FrameKey {
            row_bits: KEY.field("ty").width + 1,
            ..FrameKey::default()
        };
        key.lo();
    }

    /// A `BatchPieceKey` literal whose widths are each 32 but sum past
    /// `BATCH_PIECE_MAX_BITS` panics in `lo`, naming the type.
    ///
    /// Mutation checked: with `BatchPieceKey::lo`'s assert removed, the
    /// subtraction overflows instead (a panic with another message in a
    /// debug build, none in release), and the test fails.
    #[test]
    #[should_panic(expected = "a BatchPieceKey's widths exceed BatchPieceKey::new's bounds")]
    fn a_batch_piece_key_literal_past_the_bounds_panics_in_lo() {
        let key = BatchPieceKey {
            fill_bits: 32,
            row_bits: 32,
            column_bits: 32,
        };
        key.lo();
    }

    /// A `FrameKey` literal one bit past exactly one of `new`'s bounds
    /// panics in `lo`, for each of the four widths; one at every bound
    /// does not.
    ///
    /// Mutation checked: deleting the column, the instance or the slot
    /// clause of `FrameKey::in_bounds()` (one at a time) fails this test.
    #[test]
    fn a_frame_key_literal_past_each_bound_panics_in_lo() {
        let at = FrameKey {
            row_bits: KEY.field("ty").width,
            column_bits: KEY.field("tx").width,
            instance_bits: KEY.field("k").width,
            slot_bits: KEY.field("slot").width,
        };
        let past = [
            FrameKey {
                row_bits: at.row_bits + 1,
                ..at
            },
            FrameKey {
                column_bits: at.column_bits + 1,
                ..at
            },
            FrameKey {
                instance_bits: at.instance_bits + 1,
                ..at
            },
            FrameKey {
                slot_bits: at.slot_bits + 1,
                ..at
            },
        ];
        for key in past {
            assert!(
                std::panic::catch_unwind(|| key.lo()).is_err(),
                "{key:?} is past a bound"
            );
        }
        assert_eq!(at.lo(), 64 - at.sorted_bits());
    }

    /// A `BatchPieceKey` literal with one width at 33 and the others 0
    /// (the sum within `BATCH_PIECE_MAX_BITS`) panics in `lo`, for each
    /// of the three widths, and so does one with each width within 32
    /// and the sum one past `BATCH_PIECE_MAX_BITS`; literals with a width
    /// at 32 and the sum at `BATCH_PIECE_MAX_BITS` do not.
    ///
    /// Mutation checked: deleting the fill, the row or the column clause
    /// of `BatchPieceKey::in_bounds()` (one at a time) fails this test,
    /// and so does `self.sorted_bits() <= BATCH_PIECE_MAX_BITS + 1` in
    /// it.
    #[test]
    fn a_batch_piece_key_literal_past_each_width_panics_in_lo() {
        let none = BatchPieceKey {
            fill_bits: 0,
            row_bits: 0,
            column_bits: 0,
        };
        let past = [
            BatchPieceKey {
                fill_bits: 33,
                ..none
            },
            BatchPieceKey {
                row_bits: 33,
                ..none
            },
            BatchPieceKey {
                column_bits: 33,
                ..none
            },
            BatchPieceKey {
                fill_bits: 32,
                row_bits: BATCH_PIECE_MAX_BITS - 31,
                column_bits: 0,
            },
        ];
        for key in past {
            assert!(
                std::panic::catch_unwind(|| key.lo()).is_err(),
                "{key:?} is past a bound"
            );
        }
        let rest = BATCH_PIECE_MAX_BITS - 32;
        let at = [
            BatchPieceKey {
                fill_bits: 32,
                row_bits: rest,
                column_bits: 0,
            },
            BatchPieceKey {
                fill_bits: 0,
                row_bits: 32,
                column_bits: rest,
            },
            BatchPieceKey {
                fill_bits: rest,
                row_bits: 0,
                column_bits: 32,
            },
        ];
        for key in at {
            assert_eq!(key.lo(), 64 - BATCH_PIECE_MAX_BITS, "{key:?}");
        }
    }

    /// A `FrameKey` built by `new()` with pairwise distinct widths gives
    /// back each width from the getter of its field.
    ///
    /// Mutation checked: `FrameKey::slot_bits()` returning
    /// `instance_bits` fails this test.
    #[test]
    fn frame_key_getters_return_the_widths_given() {
        let key = FrameKey::new(4, 6, 9, 1);
        assert_eq!(
            (
                key.row_bits(),
                key.column_bits(),
                key.instance_bits(),
                key.slot_bits()
            ),
            (4, 6, 9, 1),
            "{key:?}"
        );
    }

    /// A `BatchPieceKey` built by `new()` with pairwise distinct widths
    /// gives back each width from the getter of its field.
    ///
    /// Mutation checked: `BatchPieceKey::fill_bits()` returning
    /// `row_bits` fails this test.
    #[test]
    fn batch_piece_key_getters_return_the_widths_given() {
        let key = BatchPieceKey::new(3, 5, 7);
        assert_eq!(
            (key.fill_bits(), key.row_bits(), key.column_bits()),
            (3, 5, 7),
            "{key:?}"
        );
    }
}
