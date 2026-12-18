// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Experiment x12b (design/012, "The experiment before the build", part
//! (b); D-56, D-57): the second preparation's per-point transform in
//! exact integers on the GPU, timed against a float kernel doing the same
//! job. Not part of the renderer and not a stable interface: the
//! renderer never compiles these kernels (`xform.metal`).
//!
//! On every host: the per-fill check of design/012 ("The transform
//! (exact, integers)"), which picks the shift k and the integers A and C
//! ([`fill_check`]); the per-point rule as `cpu` would run it
//! ([`transform_point`], [`cpu_transform`]); the seeded data the timing
//! block uses ([`seeded`]); and the block's check before timing
//! ([`check_outputs`]). On macOS: [`XformKernels`], both kernels on the
//! system's default device with buffers sized for one data set.
//!
//! # The data
//!
//! Seeded points over the full stored range (|q| up to 2^29), not Line's
//! own flattened points: the testkit gives Line's fills prepared (already
//! transformed to subpixels), not as paths on the second preparation's
//! grid. Fill j's class is j mod 6 ([`CLASS_K`]): classes 0 and 1 are
//! similarities (a rotation, and a reflection) of a path filling the
//! square |q| ≤ 2^29, with k = 39; classes 2 to 5 are strongly
//! anisotropic transforms (a rotation of a stretch by about 2^6) of a
//! thin diagonal path whose row sums reach the overflow bound, with k =
//! 38 and 37, and, with the path's origin moved far out (|x_o| about
//! 2^21.2 and 2^22.5 px), k = 36 and 35. Classes 0 to 3 stay within R17's
//! and R20's range; classes 4 and 5 do not: with the per-fill error bound
//! (‖M‖_F·h at most about 2^20.3 px), k = 36 or 35 needs a row sum above
//! 2^21 px, which only an origin beyond R17's 2^15 px reaches. The level
//! s is taken as ‖M‖_F, so its check holds.
//!
//! # The float kernel
//!
//! Stored points as two 32-bit floats (q as f32), per fill a 2x2 float
//! matrix (m_ij·2^e·32) and offset (x_o·32), two multiply-adds per
//! coordinate (`fma`), rounded to the nearest integer, ties to even
//! (`rint`). It is a speed reference only: it is checked to be within
//! [`SeededFill::float_tol`] subpixels of the integer rule.

use core::f64::consts::FRAC_1_SQRT_2;

/// The shift each class of fill is built for: fill j's class is j mod 6.
pub const CLASS_K: [u32; 6] = [39, 39, 38, 37, 36, 35];

/// The seed of the timing block's data.
pub const SEED: u64 = 0x0012_b5ee_d000_0001;

/// The largest stored coordinate's magnitude, 2^29.
pub const Q_MAX: i64 = 1 << 29;

/// Words of a fill's entry in either kernel's table: 8 (6 used, k, one
/// unused).
pub const TABLE_WORDS: usize = 8;

/// A fill's 2×2 part M (m00, m01, m10, m11) and translation t, pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// m00, m01, m10, m11.
    pub m: [f64; 4],
    /// t_x, t_y.
    pub t: [f64; 2],
}

/// What the second preparation's flattening records of a path that the
/// per-fill check reads: the origin o, the grid exponent e (g = 2^e), the
/// largest stored coordinates Q_x and Q_y, and the half-extent h.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathFigures {
    /// o_x, o_y, path units.
    pub o: [f64; 2],
    /// The grid's exponent e.
    pub e: i32,
    /// Q_x, Q_y: the largest |q_x| and |q_y|.
    pub q_max: [i64; 2],
    /// The half-extent h, path units.
    pub h: f64,
}

/// A fill's integers: A00, A01, A10, A11, C_x, C_y and the shift k.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntFill {
    /// A00, A01, A10, A11.
    pub a: [i64; 4],
    /// C_x, C_y.
    pub c: [i64; 2],
    /// The shift k, 35 to 39.
    pub k: u32,
}

/// Why [`fill_check`] refused a fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// M, t or the path's figures not finite.
    NotFinite,
    /// No k in 35..39 passes every condition.
    NoShift,
}

/// 2^j, exactly, for j in the normal range.
fn pow2(j: i32) -> f64 {
    assert!((-1022..=1023).contains(&j), "2^{j}");
    f64::from_bits(((1023 + j) as u64) << 52)
}

/// R20's rounding of an f64 to the nearest integer, ties toward +∞, as R20
/// states it (r = floor(v), f = v − r, r + 1 if f ≥ 1/2 else r); `None`
/// when not finite or the result is not below 2^63 in magnitude.
pub fn rnd(v: f64) -> Option<i64> {
    if !v.is_finite() {
        return None;
    }
    let r = v.floor();
    let f = v - r;
    let x = if f >= 0.5 { r + 1.0 } else { r };
    (x.abs() < pow2(63)).then_some(x as i64)
}

/// x_o and y_o as design/012 computes them (R18's order):
/// ((m00·o_x) + (m01·o_y)) + t_x, likewise row 1.
pub fn origin(p: &Placement, fig: &PathFigures) -> [f64; 2] {
    let m = p.m;
    [
        ((m[0] * fig.o[0]) + (m[1] * fig.o[1])) + p.t[0],
        ((m[2] * fig.o[0]) + (m[3] * fig.o[1])) + p.t[1],
    ]
}

/// The per-fill check of design/012 ("The transform (exact,
/// integers)"): for k = 39 down to 35 the first k for which every
/// condition holds; A_ij = rnd(m_ij·2^(e+5+k)) with |A_ij| < 2^62; C =
/// rnd(x_o·2^(5+k)); per row |A_i0|·Q_x + |A_i1|·Q_y + |C_i| + 2^(k−1) <
/// 2^63 in 128-bit integers; per row |m_i0·o_x| + |m_i1·o_y| + |t_i| ≤
/// 2^36 px; and the error bound ‖M‖_F·h·2^−28.5 + 2^(25−k) + 2^−(k+6) +
/// 2^−50·Σ ≤ 2^−8 px, Σ the larger row's sum above. R17's and R20's
/// range are not checked here (see the module).
pub fn fill_check(p: &Placement, fig: &PathFigures) -> Result<IntFill, Refused> {
    let finite = p.m.iter().chain(&p.t).chain(&fig.o).all(|v| v.is_finite()) && fig.h.is_finite();
    if !finite {
        return Err(Refused::NotFinite);
    }
    let m = p.m;
    let fro = ((m[0] * m[0]) + (m[1] * m[1]) + ((m[2] * m[2]) + (m[3] * m[3]))).sqrt();
    let xo = origin(p, fig);
    let sigma = [
        (m[0] * fig.o[0]).abs() + (m[1] * fig.o[1]).abs() + p.t[0].abs(),
        (m[2] * fig.o[0]).abs() + (m[3] * fig.o[1]).abs() + p.t[1].abs(),
    ];
    if sigma.iter().any(|&s| s > pow2(36)) {
        return Err(Refused::NoShift);
    }
    let sigma = sigma[0].max(sigma[1]);
    for k in (35..=39u32).rev() {
        let ki = k as i32;
        let Some(a) = m
            .iter()
            .map(|&v| rnd(v * pow2(fig.e + 5 + ki)).filter(|x| x.unsigned_abs() < 1 << 62))
            .collect::<Option<Vec<i64>>>()
        else {
            continue;
        };
        let (Some(cx), Some(cy)) = (rnd(xo[0] * pow2(5 + ki)), rnd(xo[1] * pow2(5 + ki))) else {
            continue;
        };
        let q = fig.q_max.map(|v| i128::from(v.abs()));
        let row = |a0: i64, a1: i64, c: i64| {
            i128::from(a0).abs() * q[0]
                + i128::from(a1).abs() * q[1]
                + i128::from(c).abs()
                + (1i128 << (k - 1))
        };
        if row(a[0], a[1], cx) >= 1i128 << 63 || row(a[2], a[3], cy) >= 1i128 << 63 {
            continue;
        }
        let err = fro * fig.h * pow2(-29) * core::f64::consts::SQRT_2
            + pow2(25 - ki)
            + pow2(-(ki + 6))
            + pow2(-50) * sigma;
        if err > pow2(-8) {
            continue;
        }
        return Ok(IntFill {
            a: [a[0], a[1], a[2], a[3]],
            c: [cx, cy],
            k,
        });
    }
    Err(Refused::NoShift)
}

/// The per-point rule as `cpu` runs it: S_x = (A00·q_x + A01·q_y) + C_x,
/// X = (S_x + 2^(k−1)) >> k (arithmetic: ⌊(S_x + 2^(k−1)) / 2^k⌋), likewise
/// Y, in signed 64-bit integers. The check that made `f` bounds every
/// intermediate below 2^63 for |q| within its Q.
pub fn transform_point(f: &IntFill, q: [i32; 2]) -> [i32; 2] {
    let (qx, qy) = (i64::from(q[0]), i64::from(q[1]));
    let k = f.k;
    let half = 1i64 << (k - 1);
    let sx = (f.a[0] * qx + f.a[1] * qy) + f.c[0];
    let sy = (f.a[2] * qx + f.a[3] * qy) + f.c[1];
    [((sx + half) >> k) as i32, ((sy + half) >> k) as i32]
}

/// A fill of the seeded data: its placement and path, its integers, its
/// float table and the float kernel's tolerance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeededFill {
    /// The class (fill index mod 6).
    pub class: usize,
    /// M and t.
    pub placement: Placement,
    /// The path's figures.
    pub figures: PathFigures,
    /// What [`fill_check`] gave.
    pub int: IntFill,
    /// The float kernel's m00, m01, m10, m11, c_x, c_y (subpixels per
    /// stored unit, subpixels).
    pub float: [f32; 6],
    /// The float kernel's tolerance, subpixels: 2 + ⌈32·W·2^−20⌉, W the
    /// larger row's |m_i0|·Q_x·g + |m_i1|·Q_y·g + |x_o| in pixels (f32
    /// carries 24 bits; about five roundings of terms whose magnitudes sum
    /// to at most 32·W subpixels, a margin of 3 over 5·2^−24).
    pub float_tol: u32,
}

/// One data set: per fill its tables, per point its stored point (as
/// integers and as floats) and its fill.
#[derive(Clone, Debug, PartialEq)]
pub struct XformData {
    /// The fills.
    pub fills: Vec<SeededFill>,
    /// The stored points q.
    pub q: Vec<[i32; 2]>,
    /// The stored points as floats.
    pub qf: Vec<[f32; 2]>,
    /// Each point's fill.
    pub fill_of: Vec<u32>,
}

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * pow2(-53)
    }
    /// Uniform in [−1, 1).
    fn signed(&mut self) -> f64 {
        2.0 * self.unit() - 1.0
    }
    /// Uniform in [−r, r], r < 2^62.
    fn int(&mut self, r: i64) -> i64 {
        (self.next() % (2 * r as u64 + 1)) as i64 - r
    }
}

/// The seeded data of `points` points over `fills` fills (each fill a
/// contiguous range of about `points / fills` points, at least 2), by the
/// classes the module describes. Fails if `points < 2 * fills`, `fills`
/// is 0, or a fill's check refuses it or gives another k than its class's.
pub fn seeded(points: usize, fills: usize, seed: u64) -> Result<XformData, String> {
    if fills == 0 || points < 2 * fills || fills > 1 << 20 || points > 1 << 26 {
        return Err(format!("seeded: {points} points over {fills} fills"));
    }
    let mut rng = Rng(seed);
    let mut data = XformData {
        fills: Vec::with_capacity(fills),
        q: Vec::with_capacity(points),
        qf: Vec::with_capacity(points),
        fill_of: Vec::with_capacity(points),
    };
    for j in 0..fills {
        let class = j % CLASS_K.len();
        let (lo, hi) = (j * points / fills, (j + 1) * points / fills);
        let similarity = class < 2;
        // The stored points: the first two at the extremes.
        let (l, b) = (Q_MAX - (1 << 20), 1i64 << 19);
        let start = data.q.len();
        for i in 0..hi - lo {
            let q = if similarity {
                match i {
                    0 => [Q_MAX, -Q_MAX],
                    1 => [-Q_MAX, Q_MAX],
                    _ => [rng.int(Q_MAX), rng.int(Q_MAX)],
                }
            } else {
                // Along (1, −1), up to 2^19 across it.
                let (a, w) = match i {
                    0 => (l, b),
                    1 => (-l, -b),
                    _ => (rng.int(l), rng.int(b)),
                };
                [a + w, -a + w]
            };
            let q = q.map(|v| i32::try_from(v).expect("a stored coordinate within 2^29"));
            data.q.push(q);
            data.qf.push(q.map(|v| v as f32));
            data.fill_of.push(j as u32);
        }
        let mut q_max = [0i64; 2];
        for q in &data.q[start..] {
            for (m, v) in q_max.iter_mut().zip(q) {
                *m = (*m).max(i64::from(*v).abs());
            }
        }
        let e = -14 - (rng.next() % 11) as i32;
        let g = pow2(e);
        let h = q_max[0].max(q_max[1]) as f64 * g;
        let o = [rng.signed() * 4.0 * h, rng.signed() * 4.0 * h];
        let figures = PathFigures { o, e, q_max, h };
        let far = match class {
            4 => 2f64.powf(21.2),
            5 => 2f64.powf(22.5),
            _ => 0.0,
        };
        let sign = if rng.next() & 1 == 0 { 1.0 } else { -1.0 };
        let center = [
            sign * far + rng.signed() * pow2(13),
            rng.signed() * pow2(13),
        ];
        let m = if similarity {
            let sigma = (0.25 + 0.75 * rng.unit()) * 2f64.powf(13.5) / h;
            let theta = rng.unit() * core::f64::consts::TAU;
            let (s, c) = theta.sin_cos();
            if class == 0 {
                [sigma * c, -sigma * s, sigma * s, sigma * c]
            } else {
                [sigma * c, sigma * s, sigma * s, -sigma * c]
            }
        } else {
            // Row 0 reads the across-path component, stretched by s1; row
            // 1 the along-path one, by s2; then a small rotation.
            let f = if class == 2 {
                pow2(19)
            } else {
                2f64.powf(19.9)
            };
            let (s1, s2) = (f / h, pow2(13) / h);
            let base = [
                s1 * FRAC_1_SQRT_2,
                s1 * FRAC_1_SQRT_2,
                s2 * FRAC_1_SQRT_2,
                -s2 * FRAC_1_SQRT_2,
            ];
            let (s, c) = (0.02 * rng.signed()).sin_cos();
            [
                c * base[0] - s * base[2],
                c * base[1] - s * base[3],
                s * base[0] + c * base[2],
                s * base[1] + c * base[3],
            ]
        };
        let t = [
            center[0] - ((m[0] * o[0]) + (m[1] * o[1])),
            center[1] - ((m[2] * o[0]) + (m[3] * o[1])),
        ];
        let placement = Placement { m, t };
        let int = fill_check(&placement, &figures)
            .map_err(|r| format!("seeded fill {j} (class {class}) refused: {r:?}"))?;
        if int.k != CLASS_K[class] {
            return Err(format!(
                "seeded fill {j} (class {class}) has k = {}, not {}",
                int.k, CLASS_K[class]
            ));
        }
        let xo = origin(&placement, &figures);
        let qm = q_max.map(|v| v as f64);
        let w = (0..2)
            .map(|r| (m[2 * r].abs() * qm[0] + m[2 * r + 1].abs() * qm[1]) * g + xo[r].abs())
            .fold(0.0, f64::max);
        let float_tol = 2 + (32.0 * w * pow2(-20)).ceil() as u32;
        let s = 32.0 * g;
        let float = [
            (m[0] * s) as f32,
            (m[1] * s) as f32,
            (m[2] * s) as f32,
            (m[3] * s) as f32,
            (xo[0] * 32.0) as f32,
            (xo[1] * 32.0) as f32,
        ];
        data.fills.push(SeededFill {
            class,
            placement,
            figures,
            int,
            float,
            float_tol,
        });
    }
    Ok(data)
}

/// The integer rule over every point of `data`, as `cpu` would run it.
pub fn cpu_transform(data: &XformData) -> Vec<[i32; 2]> {
    data.q
        .iter()
        .zip(&data.fill_of)
        .map(|(q, &f)| transform_point(&data.fills[f as usize].int, *q))
        .collect()
}

/// The integer kernel's table: per fill A00, A01, A10, A11, C_x, C_y, k,
/// 0, native-endian bytes.
pub fn int_table(data: &XformData) -> Vec<u8> {
    data.fills
        .iter()
        .flat_map(|f| {
            let i = f.int;
            [
                i.a[0],
                i.a[1],
                i.a[2],
                i.a[3],
                i.c[0],
                i.c[1],
                i64::from(i.k),
                0,
            ]
        })
        .flat_map(i64::to_ne_bytes)
        .collect()
}

/// The float kernel's table: per fill m00, m01, m10, m11, c_x, c_y, 0, 0.
pub fn float_table(data: &XformData) -> Vec<u8> {
    data.fills
        .iter()
        .flat_map(|f| {
            let v = f.float;
            [v[0], v[1], v[2], v[3], v[4], v[5], 0.0, 0.0]
        })
        .flat_map(f32::to_ne_bytes)
        .collect()
}

/// Pairs of i32 as native-endian bytes, as the kernels write them.
pub fn pair_bytes(pairs: &[[i32; 2]]) -> Vec<u8> {
    pairs
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect()
}

/// Native-endian bytes as pairs of i32.
pub fn pairs_of(bytes: &[u8]) -> Vec<[i32; 2]> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| {
            [
                i32::from_ne_bytes([c[0], c[1], c[2], c[3]]),
                i32::from_ne_bytes([c[4], c[5], c[6], c[7]]),
            ]
        })
        .collect()
}

/// What [`check_outputs`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckReport {
    /// Points checked.
    pub points: usize,
    /// The largest |float − integer| over every point and coordinate,
    /// subpixels.
    pub float_max_diff: u32,
    /// The largest tolerance of any fill, subpixels.
    pub float_max_tol: u32,
}

/// The block's check before timing: `int_out`, the integer kernel's
/// output, equal to `cpu` (the bytes of [`cpu_transform`]) byte for byte
/// on every point; `float_out` within its fill's
/// [`SeededFill::float_tol`] of the integer rule on every point and
/// coordinate. The error names the first point that fails.
pub fn check_outputs(
    data: &XformData,
    cpu: &[u8],
    int_out: &[u8],
    float_out: &[u8],
) -> Result<CheckReport, String> {
    let n = data.q.len();
    for (name, b) in [("cpu", cpu), ("integer", int_out), ("float", float_out)] {
        if b.len() != 8 * n {
            return Err(format!("{name} output of {} bytes, not {}", b.len(), 8 * n));
        }
    }
    if int_out != cpu {
        let i = int_out
            .as_chunks::<8>()
            .0
            .iter()
            .zip(cpu.as_chunks::<8>().0.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        let differ = int_out
            .as_chunks::<8>()
            .0
            .iter()
            .zip(cpu.as_chunks::<8>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        return Err(format!(
            "the integer kernel differs from the cpu rule at {differ} of {n} points, first at \
             point {i} (fill {}): {:?}, not {:?}",
            data.fill_of[i],
            pairs_of(&int_out[8 * i..8 * i + 8])[0],
            pairs_of(&cpu[8 * i..8 * i + 8])[0]
        ));
    }
    let want = pairs_of(cpu);
    let got = pairs_of(float_out);
    let mut report = CheckReport {
        points: n,
        float_max_diff: 0,
        float_max_tol: data.fills.iter().map(|f| f.float_tol).max().unwrap_or(0),
    };
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        let tol = data.fills[data.fill_of[i] as usize].float_tol;
        for (a, b) in g.iter().zip(w) {
            let d = a.abs_diff(*b);
            if d > tol {
                return Err(format!(
                    "the float kernel is {d} subpixels from the integer rule at point {i} (fill \
                     {}), above its tolerance {tol}: {g:?}, not {w:?}",
                    data.fill_of[i]
                ));
            }
            report.float_max_diff = report.float_max_diff.max(d);
        }
    }
    Ok(report)
}

/// The float kernel's arithmetic on the CPU (`f32::mul_add`, rounded to
/// the nearest, ties to even), for tests of the tolerance.
pub fn float_cpu(data: &XformData) -> Vec<[i32; 2]> {
    data.qf
        .iter()
        .zip(&data.fill_of)
        .map(|(p, &f)| {
            let t = data.fills[f as usize].float;
            let x = t[0].mul_add(p[0], t[1].mul_add(p[1], t[4]));
            let y = t[2].mul_add(p[0], t[3].mul_add(p[1], t[5]));
            [x.round_ties_even() as i32, y.round_ties_even() as i32]
        })
        .collect()
}

#[cfg(target_os = "macos")]
pub use gpu::{GpuTimes, Kernel, XformKernels};

#[cfg(target_os = "macos")]
mod gpu {
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::ProtocolObject;
    use objc2_metal::{
        MTLCommandBuffer, MTLCommandQueue, MTLComputePipelineState, MTLCreateSystemDefaultDevice,
        MTLDevice,
    };

    use super::{XformData, float_table, int_table};
    use crate::metal::{
        Buffer, Device, Pipeline, commit_and_wait, compile, dispatch, pipeline, read_shared,
        shared_buffer,
    };

    /// The kernels' source.
    const SOURCE: &str = include_str!("xform.metal");

    /// Threads per threadgroup of each dispatch.
    const THREADS: usize = 256;

    /// One of the two kernels.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kernel {
        /// `xform_int`, the integer rule.
        Int,
        /// `xform_float`, the float reference.
        Float,
    }

    /// A command buffer's `GPUStartTime` and `GPUEndTime`, host seconds.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct GpuTimes {
        /// `GPUStartTime`.
        pub start: f64,
        /// `GPUEndTime`.
        pub end: f64,
    }

    type Queue = ProtocolObject<dyn MTLCommandQueue>;

    /// Both kernels on the system's default device, with one data set's
    /// buffers: the counts (points, fills), the stored points as integers
    /// and as floats, each point's fill, the two tables, and one output
    /// per kernel, sized for the point count and filled with 0xA5 bytes
    /// until a kernel writes them.
    pub struct XformKernels {
        device: Retained<Device>,
        queue: Retained<Queue>,
        int: Retained<Pipeline>,
        float: Retained<Pipeline>,
        params: Retained<Buffer>,
        q: Retained<Buffer>,
        qf: Retained<Buffer>,
        fill_of: Retained<Buffer>,
        int_table: Retained<Buffer>,
        float_table: Retained<Buffer>,
        int_out: Retained<Buffer>,
        float_out: Retained<Buffer>,
        points: usize,
    }

    impl XformKernels {
        /// Compiles both kernels on the default device and makes the
        /// buffers of `data`. Fails without a device, or if `data` has no
        /// point or no fill or a point's fill is out of range.
        pub fn new(data: &XformData) -> Result<XformKernels, String> {
            let n = data.q.len();
            let fills = data.fills.len();
            if n == 0 || fills == 0 || n != data.qf.len() || n != data.fill_of.len() {
                return Err(format!("x12b: {n} points over {fills} fills"));
            }
            if data.fill_of.iter().any(|&f| f as usize >= fills) {
                return Err("x12b: a point's fill out of range".into());
            }
            let points = u32::try_from(n).map_err(|_| "x12b: too many points")?;
            let fill_count = u32::try_from(fills).map_err(|_| "x12b: too many fills")?;
            autoreleasepool(|_| {
                let device = MTLCreateSystemDefaultDevice().ok_or("x12b: no Metal device")?;
                let library = compile(&device, SOURCE).map_err(|e| format!("xform.metal: {e}"))?;
                let int = pipeline(&device, &library, "xform_int")?;
                let float = pipeline(&device, &library, "xform_float")?;
                for p in [&int, &float] {
                    if p.maxTotalThreadsPerThreadgroup() < THREADS {
                        return Err(format!(
                            "x12b: a pipeline runs at most {} threads per threadgroup",
                            p.maxTotalThreadsPerThreadgroup()
                        ));
                    }
                }
                let queue = device.newCommandQueue().ok_or("x12b: no command queue")?;
                let params: Vec<u8> = [points, fill_count]
                    .iter()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect();
                let q: Vec<u8> = data
                    .q
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect();
                let qf: Vec<u8> = data
                    .qf
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_ne_bytes())
                    .collect();
                let fill_of: Vec<u8> = data.fill_of.iter().flat_map(|v| v.to_ne_bytes()).collect();
                let fresh = vec![0xA5u8; 8 * n];
                Ok(XformKernels {
                    params: shared_buffer(&device, &params),
                    q: shared_buffer(&device, &q),
                    qf: shared_buffer(&device, &qf),
                    fill_of: shared_buffer(&device, &fill_of),
                    int_table: shared_buffer(&device, &int_table(data)),
                    float_table: shared_buffer(&device, &float_table(data)),
                    int_out: shared_buffer(&device, &fresh),
                    float_out: shared_buffer(&device, &fresh),
                    device,
                    queue,
                    int,
                    float,
                    points: n,
                })
            })
        }

        /// The device.
        pub fn device(&self) -> &Device {
            &self.device
        }

        /// Runs `kernel` over every point in a command buffer of its own,
        /// waits for it, and returns its GPU start and end. Fails if the
        /// command buffer does not complete.
        pub fn run(&self, kernel: Kernel) -> Result<GpuTimes, String> {
            let (pipe, points, table, out) = match kernel {
                Kernel::Int => (&self.int, &self.q, &self.int_table, &self.int_out),
                Kernel::Float => (&self.float, &self.qf, &self.float_table, &self.float_out),
            };
            autoreleasepool(|_| {
                let cb = self
                    .queue
                    .commandBuffer()
                    .ok_or("x12b: no command buffer")?;
                dispatch(
                    &cb,
                    pipe,
                    &[&self.params, points, &self.fill_of, table, out],
                    self.points.div_ceil(THREADS),
                    THREADS,
                );
                commit_and_wait(&cb).map_err(|e| format!("x12b {kernel:?}: {e}"))?;
                Ok(GpuTimes {
                    start: cb.GPUStartTime(),
                    end: cb.GPUEndTime(),
                })
            })
        }

        /// The bytes of `kernel`'s output buffer.
        pub fn output(&self, kernel: Kernel) -> Vec<u8> {
            let out = match kernel {
                Kernel::Int => &self.int_out,
                Kernel::Float => &self.float_out,
            };
            // SAFETY: shared storage; `run` waits for every command buffer
            // it commits, so no GPU work that writes `out` is pending.
            unsafe { read_shared(out) }
        }
    }
}

#[cfg(test)]
mod tests {
    //! Mutations, each run and restored (D-19):
    //! - `transform_point` dividing by 2^k (`/`, toward zero) in place of
    //!   the shift: caught by `the_rule_by_hand`.
    //! - `transform_point` without the half (`sx >> k`): caught by
    //!   `the_rule_by_hand`.
    //! - `fill_check`'s row sum without the A terms: caught by
    //!   `the_check_refuses_a_table_that_would_overflow`.
    //! - `check_outputs` comparing nothing for the integer kernel (its
    //!   `int_out != cpu` made `false`): caught by
    //!   `the_check_fails_on_a_shift_off_by_one`.

    use super::*;

    fn fill(a: [i64; 4], c: [i64; 2], k: u32) -> IntFill {
        IntFill { a, c, k }
    }

    /// By-hand values, at each k from 35 to 39 (u = 2^k, one subpixel):
    /// ties toward +∞ (0.5 → 1, −0.5 → 0, −1.5 → −1), negative sums
    /// (−0.75 → −1), and sums with every term (A00·q_x, A01·q_y, C):
    /// −5.5 + 1/u → −5, −5.5 (a tie) → −5, −5.5 − 1/u → −6, −9.5 → −9.
    #[test]
    fn the_rule_by_hand() {
        for k in 35..=39u32 {
            let u = 1i64 << k;
            let f = fill([u / 2, 0, 0, 3 * (u / 4)], [0, 0], k);
            assert_eq!(transform_point(&f, [1, 0]), [1, 0], "k {k}: 0.5");
            assert_eq!(transform_point(&f, [-1, 0]), [0, 0], "k {k}: -0.5");
            assert_eq!(transform_point(&f, [-3, 0]), [-1, 0], "k {k}: -1.5");
            assert_eq!(transform_point(&f, [0, -1]), [0, -1], "k {k}: -0.75");
            assert_eq!(transform_point(&f, [0, 1]), [0, 1], "k {k}: 0.75");
            // q = (3, −2): S_x = 3u/2 − 2u + C_x = −u/2 + C_x;
            // S_y = −3u/2 − 2u + C_y = −7u/2 + C_y.
            let a = [u / 2, u, -(u / 2), u];
            for (cx, x) in [(-5 * u + 1, -5), (-5 * u, -5), (-5 * u - 1, -6)] {
                let g = fill(a, [cx, -6 * u], k);
                assert_eq!(transform_point(&g, [3, -2]), [x, -9], "k {k}: C_x {cx}");
            }
        }
    }

    /// A fill whose row sum reaches 2^63 at k = 35 (C_x = 2^63 − 2^48, the
    /// A term 2^49) and whose C_x does not fit at k = 36 and up is
    /// refused; its k = 35 integers would make S_x wrap. With the origin
    /// at 2^22.5 px it passes at k = 35.
    #[test]
    fn the_check_refuses_a_table_that_would_overflow() {
        let figures = PathFigures {
            o: [0.0, 0.0],
            e: -20,
            q_max: [Q_MAX, Q_MAX],
            h: pow2(9),
        };
        let at = |x: f64| Placement {
            m: [1.0, 0.0, 0.0, 1.0],
            t: [x, 0.0],
        };
        let x = pow2(23) - 256.0;
        assert_eq!(fill_check(&at(x), &figures), Err(Refused::NoShift));
        let a = rnd(pow2(-20 + 5 + 35)).unwrap();
        let c = rnd(x * pow2(40)).unwrap();
        assert_eq!((a, c), (1 << 20, i64::MAX - (1i64 << 48) + 1));
        let s = i128::from(a) * i128::from(Q_MAX) + i128::from(c);
        assert!(s > i128::from(i64::MAX), "S_x {s} fits");
        let ok = fill_check(&at(2f64.powf(22.5)), &figures).unwrap();
        assert_eq!(ok.k, 35);
        assert_eq!(fill_check(&at(f64::NAN), &figures), Err(Refused::NotFinite));
    }

    /// The seeded data at the block's sizes: every fill passes the check
    /// with its class's k, so every k from 35 to 39 occurs; no
    /// intermediate of the rule leaves i64 (checked in i128); classes 0
    /// to 3 stay within R20's range; the float reference on the CPU is
    /// within each fill's tolerance.
    #[test]
    fn the_seeded_data_covers_each_k_and_never_wraps() {
        for points in [73_709, 737_090] {
            let data = seeded(points, 122, SEED).unwrap();
            assert_eq!((data.q.len(), data.fills.len()), (points, 122));
            let mut seen = [0usize; 5];
            for f in &data.fills {
                assert_eq!(f.int.k, CLASS_K[f.class]);
                seen[f.int.k as usize - 35] += 1;
            }
            assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
            for (q, &j) in data.q.iter().zip(&data.fill_of) {
                assert!(q.iter().all(|v| i64::from(*v).abs() <= Q_MAX));
                let f = &data.fills[j as usize];
                let i = f.int;
                let half = 1i128 << (i.k - 1);
                let (qx, qy) = (i128::from(q[0]), i128::from(q[1]));
                let sx = i128::from(i.a[0]) * qx + i128::from(i.a[1]) * qy + i128::from(i.c[0]);
                let sy = i128::from(i.a[2]) * qx + i128::from(i.a[3]) * qy + i128::from(i.c[1]);
                for v in [sx, sy, sx + half, sy + half] {
                    assert!(v.abs() < 1i128 << 63, "fill {j}");
                }
                let want = [(sx + half) >> i.k, (sy + half) >> i.k];
                let got = transform_point(&i, *q);
                assert_eq!([i128::from(got[0]), i128::from(got[1])], want, "fill {j}");
                if f.class < 4 {
                    assert!(got.iter().all(|v| v.abs() <= 1 << 20), "fill {j}: {got:?}");
                }
            }
            let cpu = pair_bytes(&cpu_transform(&data));
            let report = check_outputs(&data, &cpu, &cpu, &pair_bytes(&float_cpu(&data))).unwrap();
            assert!(report.float_max_diff <= report.float_max_tol);
        }
    }

    /// The block's check fails on an integer output whose shift is off by
    /// one (k + 1 in place of k), and on a float output off by more than
    /// a fill's tolerance; it passes on the rule's own output.
    #[test]
    fn the_check_fails_on_a_shift_off_by_one() {
        let data = seeded(1_200, 12, SEED).unwrap();
        let cpu = pair_bytes(&cpu_transform(&data));
        let float = pair_bytes(&float_cpu(&data));
        check_outputs(&data, &cpu, &cpu, &float).unwrap();
        let off: Vec<[i32; 2]> = data
            .q
            .iter()
            .zip(&data.fill_of)
            .map(|(q, &f)| {
                let i = data.fills[f as usize].int;
                transform_point(&IntFill { k: i.k + 1, ..i }, *q)
            })
            .collect();
        let e = check_outputs(&data, &cpu, &pair_bytes(&off), &float).unwrap_err();
        assert!(e.contains("integer kernel differs"), "{e}");
        let mut far = float_cpu(&data);
        far[7][1] =
            cpu_transform(&data)[7][1] + data.fills[data.fill_of[7] as usize].float_tol as i32 + 1;
        let e = check_outputs(&data, &cpu, &cpu, &pair_bytes(&far)).unwrap_err();
        assert!(e.contains("point 7"), "{e}");
    }
}

/// Both kernels on this machine's GPU against the rule. Runs only when
/// `SPINEXT_REQUIRE_METAL=1` is set (D-21), in a child process (this test
/// binary run again) under API and shader validation with a timeout, as
/// `raster.rs`'s GPU test runs.
///
/// Mutation, run and restored (D-19): in `xform.metal`'s `xform_int`, the
/// final shift `>> k` made `>> (k + 1)` (the arithmetic only, its clamps
/// untouched): caught by `kernels_equal_the_rule` (the block's check
/// reports the integer kernel differing from the rule).
#[cfg(all(test, target_os = "macos"))]
mod gpu_tests {

    use std::env;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    /// Set in the child.
    const CHILD_VAR: &str = "SPINEXT_METAL_XFORM_CHILD";
    /// The child prints this when the case passed.
    const PASSED: &str = "SPINEXT-METAL XFORM CASE PASSED";
    /// The child's timeout: two small dispatches under validation.
    const TIMEOUT: Duration = Duration::from_secs(60);

    /// 12,000 points (not a multiple of the threadgroup) over 12 fills,
    /// two of each class: each kernel once, then the block's check.
    fn case() {
        let data = seeded(12_000, 12, SEED).unwrap();
        let cpu = pair_bytes(&cpu_transform(&data));
        let k = XformKernels::new(&data).unwrap();
        for which in [Kernel::Int, Kernel::Float] {
            let t = k.run(which).unwrap();
            assert!(t.end >= t.start, "{which:?}: {t:?}");
        }
        let report = check_outputs(
            &data,
            &cpu,
            &k.output(Kernel::Int),
            &k.output(Kernel::Float),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        println!("x12b check: {report:?}");
    }

    /// The integer kernel's output equals the rule byte for byte, and the
    /// float kernel's is within its tolerance.
    #[test]
    fn kernels_equal_the_rule() {
        if env::var(CHILD_VAR).is_ok() {
            case();
            println!("{PASSED}");
            return;
        }
        if env::var("SPINEXT_REQUIRE_METAL").as_deref() != Ok("1") {
            eprintln!("x12b kernels skipped: set SPINEXT_REQUIRE_METAL=1 to run them");
            return;
        }
        let start = Instant::now();
        let mut command = Command::new(env::current_exe().expect("the test binary's path"));
        command
            .args([
                "--exact",
                "xform_hooks::gpu_tests::kernels_equal_the_rule",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_VAR, "1")
            .env("MTL_DEBUG_LAYER", "1");
        for name in [
            "MTL_SHADER_VALIDATION",
            "MTL_SHADER_VALIDATION_GLOBAL_MEMORY",
            "MTL_SHADER_VALIDATION_ENABLE_ERROR_REPORTING",
            "MTL_SHADER_VALIDATION_REPORT_TO_STDERR",
            "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
        ] {
            command.env(name, "1");
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the child starts");
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            thread::spawn(move || {
                let mut text = String::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_string(&mut text);
                }
                text
            })
        };
        let out = drain(
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let err = drain(
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let status = loop {
            if let Some(status) = child.try_wait().expect("the child's status") {
                break Some(status);
            }
            if start.elapsed() >= TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            thread::sleep(Duration::from_millis(20));
        };
        let (out, err) = (
            out.join().unwrap_or_default(),
            err.join().unwrap_or_default(),
        );
        let output = format!("--- stdout\n{out}\n--- stderr\n{err}");
        eprintln!("x12b kernels: {:.1?} in the child", start.elapsed());
        let status = status.unwrap_or_else(|| panic!("timed out after {TIMEOUT:?}\n{output}"));
        assert!(status.success(), "the child failed ({status})\n{output}");
        let validation: Vec<&str> = out
            .lines()
            .chain(err.lines())
            .filter(|line| {
                let lower = line.to_ascii_lowercase();
                (lower.contains("validation") && !lower.contains("validation enabled"))
                    || lower.contains("failed assertion")
                    || lower.contains("invalid device")
                    || lower.contains("executing kernel function")
            })
            .collect();
        assert!(validation.is_empty(), "validation messages\n{output}");
        assert!(out.contains(PASSED), "the child did not pass\n{output}");
    }
}
