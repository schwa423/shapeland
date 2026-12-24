// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A blurred rounded rectangle as a sum of few products: the closed form of
//! a soft shadow's coverage (design/022, section 3a).
//!
//! A thin strip of the outline along x, blurred, is a factor of the column
//! (a difference of two integrals of the Gaussian) times a factor of the row
//! (the Gaussian at the strip's distance). The strips between the corners
//! have the same ends, so all of them together are one such product, exact.
//! The corners' strips are added up by quadrature over the corner's arc, the
//! angle and not the height being the variable, since the outline's ends
//! move without limit against the height where the arc is level. A strip of
//! the upper corners and one of the lower have the same ends and are one
//! product.
//!
//! So every integral and every exponential is computed once a column or once
//! a row, and a texel costs a multiplication and an addition for each
//! product whose strips are near its row. [`Outline::corner_strips`] is the
//! quadrature, for the CPU's form here ([`blurred`]) and for the GPU's.

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_2_SQRT_PI, FRAC_PI_2};

/// Gauss-Legendre nodes on [0, 1] and their weights.
const NODES: [(f64, f64); 8] = [
    (0.019_855_071_751_231_9, 0.050_614_268_145_188_1),
    (0.101_666_761_293_186_6, 0.111_190_517_226_687_2),
    (0.237_233_795_041_835_5, 0.156_853_322_938_943_6),
    (0.408_282_678_752_175_1, 0.181_341_891_689_181),
    (0.591_717_321_247_825, 0.181_341_891_689_181),
    (0.762_766_204_958_164_5, 0.156_853_322_938_943_6),
    (0.898_333_238_706_813_4, 0.111_190_517_226_687_2),
    (0.980_144_928_248_768_1, 0.050_614_268_145_188_1),
];

/// The most arc that [`NODES`] are spread over, in sigma. Over 5 sigma of a
/// Gaussian they are off by about 1e-5 of the whole.
const ARC: f64 = 5.0;

/// A product whose row factor is below this is left out.
const LEAST: f32 = 1e-7;

/// A rounded rectangle in the space of an image, in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Outline {
    /// Its first corner, from the image's.
    pub at: [f64; 2],
    /// Width and height.
    pub size: [f64; 2],
    /// The corners' radius, at most half the shorter side.
    pub radius: f64,
}

/// The strips of the corners at one node of the quadrature: one of the upper
/// corners and one of the lower, with the same ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strip {
    /// Where both start and end along x.
    pub ends: [f64; 2],
    /// Where they are along y.
    pub top: f64,
    /// See [`Self::top`].
    pub bottom: f64,
    /// How high each is.
    pub height: f64,
}

impl Outline {
    /// The ends along x of the strips between the corners, and the first and
    /// the last of these strips' edges along y.
    pub(crate) fn middle(&self) -> [[f64; 2]; 2] {
        let ([x, y], [w, h], r) = (self.at, self.size, self.radius);
        [[x, x + w], [y + r, y + h - r]]
    }

    /// The strips of the corners for a blur of `sigma`, from the sides to
    /// the top and the bottom.
    pub(crate) fn corner_strips(&self, sigma: f64) -> impl Iterator<Item = Strip> {
        let ([x0, y0], [w, h], r) = (self.at, self.size, self.radius);
        let (x1, y1) = (x0 + w, y0 + h);
        let arc = r * FRAC_PI_2;
        let parts = (arc / (ARC * sigma)).ceil();
        (0..parts as usize).flat_map(move |part| {
            NODES.iter().map(move |&(node, weight)| {
                // From where the corner meets the side to where it meets the
                // top or the bottom.
                let (sin, cos) = ((part as f64 + node) / parts * FRAC_PI_2).sin_cos();
                let inset = r * (1.0 - cos);
                Strip {
                    ends: [x0 + inset, x1 - inset],
                    top: y0 + r - r * sin,
                    bottom: y1 - r + r * sin,
                    height: weight * arc / parts * cos,
                }
            })
        })
    }
}

/// The error function to 3e-7: Abramowitz and Stegun, 7.1.28.
pub fn erf(x: f64) -> f64 {
    let a = x.abs();
    let p = 0.000_276_567_2 + a * 0.000_043_063_8;
    let p = 0.009_270_527_2 + a * (0.000_152_014_3 + a * p);
    let p = 1.0 + a * (0.070_523_078_4 + a * (0.042_282_012_3 + a * p));
    let p2 = p * p;
    let p4 = p2 * p2;
    let p8 = p4 * p4;
    (1.0 - 1.0 / (p8 * p8)).copysign(x)
}

/// The outline's inside, 255, and its outside, 0, blurred by `sigma` pixels
/// and read at the centres of `columns` × `rows` texels of `texel` pixels a
/// side: the rows from the top, each value rounded to nearest.
pub fn blurred(outline: &Outline, sigma: f64, texel: f64, [columns, rows]: [usize; 2]) -> Vec<u8> {
    let k = FRAC_1_SQRT_2 / sigma;
    let centre = |i: usize| (i as f64 + 0.5) * texel;
    // The Gaussian's integral from one of `ends` to the other, seen from `at`.
    let between =
        |ends: [f64; 2], at: f64| 0.5 * (erf((at - ends[0]) * k) - erf((at - ends[1]) * k));
    let bell = |d: f64| {
        let z = d * k;
        // Below 1e-7 of the peak from here on.
        if z.abs() > 4.0 {
            return 0.0;
        }
        0.5 * FRAC_2_SQRT_PI * k * (-z * z).exp()
    };

    let mut sums = vec![0f32; columns * rows];
    let mut add = |ends: [f64; 2], row_factor: &dyn Fn(f64) -> f64| {
        let along: Vec<f32> = (0..columns)
            .map(|i| between(ends, centre(i)) as f32)
            .collect();
        for (j, row) in sums.chunks_exact_mut(columns).enumerate() {
            let factor = row_factor(centre(j)) as f32;
            if factor > LEAST {
                for (sum, a) in row.iter_mut().zip(&along) {
                    *sum += factor * a;
                }
            }
        }
    };

    let [across, down] = outline.middle();
    add(across, &|y| between(down, y));
    for strip in outline.corner_strips(sigma) {
        add(strip.ends, &|y| {
            strip.height * (bell(y - strip.top) + bell(y - strip.bottom))
        });
    }
    // `as` keeps a sum a little over 1 at 255.
    sums.iter().map(|s| (255.0 * s + 0.5) as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tables of the error function, to 1e-10.
    #[test]
    fn erf_is_the_error_function() {
        for (x, want) in [
            (0.0, 0.0),
            (0.1, 0.112_462_916_0),
            (0.5, 0.520_499_877_8),
            (1.0, 0.842_700_792_9),
            (2.0, 0.995_322_265_0),
            (3.0, 0.999_977_909_5),
            (1e9, 1.0),
        ] {
            assert!((erf(x) - want).abs() < 4e-7, "erf({x}) = {}", erf(x));
            assert_eq!(erf(-x), -erf(x));
        }
    }

    /// An outline of circular arcs alone, one much longer than sigma and one
    /// much shorter, has its area under the image but for what is rounded.
    ///
    /// Catches: the weights of a part not divided by the parts; the lower
    /// corners left out.
    #[test]
    fn a_disc_keeps_its_area() {
        for (d, sigma) in [(120.0, 1.0), (120.0, 9.0), (9.0, 6.0)] {
            let margin = (5.0f64 * sigma).ceil();
            let o = Outline {
                at: [margin + 0.3, margin + 0.6],
                size: [d, d],
                radius: 0.5 * d,
            };
            let side = (d + 2.0 * margin) as usize + 1;
            let image = blurred(&o, sigma, 1.0, [side, side]);
            let sum = image.iter().map(|v| f64::from(*v)).sum::<f64>() / 255.0;
            let area = std::f64::consts::PI * 0.25 * d * d;
            let off = (sum / area - 1.0).abs();
            assert!(off < 0.01, "{d} wide, sigma {sigma}: {sum}, {area}");
        }
    }
}
