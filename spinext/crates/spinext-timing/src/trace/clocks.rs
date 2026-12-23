// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU's clock on host time (OQ-48, D-129): a line through two
//! readings of both clocks, one at the session's start and one after the
//! work it places. A GPU time is a stage marker's, in ticks.
//!
//! A reading is `MTLDevice`'s `sampleTimestamps:gpuTimestamp:` between two
//! reads of Mach absolute time. Its CPU half is host nanoseconds (Mach time
//! through the timebase), not Mach ticks; a reading whose CPU half is not
//! between the two reads is of no use, and without two of use the stages
//! are placed as [`super::gpu`] says of a render without a clock.
//!
//! Every host: the readings come as plain numbers.

use crate::profile::Timebase;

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
        let _ = (readings, tb);
        todo!("t7")
    }

    /// Takes [`READINGS`] readings now, each a call of `sample`, which
    /// returns the CPU half and the GPU half; `None` when none is of use
    /// or Mach time cannot be read.
    pub fn read(sample: impl FnMut() -> (u64, u64)) -> Option<Pair> {
        let _ = sample;
        todo!("t7")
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
        let _ = (first, last);
        todo!("t7")
    }

    /// The length of a GPU tick, nanoseconds.
    pub fn tick_ns(&self) -> f64 {
        let _ = (self.first, self.last);
        todo!("t7")
    }

    /// The host time of the GPU time `gpu`, nanoseconds, rounded to the
    /// nearest, also before the first pair and after the last.
    pub fn host_ns(&self, gpu: u64) -> i64 {
        let _ = gpu;
        todo!("t7")
    }

    /// How far [`host_ns`](GpuClock::host_ns) may be off between the
    /// pairs, nanoseconds: the larger of their errors.
    pub fn error_ns(&self) -> u64 {
        todo!("t7")
    }
}
