// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The per-stage check tests itself, without a GPU (design/006, "Testing
//! plan": deliberately faulty models must each fail the stage check that
//! names their fault, as `spinext-sort/tests/faulty.rs` does for the
//! sort).
//!
//! The GPU stage tests (`gpu_render.rs`) feed each Metal stage the
//! model's input buffers from `stage_check::Staged` and compare its output
//! with the model's through `stage_check::compare`. Here:
//!
//! - `Staged`'s buffers are the ones `ModelRenderer`'s accessors return,
//!   so the GPU tests compare with the model itself;
//! - the scenes reach what the stage checks need (tied clip keys, pixels
//!   of several pieces, open rows whose fill rules give different pixels,
//!   carries, clip keys before their group's first instance, pieces of
//!   cover 0, pixels whose pieces cancel, empty rasters);
//! - the model's buffers, damaged as a faulty stage would damage them,
//!   fail the comparison, which names the buffer, the element and the
//!   field;
//! - the forced capacity the GPU tests use makes every play of the
//!   equals-`cpu` cases band;
//! - the banded plays change every damaged pixel each frame and draw
//!   at least three bands, a row split by columns in the split plays;
//! - the model's banded renders, with the last band's pass dropped, fail
//!   the comparison of the target at a pixel of that band.

mod common;
mod stage_check;

use spinext_core::layout::{
    COUNT_ROWS, COUNT_TOTAL, KEY, PIECE_KEY, PIECE_SORT_LO, SLOT_CLIP, SLOT_INSTANCE, TILE,
    record_words,
};
use spinext_core::{FillRule, RasterId, Renderer, Target, TileSize, in_written_set};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::ModelRenderer;
use spinext_metal::model::band::{self, Band};
use spinext_metal::model::composite::{self, CompositeInputs, Rgba8};
use spinext_metal::model::place::{self, Damage};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::{rasterize, sort};

use common::{generated_cases, multiapp_cases, rounded_multiapp_cases};
use stage_check::{
    BANDED_PLAYS, BANDED_SURFACE, BandedCapacity, BandedDamage, Buffer, MODES, Mismatch, Staged,
    all_staged, banded_fills, banded_frames, banded_play, compare, composite_buffers,
    forced_capacity, place_buffers, rasterize_buffers, scenes, segment_buffers, sort_buffers,
};

/// Whether pixel (x, y) is in D_T of `s`.
fn in_damage(s: &Staged, x: u32, y: u32) -> bool {
    let t = s.tile.pixels();
    s.damage.tiles.iter().any(|&w| {
        let tx = TILE.field("tx").get(w.into()) as u32;
        let ty = TILE.field("ty").get(w.into()) as u32;
        (tx * t..(tx + 1) * t).contains(&x) && (ty * t..(ty + 1) * t).contains(&y)
    })
}

/// The model's rasterize buffers for `fill`.
fn rasterized(fill: &spinext_core::PreparedFill) -> Vec<Buffer> {
    let segments = rasterize::segments_of(fill);
    let pieces = rasterize::emit_pieces(&segments);
    let sorted = rasterize::sort_pieces(&pieces);
    let raster = rasterize::reduce(&sorted, rasterize::rule_word(fill.rule));
    rasterize_buffers(&pieces, &sorted, &raster)
}

/// Every stage's output buffers of one staged render.
fn outputs(s: &Staged) -> Vec<Buffer> {
    let mut out = place_buffers(&s.placed, s.tile);
    out.extend(sort_buffers(&s.sorted));
    out.extend(segment_buffers(&s.ranges));
    let mut composite = composite_buffers(&s.target_out, &s.counts_out, s.size.width);
    composite[1].name = "counts after composite";
    out.extend(composite);
    out
}

/// The buffer named `name` in `buffers`.
fn buffer<'a>(buffers: &'a mut [Buffer], name: &str) -> &'a mut Buffer {
    buffers
        .iter_mut()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("no buffer {name}"))
}

/// Requires `compare(faulty, model)` to fail and name `buffer`,
/// `element` and `field`.
#[track_caller]
fn assert_named(faulty: &[Buffer], model: &[Buffer], buffer: &str, element: usize, field: &str) {
    let m: Mismatch = match compare(faulty, model) {
        Ok(()) => panic!("the faulty {buffer} passed the comparison"),
        Err(m) => m,
    };
    let text = m.to_string();
    assert_eq!(
        (m.buffer, m.element, m.field.as_str()),
        (buffer, element, field),
        "{text}"
    );
    assert!(
        text.contains(&format!("`{buffer}`, element {element}")) && text.contains(field),
        "the message does not name the fault: {text}"
    );
}

// ------------------------------------------------------- the helpers

/// `Staged`'s buffers are `ModelRenderer`'s: for every scene, tile size
/// and damage list, the raster pool's entry lists, row tables and
/// headers, the place items, keys, records, counts, sorted keys and tile
/// ranges equal the accessors' after a render, and the target buffer
/// after composite has the render's pixels in D_T and the pattern
/// elsewhere. Each staged render compares equal to itself.
#[test]
fn staged_buffers_are_the_models() {
    for (scene, runs) in all_staged() {
        for s in &runs {
            let what = &s.what;
            let mut m = ModelRenderer::new();
            for f in &scene.fills {
                m.rasterize(f).expect("rasterize");
            }
            let frame = &s.frame;
            let mut target = Target::new(frame.size);
            m.render(frame, s.tile, &mut target)
                .unwrap_or_else(|e| panic!("{what}: render: {e}"));
            for n in 0..scene.fills.len() as u32 {
                let id = spinext_core::RasterId(n);
                assert_eq!(
                    m.raster_header(id),
                    Some(s.pool.header(n)),
                    "{what}: header {n}"
                );
                assert_eq!(
                    m.raster_entries(id),
                    Some(s.pool.entries(n)),
                    "{what}: entries {n}"
                );
                assert_eq!(
                    m.raster_row_starts(id),
                    Some(s.pool.row_starts(n)),
                    "{what}: row starts {n}"
                );
            }
            assert_eq!(m.place_items(), s.items, "{what}: place items");
            assert_eq!(m.keys(), s.placed.keys, "{what}: keys");
            assert_eq!(m.records(), s.placed.records, "{what}: records");
            assert_eq!(m.sorted_keys(), s.sorted, "{what}: sorted keys");
            assert_eq!(m.tile_ranges(), s.ranges, "{what}: tile ranges");
            assert_eq!(m.counts(), s.counts_out, "{what}: counts");
            let w = s.size.width;
            for y in 0..s.size.height {
                for x in 0..w {
                    let q = (y * w + x) as usize;
                    let want = if in_damage(s, x, y) {
                        u32::from_le_bytes(target.as_bytes()[4 * q..4 * q + 4].try_into().unwrap())
                    } else {
                        s.target_in[q]
                    };
                    assert_eq!(s.target_out[q], want, "{what}: pixel ({x}, {y})");
                }
            }
            let all = outputs(s);
            assert_eq!(compare(&all, &all), Ok(()), "{what}");
        }
    }
}

/// The scenes reach what the faulty cases below and the GPU stage tests
/// need: a pixel with two pieces of different cover or area; two clip
/// keys tied on k in one tile; a clip key followed by its group's first
/// instance in a tile; a record row with a nonzero carry; open rows under
/// both rules, whose pixels differ when the even-odd raster is drawn under
/// non-zero instead; some render with at least two keys (for the overflow
/// variants); an empty damage list; and, under each rule, a piece of
/// cover 0 (and no piece (0, 0), which R26 does not contribute), a pixel
/// whose pieces cancel to (0, 0) between two entries of its row, a row
/// inside the raster whose pieces all cancel, and a fill of pieces whose
/// raster is empty, the last three dropped by the model.
#[test]
fn scenes_reach_what_the_checks_need() {
    let all = all_staged();
    let any = |f: &dyn Fn(&Staged) -> bool| all.iter().flat_map(|(_, r)| r).any(f);
    assert!(
        scenes()
            .iter()
            .flat_map(|s| &s.fills)
            .any(|f| equal_pixel_pair(&rasterized(f)).is_some()),
        "no pixel of two different pieces"
    );
    assert!(any(&|s| tied_clip_keys(s).is_some()), "no tied clip keys");
    assert!(
        any(&|s| clip_then_instance(s).is_some()),
        "no clip key before its first instance"
    );
    assert!(any(&|s| carry_row(s).is_some()), "no nonzero carry");
    assert!(
        any(&|s| s.total() >= 2 && !s.ranges.is_empty()),
        "no render of two keys"
    );
    assert!(any(&|s| s.damage.tiles.is_empty()), "no empty damage");

    let fills: Vec<_> = scenes().into_iter().flat_map(|s| s.fills).collect();
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        let of_rule = || fills.iter().filter(|f| f.rule == rule);
        assert!(
            of_rule().any(|f| coverless_piece(&rasterized(f)).is_some()),
            "{rule:?}: no piece of cover 0"
        );
        assert!(
            of_rule()
                .flat_map(|f| stages(f).0)
                .all(|k| !matches!(rasterize::unpack_piece(k), (_, _, 0, 0))),
            "{rule:?}: a piece (0, 0)"
        );
        assert!(
            of_rule().any(|f| cancelled_between(f).is_some()),
            "{rule:?}: no cancelling pixel between two entries"
        );
        assert!(
            of_rule().any(|f| cancelled_row(f).is_some()),
            "{rule:?}: no cancelling row inside a raster"
        );
        assert!(
            of_rule().any(|f| {
                let (pieces, _, raster) = stages(f);
                !pieces.is_empty() && raster.entries.is_empty() && raster.header.rows == 0
            }),
            "{rule:?}: no fill of cancelling pieces only"
        );
    }

    let open = stage_check::open();
    let rules: Vec<_> = open.fills.iter().map(|f| f.rule).collect();
    assert_eq!(&rules[..2], [FillRule::NonZero, FillRule::EvenOdd]);
    let mut frame = open.frame.clone();
    frame.damage = stage_check::damages()[0].clone();
    for f in &open.fills[..2] {
        let segments = rasterize::segments_of(f);
        let (raster, _) = rasterize::rasterize(&segments, rasterize::rule_word(f.rule));
        assert_eq!(raster.header.open, 1, "the open fill is open");
    }
    let mut swapped = open.fills.clone();
    swapped[1].rule = FillRule::NonZero;
    for tile in TileSize::ALL {
        let a = Staged::run("open", &open.fills, &frame, tile);
        let b = Staged::run("open, even-odd drawn as non-zero", &swapped, &frame, tile);
        assert_ne!(
            a.target_out,
            b.target_out,
            "T{}: the rules agree",
            tile.pixels()
        );
    }
}

/// The forced capacity of the GPU forced-capacity cases: on the model,
/// every play of the equals-`cpu` cases (each tile size, both modes) has
/// a render with more keys than the capacity, so that render bands.
#[test]
fn forced_capacity_makes_every_play_band() {
    let mut cases = generated_cases();
    cases.extend(multiapp_cases(None));
    cases.extend(rounded_multiapp_cases());
    for case in &cases {
        for tile in TileSize::ALL {
            for (reuse, damage) in MODES {
                let f = forced_capacity(&case.sequence, reuse, damage, tile);
                let what = format!(
                    "{}, T{}, {reuse:?} {damage:?}: {f:?}",
                    case.name,
                    tile.pixels()
                );
                assert!(f.bands, "{what}");
            }
        }
    }
}

/// The banded plays of the GPU forced-capacity cases: on `cpu`, every
/// pixel of D_T differs from the frame before, so a band not drawn, or
/// drawn from another band's damage, leaves wrong pixels; on the model,
/// the forced capacity makes some render of every play draw at least
/// three bands, and some row of every split play draw in column ranges.
#[test]
fn banded_frames_change_every_pixel_and_band() {
    for tile in TileSize::ALL {
        for damage in [BandedDamage::Full, BandedDamage::Part] {
            let what = format!("T{}, {damage:?}", tile.pixels());
            let mut cpu = CpuRenderer::new();
            for (n, f) in banded_fills().iter().enumerate() {
                assert_eq!(cpu.rasterize(f).expect("cpu rasterize"), RasterId(n as u32));
            }
            let mut target = Target::new(BANDED_SURFACE);
            let mut before: Option<Target> = None;
            for (k, frame) in banded_frames(damage).iter().enumerate() {
                cpu.render(frame, tile, &mut target).expect("cpu render");
                if let Some(b) = &before {
                    let w = BANDED_SURFACE.width;
                    for (q, (a, c)) in target
                        .as_bytes()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(b.as_bytes().as_chunks::<4>().0)
                        .enumerate()
                    {
                        let (x, y) = (q as u32 % w, q as u32 / w);
                        if in_written_set(&frame.damage, tile, frame.size, x as i32, y as i32) {
                            assert_ne!(a, c, "{what}, frame {k}: pixel ({x}, {y}) unchanged");
                        }
                    }
                }
                before = Some(target.clone());
            }
        }
        for (damage, capacity) in BANDED_PLAYS {
            let p = banded_play(damage, capacity, tile);
            let what = format!("T{}, {damage:?} {capacity:?}: {p:?}", tile.pixels());
            let most = p.bands.iter().map(Vec::len).max().unwrap_or(0);
            assert!(most >= 3, "{what}");
            assert!(p.banded_renders > 0, "{what}");
            assert_eq!(p.split, capacity == BandedCapacity::Split, "{what}");
        }
    }
}

// ------------------------------------------------- the faulty stages

/// The model's pieces, sorted pieces and raster buffers for `fill`.
fn stages(fill: &spinext_core::PreparedFill) -> (Vec<u64>, Vec<u64>, rasterize::RasterBuffers) {
    let pieces = rasterize::emit_pieces(&rasterize::segments_of(fill));
    let sorted = rasterize::sort_pieces(&pieces);
    let raster = rasterize::reduce(&sorted, rasterize::rule_word(fill.rule));
    (pieces, sorted, raster)
}

/// The first piece after emit, not the last, of cover 0: a column that a
/// band piece enters beside the one that has its cover (R26).
fn coverless_piece(buffers: &[Buffer]) -> Option<usize> {
    let pieces = &buffers.iter().find(|b| b.name == "pieces")?.words;
    (0..pieces.len().saturating_sub(1)).find(|&i| {
        let (_, _, cover, _) = rasterize::unpack_piece(pieces[i]);
        cover == 0
    })
}

/// Each pixel's run of sorted pieces summed: (px, py, cover, area).
fn pixel_sums(sorted: &[u64]) -> Vec<(i32, i32, i32, i32)> {
    let mut sums: Vec<(i32, i32, i32, i32)> = Vec::new();
    for &k in sorted {
        let (px, py, cover, area) = rasterize::unpack_piece(k);
        match sums.last_mut() {
            Some(s) if (s.0, s.1) == (px, py) => {
                s.2 += cover;
                s.3 += area;
            }
            _ => sums.push((px, py, cover, area)),
        }
    }
    sums
}

/// The entries of row `py` of `raster`, empty outside its rows, and the
/// index of the row's first entry.
fn row_entries(
    raster: &rasterize::RasterBuffers,
    py: i32,
) -> (usize, &[spinext_core::layout::Entry]) {
    let r = py - raster.header.j0;
    if r < 0 || r as u32 >= raster.header.rows {
        return (0, &[]);
    }
    let (a, b) = (
        raster.row_starts[r as usize] as usize,
        raster.row_starts[r as usize + 1] as usize,
    );
    (a, &raster.entries[a..b])
}

/// A pixel of `fill` with pieces summing to (0, 0), which the model's
/// raster has no entry for, with entries left and right of it in its
/// row: the pixel's column and the index its entry would take.
fn cancelled_between(fill: &spinext_core::PreparedFill) -> Option<(i32, usize)> {
    let (_, sorted, raster) = stages(fill);
    pixel_sums(&sorted)
        .into_iter()
        .filter(|&(_, _, cover, area)| (cover, area) == (0, 0))
        .find_map(|(px, py, _, _)| {
            let (first, row) = row_entries(&raster, py);
            assert!(row.iter().all(|e| e.i != px), "a (0, 0) entry kept");
            let k = row.iter().position(|e| e.i > px)?;
            (k > 0).then_some((px, first + k))
        })
}

/// A row strictly inside `fill`'s raster rows that has pieces, all
/// cancelling, and no entry.
fn cancelled_row(fill: &spinext_core::PreparedFill) -> Option<i32> {
    let (_, sorted, raster) = stages(fill);
    let h = raster.header;
    let sums = pixel_sums(&sorted);
    (h.j0 + 1..h.j0 + h.rows as i32 - 1).find(|&py| {
        let mut row = sums.iter().filter(|s| s.1 == py).peekable();
        row.peek().is_some()
            && row.all(|s| (s.2, s.3) == (0, 0))
            && row_entries(&raster, py).1.is_empty()
    })
}

/// The first two adjacent sorted pieces of one pixel whose cover or area
/// differ.
fn equal_pixel_pair(buffers: &[Buffer]) -> Option<usize> {
    let sorted = &buffers.iter().find(|b| b.name == "sorted pieces")?.words;
    (0..sorted.len().saturating_sub(1)).find(|&i| {
        sorted[i] >> PIECE_SORT_LO == sorted[i + 1] >> PIECE_SORT_LO && sorted[i] != sorted[i + 1]
    })
}

/// The first two adjacent sorted keys equal on the sorted bits: clip keys
/// of nested groups that start at the same instance.
fn tied_clip_keys(s: &Staged) -> Option<usize> {
    let lo = spinext_core::layout::KEY_SORT_LO;
    (0..s.sorted.len().saturating_sub(1)).find(|&i| s.sorted[i] >> lo == s.sorted[i + 1] >> lo)
}

/// The first sorted clip key followed by an instance key of the same
/// tile and k: its group's first instance.
fn clip_then_instance(s: &Staged) -> Option<usize> {
    let f = |k: u64, name: &str| KEY.field(name).get(k);
    (0..s.sorted.len().saturating_sub(1)).find(|&i| {
        let (a, b) = (s.sorted[i], s.sorted[i + 1]);
        f(a, "slot") == u64::from(SLOT_CLIP)
            && f(b, "slot") == u64::from(SLOT_INSTANCE)
            && ["ty", "tx", "k"].iter().all(|n| f(a, n) == f(b, n))
    })
}

/// The first record row with a nonzero carry: (record, row).
fn carry_row(s: &Staged) -> Option<(usize, usize)> {
    let t = s.tile.pixels() as usize;
    let words = record_words(s.tile.pixels()) as usize;
    (0..s.placed.keys.len())
        .flat_map(|r| (0..t).map(move |row| (r, row)))
        .find(|&(r, row)| s.placed.records[r * words + 1 + 3 * row + 2] != 0)
}

/// The first staged render (at T8 where there is one) that `pick` finds
/// something in, and what it found.
fn find<T>(pick: impl Fn(&Staged) -> Option<T>) -> (Staged, T) {
    let mut runs: Vec<Staged> = all_staged().into_iter().flat_map(|(_, r)| r).collect();
    runs.sort_by_key(|s| s.tile != TileSize::T8);
    runs.into_iter()
        .find_map(|s| pick(&s).map(|t| (s, t)))
        .expect("a staged render with the fault's material")
}

/// An unstable piece sort: two pieces of the same pixel, with different
/// cover or area, swapped in the sorted piece buffer. The comparison names
/// the sorted pieces, the first of the two and the first field that
/// differs.
///
/// Mutation checked: comparing piece keys on their sorted bits only (bits
/// 30 to 63) makes this test fail.
#[test]
fn swapped_equal_pieces_are_named() {
    let fill = scenes()
        .into_iter()
        .flat_map(|s| s.fills)
        .find(|f| equal_pixel_pair(&rasterized(f)).is_some())
        .expect("a pixel of two pieces");
    let model = rasterized(&fill);
    let i = equal_pixel_pair(&model).unwrap();
    let mut faulty = model.clone();
    buffer(&mut faulty, "sorted pieces").words.swap(i, i + 1);
    let (a, b) = (model[1].words[i], model[1].words[i + 1]);
    let cover = PIECE_KEY.field("cover");
    let field = if cover.get(a) != cover.get(b) {
        "cover"
    } else {
        "area"
    };
    assert_named(&faulty, &model, "sorted pieces", i, field);
}

/// An unstable key sort: two clip keys tied on the sorted bits (nested
/// groups that start at the same instance) swapped. The comparison names
/// the sorted keys, the first of the two and its record index.
#[test]
fn swapped_tied_clip_keys_are_named() {
    let (s, i) = find(tied_clip_keys);
    let model = outputs(&s);
    let mut faulty = model.clone();
    buffer(&mut faulty, "sorted keys").words.swap(i, i + 1);
    assert_named(&faulty, &model, "sorted keys", i, "record");
}

/// A wrong carry: one record row's carry off by one. The comparison names
/// the records, the record and the row's carry.
///
/// Mutation checked: reading a record's words as one element each (stride
/// 1) instead of `record_words(T)` makes this test fail.
#[test]
fn carry_off_by_one_is_named() {
    let (s, (r, row)) = find(carry_row);
    let model = outputs(&s);
    let mut faulty = model.clone();
    let words = record_words(s.tile.pixels()) as usize;
    buffer(&mut faulty, "records").words[r * words + 1 + 3 * row + 2] += 1;
    assert_named(&faulty, &model, "records", r, &format!("rows[{row}].carry"));
}

/// A clip key after its group's first instance in a tile: the two keys
/// swapped in the sorted keys. The comparison names the sorted keys, the
/// clip key's position and its slot, the first field in which the two
/// keys differ.
#[test]
fn clip_key_after_its_first_instance_is_named() {
    let (s, i) = find(clip_then_instance);
    let model = outputs(&s);
    let mut faulty = model.clone();
    buffer(&mut faulty, "sorted keys").words.swap(i, i + 1);
    assert_named(&faulty, &model, "sorted keys", i, "slot");
}

/// A piece of cover 0 dropped at emit: removed from the pieces after emit.
/// The comparison names the pieces, the dropped piece's position and the
/// first field in which it differs from the piece that took its place.
#[test]
fn a_dropped_piece_of_cover_0_is_named() {
    let fill = scenes()
        .into_iter()
        .flat_map(|s| s.fills)
        .find(|f| coverless_piece(&rasterized(f)).is_some())
        .expect("a piece of cover 0");
    let model = rasterized(&fill);
    let i = coverless_piece(&model).unwrap();
    let mut faulty = model.clone();
    buffer(&mut faulty, "pieces").words.remove(i);
    let (a, b) = (model[0].words[i], model[0].words[i + 1]);
    let field = PIECE_KEY
        .fields
        .iter()
        .find(|f| f.get(a) != f.get(b))
        .expect("two pieces in a row differ")
        .name;
    assert_named(&faulty, &model, "pieces", i, field);
}

/// A (0, 0) entry kept at reduce: an entry for a pixel whose pieces
/// cancel, inserted between two entries of its row with its row's running
/// sum. The comparison names the entries, the inserted entry's position
/// and its column.
#[test]
fn a_kept_zero_entry_is_named() {
    let (fill, (px, k)) = scenes()
        .into_iter()
        .flat_map(|s| s.fills)
        .find_map(|f| cancelled_between(&f).map(|c| (f, c)))
        .expect("a cancelling pixel between two entries");
    let model = rasterized(&fill);
    let (_, _, raster) = stages(&fill);
    let mut entries = raster.entries.clone();
    let prefix = entries[k - 1].prefix;
    entries.insert(
        k,
        spinext_core::layout::Entry {
            i: px,
            cover: 0,
            area: 0,
            prefix,
        },
    );
    let faulty_raster = rasterize::RasterBuffers { entries, ..raster };
    let faulty = rasterize_buffers(&model[0].words, &model[1].words, &faulty_raster);
    assert_named(&faulty, &model, "entries", k, "i");
}

/// A wrong running sum: one entry's `prefix` off by one. The comparison
/// names the entries, the entry and its prefix.
#[test]
fn wrong_prefix_is_named() {
    let fill = stage_check::triangle();
    let model = rasterized(&fill);
    let mut faulty = model.clone();
    let entries = buffer(&mut faulty, "entries");
    let fields = spinext_core::layout::Entry::LAYOUT.fields;
    let prefix = fields.iter().position(|f| f.name == "prefix").unwrap();
    let e = entries.words.len() / fields.len() / 2;
    let w = &mut entries.words[e * fields.len() + prefix];
    *w = u64::from((*w as u32).wrapping_add(1));
    assert_named(&faulty, &model, "entries", e, "prefix");
}

/// A short tile range: one tile's range one key short. The comparison
/// names the tile ranges, the tile and its end.
#[test]
fn short_tile_range_is_named() {
    let (s, t) = find(|s| s.ranges.iter().position(|r| r.end > r.start));
    let model = outputs(&s);
    let mut faulty = model.clone();
    buffer(&mut faulty, "tile ranges").words[2 * t + 1] -= 1;
    assert_named(&faulty, &model, "tile ranges", t, "end");
}

/// Composite writing outside D_T: one pixel outside the damaged tiles
/// changed. The comparison names the target, the pixel (with its
/// coordinates) and the first channel that differs.
#[test]
fn pixel_written_outside_the_damage_is_named() {
    let (s, q) = find(|s| {
        let w = s.size.width;
        (0..s.size.width * s.size.height)
            .find(|&q| !s.damage.tiles.is_empty() && !in_damage(s, q % w, q / w))
            .map(|q| q as usize)
    });
    let model = outputs(&s);
    let mut faulty = model.clone();
    buffer(&mut faulty, "target").words[q] ^= 0xff00_0000;
    assert_named(&faulty, &model, "target", q, "a");
    let text = compare(&faulty, &model).unwrap_err().to_string();
    let w = s.size.width as usize;
    assert!(
        text.contains(&format!("pixel x {}, y {}", q % w, q / w)),
        "{text}"
    );
}

/// A dropped key: place writing one key fewer than the model. The
/// comparison names the keys and the missing element's position as a
/// difference of length.
#[test]
fn a_missing_key_is_named() {
    let (s, n) = find(|s| (s.total() >= 2).then_some(s.placed.keys.len()));
    let model = outputs(&s);
    let mut faulty = model.clone();
    buffer(&mut faulty, "keys").words.pop();
    assert_named(&faulty, &model, "keys", n - 1, "length");
    assert_eq!(
        s.placed.counts[COUNT_TOTAL as usize] as usize, n,
        "the count is the keys"
    );
}

/// One pass of the model's stage functions over `damage` (part of
/// `frame`'s D_T) at `capacity`, compositing into `target`; returns its
/// key count. Segment and composite write nothing when the keys exceed
/// the capacity, as in the model.
fn band_pass(
    pool: &RasterPool,
    frame: &spinext_core::Frame,
    damage: &Damage,
    tile: TileSize,
    capacity: u32,
    target: &mut [u32],
) -> u32 {
    let size = frame.size;
    let tables = place::frame_tables(frame, |id| id.0);
    let view = pool.view();
    let items = place::place_items(&tables, view.headers, damage, tile, size);
    let mut placed = place::place(&items, &tables, &view, damage, tile, capacity);
    let total = placed.counts[COUNT_TOTAL as usize];
    let sorted = sort::sort_keys(&placed.keys);
    let ranges = sort::segment(&sorted, damage, total);
    composite::composite::<Rgba8>(
        &CompositeInputs {
            tile,
            size,
            background: tables.background,
            sorted_keys: &sorted,
            tile_ranges: &ranges,
            records: &placed.records,
            pool: view,
            instances: &tables.instances,
            groups: &tables.groups,
            damage,
        },
        target,
        &mut placed.counts,
    );
    total
}

/// A dropped last band: each banded play's renders drawn in bands by the
/// model's stage functions, from the target the model held before the
/// render, with the last band's pass left out. Drawn with every band, the
/// target is the model's own; with the last left out, the comparison of
/// the target fails at a pixel of the last band, which it names by its
/// coordinates.
///
/// Mutation checked: with no band left out, the comparison passes and
/// this case fails.
#[test]
fn a_dropped_last_band_is_named() {
    let mut checked = 0;
    for tile in TileSize::ALL {
        let t = tile.pixels();
        for (damage, capacity) in BANDED_PLAYS {
            let p = banded_play(damage, capacity, tile);
            let what = format!("T{t}, {damage:?} {capacity:?}");
            let fills = banded_fills();
            let mut pool = RasterPool::default();
            let mut m = ModelRenderer::new();
            for (n, f) in fills.iter().enumerate() {
                let (buffers, _) =
                    rasterize::rasterize(&rasterize::segments_of(f), rasterize::rule_word(f.rule));
                assert_eq!(pool.add(buffers), n as u32, "header index of fill {n}");
                assert_eq!(m.rasterize(f).expect("model rasterize"), RasterId(n as u32));
            }
            m.force_capacity(p.capacity);
            let size = BANDED_SURFACE;
            let w = size.width;
            let mut target = Target::new(size);
            for (k, frame) in banded_frames(damage).iter().enumerate() {
                let what = format!("{what}, frame {k}");
                let before = match m.target() {
                    [] => vec![0; (w * size.height) as usize],
                    held => held.to_vec(),
                };
                m.render(frame, tile, &mut target).expect("model render");
                if p.bands[k].len() < 2 {
                    continue;
                }
                let d = Damage::of(&frame.damage, tile, size);
                let mut scratch = before.clone();
                let whole = band_pass(&pool, frame, &d, tile, p.capacity, &mut scratch);
                assert!(whole > p.capacity, "{what}: the render fits one pass");
                let placed_rows = {
                    let tables = place::frame_tables(frame, |id| id.0);
                    let view = pool.view();
                    let items = place::place_items(&tables, view.headers, &d, tile, size);
                    place::place(&items, &tables, &view, &d, tile, p.capacity).counts
                        [COUNT_ROWS as usize..]
                        .to_vec()
                };
                let bands = band::bands(Band::of(&d), &placed_rows, p.capacity, |b| {
                    band_pass(&pool, frame, &d.band(b), tile, p.capacity, &mut scratch)
                });
                assert_eq!(bands, p.bands[k], "{what}: the play's bands");
                assert_eq!(scratch, m.target(), "{what}: every band drawn");

                let (last, kept) = bands.split_last().expect("bands");
                let mut faulty = before.clone();
                for &b in kept {
                    band_pass(&pool, frame, &d.band(b), tile, p.capacity, &mut faulty);
                }
                let got = composite_buffers(&faulty, &[], w);
                let want = composite_buffers(m.target(), &[], w);
                let mismatch = match compare(&got, &want) {
                    Ok(()) => panic!("{what}: the target without the last band passed"),
                    Err(mismatch) => mismatch,
                };
                let text = mismatch.to_string();
                assert_eq!(mismatch.buffer, "target", "{what}: {text}");
                let q = mismatch.element as u32;
                let (x, y) = (q % w, q / w);
                assert!(
                    last.contains(x / t, y / t) && !kept.iter().any(|b| b.contains(x / t, y / t)),
                    "{what}: pixel ({x}, {y}) is not in the last band {last:?}: {text}"
                );
                assert!(
                    text.contains(&format!("pixel x {x}, y {y}")),
                    "{what}: the message does not name the pixel: {text}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no banded render checked");
}
