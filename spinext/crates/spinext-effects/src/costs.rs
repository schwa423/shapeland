// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What frames cost (design/035, section 2), in the records of
//! `shapeland-effects`: what a frame made for each node, and the times of
//! its passes, which the GPU tells some frames later.

use std::collections::BTreeMap;

use shapeland_effects::{Decisions, NodeId, NodeWork, SessionId};

/// What a frame made for a node drawn with its effect. Its session is looked
/// up only if somebody asks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Remade {
    pub node: NodeId,
    /// Pixels of the input rendered.
    pub area: u64,
    /// The render, the halvings and the two directions; copies are apart.
    pub passes: u64,
    /// The bytes of the images that had to be created.
    pub bytes: u64,
}

/// `remade` with the sessions that `decisions` give.
///
/// # Panics
///
/// If `decisions` have no charge for one of the nodes.
pub(crate) fn work_of(remade: &[Remade], decisions: &Decisions) -> Vec<NodeWork> {
    let sessions = decisions.charges.iter().map(|c| (c.node, c.session));
    let sessions: BTreeMap<NodeId, SessionId> = sessions.collect();
    let work = |r: &Remade| NodeWork {
        node: r.node,
        session: *sessions
            .get(&r.node)
            .expect("decisions with a charge for every node drawn"),
        area: r.area,
        passes: r.passes,
        bytes: r.bytes,
    };
    remade.iter().map(work).collect()
}

// Only passes on a GPU are timed.
#[cfg(any(target_os = "macos", test))]
pub use timed::CostError;
#[cfg(any(target_os = "macos", test))]
pub(crate) use timed::{FrameTimers, Timer};

#[cfg(any(target_os = "macos", test))]
mod timed {
    use std::collections::VecDeque;
    use std::fmt;

    use shapeland_effects::{
        Decisions, FrameCost, NodeId, NodeWork, PassSeconds, SessionId, Timed, Times,
    };

    /// The GPU time of something that was committed.
    pub(crate) trait Timer {
        /// `None` until the GPU has finished it. Never waits. An error if it
        /// failed.
        fn seconds(&self) -> Result<Option<f64>, String>;
    }

    /// A frame that was told as pending and gets no times.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CostError {
        /// Its number, so that whoever waits for its times can stop: nothing
        /// more is told of it. Its work, told when it ended, stands.
        pub frame: u64,
        /// Why: the driver's text if the GPU failed it.
        pub reason: String,
    }

    impl fmt::Display for CostError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "no times of frame {}: {}", self.frame, self.reason)
        }
    }

    impl std::error::Error for CostError {}

    /// The timers of one frame in commit order. `None` for what nobody named.
    type Timers<T> = Vec<(Option<Timed>, T)>;

    /// The timers of the frames asked for, oldest first: of the one being
    /// made, and of those that are made and wait for the GPU. Without a frame
    /// asked for it holds nothing.
    ///
    /// Those that wait are not bounded: they go when [`Self::take`] tells of
    /// them. To let go of the oldest beyond some number would leave a frame
    /// that was told as pending without an end, unless that were told too,
    /// which nobody hears who does not take. A caller that takes now and then
    /// has but the few that the GPU has not finished.
    #[derive(Debug)]
    pub(crate) struct FrameTimers<T> {
        open: Option<OpenFrame<T>>,
        waiting: VecDeque<(FrameCost, Timers<T>)>,
    }

    /// The frame being made.
    #[derive(Debug)]
    pub(crate) struct OpenFrame<T> {
        frame: u64,
        /// What the renders and the blurs from here on are of.
        effect: Option<Effect>,
        timers: Timers<T>,
    }

    #[derive(Clone, Copy, Debug)]
    struct Effect {
        node: NodeId,
        session: SessionId,
        is_backdrop: bool,
    }

    impl<T> OpenFrame<T> {
        /// The renders and the blurs from here on are for `node`; for nobody
        /// if `decisions` do not say whose it is. That is no error here but
        /// when the times are taken: a frame is drawn no worse for it, and
        /// asking what it costs must not make it fail.
        pub fn start_node(&mut self, node: NodeId, is_backdrop: bool, decisions: &Decisions) {
            let charge = decisions.charges.iter().find(|c| c.node == node);
            self.effect = charge.map(|charge| Effect {
                node,
                session: charge.session,
                is_backdrop,
            });
        }

        /// The renders and the blurs from here on are for nobody.
        pub fn end_node(&mut self) {
            self.effect = None;
        }

        /// What a render is of.
        pub fn render(&self) -> Option<Timed> {
            self.effect.map(|effect| {
                let Effect { node, session, .. } = effect;
                if effect.is_backdrop {
                    Timed::SecondRender { node, session }
                } else {
                    Timed::FragmentRender { node, session }
                }
            })
        }

        /// What a blur is of.
        pub fn blur(&self) -> Option<Timed> {
            self.effect
                .map(|Effect { node, session, .. }| Timed::Blur { node, session })
        }

        /// Adds what was committed.
        pub fn add(&mut self, of: Option<Timed>, timer: T) {
            self.timers.push((of, timer));
        }
    }

    impl<T> Default for FrameTimers<T> {
        fn default() -> Self {
            Self {
                open: None,
                waiting: VecDeque::new(),
            }
        }
    }

    impl<T: Timer> FrameTimers<T> {
        /// What is committed from here on belongs to `frame`. One that was
        /// started and not ended is given up.
        pub fn start(&mut self, frame: u64) {
            self.open = Some(OpenFrame {
                frame,
                effect: None,
                timers: Vec::new(),
            });
        }

        /// Forgets the frame being made, if there is one, and lets go of
        /// what it holds.
        pub fn give_up(&mut self) {
            self.open = None;
        }

        /// The frame being made, if it was asked for.
        pub fn open(&mut self) -> Option<&mut OpenFrame<T>> {
            self.open.as_mut()
        }

        /// Ends the frame, which made `work`, and tells of it: with its times
        /// pending, or with none if nothing was committed for it.
        pub fn end(&mut self, work: Vec<NodeWork>) -> Option<FrameCost> {
            let OpenFrame { frame, timers, .. } = self.open.take()?;
            let times = if timers.is_empty() {
                Times::Known(Vec::new())
            } else {
                Times::Pending
            };
            let cost = FrameCost { frame, work, times };
            if !timers.is_empty() {
                self.waiting.push_back((cost.clone(), timers));
            }
            Some(cost)
        }

        /// The frames whose times have become known since the last call,
        /// oldest first, up to the first that has not finished. An error
        /// comes alone, and its frame is told no more.
        ///
        /// A frame does not overtake an unfinished one: the GPU finishes them
        /// in the order they were committed or nearly so, so there is hardly
        /// anything to gain, the caller would have to sort them, and each
        /// call would ask of every frame in flight. An error comes alone
        /// because a `Result` holds it or the frames: with it, those told in
        /// the same call would be lost, and they are told once only.
        pub fn take(&mut self) -> Result<Vec<FrameCost>, CostError> {
            let mut known = Vec::new();
            while let Some((_, timers)) = self.waiting.front() {
                let times = times(timers);
                match times {
                    Ok(None) => break,
                    Err(_) if !known.is_empty() => break,
                    Ok(Some(_)) | Err(_) => {}
                }
                let (cost, _) = self.waiting.pop_front().expect("the front one");
                let times = times.map_err(|reason| CostError {
                    frame: cost.frame,
                    reason,
                })?;
                known.extend(times.map(|times| FrameCost {
                    times: Times::Known(times),
                    ..cost
                }));
            }
            Ok(known)
        }
    }

    /// The times of a frame; `None` until all of it has finished. A time
    /// without a name is an error and not left out: the sum of the others
    /// would pass for the frame's.
    fn times<T: Timer>(timers: &[(Option<Timed>, T)]) -> Result<Option<Vec<PassSeconds>>, String> {
        let mut times = Vec::new();
        for (of, timer) in timers {
            let Some(seconds) = timer.seconds()? else {
                return Ok(None);
            };
            let of = of.ok_or("a render or a blur of no known node (Passes::start_node)")?;
            times.push(PassSeconds { of, seconds });
        }
        Ok(Some(times))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use shapeland_effects::{Charge, FrameCost, NodeCost, PassSeconds, Timed, Times};

    use super::*;

    /// A timer that a test sets: `None` is still running.
    #[derive(Clone, Debug)]
    struct Hand(Rc<Cell<Option<Result<f64, ()>>>>);

    impl Hand {
        fn new() -> Self {
            Self(Rc::new(Cell::new(None)))
        }

        fn set(&self, seconds: f64) {
            self.0.set(Some(Ok(seconds)));
        }
    }

    impl Timer for Hand {
        fn seconds(&self) -> Result<Option<f64>, String> {
            match self.0.get() {
                None => Ok(None),
                Some(Ok(seconds)) => Ok(Some(seconds)),
                Some(Err(())) => Err("failed".into()),
            }
        }
    }

    const PANEL: NodeId = NodeId(5);
    const BLUR: NodeId = NodeId(3);

    /// The panel is session 2's and the blur session 1's.
    fn decisions() -> Decisions {
        let cost = |node, session| NodeCost {
            node,
            session: SessionId(session),
            charge: Charge::default(),
        };
        Decisions {
            charges: vec![cost(BLUR, 1), cost(PANEL, 2)],
            ..Decisions::default()
        }
    }

    fn some_work() -> Vec<NodeWork> {
        let remade = Remade {
            node: PANEL,
            area: 7,
            passes: 4,
            bytes: 9,
        };
        work_of(&[remade], &decisions())
    }

    /// The figures stay with their node, and the session is the one it has
    /// in the decisions.
    ///
    /// Catches: figures exchanged; every node given the first session.
    #[test]
    fn work_names_the_nodes_session() {
        let want = NodeWork {
            node: PANEL,
            session: SessionId(2),
            area: 7,
            passes: 4,
            bytes: 9,
        };
        assert_eq!(some_work(), [want]);
    }

    /// Renders and blurs are named after the node started last, a render by
    /// what it reads; one time for a pass, in commit order. The frame is told
    /// of when it ends and once more when all of it has finished.
    ///
    /// Catches: a second render named a fragment's; a node named by the one
    /// before it; a frame told while a part of it runs; told twice with its
    /// times, or never with its work.
    #[test]
    fn a_frame_is_told_when_made_and_when_finished() {
        let mut timers = FrameTimers::default();
        let hands: Vec<Hand> = (0..5).map(|_| Hand::new()).collect();
        timers.start(41);
        let open = timers.open().expect("asked for");
        open.start_node(BLUR, false, &decisions());
        open.add(open.render(), hands[0].clone());
        open.add(open.blur(), hands[1].clone());
        open.start_node(PANEL, true, &decisions());
        open.add(open.render(), hands[2].clone());
        open.add(open.blur(), hands[3].clone());
        open.add(Some(Timed::Shadows), hands[4].clone());

        let made = timers.end(some_work()).expect("a frame was started");
        let pending = FrameCost {
            frame: 41,
            work: some_work(),
            times: Times::Pending,
        };
        assert_eq!(made, pending);
        // The last of them first.
        for (i, hand) in hands.iter().enumerate().rev() {
            assert_eq!(timers.take(), Ok(vec![]), "{i} runs");
            hand.set(i as f64);
        }
        let (node, session) = (BLUR, SessionId(1));
        let blur = [
            Timed::FragmentRender { node, session },
            Timed::Blur { node, session },
        ];
        let (node, session) = (PANEL, SessionId(2));
        let panel = [
            Timed::SecondRender { node, session },
            Timed::Blur { node, session },
        ];
        let all = blur.into_iter().chain(panel).chain([Timed::Shadows]);
        let times = all.zip(0..5).map(|(of, i)| PassSeconds {
            of,
            seconds: f64::from(i),
        });
        let known = FrameCost {
            times: Times::Known(times.collect()),
            ..pending
        };
        assert_eq!(timers.take(), Ok(vec![known]));
        assert_eq!(timers.take(), Ok(vec![]), "told once");
    }

    /// A frame that commits nothing is known at once, and one that is given
    /// up leaves nothing. Without a frame asked for there is none.
    ///
    /// Catches: a frame of hits that stays pending; the passes of a failed
    /// frame counted to the next one; a frame recorded that nobody asked for.
    #[test]
    fn frames_without_passes_and_frames_given_up() {
        let mut timers: FrameTimers<Hand> = FrameTimers::default();
        assert!(timers.open().is_none());
        assert_eq!(timers.end(some_work()), None);

        timers.start(1);
        let first = Hand::new();
        timers.open().unwrap().add(None, first.clone());
        timers.start(2);
        assert_eq!(Rc::strong_count(&first.0), 1, "given up by the next");
        let cost = timers.end(Vec::new()).unwrap();
        assert_eq!((cost.frame, cost.times), (2, Times::Known(Vec::new())));
        assert!(timers.open().is_none(), "ended");
        assert_eq!(timers.take(), Ok(vec![]));
    }

    /// A frame that is given up is let go of and never told of, and nothing
    /// is recorded after it, as before any was started. Those that wait stay,
    /// and the next one is recorded as ever.
    ///
    /// Catches: a frame that ended in an error and still collects the
    /// command buffers of those behind it; frames that wait lost with it.
    #[test]
    fn a_frame_given_up_keeps_nothing() {
        let mut timers = FrameTimers::default();
        let [waits, dropped, next] = [(); 3].map(|()| Hand::new());
        timers.give_up();
        timers.start(1);
        timers
            .open()
            .unwrap()
            .add(Some(Timed::Copies), waits.clone());
        timers.end(Vec::new()).unwrap();

        timers.start(2);
        timers
            .open()
            .unwrap()
            .add(Some(Timed::Copies), dropped.clone());
        assert_eq!(Rc::strong_count(&dropped.0), 2);
        timers.give_up();
        assert_eq!(Rc::strong_count(&dropped.0), 1);
        assert!(timers.open().is_none(), "nothing is recorded");
        assert_eq!(timers.end(Vec::new()), None);

        timers.start(3);
        timers
            .open()
            .unwrap()
            .add(Some(Timed::Shadows), next.clone());
        timers.end(Vec::new()).unwrap();
        [waits, next].iter().for_each(|hand| hand.set(1.0));
        let told: Vec<u64> = timers.take().unwrap().iter().map(|c| c.frame).collect();
        assert_eq!(told, [1, 3]);
    }

    /// What is asked for after a node was ended is nobody's.
    ///
    /// Catches: the node named last charged for what follows it.
    #[test]
    fn an_ended_node_names_nothing() {
        let mut timers: FrameTimers<Hand> = FrameTimers::default();
        timers.start(1);
        let open = timers.open().unwrap();
        open.start_node(BLUR, false, &decisions());
        assert!(open.render().is_some() && open.blur().is_some());
        open.end_node();
        assert_eq!((open.render(), open.blur()), (None, None));
    }

    /// Frames come in order. An error comes after the frames before it and
    /// before those behind it, and takes no other with it: a pass that
    /// failed, and one whose node nobody named.
    ///
    /// Catches: frames that had finished lost with an error; a frame that
    /// failed told of for ever; a time without a name left out.
    #[test]
    fn an_error_takes_no_other_frame_with_it() {
        let mut timers = FrameTimers::default();
        let hands: Vec<Hand> = (0..5).map(|_| Hand::new()).collect();
        for (frame, hand) in (0..).zip(&hands) {
            timers.start(frame);
            let open = timers.open().unwrap();
            // Frame 3's node is in no decision.
            let node = if frame == 3 { NodeId(77) } else { BLUR };
            open.start_node(node, false, &decisions());
            open.add(open.blur(), hand.clone());
            timers.end(Vec::new()).unwrap();
        }
        let frames = |told: Result<Vec<FrameCost>, CostError>| -> Vec<u64> {
            told.unwrap().iter().map(|cost| cost.frame).collect()
        };
        hands[1].0.set(Some(Err(())));
        for i in [0, 2, 3] {
            hands[i].set(1.0);
        }
        assert_eq!(frames(timers.take()), [0]);
        let failed = CostError {
            frame: 1,
            reason: "failed".into(),
        };
        assert_eq!(timers.take(), Err(failed));
        assert_eq!(frames(timers.take()), [2]);
        let nameless = timers.take().expect_err("nobody named it");
        assert_eq!(nameless.frame, 3, "{nameless}");
        assert_eq!(frames(timers.take()), Vec::<u64>::new(), "4 runs");
        hands[4].set(1.0);
        assert_eq!(frames(timers.take()), [4]);
    }
}
