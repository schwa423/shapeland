// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Judging a block by parts (D-166, amending D-45) on hand-made data, every
//! host: `spinext_timing::compare`'s "The drift rule", the table's last
//! column, and `compare --rejudge`.
//!
//! Every run of a build has the same value of a row here, so that the
//! bootstrap interval is a point, the ratio itself, and each expected
//! verdict follows from the two values by the arithmetic beside it. What a
//! spread interval does is `compare_rule.rs`'s and `compare.rs`'s subject;
//! those also keep the cases both rules agree on (a CPU-loop probe moved,
//! rows in no class).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use spinext_timing::compare::{
    BuildData, CompareCmd, CompareFile, CompareRecord, REJUDGED, ROW_CLOCKS, Verdict, compare_file,
    parse_compare_args, rejudge_dir, report_lines, summarize_dir,
};
use spinext_timing::tsv::{RunRecord, RunsFile, SampleRecord, SamplesFile};

/// A row: its name, A's value and B's.
type Row = (&'static str, f64, f64);

/// The GPU probe's row at two of the GPU's clock levels: 342 over 256 is
/// 1.34, which meets the rule.
const GPU_MOVED: Row = ("probe_after_gpu_us", 256.0, 342.0);
/// The CPU loop's row, 10% slower in B: meets the rule.
const CPU_MOVED: Row = ("probe_after_cpu_loop_us", 94.0, 103.4);
/// The CPU loop's row, the same in both builds.
const CPU_STILL: Row = ("probe_after_cpu_loop_us", 94.0, 94.0);

/// 16 runs a build of `blocks`' rows, one sample a run; a row named in
/// `few` (block, row) has B's run 16 left out.
fn builds(
    blocks: &[(&str, &[Row])],
    few: Option<(&str, &str)>,
) -> [(Vec<RunRecord>, Vec<SampleRecord>); 2] {
    [false, true].map(|b| {
        let runs = (1..=16).map(|run| RunRecord {
            run,
            build: "made-up".into(),
            flags: "command-line".into(),
            items: [("profile".to_string(), "v1".to_string())].into(),
        });
        let mut samples = Vec::new();
        for (block, rows) in blocks {
            for &(row, va, vb) in *rows {
                let n = if b && few == Some((*block, row)) {
                    15
                } else {
                    16
                };
                samples.extend((1..=n).map(|run| SampleRecord {
                    run,
                    block: (*block).into(),
                    row: row.into(),
                    value_us: Some(if b { vb } else { va }),
                    ..SampleRecord::default()
                }));
            }
        }
        (runs.collect(), samples)
    })
}

fn compared(blocks: &[(&str, &[Row])], few: Option<(&str, &str)>) -> CompareFile {
    let [(ra, sa), (rb, sb)] = builds(blocks, few);
    compare_file(
        BuildData {
            runs: &ra,
            samples: &sa,
        },
        BuildData {
            runs: &rb,
            samples: &sb,
        },
    )
}

fn find<'a>(file: &'a CompareFile, block: &str, row: &str) -> &'a CompareRecord {
    file.rows
        .iter()
        .find(|r| r.block == block && r.row == row)
        .unwrap_or_else(|| panic!("no row {block} :: {row}"))
}

/// The verdict of `block`'s `row` and that of the rule before D-166.
fn verdicts(file: &CompareFile, block: &str, row: &str) -> (Verdict, Verdict) {
    let r = find(file, block, row);
    (r.verdict, r.verdict_d45)
}

/// A block of which the GPU probe alone moved, its GPU time a frame 100 to
/// 130 µs: 30 µs of change.
const PARTS: &[Row] = &[
    GPU_MOVED,
    CPU_STILL,
    // The change over the median 0.03, the interval 1.10: from 1.07 up.
    ("frame_wall", 1000.0, 1100.0),
    // 0.90 widened by 0.03: up to 0.93.
    ("release_wall", 1000.0, 900.0),
    // 1.04 widened by 0.03: from 1.01 up, inside the band.
    ("prepare_wall", 1000.0, 1040.0),
    ("wait_wall", 1000.0, 1000.0),
    ("frame_cpu", 500.0, 550.0),
    ("prepare_cpu", 500.0, 500.0),
    // Wall time in spite of its name: 1.30 widened by 0.30.
    ("early_cpu", 100.0, 130.0),
    ("gpu_frame", 100.0, 130.0),
    ("sort", 50.0, 60.0),
    // A count, in no class.
    ("waits", 10.0, 20.0),
    // Under the near-zero floor, which comes before drift.
    ("render_wall", 0.5, 0.6),
];

/// Each class of row in a block of which only the GPU probe moved: CPU time
/// judged both ways, a wall row established where it clears the band by
/// more than the GPU's change and `drift` where it does not, GPU time and a
/// row in no class `drift`; the rule before D-166 calls each `drift`. The
/// rows the guards before drift take, and the probes, are as they were by
/// both rules.
///
/// Catches: a wall row judged by its plain interval (`prepare_wall`); a
/// class taken from the name's end (`early_cpu`); an unknown row judged
/// (`waits`); a wall row called not established (`wait_wall`).
#[test]
fn only_the_gpu_probe_moved() {
    use Verdict::{Drift, Established, NearZero, NotEstablished, Probe};
    let file = compared(&[("b", PARTS)], None);
    for (row, want) in [
        ("frame_wall", Established),
        ("release_wall", Established),
        ("prepare_wall", Drift),
        ("wait_wall", Drift),
        ("frame_cpu", Established),
        ("prepare_cpu", NotEstablished),
        ("early_cpu", Drift),
        ("gpu_frame", Drift),
        ("sort", Drift),
        ("waits", Drift),
    ] {
        assert_eq!(verdicts(&file, "b", row), (want, Drift), "{row}");
    }
    assert_eq!(verdicts(&file, "b", "render_wall"), (NearZero, NearZero));
    assert_eq!(verdicts(&file, "b", GPU_MOVED.0), (Probe, Probe));
}

/// Which probes decide: a wall probe alone judges by parts as the GPU's
/// does; the CPU loop's, alone or beside the GPU's, withholds every row,
/// and so does a probe of a name nobody has classed; with none moved both
/// rules judge alike.
///
/// Catches: `all` of the moved probes made `any`; the test made "not the
/// CPU loop".
#[test]
fn which_probe_moved_decides() {
    use Verdict::{Drift, Established};
    let rest: [Row; 3] = [
        ("frame_cpu", 500.0, 550.0),
        ("frame_wall", 1000.0, 1100.0),
        ("gpu_frame", 100.0, 100.0),
    ];
    let with = |probes: &[Row]| [probes, &rest].concat();
    let wall = with(&[("probe_before_wall_us", 350.0, 440.0), CPU_STILL]);
    let cpu = with(&[CPU_MOVED]);
    let both = with(&[GPU_MOVED, CPU_MOVED]);
    let unknown = with(&[GPU_MOVED, ("probe_after_memory_us", 10.0, 20.0)]);
    let still = with(&[CPU_STILL]);
    let file = compared(
        &[
            ("wall", &wall),
            ("cpu", &cpu),
            ("both", &both),
            ("unknown", &unknown),
            ("still", &still),
        ],
        None,
    );
    for (block, want) in [
        ("wall", (Established, Drift)),
        ("cpu", (Drift, Drift)),
        ("both", (Drift, Drift)),
        ("unknown", (Drift, Drift)),
        ("still", (Established, Established)),
    ] {
        for row in ["frame_cpu", "frame_wall"] {
            assert_eq!(verdicts(&file, block, row), want, "{block} :: {row}");
        }
    }
}

/// Which GPU row bounds a wall row, and over which median.
///
/// - `frame`: `gpu_frame` (30 µs of change) is taken though `gpu_cb_plain`
///   did not change: 1.04 less 0.03 is inside the band;
/// - `plain`: without `gpu_frame`, `gpu_cb_plain`: no change, 1.04 clears;
/// - `none`: no GPU row a frame, so a wall row twice as long stays
///   `drift`, while CPU time is judged;
/// - `few`: `gpu_frame` has 15 runs in B, so it bounds nothing, and
///   `gpu_cb_plain` is not taken in its place;
/// - `median`: 100 µs of change over A's 100 is 1, which takes 2.0 down to
///   1.0; over B's 200 it would be 0.5 and the row would clear.
///
/// Catches: the order of the GPU rows changed; a missing GPU row read as no
/// change; the widening over B's median.
#[test]
fn what_widens_a_wall_row() {
    use Verdict::{Drift, Established};
    let wall: Row = ("frame_wall", 1000.0, 1040.0);
    let same: Row = ("gpu_cb_plain", 90.0, 90.0);
    let file = compared(
        &[
            (
                "frame",
                &[GPU_MOVED, wall, same, ("gpu_frame", 100.0, 130.0)],
            ),
            ("plain", &[GPU_MOVED, wall, same]),
            (
                "none",
                &[
                    GPU_MOVED,
                    ("frame_wall", 1000.0, 2000.0),
                    ("frame_cpu", 500.0, 550.0),
                    ("gpu_flush", 10.0, 10.0),
                ],
            ),
            ("few", &[GPU_MOVED, wall, same, ("gpu_frame", 100.0, 100.0)]),
            (
                "median",
                &[
                    GPU_MOVED,
                    ("frame_wall", 100.0, 200.0),
                    ("gpu_frame", 500.0, 600.0),
                ],
            ),
        ],
        Some(("few", "gpu_frame")),
    );
    for (block, want) in [
        ("frame", Drift),
        ("plain", Established),
        ("none", Drift),
        ("few", Drift),
        ("median", Drift),
    ] {
        assert_eq!(
            verdicts(&file, block, "frame_wall"),
            (want, Drift),
            "{block}"
        );
    }
    assert_eq!(verdicts(&file, "none", "frame_cpu"), (Established, Drift));
}

/// No row is in two classes, or twice in one: the first found would hide
/// the other.
#[test]
fn each_row_has_one_clock() {
    let all: Vec<&str> = ROW_CLOCKS
        .iter()
        .flat_map(|(_, rows)| rows.iter().copied())
        .collect();
    let distinct: BTreeSet<&str> = all.iter().copied().collect();
    assert_eq!(distinct.len(), all.len());
}

/// The printed table: the rows judged by parts in a section of their own, a
/// wall row with what widened it, and among the established ones; the
/// others withheld as before. A table with none has no such section.
#[test]
fn the_printed_section() {
    let file = compared(&[("b", PARTS)], None);
    let lines = report_lines(&file);
    let at = lines
        .iter()
        .position(|l| l.starts_with("judged by parts"))
        .expect("the section");
    assert_eq!(
        lines[at..at + 5],
        [
            "judged by parts (D-166; the rule before it says drift): 4 rows, 3 established",
            "  established  ratio 1.1000 [1.1000, 1.1000] widened by 0.0300  b :: frame_wall",
            "  established  ratio 0.9000 [0.9000, 0.9000] widened by 0.0300  b :: release_wall",
            "  established  ratio 1.1000 [1.1000, 1.1000]  b :: frame_cpu",
            "  not established  ratio 1.0000 [1.0000, 1.0000]  b :: prepare_cpu",
        ]
    );
    assert!(lines[at + 5].starts_with("near zero"));
    assert_eq!(lines[0], "established: 3 rows");
    assert!(
        lines
            .iter()
            .any(|l| l == "  b: 6 rows withheld, 5 of them meeting the rule"),
        "{lines:?}"
    );

    let whole = compared(&[("b", &[CPU_MOVED, ("frame_cpu", 500.0, 550.0)])], None);
    let lines = report_lines(&whole);
    assert!(lines.iter().all(|l| !l.contains("judged by parts")));
}

/// `table` as a binary from before D-166 wrote it: without its last column.
fn before_d166(table: &str) -> String {
    let lines = table.lines().map(|l| match l.rsplit_once('\t') {
        Some((rest, _)) if !l.starts_with('#') => rest,
        _ => l,
    });
    lines.map(|l| format!("{l}\n")).collect()
}

fn text(file: &CompareFile) -> String {
    let mut bytes = Vec::new();
    file.write(&mut bytes).unwrap();
    String::from_utf8(bytes).unwrap()
}

/// The table keeps its columns and their order: the verdict is the 15th
/// field, the rule before D-166 the last. A table without the last column
/// is read, its `verdict_d45` its verdict.
#[test]
fn the_column_and_older_tables() {
    let file = compared(&[("b", PARTS)], None);
    let new = text(&file);
    assert_eq!(CompareFile::read(new.as_bytes()).unwrap(), file);
    let row = new
        .lines()
        .find(|l| l.starts_with("b\tframe_wall\t"))
        .unwrap();
    let fields: Vec<&str> = row.split('\t').collect();
    assert_eq!((fields.len(), fields[14]), (24, "established"));
    assert_eq!(fields[23], "drift");

    let old = before_d166(&new);
    let columns = old.lines().find(|l| !l.starts_with('#')).unwrap();
    assert!(columns.ends_with("\te_start_share_b"), "{columns}");
    let back = CompareFile::read(old.as_bytes()).unwrap();
    assert_eq!(back.rows.len(), file.rows.len());
    for (r, of) in back.rows.iter().zip(&file.rows) {
        assert_eq!((r.verdict, r.verdict_d45), (of.verdict, of.verdict));
    }
}

/// A directory under the system's, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-parts-test-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The runs and samples of [`PARTS`] in `dir`, as `compare`'s runs leave
/// them.
fn write_runs(dir: &Path) {
    for (side, (runs, samples)) in ["a", "b"].iter().zip(builds(&[("b", PARTS)], None)) {
        let d = dir.join(side);
        fs::create_dir_all(&d).unwrap();
        RunsFile {
            header: Vec::new(),
            runs,
        }
        .write(fs::File::create(d.join("runs.tsv")).unwrap())
        .unwrap();
        SamplesFile {
            header: Vec::new(),
            samples,
        }
        .write(fs::File::create(d.join("samples.tsv")).unwrap())
        .unwrap();
    }
}

/// Judging a directory again: refused before the comparison has a
/// `compare.tsv`; with one from before D-166, `--summarize` refuses and
/// `--rejudge` writes the new file with this rule's rows, `compare.tsv` the
/// same bytes after each; a second time it refuses and the file stays.
///
/// Catches: `--rejudge` writing `compare.tsv`; an old table's verdicts
/// replaced by `--summarize`; a new file overwritten.
#[test]
fn an_existing_directory_judged_again() {
    let t = TempDir::new("rejudge");
    let dir = t.0.as_path();
    write_runs(dir);
    let (table, again) = (dir.join("compare.tsv"), dir.join(REJUDGED));
    assert!(rejudge_dir(dir).unwrap_err().contains("not finished"));
    assert!(!again.exists());

    let file = summarize_dir(dir).unwrap();
    let old = before_d166(&fs::read_to_string(&table).unwrap());
    fs::write(&table, &old).unwrap();
    assert!(summarize_dir(dir).unwrap_err().contains("--rejudge"));
    assert_eq!(fs::read_to_string(&table).unwrap(), old);

    // Through the binary, for the option, its output and its exit status.
    let rejudge = || {
        Command::new(env!("CARGO_BIN_EXE_spinext-timing"))
            .args(["compare", "--rejudge"])
            .arg(dir)
            .output()
            .unwrap()
    };
    let o = rejudge();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out.starts_with("compare: samples match\n"), "{out}");
    assert!(out.contains("judged by parts"), "{out}");
    assert_eq!(fs::read_to_string(&table).unwrap(), old);
    let written = fs::read_to_string(&again).unwrap();
    let back = CompareFile::read(written.as_bytes()).unwrap();
    assert_eq!(back.rows, file.rows);
    assert!(back.header.iter().any(|(k, _)| k == "rejudged"));

    let o = rejudge();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&again).unwrap(), written);
    assert_eq!(fs::read_to_string(&table).unwrap(), old);
}

/// `--rejudge DIR`, first and alone.
#[test]
fn the_option() {
    let parse = |v: &[&str]| {
        let v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        parse_compare_args(&v)
    };
    assert_eq!(
        parse(&["--rejudge", "x/cmp"]),
        Ok(CompareCmd::Rejudge(PathBuf::from("x/cmp")))
    );
    for bad in [
        &["--rejudge"][..],
        &["--rejudge", "x", "y"],
        &["a", "b", "--out", "d", "--rejudge", "x"],
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
}
