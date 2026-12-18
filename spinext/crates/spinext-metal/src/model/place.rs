// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The place stage (design/006, "Stage 3") and the per-render inputs the
//! CPU builds for it: the damaged tiles and bitmask ([`Damage`]), the
//! instance and group tables ([`FrameTables`]) and the place items
//! ([`place_items`]).
//!
//! [`place`] runs the stage's three dispatches as three loops: *count*
//! decides 0 or 1 for every (item, tile) candidate, *scan* turns those
//! into positions, and *write* recomputes each candidate and writes its
//! key and record at its position. Candidates are numbered by the items'
//! prefix, tiles row-major within an item, so every key's position, and
//! its record index, which is the same number, follow from the frame.

use spinext_core::layout::{
    COUNT_ERROR, COUNT_ROWS, COUNT_TOTAL, GroupRow, InstanceRow, KEY, NO_CLIP, PlaceItem,
    RasterHeader, SLOT_CLIP, SLOT_INSTANCE, TILE_TX, TILE_TY, WHO_CLIP, WHO_EDGE, WHO_INDEX,
    damage_bit, record_words,
};
use spinext_core::{Frame, RasterId, Rect, SurfaceSize, TileSize, grow_damage};

use super::pool::PoolView;

/// [`GroupRow::first_instance`] of a group that no instance's chain
/// contains.
pub const NO_INSTANCE: u32 = u32::MAX;

/// D_T in whole tiles: its box, its tiles and its bitmask.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    /// The box's leftmost tile column, inclusive; 0 when D_T is empty.
    pub tx0: u32,
    /// The box's top tile row, inclusive; 0 when D_T is empty.
    pub ty0: u32,
    /// The box's right tile column, exclusive; 0 when D_T is empty.
    pub tx1: u32,
    /// The box's bottom tile row, exclusive; 0 when D_T is empty.
    pub ty1: u32,
    /// The damaged tiles as [`TILE`](spinext_core::layout::TILE) words, row-major.
    pub tiles: Vec<u32>,
    /// One bit per tile of the box ([`damage_bit`]).
    pub bitmask: Vec<u32>,
}

impl Damage {
    /// R43: the tiles of the written set of `damage` at tile size `tile`
    /// on a surface of `size`.
    pub fn of(damage: &[Rect], tile: TileSize, size: SurfaceSize) -> Self {
        let t = tile.pixels() as i32;
        let grown = grow_damage(damage, tile, size);
        // Each grown rectangle in tiles: its edges are multiples of T
        // except where the surface cut it.
        let in_tiles: Vec<[u32; 4]> = grown
            .iter()
            .map(|r| {
                [
                    (r.x0 / t) as u32,
                    (r.y0 / t) as u32,
                    ((r.x1 + t - 1) / t) as u32,
                    ((r.y1 + t - 1) / t) as u32,
                ]
            })
            .collect();
        let Some(first) = in_tiles.first() else {
            return Self::default();
        };
        let mut d = Self {
            tx0: first[0],
            ty0: first[1],
            tx1: first[2],
            ty1: first[3],
            ..Self::default()
        };
        for r in &in_tiles {
            d.tx0 = d.tx0.min(r[0]);
            d.ty0 = d.ty0.min(r[1]);
            d.tx1 = d.tx1.max(r[2]);
            d.ty1 = d.ty1.max(r[3]);
        }
        let n = (d.width() * d.height()) as usize;
        d.bitmask = vec![0; n.div_ceil(32)];
        d.tiles.reserve(n);
        for r in &in_tiles {
            for ty in r[1]..r[3] {
                for tx in r[0]..r[2] {
                    let (w, b) = damage_bit(tx - d.tx0, ty - d.ty0, d.width());
                    d.bitmask[w as usize] |= 1 << b;
                }
            }
        }
        for ty in d.ty0..d.ty1 {
            for tx in d.tx0..d.tx1 {
                if d.contains(tx, ty) {
                    d.tiles
                        .push((TILE_TY.put(ty.into()) | TILE_TX.put(tx.into())) as u32);
                }
            }
        }
        d
    }

    /// The box's width in tiles.
    pub fn width(&self) -> u32 {
        self.tx1 - self.tx0
    }

    /// The box's height in tiles.
    pub fn height(&self) -> u32 {
        self.ty1 - self.ty0
    }

    /// Whether surface tile (`tx`, `ty`) is damaged.
    pub fn contains(&self, tx: u32, ty: u32) -> bool {
        if !(self.tx0..self.tx1).contains(&tx) || !(self.ty0..self.ty1).contains(&ty) {
            return false;
        }
        let (w, b) = damage_bit(tx - self.tx0, ty - self.ty0, self.width());
        self.bitmask[w as usize] >> b & 1 == 1
    }

    /// The index in the box, row-major, of surface tile (`tx`, `ty`).
    pub fn index(&self, tx: u32, ty: u32) -> usize {
        ((ty - self.ty0) * self.width() + (tx - self.tx0)) as usize
    }
}

/// The frame as the per-render stages read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameTables {
    /// One row per instance, in z-order.
    pub instances: Vec<InstanceRow>,
    /// Row 0 the root (parent 0, opacity 255, depth 0, first instance 0,
    /// no clip), then one row per group.
    pub groups: Vec<GroupRow>,
    /// The background colour as an `RGBA8` word.
    pub background: u32,
}

/// The `RGBA8` word of a colour.
pub fn rgba8(color: spinext_core::Color) -> u32 {
    u32::from_le_bytes(color.to_bytes())
}

/// The frame tables of `frame`, with `header_of` giving each raster's
/// header index. Checks nothing: the caller validates the frame.
/// Each group's depth is its parent's plus one, and its first instance
/// is the lowest instance whose chain contains it, or [`NO_INSTANCE`].
pub fn frame_tables(frame: &Frame, header_of: impl Fn(RasterId) -> u32) -> FrameTables {
    let mut groups = Vec::with_capacity(frame.groups.len() + 1);
    groups.push(GroupRow {
        parent: 0,
        opacity: 255,
        depth: 0,
        first_instance: 0,
        clip_header: NO_CLIP,
        ..GroupRow::default()
    });
    for g in &frame.groups {
        let depth = groups[g.parent as usize].depth + 1;
        let (clip_header, clip_dx, clip_dy) = match g.clip {
            Some(c) => (header_of(c.raster), c.dx, c.dy),
            None => (NO_CLIP, 0, 0),
        };
        groups.push(GroupRow {
            parent: g.parent,
            opacity: g.opacity.into(),
            depth,
            first_instance: NO_INSTANCE,
            clip_header,
            clip_dx,
            clip_dy,
            reserved0: 0,
        });
    }
    let mut instances = Vec::with_capacity(frame.instances.len());
    for (k, ins) in frame.instances.iter().enumerate() {
        let mut g = ins.group;
        while g != 0 {
            let row = &mut groups[g as usize];
            if row.first_instance != NO_INSTANCE {
                // Its ancestors were reached from an earlier instance.
                break;
            }
            row.first_instance = k as u32;
            g = row.parent;
        }
        instances.push(InstanceRow {
            header: header_of(ins.raster),
            dx: ins.dx,
            dy: ins.dy,
            color: rgba8(ins.color),
            opacity: ins.opacity.into(),
            clip_x0: ins.clip.x0,
            clip_y0: ins.clip.y0,
            clip_x1: ins.clip.x1,
            clip_y1: ins.clip.y1,
            group: ins.group,
            reserved0: 0,
            reserved1: 0,
        });
    }
    FrameTables {
        instances,
        groups,
        background: rgba8(frame.background),
    }
}

/// A [`WHO`](spinext_core::layout::WHO) word naming group `g`'s clip.
pub fn clip_who(g: u32) -> u32 {
    (WHO_CLIP.put(1) | WHO_INDEX.put(g.into())) as u32
}

/// The raster offset and clip rectangle (none for a group's clip) of the
/// item `who` names.
pub(crate) fn item_geometry(tables: &FrameTables, who: u32) -> (i64, i64, Option<[i64; 4]>) {
    let index = WHO_INDEX.get(who.into()) as usize;
    if WHO_CLIP.get(who.into()) == 1 {
        let g = &tables.groups[index];
        (g.clip_dx.into(), g.clip_dy.into(), None)
    } else {
        let k = &tables.instances[index];
        let clip = [k.clip_x0, k.clip_y0, k.clip_x1, k.clip_y1].map(i64::from);
        (k.dx.into(), k.dy.into(), Some(clip))
    }
}

/// The tiles [⌊a / T⌋, ⌈b / T⌉) that meet the pixels [a, b).
pub(crate) fn tiles_of(a: i64, b: i64, t: i64) -> (i64, i64) {
    (a.div_euclid(t), -(-b).div_euclid(t))
}

/// The order of a frame's place items, as `(who, header, k)`: the
/// [`WHO`](spinext_core::layout::WHO) word, the raster header and the
/// instance index each item's keys carry. The instances come in
/// ascending index, each clipped group with an instance just before the
/// item of its first instance (its `k`), and clipped groups with the
/// same first instance in ascending group index, outermost first (R13
/// gives a parent a lower index). The one function that decides the
/// order: [`place_items`] and [`super::packed::place_items_from_bounds`]
/// (and so the bands) build their items from it.
///
/// Place writes a tile's keys in item order, so with this order they
/// are already in (`k`, slot) order within every tile, and a stable sort
/// on the tile fields alone gives the bytes of the sort on every sorted
/// field (design/010, "Why the bytes are the same").
pub fn item_order(tables: &FrameTables) -> Vec<(u32, u32, u32)> {
    let mut clips: Vec<(u32, u32, u32)> = tables
        .groups
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, row)| row.clip_header != NO_CLIP && row.first_instance != NO_INSTANCE)
        .map(|(g, row)| (clip_who(g as u32), row.clip_header, row.first_instance))
        .collect();
    // Stable: ties keep ascending group index.
    clips.sort_by_key(|&(_, _, k)| k);
    let mut items = Vec::with_capacity(clips.len() + tables.instances.len());
    let mut next = clips.into_iter().peekable();
    for (k, row) in tables.instances.iter().enumerate() {
        let k = k as u32;
        while let Some(clip) = next.next_if(|&(_, _, f)| f == k) {
            items.push(clip);
        }
        items.push((k, row.header, k));
    }
    items
}

/// The place items of a frame in [`item_order`]'s order, each with its
/// tile rectangle and the exclusive prefix of the rectangles' tile
/// counts.
///
/// An item's rectangle is the tiles that meet its raster's box moved by
/// its offset (extended without bound to the right when the raster is
/// `open`), and that meet its clip rectangle cut by the surface (the
/// surface alone for a group's clip), and that lie in D_T's box. Each
/// bound is taken in whole tiles before they are intersected: a tile can
/// meet the box and the clip rectangle at different pixels, and still
/// have a key. An empty rectangle is (0, 0, 0, 0).
pub fn place_items(
    tables: &FrameTables,
    headers: &[RasterHeader],
    damage: &Damage,
    tile: TileSize,
    size: SurfaceSize,
) -> Vec<PlaceItem> {
    let t = i64::from(tile.pixels());
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    let mut prefix = 0u32;
    item_order(tables)
        .into_iter()
        .map(|(who, header, k)| {
            let hd = &headers[header as usize];
            let (dx, dy, clip) = item_geometry(tables, who);
            let clip = clip.unwrap_or([0, 0, w, h]);
            let mut rect = [0u32; 4];
            if hd.rows > 0 {
                let x0 = i64::from(hd.i0) + dx;
                let x1 = if hd.open == 1 {
                    i64::MAX / 2
                } else {
                    i64::from(hd.i1) + 1 + dx
                };
                let y0 = i64::from(hd.j0) + dy;
                let y1 = y0 + i64::from(hd.rows);
                let (cx0, cy0) = (clip[0].max(0), clip[1].max(0));
                let (cx1, cy1) = (clip[2].min(w), clip[3].min(h));
                if cx0 < cx1 && cy0 < cy1 {
                    let (bx0, bx1) = tiles_of(x0, x1, t);
                    let (by0, by1) = (y0.div_euclid(t), -(-y1).div_euclid(t));
                    let (ux0, ux1) = tiles_of(cx0, cx1, t);
                    let (uy0, uy1) = tiles_of(cy0, cy1, t);
                    let tx0 = bx0.max(ux0).max(damage.tx0.into());
                    let tx1 = bx1.min(ux1).min(damage.tx1.into());
                    let ty0 = by0.max(uy0).max(damage.ty0.into());
                    let ty1 = by1.min(uy1).min(damage.ty1.into());
                    if tx0 < tx1 && ty0 < ty1 {
                        rect = [tx0 as u32, ty0 as u32, tx1 as u32, ty1 as u32];
                    }
                }
            }
            let item = PlaceItem {
                who,
                header,
                k,
                prefix,
                tx0: rect[0],
                ty0: rect[1],
                tx1: rect[2],
                ty1: rect[3],
            };
            prefix += (rect[2] - rect[0]) * (rect[3] - rect[1]);
            item
        })
        .collect()
}

/// A [`KEY`]'s fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyFields {
    /// Tile row.
    pub ty: u32,
    /// Tile column.
    pub tx: u32,
    /// Instance index: the instance's own, or a group's first instance.
    pub k: u32,
    /// [`SLOT_CLIP`] or [`SLOT_INSTANCE`].
    pub slot: u32,
    /// The record index.
    pub record: u32,
}

/// Packs a [`KEY`]. Each value must fit its field.
pub fn pack_key(f: KeyFields) -> u64 {
    let put = |name: &str, v: u32| {
        let field = KEY.field(name);
        debug_assert!(u64::from(v) <= field.mask(), "{name} {v} does not fit");
        field.put(v.into())
    };
    put("ty", f.ty)
        | put("tx", f.tx)
        | put("k", f.k)
        | put("slot", f.slot)
        | put("record", f.record)
}

/// Unpacks a [`KEY`].
pub fn unpack_key(key: u64) -> KeyFields {
    let get = |name: &str| KEY.field(name).get(key) as u32;
    KeyFields {
        ty: get("ty"),
        tx: get("tx"),
        k: get("k"),
        slot: get("slot"),
        record: get("record"),
    }
}

/// Place's output buffers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// The keys written, in position order: at most the capacity.
    pub keys: Vec<u64>,
    /// `record_words(T)` words per key written; record r belongs to the
    /// key at position r.
    pub records: Vec<u32>,
    /// [`COUNT_TOTAL`] the true number of keys (which may exceed the
    /// capacity), [`COUNT_ERROR`] 0, then each tile row's keys, from the
    /// box's top.
    pub counts: Vec<u32>,
}

/// One candidate's key, without its record index, and its record.
struct Candidate {
    ty: u32,
    tx: u32,
    k: u32,
    slot: u32,
    record: Vec<u32>,
}

/// Computes candidate `c` of `item`: its tile, and whether it has a key,
/// with its record if so. The record's rows: for each of the tile's T
/// rows, in the raster's row, `first` is the pool index of the first
/// entry at or right of the tile's left column moved back by the offset,
/// `n` the number inside the tile and `carry` the `prefix` of the entry
/// before `first` in the row, or 0. A row outside the raster's rows is
/// (0, 0, 0).
fn candidate(
    item: &PlaceItem,
    c: u32,
    tables: &FrameTables,
    pool: &PoolView<'_>,
    damage: &Damage,
    t: u32,
) -> Option<Candidate> {
    let width = item.tx1 - item.tx0;
    let (tx, ty) = (item.tx0 + c % width, item.ty0 + c / width);
    if !damage.contains(tx, ty) {
        return None;
    }
    let h = &pool.headers[item.header as usize];
    let (dx, dy, _) = item_geometry(tables, item.who);
    let c0 = i64::from(tx * t) - dx;
    let c1 = c0 + i64::from(t);
    let mut record = vec![0u32; record_words(t) as usize];
    let (mut edge, mut any) = (false, false);
    for r in 0..t {
        let j = i64::from(ty * t + r) - dy;
        let Some((base, row)) = pool.row(h, j) else {
            continue;
        };
        let p = row.partition_point(|e| i64::from(e.i) < c0);
        let end = row.partition_point(|e| i64::from(e.i) < c1);
        let carry = if p > 0 { row[p - 1].prefix } else { 0 };
        let n = (end - p) as u32;
        let at = 1 + 3 * r as usize;
        record[at] = base + p as u32;
        record[at + 1] = n;
        record[at + 2] = carry as u32;
        edge |= n > 0;
        any |= n > 0 || carry != 0;
    }
    if !any {
        return None;
    }
    record[0] = item.who | WHO_EDGE.put(edge.into()) as u32;
    let clip = WHO_CLIP.get(item.who.into()) == 1;
    Some(Candidate {
        ty,
        tx,
        k: item.k,
        slot: if clip { SLOT_CLIP } else { SLOT_INSTANCE },
        record,
    })
}

/// The place stage: for every place item and every damaged tile of its
/// rectangle where its raster has an entry or a nonzero carry in some
/// row, one key and one record, at the position the scan gives it.
/// Writes keys and records only below `capacity`; the counts are true.
pub fn place(
    items: &[PlaceItem],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    damage: &Damage,
    tile: TileSize,
    capacity: u32,
) -> Placed {
    place_with(items, tables, pool, damage, tile, capacity, pack_key)
}

/// [`place`] with each key made by `pack` from its fields (`ty` and `tx`
/// the surface tile's, `record` its position).
pub(crate) fn place_with(
    items: &[PlaceItem],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    damage: &Damage,
    tile: TileSize,
    capacity: u32,
    pack: impl Fn(KeyFields) -> u64,
) -> Placed {
    let t = tile.pixels();
    let candidates = items
        .last()
        .map_or(0, |i| i.prefix + (i.tx1 - i.tx0) * (i.ty1 - i.ty0)) as usize;
    // The item of each candidate: the last item whose prefix is at most
    // the candidate's number.
    let item_of = |c: usize| items.partition_point(|i| i.prefix as usize <= c) - 1;

    // Count.
    let flags: Vec<u32> = (0..candidates)
        .map(|c| {
            let item = &items[item_of(c)];
            u32::from(candidate(item, c as u32 - item.prefix, tables, pool, damage, t).is_some())
        })
        .collect();

    // Scan.
    let mut positions = Vec::with_capacity(candidates);
    let mut total = 0u32;
    for &f in &flags {
        positions.push(total);
        total += f;
    }
    let mut counts = vec![0u32; COUNT_ROWS as usize + damage.height() as usize];
    counts[COUNT_TOTAL as usize] = total;
    counts[COUNT_ERROR as usize] = 0;

    // Write.
    let written = total.min(capacity) as usize;
    let words = record_words(t) as usize;
    let mut keys = vec![0u64; written];
    let mut records = vec![0u32; written * words];
    for c in 0..candidates {
        if flags[c] == 0 {
            continue;
        }
        let item = &items[item_of(c)];
        let cand = candidate(item, c as u32 - item.prefix, tables, pool, damage, t)
            .expect("the count found a key");
        counts[COUNT_ROWS as usize + (cand.ty - damage.ty0) as usize] += 1;
        let p = positions[c];
        if p >= capacity {
            continue;
        }
        keys[p as usize] = pack(KeyFields {
            ty: cand.ty,
            tx: cand.tx,
            k: cand.k,
            slot: cand.slot,
            record: p,
        });
        records[p as usize * words..][..words].copy_from_slice(&cand.record);
    }
    Placed {
        keys,
        records,
        counts,
    }
}
