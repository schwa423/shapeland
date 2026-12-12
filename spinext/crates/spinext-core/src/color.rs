// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Premultiplied sRGB-encoded colours (R5).

use crate::error::{ColorSite, Error};

/// R5: a colour, four bytes premultiplied by alpha, with r, g, b
/// sRGB-encoded. A colour with r, g or b greater than a is invalid; see
/// [`validate_color`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Color {
    /// Red, premultiplied.
    pub r: u8,
    /// Green, premultiplied.
    pub g: u8,
    /// Blue, premultiplied.
    pub b: u8,
    /// Alpha.
    pub a: u8,
}

impl Color {
    /// Transparent black, (0, 0, 0, 0).
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);

    /// Opaque white, (255, 255, 255, 255).
    pub const WHITE: Self = Self::new(255, 255, 255, 255);

    /// A colour from its four premultiplied bytes. Does not validate.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// R5: true iff r, g and b are each at most a.
    pub const fn is_valid(self) -> bool {
        self.r <= self.a && self.g <= self.a && self.b <= self.a
    }

    /// The bytes in R6 order: r, g, b, a.
    pub const fn to_bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// A colour from bytes in R6 order. Does not validate.
    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self::new(bytes[0], bytes[1], bytes[2], bytes[3])
    }
}

/// R5: checks that `color` is premultiplied. On failure the error names
/// `site`, where the colour came from.
pub fn validate_color(color: Color, site: ColorSite) -> Result<(), Error> {
    if color.is_valid() {
        Ok(())
    } else {
        Err(Error::InvalidColor { site, color })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_colours() {
        for c in [
            Color::TRANSPARENT,
            Color::WHITE,
            Color::new(128, 0, 0, 128),
            Color::new(0, 0, 50, 50),
            Color::new(1, 2, 3, 3),
        ] {
            assert_eq!(validate_color(c, ColorSite::Standalone), Ok(()));
        }
    }

    #[test]
    fn invalid_colours() {
        for c in [
            Color::new(1, 0, 0, 0),
            Color::new(0, 1, 0, 0),
            Color::new(0, 0, 1, 0),
            Color::new(129, 0, 0, 128),
            Color::new(0, 200, 0, 199),
            Color::new(0, 0, 255, 254),
        ] {
            assert_eq!(
                validate_color(c, ColorSite::Background),
                Err(Error::InvalidColor {
                    site: ColorSite::Background,
                    color: c
                })
            );
        }
    }
}
