// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render target (R6).

use alloc::vec;
use alloc::vec::Vec;

use crate::color::Color;
use crate::frame::SurfaceSize;

/// R6: a W × H RGBA8 surface. Pixel (x, y) is stored at byte offset
/// 4·(y·W + x) as r, g, b, a.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    size: SurfaceSize,
    data: Vec<u8>,
}

impl Target {
    /// A target with every pixel (0, 0, 0, 0). The size is not checked
    /// against R7; rendering does that.
    pub fn new(size: SurfaceSize) -> Self {
        Self::filled(size, Color::TRANSPARENT)
    }

    /// A target with every pixel set to `color`.
    pub fn filled(size: SurfaceSize, color: Color) -> Self {
        let pixels = size.width as usize * size.height as usize;
        let mut data = vec![0u8; pixels * 4];
        for px in data.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&color.to_bytes());
        }
        Self { size, data }
    }

    /// A target that takes ownership of bytes laid out as R6 describes.
    ///
    /// # Panics
    ///
    /// If `data` does not hold exactly 4·W·H bytes.
    pub fn from_bytes(size: SurfaceSize, data: Vec<u8>) -> Self {
        assert_eq!(
            data.len(),
            size.width as usize * size.height as usize * 4,
            "target byte length must be 4·W·H"
        );
        Self { size, data }
    }

    /// The size W × H.
    pub const fn size(&self) -> SurfaceSize {
        self.size
    }

    /// The bytes, laid out as R6 describes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// The bytes, mutable, laid out as R6 describes.
    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// The bytes, consuming the target.
    pub fn into_bytes(self) -> Vec<u8> {
        self.data
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        assert!(
            x < self.size.width && y < self.size.height,
            "pixel ({x}, {y}) outside {}×{} target",
            self.size.width,
            self.size.height
        );
        4 * (y as usize * self.size.width as usize + x as usize)
    }

    /// The bytes (r, g, b, a) of pixel (x, y).
    ///
    /// # Panics
    ///
    /// If (x, y) is outside the target.
    pub fn pixel(&self, x: u32, y: u32) -> Color {
        let o = self.offset(x, y);
        Color::new(
            self.data[o],
            self.data[o + 1],
            self.data[o + 2],
            self.data[o + 3],
        )
    }

    /// Sets the bytes of pixel (x, y).
    ///
    /// # Panics
    ///
    /// If (x, y) is outside the target.
    pub fn set_pixel(&mut self, x: u32, y: u32, color: Color) {
        let o = self.offset(x, y);
        self.data[o..o + 4].copy_from_slice(&color.to_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_follows_r6() {
        let mut t = Target::filled(SurfaceSize::new(3, 2), Color::WHITE);
        assert_eq!(t.as_bytes().len(), 24);
        assert!(t.as_bytes().iter().all(|&b| b == 255));
        t.set_pixel(1, 1, Color::new(1, 2, 3, 4));
        // 4·(1·3 + 1) = 16.
        assert_eq!(&t.as_bytes()[16..20], &[1, 2, 3, 4]);
        assert_eq!(t.pixel(1, 1), Color::new(1, 2, 3, 4));
        assert_eq!(t.pixel(2, 1), Color::WHITE);
        let bytes = t.clone().into_bytes();
        assert_eq!(Target::from_bytes(t.size(), bytes), t);
    }

    #[test]
    #[should_panic(expected = "outside")]
    fn out_of_range_pixel_panics() {
        Target::new(SurfaceSize::new(2, 2)).pixel(2, 0);
    }
}
