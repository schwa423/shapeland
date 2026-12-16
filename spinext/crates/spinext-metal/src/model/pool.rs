// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The raster pool: every held raster's entry list and row table in two
//! shared arrays, and a table of raster headers that says where each
//! lies (design/006, "Layouts: one source").

use spinext_core::layout::{Entry, PoolState, RasterHeader};

use super::rasterize::RasterBuffers;

/// A read-only view of the pool, as the per-render stages bind it.
#[derive(Clone, Copy, Debug)]
pub struct PoolView<'a> {
    /// The entries of every held raster.
    pub entries: &'a [Entry],
    /// The row starts of every held raster, each relative to its
    /// raster's first entry.
    pub row_starts: &'a [u32],
    /// The headers, by header index.
    pub headers: &'a [RasterHeader],
}

impl PoolView<'_> {
    /// Row `j` (in the raster's grid) of the raster with header `h`, as
    /// the pool index of its first entry and its entries; `None` when the
    /// raster has no such row.
    pub fn row(&self, h: &RasterHeader, j: i64) -> Option<(u32, &[Entry])> {
        let r = j - i64::from(h.j0);
        if r < 0 || r >= i64::from(h.rows) {
            return None;
        }
        let at = h.row_base as usize + r as usize;
        let (s, e) = (self.row_starts[at], self.row_starts[at + 1]);
        let base = h.entry_base + s;
        Some((
            base,
            &self.entries[base as usize..(h.entry_base + e) as usize],
        ))
    }
}

/// The pool. A raster's entries and row starts are appended when it is
/// added; a released raster's become garbage, and the arrays are
/// compacted when the garbage outgrows what is held. Header indices are
/// reused after a release.
#[derive(Debug, Default)]
pub struct RasterPool {
    entries: Vec<Entry>,
    row_starts: Vec<u32>,
    headers: Vec<RasterHeader>,
    /// Whether each header index holds a raster.
    live: Vec<bool>,
    /// Header indices free for reuse, the last one first.
    free: Vec<u32>,
    /// Entries and row starts of released rasters still in the arrays.
    dead: usize,
}

/// The garbage below which the pool is never compacted.
const COMPACT_MIN: usize = 1 << 16;

impl RasterPool {
    /// The pool as the stages read it.
    pub fn view(&self) -> PoolView<'_> {
        PoolView {
            entries: &self.entries,
            row_starts: &self.row_starts,
            headers: &self.headers,
        }
    }

    /// Places a raster in the pool and returns its header index.
    pub fn add(&mut self, raster: RasterBuffers) -> u32 {
        let mut header = raster.header;
        header.entry_base = u32::try_from(self.entries.len()).expect("pool within 2^32 entries");
        header.row_base = u32::try_from(self.row_starts.len()).expect("pool within 2^32 rows");
        self.entries.extend_from_slice(&raster.entries);
        self.row_starts.extend_from_slice(&raster.row_starts);
        match self.free.pop() {
            Some(index) => {
                self.headers[index as usize] = header;
                self.live[index as usize] = true;
                index
            }
            None => {
                self.headers.push(header);
                self.live.push(true);
                (self.headers.len() - 1) as u32
            }
        }
    }

    /// Releases the raster with header `index`.
    pub fn remove(&mut self, index: u32) {
        let h = self.headers[index as usize];
        self.live[index as usize] = false;
        self.free.push(index);
        self.dead += self.entry_count(&h) + h.rows as usize + 1;
        let held = self.entries.len() + self.row_starts.len() - self.dead;
        if self.dead > COMPACT_MIN && self.dead > held {
            self.compact();
        }
    }

    /// The header with index `index`.
    pub fn header(&self, index: u32) -> RasterHeader {
        self.headers[index as usize]
    }

    /// The entries of the raster with header `index`.
    pub fn entries(&self, index: u32) -> &[Entry] {
        let h = &self.headers[index as usize];
        let start = h.entry_base as usize;
        &self.entries[start..start + self.entry_count(h)]
    }

    /// The row table of the raster with header `index`.
    pub fn row_starts(&self, index: u32) -> &[u32] {
        let h = &self.headers[index as usize];
        let start = h.row_base as usize;
        &self.row_starts[start..start + h.rows as usize + 1]
    }

    fn entry_count(&self, h: &RasterHeader) -> usize {
        self.row_starts[h.row_base as usize + h.rows as usize] as usize
    }

    /// Moves every held raster to the front of the arrays, in header
    /// order, and drops the garbage.
    fn compact(&mut self) {
        let mut entries = Vec::new();
        let mut row_starts = Vec::new();
        for index in 0..self.headers.len() {
            if !self.live[index] {
                continue;
            }
            let h = self.headers[index];
            let rows = &self.row_starts[h.row_base as usize..][..h.rows as usize + 1];
            let n = rows[h.rows as usize] as usize;
            let base = entries.len() as u32;
            let row_base = row_starts.len() as u32;
            entries.extend_from_slice(&self.entries[h.entry_base as usize..][..n]);
            row_starts.extend_from_slice(rows);
            self.headers[index].entry_base = base;
            self.headers[index].row_base = row_base;
        }
        self.entries = entries;
        self.row_starts = row_starts;
        self.dead = 0;
    }
}

/// The pool as the batched rasterize stage writes it in place (design/007,
/// "Into the pool"): the entry and row arrays, the header table and the
/// state that says where the arrays end. `entries` holds exactly
/// `state.entry_end` entries and `row_starts` exactly `state.row_end`
/// words; the GPU's buffers may be longer, and their words past the ends
/// are not part of the pool.
///
/// A raster's row starts are relative to its first entry, as in
/// [`RasterPool`]; after them come the reserved words of its batch's
/// bound, each holding its entry count (`BatchFill::row_base`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolBuffers {
    /// The entries of every raster written.
    pub entries: Vec<Entry>,
    /// The row words of every raster written.
    pub row_starts: Vec<u32>,
    /// The headers, by header index.
    pub headers: Vec<RasterHeader>,
    /// Where the arrays end.
    pub state: PoolState,
}
