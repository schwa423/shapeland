// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The recorder's clock on Mach host time (design/021 section 3, "The
//! mapping"): at a session's start, eight brackets of
//! `spinext_trace::clock::now` between two reads of Mach absolute time;
//! the tightest is kept.

use crate::profile::Timebase;

/// How many brackets [`Mapping::read`] takes.
pub const BRACKETS: usize = 8;

/// One read of the recorder's clock between two of Mach absolute time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    /// `now_ticks()` before.
    pub before: u64,
    /// `spinext_trace::clock::now()`, nanoseconds.
    pub clock_ns: u64,
    /// `now_ticks()` after.
    pub after: u64,
}

/// A clock read c and the host time H it was taken at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapping {
    /// c: the kept bracket's clock read, nanoseconds.
    pub c_ns: u64,
    /// H: the kept bracket's midpoint, host nanoseconds through the
    /// timebase, rounded down.
    pub h_ns: u64,
    /// The kept bracket's width, nanoseconds: the file's
    /// `clock_slack_ns`.
    pub slack_ns: u64,
}

impl Mapping {
    /// The mapping of the tightest of `brackets` (the first of equals);
    /// `None` without one.
    pub fn of(brackets: &[Bracket], tb: Timebase) -> Option<Mapping> {
        let _ = (brackets, tb);
        todo!()
    }

    /// Reads [`BRACKETS`] brackets now; an error where Mach time cannot be
    /// read.
    pub fn read() -> Result<Mapping, String> {
        todo!()
    }

    /// The recorder's time of the host time `host_s` (host seconds, a
    /// command buffer's `GPUStartTime`): `c + host_s * 10^9 - H`,
    /// nanoseconds, rounded to the nearest; negative before the clock's
    /// zero.
    pub fn at(&self, host_s: f64) -> i64 {
        let _ = host_s;
        todo!()
    }

    /// The host time, nanoseconds, of the recorder's time `clock_ns`:
    /// `H + clock_ns - c`.
    pub fn host_ns(&self, clock_ns: u64) -> i64 {
        let _ = clock_ns;
        todo!()
    }
}
