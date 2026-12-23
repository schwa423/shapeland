// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The limits of R7, one constant per row of its table, and the subpixel
//! scale of R2 that the subpixel limits are measured in.
//!
//! Every bound is inclusive: a value equal to the constant is allowed.

/// R2: subpixels per pixel along each axis. Prepared coordinates are in
/// units of 1/32 pixel.
pub const SUBPIXELS_PER_PIXEL: i32 = 32;

/// R7: smallest surface width or height, in pixels.
pub const MIN_SURFACE_DIMENSION: u32 = 1;

/// R7: largest surface width or height, in pixels.
pub const MAX_SURFACE_DIMENSION: u32 = 8192;

/// R7, R20: largest |X| or |Y| of a prepared vertex, in subpixels
/// (2^20 subpixels = 32768 pixels).
pub const MAX_PREPARED_COORDINATE: i32 = 1 << 20;

/// R7, R17: largest |32·x| or |32·y| of a transformed control point, with
/// x and y in pixels. The coordinates must also be finite.
pub const MAX_CONTROL_POINT_SUBPIXELS: f64 = 1_048_576.0;

/// R7, R21: largest number of prepared segments in one fill.
pub const MAX_SEGMENTS_PER_FILL: usize = 1 << 20;

/// R7, R12, R13: largest |dx| or |dy| of an instance or group clip
/// offset, in pixels.
pub const MAX_INSTANCE_OFFSET: i32 = 1 << 20;

/// R7, R12, R14: largest |v| of a clip or damage rectangle coordinate, in
/// pixels.
pub const MAX_RECT_COORDINATE: i32 = 1 << 30;

/// R7, R14: largest number of instances in a frame.
pub const MAX_INSTANCES: usize = 1 << 20;

/// R7, R13: largest number of groups in a frame.
pub const MAX_GROUPS: usize = 1 << 16;

/// R7, R13: largest group nesting depth (the length of a chain).
pub const MAX_GROUP_DEPTH: usize = 32;

/// R7, R14: largest number of damage rectangles in a frame.
pub const MAX_DAMAGE_RECTS: usize = 1 << 16;

/// R7: largest opacity. Opacities are `u8`, so the type enforces the range
/// 0..=255 and no check is needed; the constant exists so that every row
/// of R7's table has one here.
pub const MAX_OPACITY: u8 = 255;

/// R7, R49: smallest image width or height, in texels.
pub const MIN_IMAGE_DIMENSION: u32 = 1;

/// R7, R49: largest image width or height, in texels.
pub const MAX_IMAGE_DIMENSION: u32 = 8192;

/// R7, R49: largest number of texels in one image.
pub const MAX_IMAGE_TEXELS: u32 = 1 << 25;

/// R7, R50: largest enlargement m of a paint.
pub const MAX_PAINT_ENLARGEMENT: u8 = 8;

/// R7, R50: largest |ax| or |ay| of a paint's origin, in pixels.
pub const MAX_PAINT_ORIGIN: i32 = 1 << 20;
