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
//! language's declarations from [`STRUCTS`], [`PACKED`] and [`CONSTANTS`]
//! and checks them against these numbers.
//!
//! This module is data only: it holds no rasterizing or compositing code.
//! All integers are little-endian.
//!
//! | Buffer | Element |
//! |---|---|
//! | segments | [`Segment`] |
//! | piece keys A, B | `u64`, [`PIECE_KEY`] |
//! | raster pool: entries | [`Entry`] |
//! | raster pool: row starts | `u32`, relative to the raster's first entry |
//! | raster headers | [`RasterHeader`] |
//! | instance table | [`InstanceRow`] |
//! | group table | [`GroupRow`] |
//! | damage bitmask | `u32` words, bit [`damage_bit`] of a tile |
//! | damaged tiles | `u32`, [`TILE`] |
//! | place items | [`PlaceItem`] |
//! | keys A, B | `u64`, [`KEY`] |
//! | records | [`RecordHead`] then T of [`RecordRow`] |
//! | counts | `u32` words, [`COUNT_TOTAL`], [`COUNT_ERROR`], [`COUNT_ROWS`] |
//! | tile ranges | [`TileRange`] |
//! | target | `u32` pixels, [`RGBA8`] |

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
/// Added to a piece's area (R26: |area| ≤ 2016).
pub const PIECE_AREA_BIAS: u32 = 2016;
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
        value: PIECE_AREA_BIAS,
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
}
