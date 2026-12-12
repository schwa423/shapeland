// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The prepared fill (R21): what preparation produces and rasterization
//! consumes.

use alloc::vec::Vec;

use crate::error::Error;
use crate::limits::{MAX_PREPARED_COORDINATE, MAX_SEGMENTS_PER_FILL, SUBPIXELS_PER_PIXEL};
use crate::path::FillRule;

/// R20, R21: a directed line segment (x0, y0) → (x1, y1) in subpixels
/// (1/32 pixel, R2). R7: every coordinate has |v| ≤ 2^20.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Segment {
    /// Start x.
    pub x0: i32,
    /// Start y.
    pub y0: i32,
    /// End x.
    pub x1: i32,
    /// End y.
    pub y1: i32,
}

impl Segment {
    /// The segment (x0, y0) → (x1, y1).
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// The same segment traversed the other way (P4).
    pub const fn reversed(self) -> Self {
        Self::new(self.x1, self.y1, self.x0, self.y0)
    }

    /// The segment moved by (32·dx, 32·dy) subpixels, that is by (dx, dy)
    /// whole pixels (P2).
    ///
    /// Precondition: the inputs are within R7, that is every vertex within
    /// [`MAX_PREPARED_COORDINATE`] and the offset small enough that every
    /// moved vertex is too, so the arithmetic cannot overflow. The caller is
    /// responsible; the result is not checked (it overflows outside that
    /// range: a panic in debug builds, a wrapped value in release builds).
    pub const fn translated_pixels(self, dx: i32, dy: i32) -> Self {
        let (sx, sy) = (SUBPIXELS_PER_PIXEL * dx, SUBPIXELS_PER_PIXEL * dy);
        Self::new(self.x0 + sx, self.y0 + sy, self.x1 + sx, self.y1 + sy)
    }
}

/// R21: a prepared fill, the directed segments of all subpaths with the
/// fill's rule. The order of segments carries no meaning (P1).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PreparedFill {
    /// The segments.
    pub segments: Vec<Segment>,
    /// The fill rule (R10).
    pub rule: FillRule,
}

/// Checks the limits a prepared fill must meet before rasterizing: at most
/// 2^20 segments (R21), then every end point with |X|, |Y| ≤ 2^20 (R20),
/// segments in order, start before end. Returns the first error found.
pub fn validate_prepared_fill(fill: &PreparedFill) -> Result<(), Error> {
    if fill.segments.len() > MAX_SEGMENTS_PER_FILL {
        return Err(Error::TooManySegments {
            count: fill.segments.len(),
        });
    }
    let in_range = |v: i32| v.unsigned_abs() <= MAX_PREPARED_COORDINATE as u32;
    for s in &fill.segments {
        for (x, y) in [(s.x0, s.y0), (s.x1, s.y1)] {
            if !in_range(x) || !in_range(y) {
                return Err(Error::PreparedVertexOutOfRange {
                    x: x.into(),
                    y: y.into(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn segment_count_limit() {
        let mut fill = PreparedFill {
            segments: vec![Segment::new(0, 0, 0, 32); MAX_SEGMENTS_PER_FILL],
            rule: FillRule::NonZero,
        };
        assert_eq!(validate_prepared_fill(&fill), Ok(()));
        fill.segments.push(Segment::new(0, 32, 0, 0));
        assert_eq!(
            validate_prepared_fill(&fill),
            Err(Error::TooManySegments {
                count: MAX_SEGMENTS_PER_FILL + 1
            })
        );
    }

    #[test]
    fn prepared_vertex_limit() {
        let m = MAX_PREPARED_COORDINATE;
        let ok = PreparedFill {
            segments: vec![Segment::new(-m, -m, m, m), Segment::new(m, -m, -m, m)],
            rule: FillRule::EvenOdd,
        };
        assert_eq!(validate_prepared_fill(&ok), Ok(()));
        for (x, y) in [(m + 1, 0), (0, m + 1), (-m - 1, 0), (0, -m - 1)] {
            for seg in [Segment::new(x, y, 0, 0), Segment::new(0, 0, x, y)] {
                let fill = PreparedFill {
                    segments: vec![Segment::new(0, 0, 32, 32), seg],
                    rule: FillRule::NonZero,
                };
                assert_eq!(
                    validate_prepared_fill(&fill),
                    Err(Error::PreparedVertexOutOfRange {
                        x: x.into(),
                        y: y.into()
                    }),
                    "{seg:?}"
                );
            }
        }
    }
}
