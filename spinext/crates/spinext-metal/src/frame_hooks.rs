// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test hooks of capacity from candidates and packed keys (design/007,
//! "Capacity without a measuring pass", "Keys packed into the bits a
//! frame uses"), re-exported from [`crate::renderer::testing`]. Not a
//! stable interface.
//!
//! A render builds its place items from what the CPU knows of each
//! raster without a read-back ([`crate::model::packed::RasterBound`]:
//! the bound recorded when its fill was queued, or the exact extents of a
//! header already read), sizes the key and record buffers to the
//! candidate count before encoding, and draws a frame whose candidates
//! exceed the most one pass holds in bands chosen by
//! [`crate::model::packed::candidate_bands`], every band in the render's
//! one command buffer. Each pass's keys are packed by the
//! [`FrameKey`] of its damage box ([`crate::model::packed::frame_key`]),
//! and the sort runs ⌈tile bits / 8⌉ passes, on the tile row and column
//! only ([`crate::renderer::frame_sort_lo`]).
//!
//! The stage functions run one stage alone on the GPU on buffers the
//! caller supplies, taking the arguments of the model's function for
//! that stage in [`crate::model::packed`] and returning what it returns.

#![cfg(target_os = "macos")]

use spinext_core::layout::{FrameKey, PlaceItem, TileRange};
use spinext_core::{SurfaceSize, TileSize};

use spinext_core::layout::MAX_KEY_CAPACITY;

use crate::kernels::{KeyShifts, values_of};
use crate::metal::read_shared_range;
use crate::model::band::Band;
use crate::model::composite::CompositeInputs;
use crate::model::packed;
use crate::model::place::{Damage, FrameTables, Placed};
use crate::model::pool::PoolView;
use crate::renderer::MetalRenderer;
use crate::renderer::testing::FrameLog;

/// The bytes a flush writes per chain besides its segments, their fill
/// words and its fill table: the chain's counts words.
pub const CHAIN_COUNT_BYTES: u64 = 4 * crate::raster::RC_WORDS as u64;

/// One render pass of a frame: the band of tiles it covers and its keys'
/// capacity and layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPass {
    /// The tiles the pass covers: D_T's box for a frame drawn in one
    /// pass, else its band.
    pub band: Band,
    /// The pass's candidates, from its place items.
    pub candidates: u64,
    /// The key capacity the pass was encoded with: at least
    /// `candidates`, at most [`KeyLog::max_capacity`]. Its key and record
    /// buffers hold at least as many keys.
    pub capacity: u32,
    /// Its key's sorted bits ([`FrameKey::sorted_bits`]).
    pub sorted_bits: u32,
    /// The radix passes its sort ran: ⌈(64 − `frame_sort_lo`) / 8⌉
    /// ([`crate::renderer::frame_sort_lo`]), the tile bits' passes; 0
    /// when there is nothing to sort.
    pub sort_passes: u32,
}

/// What the last `render`, `render_in_place` or `render_unchecked` did
/// with keys. Empty after a render with no damaged tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyLog {
    /// The frame's candidates over all of D_T's box, from the place
    /// items the CPU built.
    pub candidates: u64,
    /// The most keys one pass holds: `MAX_KEY_CAPACITY`, or the forced
    /// capacity.
    pub max_capacity: u32,
    /// The passes in the order encoded: one, or one per band.
    pub passes: Vec<KeyPass>,
    /// Whether any tile was rendered by more than one pass of the render
    /// (the overflow-and-render-again of design/006).
    pub repeated: bool,
}

impl MetalRenderer {
    /// See [`crate::renderer::testing::Hooks::key_log`].
    pub(crate) fn key_log(&self) -> KeyLog {
        self.key_log.clone()
    }

    /// See [`crate::renderer::testing::Hooks::force_key_capacity`].
    pub(crate) fn force_key_capacity(&mut self, max: u32) {
        assert!(
            (1..=MAX_KEY_CAPACITY).contains(&max),
            "a forced key capacity of {max}"
        );
        self.max_capacity = max;
    }

    /// See [`crate::renderer::testing::Hooks::run_place_packed`].
    pub(crate) fn run_place_packed(
        &mut self,
        items: &[PlaceItem],
        tables: &FrameTables,
        pool: &PoolView<'_>,
        damage: &Damage,
        tile: TileSize,
        key: FrameKey,
    ) -> Placed {
        let capacity =
            u32::try_from(packed::candidates(items)).expect("a pass's candidates within 2^32");
        let shifts = KeyShifts::packed(key, damage);
        self.place_alone(items, tables, pool, damage, tile, capacity, &shifts, None)
    }

    /// See [`crate::renderer::testing::Hooks::run_sort_packed`].
    pub(crate) fn run_sort_packed(&mut self, keys: &[u64], key: FrameKey) -> Vec<u64> {
        assert!(
            self.sort.is_some(),
            "run_sort_packed needs a selection with the sort on the GPU"
        );
        if key.sorted_bits() == 0 {
            return keys.to_vec();
        }
        self.sort_alone(keys, key.lo())
    }

    /// See [`crate::renderer::testing::Hooks::run_sort_frame`].
    pub(crate) fn run_sort_frame(&mut self, keys: &[u64], key: FrameKey) -> Vec<u64> {
        assert!(
            self.sort.is_some(),
            "run_sort_frame needs a selection with the sort on the GPU"
        );
        self.sort_alone(keys, crate::renderer::frame_sort_lo(key))
    }

    /// See [`crate::renderer::testing::Hooks::run_segment_packed`].
    pub(crate) fn run_segment_packed(
        &mut self,
        sorted: &[u64],
        damage: &Damage,
        key: FrameKey,
    ) -> Vec<TileRange> {
        let total = sorted.len() as u32;
        self.segment_alone(sorted, damage, total, &KeyShifts::packed(key, damage), None)
    }

    /// See [`crate::renderer::testing::Hooks::run_composite_packed`].
    pub(crate) fn run_composite_packed(
        &mut self,
        inputs: &CompositeInputs<'_>,
        key: FrameKey,
        target: &mut [u32],
        counts: &mut [u32],
    ) {
        let shifts = KeyShifts::packed(key, inputs.damage);
        self.composite_alone(inputs, &shifts, target, counts);
    }
}

/// Test hooks of the opaque skip (design/007, "The opaque skip (R41)"):
/// place marks each solid key's record with `RECORD_SOLID` and its `k0`
/// (the conditions are [`crate::model::solid`]'s: an opaque instance
/// whose raster covers the tile fully, inside its clip rectangle, every
/// group of whose chain has opacity 255 and no clip or a clip covering
/// the tile fully), and segment moves each tile's range start up to the
/// key at `k0` of its last solid key (that key, or the clip key of the
/// outermost clipped group on its chain). The
/// stage functions take the arguments of the model's function for that
/// stage in [`crate::model::solid`] and return what it returns.
impl MetalRenderer {
    /// See [`crate::renderer::testing::Hooks::keys_skipped`].
    pub(crate) fn keys_skipped(&mut self) -> u64 {
        self.skip_stat(1)
    }

    /// See [`crate::renderer::testing::Hooks::solid_keys`].
    pub(crate) fn solid_keys(&mut self) -> u64 {
        self.skip_stat(0)
    }

    /// The sum over the last render's passes of stats word `at` (0 the
    /// keys marked solid, 1 the keys skipped), read from their counts
    /// buffers after waiting for every render still running. The waits
    /// are counted in a log that is dropped, so the last render's frame
    /// log stays as that render left it.
    fn skip_stat(&mut self, at: u32) -> u64 {
        let waited = self.wait_all_into(&mut FrameLog::default());
        self.timeline.or_panic(waited);
        self.skip_stats
            .iter()
            .map(|(counts, stats)| {
                let offset = 4 * (stats + at) as usize;
                // SAFETY: shared storage; `wait_all_into` above waited for
                // every render issued, the last one, which wrote these
                // counts, included.
                let bytes = unsafe { read_shared_range(counts, offset, 4) };
                u64::from(values_of::<u32>(&bytes)[0])
            })
            .sum()
    }

    /// See [`crate::renderer::testing::Hooks::run_place_solid`].
    #[expect(
        clippy::too_many_arguments,
        reason = "run_place's inputs, the surface and the key"
    )]
    pub(crate) fn run_place_solid(
        &mut self,
        items: &[PlaceItem],
        tables: &FrameTables,
        pool: &PoolView<'_>,
        damage: &Damage,
        tile: TileSize,
        size: SurfaceSize,
        key: FrameKey,
    ) -> Placed {
        let capacity =
            u32::try_from(packed::candidates(items)).expect("a pass's candidates within 2^32");
        let shifts = KeyShifts::packed(key, damage);
        self.place_alone(
            items,
            tables,
            pool,
            damage,
            tile,
            capacity,
            &shifts,
            Some(size),
        )
    }

    /// See [`crate::renderer::testing::Hooks::run_segment_solid`].
    pub(crate) fn run_segment_solid(
        &mut self,
        sorted: &[u64],
        records: &[u32],
        damage: &Damage,
        key: FrameKey,
        tile: TileSize,
    ) -> Vec<TileRange> {
        let total = sorted.len() as u32;
        let shifts = KeyShifts::packed(key, damage);
        self.segment_alone(sorted, damage, total, &shifts, Some((records, tile)))
    }
}
