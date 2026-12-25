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
//! tl4 (non-blocking release, a queued fill's release dropping it (Q1
//! (b)), pending folds, Q2 (a) with pending releases settled before a
//! compaction) and tl5 (the second staging set); their checks are made
//! against this model. The renderer keeps its own state on [`Timeline`].
//!
//! It also holds design/019's early flushes ([`Model::early_flush`]):
//! a group is the early flushes since the last flush that was not early
//! (a render, `flush()`, or `raster_value`'s flush of a queued fill,
//! which close it); the k-th early flush of a group writes early set k;
//! once one is deferred the group makes no more; and only the group's
//! first flush made may encode a compaction, so the closing flush of a
//! group with an early flush leaves a due compaction to the next group.
//!
//! And design/025's slot a frame ([`Model::begin_frame`],
//! [`Model::render_as`]): the renders of a begun frame share one frame
//! slot, each writing a set of tables of its own in it, and only the
//! group its first render call closes may compact, early flushes
//! included. A render outside a begun frame is a frame of one.
//!
//! And design/030's failure of a command buffer: the first one a poll or
//! a wait sees is latched ([`Timeline::failure`]). While it is, completed
//! is frozen, every value above it is lost ([`Timeline::is_lost`]) and
//! each operation returns [`Error::GpuFailed`] without a read of memory
//! the GPU wrote; [`Model::recover`] waits, with a limit, until every
//! command buffer in flight has finished ([`Timeline::wait_finished`]),
//! then empties the timeline ([`Timeline::reset`]) and the renderer's
//! state. The operations named as before panic at a failure; their `try_`
//! twins return it.
//!
//! The invariants I1 to I8 of design/014 ("Per-buffer state") are
//! functions on [`Model`] ([`Model::check_i1`] to [`Model::check_i8`],
//! all of them [`Model::check`]), for a test to call after every
//! operation. The ones about an access (a write, a read, a wait) are
//! checked against the [`Event`]s the last operation recorded; the ones
//! about state against the state. design/030's F1 to F4
//! ([`Model::check_f1`] to [`Model::check_f4`]) are among them.

use std::collections::VecDeque;
use std::time::Duration;

pub use spinext_core::TimelineValue;
use spinext_core::{Error, RasterId};

/// The number of staging sets (design/014, "The second staging set").
pub const STAGING_SETS: usize = 2;

/// The number of early staging sets (design/019, section 2): the k-th
/// early flush of a group writes early set k, logged as
/// `Event::Write { what: Guarded::Staging(STAGING_SETS + k), .. }`.
pub const EARLY_SETS: usize = 4;

/// What [`Model::early_flush`] did (design/019, section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Early {
    /// The queue was flushed in a command buffer of its own, with this
    /// value.
    Made(TimelineValue),
    /// The guard did not hold; the fills stay queued, and the group makes
    /// no further early flush.
    Deferred,
}

/// An early flush made (design/019, section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EarlyRecord {
    /// Its place in its group, from 0: the early set it wrote.
    pub k: usize,
    /// Its command buffer's value.
    pub value: TimelineValue,
    /// `Tally` waits it counted (I9: 0).
    pub tally_waits: u64,
}

/// A compaction encoded (design/019, section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompactionRecord {
    /// The value of the command buffer it was encoded into.
    pub value: TimelineValue,
    /// The flush's place in its group, 0 for the first (I11: 0).
    pub flush_in_group: u32,
}

/// The number of frame slots (`SLOTS` in `renderer.rs`).
pub const FRAME_SLOTS: usize = 2;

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
pub(crate) const WAIT_FAILED: &str = "internal error: a render's command buffer did not complete";

/// How long a recovery waits for the command buffers in flight to finish
/// (design/030, section 3): chosen, not measured.
pub const RECOVER_LIMIT: Duration = Duration::from_secs(2);

/// The first failure a timeline saw (design/030, section 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The failed command buffer's value; `None` for one committed and
    /// waited for within a call, which has none.
    pub value: Option<TimelineValue>,
    /// The error's text.
    pub error: String,
}

/// One counter: the values issued, the completed prefix, the command
/// buffers in flight, and the waits made.
///
/// Invariant (I1): `completed` ≤ `issued`; `completed` never decreases;
/// every value up to `completed` has been seen finished (by a poll, a
/// wait or a reset); `in_flight` holds exactly the values above
/// `completed`, in commit order.
///
/// The first command buffer seen ended in error is latched (`failed`),
/// until [`Self::reset`]: `completed` does not move meanwhile, and every
/// value above it is lost, those committed later included.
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
    /// The first failure since the last reset.
    failed: Option<Failure>,
    /// Whether a poll met it, for [`Self::panic_text`].
    polled: bool,
    /// The values lost at each reset, oldest first: above the first of a
    /// pair, up to the second.
    lost: Vec<(TimelineValue, TimelineValue)>,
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
            failed: self.failed.clone(),
            polled: self.polled,
            lost: self.lost.clone(),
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
            .field("failed", &self.failed)
            .field("polled", &self.polled)
            .field("lost", &self.lost)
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
            failed: None,
            polled: false,
            lost: Vec::new(),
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

    /// The failure latched, if any.
    pub fn failure(&self) -> Option<&Failure> {
        self.failed.as_ref()
    }

    /// [`Error::GpuFailed`] while a failure is latched. Never polls.
    pub fn check(&self) -> Result<(), Error> {
        match self.failed {
            Some(_) => Err(Error::GpuFailed),
            None => Ok(()),
        }
    }

    /// Latches the failure of the command buffer of `value` (`None` for
    /// one that has none) with its error's text, unless one is latched
    /// already; returns the error to pass up.
    pub fn latch(&mut self, value: Option<TimelineValue>, error: String) -> Error {
        self.failed.get_or_insert(Failure { value, error });
        Error::GpuFailed
    }

    /// Whether the work of `value` is lost: issued, and above completed
    /// while a failure is latched or at a reset. A value lost is lost for
    /// good, though completed passes it at the reset.
    pub fn is_lost(&self, value: TimelineValue) -> bool {
        let failed = self.failed.is_some() && value > self.completed && value <= self.issued;
        failed
            || self
                .lost
                .iter()
                .any(|&(completed, issued)| value > completed && value <= issued)
    }

    /// Polls the in-flight command buffers from the oldest, stopping at
    /// the first not finished, and returns completed. Never blocks.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] at a command buffer that finished in error,
    /// which it latches, and while a failure is latched, without a poll.
    pub fn try_poll(&mut self) -> Result<TimelineValue, Error> {
        self.check()?;
        while let Some((value, buffer)) = self.in_flight.front() {
            match self.source.status(buffer) {
                Status::Running => break,
                Status::Completed => {
                    self.completed = *value;
                    self.in_flight.pop_front();
                }
                Status::Failed(e) => {
                    let value = *value;
                    self.polled = true;
                    return Err(self.latch(Some(value), e));
                }
            }
        }
        Ok(self.completed)
    }

    /// [`Self::try_poll`]'s value.
    ///
    /// # Panics
    ///
    /// Where that fails (design/014 Q4 (a)).
    pub fn poll(&mut self) -> TimelineValue {
        match self.try_poll() {
            Ok(completed) => completed,
            Err(_) => panic!("{POLL_FAILED}: {}", self.failure_text()),
        }
    }

    /// What a call of the renderer's that returns no `Result` panics with:
    /// a poll's text or a wait's, by which of them met the failure latched,
    /// then the error's; with none latched, that an earlier failure lost
    /// the work.
    pub fn panic_text(&self) -> String {
        match &self.failed {
            Some(f) if self.polled => format!("{POLL_FAILED}: {}", f.error),
            Some(f) => format!("{WAIT_FAILED}: {}", f.error),
            None => format!("{WAIT_FAILED}: lost to an earlier failure"),
        }
    }

    /// The latched failure's text.
    fn failure_text(&self) -> &str {
        self.failed.as_ref().map_or("", |f| &f.error)
    }

    /// Returns once `value` is complete, counting one `Tally` wait;
    /// returns whether it blocked (`value` above completed after a poll,
    /// as `!is_finished` decides today). Blocks on each in-flight command
    /// buffer up to `value`, oldest first, then polls.
    ///
    /// # Errors
    ///
    /// As [`Self::try_poll`]; while a failure is latched it neither waits
    /// nor counts a wait, whatever `value`.
    ///
    /// # Panics
    ///
    /// If `value` is above issued (it would never complete) and no failure
    /// is latched.
    pub fn try_wait_until(&mut self, value: TimelineValue) -> Result<bool, Error> {
        self.check()?;
        assert!(
            value <= self.issued,
            "internal error: waiting for value {} above issued {}",
            value.get(),
            self.issued.get()
        );
        self.waits += 1;
        if value <= self.try_poll()? {
            return Ok(false);
        }
        self.blocked += 1;
        while let Some((v, buffer)) = self.in_flight.front() {
            if *v > value {
                break;
            }
            let v = *v;
            if let Err(e) = self.source.wait(buffer) {
                return Err(self.latch(Some(v), e));
            }
            // A wait that returned without error saw it finished.
            self.completed = v;
            self.in_flight.pop_front();
        }
        self.try_poll()?;
        Ok(true)
    }

    /// [`Self::try_wait_until`]'s answer.
    ///
    /// # Panics
    ///
    /// If `value` is above issued, and where that fails.
    pub fn wait_until(&mut self, value: TimelineValue) -> bool {
        match self.try_wait_until(value) {
            Ok(blocked) => blocked,
            Err(_) => panic!("{WAIT_FAILED}: {}", self.failure_text()),
        }
    }

    /// Whether every command buffer in flight has finished, completed or
    /// not. Changes nothing.
    fn all_finished(&mut self) -> bool {
        let Self {
            source, in_flight, ..
        } = self;
        in_flight
            .iter()
            .all(|(_, buffer)| source.status(buffer) != Status::Running)
    }

    /// Returns once every command buffer in flight has finished, completed
    /// or not (design/030, section 3, step 1), looking at their statuses
    /// between calls of `clock`. A call of `clock` lets time pass (the
    /// renderer's sleeps, a test's may finish work of the source) and
    /// returns the time since the wait began. Counts no wait and changes
    /// nothing else.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] when one still runs once `clock` has returned
    /// `limit` or more; it may be called again.
    pub fn wait_finished(
        &mut self,
        limit: Duration,
        mut clock: impl FnMut(&mut C) -> Duration,
    ) -> Result<(), Error> {
        let mut elapsed = Duration::ZERO;
        while !self.all_finished() {
            if elapsed >= limit {
                return Err(Error::GpuFailed);
            }
            elapsed = clock(&mut self.source);
        }
        Ok(())
    }

    /// Ends a failure (design/030, section 3, step 2): the values above
    /// completed are recorded as lost, completed becomes issued, nothing
    /// is in flight and nothing is latched. Without a failure it does
    /// nothing.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] if a command buffer in flight still runs;
    /// nothing is changed.
    pub fn reset(&mut self) -> Result<(), Error> {
        if self.failed.is_none() {
            return Ok(());
        }
        if !self.all_finished() {
            return Err(Error::GpuFailed);
        }
        if self.completed < self.issued {
            self.lost.push((self.completed, self.issued));
        }
        self.completed = self.issued;
        self.in_flight.clear();
        self.failed = None;
        self.polled = false;
        Ok(())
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

/// An invariant that does not hold: its number in design/014, or
/// design/030's, and what was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// 1 to 8 (I1 to I8); 101 to 104 (F1 to F4, which `what` names too).
    pub invariant: u8,
    /// What was seen.
    pub what: String,
}

fn violation(invariant: u8, what: String) -> Result<(), Violation> {
    Err(Violation { invariant, what })
}

/// A recovery made ([`Model::recover`]; design/030, section 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResetRecord {
    /// Completed before it, frozen since the failure: the values above it
    /// are lost, up to `issued`.
    pub completed: TimelineValue,
    /// The value of the last commit before it.
    pub issued: TimelineValue,
    /// The command buffers not finished when the timeline was reset, by
    /// the queue's own statuses (F2: none).
    pub running: Vec<TimelineValue>,
    /// Completed after it (F2: `issued`).
    pub after: TimelineValue,
    /// The raster ids issued before it (F3: none of them held after it).
    pub ids: u32,
}

/// What a flush encoded, applied once its command buffer has a value.
#[derive(Clone, Copy, Debug, Default)]
struct Encoded {
    /// The staging set written, when fills were queued.
    set: Option<usize>,
    /// The early set written, for an early flush (design/019): the fills
    /// go there instead of a staging set.
    early: Option<usize>,
    /// Whether it compacts.
    compacts: bool,
    /// Whether it grows the pool's buffers.
    grows: bool,
}

/// The renderer's bookkeeping against a [`Timeline`] over a
/// [`ScriptedQueue`], in design/014's end state.
///
/// Operations: [`Self::queue`], [`Self::render`], [`Self::flush`],
/// [`Self::release`], [`Self::raster_value`], [`Self::wait_until`],
/// [`Self::poll`], and a test's completions ([`Self::finish`],
/// [`Self::fail`]). Every one is total: a misuse is an `Err` (an unknown
/// raster) or a documented panic.
///
/// A failed command buffer (design/030) is latched by the operation that
/// first sees it. That operation and each later one until
/// [`Self::recover`] fails with [`Error::GpuFailed`]: returned by
/// [`Self::raster_value`], [`Self::ready_at`] and the `try_` operations, a
/// panic of the operation without `try_` in its name. Only
/// [`Self::release`] goes on, on the CPU's record alone. An operation left
/// half way is not repaired; the recovery drops what it left.
///
/// Sizes: a fill is queued with the size (entries plus row words) its
/// flush will write, which stands for what the GPU writes; the CPU knows
/// it only once the slot is learned.
///
/// Pending releases and a compaction: a compaction moves held rasters
/// only, so the pending releases are settled before one is encoded
/// (design/014, "Pending releases at a compaction"): learned, after one
/// wait if their values are not complete, and folded, oldest first. No
/// release is pending when a compaction is encoded.
#[derive(Clone, Debug)]
pub struct Model {
    timeline: Timeline<ScriptedQueue>,
    /// Each raster id's header slot; `None` once released.
    rasters: Vec<Option<u32>>,
    slots: Vec<SlotState>,
    /// Releases of each slot, and its entries into the free list (by a
    /// fold or by its fill's drop from the queue).
    released: Vec<u32>,
    freed: Vec<u32>,
    /// Free slots, the last freed first.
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
    /// Each early set's busy-until: the value of the last early flush
    /// that wrote it (design/019, section 2).
    early_sets: [Option<TimelineValue>; EARLY_SETS],
    /// Early sets a test holds busy ([`Self::hold_early_set`]).
    early_held: [bool; EARLY_SETS],
    /// The open group: the early flushes made in it, which is also k,
    /// the early set the next one writes.
    group_made: usize,
    /// Whether the open group has deferred: its later triggers go to the
    /// closing flush.
    group_deferred: bool,
    early_records: Vec<EarlyRecord>,
    compaction_records: Vec<CompactionRecord>,
    /// The begun frame, while it is open (design/025, section 2).
    open: Option<OpenFrame>,
    /// For each frame slot, the last render that wrote each of its sets,
    /// kept across reclaims. A set is made at its first write, in order.
    sets: [Vec<TimelineValue>; FRAME_SLOTS],
    set_writes: Vec<SetWrite>,
    set_reuses: Vec<SetReuse>,
    frame_waits: FrameWaits,
    /// Completed when the latched failure was first seen (F1).
    frozen: Option<TimelineValue>,
    /// While a failure is latched, the events of the last operation before
    /// it was: none of the later ones reads the pool (F1).
    before_failure: Option<usize>,
    /// The raster ids issued since the model was made (F3).
    ids: u32,
    resets: Vec<ResetRecord>,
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
            freed: Vec::new(),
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
            early_sets: [None; EARLY_SETS],
            early_held: [false; EARLY_SETS],
            group_made: 0,
            group_deferred: false,
            early_records: Vec::new(),
            compaction_records: Vec::new(),
            open: None,
            sets: Default::default(),
            set_writes: Vec::new(),
            set_reuses: Vec::new(),
            frame_waits: FrameWaits::default(),
            frozen: None,
            before_failure: None,
            ids: 0,
            resets: Vec::new(),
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
    /// is queued (design/014, "The public surface"). While a failure is
    /// latched, [`Error::GpuFailed`].
    pub fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        self.timeline.check()?;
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

    /// The failure latched, if any.
    pub fn failure(&self) -> Option<&Failure> {
        self.timeline.failure()
    }

    /// Whether the work of `value` is lost ([`Timeline::is_lost`]).
    pub fn is_lost(&self, value: TimelineValue) -> bool {
        self.timeline.is_lost(value)
    }

    /// The recoveries made, oldest first.
    pub fn resets(&self) -> &[ResetRecord] {
        &self.resets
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
        self.timeline.source_mut().finish(value.get())
    }

    /// Makes the command buffer of `value` finished in error; the next
    /// poll or wait that reaches it latches the failure (design/030).
    pub fn fail(&mut self, value: TimelineValue, error: &str) -> Result<(), QueueError> {
        self.begin();
        self.timeline.source_mut().fail(value.get(), error)
    }

    /// The values committed and not finished.
    pub fn unfinished(&self) -> Vec<TimelineValue> {
        self.timeline
            .source()
            .unfinished()
            .into_iter()
            .map(TimelineValue::new)
            .collect()
    }

    // ---- Operations ----

    /// Polls; never blocks.
    pub fn try_poll(&mut self) -> Result<TimelineValue, Error> {
        self.begin();
        self.poll_logged()
    }

    /// As [`Self::try_poll`].
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn poll(&mut self) -> TimelineValue {
        match self.try_poll() {
            Ok(completed) => completed,
            Err(_) => panic!("{POLL_FAILED}: {}", self.timeline.failure_text()),
        }
    }

    /// The value of an operation that panics where its twin fails.
    fn or_panic<T>(&self, result: Result<T, Error>) -> T {
        match result {
            Ok(value) => value,
            Err(_) => panic!("{WAIT_FAILED}: {}", self.timeline.failure_text()),
        }
    }

    /// The one blocking call; returns whether it blocked.
    ///
    /// # Panics
    ///
    /// Above issued, with no failure latched.
    pub fn try_wait_until(&mut self, value: TimelineValue) -> Result<bool, Error> {
        self.begin();
        self.wait_logged(value)
    }

    /// As [`Self::try_wait_until`].
    ///
    /// # Panics
    ///
    /// Above issued, or at a command buffer that finished in error.
    pub fn wait_until(&mut self, value: TimelineValue) -> bool {
        let waited = self.try_wait_until(value);
        self.or_panic(waited)
    }

    /// As [`Self::try_queue`].
    ///
    /// # Panics
    ///
    /// While a failure is latched.
    pub fn queue(&mut self, size: u64) -> RasterId {
        let queued = self.try_queue(size);
        self.or_panic(queued)
    }

    /// Queues a fill whose raster will be `size` entries plus row words;
    /// its slot is the last freed, else a new one. Never polls.
    pub fn try_queue(&mut self, size: u64) -> Result<RasterId, Error> {
        self.begin();
        self.timeline.check()?;
        let state = SlotState::Queued { size };
        let slot = match self.free.pop() {
            Some(slot) => {
                self.slots[slot as usize] = state;
                slot
            }
            None => {
                self.slots.push(state);
                self.released.push(0);
                self.freed.push(0);
                (self.slots.len() - 1) as u32
            }
        };
        self.queue.push(slot);
        self.rasters.push(Some(slot));
        self.ids += 1;
        Ok(RasterId((self.rasters.len() - 1) as u32))
    }

    /// A render: a frame slot taken (the first free, else the oldest
    /// after waiting for it), the queue flushed into the render's command
    /// buffer (growing the pool if `grow` and fills are queued), and,
    /// unless `in_place`, every frame slot reclaimed after it. Returns
    /// the render's value. In a begun frame it is the closing render (see
    /// [`Self::render_as`]).
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn render(&mut self, in_place: bool, grow: bool) -> TimelineValue {
        let kind = if in_place {
            RenderKind::InPlace
        } else {
            RenderKind::Waited
        };
        self.render_as(kind, true, grow)
            .value
            .expect("internal error: a render with a damaged tile has a value")
    }

    /// `flush()`: the queue (or a pending compaction alone, when the
    /// group has made no early flush) flushed in a command buffer of its
    /// own, closing the group, then a wait for every flush and the
    /// pool learned, then pending releases folded. Returns the flush's
    /// value, if one was committed.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn flush(&mut self, grow: bool) -> Option<TimelineValue> {
        let flushed = self.try_flush(grow);
        self.or_panic(flushed)
    }

    /// [`Self::flush`], a failed command buffer an error.
    pub fn try_flush(&mut self, grow: bool) -> Result<Option<TimelineValue>, Error> {
        self.begin();
        self.timeline.check()?;
        let value = self.flush_apart(grow)?;
        let last = value.unwrap_or(self.last_writer);
        if last > self.timeline.completed() {
            self.wait_logged(last)?;
        }
        self.learn_complete()?;
        self.fold_pending();
        Ok(value)
    }

    /// Releases `raster` without waiting and without committing
    /// (design/014, "Release, fold and reuse"): its id is unknown from now
    /// on; every slot whose writer and layout are complete is learned; the
    /// pending releases that can be folded are; then a queued fill is
    /// dropped from the queue (Q1 (b): nothing of it is flushed, its slot
    /// goes on the free list last, without a fold), a learned raster is
    /// folded, and an unlearned one is recorded pending. A failed command
    /// buffer, seen here or before, fails nothing: nothing is learned.
    pub fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.begin();
        let slot = self.slot_of(raster)?;
        let (tally, blocked) = (self.timeline.waits(), self.timeline.blocking_waits());
        self.rasters[raster.0 as usize] = None;
        self.released[slot as usize] += 1;
        if self.learn_complete().is_ok() {
            self.fold_pending();
        }
        match self.slots[slot as usize] {
            SlotState::Queued { .. } => {
                let at = self
                    .queue
                    .iter()
                    .position(|&s| s == slot)
                    .expect("internal error: a queued slot is in the queue");
                self.queue.remove(at);
                self.slots[slot as usize] = SlotState::Free;
                self.freed[slot as usize] += 1;
                self.free.push(slot);
            }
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

    /// `raster_value`: a queued fill flushed first (in a command buffer
    /// of its own), then a wait until the raster's ready-at and the
    /// layout value, the pool learned as far as complete, the raster's
    /// entries read, and pending releases folded. Returns the raster's
    /// size, standing for its value.
    pub fn raster_value(&mut self, raster: RasterId) -> Result<u64, Error> {
        self.begin();
        self.timeline.check()?;
        let slot = self.slot_of(raster)?;
        if matches!(self.slots[slot as usize], SlotState::Queued { .. }) {
            self.flush_apart(false)?;
        }
        let SlotState::Held { ready_at, .. } = self.slots[slot as usize] else {
            unreachable!("internal error: a flushed raster is not held");
        };
        self.wait_logged(ready_at.max(self.layout_at))?;
        self.learn_complete()?;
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

    /// The renderer made as new after a failure (design/030, section 3):
    /// once every command buffer in flight has finished
    /// ([`Timeline::wait_finished`] with [`RECOVER_LIMIT`] and `clock`),
    /// the timeline is reset, every raster id released, the pool emptied,
    /// and what an operation left half way dropped: the queue, the open
    /// group, the open frame. Ids and values go on, and each frame slot's
    /// and staging set's busy-until stays, being complete. Without a
    /// failure latched it does nothing.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] when work still runs at the limit: nothing is
    /// changed, and it may be called again.
    pub fn recover(
        &mut self,
        clock: impl FnMut(&mut ScriptedQueue) -> Duration,
    ) -> Result<(), Error> {
        self.begin();
        if self.timeline.failure().is_none() {
            return Ok(());
        }
        self.timeline.wait_finished(RECOVER_LIMIT, clock)?;
        let (completed, issued) = (self.completed(), self.issued());
        let running = self.unfinished();
        self.timeline.reset()?;
        self.resets.push(ResetRecord {
            completed,
            issued,
            running,
            after: self.completed(),
            ids: self.ids,
        });
        self.frozen = None;
        self.before_failure = None;

        self.rasters.fill(None);
        self.slots.clear();
        self.released.clear();
        self.freed.clear();
        self.free.clear();
        self.pending.clear();
        self.live = 0;
        self.holes_log.clear();
        self.holes = 0;
        self.compact_pending = false;
        self.layout_at = TimelineValue::ZERO;
        self.last_writer = TimelineValue::ZERO;
        self.exact = true;
        self.table = None;
        self.target = TimelineValue::ZERO;
        self.queue.clear();
        self.close_group();
        self.open = None;
        Ok(())
    }

    // ---- The parts ----

    fn begin(&mut self) {
        self.events.clear();
        self.start = self.timeline.completed();
        self.before_failure = self.timeline.failure().map(|_| 0);
    }

    /// Notes when the timeline first latched a failure, after a poll or a
    /// wait of it.
    fn note_failure(&mut self) {
        if self.timeline.failure().is_some() && self.before_failure.is_none() {
            self.before_failure = Some(self.events.len());
            self.frozen = Some(self.timeline.completed());
        }
    }

    fn poll_logged(&mut self) -> Result<TimelineValue, Error> {
        let polled = self.timeline.try_poll();
        self.note_failure();
        let completed = polled?;
        self.events.push(Event::Poll { completed });
        Ok(completed)
    }

    fn wait_logged(&mut self, value: TimelineValue) -> Result<bool, Error> {
        let tally = self.timeline.waits();
        let waited = self.timeline.try_wait_until(value);
        self.note_failure();
        let blocked = waited?;
        self.events.push(Event::Wait {
            value,
            blocked,
            completed: self.timeline.completed(),
            tally: self.timeline.waits() - tally,
        });
        Ok(blocked)
    }

    /// Frees a set of frame slot `slot` for the CPU: a wait until
    /// `busy_until`, if there is one (one `Tally` wait, as `reclaim`
    /// makes), then the write. Returns whether it blocked.
    fn reclaim(&mut self, slot: usize, busy_until: Option<TimelineValue>) -> Result<bool, Error> {
        let blocked = match busy_until {
            Some(b) => self.wait_logged(b)?,
            None => false,
        };
        self.events.push(Event::Write {
            what: Guarded::Frame(slot),
            busy_until,
            completed: self.timeline.completed(),
        });
        Ok(blocked)
    }

    /// Waits for every frame slot that holds a busy-until, oldest first,
    /// and frees it.
    fn wait_slots(&mut self) -> Result<(), Error> {
        let mut order: Vec<usize> = (0..FRAME_SLOTS).collect();
        order.sort_by_key(|&i| self.frames[i]);
        for i in order {
            if let Some(b) = self.frames[i] {
                self.wait_logged(b)?;
                self.frames[i] = None;
            }
        }
        Ok(())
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
            self.compaction_records.push(CompactionRecord {
                value,
                flush_in_group: self.group_made as u32,
            });
        }
        if let Some(k) = encoded.early {
            self.early_sets[k] = Some(value);
        }
        if let Some(set) = encoded.set {
            self.staging[set] = Some(value);
        }
        if encoded.set.is_some() || encoded.early.is_some() {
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

    /// The flush of `flush()` and `raster_value`: [`Self::flush_alone`],
    /// which may compact in any group of a begun frame.
    fn flush_apart(&mut self, grow: bool) -> Result<Option<TimelineValue>, Error> {
        self.flush_alone(grow, self.may_compact())
    }

    /// A flush in a command buffer of its own, committed and not waited
    /// for; its value, if anything was flushed. It closes the group, also
    /// when it commits nothing (design/019, section 7).
    fn flush_alone(&mut self, grow: bool, compact: bool) -> Result<Option<TimelineValue>, Error> {
        let value = if self.queue.is_empty() && !compact {
            None
        } else {
            let encoded = self.encode_flush(grow, compact)?;
            Some(self.commit(encoded))
        };
        self.close_group();
        Ok(value)
    }

    /// Whether this flush, if a compaction is allowed in its group, is to
    /// compact: one is due and the group has made no early flush
    /// (design/019, section 2: only a group's first flush made may start
    /// one).
    fn may_compact(&self) -> bool {
        self.compact_pending && self.group_made == 0
    }

    /// As [`Self::may_compact`], for a render's flush or an early one: in
    /// a begun frame only the group closed by the first render call may
    /// compact (design/025, section 2), whether or not that call flushed
    /// or had a damaged tile. A later group leaves the compaction due.
    fn render_may_compact(&self) -> bool {
        self.may_compact() && !self.open.is_some_and(|f| f.rendered)
    }

    /// Ends the open group: the next early flush is a new group's first.
    fn close_group(&mut self) {
        self.group_made = 0;
        self.group_deferred = false;
    }

    /// Encodes a flush that is not early: the due compaction if `compact`
    /// (Q2 (a) as design/019 and design/025 amend it), then the queued
    /// fills into a staging set (Q3 (a)).
    fn encode_flush(&mut self, grow: bool, compact: bool) -> Result<Encoded, Error> {
        let mut encoded = Encoded::default();
        if compact {
            encoded.compacts = self.encode_compaction()?;
        }
        if !self.queue.is_empty() {
            encoded.set = Some(self.choose_set()?);
            encoded.grows = grow;
        }
        Ok(encoded)
    }

    /// Q2 (a) with the pending releases settled: learns what is complete;
    /// waits once, when it is not complete, until the largest max(ready-at,
    /// layout value) over the unlearned held rasters and the pending
    /// releases, and learns again; folds every pending release, oldest
    /// first; then compacts if the holes still exceed the live size, now
    /// exact, waiting for the table if busy. Returns whether it compacts.
    fn encode_compaction(&mut self) -> Result<bool, Error> {
        self.learn_complete()?;
        let layout_at = self.layout_at;
        let held = self.slots.iter().filter_map(|s| match *s {
            SlotState::Held {
                ready_at,
                learned: false,
                ..
            } => Some(ready_at.max(layout_at)),
            _ => None,
        });
        let pending = self.pending.iter().map(|p| p.ready_at.max(layout_at));
        let need = held.chain(pending).max();
        if let Some(need) = need
            && need > self.timeline.completed()
        {
            self.wait_logged(need)?;
            self.learn_complete()?;
        }
        self.fold_pending();
        debug_assert!(
            self.pending.is_empty(),
            "internal error: a release pending at a compaction"
        );
        if self.holes <= self.live {
            self.compact_pending = false;
            return Ok(false);
        }
        if let Some(b) = self.table
            && b > self.timeline.completed()
        {
            self.wait_logged(b)?;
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
        Ok(true)
    }

    /// Q3 (a): the first free staging set by index; if both are busy, a
    /// wait for the older. Records the choice and the write.
    fn choose_set(&mut self) -> Result<usize, Error> {
        let completed = self.poll_logged()?;
        let busy = self.staging;
        let blocked = self.timeline.blocking_waits();
        let chosen = match (0..STAGING_SETS).find(|&i| busy[i].is_none_or(|b| b <= completed)) {
            Some(i) => i,
            None => {
                let older = (0..STAGING_SETS)
                    .min_by_key(|&i| busy[i])
                    .expect("at least one staging set");
                self.wait_logged(busy[older].expect("a busy set"))?;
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
        Ok(chosen)
    }

    /// Polls, then learns every unlearned slot (held or pending) whose
    /// ready-at and the layout value are complete, and the `PoolState`
    /// if its last writer is. Never waits.
    fn learn_complete(&mut self) -> Result<(), Error> {
        let completed = self.poll_logged()?;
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
        Ok(())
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
        self.freed[slot as usize] += 1;
        self.free.push(slot);
        self.holes += size;
        self.holes_log.push(size);
        if self.holes > self.live {
            self.compact_pending = true;
        }
        self.events.push(Event::Fold { slot, size });
    }

    // ---- Invariants ----

    /// Every invariant, I1 to I8 and F1 to F4, in order.
    pub fn check(&self) -> Result<(), Violation> {
        self.check_i1()?;
        self.check_i2()?;
        self.check_i3()?;
        self.check_i4()?;
        self.check_i5()?;
        self.check_i6()?;
        self.check_i7()?;
        self.check_i8()?;
        self.check_f1()?;
        self.check_f2()?;
        self.check_f3()?;
        self.check_f4()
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
        if let Some(v) = (1..=completed.get()).find(|&v| !queue.is_finished(v)) {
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
    /// it enters the free list once per release, by a fold or by its
    /// fill's drop from the queue.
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
            let (r, f) = (self.released[i], self.freed[i]);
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
                         released {r}, freed {f}",
                        on_free[i], on_pending[i], on_queue[i], named[i]
                    ),
                );
            }
        }
        Ok(())
    }

    /// I6: holes plus live equals the learned sizes of every folded (since
    /// the last compaction) and held raster; a compaction is encoded only
    /// with no held raster unlearned (and, by the settling before
    /// it, no release pending).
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

// ---- A failed command buffer (design/030, step g1) ----

/// F`n` does not hold.
fn violation_f(n: u8, what: String) -> Result<(), Violation> {
    violation(100 + n, format!("F{n}: {what}"))
}

impl Model {
    /// F1: while a failure is latched, completed does not move and no
    /// event reads the pool.
    pub fn check_f1(&self) -> Result<(), Violation> {
        if self.failure().is_none() {
            return Ok(());
        }
        let completed = self.completed();
        if self.frozen != Some(completed) {
            return violation_f(
                1,
                format!("completed {completed:?}, frozen at {:?}", self.frozen),
            );
        }
        let after = self.before_failure.unwrap_or(0);
        for e in &self.events[after..] {
            if let Event::Read { what, .. } = e {
                return violation_f(1, format!("{what:?} read after a failure was seen"));
            }
        }
        Ok(())
    }

    /// F2: a reset is made only with every command buffer in flight
    /// finished, and leaves completed at issued.
    pub fn check_f2(&self) -> Result<(), Violation> {
        for r in &self.resets {
            if !r.running.is_empty() || r.after != r.issued {
                return violation_f(
                    2,
                    format!(
                        "a reset at issued {:?} left completed {:?}, with {:?} running",
                        r.issued, r.after, r.running
                    ),
                );
            }
        }
        Ok(())
    }

    /// F3: after a reset no earlier raster id is held, and no id is issued
    /// twice.
    pub fn check_f3(&self) -> Result<(), Violation> {
        if self.rasters.len() != self.ids as usize {
            return violation_f(
                3,
                format!(
                    "{} ids issued, the next is {}",
                    self.ids,
                    self.rasters.len()
                ),
            );
        }
        let before = self.resets.last().map_or(0, |r| r.ids as usize);
        if let Some(id) = self.rasters[..before].iter().position(Option::is_some) {
            return violation_f(3, format!("raster {id} held after a reset"));
        }
        Ok(())
    }

    /// F4: a value is lost from the failure on, and stays so after a
    /// reset.
    pub fn check_f4(&self) -> Result<(), Violation> {
        let failed = self.frozen.map(|completed| (completed, self.issued()));
        let resets = self.resets.iter().map(|r| (r.completed, r.issued));
        for (completed, issued) in resets.chain(failed) {
            let mut lost = (completed.get() + 1..=issued.get()).map(TimelineValue::new);
            if let Some(v) = lost.find(|&v| !self.is_lost(v)) {
                return violation_f(4, format!("{v:?} not lost, of {completed:?} to {issued:?}"));
            }
        }
        Ok(())
    }
}

// ---- Early flushes (design/019, step f1) ----

impl Model {
    /// One trigger (T1 or T2): the queue flushed in a command buffer of
    /// its own, not waited for, into early set k for the k-th early flush
    /// of the group, if the guard of design/019 section 2 holds; else
    /// deferred, and the rest of the group goes to the closing flush.
    ///
    /// The guard, after one poll (never a wait): the group has not
    /// deferred, k < [`EARLY_SETS`], set k is neither held nor busy past
    /// completed, and, for k = 0 only, a compaction due would wait for
    /// nothing; in a group of a begun frame that may not compact
    /// (design/025, section 2) a compaction due neither defers the flush
    /// nor is encoded by it. "Would wait" covers both of `encode_compaction`'s waits:
    /// the settling (the unlearned held rasters' and the pending
    /// releases' values) and the compaction's table. When made, the
    /// first flush of a group encodes the due compaction (settled or
    /// cancelled as a flush that is not early would), and every early
    /// flush writes early set k (logged as `Staging(STAGING_SETS + k)`),
    /// takes the queue into one command buffer, and records its
    /// [`EarlyRecord`].
    ///
    /// # Panics
    ///
    /// On an empty queue, or at a command buffer that finished in error.
    pub fn early_flush(&mut self) -> Early {
        let flushed = self.try_early_flush();
        self.or_panic(flushed)
    }

    /// [`Self::early_flush`], a failed command buffer an error.
    ///
    /// # Panics
    ///
    /// On an empty queue.
    pub fn try_early_flush(&mut self) -> Result<Early, Error> {
        assert!(
            !self.queue.is_empty(),
            "internal error: an early flush with nothing queued"
        );
        self.begin();
        let tally = self.timeline.waits();
        let completed = self.poll_logged()?;
        let k = self.group_made;
        let set_free = k < EARLY_SETS
            && !self.early_held[k]
            && self.early_sets[k].is_none_or(|b| b <= completed);
        let compact = self.render_may_compact();
        if self.group_deferred || !set_free || (compact && self.compaction_would_wait(completed)) {
            self.group_deferred = true;
            return Ok(Early::Deferred);
        }
        let mut encoded = Encoded {
            early: Some(k),
            ..Encoded::default()
        };
        if compact {
            encoded.compacts = self.encode_compaction()?;
        }
        self.events.push(Event::Write {
            what: Guarded::Staging(STAGING_SETS + k),
            busy_until: self.early_sets[k],
            completed: self.timeline.completed(),
        });
        let value = self.commit(encoded);
        self.group_made += 1;
        self.early_records.push(EarlyRecord {
            k,
            value,
            tally_waits: self.timeline.waits() - tally,
        });
        Ok(Early::Made(value))
    }

    /// Whether a compaction is due and encoding it now would wait, at
    /// `completed`: for the settling (design/014 Q2 (a), as
    /// `encode_compaction` computes it) or for the compaction's table.
    fn compaction_would_wait(&self, completed: TimelineValue) -> bool {
        if !self.compact_pending {
            return false;
        }
        let layout_at = self.layout_at;
        let held = self.slots.iter().filter_map(|s| match *s {
            SlotState::Held {
                ready_at,
                learned: false,
                ..
            } => Some(ready_at.max(layout_at)),
            _ => None,
        });
        let pending = self.pending.iter().map(|p| p.ready_at.max(layout_at));
        let settle = held.chain(pending).max().is_some_and(|v| v > completed);
        settle || self.table.is_some_and(|b| b > completed)
    }

    /// Holds early set `k` busy (or lets it go), for a test of the
    /// deferral without a race.
    ///
    /// # Panics
    ///
    /// If `k` is not below [`EARLY_SETS`].
    pub fn hold_early_set(&mut self, k: usize, held: bool) {
        self.begin();
        self.early_held[k] = held;
    }

    /// The early flushes made, oldest first.
    pub fn early_records(&self) -> &[EarlyRecord] {
        &self.early_records
    }

    /// The compactions encoded, oldest first.
    pub fn compaction_records(&self) -> &[CompactionRecord] {
        &self.compaction_records
    }
}

// ---- A slot a frame (design/025, step f1) ----

/// The most sets of tables in a frame slot (design/025, section 3): a
/// render of a begun frame beyond them reuses the frame's own oldest.
pub const FRAME_SETS: usize = 64;

/// The kinds of render call (design/025, "Terms").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderKind {
    /// `render_to_image`: not waited for, leaves a begun frame open, and
    /// does not write the target.
    Image,
    /// `render_in_place`: not waited for; a closing render.
    InPlace,
    /// `render`: waited for, with every frame slot; a closing render.
    Waited,
}

/// What a render call returned: its token's values, as the renderer's
/// `InPlace` holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// The render's value; `None` with no damaged tile.
    pub value: Option<TimelineValue>,
    /// The busy-until of each frame slot not complete (as last seen, with
    /// no further poll) when the call returned, but for the slot this
    /// render wrote, oldest first. Empty after [`RenderKind::Waited`]
    /// with a damaged tile.
    pub earlier: Vec<TimelineValue>,
}

/// A CPU write of one set of a frame slot: one for each render with a
/// damaged tile, in a begun frame or not. The same write is logged as
/// `Event::Write { what: Guarded::Frame(slot), .. }`, whose busy-until is
/// what the set was reclaimed for: the slot's for the first render of a
/// frame, the set's own for a reuse inside the frame, and `None` for any
/// other set, which the slot's reclaim freed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetWrite {
    /// The frame slot.
    pub slot: usize,
    /// The set in it: the render's place in its frame, modulo
    /// [`FRAME_SETS`].
    pub set: usize,
    /// The value of the render that wrote it.
    pub value: TimelineValue,
    /// The value of the render that wrote the set last before, kept
    /// across reclaims; `None` for a set never written.
    pub before: Option<TimelineValue>,
    /// Completed when written (I2: at least `before`).
    pub completed: TimelineValue,
}

/// A set reused inside a begun frame, past [`FRAME_SETS`] renders: one
/// wait made, blocked or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetReuse {
    /// The frame slot.
    pub slot: usize,
    /// The set reused: the frame's own oldest.
    pub set: usize,
    /// The value waited for: the frame's render that had written it.
    pub held: TimelineValue,
    /// The value of the render that reuses it.
    pub value: TimelineValue,
    /// Whether the wait blocked.
    pub blocked: bool,
}

/// The log of the begun frame (design/025, section 2, "Counters"), over
/// its render calls only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameWaits {
    /// The waits that blocked, of any cause: the slot's, a staging set's,
    /// a reused set's, a compaction's and a waited render's own.
    pub waits: u32,
    /// Of those, the ones to take the frame's slot: at most 1.
    pub slot_waits: u32,
    /// Of those, the ones for a staging set.
    pub set_waits: u32,
    /// The sets reused inside the frame ([`SetReuse`]).
    pub set_reuses: u32,
}

/// A begun frame, from [`Model::begin_frame`] to its close.
#[derive(Clone, Copy, Debug, Default)]
struct OpenFrame {
    /// Its slot, once a render with a damaged tile has taken one.
    slot: Option<usize>,
    /// Its renders with a damaged tile.
    renders: usize,
    /// Whether it has made a render call, of any kind: the frame's later
    /// groups may not compact.
    rendered: bool,
}

/// The set a render writes, freed for the CPU.
#[derive(Clone, Copy, Debug)]
struct TakenSet {
    slot: usize,
    set: usize,
    /// For a set reused inside the frame, the value waited for.
    reused: Option<TimelineValue>,
    /// Whether the wait for the slot, or for the reused set, blocked.
    blocked: bool,
    /// Completed when written.
    completed: TimelineValue,
}

impl Model {
    /// Opens a frame, abandoning one still open; never waits, commits
    /// nothing and takes no slot. Zeroes [`Self::frame_waits`].
    pub fn begin_frame(&mut self) {
        self.abandon_frame();
        self.open = Some(OpenFrame::default());
        self.frame_waits = FrameWaits::default();
    }

    /// Closes the open frame without a closing render: its slot stays
    /// busy until its last render, and is untouched if it committed none.
    /// With no frame open it does nothing. Never waits.
    pub fn abandon_frame(&mut self) {
        self.begin();
        self.open = None;
    }

    /// Whether a frame is open.
    pub fn frame_open(&self) -> bool {
        self.open.is_some()
    }

    /// A render call of `kind`, with a damaged tile or without. It polls
    /// once, takes its set, flushes the queue into its command buffer and
    /// commits, in [`Self::render`]'s order; `render(in_place, grow)` is
    /// this with a damaged tile and [`RenderKind::InPlace`] or
    /// [`RenderKind::Waited`].
    ///
    /// In a begun frame the first render with a damaged tile takes the
    /// slot; each later one takes the slot's next set and reclaims no
    /// slot; each sets the slot's busy-until at commit; a kind that is
    /// not `Image` closes the frame. Outside one it is a frame of one
    /// render. Without a damaged tile it takes no slot and no set, and
    /// its flush, if any, is a command buffer of its own; a closing one
    /// waits for nothing, [`RenderKind::Waited`] included.
    ///
    /// The set is taken before the flush, so a first render that waits
    /// both for its slot and in its flush has the slot's wait first. The
    /// renderer flushes first (design/025, section 1): which of the two
    /// waits blocks there, and is counted, this model does not show.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn render_as(&mut self, kind: RenderKind, damaged: bool, grow: bool) -> Rendered {
        let rendered = self.try_render_as(kind, damaged, grow);
        self.or_panic(rendered)
    }

    /// [`Self::render_as`], a failed command buffer an error.
    pub fn try_render_as(
        &mut self,
        kind: RenderKind,
        damaged: bool,
        grow: bool,
    ) -> Result<Rendered, Error> {
        self.begin();
        let blocking = self.timeline.blocking_waits();
        let completed = self.poll_logged()?;
        let compact = self.render_may_compact();
        let taken = damaged.then(|| self.take_set(completed)).transpose()?;
        let value = if let Some(taken) = taken {
            let encoded = self.encode_flush(grow, compact)?;
            let value = self.commit(encoded);
            self.close_group();
            self.record_set(taken, value);
            self.frames[taken.slot] = Some(value);
            if kind != RenderKind::Image {
                self.target = value;
            }
            if kind == RenderKind::Waited {
                self.wait_slots()?;
            }
            Some(value)
        } else {
            self.flush_alone(grow, compact)?;
            None
        };

        if let Some(frame) = &mut self.open {
            frame.rendered = true;
            if let Some(taken) = taken {
                frame.slot = Some(taken.slot);
                frame.renders += 1;
            }
            let staging: u64 = self
                .events
                .iter()
                .map(|e| match e {
                    Event::SetChoice { blocking_waits, .. } => *blocking_waits,
                    _ => 0,
                })
                .sum();
            let log = &mut self.frame_waits;
            log.waits += (self.timeline.blocking_waits() - blocking) as u32;
            log.slot_waits += u32::from(taken.is_some_and(|t| t.blocked && t.reused.is_none()));
            log.set_waits += staging as u32;
            log.set_reuses += u32::from(taken.is_some_and(|t| t.reused.is_some()));
            if kind != RenderKind::Image {
                self.open = None;
            }
        }

        let completed = self.timeline.completed();
        let mut earlier: Vec<TimelineValue> = (0..FRAME_SLOTS)
            .filter(|&i| taken.is_none_or(|t| t.slot != i))
            .filter_map(|i| self.frames[i])
            .filter(|&b| b > completed)
            .collect();
        earlier.sort_unstable();
        Ok(Rendered { value, earlier })
    }

    /// Frees the set the next render with a damaged tile writes, at
    /// `completed`. The first render of a frame, or one outside a frame,
    /// takes set 0 of the first free slot, else of the oldest after
    /// waiting for it. A later one takes the next set of the frame's
    /// slot, which that reclaim freed, or past [`FRAME_SETS`] renders the
    /// frame's own oldest set, after waiting for the render that wrote it.
    fn take_set(&mut self, completed: TimelineValue) -> Result<TakenSet, Error> {
        let open = self.open.unwrap_or_default();
        let (slot, set, reused, blocked) = match open.slot {
            Some(slot) => {
                let set = open.renders % FRAME_SETS;
                let reused = (open.renders >= FRAME_SETS).then(|| self.sets[slot][set]);
                (slot, set, reused, self.reclaim(slot, reused)?)
            }
            None => {
                let slot = (0..FRAME_SLOTS)
                    .find(|&i| self.frames[i].is_none_or(|b| b <= completed))
                    .unwrap_or_else(|| {
                        (0..FRAME_SLOTS)
                            .min_by_key(|&i| self.frames[i])
                            .expect("at least one frame slot")
                    });
                let blocked = self.reclaim(slot, self.frames[slot])?;
                self.frames[slot] = None;
                (slot, 0, None, blocked)
            }
        };
        Ok(TakenSet {
            slot,
            set,
            reused,
            blocked,
            completed: self.timeline.completed(),
        })
    }

    /// Records the write of `taken` by the render of `value`, and its
    /// reuse if it is one.
    fn record_set(&mut self, taken: TakenSet, value: TimelineValue) {
        let TakenSet {
            slot,
            set,
            reused,
            blocked,
            completed,
        } = taken;
        let sets = &mut self.sets[slot];
        let before = sets.get(set).copied();
        match before {
            Some(_) => sets[set] = value,
            None => sets.push(value),
        }
        self.set_writes.push(SetWrite {
            slot,
            set,
            value,
            before,
            completed,
        });
        if let Some(held) = reused {
            self.set_reuses.push(SetReuse {
                slot,
                set,
                held,
                value,
                blocked,
            });
        }
    }

    /// The renderer's `wait_all`: every frame slot waited for (one wait
    /// each, on its busy-until, oldest first) and freed. A frame that is
    /// open stays open, its next render taking the next set.
    ///
    /// # Panics
    ///
    /// At a command buffer that finished in error.
    pub fn wait_all(&mut self) {
        let waited = self.try_wait_all();
        self.or_panic(waited);
    }

    /// [`Self::wait_all`], a failed command buffer an error.
    pub fn try_wait_all(&mut self) -> Result<(), Error> {
        self.begin();
        self.timeline.check()?;
        self.wait_slots()
    }

    /// The log of the last frame begun: readable after its close, until
    /// the next [`Self::begin_frame`].
    pub fn frame_waits(&self) -> FrameWaits {
        self.frame_waits
    }

    /// The writes of a frame slot's sets, oldest first.
    pub fn set_writes(&self) -> &[SetWrite] {
        &self.set_writes
    }

    /// The sets reused inside a begun frame, oldest first.
    pub fn set_reuses(&self) -> &[SetReuse] {
        &self.set_reuses
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(n: u64) -> TimelineValue {
        TimelineValue::new(n)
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

    /// A model with raster 0 (size 10) held and learned, value 1 complete.
    fn one_held() -> (Model, RasterId) {
        let mut m = Model::new();
        let a = m.queue(10);
        assert_eq!(m.flush(false), Some(v(1)));
        (m, a)
    }

    /// The first render call of a begun frame ends its turn to compact
    /// also when it flushes nothing, with a damaged tile or without: a
    /// compaction due after it goes with the next frame's first render.
    ///
    /// Wrong model caught: the turn ended by the first render call that
    /// flushes.
    #[test]
    fn a_first_render_that_flushes_nothing_ends_the_turn() {
        for damaged in [true, false] {
            let (mut m, a) = one_held();
            m.begin_frame();
            m.render_as(RenderKind::Image, damaged, false);
            m.release(a).unwrap();
            assert!(m.compact_pending());
            m.render_as(RenderKind::Image, true, false);
            m.render(true, false);
            assert!(m.compact_pending() && m.compactions() == 0);
            assert_eq!(m.timeline().blocking_waits(), 1, "the flush's own");
            m.check().unwrap();
            m.begin_frame();
            m.render_as(RenderKind::Image, true, false);
            assert!(!m.compact_pending() && m.compactions() == 1);
            m.check().unwrap();
        }
    }

    /// `flush()`, and `raster_value` of a queued raster, in a begun frame:
    /// before its first render call they leave the frame its turn to
    /// compact; after it they still compact.
    ///
    /// Wrong models caught: the turn ended by a flush that is not a
    /// render's; such a flush held to the renders' rule.
    #[test]
    fn a_flush_in_a_begun_frame_compacts_and_keeps_the_turn() {
        for by_value in [false, true] {
            let flush = |m: &mut Model| {
                let b = m.queue(2);
                if by_value {
                    m.raster_value(b).unwrap();
                } else {
                    m.flush(false);
                }
            };
            let (mut m, a) = one_held();
            m.begin_frame();
            flush(&mut m);
            m.release(a).unwrap();
            assert!(m.compact_pending());
            m.render_as(RenderKind::Image, true, false);
            assert_eq!(m.compactions(), 1);
            m.check().unwrap();

            let (mut m, a) = one_held();
            m.begin_frame();
            m.render_as(RenderKind::Image, true, false);
            m.release(a).unwrap();
            assert!(m.compact_pending());
            flush(&mut m);
            assert_eq!(m.compactions(), 1);
            assert!(m.frame_open());
            m.check().unwrap();
        }
    }

    /// A waited closing render with no damaged tile closes the frame and
    /// waits for none of its images; `abandon_frame` with no frame open
    /// changes nothing.
    ///
    /// Wrong model caught: the images waited for at such a close.
    #[test]
    fn a_waited_close_without_damage_does_not_wait() {
        let mut m = Model::new();
        m.begin_frame();
        for _ in 0..2 {
            m.render_as(RenderKind::Image, true, false);
        }
        let closed = m.render_as(RenderKind::Waited, false, false);
        assert_eq!((closed.value, closed.earlier), (None, vec![v(2)]));
        assert!(!m.frame_open());
        m.abandon_frame();
        assert!(!m.frame_open());
        assert_eq!((m.issued(), m.timeline().waits()), (v(2), 0));
        assert_eq!(m.frames(), [Some(v(2)), None]);
        m.check().unwrap();
    }

    /// A clock that finishes nothing: `step` passes at each call.
    fn idle(step: Duration) -> impl FnMut(&mut ScriptedQueue) -> Duration {
        let mut now = Duration::ZERO;
        move |_| {
            now += step;
            now
        }
    }

    /// The first failure stays latched: polls and waits after it look at
    /// nothing, completed stays, and a value committed later is lost too.
    /// After the reset completed is issued, the lost values stay lost, and
    /// a later value is not.
    ///
    /// Wrong models caught: completed advanced past the failed command
    /// buffer; a second failure replacing the first; the lost ranges
    /// forgotten at the reset; a value of a later commit taken for lost.
    #[test]
    fn a_failure_is_latched_until_a_reset() {
        let mut t = Timeline::new(ScriptedQueue::new());
        let commit = |t: &mut Timeline<ScriptedQueue>| {
            let ticket = t.source_mut().ticket();
            t.commit(ticket)
        };
        for _ in 0..3 {
            commit(&mut t);
        }
        t.source_mut().finish(1).unwrap();
        t.source_mut().fail(2, "boom").unwrap();
        t.source_mut().fail(3, "bang").unwrap();
        assert_eq!(t.failure(), None);
        assert_eq!(t.try_poll(), Err(Error::GpuFailed));
        let failure = Failure {
            value: Some(v(2)),
            error: "boom".to_owned(),
        };
        assert_eq!(t.failure(), Some(&failure));
        assert_eq!(t.latch(None, "later".to_owned()), Error::GpuFailed);
        assert_eq!(t.failure(), Some(&failure), "the first is kept");
        assert_eq!(t.try_wait_until(v(1)), Err(Error::GpuFailed));
        assert_eq!(t.try_wait_until(v(9)), Err(Error::GpuFailed), "not issued");
        assert_eq!((t.completed(), t.waits()), (v(1), 0));
        assert_eq!(commit(&mut t), v(4));
        let lost =
            |t: &Timeline<ScriptedQueue>| (1..=5).map(|n| t.is_lost(v(n))).collect::<Vec<_>>();
        assert_eq!(lost(&t), [false, true, true, true, false]);

        assert_eq!(t.reset(), Err(Error::GpuFailed), "4 still runs");
        assert_eq!(t.failure(), Some(&failure));
        t.source_mut().finish(4).unwrap();
        assert_eq!(t.reset(), Ok(()));
        assert_eq!((t.failure(), t.completed()), (None, v(4)));
        assert_eq!(t.in_flight().count(), 0);
        assert_eq!(commit(&mut t), v(5));
        assert_eq!(lost(&t), [false, true, true, true, false]);
        assert!(t.try_wait_until(v(5)).unwrap());
        assert_eq!(t.reset(), Ok(()), "nothing latched");
        assert!(!t.is_lost(v(5)));
    }

    /// A failure of a command buffer without a value loses what is above
    /// completed, which may be nothing.
    #[test]
    fn a_failure_without_a_value_is_latched_too() {
        let mut t = Timeline::new(ScriptedQueue::new());
        assert_eq!(t.latch(None, "boom".to_owned()), Error::GpuFailed);
        assert_eq!(t.failure().and_then(|f| f.value), None);
        assert_eq!(t.try_poll(), Err(Error::GpuFailed));
        assert_eq!(t.reset(), Ok(()));
        assert_eq!((t.try_poll(), t.is_lost(v(0))), (Ok(v(0)), false));
    }

    /// A call without a `Result` panics with a poll's text where a poll met
    /// the failure, with a wait's where a wait did, or one that has no
    /// value; after a reset, a later failure has its own.
    ///
    /// Wrong model caught: the text of the failure before the reset.
    #[test]
    fn the_panic_text_says_what_met_the_failure() {
        let mut t = Timeline::new(ScriptedQueue::new());
        for n in 1..=2 {
            let ticket = t.source_mut().ticket();
            t.commit(ticket);
            t.source_mut().fail(n, "boom").unwrap();
        }
        let mut waited = t.clone();
        assert_eq!(t.try_poll(), Err(Error::GpuFailed));
        assert_eq!(t.panic_text(), format!("{POLL_FAILED}: boom"));
        t.reset().unwrap();
        let earlier = format!("{WAIT_FAILED}: lost to an earlier failure");
        assert_eq!(t.panic_text(), earlier);
        let _ = t.latch(None, "bang".to_owned());
        assert_eq!(t.panic_text(), format!("{WAIT_FAILED}: bang"));
        let _ = waited.latch(Some(v(1)), "boom".to_owned());
        assert_eq!(waited.panic_text(), format!("{WAIT_FAILED}: boom"));
    }

    /// The wait for the work in flight returns once it has finished, in
    /// error or not, looks once more at the limit, and past it changes
    /// nothing, so that a second call can succeed.
    ///
    /// Mutations checked: a wait past the limit (`elapsed > limit`); no
    /// look after the last sleep; a failure not reported at the limit.
    #[test]
    fn a_recovery_waits_up_to_the_limit() {
        let mut m = Model::new();
        m.queue(1);
        let a = m.render(true, false);
        let b = m.render(true, false);
        m.fail(a, "boom").unwrap();
        assert_eq!(m.try_poll(), Err(Error::GpuFailed));
        let before = m.clone();
        let half = RECOVER_LIMIT / 2;
        let (mut clock, mut calls) = (idle(half), 0);
        let counted = |q: &mut ScriptedQueue| {
            calls += 1;
            clock(q)
        };
        assert_eq!(m.recover(counted), Err(Error::GpuFailed));
        assert_eq!(calls, 2, "no wait past the limit");
        let waited = m.timeline.wait_finished(RECOVER_LIMIT, idle(half));
        assert_eq!(waited, Err(Error::GpuFailed));
        m.check().unwrap();
        assert_eq!(format!("{m:?}"), format!("{before:?}"));

        let mut now = Duration::ZERO;
        let finishing = |q: &mut ScriptedQueue| {
            now += half;
            if now >= RECOVER_LIMIT {
                q.finish(b.get()).unwrap();
            }
            now
        };
        assert_eq!(m.recover(finishing), Ok(()));
        m.check().unwrap();
        assert_eq!((m.completed(), m.failure()), (b, None));
        assert_eq!(m.recover(|_| unreachable!("nothing to wait for")), Ok(()));
        assert_eq!(m.resets().len(), 1);
    }

    /// Every operation met by a failure reports it and reads nothing; a
    /// release goes on. After the recovery the ids held are unknown, the
    /// next id is a new one, and the renderer renders.
    ///
    /// Wrong models caught: a pool learned after the failure; the ids
    /// starting again; a raster still held after the reset; the queue or
    /// the open frame kept.
    #[test]
    fn a_failed_model_reports_and_recovers() {
        let mut m = Model::new();
        let a = m.queue(10);
        let b = m.queue(4);
        let first = m.render(true, false);
        let c = m.queue(3);
        m.begin_frame();
        m.fail(first, "boom").unwrap();
        assert_eq!(m.release(a), Ok(()), "the failure seen here");
        m.check().unwrap();
        assert!(m.failure().is_some());
        assert_eq!(m.release(c), Ok(()), "a queued fill");
        let failed = Err(Error::GpuFailed);
        assert_eq!(m.raster_value(b), failed);
        assert_eq!(m.ready_at(b).map(|_| 0), failed);
        assert_eq!(m.try_queue(1).map(|_| 0), failed);
        assert_eq!(m.try_flush(false).map(|_| 0), failed);
        assert_eq!(m.try_wait_all().map(|()| 0), failed);
        for kind in [RenderKind::Image, RenderKind::InPlace, RenderKind::Waited] {
            for damaged in [true, false] {
                let rendered = m.try_render_as(kind, damaged, false);
                assert_eq!(rendered.map(|_| 0), failed, "{kind:?}");
                m.check().unwrap();
            }
        }
        assert_eq!(m.issued(), first, "nothing committed");

        m.recover(idle(RECOVER_LIMIT)).unwrap();
        m.check().unwrap();
        assert!(m.is_lost(first) && !m.frame_open());
        assert_eq!((m.queued_fills(), m.slots().len()), (0, 0));
        assert!(matches!(
            m.release(b),
            Err(Error::UnknownRaster { raster, .. }) if raster == b
        ));
        let d = m.queue(5);
        assert_eq!(d, RasterId(c.0 + 1));
        let next = m.render(false, false);
        assert_eq!(m.raster_value(d), Ok(5));
        assert!(next > first && !m.is_lost(next));
        m.check().unwrap();
    }

    /// A failure first seen at each place an operation waits, with a
    /// staging set, a compaction or a frame slot half taken, leaves a
    /// model that recovers.
    #[test]
    fn a_failure_at_any_value_recovers() {
        for failing in 1..=6 {
            let mut m = Model::new();
            let mut held = Vec::new();
            for n in 0..8u64 {
                if let Ok(id) = m.try_queue(n + 1) {
                    held.push(id);
                }
                if m.issued().get() >= failing {
                    // Refused once finished, by the operation before.
                    let _ = m.fail(v(failing), "boom");
                }
                let kind = match n % 3 {
                    0 => RenderKind::InPlace,
                    1 => RenderKind::Image,
                    _ => RenderKind::Waited,
                };
                let _ = m.try_render_as(kind, true, n == 4);
                m.check().unwrap();
                if n % 2 == 1
                    && let Some(id) = held.pop()
                {
                    m.release(id).unwrap();
                    m.check().unwrap();
                }
            }
            assert_eq!(m.try_flush(false).is_err(), m.failure().is_some());
            for value in m.unfinished() {
                m.finish(value).unwrap();
            }
            m.recover(idle(RECOVER_LIMIT)).unwrap();
            m.check().unwrap();
            let id = m.queue(7);
            assert_eq!(m.raster_value(id), Ok(7));
            m.check().unwrap();
        }
    }
}
