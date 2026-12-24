// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stage's work handed to the renderer's threads in ranges, and the
//! trace slice of each (design/021, section 1 and step t5).
//!
//! A **range** is a run of consecutive items that one thread takes and
//! runs in order. With a pool, rayon chooses the ranges: a few for each
//! thread, more when a thread that has run out takes work from another,
//! never more than there are items. Without one, the calling thread runs
//! all the items as one range.

use spinext_trace::{Session, Span, span};

/// What the names of a renderer's worker threads start with; the worker's
/// index follows.
pub(crate) const WORKER_THREAD: &str = "spinext-simd-";

/// Runs `work` on each of `items`, among `pool`'s threads if there is
/// one, else in order on the calling thread. Returns when all are done.
///
/// While a trace is recorded, each range is one slice `range` on the track
/// of the thread that runs it, from before its first item to after its
/// last. Its arguments are `first`, the index in `items` of the range's
/// first item, and `items`, how many items it holds, 1 or more. The ranges
/// of a call share no item and together hold all of them; without items
/// there is no range. All of a call's slices have ended when it returns.
///
/// # Panics
///
/// If `work` panics, with its payload. The range it panicked in ends
/// there: its slice is recorded and holds the item that panicked. Items
/// that no thread had started may be left out.
pub(crate) fn for_each_range<T: Send>(
    items: Vec<T>,
    pool: Option<&rayon::ThreadPool>,
    work: impl Fn(T) + Send + Sync,
) {
    use rayon::prelude::*;
    match pool {
        // rayon makes the state once for each range it chooses, on the
        // thread that runs the range, and drops it there after the last
        // item. Neither the state nor the index changes how it splits.
        Some(pool) => pool.install(|| {
            items.into_par_iter().enumerate().for_each_init(
                Running::default,
                |range, (at, item)| {
                    range.start_item(at);
                    work(item);
                },
            );
        }),
        None => {
            let mut range = Running::default();
            for (at, item) in items.into_iter().enumerate() {
                range.start_item(at);
                work(item);
            }
        }
    }
}

/// A range while its thread runs it. Its slice starts at its first item
/// and ends, with the count of its items, when this drops, also by a
/// panic; one without items has no slice.
#[derive(Default)]
struct Running {
    slice: Option<Span>,
    /// The items started.
    items: usize,
}

impl Running {
    /// Before the range's next item, the one at `at` of the call's.
    #[inline]
    fn start_item(&mut self, at: usize) {
        if self.items == 0 {
            // An argument is evaluated only when recording, and before the
            // slice starts: the thread has its name, and its buffer, by
            // then.
            self.slice = Some(span!(
                "range",
                first = {
                    name_worker();
                    at
                }
            ));
        }
        self.items += 1;
    }
}

impl Drop for Running {
    #[inline]
    fn drop(&mut self) {
        if let Some(slice) = &mut self.slice {
            slice.arg("items", self.items);
        }
    }
}

/// Names the calling thread's track if it is a renderer's worker. The
/// first call in a session makes the thread's buffer:
/// [`SimdRenderer::make_trace_buffers`](crate::SimdRenderer::make_trace_buffers)'s,
/// or without that the worker's first recorded range's. Without a session
/// it does nothing.
#[cold]
pub(crate) fn name_worker() {
    let thread = std::thread::current();
    if thread.name().is_some_and(|n| n.starts_with(WORKER_THREAD)) {
        Session::name_thread("simd worker");
    }
}

#[cfg(test)]
mod tests;
