// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017's sizes without a readback, as its section "Sizes without
//! a readback" defines them, for step g0's counts (the experiment before
//! the build, item 2): a flattened path's figures (n, L_x, L_y and the
//! box of its stored points), the piece bound P, the tighter bound P' and
//! the item bound I under a placement's A, and the run count R, by the
//! brute force the design's "The experiment before the build" names and
//! by an exact angular sweep.
//!
//! Plain Rust on every host: a path is given as `FlatPath`'s stored
//! points and subpath ends (`spinext_core::FlatPath::points` and
//! `subpath_ends`), a placement as `Placed::a` (A00, A01, A10, A11).
//! Subpaths of fewer than two stored points are dropped, as R19b drops
//! them: they give no segment.
//!
//! **The sweep.** R(u) depends only on the signs of u·Δ_i, and with
//! u = (−v_y, v_x), u·Δ = v × Δ (the cross product v_x·Δ_y − v_y·Δ_x).
//! As v turns from just past (1, 0) through the upper half-plane to just
//! before (−1, 0), the sign of v × Δ_i flips once for each Δ_i with
//! Δ_y ≠ 0, where v is parallel to Δ_i; zero differences never have a
//! sign and are dropped once. R(−u) = R(u), so the open intervals of the
//! half-turn take every value R(u) takes away from the normals, and at a
//! normal R(u) is at most its value on either side (dropping a sign from
//! a cycle never adds a change). The sweep starts from the signs at
//! v = (1, ε) (the sign of Δ_y, or of −Δ_x when Δ_y is 0), counts the
//! changes of each subpath's cycle, then visits the directions of the
//! differences in angular order (compared by exact cross products in
//! i128), flipping every difference of one direction together and
//! updating the count from each flipped difference's two neighbours in
//! its cycle; R is the largest count seen. O(n log n) a path.

/// What the bounds need of a flattened path: design/017's figures n, L_x
/// and L_y, and the box of its stored points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    /// The stored segment count n (closing segments included).
    pub n: u64,
    /// L_x = Σ|Δq_x| over the stored segments, closing ones included.
    pub lx: u64,
    /// L_y = Σ|Δq_y|, likewise.
    pub ly: u64,
    /// The box of the stored points after the drop, (q_x min, q_x max,
    /// q_y min, q_y max); `None` when no subpath has two points.
    pub stored_box: Option<[i32; 4]>,
}

/// The subpaths of at least two stored points of a path given as its
/// points and subpath ends, in order.
///
/// # Panics
///
/// If an end exceeds `points.len()` or the ends decrease.
pub fn subpaths<'a>(
    points: &'a [[i32; 2]],
    ends: &'a [u32],
) -> impl Iterator<Item = &'a [[i32; 2]]> + 'a {
    let mut start = 0usize;
    ends.iter().filter_map(move |&end| {
        let end = end as usize;
        let sub = &points[start..end];
        start = end;
        (sub.len() >= 2).then_some(sub)
    })
}

/// The differences Δ_i = p_{(i+1) mod k} − p_i of a subpath's k points,
/// closing one last, exactly.
fn differences(sub: &[[i32; 2]]) -> impl Iterator<Item = [i64; 2]> + '_ {
    let k = sub.len();
    (0..k).map(move |i| {
        let (a, b) = (sub[i], sub[(i + 1) % k]);
        [
            i64::from(b[0]) - i64::from(a[0]),
            i64::from(b[1]) - i64::from(a[1]),
        ]
    })
}

/// The figures of a path given as its stored points and subpath ends.
pub fn figures(points: &[[i32; 2]], ends: &[u32]) -> Figures {
    let mut f = Figures::default();
    for sub in subpaths(points, ends) {
        f.n += sub.len() as u64;
        for d in differences(sub) {
            f.lx += d[0].unsigned_abs();
            f.ly += d[1].unsigned_abs();
        }
        for q in sub {
            let b = f.stored_box.get_or_insert([q[0], q[0], q[1], q[1]]);
            b[0] = b[0].min(q[0]);
            b[1] = b[1].max(q[0]);
            b[2] = b[2].min(q[1]);
            b[3] = b[3].max(q[1]);
        }
    }
    f
}

/// ⌈a / 2^s⌉ for a u128.
fn ceil_shift(a: u128, s: u32) -> u128 {
    a.div_ceil(1u128 << s)
}

/// The numerator the three bounds share: (|A00| + |A10|)·L_x +
/// (|A01| + |A11|)·L_y, exactly. Fits u128: each |A_ij| < 2^62 (G5) and
/// L_x, L_y < 2^51 (n ≤ 2^20 differences of at most 2^30).
pub fn numerator(f: &Figures, a: [i64; 4]) -> u128 {
    let col =
        |i: usize, j: usize| u128::from(a[i].unsigned_abs()) + u128::from(a[j].unsigned_abs());
    col(0, 2) * u128::from(f.lx) + col(1, 3) * u128::from(f.ly)
}

/// The piece bound P: ⌈numerator / 2^44⌉ + ⌈n/16⌉ + 3n.
pub fn piece_bound(f: &Figures, a: [i64; 4]) -> u128 {
    let n = u128::from(f.n);
    ceil_shift(numerator(f, a), 44) + n.div_ceil(16) + 3 * n
}

/// The item bound I: ⌈numerator / 2^47⌉ + ⌈n/128⌉ + ⌈9n/8⌉.
pub fn item_bound(f: &Figures, a: [i64; 4]) -> u128 {
    let n = u128::from(f.n);
    ceil_shift(numerator(f, a), 47) + n.div_ceil(128) + (9 * n).div_ceil(8)
}

/// The tighter piece bound P' from the path's run count `r`:
/// ⌈numerator / 2^44⌉ + n + ⌈(33/16)·R⌉.
pub fn tight_piece_bound(f: &Figures, a: [i64; 4], r: u64) -> u128 {
    let n = u128::from(f.n);
    ceil_shift(numerator(f, a), 44) + n + (33 * u128::from(r)).div_ceil(16)
}

/// The sign of an i128, as −1, 0 or 1.
fn sign(v: i128) -> i8 {
    v.signum() as i8
}

/// The adjacent pairs that differ in `signs` read as a cycle (last
/// followed by first): 0 for fewer than two signs.
fn cyclic_changes(signs: &[i8]) -> u64 {
    let m = signs.len();
    if m < 2 {
        return 0;
    }
    (0..m).filter(|&i| signs[i] != signs[(i + 1) % m]).count() as u64
}

/// R(u) of a path for a direction u, with each zero product u·Δ_j
/// broken by `tie`'s sign of Δ_j (0 drops it), as the design defines it:
/// per subpath, the signs of u·Δ_i with the zeros dropped, read as a
/// cycle, their adjacent pairs that differ; summed over the subpaths.
fn runs_at(subs: &[Vec<[i64; 2]>], u: [i64; 2], tie: impl Fn([i64; 2]) -> i8) -> u64 {
    let mut signs = Vec::new();
    subs.iter()
        .map(|diffs| {
            signs.clear();
            signs.extend(diffs.iter().filter_map(|&d| {
                let p = i128::from(u[0]) * i128::from(d[0]) + i128::from(u[1]) * i128::from(d[1]);
                let s = if p != 0 { sign(p) } else { tie(d) };
                (s != 0).then_some(s)
            }));
            cyclic_changes(&signs)
        })
        .sum()
}

/// R(u) of a path at the direction u exactly (zero products dropped).
pub fn runs_at_direction(points: &[[i32; 2]], ends: &[u32], u: [i64; 2]) -> u64 {
    let subs: Vec<Vec<[i64; 2]>> = subpaths(points, ends)
        .map(|s| differences(s).collect())
        .collect();
    runs_at(&subs, u, |_| 0)
}

/// R by brute force, as "The experiment before the build" defines it:
/// R(u) evaluated exactly at both sides of every nonzero Δ_i's normal
/// u = (−Δ_i,y, Δ_i,x), a side taken by breaking each zero product
/// u·Δ_j with the sign of ±Δ_i·Δ_j; the largest. 0 when every difference
/// is 0. O(n²) a path.
pub fn runs_brute(points: &[[i32; 2]], ends: &[u32]) -> u64 {
    let subs: Vec<Vec<[i64; 2]>> = subpaths(points, ends)
        .map(|s| differences(s).collect())
        .collect();
    let mut best = 0;
    for di in subs.iter().flatten().copied() {
        if di == [0, 0] {
            continue;
        }
        let u = [-di[1], di[0]];
        for side in [1i128, -1] {
            let tie = |d: [i64; 2]| {
                sign(
                    side * (i128::from(di[0]) * i128::from(d[0])
                        + i128::from(di[1]) * i128::from(d[1])),
                )
            };
            best = best.max(runs_at(&subs, u, tie));
        }
    }
    best
}

/// One nonzero difference in the sweep: its direction folded into the
/// upper half-plane (Δ, or −Δ when Δ_y < 0), and its neighbours in its
/// subpath's cycle of nonzero differences, as indices into the sweep's
/// arrays.
#[derive(Clone, Copy, Debug)]
struct Edge {
    dir: [i64; 2],
    prev: usize,
    next: usize,
}

/// R by the exact angular sweep the module describes; equal to
/// [`runs_brute`].
pub fn runs_sweep(points: &[[i32; 2]], ends: &[u32]) -> u64 {
    let mut edges: Vec<Edge> = Vec::new();
    let mut signs: Vec<i8> = Vec::new();
    for sub in subpaths(points, ends) {
        let first = edges.len();
        for d in differences(sub).filter(|&d| d != [0, 0]) {
            // The sign of v × Δ at v = (1, ε): that of Δ_y, or of −Δ_x.
            signs.push(if d[1] != 0 {
                d[1].signum() as i8
            } else {
                (-d[0]).signum() as i8
            });
            let dir = if d[1] < 0 { [-d[0], -d[1]] } else { d };
            edges.push(Edge {
                dir,
                prev: 0,
                next: 0,
            });
        }
        let m = edges.len() - first;
        for j in 0..m {
            edges[first + j].prev = first + (j + m - 1) % m;
            edges[first + j].next = first + (j + 1) % m;
        }
    }
    let differ = |s: &[i8], a: usize, b: usize| u64::from(s[a] != s[b]);
    let mut count: u64 = (0..edges.len())
        .map(|i| differ(&signs, i, edges[i].next))
        .sum();
    let mut best = count;
    // The directions met in (0, π): every edge whose Δ_y is not 0, in
    // angular order; equal directions are adjacent.
    let mut order: Vec<usize> = (0..edges.len()).filter(|&i| edges[i].dir[1] != 0).collect();
    // The sign of a × b. With every |Δ| at most 2^30 (stored points
    // within 2^29, flatten's bound) each product is below 2^60 and the
    // difference fits i64; past that, i128.
    let small = edges
        .iter()
        .all(|e| e.dir[0].abs() <= 1 << 30 && e.dir[1] <= 1 << 30);
    let cross = |a: [i64; 2], b: [i64; 2]| -> i128 {
        if small {
            i128::from(a[0] * b[1] - a[1] * b[0])
        } else {
            i128::from(a[0]) * i128::from(b[1]) - i128::from(a[1]) * i128::from(b[0])
        }
    };
    order.sort_unstable_by(|&a, &b| 0.cmp(&cross(edges[a].dir, edges[b].dir)));
    let mut k = 0;
    while k < order.len() {
        let dir = edges[order[k]].dir;
        while k < order.len() && cross(dir, edges[order[k]].dir) == 0 {
            let i = order[k];
            let Edge { prev, next, .. } = edges[i];
            let before = differ(&signs, prev, i) + differ(&signs, i, next);
            signs[i] = -signs[i];
            let after = differ(&signs, prev, i) + differ(&signs, i, next);
            count = count + after - before;
            k += 1;
        }
        best = best.max(count);
    }
    best
}

/// design/017 ("Tiger and Paris"): a bench unit's distinct whole fills,
/// flattened at its level, and their placements at its zoom views A and
/// B, as the second preparation places them. macOS only, as the scenes'
/// loader is.
#[cfg(target_os = "macos")]
#[derive(Clone, Debug)]
pub struct BenchFlatFills {
    /// The flattened paths.
    pub paths: Vec<spinext_core::FlatPath>,
    /// Per view: (path index, placement).
    pub views: [Vec<(usize, spinext_core::Placed)>; 2],
}

/// design/017: `unit`'s [`BenchFlatFills`], from the scenes' loader
/// (`flat_bench::load`): the distinct anchored paths of the fills its zoom
/// views A and B do not clip, flattened at the unit's level, and per view
/// each such fill placed as the second preparation places it (`place`
/// with the view's L and the fill's phase), in the builder's order. A
/// fill the second preparation leaves to the first is left out: a path
/// whose flattening fails (and with it the path), a placement `place`
/// refuses or rejects, or one `validate_placed` refuses.
///
/// # Errors
///
/// As the loader's: the unit is not a bench unit, or its scene cannot be
/// read or built.
#[cfg(target_os = "macos")]
pub fn bench_flat_fills(unit: &str) -> Result<BenchFlatFills, String> {
    use super::flat_bench::{flatten_paths, load, whole_fills};
    use spinext_core::flat::{validate_flat, validate_placed};
    let b = load(unit)?;
    let mut index = Vec::with_capacity(b.paths.len());
    let mut paths = Vec::new();
    for flat in flatten_paths(&b.paths, b.level) {
        let kept = flat
            .ok()
            .and_then(|f| validate_flat(&f).ok().map(|fig| (f, fig)));
        index.push(kept.map(|(f, fig)| {
            paths.push(f);
            (paths.len() - 1, fig)
        }));
    }
    let views = b.per_view.each_ref().map(|vf| {
        whole_fills(vf)
            .filter_map(|(flat, m, t)| {
                let (i, fig) = index[flat]?;
                let placed = spinext_core::place(&paths[i], m, t).ok()?;
                validate_placed(&fig, &placed).ok()?;
                Some((i, placed))
            })
            .collect()
    });
    Ok(BenchFlatFills { paths, views })
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): listed on each test.

    use super::*;

    /// The design's square: R = 2; at u = (1, 0) the cycle +, − gives 2
    /// changes (1 without the wrap).
    /// Mutation run: `cyclic_changes` counting only i + 1 < m (no wrap):
    /// R by both methods was 1 and the test failed; restored.
    #[test]
    fn the_designs_square_has_two_runs() {
        let pts = [[0, 0], [10, 0], [10, 10], [0, 10]];
        let ends = [4];
        assert_eq!(runs_at_direction(&pts, &ends, [1, 0]), 2);
        assert_eq!(runs_at_direction(&pts, &ends, [1, 1]), 2);
        assert_eq!(runs_brute(&pts, &ends), 2);
        assert_eq!(runs_sweep(&pts, &ends), 2);
        let f = figures(&pts, &ends);
        assert_eq!(
            f,
            Figures {
                n: 4,
                lx: 20,
                ly: 20,
                stored_box: Some([0, 10, 0, 10]),
            }
        );
    }

    /// A one-point subpath is dropped from n, L and the box; an empty
    /// path has every figure and bound 0.
    /// Mutation run: `subpaths` keeping subpaths of one point
    /// (`sub.len() >= 1`): n was 3 and the test failed; restored.
    #[test]
    fn single_points_are_dropped() {
        let pts = [[100, 100], [0, 0], [5, 0]];
        let f = figures(&pts, &[1, 3]);
        assert_eq!(f.n, 2);
        assert_eq!((f.lx, f.ly), (10, 0));
        assert_eq!(f.stored_box, Some([0, 5, 0, 0]));
        let e = figures(&[], &[]);
        assert_eq!(e, Figures::default());
        let a = [1 << 40, 3, -5, 1 << 41];
        assert_eq!(piece_bound(&e, a), 0);
        assert_eq!(tight_piece_bound(&e, a, 0), 0);
        assert_eq!(item_bound(&e, a), 0);
        assert_eq!(runs_sweep(&[], &[]), 0);
        assert_eq!(runs_brute(&[], &[]), 0);
    }

    /// A single short segment there and back (two stored points, so two
    /// segments) under A = 2^39·diag(1, 1) (one stored unit a subpixel):
    /// from (10, 10) to (40, 40) it crosses the line 32 of each axis, so
    /// each segment has at most 1 + 1 + 1 = 3 pieces (contributions of
    /// R26; here 2, as it meets both lines in one point) and 1 item: at
    /// most 6 pieces, and 2 items, in all. By hand: numerator = 2^39·60 + 2^39·60, ⌈/2^44⌉ = 4,
    /// ⌈/2^47⌉ = 1; P = 4 + 1 + 6 = 11; I = 1 + 1 + 3 = 5; R = 2, so
    /// P' = 4 + 2 + ⌈66/16⌉ = 11. Each bounds the actual counts.
    /// Mutation run: `piece_bound` with `2 * n` in place of `3 * n`: P was
    /// 9 and the test failed; restored.
    #[test]
    fn a_short_segment_crossing_one_line_of_each_axis() {
        let pts = [[10, 10], [40, 40]];
        let ends = [2];
        let f = figures(&pts, &ends);
        assert_eq!((f.n, f.lx, f.ly), (2, 60, 60));
        let a = [1 << 39, 0, 0, 1 << 39];
        assert_eq!(numerator(&f, a), 120u128 << 39);
        let r = runs_sweep(&pts, &ends);
        assert_eq!(r, 2);
        assert_eq!(runs_brute(&pts, &ends), 2);
        assert_eq!(piece_bound(&f, a), 11);
        assert_eq!(item_bound(&f, a), 5);
        assert_eq!(tight_piece_bound(&f, a, r), 11);
        let (pieces, items) = (6, 2);
        assert!(piece_bound(&f, a) >= pieces && tight_piece_bound(&f, a, r) >= pieces);
        assert!(item_bound(&f, a) >= items);
    }

    /// A long vertical segment there and back, 3200 stored units under
    /// A = 2^39·diag(1, 1): from y = 0 to y = 3200 it crosses the 99
    /// lines 32 to 3168 strictly, so 100 pieces each way, 200 in all, and
    /// 100 cells = ⌈100/8⌉ = 13 items each way, 26. By hand: numerator =
    /// 2^39·6400 = 2^44·200, so P = 200 + 1 + 6 = 207, I = 25 + 1 + 3 =
    /// 29, P' = 200 + 2 + 5 = 207 (R = 2). With A01 = 2^39 as well (each
    /// point moved right by its y), the length term is 400 for P and P'
    /// and 50 for I.
    /// Mutation run: `numerator` taking |A01| + |A10| for L_y's column
    /// (`col(1, 2)`): the sheared P was 207 and the test failed; restored.
    #[test]
    fn a_long_axis_parallel_segment() {
        let pts = [[0, 0], [0, 3200]];
        let ends = [2];
        let f = figures(&pts, &ends);
        assert_eq!((f.n, f.lx, f.ly), (2, 0, 6400));
        let a = [1 << 39, 0, 0, 1 << 39];
        let r = runs_sweep(&pts, &ends);
        assert_eq!(r, 2);
        assert_eq!(piece_bound(&f, a), 207);
        assert_eq!(item_bound(&f, a), 29);
        assert_eq!(tight_piece_bound(&f, a, r), 207);
        assert!(piece_bound(&f, a) >= 200 && item_bound(&f, a) >= 26);
        let horizontal = figures(&[[0, 0], [3200, 0]], &ends);
        assert_eq!((horizontal.lx, horizontal.ly), (6400, 0));
        // The sheared placement: X = x + y, Y = y.
        let s = [1 << 39, 1 << 39, 0, 1 << 39];
        assert_eq!(piece_bound(&f, s), 400 + 1 + 6);
        assert_eq!(item_bound(&f, s), 50 + 1 + 3);
        assert_eq!(tight_piece_bound(&f, s, r), 400 + 2 + 5);
    }

    /// A seeded polygon generator: up to `k` points per subpath, up to
    /// three subpaths, coordinates in a small range so that repeated
    /// points, zero-length and collinear (also antiparallel) segments are
    /// common; sometimes huge coordinates near R19b's 2^29.
    fn seeded(seed: u64) -> (Vec<[i32; 2]>, Vec<u32>) {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let (mut pts, mut ends) = (Vec::new(), Vec::new());
        let huge = next() % 5 == 0;
        for _ in 0..1 + next() % 3 {
            let k = next() % 12;
            for _ in 0..k {
                let c = |v: u64| {
                    if huge {
                        (v % 3) as i32 * (1 << 29) - (1 << 29)
                    } else {
                        (v % 7) as i32 - 3
                    }
                };
                if !pts.is_empty() && next() % 4 == 0 {
                    // A repeated point: a zero-length segment.
                    let p = *pts.last().unwrap();
                    pts.push(p);
                } else {
                    let (a, b) = (next(), next());
                    pts.push([c(a), c(b)]);
                }
            }
            ends.push(pts.len() as u32);
        }
        (pts, ends)
    }

    /// R by the sweep equals R by brute force on 20,000 seeded polygons
    /// with repeated points, zero-length and collinear segments, several
    /// subpaths and one-point subpaths; and on a zigzag, where R is near n.
    /// Mutation run: the sweep without grouping equal directions (the
    /// best taken after every single flip, `best = best.max(count)` moved
    /// inside the inner loop): the sweep exceeded the brute force on a
    /// seeded polygon and the test failed; restored.
    #[test]
    fn the_sweep_equals_the_brute_force_on_seeded_polygons() {
        let mut nonzero = 0;
        for seed in 0..20_000 {
            let (pts, ends) = seeded(seed);
            let (b, s) = (runs_brute(&pts, &ends), runs_sweep(&pts, &ends));
            assert_eq!(s, b, "seed {seed}: {pts:?} {ends:?}");
            nonzero += usize::from(b > 2);
        }
        assert!(nonzero > 1000, "{nonzero}");
        // A zigzag of 2m points, where R is near n.
        let m = 50;
        let mut zig: Vec<[i32; 2]> = (0..m).map(|i| [i * 10, (i % 2) * 10]).collect();
        zig.extend((0..m).rev().map(|i| [i * 10, (i % 2) * 10 + 100]));
        let r = runs_sweep(&zig, &[zig.len() as u32]);
        assert_eq!(r, runs_brute(&zig, &[zig.len() as u32]));
        assert!(r >= 2 * m as u64 - 4, "{r}");
    }
}
