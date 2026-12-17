// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The error word of a render's counts buffer, read on every path that
//! reads it, as cases of the GPU harness (`harness`, described in
//! `gpu.rs`): each in a child process under API and shader validation,
//! killed at its timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set
//! (D-21) and otherwise printing a skip line and passing.
//!
//! The word is set through the `force_error_word` hook, which starts
//! every pass of a render with it set, as composite sets it on an
//! internal error (`gpu_render.rs`'s stack bound sets it from the kernel,
//! through `render_unchecked`). With it set:
//!
//! - an in-place render's token panics in `wait`;
//! - an in-place render whose token is not waited for makes the later
//!   render that reclaims its frame slot panic instead;
//! - `render` panics;
//! - a token whose frame slot a later render took does not read that
//!   render's error word.

mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few renders of one small rectangle: under 10 s in debug under
/// shader validation, with a wide margin.
const TIMEOUT: Duration = Duration::from_secs(3 * 60);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// An in-place render that sets the error word: its token's `wait`
/// panics with the error word's message.
///
/// Mutation checked: with the generation test in `InPlace::wait`
/// replaced with `false &&`, this case fails (the wait returns).
#[test]
fn in_place_wait_reports_the_error_word() {
    run_in_child("error_word/wait", TIMEOUT);
}

/// An in-place render that sets the error word, its token not waited
/// for: a later in-place render that reclaims its frame slot panics with
/// the error word's message.
///
/// Mutation checked: with `frame_slot.unread = true;` deleted from
/// `render_in_place`, this case fails (no later render panics).
#[test]
fn reclaim_reports_an_unread_error_word() {
    run_in_child("error_word/reclaim", TIMEOUT);
}

/// A token whose frame slot was reused does not read the later render's
/// error word: render A in place and wait; render B in place with the
/// word set (it takes A's slot, the first free one) and its wait panics;
/// then A's wait returns.
///
/// Mutation checked: with the generation test in `InPlace::wait()`
/// replaced with `true ||`, this case fails (A's wait panics with
/// "internal error: composite set the error word").
#[test]
fn a_stale_token_does_not_read_a_reused_slots_error_word() {
    run_in_child("error_word/stale_token", TIMEOUT);
}

/// A skip statistic waits for every render: after an in-place render
/// that sets the error word, its token not waited for, `keys_skipped`
/// panics with the error word's message, since its wait reclaims every
/// frame slot and reclaiming the in-place render's slot reports its
/// unread error word.
///
/// Mutation checked: with `self.wait_all_into(&mut FrameLog::default());`
/// deleted from `skip_stat()`, this case fails (`keys_skipped` returns).
#[test]
fn a_skip_stat_reports_an_unread_error_word() {
    run_in_child("error_word/skip_stat", TIMEOUT);
}

/// A render that sets the error word panics with its message.
///
/// Mutation checked: with the error word's assertion deleted from
/// `render`, this case fails (the render returns).
#[test]
fn render_reports_the_error_word() {
    run_in_child("error_word/render", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use spinext_core::{
        Color, FillRule, Frame, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_metal::renderer::{MetalRenderer, SLOTS};

    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{fill, instance, rect};

    /// The message of the panic a set error word raises.
    const MESSAGE: &str = "internal error: composite set the error word";

    /// The tile size of the frames.
    const TILE: TileSize = TileSize::T16;

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "error_word/wait" => wait(),
            "error_word/reclaim" => reclaim(),
            "error_word/render" => render(),
            "error_word/stale_token" => stale_token(),
            "error_word/skip_stat" => skip_stat(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// A renderer holding one rectangle, and a frame of it on a 40 × 30
    /// surface, its whole surface damaged.
    fn setup() -> (MetalRenderer, Frame) {
        let mut r = MetalRenderer::new().expect("a Metal device");
        let id: RasterId = r
            .rasterize(&fill(rect(1, 1, 38, 28), FillRule::NonZero))
            .expect("rasterize");
        let size = SurfaceSize::new(40, 30);
        let mut f = Frame::new(size, Color::new(30, 30, 30, 255));
        f.instances = vec![instance(id, 0, 0, Color::new(0, 120, 200, 220), 0)];
        f.damage = vec![Rect::of_surface(size)];
        (r, f)
    }

    /// A panic's message: its payload's text, or empty.
    fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
        payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("")
    }

    /// Runs `f`, requiring it to panic with [`MESSAGE`].
    #[track_caller]
    fn assert_error_word_panic(what: &str, f: impl FnOnce()) {
        let Err(payload) = catch_unwind(AssertUnwindSafe(f)) else {
            panic!("{what}: returned; expected a panic on the error word");
        };
        let message = panic_message(payload.as_ref());
        assert!(
            message.contains(MESSAGE),
            "{what}: panicked with {message:?}, not on the error word"
        );
    }

    fn wait() {
        let (mut r, frame) = setup();
        r.force_error_word(true);
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render_in_place");
        assert_error_word_panic("the token's wait", || token.wait());
    }

    /// After the in-place render that sets the word, in-place renders
    /// that leave it clear until one reclaims the first's slot: the
    /// first render's slot is reclaimed by the [`SLOTS`]th render after
    /// it at the latest, since a render takes a finished slot or else
    /// the oldest.
    fn reclaim() {
        let (mut r, frame) = setup();
        r.force_error_word(true);
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render_in_place");
        r.force_error_word(false);
        let mut panicked = false;
        for n in 0..SLOTS {
            let rendered = catch_unwind(AssertUnwindSafe(|| {
                r.render_in_place(&frame, TILE, &frame.damage)
                    .expect("render_in_place")
            }));
            match rendered {
                Ok(later) => drop(later),
                Err(payload) => {
                    let message = panic_message(payload.as_ref());
                    assert!(
                        message.contains(MESSAGE),
                        "later render {n}: panicked with {message:?}, not on the error word"
                    );
                    panicked = true;
                    break;
                }
            }
        }
        assert!(
            panicked,
            "{SLOTS} later renders: none reclaimed the slot and reported its error word"
        );
        drop(token);
    }

    fn render() {
        let (mut r, frame) = setup();
        r.force_error_word(true);
        let mut target = Target::new(frame.size);
        assert_error_word_panic("render", || {
            let _ = r.render(&frame, TILE, &mut target);
        });
    }

    fn stale_token() {
        let (mut r, frame) = setup();
        let a = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render_in_place");
        a.wait();
        r.force_error_word(true);
        let b = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render_in_place");
        assert_error_word_panic("B's wait", || b.wait());
        r.force_error_word(false);
        a.wait();
    }

    fn skip_stat() {
        let (mut r, frame) = setup();
        r.force_error_word(true);
        let token = r
            .render_in_place(&frame, TILE, &frame.damage)
            .expect("render_in_place");
        r.force_error_word(false);
        assert_error_word_panic("keys_skipped", || {
            r.keys_skipped();
        });
        drop(token);
    }
}
