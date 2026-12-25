// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bookkeeping of frames whose GPU times are awaited, against a model of
//! what design/035 says of them, with a GPU that a test plays. It is private
//! to the crate, and a real GPU gives no frame that fails, so its source is
//! taken in here (its own tests run a second time with it).

#[path = "../src/costs.rs"]
mod costs;

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

use costs::{FrameTimers, Timer};
use shapeland_effects::{
    Charge, Decisions, FrameCost, NodeCost, NodeId, NodeWork, PassSeconds, SessionId, Timed, Times,
};
use spinext_testkit::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Runs,
    Done(f64),
    Failed,
}

/// A command buffer that the test finishes. Its count of references tells
/// whether it is still kept.
#[derive(Clone, Debug)]
struct Hand(Rc<Cell<State>>);

impl Timer for Hand {
    fn seconds(&self) -> Result<Option<f64>, String> {
        match self.0.get() {
            State::Runs => Ok(None),
            State::Done(seconds) => Ok(Some(seconds)),
            State::Failed => Err("it failed".into()),
        }
    }
}

/// Nodes 0 to 5: the even ones session 1's, the odd ones session 2's.
fn session_of(node: NodeId) -> SessionId {
    SessionId(1 + node.0 % 2)
}

fn decisions() -> Decisions {
    let cost = |i| NodeCost {
        node: NodeId(i),
        session: session_of(NodeId(i)),
        charge: Charge::default(),
    };
    Decisions {
        charges: (0..6).map(cost).collect(),
        ..Decisions::default()
    }
}

/// A frame as the model has it.
struct Frame {
    number: u64,
    work: Vec<NodeWork>,
    made: Vec<(Timed, Hand)>,
}

impl Frame {
    fn has(&self, state: State) -> bool {
        self.made.iter().any(|(_, hand)| hand.0.get() == state)
    }

    fn cost(&self, times: Times) -> FrameCost {
        FrameCost {
            frame: self.number,
            work: self.work.clone(),
            times,
        }
    }

    /// Its times, all of it being done.
    fn times(&self) -> Times {
        let time = |(of, hand): &(Timed, Hand)| match hand.0.get() {
            State::Done(seconds) => PassSeconds { of: *of, seconds },
            other => panic!("{other:?}"),
        };
        Times::Known(self.made.iter().map(time).collect())
    }

    /// Finishes what still runs, with times that no other has.
    fn finish(&self, clock: &mut u32) {
        for (_, hand) in &self.made {
            if hand.0.get() == State::Runs {
                *clock += 1;
                hand.0.set(State::Done(f64::from(*clock)));
            }
        }
    }

    fn is_let_go(&self) -> bool {
        self.made.iter().all(|(_, h)| Rc::strong_count(&h.0) == 1)
    }
}

/// Adds a render, a blur, shadows or copies to the frame being made, and to
/// the model's under the name the design gives it.
fn make_one(rng: &mut Rng, timers: &mut FrameTimers<Hand>, frame: &mut Frame) {
    let node = NodeId(rng.below(6) as u64);
    let (session, is_backdrop) = (session_of(node), rng.below(2) == 0);
    let hand = Hand(Rc::new(Cell::new(State::Runs)));
    let open = timers.open().expect("a frame is being made");
    open.start_node(node, is_backdrop, &decisions());
    let (told, want) = match rng.below(4) {
        0 if is_backdrop => (open.render(), Timed::SecondRender { node, session }),
        0 => (open.render(), Timed::FragmentRender { node, session }),
        1 => (open.blur(), Timed::Blur { node, session }),
        2 => (Some(Timed::Shadows), Timed::Shadows),
        _ => (Some(Timed::Copies), Timed::Copies),
    };
    open.add(told, hand.clone());
    frame.made.push((want, hand));
}

/// One question for what has become known, held to the model: the frames at
/// the front of `waiting` that are done, up to the first that runs or failed;
/// a failed one alone, as an error. What is told of is let go.
fn take(timers: &mut FrameTimers<Hand>, waiting: &mut VecDeque<Frame>) {
    let mut want = Vec::new();
    let mut gone = Vec::new();
    while let Some(frame) = waiting.pop_front_if(|f| !f.has(State::Runs) && !f.has(State::Failed)) {
        want.push(frame.cost(frame.times()));
        gone.push(frame);
    }
    let fails = want.is_empty() && waiting.front().is_some_and(|f| f.has(State::Failed));
    if fails {
        gone.extend(waiting.pop_front());
        assert!(timers.take().is_err(), "the frame failed");
    } else {
        assert_eq!(timers.take(), Ok(want));
    }
    assert!(gone.iter().all(Frame::is_let_go), "told and still kept");
}

/// Frames are started, given up, ended, finished in any order, early or many
/// frames late, asked for often or seldom, and some fail. Each that was
/// ended is told of once with its work, and once more with its own times or
/// as an error, in the order they were ended; one given up is never told of.
/// Nothing is kept of a frame that was told of or given up.
///
/// Catches: a time under the number of the frame that was being made when it
/// became known; a frame overtaken by a later one; a frame lost behind one
/// that failed; what a frame given up had committed counted to the next; a
/// command buffer kept after its time was told.
#[test]
fn every_frame_gets_its_own_times_however_late() {
    // The most frames that waited together, for each seed.
    let mut queues = Vec::new();
    for seed in 1..=20 {
        let mut rng = Rng::new(seed);
        let mut timers = FrameTimers::default();
        let mut making: Option<Frame> = None;
        let mut waiting: VecDeque<Frame> = VecDeque::new();
        let (mut number, mut clock, mut longest) = (100, 0, 0);
        for _ in 0..600 {
            match rng.below(12) {
                0 | 1 => {
                    // Numbers are the caller's: here with gaps.
                    number += 1 + rng.below(3) as u64;
                    timers.start(number);
                    let next = Frame {
                        number,
                        work: Vec::new(),
                        made: Vec::new(),
                    };
                    if let Some(given_up) = making.replace(next) {
                        assert!(given_up.is_let_go(), "seed {seed}: given up and kept");
                    }
                }
                2..=5 => {
                    if let Some(frame) = &mut making {
                        make_one(&mut rng, &mut timers, frame);
                    }
                }
                6 | 7 => {
                    let node = NodeId(rng.below(6) as u64);
                    let work = vec![NodeWork {
                        node,
                        session: session_of(node),
                        area: number,
                        passes: 4,
                        bytes: 0,
                    }];
                    let told = timers.end(work.clone());
                    let Some(mut frame) = making.take() else {
                        assert_eq!(told, None, "seed {seed}: no frame was started");
                        continue;
                    };
                    frame.work = work;
                    if frame.made.is_empty() {
                        assert_eq!(told, Some(frame.cost(Times::Known(Vec::new()))));
                    } else {
                        assert_eq!(told, Some(frame.cost(Times::Pending)));
                        waiting.push_back(frame);
                        longest = longest.max(waiting.len());
                    }
                }
                8..=10 => {
                    if !waiting.is_empty() {
                        let frame = &waiting[rng.below(waiting.len())];
                        if rng.below(8) == 0 {
                            frame.made[0].1.0.set(State::Failed);
                        }
                        // The rest of it with it: whether an error waits for
                        // what else its frame has running is not said.
                        frame.finish(&mut clock);
                    }
                }
                _ => take(&mut timers, &mut waiting),
            }
        }
        waiting.iter().for_each(|frame| frame.finish(&mut clock));
        while !waiting.is_empty() {
            take(&mut timers, &mut waiting);
        }
        assert_eq!(timers.take(), Ok(Vec::new()), "seed {seed}: all is told");
        queues.push(longest);
    }
    // Of the mix and not of the timers. With hardly a frame behind another
    // the model would agree with timers that let one overtake, that lose the
    // frames behind a failed one, or that give a time to the wrong frame. A
    // single seed may be short of frames, so all are looked at together.
    let long = queues.iter().filter(|longest| **longest > 3).count();
    assert!(2 * long >= queues.len(), "few frames waited: {queues:?}");
}

/// A frame of which only the last part runs is not told of, however many
/// frames behind it are done; when it is done, all come at once and in order.
///
/// Catches: the first time of a frame taken for the whole of it; frames told
/// as they finish.
#[test]
fn a_late_frame_holds_back_those_behind_it() {
    let mut timers = FrameTimers::default();
    let mut waiting = VecDeque::new();
    let (mut rng, mut clock) = (Rng::new(35), 0);
    for number in 0..5 {
        let mut frame = Frame {
            number,
            work: Vec::new(),
            made: Vec::new(),
        };
        timers.start(number);
        (0..4).for_each(|_| make_one(&mut rng, &mut timers, &mut frame));
        timers.end(Vec::new()).expect("a frame was started");
        waiting.push_back(frame);
    }
    let late = waiting[0].made[3].1.clone();
    for frame in &waiting {
        frame.finish(&mut clock);
    }
    late.0.set(State::Runs);
    assert_eq!(timers.take(), Ok(Vec::new()));
    late.0.set(State::Done(0.5));
    drop(late);
    let told = waiting.iter().map(|f| f.number).collect::<Vec<u64>>();
    assert_eq!(told, [0, 1, 2, 3, 4]);
    take(&mut timers, &mut waiting);
    assert!(waiting.is_empty(), "all at once");
}
