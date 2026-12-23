// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU's clock on host time (OQ-48, D-129): a line through two
//! readings of both clocks, one at the session's start and one at the end
//! of the block whose work it places. A GPU time is a stage marker's, in
//! ticks.
//!
//! A reading is `MTLDevice`'s `sampleTimestamps:gpuTimestamp:` between two
//! reads of Mach absolute time. Its CPU half is host nanoseconds (Mach time
//! through the timebase), not Mach ticks; a reading whose CPU half is not
//! between the two reads is of no use, and without two of use the stages
//! are placed as [`super::gpu`] says of a render without a clock.
//!
//! Every host: the readings come as plain numbers.

use crate::profile::{Timebase, now_ticks, timebase};

#[cfg(test)]
mod tests;

/// How many readings [`Pair::read`] takes.
pub const READINGS: usize = 8;

/// One reading of both clocks between two of Mach absolute time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// `now_ticks()` before.
    pub before: u64,
    /// The CPU half as Metal returned it, host nanoseconds.
    pub cpu_ns: u64,
    /// The GPU half as Metal returned it, GPU ticks.
    pub gpu: u64,
    /// `now_ticks()` after.
    pub after: u64,
}

/// A GPU time and the host time it was read at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    /// The kept reading's CPU half, host nanoseconds: not its bracket's
    /// midpoint, whose distance from it would make a tick's length wrong.
    pub host_ns: u64,
    /// The kept reading's GPU half, ticks.
    pub gpu: u64,
    /// How far apart the halves may be, nanoseconds: the kept reading's
    /// bracket and the one tick a read of Mach time is rounded down by,
    /// `after - before + 1` ticks through the timebase, rounded up.
    pub error_ns: u64,
}

impl Pair {
    /// The pair of the tightest of `readings` (the first of equals) among
    /// those whose CPU half lies in their bracket: at or after `before`
    /// and before `after`'s next tick, in host nanoseconds. `None` without
    /// one.
    pub fn of(readings: &[Reading], tb: Timebase) -> Option<Pair> {
        let (numer, denom) = (u128::from(tb.numer), u128::from(tb.denom));
        let used = |r: &&Reading| {
            let next = (u128::from(r.after) + 1) * numer;
            r.cpu_ns >= tb.ticks_to_ns(r.before) && u128::from(r.cpu_ns) * denom < next
        };
        let width = |r: &Reading| r.after.saturating_sub(r.before);
        let r = readings.iter().filter(used).min_by_key(|r| width(r))?;
        let error = ((u128::from(width(r)) + 1) * numer).div_ceil(denom);
        Some(Pair {
            host_ns: r.cpu_ns,
            gpu: r.gpu,
            error_ns: u64::try_from(error).unwrap_or(u64::MAX),
        })
    }

    /// Takes [`READINGS`] readings now, each a call of `sample`, which
    /// returns the CPU half and the GPU half; `None` when none is of use
    /// or Mach time cannot be read.
    pub fn read(mut sample: impl FnMut() -> (u64, u64)) -> Option<Pair> {
        let tb = timebase().ok()?;
        let mut readings = Vec::with_capacity(READINGS);
        for _ in 0..READINGS {
            let before = now_ticks().ok()?;
            let (cpu_ns, gpu) = sample();
            let after = now_ticks().ok()?;
            readings.push(Reading {
                before,
                cpu_ns,
                gpu,
                after,
            });
        }
        Pair::of(&readings, tb)
    }
}

/// The line through two pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuClock {
    first: Pair,
    last: Pair,
}

impl GpuClock {
    /// The clock through `first` and `last`; `None` unless both halves of
    /// `last` are later than `first`'s.
    pub fn between(first: Pair, last: Pair) -> Option<GpuClock> {
        let later = last.host_ns > first.host_ns && last.gpu > first.gpu;
        later.then_some(GpuClock { first, last })
    }

    /// The host nanoseconds and the GPU ticks between the pairs.
    fn span(&self) -> (u64, u64) {
        (
            self.last.host_ns - self.first.host_ns,
            self.last.gpu - self.first.gpu,
        )
    }

    /// The length of a GPU tick, nanoseconds.
    pub fn tick_ns(&self) -> f64 {
        let (ns, ticks) = self.span();
        ns as f64 / ticks as f64
    }

    /// The host time of the GPU time `gpu`, nanoseconds, rounded to the
    /// nearest, also before the first pair and after the last.
    pub fn host_ns(&self, gpu: u64) -> i64 {
        let (ns, ticks) = self.span();
        let (ns, ticks) = (i128::from(ns), i128::from(ticks));
        let since = (i128::from(gpu) - i128::from(self.first.gpu)) * ns;
        // Half a nanosecond always goes up, so that the order of two times
        // is kept on both sides of the first pair.
        let since = (2 * since + ticks).div_euclid(2 * ticks);
        (i128::from(self.first.host_ns) + since) as i64
    }

    /// How far [`host_ns`](GpuClock::host_ns) may be off between the
    /// pairs, nanoseconds: the larger of their errors.
    pub fn error_ns(&self) -> u64 {
        self.first.error_ns.max(self.last.error_ns)
    }
}
