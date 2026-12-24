// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spinext's timing harness (`design/009-spinext-timing-harness.md`).
//!
//! - [`stats`]: medians and quartiles in the upper convention, the median
//!   of run medians, slow detection, the bootstrap interval of a ratio of
//!   medians, the "established" rule, Fisher's exact test. Pure Rust,
//!   every host.
//! - [`tsv`]: the three files `runs.tsv`, `samples.tsv`, `summary.tsv`.
//!   Every host.
//! - [`state`]: the machine's per-run state (design/009, "Machine
//!   state").
//! - [`profile`]: the measuring thread's profile (design/009, "The thread
//!   profile"): quality of service, the time-constraint policy, a
//!   workgroup interval, the process activity; the calling thread's CPU,
//!   the CPU to core-type map, the process's P-core CPU time.
//! - [`workloads`]: the workloads and the pure functions that turn what
//!   they observed into TSV rows; on macOS, `metal`'s stage set and paced
//!   full redraw, the calibration probes and the command-line host.
//! - [`run`]: the `run` and `app` subcommands: their arguments, one run,
//!   its files.
//! - [`compare`]: the `compare` subcommand: two builds' runs alternated,
//!   `compare.tsv` and the established rule applied per row, with its two
//!   guards (drift, near zero).
//! - [`checksum`]: the SHA-256 and size of a samples file, recorded in
//!   the tables computed from it (D-47).
//! - [`trace`]: a traced run's file and the subcommands that read it
//!   (design/021).
//! - `window` (macOS): the `app` subcommand's window, display link and
//!   present.
//! - [`demo`]: the `demo` subcommand (design/013), an interactive viewer
//!   reached from nothing else: its view and input logic and scene table
//!   on every host, its frame builder and window on macOS.
//! - `meadow` (macOS): a side scroller drawn by code, a scene of the demo
//!   and of the `game` blocks.
//! - `cards` (macOS): cards with soft shadows and a blurred panel, a scene
//!   of the demo (design/022, steps e5 and e6).
//!
//! [`state`] and [`profile`] read the machine on macOS; on other hosts
//! every item they read is [`Unavailable`], so the crate builds and its
//! pure parts are tested everywhere.

use std::fmt;

#[cfg(target_os = "macos")]
pub mod cards;
pub mod checksum;
pub mod compare;
pub mod demo;
#[cfg(target_os = "macos")]
pub mod meadow;
pub mod profile;
pub mod run;
pub mod state;
pub mod stats;
pub mod trace;
pub mod tsv;
#[cfg(target_os = "macos")]
pub mod window;
pub mod workloads;

/// Why an item could not be read or a part of the profile could not be
/// applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable(pub String);

impl Unavailable {
    /// An `Unavailable` with `reason`.
    pub fn new(reason: impl Into<String>) -> Self {
        Unavailable(reason.into())
    }
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unavailable: {}", self.0)
    }
}

impl std::error::Error for Unavailable {}

/// An item as read: its value, or why it is unavailable.
pub type Item<T> = Result<T, Unavailable>;
