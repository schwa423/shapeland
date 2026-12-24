// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The integer operations of SPEC section 1: floor division, rhu (R3) and
//! div255 (R4).

/// R3: ⌊a / b⌋ for b > 0, rounding toward −∞.
pub(crate) fn floor_div(a: i64, b: i64) -> i64 {
    debug_assert!(b > 0);
    a.div_euclid(b)
}

/// R3: rhu(n, d), the integer nearest to n / d with ties toward +∞,
/// computed exactly as ⌊(2n + d) / (2d)⌋ for d > 0 and as rhu(−n, −d)
/// for d < 0. Within R7 |2n + d| < 2^44 (R8), so i64 cannot overflow.
pub(crate) fn rhu(n: i64, d: i64) -> i64 {
    debug_assert!(d != 0);
    if d > 0 {
        floor_div(2 * n + d, 2 * d)
    } else {
        rhu(-n, -d)
    }
}

/// R4: div255(v), the integer nearest to v / 255, by the formula R4
/// allows for 0 ≤ v ≤ 65025.
pub(crate) fn div255(v: u32) -> u32 {
    debug_assert!(v <= 65025);
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// R48: a group's factor f_g = div255(c_g·o_g) from its clip coverage
/// `c` and opacity `o`.
pub(crate) fn group_factor_at(c: u8, o: u8) -> u8 {
    div255(u32::from(c) * u32::from(o)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r3_floor_div() {
        assert_eq!(floor_div(-1, 32), -1);
        assert_eq!(floor_div(-32, 32), -1);
        assert_eq!(floor_div(-33, 32), -2);
        assert_eq!(floor_div(31, 32), 0);
        assert_eq!(floor_div(64, 64), 1);
    }

    #[test]
    fn r3_rhu_examples() {
        assert_eq!(rhu(1184, 100), 12);
        assert_eq!(rhu(32, 64), 1);
        assert_eq!(rhu(-32, 64), 0);
        assert_eq!(rhu(-32, -64), 1);
        // Example 9.2's row cut at y = 32, in the two forms of R24's note:
        // 16 + rhu(131·24, 50), and rhu(16·26 + 147·24, 50).
        assert_eq!(rhu(3144, 50), 63);
        assert_eq!(rhu(3944, 50), 79);
        // Quotients on both sides of a half, and two negative operands.
        assert_eq!(rhu(1848, 131), 14);
        assert_eq!(rhu(3448, 131), 26);
        assert_eq!(rhu(5048, 131), 39);
        assert_eq!(rhu(6648, 131), 51);
        assert_eq!(rhu(-800, -50), 16);
    }

    #[test]
    fn r3_rhu_is_nearest_with_ties_up() {
        for d in [-7i64, -2, -1, 1, 2, 3, 64, 131] {
            for n in -300i64..=300 {
                let r = rhu(n, d);
                // |n/d − r| ≤ 1/2, with n/d − r = +1/2 never allowed (that
                // would be a tie rounded down). In terms of 2n and 2d·r
                // with a positive denominator:
                let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
                let diff = 2 * n - 2 * d * r;
                assert!(-d <= diff && diff < d, "rhu({n}, {d}) = {r}");
            }
        }
    }

    #[test]
    fn r3_rhu_commutes_with_integer_shifts() {
        // P2 relies on rhu(n + k·d, d) = rhu(n, d) + k.
        for d in [-50i64, -3, 2, 64, 131] {
            for n in -200i64..=200 {
                for k in [-5i64, -1, 1, 7] {
                    assert_eq!(rhu(n + k * d, d), rhu(n, d) + k);
                }
            }
        }
    }

    #[test]
    fn r4_div255() {
        assert_eq!(div255(16384), 64);
        assert_eq!(div255(26035), 102);
        assert_eq!(div255(12800), 50);
        for v in 0..=65025u32 {
            // Nearest integer: |v − 255·q| < 255/2, never a tie.
            let q = div255(v);
            let diff = 2 * i64::from(v) - 2 * 255 * i64::from(q);
            assert!(-255 < diff && diff < 255, "div255({v}) = {q}");
        }
    }
}
