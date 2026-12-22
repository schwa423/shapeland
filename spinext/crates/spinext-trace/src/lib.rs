// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spinext's trace recorder (design/021, sections 2 and 3): nested slices
//! per thread, counters, and two macros, [`scope!`] and [`span!`].
//!
//! ```
//! use spinext_trace::{Session, scope, span};
//! let _one = spinext_trace::test_lock();
//! let n = 3u32;
//! {
//!     scope!("flush", fills = n); // a slice to the end of the block
//!     let mut s = span!("commit"); // a slice until `s` drops
//!     s.arg("value", 7u64); // a value known later
//! } // no session: nothing is recorded, `n` is not read
//! ```
//!
//! - A **site** names itself with a literal; its category is its crate's
//!   name less `spinext-` ([`category`]: `timing`, `metal`). Arguments
//!   are integers, floats or static strings ([`Value`]), at most
//!   [`MAX_ARGS`]: a macro call with more does not compile, and a
//!   [`Span::arg`] past the fourth is ignored, the first four kept.
//! - A site not recording is one relaxed load of a static and a branch;
//!   the macros' argument expressions are evaluated only when recording
//!   ([`Span::arg`]'s are a function's: always).
//! - A guard made while recording reads [`clock::now`] when made and when
//!   dropped, and writes one complete slice to its thread's buffer of
//!   fixed capacity then, also when recording was turned off between; a
//!   full buffer drops the slice and counts it.
//! - One [`Session`] a process. A thread has a track from its
//!   registration on: [`Session::start`] registers the calling thread and
//!   touches its whole buffer, [`Session::name_thread`] registers and
//!   names a thread; one that records without either is `thread-N` and its
//!   first event is a slice `register` (the time of making its buffer).
//!   `N` is the number of threads registered before it in the session.
//!
//! `std` only: no dependency, no Spinext type, no platform code.

use std::sync::MutexGuard;

/// The most arguments a slice carries.
pub const MAX_ARGS: usize = 4;

/// An argument's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// An unsigned integer.
    U64(u64),
    /// A signed integer.
    I64(i64),
    /// A float.
    F64(f64),
    /// A static string.
    Str(&'static str),
}

macro_rules! value_from {
    ($($t:ty => $v:ident as $w:ty),* $(,)?) => {$(
        impl From<$t> for Value {
            fn from(v: $t) -> Value {
                Value::$v(v as $w)
            }
        }
    )*};
}

value_from! {
    u8 => U64 as u64, u16 => U64 as u64, u32 => U64 as u64, u64 => U64 as u64,
    usize => U64 as u64,
    i8 => I64 as i64, i16 => I64 as i64, i32 => I64 as i64, i64 => I64 as i64,
    isize => I64 as i64,
    f32 => F64 as f64, f64 => F64 as f64,
}

impl From<&'static str> for Value {
    fn from(v: &'static str) -> Value {
        Value::Str(v)
    }
}

/// A track that is not a thread, by its name: one kind of GPU work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track(pub &'static str);

/// Another [`Session`] is alive in the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("another trace session is alive in this process")
    }
}

impl std::error::Error for Busy {}

/// A recorded slice.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    /// The site's literal.
    pub name: &'static str,
    /// The site's [`category`]; empty for a slice of [`track_slice`] and
    /// for `register`.
    pub cat: &'static str,
    /// Its start on [`clock::now`]'s clock.
    pub start_ns: u64,
    /// Its duration.
    pub dur_ns: u64,
    /// Its arguments, in the order given.
    pub args: Vec<(&'static str, Value)>,
}

/// One track's slices.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackSlices {
    /// The thread's name (`thread-N` without one), or the [`Track`]'s.
    pub name: String,
    /// Whether it is a thread.
    pub thread: bool,
    /// Its slices, each before the ones it holds: by start, then longest
    /// first, then the last written first. A [`Track`]'s are in the order
    /// given.
    pub slices: Vec<Slice>,
}

/// A counter's value at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counter {
    /// The counter's name.
    pub name: &'static str,
    /// When it was recorded, on [`clock::now`]'s clock.
    pub at_ns: u64,
    /// Its value.
    pub value: u64,
}

/// What [`Session::drain`] takes: everything recorded since the session's
/// start or the last drain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drained {
    /// The threads in the order registered, then the other tracks in the
    /// order first used; a track with no slice since the last drain is
    /// left out.
    pub tracks: Vec<TrackSlices>,
    /// The counters' values in the order recorded.
    pub counters: Vec<Counter>,
    /// Events (slices and counter values) dropped by a full buffer.
    pub dropped: u64,
}

/// The recorder's clock.
pub mod clock {
    /// Nanoseconds since the recorder's first read in the process, by
    /// `std::time::Instant`; never goes back. The only place a platform
    /// would differ.
    pub fn now() -> u64 {
        todo!()
    }
}

/// The recorder's state for one run; at most one in a process. Dropping
/// it stops recording and forgets every thread's track.
#[derive(Debug)]
pub struct Session {
    _private: (),
}

impl Session {
    /// Starts a session with buffers of `events_per_thread` events a
    /// thread (slices and counter values), not recording yet; registers
    /// the calling thread and touches its whole buffer. [`Busy`] while
    /// another session lives.
    pub fn start(events_per_thread: usize) -> Result<Session, Busy> {
        let _ = events_per_thread;
        todo!()
    }

    /// Turns recording on or off, for the whole process.
    pub fn record(&self, on: bool) {
        let _ = on;
        todo!()
    }

    /// Names the calling thread's track, registering the thread if it is
    /// not yet; without a session it does nothing.
    pub fn name_thread(name: &'static str) {
        let _ = name;
        todo!()
    }

    /// Takes every thread's events and the dropped count, leaving the
    /// buffers empty, the count 0 and the threads registered.
    pub fn drain(&self) -> Drained {
        todo!()
    }
}

impl Drop for Session {
    fn drop(&mut self) {}
}

/// Records a complete slice on `track`, at the times given, when
/// recording; at most [`MAX_ARGS`] of `args`, the first. For the harness's
/// GPU work.
pub fn track_slice(
    track: Track,
    name: &'static str,
    start_ns: u64,
    dur_ns: u64,
    args: &[(&'static str, Value)],
) {
    let _ = (track, name, start_ns, dur_ns, args);
    todo!()
}

/// Records `value` of the counter `name` now, when recording.
pub fn counter(name: &'static str, value: u64) {
    let _ = (name, value);
    todo!()
}

/// The guard [`span!`] returns: a slice from its making to its drop.
#[derive(Debug)]
#[must_use = "the slice ends when the guard drops"]
pub struct Span {
    _private: (),
}

impl Span {
    /// The macros' guard, recording or not.
    #[doc(hidden)]
    #[inline]
    pub fn off() -> Span {
        Span { _private: () }
    }

    /// The macros' guard when recording.
    #[doc(hidden)]
    pub fn on(name: &'static str, cat: &'static str, args: &[(&'static str, Value)]) -> Span {
        let _ = (name, cat, args);
        todo!()
    }

    /// Adds the argument `name`; ignored past [`MAX_ARGS`] and when the
    /// slice is not recorded.
    #[inline]
    pub fn arg(&mut self, name: &'static str, value: impl Into<Value>) {
        let _ = (name, value.into());
    }
}

impl Drop for Span {
    #[inline]
    fn drop(&mut self) {}
}

/// Whether slices are being recorded: one relaxed load.
#[doc(hidden)]
#[inline(always)]
pub fn recording() -> bool {
    false
}

/// A site's category: its package's name less `spinext-`.
///
/// ```
/// assert_eq!(spinext_trace::category("spinext-timing"), "timing");
/// assert_eq!(spinext_trace::category("other"), "other");
/// ```
pub const fn category(package: &'static str) -> &'static str {
    let (p, prefix) = (package.as_bytes(), b"spinext-");
    let mut i = 0;
    while i < prefix.len() {
        if i >= p.len() || p[i] != prefix[i] {
            return package;
        }
        i += 1;
    }
    package.split_at(i).1
}

/// Held by a test that starts a session: recording is process-wide and
/// one session lives at a time. A test that panicked holding it does not
/// poison it.
#[doc(hidden)]
pub fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A slice from here until the [`Span`] it returns drops:
/// `span!("name")`, `span!("name", key = value, ...)`.
///
/// ```compile_fail
/// let _s = spinext_trace::span!("five", a = 1, b = 2, c = 3, d = 4, e = 5);
/// ```
#[macro_export]
macro_rules! span {
    ($name:literal $(, $key:ident = $value:expr)* $(,)?) => {{
        const KEYS: &[&str] = &[$(stringify!($key)),*];
        const _: () = assert!(KEYS.len() <= $crate::MAX_ARGS, "at most four arguments");
        if $crate::recording() {
            const CAT: &str = $crate::category(env!("CARGO_PKG_NAME"));
            $crate::Span::on(
                $name,
                CAT,
                &[$((stringify!($key), $crate::Value::from($value))),*],
            )
        } else {
            $crate::Span::off()
        }
    }};
}

/// A slice from here to the end of the enclosing block, as [`span!`].
#[macro_export]
macro_rules! scope {
    ($name:literal $(, $key:ident = $value:expr)* $(,)?) => {
        let _scope = $crate::span!($name $(, $key = $value)*);
    };
}
