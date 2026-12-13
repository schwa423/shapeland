// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `PixelsMatch` and friends: texture readback, byte-exact comparison, and
//! diagnostic dumps (design/002, "`PixelsMatch` and readback").

use std::path::{Path, PathBuf};

use crate::gpu::Gpu;

/// wgpu requires `bytes_per_row` in texture-buffer copies to be a multiple
/// of this; readback unpads.
const ROW_ALIGN: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

/// A CPU-side image: tightly packed rows, four bytes per pixel, in the byte
/// order of the texture format it was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Whether bytes are BGRA order (else RGBA); only affects PNG dumps.
    pub bgra: bool,
    /// `width * height * 4` bytes, row-major.
    pub data: Vec<u8>,
}

/// Reads a whole texture back to the CPU. Slow and synchronous; for tests,
/// goldens, and the `SHAPELAND_CHECK_BLITS` debug mode only.
pub(crate) fn read_texture(gpu: &Gpu, texture: &wgpu::Texture) -> Pixels {
    let width = texture.width();
    let height = texture.height();
    let bgra = matches!(
        texture.format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let unpadded = width * 4;
    let padded = unpadded.div_ceil(ROW_ALIGN) * ROW_ALIGN;

    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("shapeland readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("shapeland readback"),
        });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);

    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        tx.send(r).expect("readback channel");
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("device poll for readback");
    rx.recv()
        .expect("readback channel")
        .expect("map readback buffer");

    let mapped = slice.get_mapped_range();
    let mut data = Vec::with_capacity((unpadded * height) as usize);
    for row in 0..height {
        let start = (row * padded) as usize;
        data.extend_from_slice(&mapped[start..start + unpadded as usize]);
    }
    drop(mapped);
    buffer.unmap();

    Pixels {
        width,
        height,
        bgra,
        data,
    }
}

impl Pixels {
    /// The same image with bytes in RGBA order (no-op if already RGBA), so
    /// images read from different-format textures compare meaningfully.
    pub fn to_rgba(&self) -> Pixels {
        if !self.bgra {
            return self.clone();
        }
        let mut data = self.data.clone();
        for px in data.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        Pixels {
            width: self.width,
            height: self.height,
            bgra: false,
            data,
        }
    }
}

/// How two images differ, with the on-disk evidence.
#[derive(Debug)]
pub struct PixelsMismatch {
    /// Coordinates of the first differing pixel (row-major scan).
    pub first_diff: (u32, u32),
    /// Total number of differing pixels.
    pub diff_count: u64,
    /// Where the two images and a visual diff were written, if dumping
    /// succeeded.
    pub dump_dir: Option<PathBuf>,
}

impl std::fmt::Display for PixelsMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "pixels differ: first at ({}, {}), {} pixels total",
            self.first_diff.0, self.first_diff.1, self.diff_count
        )?;
        match &self.dump_dir {
            Some(d) => write!(f, "; dumped a.png/b.png/diff.png to {}", d.display()),
            None => write!(f, "; dump failed"),
        }
    }
}

impl std::error::Error for PixelsMismatch {}

/// Byte-exact comparison. On mismatch, dumps `a.png`, `b.png`, and a visual
/// `diff.png` (differing pixels in red) under `SHAPELAND_DUMP_DIR` if set,
/// else the system temp dir, in a subdirectory named by `label`.
pub fn pixels_match(a: &Pixels, b: &Pixels, label: &str) -> Result<(), PixelsMismatch> {
    assert_eq!(
        (a.width, a.height),
        (b.width, b.height),
        "pixels_match compares equal-sized images"
    );
    if a.data == b.data {
        return Ok(());
    }
    let mut first_diff = None;
    let mut diff_count = 0u64;
    let mut diff_map = vec![0u8; (a.width * a.height * 4) as usize];
    for i in 0..(a.width * a.height) as usize {
        let pa = &a.data[i * 4..i * 4 + 4];
        let pb = &b.data[i * 4..i * 4 + 4];
        let differs = pa != pb;
        if differs {
            diff_count += 1;
            let (x, y) = (i as u32 % a.width, i as u32 / a.width);
            first_diff.get_or_insert((x, y));
        }
        // Red where differing, dimmed grayscale of `a` elsewhere.
        let px = &mut diff_map[i * 4..i * 4 + 4];
        if differs {
            px.copy_from_slice(&[255, 0, 0, 255]);
        } else {
            let g = pa[0] / 3;
            px.copy_from_slice(&[g, g, g, 255]);
        }
    }
    let first_diff = first_diff.expect("data differs, so some pixel differs");
    let dump_dir = dump_diff(a, b, &diff_map, label);
    Err(PixelsMismatch {
        first_diff,
        diff_count,
        dump_dir,
    })
}

fn dump_root() -> PathBuf {
    match std::env::var_os("SHAPELAND_DUMP_DIR") {
        Some(d) => PathBuf::from(d),
        None => std::env::temp_dir().join("shapeland-pixel-diffs"),
    }
}

fn dump_diff(a: &Pixels, b: &Pixels, diff_rgba: &[u8], label: &str) -> Option<PathBuf> {
    let dir = dump_root().join(label);
    std::fs::create_dir_all(&dir).ok()?;
    write_png(&dir.join("a.png"), a).ok()?;
    write_png(&dir.join("b.png"), b).ok()?;
    write_png_rgba(&dir.join("diff.png"), a.width, a.height, diff_rgba).ok()?;
    Some(dir)
}

/// Writes `pixels` as an RGBA PNG (swizzling from BGRA when needed).
pub fn write_png(path: &Path, pixels: &Pixels) -> std::io::Result<()> {
    let mut rgba;
    let data = if pixels.bgra {
        rgba = pixels.data.clone();
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        &rgba
    } else {
        &pixels.data
    };
    write_png_rgba(path, pixels.width, pixels.height, data)
}

fn write_png_rgba(path: &Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(std::io::Error::other)?;
    writer
        .write_image_data(rgba)
        .map_err(std::io::Error::other)?;
    Ok(())
}

/// Reads an RGBA PNG written by [`write_png`] back as [`Pixels`].
pub fn read_png(path: &Path) -> std::io::Result<Pixels> {
    let file = std::fs::File::open(path)?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().map_err(std::io::Error::other)?;
    let mut buf = vec![
        0u8;
        reader
            .output_buffer_size()
            .ok_or_else(|| { std::io::Error::other("png dimensions overflow") })?
    ];
    let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(std::io::Error::other("golden PNGs must be 8-bit RGBA"));
    }
    buf.truncate(info.buffer_size());
    Ok(Pixels {
        width: info.width,
        height: info.height,
        bgra: false,
        data: buf,
    })
}
