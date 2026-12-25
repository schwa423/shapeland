// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the effects of the scene `cards` cost, as the demo tells it
//! (design/035, step c3): the player's report, the limits its owner sets, a
//! shadow left out for its size, the one place that ends or gives up a frame,
//! and the text. On `cpu`, and with `SPINEXT_REQUIRE_METAL=1` the times on
//! `metal`. Without a window; macOS only, as the scene is.

#![cfg(target_os = "macos")]

mod cards_common;

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use cards_common::{Desk, node, plan};
use shapeland_effects::{
    Amount, Charge, Conditions, Decisions, Entry, FrameCost, Limits, NodeCost, NodeId, NodeWork,
    PassSeconds, Reason, Refusal, SessionId, Short, Timed, Times, Verdict, decide,
};
use spinext_core::{Error, Frame, ImageId, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_effects::{
    BlurJob, CopyJob, CostError, CpuPasses, MetalPasses, PassLog, Passes, ShadowJob,
};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_timing::cards::cost::{Costed, Costs, Report, Timers};
use spinext_timing::cards::play::Player;
use spinext_timing::cards::show::Stop;

const SIZE: SurfaceSize = SurfaceSize::new(640, 400);
const ROOT: SessionId = SessionId(0);

/// The scene's nodes: fifteen shadows, the panel and the glass.
const SHADOWS: u64 = 15;
const PANEL: NodeId = NodeId(SHADOWS);
const GLASS: NodeId = NodeId(SHADOWS + 1);

/// The passes, whose next blur fails if it is told to. It passes on whose
/// the work is: the trait does nothing with that by itself, and the times
/// would then be of nobody.
struct Failing<'a> {
    inner: &'a mut dyn Passes,
    fails: &'a mut bool,
}

impl Passes for Failing<'_> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.inner.renderer()
    }

    fn start_node(&mut self, node: NodeId, is_backdrop: bool, decisions: &Decisions) {
        self.inner.start_node(node, is_backdrop, decisions);
    }

    fn end_node(&mut self) {
        self.inner.end_node();
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        self.inner.render_fragment(frame, input)
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        if std::mem::take(self.fails) {
            return Err(Error::InvalidLevel);
        }
        self.inner.blur(job)
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        self.inner.copy(jobs)
    }

    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
        self.inner.shadows(jobs)
    }

    fn release_scratch(&mut self) {
        self.inner.release_scratch();
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)
    }

    fn log(&self) -> PassLog {
        self.inner.log()
    }
}

/// Timers that note what they are told and tell what a test wrote down.
#[derive(Default)]
struct Script {
    /// The calls but for those that take.
    calls: Vec<String>,
    frame: u64,
    /// The times of the next frames as they end; pending without any.
    ended: VecDeque<Times>,
    /// The answers to the next calls that take; nothing without any.
    known: VecDeque<Result<Vec<FrameCost>, CostError>>,
}

impl Timers for Script {
    fn start_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.calls.push(format!("start {frame}"));
    }

    fn end_frame(&mut self, work: Vec<NodeWork>) -> Option<FrameCost> {
        self.calls.push(format!("end {}", self.frame));
        Some(FrameCost {
            frame: self.frame,
            work,
            times: self.ended.pop_front().unwrap_or(Times::Pending),
        })
    }

    fn give_up_frame(&mut self) {
        self.calls.push(format!("give up {}", self.frame));
    }

    fn take_costs(&mut self) -> Result<Vec<FrameCost>, CostError> {
        self.known.pop_front().unwrap_or(Ok(Vec::new()))
    }
}

/// The scene on `cpu`, by scripted timers.
struct OnCpu {
    r: CpuRenderer,
    passes: CpuPasses,
    timers: Script,
    player: Player,
    target: Target,
    fails: bool,
}

impl OnCpu {
    fn new() -> Self {
        let mut r = CpuRenderer::new();
        let mut passes = CpuPasses::new();
        let player = Player::with_glass(&mut passes.on(&mut r), SIZE).unwrap();
        Self {
            r,
            passes,
            timers: Script::default(),
            player,
            target: Target::new(SIZE),
            fails: false,
        }
    }

    fn draw(&mut self, stop: Stop, f: u64) -> Result<(), String> {
        let on = &mut Failing {
            inner: &mut self.passes.on(&mut self.r),
            fails: &mut self.fails,
        };
        self.player
            .draw_shown(on, f, stop, TileSize::T16, &mut self.target)
    }

    /// As the demo does after a frame that failed.
    fn start_over(&mut self) {
        self.player.redraw();
        let on = &mut self.passes.on(&mut self.r);
        self.player.drop_kept_on(on).unwrap();
    }

    /// Draws a frame, and gives its report.
    fn report_of(&mut self, stop: Stop, f: u64) -> Report {
        self.draw(stop, f).unwrap();
        self.player.report().expect("a report is kept").clone()
    }

    fn close(mut self) {
        self.player
            .close_on(&mut self.passes.on(&mut self.r))
            .unwrap();
    }
}

impl Costed for OnCpu {
    fn timers(&mut self) -> Option<&mut dyn Timers> {
        Some(&mut self.timers)
    }

    fn report(&self) -> Option<&Report> {
        self.player.report()
    }
}

fn charge(decisions: &Decisions, node: NodeId) -> Charge {
    let mut of = decisions.charges.iter().filter(|c| c.node == node);
    let cost = of.next().expect("a charge for every node");
    assert!(of.next().is_none(), "{node:?} is charged twice");
    assert_eq!(cost.session, ROOT);
    cost.charge
}

/// The first frame makes all that it is charged, the same again nothing at
/// the same charge, and a frame of the scene's play, of the shadows, the
/// images whose keys are others than before. Each thing drawn is in the work
/// once.
///
/// Catches: shadows left out of the work; a shadow's bytes told in every
/// frame, or never; work told as the charge; the glass or the panel left out.
#[test]
fn a_report_has_the_work_beside_the_charge() {
    let mut s = OnCpu::new();
    s.player.keep_report(true);
    let first = s.report_of(Stop::Still, 0);
    let mut nodes: Vec<NodeId> = first.work.iter().map(|w| w.node).collect();
    nodes.sort();
    assert_eq!(nodes, (0..SHADOWS + 2).map(NodeId).collect::<Vec<_>>());
    for w in &first.work {
        let charge = charge(&first.decisions, w.node);
        assert_eq!((w.area, w.passes), (charge.area, charge.passes), "{w:?}");
        if w.node < PANEL {
            assert_eq!((w.area, w.passes, w.bytes), (0, 0, charge.images));
        } else {
            assert!(w.area > 0 && w.bytes >= charge.images, "{w:?}");
        }
        assert_eq!(w.session, ROOT);
    }

    let again = s.report_of(Stop::Still, 0);
    assert_eq!(again.decisions, first.decisions);
    assert_eq!(again.work.len(), first.work.len());
    for w in &again.work {
        assert_eq!((w.area, w.passes, w.bytes), (0, 0, 0), "{w:?}");
    }

    let kept = |s: &OnCpu| -> BTreeMap<NodeId, _> {
        let ids = (0..SHADOWS).map(NodeId);
        ids.map(|id| (id, s.player.shadows().kept(id).map(|k| k.key)))
            .collect()
    };
    let before = kept(&s);
    let played = s.report_of(Stop::OwnPlay, 5);
    let after = kept(&s);
    let mut made = 0;
    for w in played.work.iter().filter(|w| w.node < PANEL) {
        let is_made = before[&w.node] != after[&w.node];
        let images = charge(&played.decisions, w.node).images;
        assert_eq!(w.bytes, if is_made { images } else { 0 }, "{w:?}");
        made += u64::from(is_made);
    }
    assert!((1..SHADOWS).contains(&made), "{made} shadows made");
    s.close();
}

/// Nothing is kept unless it is asked for, nor once that ends; and nothing
/// of a frame that failed, though the one before had a report.
///
/// Catches: a report made for the timing blocks, which never ask; the costs
/// of the frame before told as those of one that failed.
#[test]
fn a_report_is_kept_only_if_asked_for() {
    let mut s = OnCpu::new();
    s.draw(Stop::FractionalSlide, 60).unwrap();
    assert_eq!(s.player.report(), None);
    s.player.keep_report(true);
    assert_eq!(s.player.report(), None, "no frame yet");
    s.report_of(Stop::FractionalSlide, 61);
    s.fails = true;
    assert!(s.draw(Stop::FractionalSlide, 62).is_err());
    assert!(!s.fails, "the blur was not tried");
    assert_eq!(s.player.report(), None, "it failed");
    s.start_over();
    s.report_of(Stop::FractionalSlide, 62);
    s.player.keep_report(false);
    assert_eq!(s.player.report(), None);
    s.draw(Stop::FractionalSlide, 63).unwrap();
    assert_eq!(s.player.report(), None);
    s.close();
}

/// Under a limit of passes one short of both panels' the glass, in front, is
/// served and the panel is not, by one pass; under one of area one pixel
/// short of the glass's, the glass is not. What is refused is told with its
/// charge and has no work. Without the limits both are back.
///
/// Catches: a limit that is not given to the decision, or one for the other;
/// a limit that stays once it is taken away.
#[test]
fn a_limit_leaves_out_what_does_not_fit() {
    let mut s = OnCpu::new();
    s.player.keep_report(true);
    let free = s.report_of(Stop::Still, 0);
    assert_eq!(free.decisions.refusals, []);
    let [panel, glass] = [PANEL, GLASS].map(|n| charge(&free.decisions, n));

    let limit = panel.passes + glass.passes - 1;
    s.player.set_limits(None, Some(limit));
    let passes = s.report_of(Stop::Still, 0);
    let refusal = |node, amount, needed| Refusal {
        node,
        session: ROOT,
        reason: Reason::Limit(amount),
        short: Some(Short {
            needed,
            left: needed - 1,
        }),
    };
    let want = refusal(PANEL, Amount::Passes, panel.passes);
    assert_eq!(passes.decisions.refusals, [want]);
    assert_eq!(passes.decisions.charges, free.decisions.charges);
    assert!(passes.work.iter().all(|w| w.node != PANEL));
    assert!(passes.work.iter().any(|w| w.node == GLASS));

    s.player.set_limits(Some(glass.area - 1), None);
    let area = s.report_of(Stop::Still, 0);
    let want = refusal(GLASS, Amount::Area, glass.area);
    assert!(area.decisions.refusals.contains(&want), "{area:?}");
    assert!(area.work.iter().all(|w| w.node != GLASS));

    s.player.set_limits(None, None);
    let free = s.report_of(Stop::Still, 0);
    assert_eq!(free.decisions.refusals, []);
    assert_eq!(free.work.len() as u64, SHADOWS + 2);
    s.close();
}

/// A shadow too long for any image is told of: left out for its size, with
/// its charge, though its bytes would fit. One like it that shows nothing is
/// not. The other shadow is drawn, and it alone has work.
///
/// Catches: a shadow missing without a word; one that is hidden listed; an
/// image asked for that no renderer can hold.
#[test]
fn a_shadow_too_long_for_an_image_is_listed() {
    let size = SurfaceSize::new(200, 160);
    let mut d = Desk::new(size, Limits::DEFAULT);
    let mut long = node(1);
    long.shadow.caster.size = [9000.0, 4.0];
    let mut hidden = long;
    hidden.node = NodeId(3);
    hidden.opacity = 0;
    let nodes = [long, node(2), hidden];
    let entries: Vec<Entry> = nodes.iter().filter_map(|n| d.shadows.entry(n)).collect();
    let conditions = Conditions {
        image_item: true,
        omits_effects: false,
    };
    let display = [size.width, size.height];
    let decisions = decide(ROOT, &entries, display, conditions, &Limits::DEFAULT);
    let left_out = Refusal {
        node: NodeId(1),
        session: ROOT,
        reason: Reason::Size,
        short: None,
    };
    assert_eq!(decisions.refusals, [left_out]);
    assert_eq!(decisions.nodes.len(), 2, "the hidden one has no verdict");
    assert!(decisions.nodes.contains(&(NodeId(2), Verdict::Drawn)));
    assert_eq!(charge(&decisions, NodeId(1)).images, plan(&long).bytes());

    let shown = d.show(&nodes, "a long one");
    let items: Vec<bool> = shown.items.iter().map(Option::is_some).collect();
    assert_eq!(items, [false, true, false]);
    let work = |bytes| NodeWork {
        node: NodeId(2),
        session: ROOT,
        area: 0,
        passes: 0,
        bytes,
    };
    let made = plan(&nodes[1]).bytes();
    assert_eq!(shown.work(&nodes, &decisions), [work(made)]);
    let shown = d.show(&nodes, "at rest");
    assert_eq!(shown.work(&nodes, &decisions), [work(0)]);
}

/// Every frame started is ended or given up, once and before the next: ended
/// if it was drawn, given up if its build failed, and given up as well if it
/// was built and its render or its present then failed. The text of a frame
/// that failed has no costs in it.
///
/// Catches: a way out that leaves the frame open; one that ends a frame that
/// is not on the screen because its report is there; the costs of the frame
/// before shown for one that failed; the error lost.
#[test]
fn a_frame_that_fails_is_given_up_wherever_it_does() {
    let mut s = OnCpu::new();
    s.player.keep_report(true);
    let mut costs = Costs::default();
    let slide = Stop::FractionalSlide;
    costs.frame(&mut s, |s| s.draw(slide, 60)).unwrap();
    assert!(costs.text().is_some());

    s.fails = true;
    let error = costs.frame(&mut s, |s| s.draw(slide, 61)).unwrap_err();
    assert!(error.contains("InvalidLevel"), "{error}");
    assert_eq!(costs.text(), None);
    s.start_over();

    let after = costs.frame(&mut s, |s| {
        s.draw(slide, 61)?;
        assert!(s.player.report().is_some(), "it was built");
        Err::<(), _>("present".to_string())
    });
    assert_eq!(after, Err("present".to_string()));
    assert_eq!(costs.text(), None);
    s.start_over();

    costs.frame(&mut s, |s| s.draw(slide, 62)).unwrap();
    assert!(costs.text().is_some());
    let calls = [
        "start 1",
        "end 1",
        "start 2",
        "give up 2",
        "start 3",
        "give up 3",
        "start 4",
        "end 4",
    ];
    assert_eq!(s.timers.calls, calls);
    s.close();
}

/// A report written down, by scripted timers.
struct Written {
    report: Report,
    timers: Script,
}

impl Costed for Written {
    fn timers(&mut self) -> Option<&mut dyn Timers> {
        Some(&mut self.timers)
    }

    fn report(&self) -> Option<&Report> {
        Some(&self.report)
    }
}

/// Two shadows, the panel, and the glass under a limit; the panel was made
/// and nothing else.
fn written() -> Written {
    let cost = |node, [area, passes, images, scratch]: [u64; 4]| NodeCost {
        node,
        session: ROOT,
        charge: Charge {
            area,
            passes,
            images,
            scratch,
        },
    };
    let work = |node, [area, passes, bytes]: [u64; 3]| NodeWork {
        node,
        session: ROOT,
        area,
        passes,
        bytes,
    };
    let refusal = |node, reason, short| Refusal {
        node,
        session: ROOT,
        reason,
        short,
    };
    let short = Short {
        needed: 2000,
        left: 1500,
    };
    Written {
        report: Report {
            decisions: Decisions {
                charges: vec![
                    cost(NodeId(3), [0, 0, 500_000, 0]),
                    cost(NodeId(4), [0, 0, 500_000, 0]),
                    cost(PANEL, [1000, 4, 1_000_000, 250_000]),
                    cost(GLASS, [2000, 5, 2_000_000, 750_000]),
                ],
                refusals: vec![
                    refusal(GLASS, Reason::Limit(Amount::Area), Some(short)),
                    refusal(NodeId(4), Reason::Size, None),
                ],
                ..Decisions::default()
            },
            work: vec![
                work(NodeId(3), [0, 0, 0]),
                work(PANEL, [1000, 4, 1_250_000]),
            ],
        },
        timers: Script::default(),
    }
}

/// The text of a frame, by hand. The scratch is the larger one, and once:
/// 0.5 + 0.5 + 1 + 2 + 0.75 = 4.75 MB. A panel's render and its blur are one
/// time, 0.32 + 0.43 = 0.75 ms, and the copies are one; the text says that
/// all are of the gpu time. What does not fit comes first.
///
/// Catches: the scratch charged twice; work taken for the charge; a time
/// named for the other panel, or left out; seconds for milliseconds; a text
/// that lets a reader add the times to the gpu time.
#[test]
fn the_text_of_a_frame() {
    let mut s = written();
    let (glass, panel, session) = (GLASS, PANEL, ROOT);
    let parts = [
        (Timed::Copies, 0.000_1),
        (
            Timed::SecondRender {
                node: glass,
                session,
            },
            0.000_21,
        ),
        (
            Timed::FragmentRender {
                node: panel,
                session,
            },
            0.000_32,
        ),
        (
            Timed::Blur {
                node: panel,
                session,
            },
            0.000_43,
        ),
        (Timed::Shadows, 0.000_05),
        (Timed::Copies, 0.000_1),
    ];
    let parts = parts.map(|(of, seconds)| PassSeconds { of, seconds });
    s.timers.ended.push_back(Times::Known(parts.to_vec()));
    let mut costs = Costs::default();
    costs.frame(&mut s, |_| Ok::<_, String>(())).unwrap();
    let want = "the frosted glass without its blur: needs 2000 px, 1500 left of the limit; \
                the shadow of card 4 left out: too large; \
                of the gpu time: copies of images 0.20 ms, the frosted glass 0.21 ms, \
                the blurred panel 0.75 ms, all shadows 0.05 ms; \
                made in this frame: 1000 px, 4 passes, 1.25 MB; \
                charged, drawn or not: 3000 px, 9 passes, 4.75 MB";
    assert_eq!(costs.text().as_deref(), Some(want));
}

/// Times come late and in any order: until the first come the text says so;
/// those of an older frame do not take the place of a later one's, and say
/// how old they are; that a frame's times are lost is told, with all that
/// comes behind it taken in the same call, unless and until a later frame's
/// times are there. Without timers the CPU made the effects.
///
/// Catches: a time shown for the wrong frame; an error that hides the frames
/// after it, stays for ever, stands beside a later frame's times, or fails
/// the frame drawn; times waited for; a good frame without timers told as
/// one that failed.
#[test]
fn times_come_when_they_come() {
    let mut s = written();
    let mut costs = Costs::default();
    let mut text = |s: &mut Written| {
        costs.frame(s, |_| Ok::<_, String>(())).unwrap();
        let text = costs.text().expect("a frame that was drawn");
        let (_, times) = text.split_once("too large; ").expect("the refusals");
        let (times, _) = times.split_once("; made in").expect("the work");
        times.to_string()
    };
    let known = |frame, milliseconds: f64| FrameCost {
        frame,
        work: Vec::new(),
        times: Times::Known(vec![PassSeconds {
            of: Timed::Shadows,
            seconds: milliseconds / 1e3,
        }]),
    };
    let lost = |frame, reason: &str| {
        Err(CostError {
            frame,
            reason: reason.into(),
        })
    };
    let unknown = "gpu time of the effects not known yet";
    assert_eq!(text(&mut s), unknown);
    // Frame 2 made nothing, and frame 1 is told after it.
    s.timers.ended.push_back(Times::Known(Vec::new()));
    s.timers.known.push_back(Ok(vec![known(1, 1.0)]));
    assert_eq!(text(&mut s), "of the gpu time: nothing for effects");
    // Frame 3 is not known yet, and is then lost.
    let before = "of the gpu time of the frame before: nothing for effects";
    assert_eq!(text(&mut s), before);
    s.timers.known.push_back(lost(3, "the driver's words"));
    let is_lost = "gpu time of the effects lost: the driver's words";
    assert_eq!(text(&mut s), is_lost);
    assert_eq!(text(&mut s), is_lost);
    // Frame 4 is lost and 5 is not, by one call each, in the title of 6.
    s.timers.known.push_back(lost(4, "again"));
    s.timers.known.push_back(Ok(vec![known(5, 5.0)]));
    let old = "of the gpu time of the frame before: all shadows 5.00 ms";
    assert_eq!(text(&mut s), old);
    let older = "of the gpu time 2 frames ago: all shadows 5.00 ms";
    assert_eq!(text(&mut s), older);
    // Frame 8 made nothing, and 7 is lost after that is told.
    s.timers.ended.push_back(Times::Known(Vec::new()));
    s.timers.known.push_back(lost(7, "too late to matter"));
    assert_eq!(text(&mut s), "of the gpu time: nothing for effects");

    let mut on_cpu = Costs::default();
    let mut s = Untimed(s.report);
    on_cpu.frame(&mut s, |_| Ok::<_, String>(())).unwrap();
    let text = on_cpu.text().expect("a frame that was drawn");
    assert!(
        text.contains("; effects made by the CPU; made in"),
        "{text}"
    );
}

/// A report without timers.
struct Untimed(Report);

impl Costed for Untimed {
    fn timers(&mut self) -> Option<&mut dyn Timers> {
        None
    }

    fn report(&self) -> Option<&Report> {
        Some(&self.0)
    }
}

/// The GPU's timers, and all that they told.
struct Tap {
    passes: MetalPasses,
    told: Vec<FrameCost>,
}

impl Timers for Tap {
    fn start_frame(&mut self, frame: u64) {
        self.passes.start_frame(frame);
    }

    fn end_frame(&mut self, work: Vec<NodeWork>) -> Option<FrameCost> {
        let ended = self.passes.end_frame(work);
        let known = ended.iter().filter(|c| c.times != Times::Pending);
        self.told.extend(known.cloned());
        ended
    }

    fn give_up_frame(&mut self) {
        self.passes.give_up_frame();
    }

    fn take_costs(&mut self) -> Result<Vec<FrameCost>, CostError> {
        let known = self.passes.take_costs().expect("no time is lost");
        self.told.extend(known.iter().cloned());
        Ok(known)
    }
}

/// The scene on `metal`, rendered in place as the demo does.
struct OnMetal {
    r: MetalRenderer,
    timers: Tap,
    player: Player,
    fails: bool,
    /// The renders of blurs' inputs whose times were taken.
    rendered: u64,
}

impl OnMetal {
    /// Draws a frame; the seconds that the title's gpu time is the sum of:
    /// of the renders of the blurs' inputs, of the passes, and of the frame's
    /// own render.
    fn draw(&mut self, f: u64) -> Result<[f64; 3], String> {
        let on = &mut Failing {
            inner: &mut self.timers.passes.on(&mut self.r),
            fails: &mut self.fails,
        };
        self.player.build_shown(on, f, Stop::OwnPlay)?;
        let frame = self.player.frame();
        let token = self.r.render_in_place(frame, TileSize::T16, &frame.damage);
        token.map_err(|e| format!("{e:?}"))?.wait();
        self.player.release(&mut self.r)?;
        let times = self.r.take_render_times();
        // Oldest first, and the frame's own is committed last. Nothing in a
        // time tells an image's render from the surface's, so they are held
        // to the count of the inputs rendered, those of a failed frame too.
        let (own, inputs) = times.split_last().expect("the frame's own render");
        let all = self.timers.passes.on(&mut self.r).log().fragment_renders;
        let before = std::mem::replace(&mut self.rendered, all);
        assert_eq!(inputs.len() as u64, all - before);
        let inputs = inputs.iter().map(|t| t.gpu_seconds).sum();
        let passes = self.timers.passes.take_times()?;
        let passes = passes.iter().map(|t| t.gpu_seconds).sum();
        Ok([inputs, passes, own.gpu_seconds])
    }

    fn drop_kept(&mut self) {
        self.player.redraw();
        let on = &mut self.timers.passes.on(&mut self.r);
        self.player.drop_kept_on(on).unwrap();
    }
}

impl Costed for OnMetal {
    fn timers(&mut self) -> Option<&mut dyn Timers> {
        Some(&mut self.timers)
    }

    fn report(&self) -> Option<&Report> {
        self.player.report()
    }
}

/// On `metal`, by passes that a wrapper passes on: the times told of a frame
/// are parts of the title's gpu time, that of the renders of the blurs'
/// inputs and that of the passes to the last, and none of the frame's own
/// render. In a frame that makes all, each panel has its render and its blur
/// by name, and the shadows one time. A frame whose blur fails is never told
/// of, nor is one that nobody asks about, and the next asked for has its own
/// times alone.
///
/// Catches: a time counted twice, or beside the gpu time; the wrapper's
/// silence about whose the work is; the times of a failed frame told with the
/// next one's.
#[test]
fn gpu_times_are_parts_of_the_gpu_time() {
    let name = "gpu_times_are_parts_of_the_gpu_time";
    if !std::env::var("SPINEXT_REQUIRE_METAL").is_ok_and(|v| v == "1") {
        eprintln!("SKIPPED: {name}: set SPINEXT_REQUIRE_METAL=1 to run it");
        return;
    }
    let mut r = MetalRenderer::new().expect("a Metal device");
    r.set_probe(false).unwrap();
    let mut passes = MetalPasses::new(&mut r).expect("the kernels compile");
    passes.set_timed(true);
    let mut player = Player::with_glass(&mut passes.on(&mut r), SIZE).unwrap();
    player.keep_report(true);
    let told = Vec::new();
    let mut s = OnMetal {
        r,
        timers: Tap { passes, told },
        player,
        fails: false,
        rendered: 0,
    };
    let mut costs = Costs::default();
    let first = costs.frame(&mut s, |s| s.draw(0)).unwrap();
    let second = costs.frame(&mut s, |s| s.draw(5)).unwrap();
    s.drop_kept();
    s.fails = true;
    assert!(costs.frame(&mut s, |s| s.draw(6)).is_err());
    assert!(!s.fails, "the blur was not tried");
    s.drop_kept();
    // Waits for what the failed frame left on the GPU, and takes its times.
    s.draw(7).unwrap();
    s.drop_kept();
    let fourth = costs.frame(&mut s, |s| s.draw(8)).unwrap();

    let start = Instant::now();
    while s.timers.told.len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(20), "times missing");
        std::thread::sleep(Duration::from_millis(1));
        s.timers.take_costs().unwrap();
    }
    let told = std::mem::take(&mut s.timers.told);
    let numbers: Vec<u64> = told.iter().map(|c| c.frame).collect();
    assert_eq!(numbers, [1, 2, 4]);
    for (cost, [inputs, passes, own]) in told.iter().zip([first, second, fourth]) {
        let Times::Known(times) = &cost.times else {
            panic!("told without its times: {cost:?}");
        };
        let is_render = |t: &&PassSeconds| {
            matches!(
                t.of,
                Timed::SecondRender { .. } | Timed::FragmentRender { .. }
            )
        };
        let renders: f64 = times.iter().filter(is_render).map(|t| t.seconds).sum();
        let all: f64 = times.iter().map(|t| t.seconds).sum();
        assert!((renders - inputs).abs() < 1e-9, "frame {}", cost.frame);
        assert!((all - inputs - passes).abs() < 1e-9, "frame {}", cost.frame);
        assert!(own > 0.0, "frame {}", cost.frame);
        if cost.frame == 2 {
            continue;
        }
        let session = ROOT;
        for of in [
            Timed::FragmentRender {
                node: PANEL,
                session,
            },
            Timed::Blur {
                node: PANEL,
                session,
            },
            Timed::SecondRender {
                node: GLASS,
                session,
            },
            Timed::Blur {
                node: GLASS,
                session,
            },
            Timed::Shadows,
        ] {
            let of_it = times.iter().filter(|t| t.of == of).count();
            assert_eq!(of_it, 1, "frame {}: {of:?}", cost.frame);
        }
    }
    let on = &mut s.timers.passes.on(&mut s.r);
    s.player.close_on(on).unwrap();
}
