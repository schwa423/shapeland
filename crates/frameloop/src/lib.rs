// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Double-buffer blit/render frame-loop state machine.
//!
//! Implements the loop of `design/002-rendering-harness.md`, generic over a
//! small blit-target trait so its logic is testable without a GPU. Boundary
//! rules: depends on `shapeland-damage` only; knows nothing of any concrete
//! renderer. The blit-forward stage (loop steps 3–4) is factored as a single
//! replaceable seam — see 002, "Decision: seam, not mode".

#![forbid(unsafe_code)]

pub use shapeland_damage as damage;
