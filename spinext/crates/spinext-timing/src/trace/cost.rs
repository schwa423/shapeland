// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-cost` (design/021 section 6): what a recorded slice and a site
//! not recording cost, each the median of [`REPEATS`] loops of [`SITES`]
//! sites, the loop's own cost included.

use super::CmdResult;

/// The sites of one loop.
pub const SITES: usize = 1_000_000;
/// The loops of a figure.
pub const REPEATS: usize = 5;

/// The two figures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    /// Nanoseconds a recorded slice.
    pub slice_ns: f64,
    /// Nanoseconds a site not recording.
    pub site_ns: f64,
}

/// Measures both, in a session of its own whose buffer drops nothing;
/// `Busy` when another session lives.
pub fn measure() -> Result<Cost, spinext_trace::Busy> {
    todo!()
}

/// What `trace-cost` prints: `recorded slice: N ns` and `site not
/// recording: N ns`, two decimals.
pub fn lines(c: &Cost) -> Vec<String> {
    let _ = c;
    todo!()
}

/// The subcommand; it takes no argument.
pub fn command(args: &[String]) -> CmdResult {
    let _ = args;
    todo!()
}
