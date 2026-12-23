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

// Clippy reports the cell below, which is `const`, when it checks for
// Android (another expansion of the macro).
#![allow(clippy::missing_const_for_thread_local)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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
    use std::sync::OnceLock;
    use std::time::Instant;

    static ZERO: OnceLock<Instant> = OnceLock::new();

    /// Nanoseconds since the recorder's first read in the process, by
    /// `std::time::Instant`; never goes back. The only place a platform
    /// would differ.
    pub fn now() -> u64 {
        let t = Instant::now();
        // Of two threads' first reads, the one that set the zero may be
        // the later: the other's is then 0 too.
        let d = t.saturating_duration_since(*ZERO.get_or_init(|| t));
        d.as_secs() * 1_000_000_000 + u64::from(d.subsec_nanos())
    }
}

/// Whether slices are recorded; read by every site.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// The live session's number, from 1; 0 without one.
static SESSION: AtomicU64 = AtomicU64::new(0);
/// The live session's threads.
static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    sessions: 0,
    capacity: 0,
    threads: Vec::new(),
});

thread_local! {
    /// The calling thread's buffer, with the number of the session it was
    /// registered in.
    static LOCAL: RefCell<Option<(u64, Arc<Mutex<Buffer>>)>> = const { RefCell::new(None) };
}

struct Registry {
    /// The sessions started so far.
    sessions: u64,
    /// The events a thread's buffer holds.
    capacity: usize,
    /// The buffers of the threads registered, in order.
    threads: Vec<Arc<Mutex<Buffer>>>,
}

/// A thread's events. Its lock is taken by its thread for each event and
/// by [`Session::drain`], so it is free but at a drain.
struct Buffer {
    /// The threads registered before it.
    index: usize,
    name: Option<&'static str>,
    /// Never grows past the capacity it is made with.
    events: Vec<Event>,
    dropped: u64,
}

/// What an [`Event`] is, beside its name, times and arguments.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// A slice of the buffer's thread.
    Slice,
    /// A slice of another track, and when it was recorded.
    Track(Track, u64),
    /// A counter's value, at the event's start.
    Counter(u64),
}

type Args = [(&'static str, Value); MAX_ARGS];

const NO_ARGS: Args = [("", Value::U64(0)); MAX_ARGS];

#[derive(Clone, Copy, Debug)]
struct Event {
    name: &'static str,
    cat: &'static str,
    start_ns: u64,
    dur_ns: u64,
    kind: Kind,
    n_args: usize,
    args: Args,
}

impl Event {
    const EMPTY: Event = Event {
        name: "",
        cat: "",
        start_ns: 0,
        dur_ns: 0,
        kind: Kind::Slice,
        n_args: 0,
        args: NO_ARGS,
    };

    fn slice(&self) -> Slice {
        Slice {
            name: self.name,
            cat: self.cat,
            start_ns: self.start_ns,
            dur_ns: self.dur_ns,
            args: self.args[..self.n_args].to_vec(),
        }
    }
}

impl Buffer {
    fn push(&mut self, e: Event) {
        if self.events.len() < self.events.capacity() {
            self.events.push(e);
        } else {
            self.dropped += 1;
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Registers the calling thread, its buffer made and touched, in the
/// session `REGISTRY` holds the lock of.
fn register(r: &mut Registry, session: u64) -> Arc<Mutex<Buffer>> {
    // Written whole, so that no page of it is touched first while
    // recording.
    let mut events = vec![Event::EMPTY; r.capacity];
    events.clear();
    let buffer = Arc::new(Mutex::new(Buffer {
        index: r.threads.len(),
        name: None,
        events,
        dropped: 0,
    }));
    // A mutex may allocate at its first lock.
    drop(lock(&buffer));
    r.threads.push(buffer.clone());
    LOCAL.with_borrow_mut(|l| *l = Some((session, buffer.clone())));
    buffer
}

/// `f` on the calling thread's buffer if it is registered in the live
/// session.
fn with_registered<T>(f: impl FnOnce(&mut Buffer) -> T) -> Option<T> {
    LOCAL
        .try_with(|l| match &*l.borrow() {
            Some((of, b)) if *of == SESSION.load(Relaxed) => Some(f(&mut lock(b))),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Registers the calling thread in the live session, if there is one and
/// it is not yet, with a slice `register` as its first event.
fn register_recording() {
    if with_registered(|_| ()).is_some() || LOCAL.try_with(|_| ()).is_err() {
        return;
    }
    let start_ns = clock::now();
    let mut r = lock(&REGISTRY);
    let session = SESSION.load(Relaxed);
    if session == 0 {
        return;
    }
    let buffer = register(&mut r, session);
    drop(r);
    lock(&buffer).push(Event {
        name: "register",
        start_ns,
        dur_ns: clock::now() - start_ns,
        ..Event::EMPTY
    });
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
        // The clock's zero, before any event.
        clock::now();
        let mut r = lock(&REGISTRY);
        if SESSION.load(Relaxed) != 0 {
            return Err(Busy);
        }
        r.sessions += 1;
        r.capacity = events_per_thread;
        let session = r.sessions;
        SESSION.store(session, Relaxed);
        register(&mut r, session);
        Ok(Session { _private: () })
    }

    /// Turns recording on or off, for the whole process.
    pub fn record(&self, on: bool) {
        RECORDING.store(on, Relaxed);
    }

    /// Names the calling thread's track, registering the thread if it is
    /// not yet; without a session it does nothing.
    pub fn name_thread(name: &'static str) {
        if with_registered(|b| b.name = Some(name)).is_some() {
            return;
        }
        let mut r = lock(&REGISTRY);
        let session = SESSION.load(Relaxed);
        if session != 0 {
            lock(&register(&mut r, session)).name = Some(name);
        }
    }

    /// Takes every thread's events and the dropped count, leaving the
    /// buffers empty, the count 0 and the threads registered.
    pub fn drain(&self) -> Drained {
        let r = lock(&REGISTRY);
        let mut d = Drained::default();
        let mut others: Vec<(u64, Track, Slice)> = Vec::new();
        for buffer in &r.threads {
            let b = &mut *lock(buffer);
            d.dropped += std::mem::take(&mut b.dropped);
            let mut slices = Vec::new();
            // Parents are written after the slices they hold.
            for e in b.events.iter().rev() {
                match e.kind {
                    Kind::Slice => slices.push(e.slice()),
                    Kind::Track(track, at) => others.push((at, track, e.slice())),
                    Kind::Counter(value) => d.counters.push(Counter {
                        name: e.name,
                        at_ns: e.start_ns,
                        value,
                    }),
                }
            }
            b.events.clear();
            if !slices.is_empty() {
                slices.sort_by_key(|s| (s.start_ns, std::cmp::Reverse(s.dur_ns)));
                d.tracks.push(TrackSlices {
                    name: b
                        .name
                        .map_or_else(|| format!("thread-{}", b.index), Into::into),
                    thread: true,
                    slices,
                });
            }
        }
        // Both were gathered last event first: back in the order recorded.
        d.counters.reverse();
        d.counters.sort_by_key(|c| c.at_ns);
        others.reverse();
        others.sort_by_key(|(at, ..)| *at);
        let threads = d.tracks.len();
        for (_, track, slice) in others {
            match d.tracks[threads..].iter_mut().find(|t| t.name == track.0) {
                Some(t) => t.slices.push(slice),
                None => d.tracks.push(TrackSlices {
                    name: track.0.into(),
                    thread: false,
                    slices: vec![slice],
                }),
            }
        }
        d
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        RECORDING.store(false, Relaxed);
        let mut r = lock(&REGISTRY);
        SESSION.store(0, Relaxed);
        // Threads that outlive the session keep their buffer's handle:
        // its memory goes now.
        for buffer in r.threads.drain(..) {
            lock(&buffer).events = Vec::new();
        }
    }
}

/// The first [`MAX_ARGS`] of `args`, and how many.
fn first_args(args: &[(&'static str, Value)]) -> (usize, Args) {
    let mut a = NO_ARGS;
    let n = args.len().min(MAX_ARGS);
    a[..n].copy_from_slice(&args[..n]);
    (n, a)
}

/// Writes `e` to the calling thread's buffer, registering the thread
/// first if it is not.
fn write(e: Event) {
    if with_registered(|b| b.push(e)).is_none() {
        register_recording();
        with_registered(|b| b.push(e));
    }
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
    if recording() {
        let (n_args, args) = first_args(args);
        write(Event {
            name,
            cat: "",
            start_ns,
            dur_ns,
            kind: Kind::Track(track, clock::now()),
            n_args,
            args,
        });
    }
}

/// Records `value` of the counter `name` now, when recording.
#[inline]
pub fn counter(name: &'static str, value: u64) {
    if recording() {
        write_counter(name, value);
    }
}

#[cold]
#[inline(never)]
fn write_counter(name: &'static str, value: u64) {
    write(Event {
        name,
        start_ns: clock::now(),
        kind: Kind::Counter(value),
        ..Event::EMPTY
    });
}

/// The guard [`span!`] returns: a slice from its making to its drop.
#[derive(Debug)]
#[must_use = "the slice ends when the guard drops"]
pub struct Span {
    /// The slice so far and the session it began in; `None` when it is
    /// not recorded.
    live: Option<(u64, Event)>,
}

impl Span {
    /// The macros' guard, recording or not.
    #[doc(hidden)]
    #[inline]
    pub fn off() -> Span {
        Span { live: None }
    }

    /// The macros' guard when recording.
    #[doc(hidden)]
    #[cold]
    #[inline(never)]
    pub fn on(name: &'static str, cat: &'static str, args: &[(&'static str, Value)]) -> Span {
        // First, so that `register` ends before this slice starts.
        register_recording();
        let (n_args, args) = first_args(args);
        let session = SESSION.load(Relaxed);
        Span {
            live: (session != 0).then(|| {
                (
                    session,
                    Event {
                        name,
                        cat,
                        start_ns: clock::now(),
                        dur_ns: 0,
                        kind: Kind::Slice,
                        n_args,
                        args,
                    },
                )
            }),
        }
    }

    /// Adds the argument `name`; ignored past [`MAX_ARGS`] and when the
    /// slice is not recorded.
    #[inline]
    pub fn arg(&mut self, name: &'static str, value: impl Into<Value>) {
        if let Some((_, e)) = &mut self.live
            && e.n_args < MAX_ARGS
        {
            e.args[e.n_args] = (name, value.into());
            e.n_args += 1;
        }
    }

    #[cold]
    #[inline(never)]
    fn end(session: u64, e: &mut Event) {
        e.dur_ns = clock::now() - e.start_ns;
        // A guard that outlives its session is no slice of the next.
        if session == SESSION.load(Relaxed) {
            write(*e);
        }
    }
}

impl Drop for Span {
    #[inline]
    fn drop(&mut self) {
        if let Some((session, e)) = &mut self.live {
            Span::end(*session, e);
        }
    }
}

/// Whether slices are being recorded: one relaxed load.
#[doc(hidden)]
#[inline(always)]
pub fn recording() -> bool {
    RECORDING.load(Relaxed)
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
    static LOCK: Mutex<()> = Mutex::new(());
    lock(&LOCK)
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
