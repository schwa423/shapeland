// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Allocation-free damage-rect representation and frame damage history.
//!
//! Implements `design/001-damage.md`. Boundary rules: pure logic only — no
//! graphics or platform dependencies, no heap allocation in steady state.
//! This crate sits in shapeland's core-portable subset and must remain
//! usable as-is in a Fuchsia port.

#![forbid(unsafe_code)]
