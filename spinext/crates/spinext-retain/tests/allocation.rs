// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the layer allocates, counted per thread by a global allocator of
//! this test binary's own: a request that hits allocates nothing once an
//! earlier frame has grown the frame's buffers, and the `Preparer` lent
//! to a miss keeps its scratch from one frame to the next.

// Clippy for aarch64-linux-android reports this lint on `ALLOCATIONS`,
// whose initializer is `const`.
#![allow(clippy::missing_const_for_thread_local)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use spinext_core::{
    Error, Fill, FillRule, Frame, Path, Point, PreparedFill, Preparer, RasterId, RasterValue,
    Renderer, Target, TileSize, Transform,
};
use spinext_retain::Layer;

/// The system allocator, counting the allocations made on each thread.
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call is forwarded to `System` unchanged; the count is a
// const-initialised thread local, which itself never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|c| c.set(c.get() + 1));
        // SAFETY: the caller's contract is `System`'s.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.with(|c| c.set(c.get() + 1));
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// The allocations made on this thread so far.
fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}

/// A renderer that issues ids and keeps nothing else.
#[derive(Default)]
struct Ids(u32);

impl Renderer for Ids {
    fn name(&self) -> &str {
        "ids"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        self.0 += 1;
        Ok(RasterId(self.0))
    }

    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        Ok(())
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        Ok(RasterValue::new())
    }

    fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
        Ok(())
    }
}

/// A fill with curves, so that preparing it uses every part of the
/// `Preparer`'s scratch; `k` moves its points.
fn fill(k: u32) -> Fill {
    let k = f64::from(k);
    let mut path = Path::new();
    path.move_to(1.0 + k, 1.0);
    for i in 0..24 {
        let i = f64::from(i);
        path.quad_to(
            Point::new(20.0 + i * 3.0, 4.0 + k),
            Point::new(10.0 + i * 2.0, 30.0 - i),
        );
    }
    path.close();
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::new(1.5, 0.25, -0.25, 1.5),
    }
}

/// A miss's closure that prepares `fill(k)` with the layer's `Preparer`.
fn make(k: u32) -> impl FnOnce(&mut Preparer) -> Result<(PreparedFill, ()), Error> {
    move |p| Ok((p.prepare(&fill(k))?, ()))
}

/// Requests that hit allocate nothing once an earlier frame of as many
/// wants has grown the frame's buffers.
#[test]
fn a_hit_allocates_nothing() {
    const N: u32 = 300;
    let mut r = Ids::default();
    let mut layer = Layer::<u32>::new();
    for k in 0..N {
        layer.request(k, make(k)).unwrap();
    }
    layer.commit(&mut r).unwrap();
    for _ in 0..3 {
        let before = allocations();
        for k in 0..N {
            // Each key twice: the second is the frame's own duplicate.
            for _ in 0..2 {
                layer
                    .request(k, |_| -> Result<(PreparedFill, ()), Error> {
                        panic!("a hit called the closure")
                    })
                    .unwrap();
            }
        }
        assert_eq!(allocations() - before, 0, "{N} hits allocated");
        let c = layer.commit(&mut r).unwrap();
        assert_eq!((c.prepared, c.rasters.len()), (0, N as usize));
    }
}

/// The allocations of preparing `fill(k)` inside a miss's closure.
fn allocations_of_a_miss(layer: &mut Layer<u32>, r: &mut Ids, k: u32) -> usize {
    let mut n = None;
    layer
        .request(k, |p| {
            let f = fill(k);
            let before = allocations();
            let f = p.prepare(&f)?;
            n = Some(allocations() - before);
            Ok::<_, Error>((f, ()))
        })
        .unwrap();
    layer.commit(r).unwrap();
    n.expect("a miss calls the closure")
}

/// The `Preparer` lent to misses is the layer's, held across frames: once
/// a frame has prepared a fill, a later frame's miss of a fill as large
/// allocates only its output, fewer allocations than a fresh `Preparer`
/// makes for the same fill.
#[test]
fn the_preparers_scratch_is_kept_across_frames() {
    let mut r = Ids::default();
    let mut layer = Layer::<u32>::new();
    let first = allocations_of_a_miss(&mut layer, &mut r, 0);
    let fresh = {
        let f = fill(1);
        let before = allocations();
        let p = Preparer::new().prepare(&f).unwrap();
        let n = allocations() - before;
        drop(p);
        n
    };
    // Frames 2 and 3 miss on new keys of fills as large as frame 1's.
    for k in 1..3 {
        let n = allocations_of_a_miss(&mut layer, &mut r, k);
        assert!(
            n < fresh,
            "frame {}: a miss allocated {n} times, a fresh Preparer {fresh} (frame 1: {first})",
            k + 1
        );
    }
}
