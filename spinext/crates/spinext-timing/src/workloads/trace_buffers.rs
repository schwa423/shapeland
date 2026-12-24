// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests that a traced block's worker threads have their trace buffers
//! before its first frame (design/021, section 3). [`Host::block`] asks
//! for them ([`Frames::make_trace_buffers`]), once a block and first of
//! all: tested here, on the GPU (only with `SPINEXT_REQUIRE_METAL=1`,
//! otherwise a skip line and a pass), whose probe a block needs. And each
//! kind of block that times `simd` makes them when asked: tested beside
//! the block, by [`assert_buffers_when_asked`]. No test reads a time.

use objc2_metal::MTLCreateSystemDefaultDevice;
use spinext_trace::{Session, counter, test_lock};

use super::Params;
use super::host::{FrameOut, Frames, Host, Pace};
use crate::trace::TraceMode;

/// The track of the thread that registers between the asking and the frame.
const MARKER: &str = "marker";
/// The track of each of `simd`'s worker threads.
const WORKER: &str = "simd worker";

/// Asks `w`, the frames of a block on `simd` with worker threads, for its
/// trace buffers, registers a thread of its own, and records one frame:
/// every worker's track with a range of the frame must have been
/// registered before that thread's, and there must be one.
/// `Session::drain` gives the threads' tracks in the order registered.
///
/// The caller runs alone in its process (`crate::trace::tests::alone`):
/// another test's `simd` would add workers' tracks.
#[track_caller]
pub(super) fn assert_buffers_when_asked(w: &mut dyn Frames, what: &str) {
    let _lock = test_lock();
    let session = Session::start(1 << 10).unwrap();
    w.make_trace_buffers();
    session.record(true);
    // The first event of a thread without a buffer leaves the slice
    // `register`, so the marker's track is not left out as empty.
    std::thread::spawn(|| {
        counter("marker", 1);
        Session::name_thread(MARKER);
    })
    .join()
    .unwrap();
    w.setup().unwrap();
    w.frame().unwrap();
    session.record(false);
    let d = session.drain();
    let names: Vec<&str> = d.tracks.iter().map(|t| t.name.as_str()).collect();
    let marker = names.iter().position(|n| *n == MARKER).unwrap();
    let workers = |names: &[&str]| names.iter().filter(|n| **n == WORKER).count();
    assert_eq!(
        workers(&names[marker..]),
        0,
        "{what}: workers without a buffer before the frame: {names:?}"
    );
    assert!(
        workers(&names[..marker]) > 0,
        "{what}: no worker had a range: {names:?}"
    );
}

/// Frames that only note the calls they get.
#[derive(Default)]
struct Noted {
    calls: std::cell::RefCell<Vec<&'static str>>,
}

impl Frames for Noted {
    fn make_trace_buffers(&self) {
        self.calls.borrow_mut().push("buffers");
    }

    fn setup(&mut self) -> Result<(), String> {
        self.calls.get_mut().push("setup");
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        self.calls.get_mut().push("frame");
        Ok(FrameOut {
            rows: vec![("frame_wall".to_string(), 1.0)],
            gpu: None,
            traced: None,
        })
    }
}

/// In a traced run every block, the second as the first, is asked for its
/// buffers once, before its first setup and frame, warm-up included; in an
/// untraced run none is.
///
/// Fails for the call left out of [`Host::block`], made for the run's
/// first block only, made after the warm-up, or made in every run.
#[test]
fn a_traced_block_is_asked_for_its_buffers_first() {
    const TEST: &str = "workloads::trace_buffers::a_traced_block_is_asked_for_its_buffers_first";
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {TEST}: SPINEXT_REQUIRE_METAL is not set");
        return;
    }
    if !crate::trace::tests::alone(TEST) {
        return;
    }
    let _lock = test_lock();
    let device = MTLCreateSystemDefaultDevice().expect("a Metal device");
    for (trace, asked) in [(TraceMode::Discard, 1), (TraceMode::Off, 0)] {
        let params = Params {
            trace,
            trace_events: 1 << 10,
            ..Params::default()
        };
        let mut h = Host::for_tests(params).unwrap();
        for block in ["first", "second"] {
            let mut w = Noted::default();
            h.block(block.into(), Pace::B2b, 2, &device, &mut w, Vec::new())
                .unwrap();
            let calls = w.calls.into_inner();
            let n = calls.iter().filter(|c| **c == "buffers").count();
            assert_eq!(n, asked, "{trace:?}, {block}: times asked");
            let first = if asked == 1 { "buffers" } else { "setup" };
            assert_eq!(calls[0], first, "{trace:?}, {block}: the first call");
        }
    }
}
