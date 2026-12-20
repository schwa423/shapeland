// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g2-t, the model of the flat stage (step g2):
//! `spinext_metal::model::flat` ("Test surfaces", "The model", "The
//! layout, exactly", the worked example; "Sizes without a readback";
//! "Testing plan" items "The model", "Bounds" and "Mutations").
//!
//! - The worked example, copied exactly: every table, base and length.
//! - `flat_scan` and `flat_expand` by hand: the cap, the bound, the item
//!   search past zero-count segments, the cells of `first`.
//! - The model equal to `transform_flat` and `segment_items`, padding
//!   included, through [`flat_common::reference_stage`] (built from the
//!   document's text apart from the model), on the by-hand shapes, seeded
//!   paths and the corpus, cut into one chain, one chain per fill, seeded
//!   cuts, chains that fill exactly and an empty fill or chain between
//!   others.
//! - P ≥ actual pieces, I ≥ items, the corner box ⊇ the vertices' box,
//!   on seeded placements across G3's boundary and the corpus.
//! - The model's clamps: a reserve forced low in the model writes
//!   nothing past it, leaves the padding zero and reports what the
//!   document says.
//! - `FlatRow`'s layout and the counts words.
//!
//! Every test is ignored until step g2 implements the model
//! (`#[ignore = "g2"]`). Each test's comment names the mutation it is
//! meant to catch. A clamp is mutated only here, in the model; the GPU's
//! clamps are exercised by forced reserves with every clamp in place
//! (`gpu_flat_bounds.rs`).

mod flat_common;

use core::mem::{offset_of, size_of};

use spinext_core::layout::{BatchItem, Segment};
use spinext_metal::model::flat::{
    FLAT_ITEM_ALIGN, FLAT_SEGMENT_ALIGN, FlatChain, FlatRow, FlatTables, flat_expand, flat_scan,
    flat_stage, flat_tables, flat_transform,
};
use spinext_metal::model::testing::segment_items;
use spinext_metal::msl::{RC_FLAT_LEN, RC_FLAT_TOTAL, RC_ITEMS, RC_OVERFLOW, RC_WORDS};
use spinext_testkit::rng::Rng;

use flat_common::{
    FlatCase, NO_RESERVE, UNIT, assert_stage_eq, bounds_hold, by_hand_cases, chains_of,
    corpus_cases, lone_move_to, overflow_count, pairs, reference_stage, seeded_cases, square,
    triangle, word, zero_segment_cases,
};

/// The model's whole stage for `cases` cut into `chains` under
/// `reserve`, checked against the reference and its own parts:
/// `flat_transform` of the tables gives the stage's slot vectors.
fn check(what: &str, cases: &[FlatCase], chains: &[usize], reserve: [u32; 2]) {
    let fills = pairs(cases);
    let tables = flat_tables(&fills, chains, reserve);
    let (segments, fill_index, item_count) = flat_transform(&tables);
    let got = flat_stage(tables);
    let want = reference_stage(&fills, chains, reserve);
    assert_stage_eq(what, &got, &want);
    assert!(
        segments == got.segments && fill_index == got.fill_index && item_count == got.item_count,
        "{what}: flat_transform differs from flat_stage's slots"
    );
}

/// The worked example of "The layout, exactly", copied: A = (2^39, 0, 0,
/// 2^39), C = 0, chains [2, 1]; fill 0 the square, fill 1 a lone
/// `MoveTo`, fill 2 the triangle. Arena (16 words), rows 0 and 1, chains
/// 0 and 1 with their bases and bounds, slot vectors 67 long, `items`
/// 38, the square's counts 0, 1, 0, 1, its items (1, 0) and (3, 0), its
/// `RC_FLAT_TOTAL` and `RC_ITEMS` 2; the triangle's slots from 64, its
/// items from 32, numbered from its chain's base.
///
/// Mutations caught: the padding dropped (row 1's out base 4, the slot
/// vectors 7 long); the lone `MoveTo` given a row or arena words (row
/// 1's arena base 11); its fill number not kept (row 1's fill 1, not 0);
/// subpath ends absolute rather than from the path's first point (16,
/// not 3); `ends_base` without the 2n; the closing segment to the
/// subpath's second point (the square's last segment); a single-vertex
/// subpath kept (the lone `MoveTo`'s point in the arena); a chain's item
/// base not aligned to 32 (7); an item's segment counted from 0 of the
/// flush rather than its chain's base (65, 66); `flat_expand`'s `first`
/// off by one cell; ⌊ for ⌈ in the item count.
#[test]
#[ignore = "g2"]
fn worked_example() {
    let (sq, mv, tri) = (square(), lone_move_to(), triangle());
    let fills = [(&sq, UNIT), (&mv, UNIT), (&tri, UNIT)];
    let out = flat_stage(flat_tables(&fills, &[2, 1], NO_RESERVE));
    let a = UNIT.a;
    assert_eq!(
        out.tables.arena,
        vec![0, 0, 10, 0, 10, 10, 0, 10, 4, 0, 0, 64, 0, 0, 64, 3],
        "arena"
    );
    let row = |dense_base, out_base, arena_base, segments, ends_base| FlatRow {
        dense_base,
        out_base,
        arena_base,
        segments,
        ends_base,
        subpaths: 1,
        fill: 0,
        pad: 0,
        a,
        c: [0, 0],
    };
    assert_eq!(
        out.tables.rows,
        vec![row(0, 0, 0, 4, 8), row(4, 64, 9, 3, 15)],
        "rows"
    );
    assert_eq!(
        out.tables.chains,
        vec![
            FlatChain {
                rows: 0..1,
                segment_base: 0,
                segments: 4,
                item_base: 0,
                item_bound: 7,
                piece_bound: 15,
            },
            FlatChain {
                rows: 1..2,
                segment_base: 64,
                segments: 3,
                item_base: 32,
                item_bound: 6,
                piece_bound: 18,
            },
        ],
        "chains"
    );
    assert_eq!(out.segments.len(), 67, "segments' length");
    assert_eq!(out.fill_index.len(), 67, "fill_index's length");
    assert_eq!(out.item_count.len(), 67, "item_count's length");
    assert_eq!(out.items.len(), 38, "items' length");
    assert_eq!(out.rc.len(), 2, "rc's length");
    let seg = |x0, y0, x1, y1| Segment { x0, y0, x1, y1 };
    let square_segments = [
        seg(0, 0, 10, 0),
        seg(10, 0, 10, 10),
        seg(10, 10, 0, 10),
        seg(0, 10, 0, 0),
    ];
    let triangle_segments = [seg(0, 0, 64, 0), seg(64, 0, 0, 64), seg(0, 64, 0, 0)];
    assert_eq!(out.segments[..4], square_segments, "the square's slots");
    assert_eq!(
        out.segments[64..],
        triangle_segments,
        "the triangle's slots"
    );
    assert!(
        out.segments[4..64].iter().all(|s| *s == Segment::default()),
        "padding slots zero"
    );
    assert_eq!(out.item_count[..4], [0, 1, 0, 1], "the square's counts");
    let triangle_counts: Vec<u32> = triangle_segments
        .iter()
        .enumerate()
        .map(|(j, s)| segment_items(s, j as u32).len() as u32)
        .collect();
    assert_eq!(
        out.item_count[64..],
        triangle_counts,
        "the triangle's counts"
    );
    assert!(
        out.item_count[4..64].iter().all(|&c| c == 0),
        "padding counts zero"
    );
    assert!(out.fill_index.iter().all(|&f| f == 0), "fill indices");
    let item = |segment, first| BatchItem { segment, first };
    assert_eq!(
        out.items[..2],
        [item(1, 0), item(3, 0)],
        "the square's items"
    );
    assert!(
        out.items[2..32].iter().all(|i| *i == BatchItem::default()),
        "items past RC_ITEMS zero"
    );
    let triangle_items: Vec<BatchItem> = triangle_segments
        .iter()
        .enumerate()
        .flat_map(|(j, s)| segment_items(s, j as u32))
        .collect();
    let t = triangle_items.len();
    assert_eq!(
        out.items[32..32 + t],
        triangle_items,
        "the triangle's items"
    );
    assert!(
        out.items[32 + t..]
            .iter()
            .all(|i| *i == BatchItem::default()),
        "items past the triangle's RC_ITEMS zero"
    );
    let rc0 = &out.rc[0][..];
    assert_eq!(word(rc0, RC_FLAT_LEN), 4, "chain 0 RC_FLAT_LEN");
    assert_eq!(word(rc0, RC_FLAT_TOTAL), 2, "chain 0 RC_FLAT_TOTAL");
    assert_eq!(word(rc0, RC_ITEMS), 2, "chain 0 RC_ITEMS");
    assert_eq!(word(rc0, RC_OVERFLOW), 0, "chain 0 RC_OVERFLOW");
    let rc1 = &out.rc[1][..];
    assert_eq!(word(rc1, RC_FLAT_LEN), 3, "chain 1 RC_FLAT_LEN");
    assert_eq!(word(rc1, RC_FLAT_TOTAL), t as u32, "chain 1 RC_FLAT_TOTAL");
    assert_eq!(word(rc1, RC_ITEMS), t as u32, "chain 1 RC_ITEMS");
    assert_eq!(word(rc1, RC_OVERFLOW), 0, "chain 1 RC_OVERFLOW");
    for (c, rc) in out.rc.iter().enumerate() {
        for w in 0..RC_WORDS as u32 {
            if ![RC_FLAT_LEN, RC_FLAT_TOTAL, RC_ITEMS, RC_OVERFLOW].contains(&w) {
                assert_eq!(word(&rc[..], w), 0, "chain {c} word {w}");
            }
        }
    }
    // The document's example is the reference's too.
    assert_stage_eq(
        "worked example",
        &out,
        &reference_stage(&fills, &[2, 1], NO_RESERVE),
    );
}

/// No fill and no chain: empty tables and buffers.
///
/// Mutations caught: a chain made for no fill; the slot vectors given
/// one alignment's padding with no chain.
#[test]
#[ignore = "g2"]
fn no_fill_no_chain() {
    let out = flat_stage(flat_tables(&[], &[], NO_RESERVE));
    assert_eq!(out.tables, FlatTables::default(), "tables");
    assert!(
        out.segments.is_empty()
            && out.fill_index.is_empty()
            && out.item_count.is_empty()
            && out.items.is_empty()
            && out.rc.is_empty(),
        "buffers"
    );
}

/// `flat_scan` by hand: exclusive positions of counts[..min(len, cap)]
/// and their total.
///
/// Mutations caught: the scan ignoring its cap (the third case's
/// positions run to 4 and its total is 2); the scan ignoring its length
/// (the second case's); an inclusive scan.
#[test]
#[ignore = "g2"]
fn flat_scan_by_hand() {
    assert_eq!(flat_scan(&[0, 1, 0, 1], 4, 4), (vec![0, 0, 1, 1], 2));
    assert_eq!(flat_scan(&[0, 1, 0, 1, 7, 7], 4, 9), (vec![0, 0, 1, 1], 2));
    assert_eq!(flat_scan(&[0, 1, 0, 1], 4, 3), (vec![0, 0, 1], 1));
    assert_eq!(flat_scan(&[3, 2, 5], 3, 3), (vec![0, 3, 5], 10));
    assert_eq!(flat_scan(&[3, 2, 5], 0, 3), (vec![], 0));
}

/// `flat_expand` by hand: items 0 to min(total, bound), each the last
/// segment whose position is at most its index, `first` in cells.
///
/// Mutations caught: `flat_expand` ignoring its bound (the clamped cases
/// give every item, and `false`); the search taking the first segment
/// whose position is at most the index (a zero-count segment wins:
/// (1, 0) for (3, 0)); `first` off by one cell (8 for 16, or 1 for 8);
/// `first` in items rather than cells; the overflow flag set at total =
/// bound.
#[test]
#[ignore = "g2"]
fn flat_expand_by_hand() {
    let item = |segment, first| BatchItem { segment, first };
    assert_eq!(
        flat_expand(&[0, 0, 1, 1], 2, 2),
        (vec![item(1, 0), item(3, 0)], false)
    );
    assert_eq!(flat_expand(&[0, 0, 1, 1], 2, 1), (vec![item(1, 0)], true));
    assert_eq!(
        flat_expand(&[0], 3, 3),
        (vec![item(0, 0), item(0, 8), item(0, 16)], false)
    );
    // Counts 2, 0, 0, 1: the item at 2 is segment 3's, not 1's or 2's.
    assert_eq!(
        flat_expand(&[0, 2, 2, 2], 3, 5),
        (vec![item(0, 0), item(0, 8), item(3, 0)], false)
    );
    assert_eq!(
        flat_expand(&[0, 2, 2, 2], 3, 2),
        (vec![item(0, 0), item(0, 8)], true)
    );
    assert_eq!(flat_expand(&[0, 0], 0, 4), (vec![], false));
}

/// The model equals `transform_flat` and `segment_items` on the by-hand
/// shapes: one chain, one chain per fill, and seeded cuts; the
/// zero-segment fills between others in a chain.
///
/// Mutations caught: the vertex rule's tie term dropped (square 9.10 at
/// t = (1/64, 0)); the closing segment to the subpath's second point; a
/// single-vertex subpath kept; a zero-length segment dropped; ⌊ for ⌈ in
/// the item count (the 8- and 9-cell segments); the fill search taking
/// the first base ≤ g (a zero-segment fill has no row, so this shows only
/// where rows share a base: see [`empty_fills_and_chains`]); the padding
/// dropped.
#[test]
#[ignore = "g2"]
fn by_hand_shapes() {
    let mut cases = by_hand_cases();
    let zeros = zero_segment_cases();
    let n = cases.len();
    check("by hand, one chain", &cases, &[n], NO_RESERVE);
    check("by hand, a chain each", &cases, &vec![1; n], NO_RESERVE);
    // Zero-segment fills between the others.
    let mut between = Vec::new();
    for (k, c) in cases.drain(..).enumerate() {
        between.push(c);
        between.push(zeros[k % zeros.len()].clone());
    }
    let m = between.len();
    check("by hand with zeros, one chain", &between, &[m], NO_RESERVE);
    check(
        "by hand with zeros, chains of 3",
        &between,
        &chains_of(m, 3),
        NO_RESERVE,
    );
}

/// Chains that fill exactly: 16 squares (Σ n = 64, so the next chain's
/// segment base is 64 with no padding), then 2 squares and 3 triangles
/// (Σ I = 14 + 18 = 32, so the next chain's item base follows with no
/// padding), then a triangle.
///
/// Mutations caught: the alignment ⌈⌉ taken as ⌊⌋ + 1 (a full chain's
/// successor at 128, not 64; item base 160 becomes 192); the item base
/// aligned from the chain's actual items rather than its bound.
#[test]
#[ignore = "g2"]
fn chains_that_fill_exactly() {
    let mut cases: Vec<FlatCase> = (0..18)
        .map(|k| flat_common::case(&format!("square {k}"), square(), UNIT))
        .collect();
    for k in 0..4 {
        cases.push(flat_common::case(
            &format!("triangle {k}"),
            triangle(),
            UNIT,
        ));
    }
    let chains = [16, 5, 1];
    let tables = flat_tables(&pairs(&cases), &chains, NO_RESERVE);
    let bases: Vec<(u32, u32, u32, u32)> = tables
        .chains
        .iter()
        .map(|c| (c.segment_base, c.segments, c.item_base, c.item_bound))
        .collect();
    assert_eq!(
        bases,
        vec![(0, 64, 0, 112), (64, 17, 128, 32), (128, 3, 160, 6)],
        "bases"
    );
    assert_eq!(FLAT_SEGMENT_ALIGN, 64);
    assert_eq!(FLAT_ITEM_ALIGN, 32);
    check("chains that fill exactly", &cases, &chains, NO_RESERVE);
}

/// Empty fills and an empty chain between others: a chain of the square,
/// a chain of two zero-segment fills, a chain of the triangle; and a
/// chain of zero-segment fills only.
///
/// Mutations caught: a zero-segment fill given a row; an empty chain
/// given no counts row, or a base past the previous chain's padding; the
/// fill search taking the first row whose dense base is at most g (the
/// empty chain's successor shares no row base, but a row of n = 0 would).
#[test]
#[ignore = "g2"]
fn empty_fills_and_chains() {
    let zeros = zero_segment_cases();
    let cases = vec![
        flat_common::case("square", square(), UNIT),
        zeros[0].clone(),
        zeros[1].clone(),
        flat_common::case("triangle", triangle(), UNIT),
    ];
    let tables = flat_tables(&pairs(&cases), &[1, 2, 1], NO_RESERVE);
    assert_eq!(tables.rows.len(), 2, "rows");
    let bases: Vec<(core::ops::Range<u32>, u32, u32)> = tables
        .chains
        .iter()
        .map(|c| (c.rows.clone(), c.segment_base, c.item_base))
        .collect();
    assert_eq!(bases, vec![(0..1, 0, 0), (1..1, 64, 32), (1..2, 64, 32)]);
    check("empty chain between others", &cases, &[1, 2, 1], NO_RESERVE);
    check(
        "zero-segment fills only",
        &zeros,
        &[zeros.len()],
        NO_RESERVE,
    );
}

/// The model equals the reference on seeded paths and placements (design/
/// 016's generated, by-hand and clamp inputs), cut into one chain, a
/// chain each, and seeded cuts; the same path given twice is copied
/// twice.
///
/// Mutations caught: as [`by_hand_shapes`], on paths of many subpaths and
/// placements of every kind; a path given twice copied once (the second
/// row's arena base); `dense_base` restarted per chain.
#[test]
#[ignore = "g2"]
fn seeded_paths() {
    for seed in [0x017_2001u64, 0x017_2002] {
        let mut cases = seeded_cases(seed, 60);
        assert!(cases.len() > 100, "only {} seeded cases", cases.len());
        let again = cases[0].clone();
        cases.push(again);
        let n = cases.len();
        check(&format!("{seed:#x}, one chain"), &cases, &[n], NO_RESERVE);
        check(
            &format!("{seed:#x}, a chain each"),
            &cases,
            &vec![1; n],
            NO_RESERVE,
        );
        let mut rng = Rng::new(seed);
        let mut cuts = Vec::new();
        let mut left = n;
        while left > 0 {
            let k = (1 + rng.below(9)).min(left);
            cuts.push(k);
            left -= k;
        }
        check(
            &format!("{seed:#x}, seeded cuts"),
            &cases,
            &cuts,
            NO_RESERVE,
        );
    }
}

/// The model equals the reference on the corpus, in chains of 64 fills.
///
/// Mutations caught: as [`seeded_paths`], on the corpus's paths.
#[test]
#[ignore = "g2"]
fn corpus_paths() {
    let Some(cases) = corpus_cases() else {
        return;
    };
    assert!(cases.len() > 1000, "only {} corpus fills", cases.len());
    check("corpus", &cases, &chains_of(cases.len(), 64), NO_RESERVE);
}

/// P ≥ the actual pieces, I ≥ the items and the corner box ⊇ the box of
/// every vertex, per fill, on the by-hand cases, seeded placements across
/// G3's boundary and the corpus; and each chain's bounds are the sums of
/// its fills' P and I.
///
/// Mutations caught: P without its 3n term (short segments crossing a
/// pixel line each way); I without ⌈9n/8⌉; the corner box from two
/// corners only (a rotated placement); a chain's bound the largest of its
/// fills' rather than their sum.
#[test]
#[ignore = "g2"]
fn bounds_at_least_actual() {
    let mut cases = by_hand_cases();
    for seed in [0x017_2003u64, 0x017_2004, 0x017_2005] {
        cases.extend(seeded_cases(seed, 80));
    }
    if let Some(corpus) = corpus_cases() {
        cases.extend(corpus);
    }
    let failures: Vec<String> = cases.iter().filter_map(|c| bounds_hold(c).err()).collect();
    assert!(
        failures.is_empty(),
        "{} of {} fail:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
    let chains = chains_of(cases.len(), 7);
    let tables = flat_tables(&pairs(&cases), &chains, NO_RESERVE);
    let mut first = 0;
    for (c, (&len, chain)) in chains.iter().zip(&tables.chains).enumerate() {
        let (mut p, mut i) = (0u64, 0u64);
        for x in &cases[first..first + len] {
            let fig = spinext_core::flat::validate_flat(&x.flat).expect("valid");
            p += spinext_core::flat::piece_bound(&fig, x.placed.a);
            i += spinext_core::flat::item_bound(&fig, x.placed.a);
        }
        first += len;
        assert_eq!(chain.piece_bound, p, "chain {c}: Σ P");
        assert_eq!(u64::from(chain.item_bound), i, "chain {c}: Σ I");
    }
}

/// The model's clamps, with a reserve forced low in the model, one chain
/// of the by-hand shapes: items forced to 3, pieces to 5, both, and an
/// item reserve equal to the total. Nothing is written past the reserve
/// (`items` ends at the reserve), the padding stays zero, `RC_ITEMS` is
/// min(total, reserve), `RC_FLAT_TOTAL` the true total, `RC_OVERFLOW`
/// bit 1 exactly when the total exceeds the reserve, and the overflow
/// count (chains with a non-zero word) 1, or 0 at the total. In two
/// chains with the reserve below each chain's total, the count is 2.
///
/// Mutations caught: `flat_expand` ignoring its bound (items past the
/// reserve, `RC_ITEMS` the total); `flat_tables` ignoring the reserve
/// (the chain's bounds Σ P and Σ I); the overflow bit set at total =
/// bound, or as bit 0; `RC_FLAT_TOTAL` clamped.
#[test]
#[ignore = "g2"]
fn forced_reserve_in_the_model() {
    let cases: Vec<FlatCase> = by_hand_cases()
        .into_iter()
        .filter(|c| !c.name.contains("2^20"))
        .collect();
    let fills = pairs(&cases);
    let n = cases.len();
    let free = flat_stage(flat_tables(&fills, &[n], NO_RESERVE));
    let total = word(&free.rc[0][..], RC_FLAT_TOTAL);
    assert!(total > 3, "the shapes' items: {total}");
    for (what, reserve, overflow) in [
        ("items 3", [u32::MAX, 3], true),
        ("pieces 5", [5, u32::MAX], false),
        ("both", [5, 3], true),
        ("items at the total", [u32::MAX, total], false),
    ] {
        let got = flat_stage(flat_tables(&fills, &[n], reserve));
        assert_stage_eq(what, &got, &reference_stage(&fills, &[n], reserve));
        let chain = &got.tables.chains[0];
        assert_eq!(
            chain.piece_bound,
            free.tables.chains[0].piece_bound.min(u64::from(reserve[0])),
            "{what}: piece bound"
        );
        assert_eq!(
            chain.item_bound,
            free.tables.chains[0].item_bound.min(reserve[1]),
            "{what}: item bound"
        );
        assert_eq!(
            got.items.len(),
            (chain.item_base + chain.item_bound) as usize,
            "{what}: items past the reserve"
        );
        let rc = &got.rc[0][..];
        assert_eq!(word(rc, RC_FLAT_TOTAL), total, "{what}: RC_FLAT_TOTAL");
        assert_eq!(
            word(rc, RC_ITEMS),
            total.min(chain.item_bound),
            "{what}: RC_ITEMS"
        );
        assert_eq!(
            word(rc, RC_OVERFLOW),
            if overflow { 2 } else { 0 },
            "{what}: RC_OVERFLOW"
        );
        assert_eq!(
            overflow_count(&got.rc),
            u64::from(overflow),
            "{what}: overflow count"
        );
        assert_eq!(got.segments, free.segments, "{what}: segments");
        assert_eq!(got.item_count, free.item_count, "{what}: counts");
        assert_eq!(
            got.items[..],
            free.items[..got.items.len()],
            "{what}: the items kept"
        );
    }
    let half = n / 2;
    let two = flat_stage(flat_tables(&fills, &[half, n - half], [u32::MAX, 1]));
    assert_stage_eq(
        "two chains, items 1",
        &two,
        &reference_stage(&fills, &[half, n - half], [u32::MAX, 1]),
    );
    assert_eq!(overflow_count(&two.rc), 2, "two chains: overflow count");
}

/// `FlatRow` is the table's 80-byte row with `a` at byte 32 and `c` at
/// 64, the layout of its MSL twin (compared in effect at g3); the counts
/// words are 8, 9 and 10 and `RC_WORDS` 11.
///
/// Mutations caught: a field reordered or widened; `RC_WORDS` left at 8
/// (the new words outside the counts buffer).
#[test]
#[ignore = "g2"]
fn flat_row_layout_and_counts_words() {
    assert_eq!(RC_WORDS, 11, "RC_WORDS");
    assert_eq!((RC_FLAT_LEN, RC_FLAT_TOTAL, RC_OVERFLOW), (8, 9, 10));
    assert_eq!(size_of::<FlatRow>(), 80, "FlatRow's size");
    assert_eq!(offset_of!(FlatRow, a), 32, "FlatRow::a");
    assert_eq!(offset_of!(FlatRow, c), 64, "FlatRow::c");
    assert_eq!(offset_of!(FlatRow, pad), 28, "FlatRow::pad");
}
