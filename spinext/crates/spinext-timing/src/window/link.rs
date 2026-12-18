// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render thread's `CAMetalDisplayLink` (design/009, "The window"):
//! made on the render thread and added to its run loop, at a preferred
//! frame rate of 120 Hz; its delegate keeps the latest update until the
//! render thread takes it. The render thread waits for an update by
//! running its run loop for at most 50 ms at a time, so it blocks, never
//! spins, and gives up after a limit.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
use objc2_quartz_core::{
    CAFrameRateRange, CAMetalDisplayLink, CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate,
    CAMetalDrawable, CAMetalLayer,
};

use crate::profile;

/// One display update as the render thread takes it.
pub struct Update {
    /// The drawable to present the update's frame to.
    pub drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    /// The update's `targetTimestamp`: the time by which its frame should
    /// be committed, host seconds.
    pub target_s: f64,
    /// The update's `targetPresentationTimestamp`: when its frame is
    /// expected on the display, host seconds.
    pub presentation_s: f64,
    /// When the delegate received it, Mach ticks.
    pub arrived: u64,
}

/// The delegate's state: the update not yet taken, and how many updates
/// a newer one replaced before they were taken.
struct Ivars {
    pending: RefCell<Option<Update>>,
    replaced: Cell<u64>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "SpinextTimingDisplayLinkDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl CAMetalDisplayLinkDelegate for Delegate {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn metal_display_link_needs_update(
            &self,
            _link: &CAMetalDisplayLink,
            update: &CAMetalDisplayLinkUpdate,
        ) {
            let u = Update {
                drawable: update.drawable(),
                target_s: update.targetTimestamp(),
                presentation_s: update.targetPresentationTimestamp(),
                arrived: profile::now_ticks().unwrap_or(0),
            };
            if self.ivars().pending.replace(Some(u)).is_some() {
                self.ivars().replaced.set(self.ivars().replaced.get() + 1);
            }
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars {
            pending: RefCell::new(None),
            replaced: Cell::new(0),
        });
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

/// The display link on the calling thread's run loop.
pub struct DisplayLink {
    link: Retained<CAMetalDisplayLink>,
    delegate: Retained<Delegate>,
}

impl DisplayLink {
    /// A display link on `layer` at a preferred `hz` (minimum, maximum and
    /// preferred all `hz`), added to the calling thread's run loop in the
    /// default mode, paused.
    pub fn new(layer: &CAMetalLayer, hz: f32) -> DisplayLink {
        let link = CAMetalDisplayLink::initWithMetalLayer(CAMetalDisplayLink::alloc(), layer);
        let delegate = Delegate::new();
        link.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        link.setPreferredFrameRateRange(CAFrameRateRange {
            minimum: hz,
            maximum: hz,
            preferred: hz,
        });
        link.setPaused(true);
        // SAFETY: the current thread's run loop, on the current thread,
        // which runs it while it waits for updates.
        unsafe {
            link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSDefaultRunLoopMode);
        }
        DisplayLink { link, delegate }
    }

    /// Pauses or resumes the updates; an update not taken is dropped
    /// either way, so that a block starts with a fresh one.
    pub fn set_paused(&self, paused: bool) {
        self.link.setPaused(paused);
        self.delegate.ivars().pending.replace(None);
    }

    /// The updates a newer one replaced before the render thread took
    /// them, since the link was made.
    pub fn replaced(&self) -> u64 {
        self.delegate.ivars().replaced.get()
    }

    /// The next update: the one waiting, or the first to arrive while the
    /// thread runs its run loop, for at most `limit`. Fails after `limit`
    /// with no update, or if the run loop has no source to wait on.
    pub fn next(&self, limit: Duration) -> Result<Update, String> {
        let start = Instant::now();
        loop {
            if let Some(u) = self.delegate.ivars().pending.take() {
                return Ok(u);
            }
            if start.elapsed() >= limit {
                return Err(format!(
                    "no display update in {} ms (is the display on and the screen unlocked?)",
                    limit.as_millis()
                ));
            }
            let until = NSDate::dateWithTimeIntervalSinceNow(0.05);
            // SAFETY: the default mode's name, a constant of Foundation.
            let mode = unsafe { NSDefaultRunLoopMode };
            if !NSRunLoop::currentRunLoop().runMode_beforeDate(mode, &until) {
                return Err("the render thread's run loop has no source".into());
            }
        }
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        self.link.invalidate();
    }
}
