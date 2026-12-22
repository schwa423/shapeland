// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sites held to `spinext/TRACE.md` (design/021 section 5, "Names"):
//! the literals of the macros in a crate's sources, and the file's rows.
//!
//! `TRACE.md`'s rows are those of its tables whose header is `| Crate |
//! Track | Path | Arguments |`: the category, the track, the path and the
//! arguments' names, each name in backquotes, the arguments separated by
//! commas (`-` for none). A counter's row has the track `counter`, its
//! name as the path and no arguments.

use std::collections::BTreeSet;

/// The track of a counter's row.
pub const COUNTER_TRACK: &str = "counter";

/// One row of `TRACE.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The category: the crate's name less `spinext-`.
    pub cat: String,
    /// The track.
    pub track: String,
    /// The path from the track's root, joined by `/`; a counter's name.
    pub path: String,
    /// The arguments' names, in the row's order.
    pub args: Vec<String>,
}

impl Row {
    /// The slice's own name: the path's last component.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
}

/// The rows of `trace_md`'s tables. An error for a row of such a table
/// without four cells or with a cell not of the module's form.
pub fn rows(trace_md: &str) -> Result<Vec<Row>, String> {
    let _ = trace_md;
    todo!()
}

/// The first argument of every `scope!` and `span!` call in the Rust
/// source `text`, bare or by a path (`spinext_trace::scope!`), with any
/// delimiter; not those in comments or in string and character literals.
/// An error for a call whose first argument is not a plain string
/// literal.
pub fn site_names(text: &str) -> Result<BTreeSet<String>, String> {
    let _ = text;
    todo!()
}
