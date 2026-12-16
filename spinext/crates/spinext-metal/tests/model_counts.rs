// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model's key and piece counts against `cpu`'s counters
//! (`spinext/COUNTERS.md`, read as `spinext-cpu/tests/counters.rs` reads
//! them), on the cases of `common` at every tile size.
//!
//! On a frame whose fills are closed (every fill `prepare` makes, R20)
//! and whose clipped groups have instances, design/006 ("Stage 3:
//! place") makes place's keys `COUNTERS.md`'s: its instance keys (slot 1)
//! number `keys_damage`, those with the edge bit `edge_keys` and the rest
//! `span_keys`; its clip keys (slot 0) number `clip_keys_damage`, split
//! the same way into `clip_edge_keys` and `clip_span_keys`. A frame with a
//! clipped group without instances is played but not compared, since
//! `COUNTERS.md` counts that group's clip keys and place does not place
//! them. Every raster's rasterize pieces equal `cpu`'s `pieces`.

mod common;

use common::{
    Case, clipped_groups_have_instances, generated_cases, multiapp_cases, play_beside,
    rounded_multiapp_cases,
};
use spinext_core::TileSize;
use spinext_core::layout::{KEY, SLOT_CLIP, SLOT_INSTANCE, WHO};
use spinext_metal::model::ModelRenderer;

/// The counts of `COUNTERS.md` that place's keys give.
#[derive(Debug, Default, PartialEq, Eq)]
struct KeyCounts {
    keys: u64,
    edge: u64,
    span: u64,
    clip_keys: u64,
    clip_edge: u64,
    clip_span: u64,
}

/// For each case and tile size: every frame's keys, and every raster's
/// pieces, equal `cpu`'s counts. Requires at least one frame compared
/// per case and tile size.
#[track_caller]
fn assert_counts_equal_cpu(cases: &[Case]) {
    for case in cases {
        for tile in TileSize::ALL {
            let mut compared = 0;
            let mut m = ModelRenderer::new();
            play_beside(&case.name, &case.sequence, tile, &mut m, |s| {
                for &(mine, theirs, _) in s.new {
                    let expected = s.cpu.raster_counts(theirs).expect("held").pieces;
                    assert_eq!(
                        s.r.raster_pieces(mine),
                        Some(expected),
                        "{}: pieces of {mine:?}",
                        s.what
                    );
                }
                if !clipped_groups_have_instances(s.frame) {
                    return;
                }
                let want = s
                    .cpu
                    .frame_counts(s.cpu_frame, &s.cpu_frame.damage, tile)
                    .expect("cpu counts");
                let want = KeyCounts {
                    keys: want.keys_damage,
                    edge: want.edge_keys,
                    span: want.span_keys,
                    clip_keys: want.clip_keys_damage,
                    clip_edge: want.clip_edge_keys,
                    clip_span: want.clip_span_keys,
                };
                let keys = s.r.keys();
                let records = s.r.records();
                let words = spinext_core::layout::record_words(tile.pixels()) as usize;
                let mut got = KeyCounts::default();
                for &key in keys {
                    let record = KEY.field("record").get(key) as usize;
                    let who = u64::from(records[record * words]);
                    let edge = WHO.field("edge").get(who) == 1;
                    match KEY.field("slot").get(key) as u32 {
                        SLOT_INSTANCE => {
                            got.keys += 1;
                            *if edge { &mut got.edge } else { &mut got.span } += 1;
                        }
                        SLOT_CLIP => {
                            got.clip_keys += 1;
                            *if edge {
                                &mut got.clip_edge
                            } else {
                                &mut got.clip_span
                            } += 1;
                        }
                        _ => unreachable!("a one-bit field"),
                    }
                }
                assert_eq!(got, want, "{}: model's keys against cpu's counters", s.what);
                compared += 1;
            });
            assert!(
                compared > 0,
                "{}, T{}: no frame compared",
                case.name,
                tile.pixels()
            );
        }
    }
}

/// Seeded sequences, half of them with group clips.
#[test]
#[ignore = "s4-4"]
fn generated_counts_equal_cpu() {
    assert_counts_equal_cpu(&generated_cases());
}

/// The three multi-app scenes without window clips.
#[test]
#[ignore = "s4-4"]
fn multiapp_counts_equal_cpu() {
    assert_counts_equal_cpu(&multiapp_cases(None));
}

/// The three multi-app scenes with rounded window clips.
#[test]
#[ignore = "s4-4"]
fn rounded_multiapp_counts_equal_cpu() {
    assert_counts_equal_cpu(&rounded_multiapp_cases());
}
