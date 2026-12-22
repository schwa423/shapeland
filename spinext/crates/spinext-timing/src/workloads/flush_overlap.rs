// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/019 section 8's two units, each a group of its own and in no
//! default set: `flush-apart` and `bench-paced`.
//!
//! - `flush-apart:{unit}` ([`super::FLUSH_APART_UNITS`]): `bench-second`'s
//!   zoom frame, no markers, back to back, in two blocks
//!   ([`flush_apart_block`]): `joined`, the `bench-second` block's timed
//!   frame as it is; `apart`, the same frame with
//!   `Hooks::flush_no_wait()` between the build and `render_in_place`,
//!   so that the frame's flush is a command buffer of its own and E's one
//!   entry. Each block is checked as the `bench-second` block is, its
//!   check frames drawn with the flush joined.
//! - `bench-paced:{unit}` ([`super::BENCH_PACED_UNITS`]): the zoom frame,
//!   no markers, paced at [`BENCH_PACED_PERIOD_NS`] after `--warmup`
//!   frames at that cadence, for `--paced-frames` frames, in two blocks
//!   ([`bench_paced_block`]): `bench`'s builder, checked as the `bench`
//!   block is, and `bench-second`'s, checked as the `bench-second` block
//!   is.
//!
//! Rows and items are the `bench` and `bench-second` blocks' (the host's
//! paced items, `period_ns` among them, for `bench-paced`).

use super::bench::{
    BENCH_PACED_PERIOD_NS, BenchKind, SecondKind, bench_paced_block, flush_apart_block,
    scripted_views,
};
use super::bench_blocks::{bench_check, bench_time_as, load_unit, reference_frames};
use super::bench_second::second_check;
use super::host::{Host, Pace};
use crate::demo::frame::Stage;

/// The `flush-apart` unit `unit` (`{scene}-{W}x{H}`): its two blocks, as
/// the module says.
pub(super) fn flush_apart_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let tile = h.tile();
    let samples = h.params.b2b_samples;
    let views = scripted_views(BenchKind::Zoom, u.home, u.dims)
        .ok_or_else(|| format!("flush-apart {unit}: no second view"))?;
    for apart in [false, true] {
        let block = flush_apart_block(u.name, u.dims, apart);
        let checked = second_check(&block, &u, SecondKind::Bench(BenchKind::Zoom), &views, tile)?;
        bench_time_as(
            h,
            &block,
            checked,
            (&u.demo, u.size, tile, samples),
            &views,
            (false, Pace::B2b, apart),
        )?;
    }
    Ok(())
}

/// The `bench-paced` unit `unit` (`{scene}-{W}x{H}`): its two blocks, as
/// the module says.
pub(super) fn bench_paced_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let tile = h.tile();
    let p = h.params;
    let pace = Pace::Paced {
        period_ns: BENCH_PACED_PERIOD_NS,
        warmup: p.paced_warmup,
    };
    let kind = BenchKind::Zoom;
    let views = scripted_views(kind, u.home, u.dims)
        .ok_or_else(|| format!("bench-paced {unit}: no second view"))?;
    let scene = (&u.demo, u.size, tile, p.paced_frames);

    let block = bench_paced_block(u.name, u.dims, false);
    let mut refstage = Stage::new(u.reference)?;
    let want = reference_frames(&mut refstage, &u, &views, tile)
        .map_err(|e| format!("{block} reference: {e}"))?;
    drop(refstage);
    let checked = bench_check(
        &block,
        (&u.demo, u.size, tile),
        (kind, &views, &want),
        false,
        (u.source, u.reference_note),
        false,
    )?;
    bench_time_as(h, &block, checked, scene, &views, (false, pace, false))?;

    let block = bench_paced_block(u.name, u.dims, true);
    let checked = second_check(&block, &u, SecondKind::Bench(kind), &views, tile)?;
    bench_time_as(h, &block, checked, scene, &views, (false, pace, false))
}
