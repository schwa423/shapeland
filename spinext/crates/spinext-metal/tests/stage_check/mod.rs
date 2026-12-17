// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The per-stage check (design/006, "Testing plan", "Per-stage
//! equality"): small scenes run through the staged model's stage
//! functions, and a byte comparison of two sets of stage output buffers
//! that names the buffer, the first differing element and its field from
//! the `layout` tables.
//!
//! [`Staged::run`] runs the model's public stage functions (rasterize,
//! the raster pool, frame tables, damage, place items, place, sort,
//! segment, composite) one after another and keeps every buffer, so a
//! GPU stage can be fed the model's input to that stage and its output
//! compared with the model's. `stage_checks.rs` shows that these buffers
//! are the ones `ModelRenderer`'s accessors return, and that [`compare`]
//! catches and names the faults a broken stage makes.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use core::fmt;

use spinext_core::layout::{
    Entry, PIECE_KEY, PackedLayout, PlaceItem, RGBA8, RasterHeader, Scalar, StructLayout, TILE,
    TileRange, WHO, record_words,
};
use spinext_core::{
    Color, Error, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, RasterValue,
    Rect, Renderer, Segment, SurfaceSize, Target, TileSize,
};
use spinext_metal::model::ModelRenderer;
use spinext_metal::model::band::{self, Band};
use spinext_metal::model::composite::{self, CompositeInputs, Rgba8};
use spinext_metal::model::place::{self, Damage, FrameTables, Placed};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::rasterize::{self, RasterBuffers};
use spinext_metal::model::sort;
use spinext_testkit::generate::Sequence;
use spinext_testkit::play::{DamageMode, Reuse, play};

// ------------------------------------------------------------- buffers

/// How a buffer's words are read: what an element is and how its fields
/// are named.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// One `layout` struct per element, its fields as 32-bit words in the
    /// layout's declaration order.
    Struct(StructLayout),
    /// One packed integer per element.
    Packed(PackedLayout),
    /// 32-bit words, each one element with the field named here.
    Words(&'static str),
    /// Records at tile size T: a `RecordHead` (its `who` a `WHO` word),
    /// then T `RecordRow`s.
    Records(u32),
    /// The counts buffer: total, error word, then one word per tile row
    /// of the box.
    Counts,
    /// `RGBA8` pixels of a surface this many pixels wide.
    Pixels(u32),
}

/// One stage output buffer, by name, as words: 32-bit words zero-extended
/// except for 64-bit packed integers.
#[derive(Clone, Debug)]
pub struct Buffer {
    /// The buffer's name, as design/006's layout table names it.
    pub name: &'static str,
    /// How its words are read.
    pub kind: Kind,
    /// Its words.
    pub words: Vec<u64>,
}

impl Buffer {
    fn words32(name: &'static str, kind: Kind, words: &[u32]) -> Self {
        Self {
            name,
            kind,
            words: words.iter().map(|&w| u64::from(w)).collect(),
        }
    }

    /// The words of `elements`, each a `layout` struct whose fields `get`
    /// reads by name, in the layout's field order.
    fn structs<T>(
        name: &'static str,
        layout: StructLayout,
        elements: &[T],
        get: impl Fn(&T, &str) -> u32,
    ) -> Self {
        assert_eq!(
            layout.size,
            4 * layout.fields.len(),
            "{}: every field a 32-bit word",
            layout.name
        );
        let mut words = Vec::with_capacity(elements.len() * layout.fields.len());
        for e in elements {
            for f in layout.fields {
                words.push(u64::from(get(e, f.name)));
            }
        }
        Self {
            name,
            kind: Kind::Struct(layout),
            words,
        }
    }

    /// Words per element.
    fn stride(&self) -> usize {
        match self.kind {
            Kind::Struct(l) => l.fields.len(),
            Kind::Records(t) => record_words(t) as usize,
            _ => 1,
        }
    }

    /// The elements, which is the length a comparison reports.
    fn elements(&self) -> usize {
        self.words.len().div_ceil(self.stride())
    }
}

fn entry_field(e: &Entry, f: &str) -> u32 {
    match f {
        "i" => e.i as u32,
        "cover" => e.cover as u32,
        "area" => e.area as u32,
        "prefix" => e.prefix as u32,
        _ => panic!("Entry has no field {f}"),
    }
}

fn header_field(h: &RasterHeader, f: &str) -> u32 {
    match f {
        "entry_base" => h.entry_base,
        "row_base" => h.row_base,
        "j0" => h.j0 as u32,
        "rows" => h.rows,
        "i0" => h.i0 as u32,
        "i1" => h.i1 as u32,
        "rule" => h.rule,
        "open" => h.open,
        _ => panic!("RasterHeader has no field {f}"),
    }
}

fn range_field(r: &TileRange, f: &str) -> u32 {
    match f {
        "start" => r.start,
        "end" => r.end,
        _ => panic!("TileRange has no field {f}"),
    }
}

/// The rasterize stage's output buffers: the piece buffer after emit and
/// after the sort, the entry list, the row table and the header.
pub fn rasterize_buffers(
    pieces: &[u64],
    sorted_pieces: &[u64],
    raster: &RasterBuffers,
) -> Vec<Buffer> {
    vec![
        Buffer {
            name: "pieces",
            kind: Kind::Packed(PIECE_KEY),
            words: pieces.to_vec(),
        },
        Buffer {
            name: "sorted pieces",
            kind: Kind::Packed(PIECE_KEY),
            words: sorted_pieces.to_vec(),
        },
        Buffer::structs("entries", Entry::LAYOUT, &raster.entries, entry_field),
        Buffer::words32("row starts", Kind::Words("start"), &raster.row_starts),
        Buffer::structs(
            "raster header",
            RasterHeader::LAYOUT,
            &[raster.header],
            header_field,
        ),
    ]
}

/// The place stage's output buffers at tile size `tile`: keys, records,
/// counts.
pub fn place_buffers(placed: &Placed, tile: TileSize) -> Vec<Buffer> {
    vec![
        Buffer {
            name: "keys",
            kind: Kind::Packed(spinext_core::layout::KEY),
            words: placed.keys.clone(),
        },
        Buffer::words32("records", Kind::Records(tile.pixels()), &placed.records),
        Buffer::words32("counts", Kind::Counts, &placed.counts),
    ]
}

/// The sort stage's output buffer.
pub fn sort_buffers(sorted: &[u64]) -> Vec<Buffer> {
    vec![Buffer {
        name: "sorted keys",
        kind: Kind::Packed(spinext_core::layout::KEY),
        words: sorted.to_vec(),
    }]
}

/// The segment kernel's output buffer.
pub fn segment_buffers(ranges: &[TileRange]) -> Vec<Buffer> {
    vec![Buffer::structs(
        "tile ranges",
        TileRange::LAYOUT,
        ranges,
        range_field,
    )]
}

/// The composite kernel's output buffers: the whole target buffer (`width`
/// pixels wide) and the counts buffer, whose error word composite sets.
pub fn composite_buffers(target: &[u32], counts: &[u32], width: u32) -> Vec<Buffer> {
    vec![
        Buffer::words32("target", Kind::Pixels(width), target),
        Buffer::words32("counts", Kind::Counts, counts),
    ]
}

// ---------------------------------------------------------- comparison

/// The first difference between two sets of buffers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// The buffer's name.
    pub buffer: &'static str,
    /// The element: an index into the buffer's elements (a struct, a
    /// packed integer, a record, a word, a pixel).
    pub element: usize,
    /// The element's field, from the `layout` tables, or `length` when
    /// the buffers agree up to the shorter one's end.
    pub field: String,
    /// What the element is, in words (a pixel's coordinates, a counts
    /// word's meaning); empty if nothing more.
    pub at: String,
    /// The value under test, or its length.
    pub got: String,
    /// The expected value, or length.
    pub want: String,
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "buffer `{}`, element {}{}, field {}: got {}, want {}",
            self.buffer, self.element, self.at, self.field, self.got, self.want
        )
    }
}

/// The highest field of `layout` (the first listed) where `a` and `b`
/// differ, and each one's value of it.
fn packed_field(layout: &PackedLayout, a: u64, b: u64) -> (String, u64, u64) {
    for f in layout.fields {
        if f.get(a) != f.get(b) {
            return (f.name.to_owned(), f.get(a), f.get(b));
        }
    }
    ("(unnamed bits)".to_owned(), a, b)
}

/// The field, place and both values of word `w` (of element `e`, at
/// position `i` in it) where `got` and `want` differ.
fn describe(
    kind: Kind,
    e: usize,
    i: usize,
    got: u64,
    want: u64,
) -> (String, String, String, String) {
    let signed = |v: u64| (v as u32 as i32).to_string();
    let plain = |v: u64| v.to_string();
    match kind {
        Kind::Struct(l) => {
            let f = &l.fields[i];
            let show = if f.scalar == Scalar::I32 {
                signed
            } else {
                plain
            };
            (f.name.to_owned(), String::new(), show(got), show(want))
        }
        Kind::Packed(l) => {
            let (field, a, b) = packed_field(&l, got, want);
            (
                field,
                format!(" ({got:#018x} against {want:#018x})"),
                a.to_string(),
                b.to_string(),
            )
        }
        Kind::Words(name) => (name.to_owned(), String::new(), plain(got), plain(want)),
        Kind::Records(_) => {
            if i == 0 {
                let (field, a, b) = packed_field(&WHO, got, want);
                (
                    format!("who.{field}"),
                    String::new(),
                    a.to_string(),
                    b.to_string(),
                )
            } else {
                let r = (i - 1) / 3;
                let (name, show): (&str, fn(u64) -> String) = match (i - 1) % 3 {
                    0 => ("first", |v| v.to_string()),
                    1 => ("n", |v| v.to_string()),
                    _ => ("carry", |v| (v as u32 as i32).to_string()),
                };
                (
                    format!("rows[{r}].{name}"),
                    String::new(),
                    show(got),
                    show(want),
                )
            }
        }
        Kind::Counts => {
            let field = match e {
                0 => "total".to_owned(),
                1 => "error".to_owned(),
                k => format!("tile row {} of the box", k - 2),
            };
            (field, String::new(), plain(got), plain(want))
        }
        Kind::Pixels(width) => {
            let (field, a, b) = packed_field(&RGBA8, got, want);
            let at = format!(
                " (pixel x {}, y {})",
                e % width as usize,
                e / width as usize
            );
            (field, at, a.to_string(), b.to_string())
        }
    }
}

/// Compares one buffer under test with the expected one.
pub fn compare_buffer(got: &Buffer, want: &Buffer) -> Result<(), Mismatch> {
    let stride = want.stride();
    if let Some(w) =
        (0..got.words.len().min(want.words.len())).find(|&w| got.words[w] != want.words[w])
    {
        let (e, i) = (w / stride, w % stride);
        let (field, at, g, x) = describe(want.kind, e, i, got.words[w], want.words[w]);
        return Err(Mismatch {
            buffer: want.name,
            element: e,
            field,
            at,
            got: g,
            want: x,
        });
    }
    if got.words.len() != want.words.len() {
        return Err(Mismatch {
            buffer: want.name,
            element: got.elements().min(want.elements()),
            field: "length".to_owned(),
            at: String::new(),
            got: format!("{} elements", got.elements()),
            want: format!("{} elements", want.elements()),
        });
    }
    Ok(())
}

/// Compares every expected buffer with the buffer of the same name under
/// test, in the expected set's order, and returns the first difference.
///
/// # Panics
///
/// If `got` has no buffer of an expected buffer's name.
pub fn compare(got: &[Buffer], want: &[Buffer]) -> Result<(), Mismatch> {
    for w in want {
        let g = got
            .iter()
            .find(|g| g.name == w.name)
            .unwrap_or_else(|| panic!("no buffer `{}` to compare", w.name));
        compare_buffer(g, w)?;
    }
    Ok(())
}

/// [`compare`], panicking with `what` and the difference.
#[track_caller]
pub fn assert_buffers_equal(what: &str, got: &[Buffer], want: &[Buffer]) {
    if let Err(m) = compare(got, want) {
        panic!("{what}: {m}");
    }
}

// ------------------------------------------------------------ the model

/// Every buffer of one render as the model's stage functions write it,
/// from the frame tables to the target buffer.
pub struct Staged {
    /// Names the render in failure messages.
    pub what: String,
    /// The tile size.
    pub tile: TileSize,
    /// The surface.
    pub size: SurfaceSize,
    /// The frame, with its damage.
    pub frame: Frame,
    /// The raster pool: fill `n` has header index `n`.
    pub pool: RasterPool,
    /// The frame tables.
    pub tables: FrameTables,
    /// The damaged tiles, bitmask and box.
    pub damage: Damage,
    /// The place items.
    pub items: Vec<PlaceItem>,
    /// Place's output at the full capacity; its counts are composite's
    /// input.
    pub placed: Placed,
    /// The sorted keys.
    pub sorted: Vec<u64>,
    /// The tile ranges.
    pub ranges: Vec<TileRange>,
    /// The target buffer before composite: [`target_pattern`].
    pub target_in: Vec<u32>,
    /// The target buffer after composite.
    pub target_out: Vec<u32>,
    /// The counts buffer after composite.
    pub counts_out: Vec<u32>,
}

/// A target buffer of `pixels` words, each distinct from its neighbours,
/// so that a pixel written outside D_T shows.
pub fn target_pattern(pixels: usize) -> Vec<u32> {
    (0..pixels as u32)
        .map(|p| p.wrapping_mul(0x9e37_79b9) ^ 0x5a5a_5a5a)
        .collect()
}

impl Staged {
    /// Rasterizes `fills` in order into a raster pool (fill `n` is
    /// `RasterId(n)` in `frame` and header `n`), then runs place, sort,
    /// segment and composite on `frame` at tile size `tile`, with
    /// [`target_pattern`] as the target buffer.
    pub fn run(what: &str, fills: &[PreparedFill], frame: &Frame, tile: TileSize) -> Self {
        let mut pool = RasterPool::default();
        for (n, f) in fills.iter().enumerate() {
            let (buffers, _) =
                rasterize::rasterize(&rasterize::segments_of(f), rasterize::rule_word(f.rule));
            assert_eq!(pool.add(buffers), n as u32, "header index of fill {n}");
        }
        let size = frame.size;
        let tables = place::frame_tables(frame, |id| id.0);
        let damage = Damage::of(&frame.damage, tile, size);
        let view = pool.view();
        let items = place::place_items(&tables, view.headers, &damage, tile, size);
        let capacity = spinext_core::layout::MAX_KEY_CAPACITY;
        let placed = place::place(&items, &tables, &view, &damage, tile, capacity);
        let total = placed.counts[spinext_core::layout::COUNT_TOTAL as usize];
        let sorted = sort::sort_keys(&placed.keys);
        let ranges = sort::segment(&sorted, &damage, total);
        let target_in = target_pattern(size.width as usize * size.height as usize);
        let mut target_out = target_in.clone();
        let mut counts_out = placed.counts.clone();
        let mut staged = Self {
            what: format!("{what}, T{}", tile.pixels()),
            tile,
            size,
            frame: frame.clone(),
            pool,
            tables,
            damage,
            items,
            placed,
            sorted,
            ranges,
            target_in,
            target_out: Vec::new(),
            counts_out: Vec::new(),
        };
        composite::composite::<Rgba8>(&staged.composite_inputs(), &mut target_out, &mut counts_out);
        staged.target_out = target_out;
        staged.counts_out = counts_out;
        staged
    }

    /// Composite's inputs: the sorted keys, ranges, records and the rest.
    pub fn composite_inputs(&self) -> CompositeInputs<'_> {
        CompositeInputs {
            tile: self.tile,
            size: self.size,
            background: self.tables.background,
            sorted_keys: &self.sorted,
            tile_ranges: &self.ranges,
            records: &self.placed.records,
            pool: self.pool.view(),
            instances: &self.tables.instances,
            groups: &self.tables.groups,
            damage: &self.damage,
        }
    }

    /// The key count.
    pub fn total(&self) -> u32 {
        self.placed.counts[spinext_core::layout::COUNT_TOTAL as usize]
    }
}

// -------------------------------------------------------------- scenes

/// Subpixels per pixel (R2).
pub const S: i32 = 32;

/// The clockwise rectangle [x0, x1) × [y0, y1), in pixels.
pub fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
    let (x0, y0, x1, y1) = (x0 * S, y0 * S, x1 * S, y1 * S);
    vec![
        Segment::new(x0, y0, x1, y0),
        Segment::new(x1, y0, x1, y1),
        Segment::new(x1, y1, x0, y1),
        Segment::new(x0, y1, x0, y0),
    ]
}

/// A prepared fill.
pub fn fill(segments: Vec<Segment>, rule: FillRule) -> PreparedFill {
    PreparedFill { segments, rule }
}

/// A closed triangle with sloped edges, so pieces have area and a pixel
/// gathers several pieces, off the pixel grid.
pub fn triangle() -> PreparedFill {
    fill(
        vec![
            Segment::new(70, 20, 610, 300),
            Segment::new(610, 300, 40, 520),
            Segment::new(40, 520, 70, 20),
        ],
        FillRule::NonZero,
    )
}

/// Two overlapping rectangles under even-odd.
pub fn overlap() -> PreparedFill {
    let mut s = rect(1, 1, 12, 8);
    s.extend(rect(6, 4, 17, 11));
    fill(s, FillRule::EvenOdd)
}

/// The same sloped upward edge twice and no return: rows 2 to 8 wind to
/// −2 right of it (V = −4096), coverage 255 under NonZero and 0 under
/// EvenOdd, out to the surface's right side (R31).
pub fn open_twice(rule: FillRule) -> PreparedFill {
    let edge = Segment::new(5 * S, 9 * S, 5 * S + 7, 2 * S);
    fill(vec![edge, edge], rule)
}

/// An instance of opacity 230 with no clip rectangle to speak of.
pub fn instance(raster: RasterId, dx: i32, dy: i32, color: Color, group: u32) -> Instance {
    Instance {
        raster,
        dx,
        dy,
        color,
        opacity: 230,
        clip: Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20),
        group,
    }
}

/// A group, with its clip raster and offset if any.
pub fn group(parent: u32, opacity: u8, clip: Option<(RasterId, i32, i32)>) -> Group {
    Group {
        parent,
        opacity,
        clip: clip.map(|(raster, dx, dy)| GroupClip { raster, dx, dy }),
    }
}

const RED: Color = Color::new(200, 0, 0, 200);
const GREEN: Color = Color::new(0, 180, 0, 255);
const BLUE: Color = Color::new(0, 0, 255, 255);

/// A small hand-built scene: its prepared fills, and its frame with fill
/// `n` as `RasterId(n)` and no damage.
pub struct Scene {
    /// Names the scene in failure messages.
    pub name: &'static str,
    /// The fills.
    pub fills: Vec<PreparedFill>,
    /// The frame.
    pub frame: Frame,
}

/// Instances only: offsets negative, unaligned and off the surface, a
/// clip rectangle, even-odd, sloped edges. 37 × 29 is a multiple of no
/// tile size.
pub fn plain() -> Scene {
    let r = |n| RasterId(n);
    let mut f = Frame::new(SurfaceSize::new(37, 29), Color::new(10, 10, 10, 255));
    f.instances = vec![
        instance(r(0), 0, 0, BLUE, 0),
        instance(r(0), -5, 3, RED, 0),
        instance(r(1), 13, 6, GREEN, 0),
        instance(r(2), 17, 9, RED, 0),
        instance(r(3), 21, 15, GREEN, 0),
        instance(r(3), -9, -4, BLUE, 0),
        instance(r(1), 40, 2, RED, 0),
    ];
    f.instances[1].clip = Rect::new(6, 4, 20, 15);
    Scene {
        name: "plain",
        fills: vec![
            fill(rect(3, 2, 40, 21), FillRule::NonZero),
            fill(rect(5, 3, 7, 5), FillRule::NonZero),
            triangle(),
            overlap(),
        ],
        frame: f,
    }
}

/// Clipped and nested groups: group 2 sits in group 1 and starts at the
/// same instance, so their clip keys tie on k; group 3 has opacity only;
/// group 4's clip lies partly off the surface; group 5 is clipped and has
/// only a subgroup's instance. 64 × 48.
pub fn groups() -> Scene {
    let r = |n| RasterId(n);
    let mut f = Frame::new(SurfaceSize::new(64, 48), Color::new(0, 0, 40, 255));
    f.groups = vec![
        group(0, 200, Some((r(2), 1, 2))),
        group(1, 255, Some((r(1), 3, 1))),
        group(0, 128, None),
        group(0, 255, Some((r(2), 40, -6))),
        group(0, 255, Some((r(3), 5, 29))),
        group(5, 180, None),
    ];
    f.instances = vec![
        instance(r(0), 0, 0, BLUE, 0),
        instance(r(0), -2, 1, RED, 2),
        instance(r(3), 4, 3, GREEN, 2),
        instance(r(1), 9, 7, BLUE, 1),
        instance(r(3), 31, 12, RED, 3),
        instance(r(0), 26, 4, GREEN, 4),
        instance(r(0), -1, 25, BLUE, 6),
        instance(r(1), 40, 24, RED, 0),
    ];
    Scene {
        name: "groups",
        fills: vec![
            fill(rect(3, 2, 40, 21), FillRule::NonZero),
            triangle(),
            fill(rect(2, 1, 30, 24), FillRule::NonZero),
            overlap(),
        ],
        frame: f,
    }
}

/// Open rows that wind twice, under NonZero (raster 0) and EvenOdd
/// (raster 1), so the two rules give different pixels: as instances, one
/// cut by a clip rectangle, and as the clips of two groups, one inside
/// the other.
pub fn open() -> Scene {
    let r = |n| RasterId(n);
    let mut f = Frame::new(SurfaceSize::new(40, 30), Color::TRANSPARENT);
    f.groups = vec![
        group(0, 255, Some((r(0), 4, 13))),
        group(1, 220, Some((r(1), 2, 15))),
    ];
    f.instances = vec![
        instance(r(0), 3, 1, RED, 0),
        instance(r(1), -2, 2, GREEN, 0),
        instance(r(0), -6, 6, BLUE, 0),
        instance(r(2), 0, 12, BLUE, 1),
        instance(r(2), 3, 14, RED, 2),
    ];
    f.instances[2].clip = Rect::new(0, 0, 17, 30);
    Scene {
        name: "open",
        fills: vec![
            open_twice(FillRule::NonZero),
            open_twice(FillRule::EvenOdd),
            fill(rect(0, 0, 30, 14), FillRule::NonZero),
        ],
        frame: f,
    }
}

/// `s` traversed the other way: the same pieces reversed, each with
/// negated cover and area (P4).
pub fn reversed(s: Segment) -> Segment {
    Segment::new(s.x1, s.y1, s.x0, s.y0)
}

/// Each segment of `segments` followed by itself reversed: pieces that
/// cancel pixel by pixel to (0, 0).
pub fn cancelling(segments: &[Segment]) -> Vec<Segment> {
    segments.iter().flat_map(|&s| [s, reversed(s)]).collect()
}

/// Cancelling pieces among others: rows 1 and 2 hold a rectangle's left
/// and right edges (pixel columns 1 and 10) and, between them, pixels
/// whose pieces cancel; rows 3 to 5 hold only cancelling pieces, between
/// rows that have entries. The rectangles' horizontal edges lie on pixel
/// edges and, at the top of the second one, inside a pixel row.
pub fn cancel_rows(rule: FillRule) -> PreparedFill {
    let mut s = rect(1, 1, 10, 3);
    s.extend(cancelling(&[
        Segment::new(4 * S + 3, S + 4, 6 * S + 29, 2 * S + 27),
        Segment::new(3 * S + 5, 3 * S + 2, 8 * S + 17, 5 * S + 30),
    ]));
    let top = 6 * S + 13;
    s.extend([
        Segment::new(S, top, 10 * S, top),
        Segment::new(10 * S, top, 10 * S, 8 * S),
        Segment::new(10 * S, 8 * S, S, 8 * S),
        Segment::new(S, 8 * S, S, top),
    ]);
    fill(s, rule)
}

/// A quadrilateral whose top and bottom edges are nearly horizontal, so
/// they have horizontal pieces (cover and area 0, R26): the top one
/// lying on the pixel edge y = 64, the bottom one inside pixel row 5.
pub fn horizontal_pieces(rule: FillRule) -> PreparedFill {
    fill(
        vec![
            Segment::new(S, 2 * S, 12 * S, 2 * S + 1),
            Segment::new(12 * S, 2 * S + 1, 12 * S, 5 * S + 10),
            Segment::new(12 * S, 5 * S + 10, S, 5 * S + 12),
            Segment::new(S, 5 * S + 12, S, 2 * S),
        ],
        rule,
    )
}

/// Nothing but cancelling pieces, horizontal ones among them: an empty
/// raster.
pub fn only_cancelling(rule: FillRule) -> PreparedFill {
    fill(
        cancelling(&[
            Segment::new(4 * S + 3, S + 4, 6 * S + 29, 2 * S + 27),
            Segment::new(2 * S + 7, 9 * S + 3, 14 * S + 1, 9 * S + 5),
        ]),
        rule,
    )
}

/// Horizontal pieces and pixels whose pieces cancel, under both rules,
/// and two empty rasters (fills 4 and 5, which no instance draws).
pub fn cancel() -> Scene {
    let r = |n| RasterId(n);
    let mut f = Frame::new(SurfaceSize::new(26, 19), Color::new(20, 20, 20, 255));
    f.instances = vec![
        instance(r(0), 0, 0, RED, 0),
        instance(r(1), 9, 3, GREEN, 0),
        instance(r(2), 4, 7, BLUE, 0),
        instance(r(3), -3, 10, RED, 0),
    ];
    Scene {
        name: "cancel",
        fills: vec![
            cancel_rows(FillRule::NonZero),
            cancel_rows(FillRule::EvenOdd),
            horizontal_pieces(FillRule::NonZero),
            horizontal_pieces(FillRule::EvenOdd),
            only_cancelling(FillRule::NonZero),
            only_cancelling(FillRule::EvenOdd),
        ],
        frame: f,
    }
}

/// The per-stage scenes.
pub fn scenes() -> Vec<Scene> {
    vec![plain(), groups(), open(), cancel()]
}

/// The damage lists each scene is rendered with: the whole surface, two
/// rectangles (one partly off the surface, so D_T's box holds undamaged
/// tiles), an unaligned sliver, and none.
pub fn damages() -> Vec<Vec<Rect>> {
    vec![
        vec![Rect::new(0, 0, 1 << 13, 1 << 13)],
        vec![Rect::new(5, 3, 14, 9), Rect::new(20, 17, 80, 60)],
        vec![Rect::new(9, 10, 10, 22)],
        vec![],
    ]
}

/// [`Staged::run`] for every scene, tile size and damage list.
pub fn all_staged() -> Vec<(Scene, Vec<Staged>)> {
    scenes()
        .into_iter()
        .map(|scene| {
            let mut runs = Vec::new();
            for tile in TileSize::ALL {
                for (d, damage) in damages().into_iter().enumerate() {
                    let mut frame = scene.frame.clone();
                    frame.damage = damage;
                    let what = format!("{}, damage {d}", scene.name);
                    runs.push(Staged::run(&what, &scene.fills, &frame, tile));
                }
            }
            (scene, runs)
        })
        .collect()
}

// ---------------------------------------------------- forced capacity

/// The two ways the equals-`cpu` cases are played: retained rasters with
/// each step's damage, and rebuilt rasters with full damage.
pub const MODES: [(Reuse, DamageMode); 2] = [
    (Reuse::Retain, DamageMode::Minimal),
    (Reuse::Rebuild, DamageMode::Full),
];

/// The forced capacity's starting size: a few keys, or half the
/// maximum when that is smaller.
pub const FEW_KEYS: u32 = 4;

/// The model as a renderer that records each render's key count and the
/// most keys any one tile had.
struct Probe {
    m: ModelRenderer,
    totals: Vec<u32>,
    largest_tile: u32,
}

impl Renderer for Probe {
    fn name(&self) -> &str {
        "model probe"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.m.rasterize(fill)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.m.release(raster)
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.m.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.m.render(frame, tile, target)?;
        self.totals
            .push(self.m.counts()[spinext_core::layout::COUNT_TOTAL as usize]);
        for r in self.m.tile_ranges() {
            self.largest_tile = self.largest_tile.max(r.end - r.start);
        }
        Ok(())
    }
}

/// The capacity a forced-capacity play of a case uses, and what the model
/// says that play will do with it. `grows` is still computed because it
/// is a property of the capacities this helper picks (some render has
/// more keys than `start`), which a self-test checks; no renderer grows
/// a pass's capacity now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forced {
    /// [`FEW_KEYS`], or half of `max` when that is smaller, so that
    /// `start < max` and the capacity can grow.
    pub start: u32,
    /// The most keys of any one tile in the play, or a quarter of the
    /// largest render's keys, or 2, whichever is most: so that every band
    /// holds a tile and the largest render needs a few bands.
    pub max: u32,
    /// Whether some render has more keys than `start` and `max` exceeds
    /// `start`, so the capacity grows.
    pub grows: bool,
    /// Whether some render has more keys than `max`, so it renders in
    /// bands.
    pub bands: bool,
}

/// [`Forced`] for `sequence` played with `reuse` and `damage` at tile
/// size `tile`, from the model's key counts.
pub fn forced_capacity(
    sequence: &Sequence,
    reuse: Reuse,
    damage: DamageMode,
    tile: TileSize,
) -> Forced {
    let mut probe = Probe {
        m: ModelRenderer::new(),
        totals: Vec::new(),
        largest_tile: 0,
    };
    play(
        sequence,
        spinext_core::prepare,
        &mut probe,
        reuse,
        damage,
        tile,
    )
    .expect("the model plays the case");
    let largest = probe.totals.iter().copied().max().unwrap_or(0);
    let max = probe.largest_tile.max(largest / 4).max(2);
    let start = FEW_KEYS.min(max / 2);
    Forced {
        start,
        max,
        grows: largest > start && max > start,
        bands: largest > max,
    }
}

// ------------------------------------------------------ banded frames

/// The banded frames' surface: at tile size 16 its last column and row
/// are partial and a row of 5 tiles splits unevenly.
pub const BANDED_SURFACE: SurfaceSize = SurfaceSize::new(72, 56);

/// Frames per banded play.
pub const BANDED_FRAMES: usize = 4;

/// The damage of a banded play's frames after the first, which damages
/// the whole surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandedDamage {
    /// The whole surface.
    Full,
    /// A rectangle inside the surface that covers several tile rows and
    /// columns at every tile size.
    Part,
}

/// How a banded play's capacity is chosen. Its start and maximum are
/// equal, so it never grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandedCapacity {
    /// The play's largest tile row, or a quarter of its largest render,
    /// whichever is more: bands of whole rows.
    Rows,
    /// One key less than the play's largest tile row: that row splits
    /// into column ranges.
    Split,
}

/// The banded plays: each damage with each capacity.
pub const BANDED_PLAYS: [(BandedDamage, BandedCapacity); 4] = [
    (BandedDamage::Full, BandedCapacity::Rows),
    (BandedDamage::Full, BandedCapacity::Split),
    (BandedDamage::Part, BandedCapacity::Rows),
    (BandedDamage::Part, BandedCapacity::Split),
];

/// The banded frames' fills, fill `n` as `RasterId(n)`: the whole
/// surface, a triangle across it, two overlapping rectangles under
/// even-odd.
pub fn banded_fills() -> Vec<PreparedFill> {
    let (w, h) = (BANDED_SURFACE.width as i32, BANDED_SURFACE.height as i32);
    vec![
        fill(rect(0, 0, w, h), FillRule::NonZero),
        fill(
            vec![
                Segment::new(-3 * S, 2 * S, (w + 5) * S, S / 2),
                Segment::new((w + 5) * S, S / 2, w * S / 2, (h + 4) * S),
                Segment::new(w * S / 2, (h + 4) * S, -3 * S, 2 * S),
            ],
            FillRule::NonZero,
        ),
        overlap(),
    ]
}

/// Frame `k` of a banded play: translucent instances over the whole
/// surface, their colours and the opaque background alternating with
/// `k`, so that every pixel differs from frame `k - 1`'s.
pub fn banded_frame(k: usize, damage: BandedDamage) -> Frame {
    let even = k.is_multiple_of(2);
    let pick = |a: Color, b: Color| if even { a } else { b };
    let background = pick(Color::new(230, 40, 20, 255), Color::new(20, 60, 220, 255));
    let mut f = Frame::new(BANDED_SURFACE, background);
    let mut add = |raster: u32, dx: i32, dy: i32, color: Color, opacity: u8| {
        f.instances.push(Instance {
            opacity,
            ..instance(RasterId(raster), dx, dy, color, 0)
        });
    };
    add(
        0,
        0,
        0,
        pick(Color::new(40, 200, 90, 255), Color::new(250, 220, 30, 255)),
        150,
    );
    add(
        1,
        k as i32 - 2,
        0,
        pick(Color::new(90, 30, 160, 255), Color::new(10, 170, 170, 255)),
        120,
    );
    for row in 0..3 {
        for col in 0..4 {
            add(
                2,
                col * 18 - 2 + k as i32,
                row * 19 - 3,
                pick(Color::new(250, 250, 250, 255), Color::new(0, 0, 0, 255)),
                90,
            );
        }
    }
    add(
        0,
        36 - 3 * k as i32,
        28,
        pick(Color::new(0, 0, 255, 255), Color::new(255, 128, 0, 255)),
        100,
    );
    if k > 0 && damage == BandedDamage::Part {
        f.damage = vec![Rect::new(10, 9, 61, 47)];
    }
    f
}

/// Every frame of a banded play with `damage`.
pub fn banded_frames(damage: BandedDamage) -> Vec<Frame> {
    (0..BANDED_FRAMES)
        .map(|k| banded_frame(k, damage))
        .collect()
}

/// What a renderer whose capacity is forced to `capacity` (start and
/// maximum) does over a banded play, from the model's per-tile key
/// counts and [`band::bands`]: [`PassLog`]'s fields, and the bands.
///
/// [`PassLog`]: spinext_metal::renderer::testing::PassLog
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BandedPlay {
    /// The forced capacity, start and maximum.
    pub capacity: u32,
    /// Render passes: one per render, plus one per band or column range
    /// a banded render passes over.
    pub passes: u32,
    /// Renders drawn in more than one band.
    pub banded_renders: u32,
    /// Each render's bands, empty for a render drawn in one pass.
    pub bands: Vec<Vec<Band>>,
    /// Whether some band is part of a tile row: a row split by columns.
    pub split: bool,
}

/// A damaged tile's column, row and key count.
type TileKeys = (u32, u32, u32);

/// Each banded frame's D_T and damaged tiles at tile size `tile`,
/// rendered by the model in order.
fn banded_tile_keys(damage: BandedDamage, tile: TileSize) -> Vec<(Damage, Vec<TileKeys>)> {
    let mut m = ModelRenderer::new();
    for (n, f) in banded_fills().iter().enumerate() {
        assert_eq!(m.rasterize(f).expect("model rasterize"), RasterId(n as u32));
    }
    let mut target = Target::new(BANDED_SURFACE);
    banded_frames(damage)
        .iter()
        .map(|frame| {
            m.render(frame, tile, &mut target).expect("model render");
            let d = Damage::of(&frame.damage, tile, frame.size);
            let ranges = m.tile_ranges();
            assert_eq!(ranges.len(), d.tiles.len(), "one tile range per tile");
            let keys = d
                .tiles
                .iter()
                .zip(ranges)
                .map(|(&w, r)| {
                    (
                        TILE.field("tx").get(w.into()) as u32,
                        TILE.field("ty").get(w.into()) as u32,
                        r.end - r.start,
                    )
                })
                .collect();
            (d, keys)
        })
        .collect()
}

/// [`BandedPlay`] for the banded play with `damage` and `capacity` at
/// tile size `tile`.
pub fn banded_play(damage: BandedDamage, capacity: BandedCapacity, tile: TileSize) -> BandedPlay {
    let renders = banded_tile_keys(damage, tile);
    let row_counts = |d: &Damage, keys: &[TileKeys]| -> Vec<u32> {
        (d.ty0..d.ty1)
            .map(|ty| keys.iter().filter(|k| k.1 == ty).map(|k| k.2).sum())
            .collect()
    };
    let largest_row = renders
        .iter()
        .flat_map(|(d, keys)| row_counts(d, keys))
        .max()
        .unwrap_or(0);
    let largest = renders
        .iter()
        .map(|(_, keys)| keys.iter().map(|k| k.2).sum::<u32>())
        .max()
        .unwrap_or(0);
    let largest_tile = renders
        .iter()
        .flat_map(|(_, keys)| keys.iter().map(|k| k.2))
        .max()
        .unwrap_or(0);
    let cap = match capacity {
        BandedCapacity::Rows => largest_row.max(largest / 4),
        BandedCapacity::Split => largest_row - 1,
    };
    assert!(
        cap >= largest_tile.max(1),
        "a capacity of {cap} below the largest tile's {largest_tile} keys"
    );
    let mut play = BandedPlay {
        capacity: cap,
        passes: 0,
        banded_renders: 0,
        bands: Vec::new(),
        split: false,
    };
    for (d, keys) in &renders {
        play.passes += 1;
        let total: u32 = keys.iter().map(|k| k.2).sum();
        if total <= cap {
            play.bands.push(Vec::new());
            continue;
        }
        let whole = Band::of(d);
        let mut passes = 0;
        let drawn = band::bands(whole, &row_counts(d, keys), cap, |b| {
            passes += 1;
            keys.iter()
                .filter(|k| b.contains(k.0, k.1))
                .map(|k| k.2)
                .sum()
        });
        play.passes += passes;
        if drawn.len() > 1 {
            play.banded_renders += 1;
        }
        play.split |= drawn
            .iter()
            .any(|b| b.height() == 1 && b.width() < whole.width());
        play.bands.push(drawn);
    }
    play
}

// ------------------------------------------------- the batched rasterize

use spinext_core::layout::{BatchFill, BatchPieceKey, BitField, PoolState};
use spinext_metal::model::batch::BatchRun;
use spinext_metal::model::pool::PoolBuffers;

/// The packed layout of a batch's piece keys at `key`'s widths, for
/// naming fields in a comparison: `fill`, `row` and `column` (those of
/// width 0 left out, as they occupy no bits), then cover and area. Leaks
/// a small table per call.
pub fn batch_piece_layout(key: BatchPieceKey) -> PackedLayout {
    let mut fields = Vec::new();
    let mut shift = 64;
    for (name, width) in [
        ("fill", key.fill_bits),
        ("row", key.row_bits),
        ("column", key.column_bits),
    ] {
        shift -= width;
        if width > 0 {
            fields.push(BitField { name, shift, width });
        }
    }
    fields.push(PIECE_KEY.field("cover"));
    fields.push(PIECE_KEY.field("area"));
    PackedLayout {
        name: "BATCH_PIECE_KEY",
        bits: 64,
        fields: Vec::leak(fields),
    }
}

fn segment_field(s: &spinext_core::layout::Segment, f: &str) -> u32 {
    match f {
        "x0" => s.x0 as u32,
        "y0" => s.y0 as u32,
        "x1" => s.x1 as u32,
        "y1" => s.y1 as u32,
        _ => panic!("Segment has no field {f}"),
    }
}

fn batch_fill_field(b: &BatchFill, f: &str) -> u32 {
    match f {
        "row0" => b.row0 as u32,
        "column0" => b.column0 as u32,
        "rows" => b.rows,
        "columns" => b.columns,
        "row_base" => b.row_base,
        "header" => b.header,
        "rule" => b.rule,
        "reserved0" => b.reserved0,
        _ => panic!("BatchFill has no field {f}"),
    }
}

fn pool_state_field(s: &PoolState, f: &str) -> u32 {
    match f {
        "entry_end" => s.entry_end,
        "row_end" => s.row_end,
        _ => panic!("PoolState has no field {f}"),
    }
}

/// The batched rasterize stage's buffers besides the pool: the tables
/// the CPU wrote (segments, the fill word of each, the fill table) and
/// the pieces after emit and after the sort, named at the batch's key
/// widths. The key widths and the bounds are not buffers; compare them
/// directly.
pub fn batch_buffers(run: &BatchRun) -> Vec<Buffer> {
    let layout = batch_piece_layout(run.batch.key);
    vec![
        Buffer::structs(
            "segments",
            spinext_core::layout::Segment::LAYOUT,
            &run.batch.segments,
            segment_field,
        ),
        Buffer::words32("fill of segment", Kind::Words("fill"), &run.batch.fill_of),
        Buffer::structs(
            "batch fills",
            BatchFill::LAYOUT,
            &run.batch.fills,
            batch_fill_field,
        ),
        Buffer {
            name: "batch pieces",
            kind: Kind::Packed(layout),
            words: run.pieces.clone(),
        },
        Buffer {
            name: "sorted batch pieces",
            kind: Kind::Packed(layout),
            words: run.sorted.clone(),
        },
    ]
}

/// The pool's buffers as the batched rasterize stage writes them: its
/// entries, row words, headers and state.
pub fn pool_buffers(pool: &PoolBuffers) -> Vec<Buffer> {
    vec![
        Buffer::structs("pool entries", Entry::LAYOUT, &pool.entries, entry_field),
        Buffer::words32("pool row words", Kind::Words("start"), &pool.row_starts),
        Buffer::structs(
            "pool headers",
            RasterHeader::LAYOUT,
            &pool.headers,
            header_field,
        ),
        Buffer::structs(
            "pool state",
            PoolState::LAYOUT,
            &[pool.state],
            pool_state_field,
        ),
    ]
}

// ------------------------------------------------------ the packed keys

use spinext_core::layout::FrameKey;
use spinext_metal::model::packed::{self, RasterBound};

/// The packed layout of a pass's keys at `key`'s widths, for naming
/// fields in a comparison: `ty`, `tx`, `k` and `slot` (those of width 0
/// left out, as they occupy no bits), then `record`. Leaks a small table
/// per call.
pub fn frame_key_layout(key: FrameKey) -> PackedLayout {
    let mut fields = Vec::new();
    let mut shift = 64;
    for (name, width) in [
        ("ty", key.row_bits),
        ("tx", key.column_bits),
        ("k", key.instance_bits),
        ("slot", key.slot_bits),
    ] {
        shift -= width;
        if width > 0 {
            fields.push(BitField { name, shift, width });
        }
    }
    fields.push(spinext_core::layout::KEY.field("record"));
    PackedLayout {
        name: "FRAME_KEY",
        bits: 64,
        fields: Vec::leak(fields),
    }
}

/// The place stage's output buffers on packed keys at tile size `tile`:
/// keys named at `key`'s widths, records, counts.
pub fn packed_place_buffers(placed: &Placed, tile: TileSize, key: FrameKey) -> Vec<Buffer> {
    vec![
        Buffer {
            name: "packed keys",
            kind: Kind::Packed(frame_key_layout(key)),
            words: placed.keys.clone(),
        },
        Buffer::words32("records", Kind::Records(tile.pixels()), &placed.records),
        Buffer::words32("counts", Kind::Counts, &placed.counts),
    ]
}

/// The sort stage's output buffer on packed keys.
pub fn packed_sort_buffers(sorted: &[u64], key: FrameKey) -> Vec<Buffer> {
    vec![Buffer {
        name: "sorted packed keys",
        kind: Kind::Packed(frame_key_layout(key)),
        words: sorted.to_vec(),
    }]
}

/// The CPU's bound of each fill of `fills`, by header index, as recorded
/// when it is queued: [`RasterBound::of_segments`].
pub fn fill_bounds(fills: &[PreparedFill]) -> Vec<RasterBound> {
    fills
        .iter()
        .map(|f| RasterBound::of_segments(&rasterize::segments_of(f)))
        .collect()
}

/// Every buffer of one render on packed keys as the model's packed stage
/// functions write it, the place items built from the fills' bounds.
pub struct PackedStaged {
    /// Names the render in failure messages.
    pub what: String,
    /// The tile size.
    pub tile: TileSize,
    /// The surface.
    pub size: SurfaceSize,
    /// The raster pool: fill `n` has header index `n`.
    pub pool: RasterPool,
    /// The fills' bounds, by header index.
    pub bounds: Vec<RasterBound>,
    /// The frame tables.
    pub tables: FrameTables,
    /// The damaged tiles, bitmask and box.
    pub damage: Damage,
    /// The place items from the bounds.
    pub items: Vec<PlaceItem>,
    /// The pass's key.
    pub key: FrameKey,
    /// Place's output; its counts are composite's input.
    pub placed: Placed,
    /// The sorted keys.
    pub sorted: Vec<u64>,
    /// The tile ranges.
    pub ranges: Vec<TileRange>,
    /// The target buffer before composite: [`target_pattern`].
    pub target_in: Vec<u32>,
    /// The target buffer after composite.
    pub target_out: Vec<u32>,
    /// The counts buffer after composite.
    pub counts_out: Vec<u32>,
}

impl PackedStaged {
    /// Rasterizes `fills` in order into a raster pool (fill `n` is
    /// `RasterId(n)` in `frame` and header `n`), takes their bounds, then
    /// runs the packed place items, key, place, sort, segment and
    /// composite on `frame` at tile size `tile`, with [`target_pattern`]
    /// as the target buffer.
    pub fn run(what: &str, fills: &[PreparedFill], frame: &Frame, tile: TileSize) -> Self {
        let mut pool = RasterPool::default();
        for (n, f) in fills.iter().enumerate() {
            let (buffers, _) =
                rasterize::rasterize(&rasterize::segments_of(f), rasterize::rule_word(f.rule));
            assert_eq!(pool.add(buffers), n as u32, "header index of fill {n}");
        }
        let bounds = fill_bounds(fills);
        let size = frame.size;
        let tables = place::frame_tables(frame, |id| id.0);
        let damage = Damage::of(&frame.damage, tile, size);
        let view = pool.view();
        let items = packed::place_items_from_bounds(&tables, &bounds, &damage, tile, size);
        let key = packed::frame_key(&tables, &items, &damage);
        let placed = packed::place_packed(&items, &tables, &view, &damage, tile, key);
        let sorted = packed::sort_packed(&placed.keys, key);
        let ranges = packed::segment_packed(&sorted, &damage, key);
        let target_in = target_pattern(size.width as usize * size.height as usize);
        let mut target_out = target_in.clone();
        let mut counts_out = placed.counts.clone();
        let mut staged = Self {
            what: format!("{what}, T{}, packed", tile.pixels()),
            tile,
            size,
            pool,
            bounds,
            tables,
            damage,
            items,
            key,
            placed,
            sorted,
            ranges,
            target_in,
            target_out: Vec::new(),
            counts_out: Vec::new(),
        };
        packed::composite_packed::<Rgba8>(
            &staged.composite_inputs(),
            key,
            &mut target_out,
            &mut counts_out,
        );
        staged.target_out = target_out;
        staged.counts_out = counts_out;
        staged
    }

    /// Composite's inputs: the sorted keys, ranges, records and the rest.
    pub fn composite_inputs(&self) -> CompositeInputs<'_> {
        CompositeInputs {
            tile: self.tile,
            size: self.size,
            background: self.tables.background,
            sorted_keys: &self.sorted,
            tile_ranges: &self.ranges,
            records: &self.placed.records,
            pool: self.pool.view(),
            instances: &self.tables.instances,
            groups: &self.tables.groups,
            damage: &self.damage,
        }
    }
}

/// [`PackedStaged::run`] for every per-stage scene, tile size and damage
/// list, as [`all_staged`] runs them.
pub fn all_packed_staged() -> Vec<PackedStaged> {
    let mut runs = Vec::new();
    for scene in scenes() {
        for tile in TileSize::ALL {
            for (d, damage) in damages().into_iter().enumerate() {
                let mut frame = scene.frame.clone();
                frame.damage = damage;
                let what = format!("{}, damage {d}", scene.name);
                runs.push(PackedStaged::run(&what, &scene.fills, &frame, tile));
            }
        }
    }
    runs
}

// --------------------------------------------------- the opaque skip

use spinext_metal::model::solid;

/// Every buffer of one render with the opaque skip (design/007, "The
/// opaque skip (R41)") as the model's stage functions write it, beside
/// the same render without the skip.
pub struct SolidStaged {
    /// The render without the skip: its items, key, place, sort, segment
    /// and composite. Its sorted keys are the skip's too.
    pub packed: PackedStaged,
    /// Place with the solid mark.
    pub placed: Placed,
    /// Segment with the skip: the moved ranges.
    pub ranges: Vec<TileRange>,
    /// The keys the skip leaves out.
    pub skipped: u64,
    /// The keys marked solid.
    pub solid: u64,
    /// The target buffer after composite from the moved ranges, from
    /// [`target_pattern`].
    pub target_out: Vec<u32>,
    /// The counts buffer after that composite.
    pub counts_out: Vec<u32>,
}

impl SolidStaged {
    /// [`PackedStaged::run`], then `solid::place_solid`, the sort of its
    /// keys, `solid::segment_solid` and composite from the moved ranges.
    pub fn run(what: &str, fills: &[PreparedFill], frame: &Frame, tile: TileSize) -> Self {
        let packed = PackedStaged::run(&format!("{what}, solid"), fills, frame, tile);
        let view = packed.pool.view();
        let placed = solid::place_solid(
            &packed.items,
            &packed.tables,
            &view,
            &packed.damage,
            tile,
            packed.size,
            packed.key,
        );
        assert_eq!(
            placed.keys, packed.placed.keys,
            "{}: place with the mark writes other keys",
            packed.what
        );
        let ranges = solid::segment_solid(
            &packed.sorted,
            &placed.records,
            &packed.damage,
            packed.key,
            tile,
        );
        let skipped = solid::keys_skipped(&packed.ranges, &ranges);
        let solid_count = solid::solid_keys(&placed.records, tile);
        let mut target_out = packed.target_in.clone();
        let mut counts_out = placed.counts.clone();
        packed::composite_packed::<Rgba8>(
            &CompositeInputs {
                tile_ranges: &ranges,
                records: &placed.records,
                ..packed.composite_inputs()
            },
            packed.key,
            &mut target_out,
            &mut counts_out,
        );
        Self {
            packed,
            placed,
            ranges,
            skipped,
            solid: solid_count,
            target_out,
            counts_out,
        }
    }

    /// Composite's inputs with the skip: the moved ranges and the marked
    /// records.
    pub fn composite_inputs(&self) -> CompositeInputs<'_> {
        CompositeInputs {
            tile_ranges: &self.ranges,
            records: &self.placed.records,
            ..self.packed.composite_inputs()
        }
    }
}

/// A hand-made frame for the opaque skip: a translucent instance over
/// the whole surface (fill 0), then instances, groups and fills that
/// make some tiles' keys solid or not, and the keys the skip must leave
/// out of each tile.
pub struct SolidCase {
    /// Names the case in failure messages.
    pub name: &'static str,
    /// The fills: fill `n` is `RasterId(n)`.
    pub fills: Vec<PreparedFill>,
    /// The frame, its whole surface damaged.
    pub frame: Frame,
    /// The keys the skip leaves out of tile (`tx`, `ty`) at tile size
    /// `t`: `want(t, tx, ty)`.
    pub want: fn(u32, u32, u32) -> u32,
}

/// An opaque colour, premultiplied.
pub const OPAQUE: Color = Color::new(20, 140, 60, 255);
/// The same colour one step short of opaque, premultiplied.
pub const ALMOST_OPAQUE: Color = Color::new(20, 140, 60, 254);
/// A translucent colour, premultiplied.
pub const TRANSLUCENT: Color = Color::new(100, 0, 0, 180);

/// An instance of opacity 255 in colour `color` at the root level with
/// no clip rectangle to speak of.
pub fn opaque(raster: RasterId, color: Color) -> Instance {
    Instance {
        opacity: 255,
        ..instance(raster, 0, 0, color, 0)
    }
}

/// The clockwise rectangle (-4, -4) to (40, 40): past every side of a
/// 32 × 32 surface, so no tile holds an entry of it.
pub fn beyond() -> Vec<Segment> {
    rect(-4, -4, 40, 40)
}

/// The rows from -4 to 18 of [`beyond`]'s rectangle: no tile holds an
/// entry of it, and its bottom edge (horizontal, so it has no pieces)
/// lies inside a tile at every tile size.
pub fn upper() -> Vec<Segment> {
    rect(-4, -4, 40, 18)
}

/// A frame of `size` holding `instances` and `groups`, its whole surface
/// damaged.
fn solid_frame(size: SurfaceSize, groups: Vec<Group>, instances: Vec<Instance>) -> Frame {
    let mut f = Frame::new(size, Color::new(10, 20, 30, 255));
    f.groups = groups;
    f.instances = instances;
    f.damage = vec![Rect::of_surface(size)];
    f
}

/// The hand-made frames: each where the skip must not happen differs
/// from one where it must by one property ("opaque", or for groups a
/// pass-through group with or without a clip); then frames where it
/// must.
pub fn solid_cases() -> Vec<SolidCase> {
    let r = |n| RasterId(n);
    let size = SurfaceSize::new(32, 32);
    let under = instance(r(0), 0, 0, TRANSLUCENT, 0);
    let base = || fill(beyond(), FillRule::NonZero);
    let two = |extra: Vec<Segment>, rule| {
        let mut s = beyond();
        s.extend(extra);
        fill(s, rule)
    };
    let all: fn(u32, u32, u32) -> u32 = |_, _, _| 1;
    let none: fn(u32, u32, u32) -> u32 = |_, _, _| 0;
    let below_18: fn(u32, u32, u32) -> u32 = |t, _, ty| u32::from(ty * t >= 18);
    let mut cases = vec![
        SolidCase {
            name: "opaque",
            fills: vec![base(), base()],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: all,
        },
        SolidCase {
            name: "opacity 254",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![],
                vec![
                    under,
                    Instance {
                        opacity: 254,
                        ..opaque(r(1), OPAQUE)
                    },
                ],
            ),
            want: none,
        },
        SolidCase {
            name: "translucent colour",
            fills: vec![base(), base()],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), ALMOST_OPAQUE)]),
            want: none,
        },
        SolidCase {
            name: "clip rectangle cuts the bottom tiles",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![],
                vec![
                    under,
                    Instance {
                        clip: Rect::new(0, 0, 32, 30),
                        ..opaque(r(1), OPAQUE)
                    },
                ],
            ),
            want: |t, _, ty| u32::from((ty + 1) * t <= 30),
        },
        SolidCase {
            name: "clip rectangle is the surface",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![],
                vec![
                    under,
                    Instance {
                        clip: Rect::of_surface(size),
                        ..opaque(r(1), OPAQUE)
                    },
                ],
            ),
            want: all,
        },
        SolidCase {
            name: "in a pass-through group without a clip",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![group(0, 255, None)],
                vec![
                    under,
                    Instance {
                        group: 1,
                        ..opaque(r(1), OPAQUE)
                    },
                ],
            ),
            want: all,
        },
        SolidCase {
            name: "in a pass-through group whose clip covers every tile",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![group(0, 255, Some((r(1), 0, 0)))],
                vec![
                    under,
                    Instance {
                        group: 1,
                        ..opaque(r(1), OPAQUE)
                    },
                ],
            ),
            want: all,
        },
        SolidCase {
            name: "the opaque fill as a clip",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![group(0, 255, Some((r(1), 0, 0)))],
                vec![under, instance(r(0), 0, 0, TRANSLUCENT, 1)],
            ),
            want: none,
        },
        SolidCase {
            name: "all of the tile but pixel (5, 5)",
            fills: vec![
                base(),
                two(
                    rect(5, 5, 6, 6).into_iter().map(reversed).collect(),
                    FillRule::NonZero,
                ),
            ],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: |t, tx, ty| u32::from((tx, ty) != (5 / t, 5 / t)),
        },
        SolidCase {
            name: "even-odd, winding 2 above row 18",
            fills: vec![base(), two(upper(), FillRule::EvenOdd)],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: below_18,
        },
        SolidCase {
            name: "non-zero, winding 0 above row 18",
            fills: vec![
                base(),
                two(
                    upper().into_iter().map(reversed).collect(),
                    FillRule::NonZero,
                ),
            ],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: below_18,
        },
        // Where the skip must happen.
        SolidCase {
            name: "non-zero, winding 2 above row 18",
            fills: vec![base(), two(upper(), FillRule::NonZero)],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: all,
        },
        SolidCase {
            name: "even-odd, winding 3 above row 18",
            fills: vec![base(), {
                let mut s = upper();
                s.extend(upper());
                two(s, FillRule::EvenOdd)
            }],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: all,
        },
        SolidCase {
            name: "a solid key under an almost opaque one",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![],
                vec![under, opaque(r(1), OPAQUE), opaque(r(1), ALMOST_OPAQUE)],
            ),
            want: all,
        },
        SolidCase {
            name: "opaque over opaque: the range starts at the last",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![],
                vec![
                    under,
                    opaque(r(1), OPAQUE),
                    opaque(r(1), Color::new(200, 10, 10, 255)),
                ],
            ),
            want: |_, _, _| 2,
        },
        SolidCase {
            name: "a solid key under a translucent one",
            fills: vec![base(), base()],
            frame: solid_frame(
                size,
                vec![],
                vec![
                    under,
                    opaque(r(1), OPAQUE),
                    instance(r(0), 0, 0, TRANSLUCENT, 0),
                ],
            ),
            want: all,
        },
        SolidCase {
            name: "a full tile from a carry alone: one upward edge, open",
            fills: vec![
                base(),
                fill(
                    vec![Segment::new(-4 * S, 40 * S, -4 * S, -4 * S)],
                    FillRule::NonZero,
                ),
            ],
            frame: solid_frame(size, vec![], vec![under, opaque(r(1), OPAQUE)]),
            want: all,
        },
    ];
    let small = SurfaceSize::new(30, 30);
    cases.push(SolidCase {
        name: "tiles partly beyond the surface, clipped to it",
        fills: vec![base(), base()],
        frame: solid_frame(
            small,
            vec![],
            vec![
                under,
                Instance {
                    clip: Rect::of_surface(small),
                    ..opaque(r(1), OPAQUE)
                },
            ],
        ),
        want: all,
    });
    cases.push(SolidCase {
        name: "an entry beyond the surface's right edge",
        fills: vec![base(), fill(rect(-4, -4, 31, 40), FillRule::NonZero)],
        frame: solid_frame(small, vec![], vec![under, opaque(r(1), OPAQUE)]),
        want: |t, tx, _| u32::from((tx + 1) * t <= 30),
    });
    // A surface 30 wide and 26 high, a multiple of no tile size, so its
    // bottom-row and right-column tiles are partial. Fill 2 covers it
    // exactly down to its bottom edge (and past its other sides, where
    // a vertical edge would put an entry in a tile): its rows of the
    // bottom tiles below the surface are empty, which must not count.
    let edge = SurfaceSize::new(30, 26);
    let to_bottom = || {
        vec![
            base(),
            base(),
            fill(rect(-4, -4, 40, 26), FillRule::NonZero),
        ]
    };
    cases.push(SolidCase {
        name: "partial edge tiles, an opaque fill ending at the bottom edge",
        fills: to_bottom(),
        frame: solid_frame(edge, vec![], vec![under, opaque(r(2), OPAQUE)]),
        want: all,
    });
    cases.push(SolidCase {
        name: "partial edge tiles, a group clip ending at the bottom edge",
        fills: to_bottom(),
        frame: solid_frame(
            edge,
            vec![group(0, 255, Some((r(2), 0, 0)))],
            vec![
                under,
                Instance {
                    group: 1,
                    ..opaque(r(1), OPAQUE)
                },
            ],
        ),
        want: all,
    });
    // Groups on the opaque instance's chain: each differs from "in a
    // pass-through group without a clip" or "in a pass-through group
    // whose clip covers every tile" by one property. Fill 2 is a clip
    // whose rows from 30 down are empty.
    let grouped = |groups: Vec<Group>, g: u32| {
        solid_frame(
            size,
            groups,
            vec![
                under,
                Instance {
                    group: g,
                    ..opaque(r(1), OPAQUE)
                },
            ],
        )
    };
    let fills3 = || {
        vec![
            base(),
            base(),
            fill(rect(-4, -4, 40, 30), FillRule::NonZero),
        ]
    };
    cases.extend([
        SolidCase {
            name: "in a group of opacity 254",
            fills: fills3(),
            frame: grouped(vec![group(0, 254, None)], 1),
            want: none,
        },
        SolidCase {
            name: "in a group whose clip cuts the bottom tiles",
            fills: fills3(),
            frame: grouped(vec![group(0, 255, Some((r(2), 0, 0)))], 1),
            want: |t, _, ty| u32::from((ty + 1) * t <= 30),
        },
        SolidCase {
            name: "in a pass-through group nested in a group of opacity 254",
            fills: fills3(),
            frame: grouped(vec![group(0, 254, None), group(1, 255, None)], 2),
            want: none,
        },
        SolidCase {
            name: "in a pass-through group nested in a pass-through group",
            fills: fills3(),
            frame: grouped(vec![group(0, 255, None), group(1, 255, None)], 2),
            want: all,
        },
        SolidCase {
            name: "in nested groups whose clips both cover every tile",
            fills: fills3(),
            frame: grouped(
                vec![
                    group(0, 255, Some((r(1), 0, 0))),
                    group(1, 255, Some((r(1), 0, 0))),
                ],
                2,
            ),
            // The outer group's clip key stays: only `under` is skipped.
            want: all,
        },
        SolidCase {
            name: "a clipped group's earlier instance stays",
            fills: fills3(),
            frame: solid_frame(
                size,
                vec![group(0, 255, Some((r(1), 0, 0)))],
                vec![
                    under,
                    instance(r(0), 0, 0, TRANSLUCENT, 1),
                    Instance {
                        group: 1,
                        ..opaque(r(1), OPAQUE)
                    },
                ],
            ),
            // The range starts at the group's clip key, before its first
            // (translucent) instance: only `under` is skipped.
            want: all,
        },
    ]);
    // A red opaque instance under a blue opaque one whose fill is
    // [`beyond`]'s rectangle and a sliver from (2, 8.25) to (14, 8.75),
    // both clockwise, so the sliver's left edge runs the same way as the
    // rectangle's. Row 8 carries 48 into the tiles between x = 2 and
    // x = 14 that hold no entry (at T4, the tiles from x = 4 to x = 11):
    // under even-odd 48 mod 64 is not 32, so the blue key is not solid
    // there and the red stays (cpu gives row 8 there half blue over red);
    // under non-zero 48 ≥ 32 is full and the red is skipped.
    //
    // Mutation checked: with the even-odd test `(c % 64) >= 32` in place
    // of `== 32`, in `place.metal` and in `model/solid.rs` each, the
    // even-odd case fails at T4 (the mark, and row 8's pixels).
    const SOLID_RED: Color = Color::new(255, 0, 0, 255);
    const SOLID_BLUE: Color = Color::new(0, 0, 255, 255);
    let sliver_fill = |rule| {
        let (x0, y0, x1, y1) = (2 * S, 8 * S + S / 4, 14 * S, 8 * S + 3 * S / 4);
        let mut s = beyond();
        s.extend([
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ]);
        vec![base(), fill(s, rule)]
    };
    let red_blue = solid_frame(
        size,
        vec![],
        vec![opaque(r(0), SOLID_RED), opaque(r(1), SOLID_BLUE)],
    );
    cases.extend([
        SolidCase {
            name: "even-odd, a sliver carrying 48 into row 8",
            fills: sliver_fill(FillRule::EvenOdd),
            frame: red_blue.clone(),
            // Not solid in row 8's tiles from x = 2 to x = 14.
            want: |t, tx, ty| u32::from(!(ty == 8 / t && tx * t <= 14 && (tx + 1) * t > 2)),
        },
        SolidCase {
            name: "non-zero, a sliver carrying 48 into row 8",
            fills: sliver_fill(FillRule::NonZero),
            frame: red_blue,
            // Not solid only in row 8's tiles holding the sliver's
            // vertical edges.
            want: |t, tx, ty| u32::from(!(ty == 8 / t && (tx == 2 / t || tx == 14 / t))),
        },
    ]);
    // A red opaque instance under an opaque one whose clip rectangle is
    // one pixel inside the surface on one side: the tiles on that side
    // keep the red (cpu gives that column or row red).
    //
    // Mutation checked: with the left, top or right comparison of the
    // clip rectangle with the tile loosened by one, in `place.metal` and
    // in `model/solid.rs` each, the case of that side fails (the mark,
    // and the pixels of the cut tiles).
    let clipped = |clip: Rect| {
        solid_frame(
            size,
            vec![],
            vec![
                opaque(r(0), SOLID_RED),
                Instance {
                    clip,
                    ..opaque(r(1), OPAQUE)
                },
            ],
        )
    };
    cases.extend([
        SolidCase {
            name: "clip rectangle cuts the left tiles",
            fills: vec![base(), base()],
            frame: clipped(Rect::new(1, 0, 32, 32)),
            want: |_, tx, _| u32::from(tx != 0),
        },
        SolidCase {
            name: "clip rectangle cuts the top tiles",
            fills: vec![base(), base()],
            frame: clipped(Rect::new(0, 1, 32, 32)),
            want: |_, _, ty| u32::from(ty != 0),
        },
        SolidCase {
            name: "clip rectangle cuts the right tiles",
            fills: vec![base(), base()],
            frame: clipped(Rect::new(0, 0, 31, 32)),
            want: |t, tx, _| u32::from(tx != 31 / t),
        },
    ]);
    cases
}

/// [`SolidStaged::run`] for every [`solid_cases`] case at every tile size,
/// then for every per-stage scene at every tile size and damage list.
pub fn all_solid_staged() -> Vec<SolidStaged> {
    let mut runs = Vec::new();
    for case in solid_cases() {
        for tile in TileSize::ALL {
            runs.push(SolidStaged::run(case.name, &case.fills, &case.frame, tile));
        }
    }
    for scene in scenes() {
        for tile in TileSize::ALL {
            for (d, damage) in damages().into_iter().enumerate() {
                let mut frame = scene.frame.clone();
                frame.damage = damage;
                let what = format!("{}, damage {d}", scene.name);
                runs.push(SolidStaged::run(&what, &scene.fills, &frame, tile));
            }
        }
    }
    runs
}

// -------------------------------------------------------- batch items

use spinext_core::layout::BatchItem;

fn batch_item_field(i: &BatchItem, f: &str) -> u32 {
    match f {
        "segment" => i.segment,
        "first" => i.first,
        _ => panic!("BatchItem has no field {f}"),
    }
}

/// The item side of a batch (design/008): the item table and the count
/// step's output, one word per item.
pub fn item_buffers(items: &[BatchItem], counts: &[u32]) -> Vec<Buffer> {
    vec![
        Buffer::structs("batch items", BatchItem::LAYOUT, items, batch_item_field),
        Buffer::words32("item counts", Kind::Words("count"), counts),
    ]
}

/// The surface the long segments span: 1280 × 800 pixels.
pub const LONG_SURFACE: SurfaceSize = SurfaceSize::new(1280, 800);

/// `segments` and each of them reversed, as one open fill under
/// NonZero.
fn both_ways(segments: &[Segment]) -> PreparedFill {
    fill(
        segments.iter().flat_map(|&s| [s, reversed(s)]).collect(),
        FillRule::NonZero,
    )
}

/// Fills of long segments across [`LONG_SURFACE`], each segment also
/// reversed (design/008, "Steps"): a full-height vertical edge, the
/// full-surface diagonals, a full-width near-horizontal line, and
/// segments through grid corners (lattice points of the 32-subpixel
/// grid), at slopes 1, 2, 2/3 and 1/3, with end points on and off the
/// grid.
pub fn long_fills() -> Vec<(&'static str, PreparedFill)> {
    let (w, h) = (
        LONG_SURFACE.width as i32 * S,
        LONG_SURFACE.height as i32 * S,
    );
    vec![
        (
            "full-height vertical edge",
            both_ways(&[Segment::new(20_000, 0, 20_000, h)]),
        ),
        (
            "full-surface diagonals",
            both_ways(&[Segment::new(0, 0, w, h), Segment::new(w, 0, 0, h)]),
        ),
        (
            "full-width near-horizontal line",
            both_ways(&[Segment::new(0, h / 2 + 5, w, h / 2 + 40)]),
        ),
        (
            "through grid corners",
            both_ways(&[
                Segment::new(10 * S, 10 * S, 500 * S, 500 * S),
                Segment::new(3 * S - 7, 3 * S - 7, 400 * S + 11, 400 * S + 11),
                Segment::new(0, 0, 300 * S, 600 * S),
                Segment::new(S + 13, 2 * S + 26, 301 * S + 13, 602 * S + 26),
                Segment::new(0, 0, 600 * S, 400 * S),
                Segment::new(-5 * S, 7 * S, 895 * S, 307 * S),
            ]),
        ),
    ]
}

/// R20's largest coordinate.
const LIMIT: i32 = 1 << 20;

/// `f` moved by (`dx`, `dy`) pixels.
fn moved_by(f: &PreparedFill, dx: i32, dy: i32) -> PreparedFill {
    fill(
        f.segments
            .iter()
            .map(|s| Segment::new(s.x0 + dx * S, s.y0 + dy * S, s.x1 + dx * S, s.y1 + dy * S))
            .collect(),
        f.rule,
    )
}

/// A triangle over the whole of R20's range.
fn huge_triangle() -> PreparedFill {
    fill(
        vec![
            Segment::new(-LIMIT, -LIMIT, LIMIT, LIMIT),
            Segment::new(LIMIT, LIMIT, -LIMIT, LIMIT),
            Segment::new(-LIMIT, LIMIT, -LIMIT, -LIMIT),
        ],
        FillRule::NonZero,
    )
}

/// The hand-made batches of `model_batch.rs` and `gpu_batch.rs`, by
/// name: each small fill alone, the huge fill alone, pairs, the same fill
/// twice, every hand-made fill, and 330 small fills moved about with the
/// huge one last.
pub fn hand_fill_batches() -> Vec<(String, Vec<PreparedFill>)> {
    let one_piece = fill(vec![Segment::new(8, 40, 8, 52)], FillRule::NonZero);
    let small: Vec<(&str, PreparedFill)> = vec![
        ("empty", fill(vec![], FillRule::NonZero)),
        (
            "only horizontal",
            fill(
                vec![Segment::new(0, 5 * S, 10 * S, 5 * S)],
                FillRule::EvenOdd,
            ),
        ),
        ("only cancelling", only_cancelling(FillRule::NonZero)),
        ("cancel rows, non-zero", cancel_rows(FillRule::NonZero)),
        ("cancel rows, even-odd", cancel_rows(FillRule::EvenOdd)),
        ("open twice", open_twice(FillRule::NonZero)),
        ("one piece", one_piece.clone()),
        ("triangle", triangle()),
        ("overlap", overlap()),
        ("horizontal pieces", horizontal_pieces(FillRule::NonZero)),
        ("negative", fill(rect(-20, -7, -3, 5), FillRule::NonZero)),
    ];
    let mut out: Vec<(String, Vec<PreparedFill>)> = small
        .iter()
        .map(|(name, f)| (format!("{name} alone"), vec![f.clone()]))
        .collect();
    out.push(("huge alone".into(), vec![huge_triangle()]));
    out.push((
        "empty, triangle".into(),
        vec![fill(vec![], FillRule::EvenOdd), triangle()],
    ));
    out.push(("triangle twice".into(), vec![triangle(), triangle()]));
    out.push((
        "one piece, huge, one piece".into(),
        vec![one_piece.clone(), huge_triangle(), one_piece],
    ));
    let mut all: Vec<PreparedFill> = small.iter().map(|(_, f)| f.clone()).collect();
    all.push(huge_triangle());
    all.push(triangle());
    out.push(("every hand-made fill".into(), all));
    let mut many = Vec::new();
    for k in 0..330 {
        let f = &small[k % small.len()].1;
        many.push(moved_by(
            f,
            (k as i32 * 37) % 211 - 90,
            (k as i32 * 53) % 149 - 60,
        ));
    }
    many.push(huge_triangle());
    out.push(("330 small fills and the huge one".into(), many));
    out
}

/// The batches of long segments: each of [`long_fills`] alone, and all
/// of them together.
pub fn long_fill_batches() -> Vec<(String, Vec<PreparedFill>)> {
    let long = long_fills();
    let mut out: Vec<(String, Vec<PreparedFill>)> = long
        .iter()
        .map(|(name, f)| ((*name).to_owned(), vec![f.clone()]))
        .collect();
    out.push((
        "every long fill".into(),
        long.into_iter().map(|(_, f)| f).collect(),
    ));
    out
}
