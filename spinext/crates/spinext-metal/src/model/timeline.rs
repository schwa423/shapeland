// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The timeline (design/014, step tl1): the bookkeeping that orders the
//! CPU's access to memory the GPU uses, as plain Rust with no Metal
//! type, built on every host.
//!
//! Two parts:
//!
//! - [`Timeline`]: one counter per renderer. Every committed command
//!   buffer gets a [`TimelineValue`] at commit; "completed" advances by
//!   polling a [`Completion`] source, oldest first, over a prefix of
//!   values all seen finished; [`Timeline::wait_until`] is the one
//!   blocking call ("The counter").
//! - [`Model`]: the renderer's state kept against the timeline, over a
//!   [`ScriptedQueue`] whose completions a test delivers: the header
//!   slots (queued, held, pending, free), the pool's live size and
//!   holes, pending releases and their folds, the staging-set choice,
//!   the frame slots, the compaction's table and the target ("Per-buffer
//!   state", "Release, fold and reuse", "The second staging set").
//!
//! The model is design/014's end state: it includes the states of steps
//! tl4 (non-blocking release, pending folds, Q1 (a), Q2 (a)) and tl5
//! (the second staging set), which the renderer reaches only in those
//! steps; their checks are made against this model. Nothing in the
//! renderer calls it yet (tl2 moves the renderer onto [`Timeline`]).
//!
//! The invariants I1 to I8 of design/014 ("Per-buffer state") are
//! functions on [`Model`] ([`Model::check_i1`] to [`Model::check_i8`],
//! all of them [`Model::check`]), for a test to call after every
//! operation. The ones about an access (a write, a read, a wait) are
//! checked against the [`Event`]s the last operation recorded; the ones
//! about state against the state.
//!
//! Where design/014 leaves a state undefined, the model does not choose:
//! see [`Model::release`] (a release whose flush would wait) and
//! [`Model`]'s note on pending releases across a compaction.

use std::collections::VecDeque;

use spinext_core::{Error, RasterId};

/// The number of staging sets (design/014, "The second staging set").
pub const STAGING_SETS: usize = 2;

/// The number of frame slots (`SLOTS` in `renderer.rs`).
pub const FRAME_SLOTS: usize = 2;

/// The counter's number for one committed command buffer: 1, 2, 3 in
/// commit order; 0 means "before any commit" (design/014, "Terms").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TimelineValue(u64);

impl TimelineValue {
    /// The value before any commit.
    pub const ZERO: Self = Self(0);

    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }

    /// The value after this one: what the next commit gets when this is
    /// issued.
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// A committed command buffer's status, as a poll sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not finished (committed, scheduled or running).
    Running,
    /// Finished and completed.
    Completed,
    /// Finished in error, with the error's text.
    Failed(String),
}

/// Where completion comes from: Metal's `status()` and
/// `waitUntilCompleted` for the renderer, a [`ScriptedQueue`] for the
/// model's tests.
pub trait Completion {
    /// A committed command buffer.
    type Buffer;

    /// The buffer's status now. Never blocks.
    fn status(&mut self, buffer: &Self::Buffer) -> Status;

    /// Blocks until the buffer has finished; its error's text if it did
    /// not complete.
    fn wait(&mut self, buffer: &Self::Buffer) -> Result<(), String>;
}

/// The panic text of a poll that sees a failed command buffer
/// (`keep_flush`'s, `metal.rs`).
const POLL_FAILED: &str =
    "internal error: a flush's or a joined render's command buffer did not complete";

/// The panic text of a wait that sees a failed command buffer
/// (`wait_each`'s, `renderer.rs`).
const WAIT_FAILED: &str = "internal error: a render's command buffer did not complete";

/// One counter: the values issued, the completed prefix, the command
/// buffers in flight, and the waits made.
///
/// Invariant (I1): `completed` ≤ `issued`; `completed` never decreases;
/// every value up to `completed` has been seen finished (by a poll or a
/// wait); `in_flight` holds exactly the values above `completed`, in
/// commit order.
pub struct Timeline<C: Completion> {
    source: C,
    issued: TimelineValue,
    completed: TimelineValue,
    in_flight: VecDeque<(TimelineValue, C::Buffer)>,
    /// Calls of [`Self::wait_until`]: each is one wait in the thread's
    /// `Tally`.
    waits: u64,
    /// Calls of [`Self::wait_until`] that blocked.
    blocked: u64,
}

impl<C: Completion + Clone> Clone for Timeline<C>
where
    C::Buffer: Clone,
{
    fn clone(&self) -> Self {
        Self {
            source: self.source.clone(),
            issued: self.issued,
            completed: self.completed,
            in_flight: self.in_flight.clone(),
            waits: self.waits,
            blocked: self.blocked,
        }
    }
}

impl<C: Completion + core::fmt::Debug> core::fmt::Debug for Timeline<C>
where
    C::Buffer: core::fmt::Debug,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Timeline")
            .field("source", &self.source)
            .field("issued", &self.issued)
            .field("completed", &self.completed)
            .field("in_flight", &self.in_flight)
            .field("waits", &self.waits)
            .field("blocked", &self.blocked)
            .finish()
    }
}

impl<C: Completion> Timeline<C> {
    /// A timeline with nothing issued, over `source`.
    pub fn new(source: C) -> Self {
        Self {
            source,
            issued: TimelineValue::ZERO,
            completed: TimelineValue::ZERO,
            in_flight: VecDeque::new(),
            waits: 0,
            blocked: 0,
        }
    }

    /// The completion source.
    pub fn source(&self) -> &C {
        &self.source
    }

    /// The completion source, for a test to deliver completions.
    pub fn source_mut(&mut self) -> &mut C {
        &mut self.source
    }

    /// Gives `buffer`, just committed, the next value.
    pub fn commit(&mut self, buffer: C::Buffer) -> TimelineValue {
        self.issued = self.issued.next();
        self.in_flight.push_back((self.issued, buffer));
        self.issued
    }

    /// The value of the last commit.
    pub fn issued(&self) -> TimelineValue {
        self.issued
    }

    /// Completed as last seen, without polling.
    pub fn completed(&self) -> TimelineValue {
        self.completed
    }

    /// The values in flight, oldest first.
    pub fn in_flight(&self) -> impl Iterator<Item = TimelineValue> + '_ {
        self.in_flight.iter().map(|&(v, _)| v)
    }

    /// Polls the in-flight command buffers from the oldest, stopping at
    /// the first not finished, and returns completed. Never blocks.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error (design/014 Q4 (a)).
    pub fn poll(&mut self) -> TimelineValue {
        while let Some((value, buffer)) = self.in_flight.front() {
            match self.source.status(buffer) {
                Status::Running => break,
                Status::Completed => {
                    self.completed = *value;
                    self.in_flight.pop_front();
                }
                Status::Failed(e) => panic!("{POLL_FAILED}: {e}"),
            }
        }
        self.completed
    }

    /// Returns once `value` is complete, counting one `Tally` wait;
    /// returns whether it blocked (`value` above completed after a poll,
    /// as `!is_finished` decides today). Blocks on each in-flight command
    /// buffer up to `value`, oldest first, then polls.
    ///
    /// # Panics
    ///
    /// If `value` is above issued (it would never complete), or at a
    /// command buffer that finished in error.
    pub fn wait_until(&mut self, value: TimelineValue) -> bool {
        assert!(
            value <= self.issued,
            "internal error: waiting for value {} above issued {}",
            value.0,
            self.issued.0
        );
        self.waits += 1;
        if value <= self.poll() {
            return false;
        }
        self.blocked += 1;
        while let Some((v, buffer)) = self.in_flight.front() {
            if *v > value {
                break;
            }
            if let Err(e) = self.source.wait(buffer) {
                panic!("{WAIT_FAILED}: {e}");
            }
            // A wait that returned without error saw it finished.
            self.completed = *v;
            self.in_flight.pop_front();
        }
        self.poll();
        true
    }

    /// The `Tally` waits counted: one per [`Self::wait_until`].
    pub fn waits(&self) -> u64 {
        self.waits
    }

    /// The [`Self::wait_until`] calls that blocked.
    pub fn blocking_waits(&self) -> u64 {
        self.blocked
    }
}

/// A [`ScriptedQueue`]'s command buffer: its place in commit order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticket(u64);

impl Ticket {
    /// Its place in commit order, from 1: the value the model's timeline
    /// gives it.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Why a [`ScriptedQueue`] refused a completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// No command buffer with that place was committed.
    NotCommitted,
    /// It has finished already.
    Finished,
}

/// A completion source a test drives: one serial queue whose command
/// buffers' statuses become visible in any order the test chooses.
///
/// One queue completes in commit order, but in which order the statuses
/// become visible is not known (design/014, "Order"), so the queue lets
/// any committed, unfinished command buffer finish at any time, each
/// once, and a status never goes back. It refuses only what no queue
/// can do: finishing a command buffer not committed, or finishing one
/// twice. A wait makes the waited command buffer's status visible and
/// no other.
#[derive(Clone, Debug, Default)]
pub struct ScriptedQueue {
    /// Each committed command buffer's status, by place - 1.
    statuses: Vec<Status>,
    /// The places waited for, in order.
    waited: Vec<u64>,
}

impl ScriptedQueue {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// A new command buffer, committed after every earlier one.
    pub fn ticket(&mut self) -> Ticket {
        self.statuses.push(Status::Running);
        Ticket(self.statuses.len() as u64)
    }

    fn finish_as(&mut self, place: u64, status: Status) -> Result<(), QueueError> {
        let at = usize::try_from(place)
            .ok()
            .and_then(|p| p.checked_sub(1))
            .filter(|&i| i < self.statuses.len())
            .ok_or(QueueError::NotCommitted)?;
        if self.statuses[at] != Status::Running {
            return Err(QueueError::Finished);
        }
        self.statuses[at] = status;
        Ok(())
    }

    /// Makes the command buffer at `place` completed.
    pub fn finish(&mut self, place: u64) -> Result<(), QueueError> {
        self.finish_as(place, Status::Completed)
    }

    /// Makes the command buffer at `place` finished in error.
    pub fn fail(&mut self, place: u64, error: &str) -> Result<(), QueueError> {
        self.finish_as(place, Status::Failed(error.to_owned()))
    }

    /// Whether the command buffer at `place` has finished (completed or
    /// failed); false for a place not committed.
    pub fn is_finished(&self, place: u64) -> bool {
        place >= 1
            && self
                .statuses
                .get((place - 1) as usize)
                .is_some_and(|s| *s != Status::Running)
    }

    /// The places committed and not finished, oldest first.
    pub fn unfinished(&self) -> Vec<u64> {
        (1..=self.statuses.len() as u64)
            .filter(|&p| !self.is_finished(p))
            .collect()
    }

    /// The places waited for, in order.
    pub fn waited(&self) -> &[u64] {
        &self.waited
    }
}

impl Completion for ScriptedQueue {
    type Buffer = Ticket;

    fn status(&mut self, buffer: &Ticket) -> Status {
        self.statuses[(buffer.0 - 1) as usize].clone()
    }

    fn wait(&mut self, buffer: &Ticket) -> Result<(), String> {
        self.waited.push(buffer.0);
        let status = &mut self.statuses[(buffer.0 - 1) as usize];
        if *status == Status::Running {
            *status = Status::Completed;
        }
        match status {
            Status::Failed(e) => Err(e.clone()),
            _ => Ok(()),
        }
    }
}

/// A header slot's state (I5: exactly one of these).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    /// Its fill is queued; `size` is what the flush will write (entries
    /// plus row words), not known to the CPU.
    Queued {
        /// Entries plus row words of the raster.
        size: u64,
    },
    /// Its raster is in the pool, written by the flush of `ready_at`.
    Held {
        /// Entries plus row words of the raster.
        size: u64,
        /// The value of the flush that wrote it.
        ready_at: TimelineValue,
        /// Whether the CPU has read its header and entry count.
        learned: bool,
    },
    /// Released before its size was known; waits for a fold.
    Pending {
        /// Entries plus row words of the raster.
        size: u64,
        /// The value of the flush that wrote it.
        ready_at: TimelineValue,
        /// Whether the CPU has read its header and entry count.
        learned: bool,
    },
    /// On the free list.
    Free,
}

/// A pending release (`GpuPool::pending` in design/014).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingRelease {
    /// The header slot.
    pub slot: u32,
    /// The value of the flush that wrote the raster.
    pub ready_at: TimelineValue,
    /// Issued at the release: no render after it can name the raster, so
    /// the raster's busy-until is at most this. Nothing waits on it.
    pub bound: TimelineValue,
}

/// A buffer the CPU writes, guarded by a busy-until.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guarded {
    /// A frame slot's tables.
    Frame(usize),
    /// A staging set.
    Staging(usize),
    /// The compaction's table.
    Table,
}

/// Memory of the pool the CPU reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolRead {
    /// A slot's header and entry count (learning it).
    Header(u32),
    /// A slot's entries (`raster_value`).
    Entries(u32),
    /// The `PoolState`.
    State,
}

/// What an operation did, recorded for the invariants' checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A poll returned `completed`.
    Poll {
        /// Completed after the poll.
        completed: TimelineValue,
    },
    /// A [`Timeline::wait_until`] call.
    Wait {
        /// The value waited for.
        value: TimelineValue,
        /// Whether it blocked.
        blocked: bool,
        /// Completed on return.
        completed: TimelineValue,
        /// `Tally` waits it counted.
        tally: u64,
    },
    /// A CPU write of a guarded buffer.
    Write {
        /// The buffer.
        what: Guarded,
        /// Its busy-until when written.
        busy_until: Option<TimelineValue>,
        /// Completed when written.
        completed: TimelineValue,
    },
    /// A CPU read of the pool.
    Read {
        /// What was read.
        what: PoolRead,
        /// The holder's ready-at (`last_writer` for the state).
        ready_at: TimelineValue,
        /// The layout value.
        layout_at: TimelineValue,
        /// Completed when read.
        completed: TimelineValue,
    },
    /// A flush's choice of staging set.
    SetChoice {
        /// Each set's busy-until at the choice.
        busy: [Option<TimelineValue>; STAGING_SETS],
        /// Completed at the choice (after a poll).
        completed: TimelineValue,
        /// The set chosen.
        chosen: usize,
        /// Blocking waits made between the choice and the write.
        blocking_waits: u64,
    },
    /// A compaction encoded.
    Compaction {
        /// Held rasters not learned when it was encoded.
        unlearned_held: usize,
    },
    /// A release.
    Release {
        /// `Tally` waits it counted.
        tally: u64,
        /// Its waits that blocked.
        blocking_waits: u64,
    },
    /// A fold.
    Fold {
        /// The header slot.
        slot: u32,
        /// The size added to the holes.
        size: u64,
    },
}

/// An invariant that does not hold: its number in design/014 and what
/// was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// 1 to 8 (I1 to I8).
    pub invariant: u8,
    /// What was seen.
    pub what: String,
}

fn violation(invariant: u8, what: String) -> Result<(), Violation> {
    Err(Violation { invariant, what })
}

/// What a flush encoded, applied once its command buffer has a value.
#[derive(Clone, Copy, Debug, Default)]
struct Encoded {
    /// The staging set written, when fills were queued.
    set: Option<usize>,
    /// Whether it compacts.
    compacts: bool,
    /// Whether it grows the pool's buffers.
    grows: bool,
}

/// The context of a flush, for the waits design/014 does not define.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Caller {
    /// A render's joined flush, or `flush()`, or `raster_value`'s.
    Other,
    /// `release`'s flush of a queued fill (Q1 (a)).
    Release,
}

/// The panic text of a release whose flush would wait.
const RELEASE_UNDEFINED: &str = "design/014 leaves undefined: a release of a queued fill whose \
     flush (Q1 (a)) would wait, against I4 \"release makes no blocking wait and no Tally wait\"";

/// The renderer's bookkeeping against a [`Timeline`] over a
/// [`ScriptedQueue`], in design/014's end state.
///
/// Operations: [`Self::queue`], [`Self::render`], [`Self::flush`],
/// [`Self::release`], [`Self::raster_value`], [`Self::wait_until`],
/// [`Self::poll`], and a test's completions ([`Self::finish`],
/// [`Self::fail`]). Every one is total: a misuse is an `Err` (an unknown
/// raster) or a documented panic.
///
/// Sizes: a fill is queued with the size (entries plus row words) its
/// flush will write, which stands for what the GPU writes; the CPU knows
/// it only once the slot is learned.
///
/// A note on pending releases across a compaction: a pending raster is
/// not held, so a compaction (which moves held rasters only) drops its
/// bytes; the design's rule folds it later all the same ("folded when
/// completed ≥ max(ready-at, layout value)"), adding its size to the
/// holes, which I6 states ("holes plus live equals the learned sizes of
/// every pending-folded and held raster"). The model follows the design;
/// in the renderer such a fold, if the slot is still unlearned, reads a
/// header the compaction did not carry.
#[derive(Clone, Debug)]
pub struct Model {
    timeline: Timeline<ScriptedQueue>,
    /// Each raster id's header slot; `None` once released.
    rasters: Vec<Option<u32>>,
    slots: Vec<SlotState>,
    /// Releases and folds of each slot.
    released: Vec<u32>,
    folded: Vec<u32>,
    /// Free slots, the last folded first.
    free: Vec<u32>,
    /// Queued slots, in queue order.
    queue: Vec<u32>,
    pending: Vec<PendingRelease>,
    /// Entries plus row words of the held rasters learned.
    live: u64,
    /// The sizes folded since the last compaction; `holes` is their sum.
    holes_log: Vec<u64>,
    holes: u64,
    compact_pending: bool,
    /// The layout value: the last command buffer that grew or compacted
    /// the pool.
    layout_at: TimelineValue,
    /// The last command buffer that wrote the pool.
    last_writer: TimelineValue,
    /// Whether the `PoolState` has been read since `last_writer`.
    exact: bool,
    staging: [Option<TimelineValue>; STAGING_SETS],
    /// Whether each staging set was ever written (set 1 is grown only
    /// when used).
    grown: [bool; STAGING_SETS],
    table: Option<TimelineValue>,
    frames: [Option<TimelineValue>; FRAME_SLOTS],
    target: TimelineValue,
    compactions: u32,
    grows: u32,
    events: Vec<Event>,
    /// Completed when the last operation began.
    start: TimelineValue,
    /// Whether a release whose flush waits makes the waits instead of
    /// panicking ([`Self::release_would_wait`]'s probe).
    probing: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self::new()
    }
}

impl Model {
    /// A renderer with nothing queued, held or issued.
    pub fn new() -> Self {
        Self {
            timeline: Timeline::new(ScriptedQueue::new()),
            rasters: Vec::new(),
            slots: Vec::new(),
            released: Vec::new(),
            folded: Vec::new(),
            free: Vec::new(),
            queue: Vec::new(),
            pending: Vec::new(),
            live: 0,
            holes_log: Vec::new(),
            holes: 0,
            compact_pending: false,
            layout_at: TimelineValue::ZERO,
            last_writer: TimelineValue::ZERO,
            exact: true,
            staging: [None; STAGING_SETS],
            grown: [false; STAGING_SETS],
            table: None,
            frames: [None; FRAME_SLOTS],
            target: TimelineValue::ZERO,
            compactions: 0,
            grows: 0,
            events: Vec::new(),
            start: TimelineValue::ZERO,
            probing: false,
        }
    }

    // ---- Queries ----

    /// The timeline.
    pub fn timeline(&self) -> &Timeline<ScriptedQueue> {
        &self.timeline
    }

    /// The value of the last commit.
    pub fn issued(&self) -> TimelineValue {
        self.timeline.issued()
    }

    /// Completed as last seen, without polling.
    pub fn completed(&self) -> TimelineValue {
        self.timeline.completed()
    }

    /// The value after which `raster` can be read: `None` while its fill
    /// is queued (design/014, "The public surface").
    pub fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        match self.slots[self.slot_of(raster)? as usize] {
            SlotState::Queued { .. } => Ok(None),
            SlotState::Held { ready_at, .. } => Ok(Some(ready_at)),
            s => unreachable!("internal error: a known raster's slot is {s:?}"),
        }
    }

    /// The state of each header slot, by index.
    pub fn slots(&self) -> &[SlotState] {
        &self.slots
    }

    /// The header slot of `raster`.
    pub fn slot_of(&self, raster: RasterId) -> Result<u32, Error> {
        self.rasters
            .get(raster.0 as usize)
            .copied()
            .flatten()
            .ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })
    }

    /// The free list, the next to be taken last.
    pub fn free_list(&self) -> &[u32] {
        &self.free
    }

    /// The fills queued.
    pub fn queued_fills(&self) -> usize {
        self.queue.len()
    }

    /// The pending releases, oldest first.
    pub fn pending(&self) -> &[PendingRelease] {
        &self.pending
    }

    /// Entries plus row words of the held rasters learned.
    pub fn live(&self) -> u64 {
        self.live
    }

    /// Entries plus row words folded since the last compaction.
    pub fn holes(&self) -> u64 {
        self.holes
    }

    /// Whether the next flush is to compact.
    pub fn compact_pending(&self) -> bool {
        self.compact_pending
    }

    /// Compactions encoded.
    pub fn compactions(&self) -> u32 {
        self.compactions
    }

    /// Growths encoded.
    pub fn grows(&self) -> u32 {
        self.grows
    }

    /// The layout value.
    pub fn layout_at(&self) -> TimelineValue {
        self.layout_at
    }

    /// Each staging set's busy-until.
    pub fn staging(&self) -> [Option<TimelineValue>; STAGING_SETS] {
        self.staging
    }

    /// Whether each staging set was ever written.
    pub fn staging_grown(&self) -> [bool; STAGING_SETS] {
        self.grown
    }

    /// Each frame slot's busy-until.
    pub fn frames(&self) -> [Option<TimelineValue>; FRAME_SLOTS] {
        self.frames
    }

    /// The target's ready-at: the last render into it.
    pub fn target_ready_at(&self) -> TimelineValue {
        self.target
    }

    /// The events of the last operation.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    // ---- Completions ----

    /// Makes the command buffer of `value` completed, as the GPU's queue
    /// may at any time (see [`ScriptedQueue`]).
    pub fn finish(&mut self, value: TimelineValue) -> Result<(), QueueError> {
        self.begin();
        self.timeline.source_mut().finish(value.0)
    }

    /// Makes the command buffer of `value` finished in error; the next
    /// poll or wait that reaches it panics (Q4 (a)).
    pub fn fail(&mut self, value: TimelineValue, error: &str) -> Result<(), QueueError> {
        self.begin();
        self.timeline.source_mut().fail(value.0, error)
    }

    /// The values committed and not finished.
    pub fn unfinished(&self) -> Vec<TimelineValue> {
        self.timeline
            .source()
            .unfinished()
            .into_iter()
            .map(TimelineValue)
            .collect()
    }

    // ---- Operations ----

    /// Polls; never blocks.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn poll(&mut self) -> TimelineValue {
        self.begin();
        self.poll_logged()
    }

    /// The one blocking call; returns whether it blocked.
    ///
    /// # Panics
    ///
    /// Above issued, or at a command buffer that finished in error.
    pub fn wait_until(&mut self, value: TimelineValue) -> bool {
        self.begin();
        self.wait_logged(value)
    }

    /// Queues a fill whose raster will be `size` entries plus row words;
    /// its slot is the last folded, else a new one.
    pub fn queue(&mut self, size: u64) -> RasterId {
        self.begin();
        let state = SlotState::Queued { size };
        let slot = match self.free.pop() {
            Some(slot) => {
                self.slots[slot as usize] = state;
                slot
            }
            None => {
                self.slots.push(state);
                self.released.push(0);
                self.folded.push(0);
                (self.slots.len() - 1) as u32
            }
        };
        self.queue.push(slot);
        self.rasters.push(Some(slot));
        RasterId((self.rasters.len() - 1) as u32)
    }

    /// A render: a frame slot taken (the first free, else the oldest
    /// after waiting for it), the queue flushed into the render's command
    /// buffer (growing the pool if `grow` and fills are queued), and,
    /// unless `in_place`, every frame slot reclaimed after it. Returns
    /// the render's value.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn render(&mut self, in_place: bool, grow: bool) -> TimelineValue {
        self.begin();
        let completed = self.poll_logged();
        let i = (0..FRAME_SLOTS)
            .find(|&i| self.frames[i].is_none_or(|b| b <= completed))
            .unwrap_or_else(|| {
                (0..FRAME_SLOTS)
                    .min_by_key(|&i| self.frames[i])
                    .expect("at least one frame slot")
            });
        self.reclaim(i);
        let encoded = self.encode_flush(grow, Caller::Other);
        let value = self.commit(encoded);
        self.frames[i] = Some(value);
        self.target = value;
        if !in_place {
            let mut order: Vec<usize> = (0..FRAME_SLOTS).collect();
            order.sort_by_key(|&i| self.frames[i]);
            for i in order {
                if let Some(b) = self.frames[i].take() {
                    self.wait_logged(b);
                }
            }
        }
        value
    }

    /// `flush()`: the queue (or a pending compaction alone) flushed in a
    /// command buffer of its own, then a wait for every flush and the
    /// pool learned, then pending releases folded. Returns the flush's
    /// value, if one was committed.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn flush(&mut self, grow: bool) -> Option<TimelineValue> {
        self.begin();
        let value = self.flush_apart(grow, Caller::Other);
        let last = value.unwrap_or(self.last_writer);
        if last > self.timeline.completed() {
            self.wait_logged(last);
        }
        self.learn_complete();
        self.fold_pending();
        value
    }

    /// Releases `raster` without waiting (design/014, "Release, fold
    /// and reuse"): its id is unknown from now on; a queued fill is first
    /// flushed in a command buffer of its own, not waited for (Q1 (a));
    /// every slot whose writer and layout are complete is learned; the
    /// pending releases that can be folded are; then the raster is folded
    /// if learned, else recorded pending.
    ///
    /// # Panics
    ///
    /// If `raster` is queued and its flush would wait (both staging sets
    /// busy, or a compaction due with a held raster unlearned or the
    /// compaction's table busy): design/014 gives that flush the waits of
    /// any flush (Q2 (a), Q3 (a)) and states I4 ("release makes no
    /// blocking wait and no Tally wait"), so the model does not define
    /// it. [`Self::release_would_wait`] tells beforehand. Also at a
    /// command buffer that finished in error.
    pub fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.begin();
        let slot = self.slot_of(raster)?;
        let (tally, blocked) = (self.timeline.waits(), self.timeline.blocking_waits());
        if matches!(self.slots[slot as usize], SlotState::Queued { .. }) {
            self.flush_apart(false, Caller::Release);
        }
        self.rasters[raster.0 as usize] = None;
        self.released[slot as usize] += 1;
        self.learn_complete();
        self.fold_pending();
        match self.slots[slot as usize] {
            SlotState::Held {
                size,
                learned: true,
                ..
            } => {
                self.live -= size;
                self.fold(slot, size);
            }
            SlotState::Held {
                size,
                ready_at,
                learned: false,
            } => {
                self.slots[slot as usize] = SlotState::Pending {
                    size,
                    ready_at,
                    learned: false,
                };
                self.pending.push(PendingRelease {
                    slot,
                    ready_at,
                    bound: self.timeline.issued(),
                });
            }
            s => unreachable!("internal error: a released raster's slot is {s:?}"),
        }
        self.events.push(Event::Release {
            tally: self.timeline.waits() - tally,
            blocking_waits: self.timeline.blocking_waits() - blocked,
        });
        Ok(())
    }

    /// Whether [`Self::release`] of `raster` would wait (and so panic):
    /// the release run on a copy that makes the waits.
    pub fn release_would_wait(&self, raster: RasterId) -> bool {
        let mut copy = self.clone();
        copy.probing = true;
        let tally = copy.timeline.waits();
        let _ = copy.release(raster);
        copy.timeline.waits() != tally
    }

    /// `raster_value`: a queued fill flushed first (in a command buffer
    /// of its own), then a wait until the raster's ready-at and the
    /// layout value, the pool learned as far as complete, the raster's
    /// entries read, and pending releases folded. Returns the raster's
    /// size, standing for its value.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn raster_value(&mut self, raster: RasterId) -> Result<u64, Error> {
        self.begin();
        let slot = self.slot_of(raster)?;
        if matches!(self.slots[slot as usize], SlotState::Queued { .. }) {
            self.flush_apart(false, Caller::Other);
        }
        let SlotState::Held { ready_at, .. } = self.slots[slot as usize] else {
            unreachable!("internal error: a flushed raster is not held");
        };
        self.wait_logged(ready_at.max(self.layout_at));
        self.learn_complete();
        let SlotState::Held { size, .. } = self.slots[slot as usize] else {
            unreachable!("internal error: a known raster is not held");
        };
        self.events.push(Event::Read {
            what: PoolRead::Entries(slot),
            ready_at,
            layout_at: self.layout_at,
            completed: self.timeline.completed(),
        });
        self.fold_pending();
        Ok(size)
    }

    // ---- The parts ----

    fn begin(&mut self) {
        self.events.clear();
        self.start = self.timeline.completed();
    }

    fn poll_logged(&mut self) -> TimelineValue {
        let completed = self.timeline.poll();
        self.events.push(Event::Poll { completed });
        completed
    }

    fn wait_logged(&mut self, value: TimelineValue) -> bool {
        let tally = self.timeline.waits();
        let blocked = self.timeline.wait_until(value);
        self.events.push(Event::Wait {
            value,
            blocked,
            completed: self.timeline.completed(),
            tally: self.timeline.waits() - tally,
        });
        blocked
    }

    /// A wait inside a flush; for release's flush, undefined (see
    /// [`Self::release`]).
    fn flush_wait(&mut self, value: TimelineValue, caller: Caller) {
        assert!(
            caller != Caller::Release || self.probing,
            "{RELEASE_UNDEFINED}"
        );
        self.wait_logged(value);
    }

    /// Frees frame slot `i` for the CPU: a wait until its busy-until, if
    /// it holds one (one `Tally` wait, as `reclaim` makes), then the
    /// write.
    fn reclaim(&mut self, i: usize) {
        let busy_until = self.frames[i];
        if let Some(b) = busy_until {
            self.wait_logged(b);
        }
        self.frames[i] = None;
        self.events.push(Event::Write {
            what: Guarded::Frame(i),
            busy_until,
            completed: self.timeline.completed(),
        });
    }

    /// Commits the next command buffer and applies what was encoded into
    /// it.
    fn commit(&mut self, encoded: Encoded) -> TimelineValue {
        let ticket = self.timeline.source_mut().ticket();
        let value = self.timeline.commit(ticket);
        debug_assert_eq!(ticket.get(), value.get());
        if encoded.compacts {
            self.layout_at = value;
            self.table = Some(value);
            self.last_writer = value;
            self.exact = true;
        }
        if let Some(set) = encoded.set {
            self.staging[set] = Some(value);
            for slot in core::mem::take(&mut self.queue) {
                let SlotState::Queued { size } = self.slots[slot as usize] else {
                    unreachable!("internal error: a queued slot is not queued");
                };
                self.slots[slot as usize] = SlotState::Held {
                    size,
                    ready_at: value,
                    learned: false,
                };
            }
            self.last_writer = value;
            self.exact = false;
            if encoded.grows {
                self.layout_at = value;
                self.grows += 1;
            }
        }
        value
    }

    /// A flush in a command buffer of its own, committed and not waited
    /// for; its value, if anything was flushed.
    fn flush_apart(&mut self, grow: bool, caller: Caller) -> Option<TimelineValue> {
        if self.queue.is_empty() && !self.compact_pending {
            return None;
        }
        let encoded = self.encode_flush(grow, caller);
        Some(self.commit(encoded))
    }

    /// Encodes a flush: the compaction if one is due (Q2 (a)), then the
    /// queued fills into a staging set (Q3 (a)).
    fn encode_flush(&mut self, grow: bool, caller: Caller) -> Encoded {
        let mut encoded = Encoded::default();
        if self.compact_pending {
            encoded.compacts = self.encode_compaction(caller);
        }
        if !self.queue.is_empty() {
            encoded.set = Some(self.choose_set(caller));
            encoded.grows = grow;
        }
        encoded
    }

    /// Q2 (a): learns what is complete; if a held raster is still
    /// unlearned, waits for its writer and learns again; then compacts if
    /// the holes still exceed the live size, now exact, waiting for the
    /// table if busy. Returns whether it compacts.
    fn encode_compaction(&mut self, caller: Caller) -> bool {
        self.learn_complete();
        let need = self
            .slots
            .iter()
            .filter_map(|s| match *s {
                SlotState::Held {
                    ready_at,
                    learned: false,
                    ..
                } => Some(ready_at.max(self.layout_at)),
                _ => None,
            })
            .max();
        if let Some(need) = need {
            self.flush_wait(need, caller);
            self.learn_complete();
        }
        if self.holes <= self.live {
            self.compact_pending = false;
            return false;
        }
        if let Some(b) = self.table
            && b > self.timeline.completed()
        {
            self.flush_wait(b, caller);
        }
        self.events.push(Event::Write {
            what: Guarded::Table,
            busy_until: self.table,
            completed: self.timeline.completed(),
        });
        let unlearned_held = self
            .slots
            .iter()
            .filter(|s| matches!(s, SlotState::Held { learned: false, .. }))
            .count();
        self.events.push(Event::Compaction { unlearned_held });
        self.holes = 0;
        self.holes_log.clear();
        self.compact_pending = false;
        self.compactions += 1;
        true
    }

    /// Q3 (a): the first free staging set by index; if both are busy, a
    /// wait for the older. Records the choice and the write.
    fn choose_set(&mut self, caller: Caller) -> usize {
        let completed = self.poll_logged();
        let busy = self.staging;
        let blocked = self.timeline.blocking_waits();
        let chosen = match (0..STAGING_SETS).find(|&i| busy[i].is_none_or(|b| b <= completed)) {
            Some(i) => i,
            None => {
                let older = (0..STAGING_SETS)
                    .min_by_key(|&i| busy[i])
                    .expect("at least one staging set");
                self.flush_wait(busy[older].expect("a busy set"), caller);
                older
            }
        };
        self.events.push(Event::SetChoice {
            busy,
            completed,
            chosen,
            blocking_waits: self.timeline.blocking_waits() - blocked,
        });
        self.events.push(Event::Write {
            what: Guarded::Staging(chosen),
            busy_until: busy[chosen],
            completed: self.timeline.completed(),
        });
        self.grown[chosen] = true;
        chosen
    }

    /// Polls, then learns every unlearned slot (held or pending) whose
    /// ready-at and the layout value are complete, and the `PoolState`
    /// if its last writer is. Never waits.
    fn learn_complete(&mut self) {
        let completed = self.poll_logged();
        let layout_at = self.layout_at;
        for slot in 0..self.slots.len() {
            let (size, ready_at, held) = match &mut self.slots[slot] {
                SlotState::Held {
                    size,
                    ready_at,
                    learned,
                } if !*learned && (*ready_at).max(layout_at) <= completed => {
                    *learned = true;
                    (*size, *ready_at, true)
                }
                SlotState::Pending {
                    size,
                    ready_at,
                    learned,
                } if !*learned && (*ready_at).max(layout_at) <= completed => {
                    *learned = true;
                    (*size, *ready_at, false)
                }
                _ => continue,
            };
            self.events.push(Event::Read {
                what: PoolRead::Header(slot as u32),
                ready_at,
                layout_at,
                completed,
            });
            if held {
                self.live += size;
            }
        }
        if !self.exact && self.last_writer <= completed {
            self.events.push(Event::Read {
                what: PoolRead::State,
                ready_at: self.last_writer,
                layout_at,
                completed,
            });
            self.exact = true;
        }
    }

    /// Folds every pending release that is learned and whose ready-at
    /// and the layout value are complete, oldest first.
    fn fold_pending(&mut self) {
        let completed = self.timeline.completed();
        let mut kept = Vec::new();
        for p in core::mem::take(&mut self.pending) {
            match self.slots[p.slot as usize] {
                SlotState::Pending {
                    size,
                    learned: true,
                    ..
                } if p.ready_at.max(self.layout_at) <= completed => self.fold(p.slot, size),
                _ => kept.push(p),
            }
        }
        self.pending = kept;
    }

    /// Adds `size` to the holes and puts `slot` on the free list; a
    /// compaction is due when the holes exceed the live size.
    fn fold(&mut self, slot: u32, size: u64) {
        self.slots[slot as usize] = SlotState::Free;
        self.folded[slot as usize] += 1;
        self.free.push(slot);
        self.holes += size;
        self.holes_log.push(size);
        if self.holes > self.live {
            self.compact_pending = true;
        }
        self.events.push(Event::Fold { slot, size });
    }

    // ---- Invariants ----

    /// Every invariant, I1 to I8, in order.
    pub fn check(&self) -> Result<(), Violation> {
        self.check_i1()?;
        self.check_i2()?;
        self.check_i3()?;
        self.check_i4()?;
        self.check_i5()?;
        self.check_i6()?;
        self.check_i7()?;
        self.check_i8()
    }

    /// I1: completed never decreases (over the last operation's events),
    /// never exceeds issued, and every value up to it has been seen
    /// finished by the queue.
    pub fn check_i1(&self) -> Result<(), Violation> {
        let (completed, issued) = (self.timeline.completed(), self.timeline.issued());
        if completed > issued {
            return violation(
                1,
                format!("completed {completed:?} above issued {issued:?}"),
            );
        }
        let mut last = self.start;
        for e in &self.events {
            let c = match e {
                Event::Poll { completed }
                | Event::Wait { completed, .. }
                | Event::Write { completed, .. }
                | Event::Read { completed, .. } => *completed,
                // A set choice's completed is its poll's, recorded after
                // the choice's wait.
                _ => continue,
            };
            if c < last {
                return violation(1, format!("completed fell from {last:?} to {c:?}"));
            }
            last = c;
        }
        if completed < last {
            return violation(1, format!("completed fell from {last:?} to {completed:?}"));
        }
        let queue = self.timeline.source();
        if let Some(v) = (1..=completed.0).find(|&v| !queue.is_finished(v)) {
            return violation(
                1,
                format!("value {v} not finished, below completed {completed:?}"),
            );
        }
        Ok(())
    }

    /// I2: a CPU write of a frame slot, staging set or the compaction's
    /// table happens only when completed ≥ its busy-until.
    pub fn check_i2(&self) -> Result<(), Violation> {
        for e in &self.events {
            if let Event::Write {
                what,
                busy_until: Some(b),
                completed,
            } = e
                && b > completed
            {
                return violation(
                    2,
                    format!("{what:?} written at {completed:?}, busy until {b:?}"),
                );
            }
        }
        Ok(())
    }

    /// I3: a CPU read of a header, entries or `PoolState` happens only
    /// when completed ≥ the holder's ready-at and the layout value.
    pub fn check_i3(&self) -> Result<(), Violation> {
        for e in &self.events {
            if let Event::Read {
                what,
                ready_at,
                layout_at,
                completed,
            } = e
                && (*ready_at).max(*layout_at) > *completed
            {
                return violation(
                    3,
                    format!(
                        "{what:?} read at {completed:?}, ready at {ready_at:?}, layout {layout_at:?}"
                    ),
                );
            }
        }
        Ok(())
    }

    /// I4: `release` makes no blocking wait and no `Tally` wait.
    pub fn check_i4(&self) -> Result<(), Violation> {
        for e in &self.events {
            if let Event::Release {
                tally,
                blocking_waits,
            } = e
                && (*tally != 0 || *blocking_waits != 0)
            {
                return violation(
                    4,
                    format!("a release made {tally} waits, {blocking_waits} blocking"),
                );
            }
        }
        Ok(())
    }

    /// I5: a slot is in exactly one of queued, held, pending, free (the
    /// free list, the pending list and the queue agree with the states);
    /// it enters the free list only by a fold, once.
    pub fn check_i5(&self) -> Result<(), Violation> {
        let mut on_free = vec![0u32; self.slots.len()];
        for &s in &self.free {
            on_free[s as usize] += 1;
        }
        let mut on_pending = vec![0u32; self.slots.len()];
        for p in &self.pending {
            on_pending[p.slot as usize] += 1;
        }
        let mut on_queue = vec![0u32; self.slots.len()];
        for &s in &self.queue {
            on_queue[s as usize] += 1;
        }
        let mut named = vec![0u32; self.slots.len()];
        for &s in self.rasters.iter().flatten() {
            named[s as usize] += 1;
        }
        for (i, state) in self.slots.iter().enumerate() {
            let (r, f) = (self.released[i], self.folded[i]);
            let expected = match state {
                SlotState::Queued { .. } => (0, 0, 1, 1, r == f),
                SlotState::Held { .. } => (0, 0, 0, 1, r == f),
                SlotState::Pending { .. } => (0, 1, 0, 0, r == f + 1),
                SlotState::Free => (1, 0, 0, 0, r == f),
            };
            let seen = (on_free[i], on_pending[i], on_queue[i], named[i], true);
            if seen != expected {
                return violation(
                    5,
                    format!(
                        "slot {i} {state:?}: on free list {}, pending {}, queued {}, named {}, \
                         released {r}, folded {f}",
                        on_free[i], on_pending[i], on_queue[i], named[i]
                    ),
                );
            }
        }
        Ok(())
    }

    /// I6: holes plus live equals the learned sizes of every folded (since
    /// the last compaction) and held raster; a compaction is encoded only
    /// with no held raster unlearned.
    pub fn check_i6(&self) -> Result<(), Violation> {
        let held: u64 = self
            .slots
            .iter()
            .map(|s| match s {
                SlotState::Held {
                    size,
                    learned: true,
                    ..
                } => *size,
                _ => 0,
            })
            .sum();
        let folded: u64 = self.holes_log.iter().sum();
        if self.live != held || self.holes != folded {
            return violation(
                6,
                format!(
                    "live {} and holes {}, against held {held} and folded {folded}",
                    self.live, self.holes
                ),
            );
        }
        for e in &self.events {
            if let Event::Compaction { unlearned_held } = e
                && *unlearned_held != 0
            {
                return violation(
                    6,
                    format!("a compaction with {unlearned_held} held rasters unlearned"),
                );
            }
        }
        Ok(())
    }

    /// I7: a flush writes a staging set that is free (the first by
    /// index), or, both busy, the older after one blocking wait.
    pub fn check_i7(&self) -> Result<(), Violation> {
        for e in &self.events {
            let Event::SetChoice {
                busy,
                completed,
                chosen,
                blocking_waits,
            } = e
            else {
                continue;
            };
            let first_free = (0..STAGING_SETS).find(|&i| busy[i].is_none_or(|b| b <= *completed));
            let ok = match first_free {
                Some(i) => *chosen == i && *blocking_waits == 0,
                None => {
                    let older = (0..STAGING_SETS).min_by_key(|&i| busy[i]);
                    Some(*chosen) == older && *blocking_waits == 1
                }
            };
            if !ok {
                return violation(
                    7,
                    format!(
                        "set {chosen} chosen at {completed:?} with sets busy until {busy:?}, \
                         {blocking_waits} blocking waits"
                    ),
                );
            }
        }
        Ok(())
    }

    /// I8: `wait_until(v)` returns with completed ≥ v, counting one
    /// `Tally` wait.
    pub fn check_i8(&self) -> Result<(), Violation> {
        for e in &self.events {
            if let Event::Wait {
                value,
                completed,
                tally,
                ..
            } = e
                && (completed < value || *tally != 1)
            {
                return violation(
                    8,
                    format!("wait for {value:?} returned at {completed:?}, {tally} tally waits"),
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(n: u64) -> TimelineValue {
        TimelineValue(n)
    }

    /// Mutation checked: `poll` treating a running command buffer as
    /// finished (advancing past the gap at 2) makes completed 3 while 2
    /// runs.
    #[test]
    fn poll_stops_at_the_first_unfinished() {
        let mut t = Timeline::new(ScriptedQueue::new());
        for _ in 0..3 {
            let ticket = t.source_mut().ticket();
            t.commit(ticket);
        }
        t.source_mut().finish(1).unwrap();
        t.source_mut().finish(3).unwrap();
        assert_eq!(t.poll(), v(1));
        assert_eq!(t.in_flight().collect::<Vec<_>>(), [v(2), v(3)]);
        t.source_mut().finish(2).unwrap();
        assert_eq!(t.poll(), v(3));
        assert_eq!(t.source_mut().finish(2), Err(QueueError::Finished));
        assert_eq!(t.source_mut().finish(4), Err(QueueError::NotCommitted));
    }

    /// Mutation checked: counting the `Tally` wait only when the call
    /// blocks gives 1 wait, not 2.
    #[test]
    fn wait_until_counts_one_wait_per_call() {
        let mut t = Timeline::new(ScriptedQueue::new());
        for _ in 0..2 {
            let ticket = t.source_mut().ticket();
            t.commit(ticket);
        }
        assert!(t.wait_until(v(1)));
        assert_eq!(t.completed(), v(1));
        assert_eq!(t.source().waited(), [1]);
        assert!(!t.wait_until(v(1)));
        assert_eq!((t.waits(), t.blocking_waits()), (2, 1));
    }

    /// Mutation checked: folding at the release a raster not learned
    /// (dropping `learned: true` from `release`'s first arm), a fold
    /// before its ready-at, fails I6 at the first release.
    #[test]
    fn release_records_pending_and_folds_once_complete() {
        let mut m = Model::new();
        let a = m.queue(10);
        let b = m.queue(4);
        let frame = m.render(true, false);
        m.release(a).unwrap();
        m.check().unwrap();
        assert_eq!(m.pending().len(), 1);
        assert_eq!(
            m.slots()[0],
            SlotState::Pending {
                size: 10,
                ready_at: frame,
                learned: false
            }
        );
        assert_eq!(m.timeline().waits(), 0);
        m.release(b).unwrap();
        m.check().unwrap();
        assert_eq!(m.pending().len(), 2);
        m.finish(frame).unwrap();
        let c = m.queue(1);
        assert_eq!(m.raster_value(c), Ok(1));
        m.check().unwrap();
        assert!(m.pending().is_empty());
        assert_eq!((m.holes(), m.live()), (14, 1));
        assert_eq!(m.free_list(), [0, 1]);
    }

    /// Mutation checked: taking set 0 whenever it exists (ignoring its
    /// busy-until) fails I2 on the second flush.
    #[test]
    fn a_flush_takes_the_first_free_set_or_waits_for_the_older() {
        let mut m = Model::new();
        m.queue(1);
        let first = m.render(true, false);
        m.check().unwrap();
        m.queue(1);
        let second = m.render(true, false);
        m.check().unwrap();
        assert_eq!(m.staging(), [Some(first), Some(second)]);
        assert_eq!(m.timeline().blocking_waits(), 0);
        m.queue(1);
        m.flush(false);
        m.check().unwrap();
        assert_eq!(m.timeline().source().waited()[0], first.get());
        assert_eq!(m.timeline().blocking_waits(), 2);
        m.queue(1);
        let fourth = m.render(true, false);
        m.check().unwrap();
        assert_eq!(m.staging()[0], Some(fourth));
        assert_eq!(m.staging_grown(), [true, true]);
    }

    /// Mutation checked: letting release's flush wait (dropping the
    /// assertion in `flush_wait`) makes the release return, and I4 fail.
    #[test]
    #[should_panic(expected = "design/014 leaves undefined")]
    fn a_release_whose_flush_would_wait_is_undefined() {
        let mut m = Model::new();
        m.queue(1);
        m.render(true, false);
        m.queue(1);
        m.render(true, false);
        let r = m.queue(1);
        assert!(m.release_would_wait(r));
        let _ = m.release(r);
    }
}
