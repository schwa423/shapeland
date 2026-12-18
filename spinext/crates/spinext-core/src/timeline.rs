// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The value type of a renderer's timeline (design/014, "Terms"): the
//! number a committed command buffer gets, which orders the CPU's access
//! to memory the GPU uses. Renderers that finish every call before
//! returning (`cpu`, `simd`) have only the value before any commit.

/// The counter's number for one committed command buffer: 1, 2, 3 in
/// commit order; 0 means "before any commit" (design/014, "Terms").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TimelineValue(u64);

impl TimelineValue {
    /// The value before any commit.
    pub const ZERO: Self = Self(0);

    /// The value numbered `n`.
    pub const fn new(n: u64) -> Self {
        Self(n)
    }

    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }

    /// The value after this one: what the next commit gets when this is
    /// issued.
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}
