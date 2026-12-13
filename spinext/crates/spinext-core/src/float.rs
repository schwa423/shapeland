// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The exact f64 operations section 3 allows beyond the four arithmetic
//! operators: square root, `floor` and `ceil`. `core` has none of them, so
//! they are written here with integer arithmetic, which makes them exact
//! (and `sqrt` correctly rounded) on every platform.

/// 2^e as an f64, for a normal exponent -1022 ≤ e ≤ 1023.
fn pow2(e: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&e));
    f64::from_bits(((e + 1023) as u64) << 52)
}

/// The square root of a finite x ≥ 0, correctly rounded to nearest (IEEE
/// 754 `squareRoot`). Zero maps to itself.
///
/// x is written as an integer mantissa times a power of two, the mantissa
/// is shifted left until it has 105 or 106 bits (keeping the exponent
/// even), and its integer square root q, which then has 53 bits, is
/// rounded up when the remainder exceeds q. The true root is never
/// exactly halfway between two integers ((q + 1/2)² is not an integer),
/// so there is no tie to break.
pub(crate) fn sqrt(x: f64) -> f64 {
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

    #[test]
    fn sqrt_matches_ieee_square_root() {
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
            assert_eq!(sqrt(x).to_bits(), x.sqrt().to_bits(), "sqrt({x:e})");
        }
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..200_000 {
            // Any finite non-negative bit pattern.
            let x = f64::from_bits(rng.next() & 0x7fef_ffff_ffff_ffff);
            assert_eq!(sqrt(x).to_bits(), x.sqrt().to_bits(), "sqrt({x:e})");
            // Values of the size flattening sees.
            let y = (rng.next() >> 11) as f64 / (1u64 << 20) as f64;
            assert_eq!(sqrt(y).to_bits(), y.sqrt().to_bits(), "sqrt({y:e})");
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
