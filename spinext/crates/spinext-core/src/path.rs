// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Paths, fill rules, transforms and fills (R9, R10).

use alloc::vec::Vec;

use crate::error::{Error, PathGrammarError};

/// A point of a path, in path units (R9).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    /// x, growing to the right.
    pub x: f64,
    /// y, growing downward (R1).
    pub y: f64,
}

impl Point {
    /// A point from its coordinates.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// R9: one command of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCommand {
    /// Starts a subpath at the point.
    MoveTo(Point),
    /// A line to the point.
    LineTo(Point),
    /// A quadratic curve with one control point, then the end point.
    QuadTo(Point, Point),
    /// A cubic curve with two control points, then the end point.
    CubicTo(Point, Point, Point),
    /// Ends the subpath. Every subpath is closed implicitly (R20), so this
    /// only constrains what may follow.
    Close,
}

impl PathCommand {
    /// True for `LineTo`, `QuadTo` and `CubicTo`.
    pub const fn is_drawing(&self) -> bool {
        matches!(self, Self::LineTo(_) | Self::QuadTo(..) | Self::CubicTo(..))
    }
}

/// R9: a path, a sequence of commands with f64 coordinates. Check its
/// grammar with [`validate_path`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Path {
    /// The commands, in order.
    pub commands: Vec<PathCommand>,
}

impl Path {
    /// An empty path.
    pub const fn new() -> Self {
        Self {
            commands: Vec::new(),
        }
    }

    /// Appends `MoveTo(x, y)`.
    pub fn move_to(&mut self, x: f64, y: f64) -> &mut Self {
        self.commands.push(PathCommand::MoveTo(Point::new(x, y)));
        self
    }

    /// Appends `LineTo(x, y)`.
    pub fn line_to(&mut self, x: f64, y: f64) -> &mut Self {
        self.commands.push(PathCommand::LineTo(Point::new(x, y)));
        self
    }

    /// Appends `QuadTo(c, p)`.
    pub fn quad_to(&mut self, c: Point, p: Point) -> &mut Self {
        self.commands.push(PathCommand::QuadTo(c, p));
        self
    }

    /// Appends `CubicTo(c1, c2, p)`.
    pub fn cubic_to(&mut self, c1: Point, c2: Point, p: Point) -> &mut Self {
        self.commands.push(PathCommand::CubicTo(c1, c2, p));
        self
    }

    /// Appends `Close`.
    pub fn close(&mut self) -> &mut Self {
        self.commands.push(PathCommand::Close);
        self
    }
}

/// R9: checks a path's command sequence, returning the error for the
/// first offending command in order.
///
/// A drawing command must follow `MoveTo` or another drawing command; the
/// command after `Close` must be `MoveTo`; `Close` must have a subpath to
/// close, so it may not be first. `MoveTo` may appear anywhere. An empty
/// path is valid (R22). Coordinates are not checked here; R17 checks them
/// after transforming.
pub fn validate_path(path: &Path) -> Result<(), Error> {
    #[derive(Clone, Copy)]
    enum State {
        Start,
        InSubpath,
        Closed,
    }
    let mut state = State::Start;
    for (command, cmd) in path.commands.iter().enumerate() {
        let fail = |error| Err(Error::PathGrammar { command, error });
        state = match (state, cmd) {
            (_, PathCommand::MoveTo(_)) => State::InSubpath,
            (State::Closed, _) => return fail(PathGrammarError::CommandAfterClose),
            (State::Start, PathCommand::Close) => {
                return fail(PathGrammarError::CloseWithoutMoveTo);
            }
            (State::Start, _) => return fail(PathGrammarError::DrawingWithoutMoveTo),
            (State::InSubpath, PathCommand::Close) => State::Closed,
            (State::InSubpath, _) => State::InSubpath,
        };
    }
    Ok(())
}

/// R10: the fill rule of a fill, applied by R32 (`NonZero`) or R33
/// (`EvenOdd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FillRule {
    /// Covered where the winding number is not zero.
    #[default]
    NonZero,
    /// Covered where the winding number is odd.
    EvenOdd,
}

/// R10, R18: a 2×2 linear transform from path units to pixels,
/// x' = m00·x + m01·y and y' = m10·x + m11·y. It has no translation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Row 0, column 0.
    pub m00: f64,
    /// Row 0, column 1.
    pub m01: f64,
    /// Row 1, column 0.
    pub m10: f64,
    /// Row 1, column 1.
    pub m11: f64,
}

impl Transform {
    /// The identity.
    pub const IDENTITY: Self = Self::new(1.0, 0.0, 0.0, 1.0);

    /// A transform from its entries, row by row.
    pub const fn new(m00: f64, m01: f64, m10: f64, m11: f64) -> Self {
        Self { m00, m01, m10, m11 }
    }

    /// A uniform scale by `s`.
    pub const fn scale(s: f64) -> Self {
        Self::new(s, 0.0, 0.0, s)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// R10: what is rasterized: a path, a fill rule and a linear transform.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    /// The path, in path units.
    pub path: Path,
    /// The fill rule.
    pub rule: FillRule,
    /// The transform from path units to pixels.
    pub transform: Transform,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar(path: &Path) -> Result<(), (usize, PathGrammarError)> {
        validate_path(path).map_err(|e| match e {
            Error::PathGrammar { command, error } => (command, error),
            other => panic!("unexpected error {other:?}"),
        })
    }

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn valid_paths() {
        let mut empty = Path::new();
        assert_eq!(grammar(&empty), Ok(()));
        empty.move_to(0.0, 0.0);
        assert_eq!(grammar(&empty), Ok(()), "a lone MoveTo");

        let mut path = Path::new();
        path.move_to(0.0, 0.0)
            .line_to(1.0, 0.0)
            .quad_to(p(2.0, 0.0), p(2.0, 1.0))
            .cubic_to(p(2.0, 2.0), p(1.0, 2.0), p(0.0, 2.0))
            .close()
            .move_to(5.0, 5.0)
            .line_to(6.0, 6.0)
            .move_to(7.0, 7.0)
            .move_to(8.0, 8.0)
            .close();
        assert_eq!(grammar(&path), Ok(()));
    }

    #[test]
    fn drawing_without_move_to() {
        for first in [
            PathCommand::LineTo(p(1.0, 1.0)),
            PathCommand::QuadTo(p(1.0, 1.0), p(2.0, 0.0)),
            PathCommand::CubicTo(p(1.0, 1.0), p(2.0, 1.0), p(3.0, 0.0)),
        ] {
            let path = Path {
                commands: alloc::vec![first, PathCommand::MoveTo(p(0.0, 0.0))],
            };
            assert_eq!(
                grammar(&path),
                Err((0, PathGrammarError::DrawingWithoutMoveTo))
            );
        }
    }

    #[test]
    fn command_after_close() {
        for next in [
            PathCommand::LineTo(p(1.0, 1.0)),
            PathCommand::QuadTo(p(1.0, 1.0), p(2.0, 0.0)),
            PathCommand::CubicTo(p(1.0, 1.0), p(2.0, 1.0), p(3.0, 0.0)),
            PathCommand::Close,
        ] {
            let mut path = Path::new();
            path.move_to(0.0, 0.0).line_to(1.0, 0.0).close();
            path.commands.push(next);
            assert_eq!(
                grammar(&path),
                Err((3, PathGrammarError::CommandAfterClose))
            );
        }
    }

    #[test]
    fn close_first() {
        let mut path = Path::new();
        path.close().move_to(0.0, 0.0);
        assert_eq!(
            grammar(&path),
            Err((0, PathGrammarError::CloseWithoutMoveTo))
        );
    }

    #[test]
    fn first_error_is_reported() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0).close().line_to(1.0, 1.0).close();
        assert_eq!(
            grammar(&path),
            Err((2, PathGrammarError::CommandAfterClose))
        );
    }
}
