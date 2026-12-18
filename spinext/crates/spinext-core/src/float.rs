// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The exact f64 operations section 3 allows beyond the four arithmetic
//! operators: square root, `floor` and `ceil`. `core` has none of them, so
//! they are written here.
//!
//! `floor_i64` and `ceil_i64` use integer conversion, exact on every
//! platform. The square root is defined by `sqrt_exact`, a correctly
//! rounded integer routine. `sqrt` calls the CPU's square-root instruction
//! where the target guarantees one (`fsqrt` on aarch64, `sqrtsd` on
//! x86_64), and `sqrt_exact` elsewhere. The instruction is IEEE 754
//! `squareRoot`, correctly rounded too, so the two agree bit for bit on
//! every finite x ≥ 0; the test `sqrt_matches_sqrt_exact_random` and its
//! neighbours pin that agreement.

/// 2^e as an f64, for a normal exponent -1022 ≤ e ≤ 1023.
fn pow2(e: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&e));
    f64::from_bits(((e + 1023) as u64) << 52)
}

/// The square root of a finite x ≥ 0, correctly rounded to nearest (IEEE
/// 754 `squareRoot`). Zero maps to itself.
///
/// On aarch64 and x86_64 this is the CPU's square-root instruction, which
/// is IEEE 754 `squareRoot`, correctly rounded, and so equal bit for bit
/// to `sqrt_exact` on every finite x ≥ 0 (pinned by the tests
/// `sqrt_matches_sqrt_exact_*`). On every other target it is `sqrt_exact`,
/// the definition.
#[inline]
pub(crate) fn sqrt(x: f64) -> f64 {
    debug_assert!(x.is_finite() && x >= 0.0, "sqrt of {x}");
    sqrt_instruction(x)
}

/// `fsqrt` (IEEE 754 `squareRoot`, round to nearest under the default
/// FPCR, which Rust code never changes).
#[cfg(target_arch = "aarch64")]
#[inline]
fn sqrt_instruction(x: f64) -> f64 {
    use core::arch::aarch64::{vdup_n_f64, vget_lane_f64, vsqrt_f64};
    // SAFETY: these intrinsics need only the `neon` target feature, which
    // every aarch64 target Rust supports enables as part of its baseline,
    // so the instructions are always present.
    unsafe { vget_lane_f64::<0>(vsqrt_f64(vdup_n_f64(x))) }
}

/// `sqrtsd` (IEEE 754 `squareRoot`, round to nearest under the default
/// MXCSR, which Rust code never changes).
#[cfg(target_arch = "x86_64")]
#[inline]
fn sqrt_instruction(x: f64) -> f64 {
    use core::arch::x86_64::{_mm_cvtsd_f64, _mm_set_sd, _mm_sqrt_sd};
    // SAFETY: these intrinsics need only the `sse2` target feature, which
    // is part of the x86_64 baseline (every x86_64 CPU has SSE2), so the
    // instructions are always present.
    unsafe {
        let v = _mm_set_sd(x);
        _mm_cvtsd_f64(_mm_sqrt_sd(v, v))
    }
}

/// Targets without a known square-root instruction use the definition.
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline]
fn sqrt_instruction(x: f64) -> f64 {
    sqrt_exact(x)
}

/// The square root of a finite x ≥ 0, correctly rounded to nearest (IEEE
/// 754 `squareRoot`), computed with integer arithmetic: the definition of
/// `sqrt`, and its path on targets without a known instruction. Zero maps
/// to itself.
///
/// x is written as an integer mantissa times a power of two, the mantissa
/// is shifted left until it has 105 or 106 bits (keeping the exponent
/// even), and its integer square root q, which then has 53 bits, is
/// rounded up when the remainder exceeds q. The true root is never
/// exactly halfway between two integers ((q + 1/2)² is not an integer),
/// so there is no tie to break.
#[cfg_attr(
    any(target_arch = "aarch64", target_arch = "x86_64"),
    allow(
        dead_code,
        reason = "used by the tests only on targets with the instruction"
    )
)]
fn sqrt_exact(x: f64) -> f64 {
    debug_assert!(x.is_finite() && x >= 0.0, "sqrt of {x}");
    if x == 0.0 {
        return x;
    }
    let bits = x.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    // x = mantissa · 2^exp.
    let (mantissa, exp) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), biased - 1075)
    };
    let width = 64 - mantissa.leading_zeros() as i32;
    let mut shift = 106 - width;
    if (exp - shift) % 2 != 0 {
        shift -= 1;
    }
    let n = u128::from(mantissa) << shift;
    let mut q = n.isqrt();
    if n - q * q > q {
        q += 1;
    }
    // q ≤ 2^53 is exact in f64, and so is the scaling by a power of two.
    (q as u64 as f64) * pow2((exp - shift) / 2)
}

/// 2^62, the bound on |v| below which `floor_i64` and `ceil_i64` are
/// exact: `v as i64` cannot saturate, and t ± 1 cannot overflow.
const INTEGER_BOUND: f64 = (1u64 << 62) as f64;

/// ⌊v⌋ as an integer, for finite |v| < 2^62.
pub(crate) fn floor_i64(v: f64) -> i64 {
    debug_assert!(v.is_finite() && v.abs() < INTEGER_BOUND);
    // `as` truncates toward zero, exactly for integers in range.
    let t = v as i64;
    if (t as f64) > v { t - 1 } else { t }
}

/// ⌈v⌉ as an integer, for finite |v| < 2^62.
pub(crate) fn ceil_i64(v: f64) -> i64 {
    debug_assert!(v.is_finite() && v.abs() < INTEGER_BOUND);
    let t = v as i64;
    if (t as f64) < v { t + 1 } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixed-seed xorshift generator, so the tests are deterministic.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// Mutation checked: `sqrt_exact` rounding up when the remainder is
    /// at least q (`>=` for `>`) fails here.
    #[test]
    fn sqrt_exact_matches_ieee_square_root() {
        // std's sqrt is the IEEE operation on every platform Rust supports.
        let fixed = [
            0.0,
            1.0,
            2.0,
            4.0,
            0.25,
            40.0,
            32.0,
            75.894_663_844_041_1,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::from_bits(0x000f_ffff_ffff_ffff),
            f64::MAX,
            (1u64 << 53) as f64 - 1.0,
        ];
        for x in fixed {
            assert_eq!(sqrt_exact(x).to_bits(), x.sqrt().to_bits(), "sqrt({x:e})");
        }
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..200_000 {
            // Any finite non-negative bit pattern.
            let x = f64::from_bits(rng.next() & 0x7fef_ffff_ffff_ffff);
            assert_eq!(sqrt_exact(x).to_bits(), x.sqrt().to_bits(), "sqrt({x:e})");
            // Values of the size flattening sees.
            let y = (rng.next() >> 11) as f64 / (1u64 << 20) as f64;
            assert_eq!(sqrt_exact(y).to_bits(), y.sqrt().to_bits(), "sqrt({y:e})");
        }
    }

    /// `sqrt` and `sqrt_exact` agree bit for bit on x.
    fn agree(x: f64) {
        assert_eq!(sqrt(x).to_bits(), sqrt_exact(x).to_bits(), "sqrt({x:e})");
    }

    /// x and its neighbours one ulp below and above, where finite and
    /// non-negative.
    fn agree_around(x: f64) {
        agree(x);
        if x > 0.0 {
            agree(f64::from_bits(x.to_bits() - 1));
        }
        if x < f64::MAX {
            agree(f64::from_bits(x.to_bits() + 1));
        }
    }

    /// Mutation checked: `sqrt_instruction` adding one ulp to its result
    /// for subnormal x fails here.
    #[test]
    fn sqrt_matches_sqrt_exact_special_values() {
        agree(0.0);
        agree(f64::from_bits(1));
        agree(f64::MAX);
        agree(f64::MIN_POSITIVE);
        // Subnormals: every bit width of the fraction, all ones, and a
        // seeded spread.
        for k in 0..52 {
            agree_around(f64::from_bits(1u64 << k));
            agree(f64::from_bits((1u64 << (k + 1)) - 1));
        }
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for _ in 0..100_000 {
            agree(f64::from_bits(rng.next() & ((1u64 << 52) - 1)));
        }
        // Powers of two with odd and even exponents, over the whole range.
        for e in -1074..=1023 {
            let p = if e < -1022 {
                f64::from_bits(1u64 << (e + 1074))
            } else {
                pow2(e)
            };
            agree_around(p);
        }
        // Exact squares and their neighbours: small integers, integers up
        // to 2^26 (whose squares are exact), and the same scaled by even
        // powers of two.
        for k in 1..=10_000u64 {
            let r = k as f64;
            agree_around(r * r);
        }
        for _ in 0..100_000 {
            let r = ((rng.next() >> 38) | 1) as f64;
            let square = r * r;
            assert_eq!(sqrt_exact(square), r, "{r} squared");
            agree_around(square);
            agree_around(square * pow2(-1000));
            agree_around(square * pow2(900));
        }
    }

    /// Mutation checked: `sqrt_instruction` adding one ulp to its result
    /// for x ≥ 2^100 fails here.
    #[test]
    fn sqrt_matches_sqrt_exact_at_rounding_boundaries() {
        // For a 53-bit q, (q + 1/2)² = N / 4 with N = (2q + 1)², which is
        // odd and so not an f64. Rounding N to 53 bits down and up gives x
        // just under and just over the boundary between roots q and q + 1.
        let mut rng = Rng(0xd1b5_4a32_d192_ed03);
        let check = |q: u64| {
            let n = u128::from(2 * q + 1).pow(2);
            let shift = 128 - n.leading_zeros() as i32 - 53;
            let down = (n >> shift) as u64;
            for (m, root) in [(down, q), (down + 1, q + 1)] {
                // m ≤ 2^53, exact in f64; x = m · 2^shift / 4.
                let x = (m as f64) * pow2(shift - 2);
                assert_eq!(sqrt_exact(x), root as f64, "q = {q}");
                agree(x);
                agree(x * pow2(-1000));
                agree(x * pow2(800));
            }
        };
        check(1 << 52);
        check((1 << 53) - 1);
        for _ in 0..200_000 {
            check((rng.next() >> 11) | (1 << 52));
        }
    }

    /// Mutation checked: `sqrt_instruction` adding one ulp to its result
    /// for 2^-600 ≤ x < 2^-500 fails here.
    #[test]
    fn sqrt_matches_sqrt_exact_random() {
        let mut rng = Rng(0x6a09_e667_f3bc_c909);
        let mut checked = 0;
        while checked < 2_000_000 {
            // Any non-negative bit pattern; NaN and infinity are skipped.
            let x = f64::from_bits(rng.next() & 0x7fff_ffff_ffff_ffff);
            if x.is_finite() {
                agree(x);
                checked += 1;
            }
        }
    }

    /// The values R19 takes roots of: control points within R7's limit of
    /// 2^15 pixels give |ux|, |uy| ≤ 2^17, so the sum of squares is at
    /// most 2^35 and its root m at most 185,364.
    ///
    /// Mutation checked: `sqrt_instruction` adding one ulp to its result
    /// for 1000 < x < 2000 fails here.
    #[test]
    fn sqrt_matches_sqrt_exact_in_flattening_range() {
        let mut rng = Rng(0xbb67_ae85_84ca_a73b);
        // A uniform f64 in [0, 1).
        let mut unit = move || (rng.next() >> 11) as f64 / (1u64 << 53) as f64;
        for i in 0..1_000_000 {
            let m = unit() * 185_365.0;
            agree(m * 4.0);
            agree(m * 12.0);
            // u from arbitrary coordinates, and on the 1/32 subpixel grid.
            let (mut ux, mut uy) = ((unit() - 0.5) * 262_144.0, (unit() - 0.5) * 262_144.0);
            if i % 2 == 0 {
                ux = (ux * 32.0 - (ux * 32.0) % 1.0) / 32.0;
                uy = (uy * 32.0 - (uy * 32.0) % 1.0) / 32.0;
            }
            let sum = (ux * ux) + (uy * uy);
            agree(sum);
            let root = sqrt(sum);
            agree(root * 4.0);
            agree(root * 12.0);
        }
    }

    #[test]
    fn floor_and_ceil() {
        let cases = [
            (0.0, 0, 0),
            (-0.0, 0, 0),
            (0.5, 0, 1),
            (-0.5, -1, 0),
            (1.0, 1, 1),
            (-1.0, -1, -1),
            (4.6 * 32.0, 147, 148),
            (-1e-300, -1, 0),
            (1e-300, 0, 1),
            (4503599627370495.5, 4503599627370495, 4503599627370496),
            (-4503599627370495.5, -4503599627370496, -4503599627370495),
            (1048576.0, 1048576, 1048576),
        ];
        for (v, f, c) in cases {
            assert_eq!(floor_i64(v), f, "floor({v})");
            assert_eq!(ceil_i64(v), c, "ceil({v})");
        }
        let mut rng = Rng(12345);
        for _ in 0..100_000 {
            let v = f64::from_bits(rng.next()) % 1e15;
            if v.is_finite() {
                assert_eq!(floor_i64(v) as f64, v.floor(), "floor({v:e})");
                assert_eq!(ceil_i64(v) as f64, v.ceil(), "ceil({v:e})");
            }
        }
    }
}
