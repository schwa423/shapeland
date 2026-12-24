// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd`, Spinext's multithreaded, vectorized CPU implementation of
//! `spinext/SPEC.md`. Its output must equal `cpu`'s byte for byte at every
//! thread count and tile size (R46).
//!
//! Structure: a raster is stored per tile of its own pixel grid
//! (`raster`); a frame is composited tile row by tile row, each damaged
//! tile row a unit of parallel work on the renderer's own thread pool
//! (`compose`); the per-pixel arithmetic is in small kernels over row
//! slices (`kernels`), each with a scalar and a vector form ([`Kernels`]).
//!
//! The batch calls, a render and its parts are trace slices on the calling
//! thread, and each range of tile rows is one on the thread that runs it
//! (`ranges`; design/021, `spinext/TRACE.md` lists them): never one a fill,
//! an instance or a tile.

mod compose;
mod image;
mod kernels;
mod ranges;
mod raster;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use spinext_core::flat::validate_placed;
use spinext_core::flat_renderer::{FlatId, FlatRenderer, FlatStore};
use spinext_core::{
    Error, FlatPath, Frame, ImageDesc, ImageId, Intermediates, Placed, PreparedFill, RasterBytes,
    RasterId, RasterValue, Renderer, Target, TexelRect, TileSize, TimelineValue, transform_flat,
    validate_prepared_fill, validate_render_with_images,
};
use spinext_trace::scope;

use crate::image::Image;
pub use crate::kernels::Kernels;
#[doc(hidden)]
pub use crate::raster::PARALLEL_SEGMENTS;
use crate::raster::{Raster, parallel_pool};

/// A callback run in each worker thread as it starts, given its index.
type ThreadStart = Box<dyn Fn(usize) + Send + Sync + 'static>;

/// The `simd` renderer: rasterizes prepared fills, retains their rasters,
/// holds images and composites frames, with its work spread over a fixed
/// number of worker threads. Raster and image ids are never reused within
/// one renderer.
#[derive(Debug)]
pub struct SimdRenderer {
    /// The number of worker threads, at least 1.
    threads: usize,
    /// The renderer's own pool of `threads` threads when there is more
    /// than one; with one, all work runs on the calling thread.
    pool: Option<rayon::ThreadPool>,
    /// The forms of the row kernels it runs.
    kernels: Kernels,
    /// The id the next raster gets; ids only increase.
    next_id: u32,
    rasters: BTreeMap<RasterId, Raster>,
    /// The id the next image gets; ids only increase.
    next_image_id: u32,
    images: BTreeMap<ImageId, Image>,
    /// The flattened paths uploaded (design/017).
    flats: FlatStore,
}

impl SimdRenderer {
    /// A renderer holding no rasters and no images, with as many worker
    /// threads as the machine offers
    /// ([`std::thread::available_parallelism`], or 1 when that is unknown).
    pub fn new() -> Self {
        let n = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        Self::with_threads(n)
    }

    /// A renderer holding no rasters and no images, with exactly `n`
    /// worker threads. With `n` = 1 all work runs on the calling thread.
    /// It runs the default forms of the row kernels ([`Kernels::default`],
    /// the vector forms). This is the production constructor.
    ///
    /// # Panics
    ///
    /// If `n` is 0, or if the operating system cannot start the threads.
    pub fn with_threads(n: usize) -> Self {
        // Repeats the callee's assert so that the panic names the function
        // the caller used.
        assert!(
            n >= 1,
            "SimdRenderer::with_threads: n must be at least 1, got {n}"
        );
        Self::with_threads_and_kernels(n, Kernels::default())
    }

    /// A renderer holding no rasters and no images, with exactly `n`
    /// worker threads, running the row kernels in the forms `kernels`. Its
    /// output is the same whatever `kernels` is. The choice exists for
    /// measurement and checking (see [`Kernels`]);
    /// [`SimdRenderer::with_threads`] is the production constructor.
    ///
    /// # Panics
    ///
    /// If `n` is 0, or if the operating system cannot start the threads.
    pub fn with_threads_and_kernels(n: usize, kernels: Kernels) -> Self {
        assert!(
            n >= 1,
            "SimdRenderer::with_threads_and_kernels: n must be at least 1, got {n}"
        );
        Self::build(n, kernels, None)
    }

    /// A renderer as [`SimdRenderer::with_threads`] makes it, with
    /// exactly `n` worker threads, that runs `start` once in each worker
    /// thread of its pool as the thread starts, before the thread runs
    /// any of the renderer's work, with the worker's index (0 to n - 1).
    /// The call may come after this returns. `start` is never run on the
    /// calling thread, so with `n` = 1, where all work runs on the
    /// calling thread, it is never run at all. It is for an embedder (or
    /// a timing harness) to set each worker's thread profile, such as its
    /// quality of service; the renderer sets none itself.
    ///
    /// ```
    /// use std::sync::atomic::{AtomicUsize, Ordering};
    /// use std::sync::Arc;
    ///
    /// let started = Arc::new(AtomicUsize::new(0));
    /// let counter = started.clone();
    /// let r = spinext_simd::SimdRenderer::with_thread_start(2, move |_worker| {
    ///     counter.fetch_add(1, Ordering::Relaxed);
    /// });
    /// assert_eq!(r.threads(), 2);
    /// ```
    ///
    /// # Panics
    ///
    /// If `n` is 0, or if the operating system cannot start the threads.
    pub fn with_thread_start(n: usize, start: impl Fn(usize) + Send + Sync + 'static) -> Self {
        assert!(
            n >= 1,
            "SimdRenderer::with_thread_start: n must be at least 1, got {n}"
        );
        Self::build(n, Kernels::default(), Some(Box::new(start)))
    }

    /// A renderer with `n` (at least 1) worker threads running `kernels`,
    /// each worker running `start` as it starts.
    fn build(n: usize, kernels: Kernels, start: Option<ThreadStart>) -> Self {
        let pool = (n > 1).then(|| {
            let builder = rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .thread_name(|k| format!("{}{k}", ranges::WORKER_THREAD));
            let builder = match start {
                Some(start) => builder.start_handler(start),
                None => builder,
            };
            builder
                .build()
                .expect("SimdRenderer: starting the worker threads")
        });
        Self {
            threads: n,
            pool,
            kernels,
            next_id: 0,
            rasters: BTreeMap::new(),
            next_image_id: 0,
            images: BTreeMap::new(),
            flats: FlatStore::new(),
        }
    }

    /// The number of worker threads.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// The forms of the row kernels it runs.
    pub fn kernels(&self) -> Kernels {
        self.kernels
    }

    /// Makes the trace buffer of every worker thread in the live trace
    /// session (`spinext_trace::Session`), whether or not it is recording
    /// yet, and returns when all are made. Without a session, or with 1
    /// thread, it makes none.
    ///
    /// It is for a timing harness to call after the session's start and
    /// before the first frame it records, on the renderer it times
    /// (design/021, section 3). A buffer takes the session's events a
    /// thread times the size of an event, about 16 MB by the harness's
    /// default, until the session ends. Without the call a worker makes
    /// its buffer in the first render that records a range on it.
    pub fn make_trace_buffers(&self) {
        if let Some(pool) = &self.pool {
            pool.broadcast(|_| ranges::name_worker());
        }
    }

    /// How many of `fills` are rasterized on the pool's threads.
    fn shared_fills(&self, fills: &[PreparedFill]) -> usize {
        let pool = self.pool.as_ref();
        fills
            .iter()
            .filter(|f| parallel_pool(pool, f.segments.len()).is_some())
            .count()
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }

    fn unknown_image(image: ImageId) -> Error {
        Error::UnknownImage { image, paint: None }
    }
}

impl Default for SimdRenderer {
    /// [`SimdRenderer::new`].
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for SimdRenderer {
    fn name(&self) -> &str {
        "simd"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        // The raster is built in full before the id is taken, so a panic
        // while building it leaves the renderer as it was.
        let raster = Raster::new(&fill.segments, fill.rule, self.pool.as_ref(), self.kernels);
        let id = RasterId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("raster ids exhausted: ids are never reused");
        self.rasters.insert(id, raster);
        Ok(id)
    }

    /// Validates every fill first, failing with the first invalid fill's
    /// error and retaining nothing, then rasterizes them in slice order.
    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        scope!(
            "simd_rasterize_all",
            items = fills.len(),
            shared = self.shared_fills(fills)
        );
        for fill in fills {
            validate_prepared_fill(fill)?;
        }
        fills.iter().map(|fill| self.rasterize(fill)).collect()
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters
            .remove(&raster)
            .map(|_| ())
            .ok_or(Self::unknown(raster))
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.rasters
            .get(&raster)
            .map(Raster::value)
            .ok_or(Self::unknown(raster))
    }

    /// Renders a frame (R40, R44, R48, R50) after checking it (R7). On
    /// error the target is unchanged. Rendering reads the rasters and the
    /// images and changes no state of the renderer.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        scope!("simd_render");
        {
            scope!("validate");
            validate_render_with_images(
                frame,
                target,
                |id| self.rasters.contains_key(&id),
                |id| self.images.get(&id).map(|i| i.desc),
            )?;
        }
        compose::render_frame(
            &self.rasters,
            &self.images,
            frame,
            tile,
            target,
            self.pool.as_ref(),
            self.kernels,
        );
        Ok(())
    }

    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        desc.validate()?;
        let image = Image::new(desc);
        let id = ImageId(self.next_image_id);
        self.next_image_id = self
            .next_image_id
            .checked_add(1)
            .expect("image ids exhausted: ids are never reused");
        self.images.insert(id, image);
        Ok(id)
    }

    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        let held = self
            .images
            .get_mut(&image)
            .ok_or(Self::unknown_image(image))?;
        held.desc.validate_write(rect, bytes.len())?;
        held.write(rect, bytes);
        Ok(())
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.images
            .remove(&image)
            .map(|_| ())
            .ok_or(Self::unknown_image(image))
    }
}

impl SimdRenderer {
    /// The renderer's store of uploaded paths (design/017 "Test
    /// surfaces"), so that a test installs
    /// `FlatStore::starting_at(u32::MAX - 1)` for the exhaustion case.
    #[doc(hidden)]
    pub fn flat_store_mut(&mut self) -> &mut FlatStore {
        &mut self.flats
    }

    /// The prepared fill of the path held under `flat` under `placed`:
    /// [`UnknownFlat`](Error::UnknownFlat) for an id not held, then
    /// `validate_placed`, then `transform_flat`.
    fn placed_fill(&self, flat: FlatId, placed: &Placed) -> Result<PreparedFill, Error> {
        let (path, figures) = self.flats.get(flat)?;
        validate_placed(figures, placed)?;
        Ok(transform_flat(path, placed))
    }
}

/// design/017's flat paths, held in a [`FlatStore`]: `rasterize_placed`
/// is `validate_placed`, `transform_flat`, `rasterize`.
impl FlatRenderer for SimdRenderer {
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        self.flats.upload(flat)
    }

    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed) -> Result<RasterId, Error> {
        let fill = self.placed_fill(flat, placed)?;
        self.rasterize(&fill)
    }

    /// Every pair is checked before any is rasterized, so a failure
    /// retains nothing.
    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        scope!("simd_rasterize_placed_all", items = fills.len());
        for (flat, placed) in fills {
            let (_, figures) = self.flats.get(*flat)?;
            validate_placed(figures, placed)?;
        }
        fills
            .iter()
            .map(|(flat, placed)| self.rasterize_placed(*flat, placed))
            .collect()
    }

    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        self.flats.release(flat)
    }

    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        self.flats.bytes(flat)
    }
}

/// `simd` finishes every call before returning, so its timeline has only
/// [`TimelineValue::default()`], both issued and completed.
impl Intermediates for SimdRenderer {
    /// [`TimelineValue::default()`].
    fn completed(&self) -> TimelineValue {
        TimelineValue::default()
    }

    /// `Some(TimelineValue::default())` for a held raster.
    fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        self.rasters
            .get(&raster)
            .map(|_| Some(TimelineValue::default()))
            .ok_or(Self::unknown(raster))
    }

    /// Returns at once for [`TimelineValue::default()`].
    ///
    /// # Panics
    ///
    /// If `value` is above it, the last value issued.
    fn wait_until(&self, value: TimelineValue) {
        let issued = TimelineValue::default();
        assert!(
            value <= issued,
            "wait_until({}) is above the last value issued, {}: it would never complete",
            value.get(),
            issued.get()
        );
    }

    /// Exact, from one pass over the raster's stored tiles: O(tiles ×
    /// 256) with no allocation (see `Raster::counts`).
    fn bytes(&self, raster: RasterId) -> Result<RasterBytes, Error> {
        let r = self.rasters.get(&raster).ok_or(Self::unknown(raster))?;
        let (entries, rows) = r.counts();
        Ok(RasterBytes {
            bytes: RasterBytes::size(entries, rows + 1),
            exact: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use spinext_trace::{Session, counter, test_lock};

    use super::*;

    /// After [`SimdRenderer::make_trace_buffers`], called while nothing
    /// records, every worker has its buffer, so a render has none to make;
    /// without the call no worker has one. A counter recorded on a thread
    /// without a buffer leaves the slice `register` on its track: that is
    /// how the recorder shows a buffer being made. A buffer made by naming
    /// the thread, as a render's first range does, leaves no slice, so the
    /// workers are asked in place of the render.
    ///
    /// The crate's other unit tests may record beside this one, so it
    /// reads only the tracks it names itself.
    #[test]
    fn make_trace_buffers_makes_every_workers() {
        const PROBED: &str = "make_trace_buffers test worker";
        let _lock = test_lock();
        for n in [1, 2, 3] {
            for ask in [false, true] {
                let r = SimdRenderer::with_threads(n);
                let session = Session::start(1 << 10).unwrap();
                if ask {
                    r.make_trace_buffers();
                }
                session.record(true);
                if let Some(pool) = &r.pool {
                    pool.broadcast(|_| {
                        counter("probe", 1);
                        Session::name_thread(PROBED);
                    });
                }
                session.record(false);
                let d = session.drain();
                let made = d.tracks.iter().filter(|t| t.name == PROBED);
                let made: Vec<&str> = made.flat_map(|t| &t.slices).map(|s| s.name).collect();
                let without = if ask || n == 1 { 0 } else { n };
                assert_eq!(made, vec!["register"; without], "{n} threads, asked: {ask}");
            }
        }
    }

    /// With 1 thread the renderer has no pool, so all work runs on the
    /// calling thread; with more it has its own pool of exactly that many
    /// threads.
    ///
    /// Mutation checked: building a pool at n = 1 (`n >= 1` for `n > 1`
    /// in `with_threads_and_kernels()`) fails this test.
    #[test]
    fn own_pool_only_above_one_thread() {
        assert!(SimdRenderer::with_threads(1).pool.is_none());
        assert!(
            SimdRenderer::with_threads_and_kernels(1, Kernels::Scalar)
                .pool
                .is_none()
        );
        for n in [2, 4] {
            let r = SimdRenderer::with_threads(n);
            assert_eq!(
                r.pool.as_ref().map(rayon::ThreadPool::current_num_threads),
                Some(n)
            );
        }
    }
}
