// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The S2 measurement harness: the counters of `spinext/COUNTERS.md` and
//! the test kit's workload statistics over multi-app recordings, written
//! to `spinext/reports/s2-data/`.
//!
//! ```text
//! cargo run --release -p spinext-cpu --example measure
//! ```
//!
//! Every recording is the multi-app desktop (seed 1, three windows,
//! density 1, Noto Sans from the pinned corpus) at 1280 × 800, made at
//! each text granularity; [`recordings`] lists them. A last one is a
//! single static frame at 3840 × 2160. Each is measured at tile sizes 4,
//! 8 and 16 by `measure/harness.rs`, which also checks renders and
//! counter invariants and stops the program on the first failure. As soon
//! as both the glyph and the line granularity of a recording are
//! measured, the glyph renders are compared with the line's and both are
//! dropped: the differing pixels and the largest channel difference of
//! each frame go into the glyph rows, and the program stops if they are
//! larger than shared glyph edge pixels explain
//! (`harness::glyph_line_diffs()`). Then the line and paragraph
//! granularities of each recording must render identical bytes frame by
//! frame.
//!
//! All of this is done twice: for the desktop as it is, and for the
//! desktop with rounded windows ([`WINDOW_RADIUS`]), whose rows also have
//! the columns of `harness::clip_columns()`. Only when both pass are the
//! four files written: `frames.tsv` and `summary.tsv` for the first,
//! `clipped-frames.tsv` and `clipped-summary.tsv` for the second.
//! The files hold no times or paths; the wall-clock time goes to stderr.
//!
//! `cargo test` runs `measure/harness.rs` but not this file's own code
//! (the job pool and the glyph-against-line pairing). That code is
//! checked by running the program and comparing the two files it writes
//! byte for byte with the committed ones.

#[path = "measure/harness.rs"]
mod harness;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use spinext_core::{SurfaceSize, TileSize};
use spinext_testkit::corpus::FETCH_HINT;
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, Phase, Recording, TextSource, WindowKind, noto_sans,
};

use harness::{FrameRow, Measured};

/// A job's measurement with its recording's frame count and the
/// instances in its frame 0, or why it failed.
type JobResult = Result<(Measured, usize, usize), String>;

/// What the jobs have produced so far, under one lock.
struct Done {
    /// Each job's result once it has finished, by job index.
    jobs: Vec<Option<JobResult>>,
    /// Each recording's glyph-against-line comparison once it has been
    /// made, by recording index: `Err` names the frame that failed it.
    compared: Vec<Option<Result<(), String>>>,
}

/// The job index of recording `s` at granularity `g`: jobs are by
/// recording, then by granularity in `Granularity::ALL` order.
fn job_index(s: usize, g: Granularity) -> usize {
    let gi = Granularity::ALL
        .iter()
        .position(|&h| h == g)
        .expect("a granularity");
    s * Granularity::ALL.len() + gi
}

/// Compares the glyph renders of recording `s` with its line renders
/// (`harness::glyph_line_diffs()`) if both jobs have finished without
/// error and the comparison is not yet made, sets the glyph rows'
/// comparison columns, and drops both jobs' renders, so that only the
/// renders of recordings still waiting for their pair stay in memory.
fn compare_glyph_line(done: &mut Done, s: usize, name: &str) {
    if done.compared[s].is_some() {
        return;
    }
    let (gj, lj) = (
        job_index(s, Granularity::Glyph),
        job_index(s, Granularity::Line),
    );
    let Ok([Some(Ok(glyph)), Some(Ok(line))]) = done.jobs.get_disjoint_mut([gj, lj]) else {
        return;
    };
    let glyph_renders = std::mem::take(&mut glyph.0.renders);
    let line_renders = std::mem::take(&mut line.0.renders);
    let result = harness::glyph_line_diffs(name, &glyph_renders, &line_renders)
        .map(|diffs| harness::set_glyph_line_diffs(&mut glyph.0.rows, &diffs));
    done.compared[s] = Some(result);
}

/// The desktop's surface for the recordings.
const SIZE: SurfaceSize = SurfaceSize::new(1280, 800);
/// The surface of the static frame.
const LARGE: SurfaceSize = SurfaceSize::new(3840, 2160);
/// Frames per recording, the first being the state before any step.
const FRAMES: usize = 30;
/// The seed of every desktop.
const SEED: u64 = 1;
/// The corner radius of the rounded windows of the clipped data set, in
/// pixels: a typical desktop window's corner at 1×, about 10 to 12
/// pixels, as macOS and GNOME draw them.
const WINDOW_RADIUS: u32 = 12;

/// The two data sets: the desktop as it is, and with rounded windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    /// No group clips: `frames.tsv` and `summary.tsv`.
    Plain,
    /// Rounded windows of radius [`WINDOW_RADIUS`]: `clipped-frames.tsv`
    /// and `clipped-summary.tsv`, with the clip columns.
    Rounded,
}

impl Variant {
    /// The window radius the variant gives the desktop.
    fn radius(self) -> Option<u32> {
        match self {
            Self::Plain => None,
            Self::Rounded => Some(WINDOW_RADIUS),
        }
    }

    /// The prefix of the variant's file names.
    fn prefix(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Rounded => "clipped-",
        }
    }
}

fn granularity_name(g: Granularity) -> &'static str {
    match g {
        Granularity::Glyph => "glyph",
        Granularity::Line => "line",
        Granularity::Paragraph => "paragraph",
    }
}

/// Consecutive frames of one phase list, each a list of interactions,
/// merged into phases.
fn phases(frames: &[Vec<Interaction>]) -> Vec<Phase> {
    let mut out: Vec<Phase> = Vec::new();
    for f in frames {
        match out.last_mut() {
            Some(p) if &p.interactions == f => p.frames += 1,
            _ => out.push(Phase {
                interactions: f.clone(),
                frames: 1,
            }),
        }
    }
    out
}

/// A recording: its name, its surface, and its steps as a function of the
/// desktop's windows (document, list).
struct Spec {
    name: &'static str,
    size: SurfaceSize,
    steps: fn(usize, usize) -> Vec<Vec<Interaction>>,
}

fn every_step(f: impl Fn(usize) -> Vec<Interaction>) -> Vec<Vec<Interaction>> {
    (1..FRAMES).map(f).collect()
}

/// The recordings, in the order of the files.
fn recordings() -> Vec<Spec> {
    use Interaction::*;
    vec![
        Spec {
            name: "idle",
            size: SIZE,
            // The cursor blinks every 8 frames and the clock ticks once.
            steps: |_, _| {
                every_step(|i| match i {
                    15 => vec![Clock],
                    i if i % 8 == 0 => vec![BlinkCursor],
                    _ => vec![Idle],
                })
            },
        },
        Spec {
            name: "typing",
            size: SIZE,
            steps: |doc, _| {
                every_step(|_| {
                    vec![Type {
                        window: doc,
                        chars: 1,
                    }]
                })
            },
        },
        Spec {
            name: "scroll",
            size: SIZE,
            steps: |doc, _| {
                every_step(|_| {
                    vec![Scroll {
                        window: doc,
                        pixels: 5,
                    }]
                })
            },
        },
        Spec {
            name: "scroll_eased",
            size: SIZE,
            steps: |doc, _| {
                vec![
                    vec![ScrollEased {
                        window: doc,
                        distance: 240,
                    }];
                    FRAMES - 1
                ]
            },
        },
        Spec {
            name: "scroll_fractional",
            size: SIZE,
            // The list: its icons and separators are shapes, which land at
            // fractional positions; a document's text stays on whole
            // pixels.
            steps: |_, list| {
                every_step(|_| {
                    vec![ScrollFractional {
                        window: list,
                        pixels: 2.25,
                    }]
                })
            },
        },
        Spec {
            name: "drag",
            size: SIZE,
            steps: |doc, _| {
                every_step(|_| {
                    vec![Drag {
                        window: doc,
                        dx: 3,
                        dy: 2,
                    }]
                })
            },
        },
        Spec {
            name: "fade",
            size: SIZE,
            steps: |doc, _| vec![vec![Fade { window: doc, to: 0 }]; FRAMES - 1],
        },
        Spec {
            name: "highlight",
            size: SIZE,
            steps: |_, list| every_step(|_| vec![Highlight { window: list }]),
        },
        Spec {
            name: "mixed",
            size: SIZE,
            // Typing in the document while the list scrolls; the cursor
            // blinks every 8 frames.
            steps: |doc, list| {
                every_step(|i| {
                    let mut v = vec![
                        Type {
                            window: doc,
                            chars: 1,
                        },
                        Scroll {
                            window: list,
                            pixels: 4,
                        },
                    ];
                    if i % 8 == 0 {
                        v.push(BlinkCursor);
                    }
                    v
                })
            },
        },
        Spec {
            name: "static_3840x2160",
            size: LARGE,
            steps: |_, _| Vec::new(),
        },
    ]
}

/// Records `spec` at granularity `g`, with the windows of `variant`.
fn record(spec: &Spec, g: Granularity, font: &Path, variant: Variant) -> Recording {
    let mut app = MultiApp::new(Config {
        size: spec.size,
        text: TextSource::Font(font.to_path_buf()),
        granularity: g,
        seed: SEED,
        ..Config::default()
    })
    .expect("Noto Sans loads");
    app.set_window_radius(variant.radius());
    let doc = app
        .window_of(WindowKind::Document)
        .expect("a document window");
    let list = app.window_of(WindowKind::List).expect("a list window");
    app.record(&phases(&(spec.steps)(doc, list)))
}

fn main() {
    let start = Instant::now();
    let Some(font) = noto_sans() else {
        eprintln!("measure: Noto Sans not found in the resvg corpus; {FETCH_HINT}");
        std::process::exit(1);
    };
    if cfg!(debug_assertions) {
        eprintln!("note: a debug build; run with --release");
    }
    let mut files = Vec::new();
    for variant in [Variant::Plain, Variant::Rounded] {
        let Some(out) = run(variant, &font, start) else {
            std::process::exit(1);
        };
        files.push((variant, out));
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reports/s2-data");
    std::fs::create_dir_all(&dir).expect("creates the data directory");
    for (variant, (rows, frames, summary)) in files {
        let p = variant.prefix();
        std::fs::write(dir.join(format!("{p}frames.tsv")), &frames).expect("writes frames");
        std::fs::write(dir.join(format!("{p}summary.tsv")), &summary).expect("writes summary");
        eprintln!(
            "measure: wrote {rows} frame rows ({} bytes) to {p}frames.tsv in {:.1} s",
            frames.len(),
            start.elapsed().as_secs_f64()
        );
    }
}

/// Measures every recording at every granularity with the windows of
/// `variant`, checks them, and returns the number of frame rows and the
/// text of the frames and summary files; `None`, after printing why, when
/// a check fails.
fn run(variant: Variant, font: &Path, start: Instant) -> Option<(usize, String, String)> {
    let specs = recordings();
    let jobs: Vec<(usize, Granularity)> = (0..specs.len())
        .flat_map(|s| Granularity::ALL.map(|g| (s, g)))
        .collect();
    let done = Mutex::new(Done {
        jobs: jobs.iter().map(|_| None).collect(),
        compared: specs.iter().map(|_| None).collect(),
    });
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads.min(jobs.len()) {
            scope.spawn(|| {
                loop {
                    let j = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(s, g)) = jobs.get(j) else { break };
                    let spec = &specs[s];
                    let rec = record(spec, g, font, variant);
                    let frames = rec.keys.len();
                    let instances = rec.keys[0].len();
                    // Glyph and line renders are kept for their comparison.
                    let keep = g != Granularity::Paragraph;
                    let (name, gran) = (spec.name, granularity_name(g));
                    let out = match variant {
                        Variant::Plain => harness::measure(name, gran, &rec, &TileSize::ALL, keep),
                        Variant::Rounded => {
                            harness::measure_with(name, gran, &rec, &TileSize::ALL, keep, true)
                        }
                    }
                    .map(|m| (m, frames, instances));
                    eprintln!(
                        "measure: {variant:?} {} {} done at {:.1} s",
                        spec.name,
                        granularity_name(g),
                        start.elapsed().as_secs_f64()
                    );
                    // The comparison runs under the lock on purpose: it is
                    // short against a job, and holding the lock makes the
                    // rule that each pair is compared once a matter of one
                    // check of `compared`.
                    let mut done = done.lock().expect("not poisoned");
                    done.jobs[j] = Some(out);
                    if g != Granularity::Paragraph {
                        compare_glyph_line(&mut done, s, spec.name);
                    }
                }
            });
        }
    });

    let mut rows: Vec<FrameRow> = Vec::new();
    let mut failed = false;
    let mut by_job = Vec::with_capacity(jobs.len());
    let Done {
        jobs: results,
        compared,
    } = done.into_inner().expect("not poisoned");
    for (j, slot) in results.into_iter().enumerate() {
        match slot.expect("job ran") {
            Ok(m) => by_job.push(Some(m)),
            Err(e) => {
                let (s, g) = jobs[j];
                eprintln!(
                    "measure: FAILED {variant:?} {} {}: {e}",
                    specs[s].name,
                    granularity_name(g)
                );
                failed = true;
                by_job.push(None);
            }
        }
    }
    if failed {
        return None;
    }
    let by_job: Vec<(Measured, usize, usize)> = by_job.into_iter().flatten().collect();

    for (s, spec) in specs.iter().enumerate() {
        let base = s * Granularity::ALL.len();
        let hashes: Vec<(&str, &[u64])> = [Granularity::Line, Granularity::Paragraph]
            .iter()
            .map(|&g| {
                (
                    granularity_name(g),
                    by_job[job_index(s, g)].0.render_hashes.as_slice(),
                )
            })
            .collect();
        if let Err(e) = harness::check_same_renders(spec.name, &hashes) {
            eprintln!("measure: FAILED {variant:?} {e}");
            failed = true;
        }
        let compared = compared[s]
            .as_ref()
            .expect("compared when both jobs finished");
        if let Err(e) = compared {
            eprintln!("measure: FAILED {variant:?} {e}");
            failed = true;
        }
        let of = |g: usize| &by_job[base + g];
        let counts: Vec<String> = Granularity::ALL
            .iter()
            .enumerate()
            .map(|(i, &g)| format!("{} {}", granularity_name(g), of(i).2))
            .collect();
        eprintln!(
            "measure: {variant:?} {}: {} frames, {}×{}, instances in frame 0: {}",
            spec.name,
            of(0).1,
            spec.size.width,
            spec.size.height,
            counts.join(", ")
        );
        for i in 0..Granularity::ALL.len() {
            rows.extend(of(i).0.rows.iter().cloned());
        }
    }
    if failed {
        return None;
    }

    // The plain data set goes through the functions that wrote it before
    // clips existed.
    let (mut frames, mut summary, summary_rows) = match variant {
        Variant::Plain => (
            harness::frames_header(),
            harness::summary_header(),
            harness::summarize(&rows),
        ),
        Variant::Rounded => (
            harness::frames_header_for(true),
            harness::summary_header_for(true),
            harness::summarize_for(&rows, true),
        ),
    };
    frames.push('\n');
    for row in &rows {
        frames.push_str(&harness::frame_line(row));
        frames.push('\n');
    }
    summary.push('\n');
    for row in summary_rows {
        summary.push_str(&harness::summary_line(&row));
        summary.push('\n');
    }
    Some((rows.len(), frames, summary))
}
