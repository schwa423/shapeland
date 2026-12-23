// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-cost` (design/021 section 6): what a recorded slice and a site
//! not recording cost, each the median of [`REPEATS`] loops of [`SITES`]
//! sites, the loop's own cost included. The site has one argument, as most
//! of the harness's with a loop have (`items`).

use std::time::Instant;

use spinext_trace::{Session, scope};

use super::CmdResult;
use crate::stats::median;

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
    let session = Session::start(SITES)?;
    let figure = |recording: bool| {
        let loops: Vec<f64> = (0..REPEATS)
            .map(|_| {
                session.record(recording);
                let start = Instant::now();
                sites(SITES);
                let ns = start.elapsed().as_nanos() as f64;
                session.record(false);
                session.drain();
                ns / SITES as f64
            })
            .collect();
        median(&loops).expect("REPEATS is not 0")
    };
    Ok(Cost {
        slice_ns: figure(true),
        site_ns: figure(false),
    })
}

/// The loop measured: the same code recording and not.
#[inline(never)]
fn sites(n: usize) {
    for i in 0..n {
        scope!("cost", items = i);
    }
}

/// What `trace-cost` prints: `recorded slice: N ns` and `site not
/// recording: N ns`, two decimals.
pub fn lines(c: &Cost) -> Vec<String> {
    vec![
        format!("recorded slice: {:.2} ns", c.slice_ns),
        format!("site not recording: {:.2} ns", c.site_ns),
    ]
}

/// The subcommand; it takes no argument.
pub fn command(args: &[String]) -> CmdResult {
    if let Some(a) = args.first() {
        return Err(super::bad_arguments(format!("unknown argument {a:?}")));
    }
    let cost = measure().map_err(|e| super::failed(e.to_string()))?;
    Ok(lines(&cost))
}
