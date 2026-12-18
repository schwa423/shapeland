// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step sp1 of design/010 on the model, without the GPU ("Testing plan",
//! sp1): the frame sort on the tile fields only, and the item order that
//! makes it give the full sort's bytes. Over the per-stage scenes, the
//! banded frames, generated frames with tied clipped groups, the
//! generated sequences, the multi-app scenes (plain and rounded) and
//! resvg's corpus, at T4, T8 and T16, with each frame's damage and the
//! whole surface, as one pass and in bands (`sp1_sets`):
//!
//! - `sort_frame(placed.keys, key)` equals `sort_packed(placed.keys,
//!   key)` (the sort at the key's full `lo`) byte for byte on every pass.
//! - The stage's lowest bit, `renderer::frame_sort_lo`, is
//!   `key.tile_lo()`, and `sort_frame` sorts on bits `tile_lo` to 63
//!   (on input in an order place never writes).
//! - Against today's item order (clip items first, kept in `sp1_sets`):
//!   sorted fields, record contents in sorted order, counts and pixels
//!   equal; record indices differ only on passes with clip items.
//! - `item_order` puts each clip item just before its first instance's
//!   item, clip items tied on their first instance in group order, which
//!   is outermost first.
//! - The first check fails on input reversed: it can fail.
//!
//! The tests that fail before sp1 is built are ignored with reason "sp1".

mod common;
mod sp1_sets;
mod stage_check;

use sp1_sets::{
    Coverage, FrameSet, Pass, all_sets, for_each_pass, has_clip_groups, is_clip_who, sp1_order,
    tied_clip_set, today_order, who_index,
};
use spinext_core::layout::{COUNT_ERROR, FrameKey, record_words};
use spinext_metal::model::composite::{CompositeInputs, Rgba8};
use spinext_metal::model::packed;
use spinext_metal::model::place::{self, Placed};
use stage_check::{groups, target_pattern};

/// Prints what a test went through, for the report.
fn report(test: &str, cov: Coverage) {
    println!(
        "{test}: {} frames, {} passes ({} in bands, {} with clip items)",
        cov.frames, cov.passes, cov.banded_passes, cov.clipped_passes
    );
}

/// The frame tables of every frame of `sets`, named.
fn all_tables(sets: &[FrameSet]) -> Vec<(String, place::FrameTables)> {
    let mut out = Vec::new();
    for set in sets {
        for (n, frame) in set.frames.iter().enumerate() {
            out.push((
                format!("{}, frame {n}", set.name),
                place::frame_tables(frame, |id| id.0),
            ));
        }
    }
    out
}

/// A key's sorted fields (everything but the record index).
fn fields(key: FrameKey, k: u64) -> (u32, u32, u32, u32) {
    let f = key.unpack(k);
    (f.ty, f.tx, f.k, f.slot)
}

/// Segment and composite on `sorted` keys of `placed`, from
/// [`target_pattern`]: the target buffer and the counts after.
fn composite(p: &Pass<'_>, placed: &Placed, sorted: &[u64]) -> (Vec<u32>, Vec<u32>) {
    let size = p.size;
    let ranges = packed::segment_packed(sorted, &p.damage, p.key);
    let mut target = target_pattern(size.width as usize * size.height as usize);
    let mut counts = placed.counts.clone();
    packed::composite_packed::<Rgba8>(
        &CompositeInputs {
            tile: p.tile,
            size,
            background: p.tables.background,
            sorted_keys: sorted,
            tile_ranges: &ranges,
            records: &placed.records,
            pool: p.pool.view(),
            instances: &p.tables.instances,
            groups: &p.tables.groups,
            damage: &p.damage,
        },
        p.key,
        &mut target,
        &mut counts,
    );
    assert_eq!(counts[COUNT_ERROR as usize], 0, "{}: error word", p.what);
    (target, counts)
}

// ------------------------------------------------------------ the sort

/// On every pass, the frame's sort stage (`sort_frame`) gives the bytes of
/// the sort at the key's full `lo` (`sort_packed`, `sort_reference`).
///
/// Holds today (both sort at `lo`); after sp1 it holds only with the new
/// item order, so it fails on the mutation "clip items left first".
#[test]
fn sort_frame_equals_the_full_sort() {
    let sets = all_sets();
    let cov = for_each_pass(&sets, |p| {
        let got = packed::sort_frame(&p.placed.keys, p.key);
        let want = packed::sort_packed(&p.placed.keys, p.key);
        let mut oracle = p.placed.keys.clone();
        spinext_sort::sort_reference(&mut oracle, p.key.lo());
        assert_eq!(want, oracle, "{}: sort_packed is the oracle", p.what);
        assert!(
            got == want,
            "{}: sort_frame differs from the sort at lo = {} (key {:?})",
            p.what,
            p.key.lo(),
            p.key
        );
    });
    report("sort_frame_equals_the_full_sort", cov);
    assert!(cov.clipped_passes > 0 && cov.banded_passes > 0, "{cov:?}");
}

/// The frame sort's lowest bit is the key's `tile_lo` on every pass
/// (`renderer::frame_sort_lo`), and `sort_frame` sorts on exactly bits
/// `tile_lo` to 63: on each pass's keys reversed (an order place never
/// writes, so the fields below `tile_lo` are not in order within a tile)
/// it equals `sort_reference` at `tile_lo`. Some pass has `tile_lo`
/// above `lo`.
///
/// Fails today: `frame_sort_lo` and `sort_frame` are at `key.lo()` (the
/// mutation "the renderer still at `key.lo()`").
#[test]
#[ignore = "sp1"]
#[cfg(target_os = "macos")]
fn frame_sort_is_on_the_tile_fields() {
    let sets = all_sets();
    let mut above = 0;
    let cov = for_each_pass(&sets, |p| {
        assert_eq!(
            spinext_metal::renderer::frame_sort_lo(p.key),
            p.key.tile_lo(),
            "{}: frame_sort_lo for {:?}",
            p.what,
            p.key
        );
        above += usize::from(p.key.tile_lo() > p.key.lo());
        let mut reversed = p.placed.keys.clone();
        reversed.reverse();
        let mut want = reversed.clone();
        spinext_sort::sort_reference(&mut want, p.key.tile_lo());
        assert!(
            packed::sort_frame(&reversed, p.key) == want,
            "{}: sort_frame on reversed keys is not the sort at tile_lo = {} (key {:?})",
            p.what,
            p.key.tile_lo(),
            p.key
        );
    });
    report("frame_sort_is_on_the_tile_fields", cov);
    assert!(above > 0, "no pass has instance or slot bits");
}

/// The first check can fail: on each pass's keys reversed, the frame's
/// sort differs from the full sort wherever a tile holds two keys, since
/// the tile-only sort keeps their reversed order. At least one such pass.
///
/// Fails today: `sort_frame` sorts the full key, which puts reversed
/// keys back in order.
#[test]
#[ignore = "sp1"]
fn the_check_fails_on_reversed_input() {
    let sets = all_sets();
    let mut shared = 0;
    let cov = for_each_pass(&sets, |p| {
        let tile_of = |k: u64| (p.key.unpack(k).ty, p.key.unpack(k).tx);
        let mut tiles: Vec<(u32, u32)> = p.placed.keys.iter().map(|&k| tile_of(k)).collect();
        tiles.sort_unstable();
        if !tiles.windows(2).any(|w| w[0] == w[1]) {
            return;
        }
        shared += 1;
        let mut reversed = p.placed.keys.clone();
        reversed.reverse();
        assert!(
            packed::sort_frame(&reversed, p.key) != packed::sort_packed(&p.placed.keys, p.key),
            "{}: reversed input passes the check",
            p.what
        );
    });
    report("the_check_fails_on_reversed_input", cov);
    assert!(shared > 0, "no tile holds two keys");
}

// ---------------------------------------------- against today's order

/// On every pass, the frame's stages from the items in `item_order`'s
/// order sorted by `sort_frame`, against today's (clip items first,
/// sorted at the full `lo`): the same sorted fields, the same record
/// contents in sorted order, the same counts, the same target and counts
/// after composite; the sorted keys byte for byte the same on every pass
/// without clip items.
#[test]
fn today_order_gives_the_same_fields_records_counts_and_pixels() {
    let sets = all_sets();
    let mut indices_differ = 0;
    let cov = for_each_pass(&sets, |p| {
        let what = &p.what;
        let old_items = today_order(&p.items);
        let old = packed::place_packed(
            &old_items,
            p.tables,
            &p.pool.view(),
            &p.damage,
            p.tile,
            p.key,
        );
        let new_sorted = packed::sort_frame(&p.placed.keys, p.key);
        let old_sorted = packed::sort_packed(&old.keys, p.key);
        assert_eq!(p.placed.counts, old.counts, "{what}: counts");
        assert_eq!(new_sorted.len(), old_sorted.len(), "{what}: key count");
        let words = record_words(p.tile.pixels()) as usize;
        for (n, (&a, &b)) in new_sorted.iter().zip(&old_sorted).enumerate() {
            assert_eq!(
                fields(p.key, a),
                fields(p.key, b),
                "{what}: sorted key {n} {a:#018x}, today {b:#018x}"
            );
            let (ra, rb) = (
                p.key.unpack(a).record as usize,
                p.key.unpack(b).record as usize,
            );
            assert!(
                p.placed.records[ra * words..(ra + 1) * words]
                    == old.records[rb * words..(rb + 1) * words],
                "{what}: record of sorted key {n} differs from today's"
            );
        }
        if new_sorted != old_sorted {
            indices_differ += 1;
            assert!(
                p.clip(),
                "{what}: record indices differ on a pass without clip items"
            );
        }
        let (target, counts) = composite(p, &p.placed, &new_sorted);
        let (old_target, old_counts) = composite(p, &old, &old_sorted);
        assert_eq!(counts, old_counts, "{what}: counts after composite");
        if let Some(q) = target.iter().zip(&old_target).position(|(a, b)| a != b) {
            panic!("{what}: pixel {q} differs from today's");
        }
    });
    report(
        "today_order_gives_the_same_fields_records_counts_and_pixels",
        cov,
    );
    println!("passes whose record indices differ from today's: {indices_differ}");
    assert!(cov.clipped_passes > 0, "{cov:?}");
}

// ---------------------------------------------------------- item order

/// `item_order` on every frame of the sets: each clip item just before
/// its first instance's item, clip items tied on it in ascending group
/// index, every instance in ascending index (`sp1_sets::sp1_order`); and
/// the items `place_items_from_bounds` builds follow it. Some frame has
/// a clip item after an instance.
///
/// Fails today: clip items come first (the mutation "clip items left
/// first").
#[test]
#[ignore = "sp1"]
fn item_order_puts_each_clip_item_before_its_first_instance() {
    let sets = all_sets();
    let mut moved = 0;
    let mut frames = 0;
    for (what, tables) in all_tables(&sets) {
        frames += 1;
        let want = sp1_order(&tables);
        moved += usize::from(
            want.iter()
                .position(|i| is_clip_who(i.0))
                .is_some_and(|first_clip| first_clip > 0),
        );
        assert_eq!(place::item_order(&tables), want, "{what}: item order");
    }
    println!("item order: {frames} frames, {moved} with a clip item after an instance");
    assert!(moved > 0, "no frame has a clip item after an instance");
}

/// Clipped groups nested in one another that start at the same instance
/// keep outermost first, right before that instance: on the groups
/// scene's frame (groups 1 and 2, "tied clip keys" of `model_stages.rs`)
/// and the generated frames of `sp1_sets::tied_clip_set`. Each run of
/// clip items of one `k` is in ascending group index, each group in the
/// one before it, and the run is followed by instance `k`'s item.
///
/// Fails today: the clip items come first, not before their instance.
/// Also fails the mutation "tied clip items in reverse group order".
#[test]
#[ignore = "sp1"]
fn tied_clip_items_keep_outermost_first() {
    let mut sets = vec![FrameSet {
        name: "groups".into(),
        fills: groups().fills,
        frames: vec![groups().frame],
    }];
    sets.push(tied_clip_set());
    let mut runs = 0;
    for (what, tables) in all_tables(&sets) {
        let order = place::item_order(&tables);
        let mut n = 0;
        while n < order.len() {
            let (who, _, k) = order[n];
            if !is_clip_who(who) {
                n += 1;
                continue;
            }
            // A run of clip items with the same k.
            let start = n;
            while n < order.len() && order[n].2 == k && is_clip_who(order[n].0) {
                n += 1;
            }
            let run: Vec<u32> = order[start..n].iter().map(|i| who_index(i.0)).collect();
            assert!(
                n < order.len() && order[n] == (k, tables.instances[k as usize].header, k),
                "{what}: clip items {run:?} of k = {k} not followed by instance {k}: {order:?}"
            );
            if run.len() > 1 {
                runs += 1;
            }
            for w in run.windows(2) {
                assert!(
                    w[0] < w[1],
                    "{what}: tied clip items {run:?} not in group order"
                );
                let mut g = w[1];
                while g != 0 && g != w[0] {
                    g = tables.groups[g as usize].parent;
                }
                assert_eq!(g, w[0], "{what}: group {} not inside group {}", w[1], w[0]);
            }
        }
    }
    println!("tied clip items: {runs} runs of two or more");
    // One in the groups scene, one in the fixed frame, one in each
    // generated frame.
    assert!(
        runs >= 2 + sp1_sets::TIED_GENERATED,
        "too few tied runs: {runs}"
    );
}

/// The frames of `sp1_sets::tied_clip_set` are valid (`cpu` renders
/// them), have clip items, and each has a clipped group whose first
/// instance is not instance 0 (so today's order and sp1's differ on
/// every one of them).
#[test]
fn tied_clip_frames_reach_a_moved_clip_item() {
    use spinext_core::Renderer;
    let set = tied_clip_set();
    let mut cpu = spinext_cpu::CpuRenderer::new();
    for f in &set.fills {
        cpu.rasterize(f).expect("cpu rasterize");
    }
    for (n, frame) in set.frames.iter().enumerate() {
        let mut target = spinext_core::Target::new(frame.size);
        cpu.render(frame, spinext_core::TileSize::T8, &mut target)
            .unwrap_or_else(|e| panic!("frame {n}: {e:?}"));
        assert!(has_clip_groups(frame), "frame {n}: no clip items");
        let tables = place::frame_tables(frame, |id| id.0);
        let order = sp1_order(&tables);
        let first_clip = order
            .iter()
            .position(|i| is_clip_who(i.0))
            .expect("a clip item");
        assert!(first_clip > 0, "frame {n}: {order:?}");
    }
}
