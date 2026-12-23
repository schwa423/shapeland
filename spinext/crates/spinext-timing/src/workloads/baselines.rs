// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `baselines` blocks (design/009 goal 6 and step t7, D-90), macOS
//! and feature `baselines` only: the Vello renderers timed on the bench
//! scenes' zoom views, beside Spinext's own `bench` blocks.
//!
//! A unit is a `bench` unit ([`super::bench::BENCH_UNITS`]:
//! `tiger-1280x800`, `tiger-2048x2048`, `paris-1280x800`,
//! `paris-2048x2048`), selected as `--blocks baselines` or
//! `baselines:<unit>` ([`super::BASELINES_UNITS`]). Its scene is read and
//! loaded as the `bench` blocks load it. Each block times the views of
//! `scripted_views(BenchKind::Zoom, ..)`, alternating as the `bench`
//! blocks alternate them, back to back (D-44), with rows `frame_wall` and
//! `frame_cpu` (the measuring thread's). Blocks are named
//! `baselines/<unit>/<renderer>-<frame>` ([`baselines_blocks`]):
//!
//! - renderers ([`RENDERERS`]): `vello_cpu-t1` (`vello_cpu`'s
//!   single-threaded mode), `vello_cpu-t8` (eight worker threads, as
//!   `simd-timing` sets them), `vello_hybrid`, and `vello` (the compute
//!   Vello); offscreen, no window, no read-back in the timed region; the
//!   GPU renderers timed to GPU completion;
//! - frames: `full` (inside the timed region the scene is built from the
//!   translation's entries under the frame's view, every path encoded
//!   anew, and rendered) and, for the compute `vello` only, `retransform`
//!   (the scene's content encoded once before timing in scene
//!   coordinates; per frame `Scene::append(&content, Some(view))` and the
//!   render). `vello_cpu` and `vello_hybrid` record strips in device
//!   space, so a change of transform makes every strip anew: they have no
//!   `retransform` block.
//!
//! The translation ([`translate`]) gives every fill of the scene, in
//! paint order, as an [`Entry::Fill`] with its path, fill rule, colour
//! and the composed transform; a group whose opacity is below 255 is a
//! layer ([`Entry::PushLayer`] before its fills, [`Entry::PopLayer`]
//! after). Nothing is culled. A bench scene's instances clip to the whole
//! surface, which the baselines' surface gives; a group clip is an
//! error.
//!
//! Before timing (not timed) each block's frame at view A is read back
//! once and compared with `cpu`'s frame of the same scene and view
//! ([`pixel_diff`]); the block fails when the share of pixels with a
//! channel differing by more than [`DIFF_CHANNEL`] exceeds
//! [`DIFF_BOUND`]. Items: `diff_mean`, `diff_share_over_32`, `fills`,
//! `paths`, `path_commands` (given to the baseline), `layers`, `threads`.
//!
//! How each renderer is driven:
//!
//! - every renderer draws the background first, as a rectangle over the
//!   surface at the identity, then the entries; each fill's path is
//!   copied into a `kurbo::BezPath` (one buffer, reused) and filled under
//!   the entry's transform with its rule and colour;
//! - `vello_cpu` and `vello_hybrid` open a layer with
//!   `push_opacity_layer`; the compute `vello` with `push_layer` and a
//!   clip rectangle at the identity: the box of every point (control
//!   points included) of the layer's own fills (the fills between its
//!   push and pop, nested layers' included) under their transforms,
//!   grown on each side by one pixel in `full` (device coordinates,
//!   computed per frame inside the timed region) and in `retransform` by
//!   one pixel at the smallest zoom of the block's views, 1/z scene
//!   units (scene coordinates, computed once before timing; the view's
//!   transform takes it with the content). Coverage outside a layer's
//!   fills is zero, so the clip changes no pixel;
//! - `vello_cpu` renders into its own pixmap (`threads` 1 is its
//!   single-threaded mode, 8 is eight worker threads); `vello_hybrid`
//!   into an `Rgba8Unorm` texture on its own `wgpu` device, the compute
//!   `vello` into an `Rgba8Unorm` storage texture (area antialiasing),
//!   each submitted and waited for with `poll(wait_indefinitely)`; the
//!   read-back of the check is outside the timed region. The compute
//!   `vello` writes straight colour, premultiplied after the read-back
//!   (rounding to nearest) for the check.
//!
//! The timed region of a frame holds the translation for the frame's
//! view ([`translate`]), the renderer's scene built from it and the
//! render to completion; a `retransform` frame holds the view's transform
//! and the scene appended under it, and the render. The renderers'
//! devices, textures, pixmaps and contexts are made before timing.

use std::collections::BTreeSet;
use std::time::Instant;

use spinext_core::{Color, FillRule, Path, PathCommand, SurfaceSize, Target, Transform};
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_testkit::scene::FillId;
use vello_cpu::kurbo::{self, Affine, BezPath};

use super::bench::{BenchKind, scripted_views};
use super::bench_blocks::load_unit;
use super::host::{FrameFn, FrameOut, Host, Pace};
use crate::demo::frame::{Clips, DemoScene, Stage};
use crate::demo::view::{RendererKind, View};

/// The renderers of a unit's blocks, in block order.
pub const RENDERERS: [&str; 4] = ["vello_cpu-t1", "vello_cpu-t8", "vello_hybrid", "vello"];

/// The largest share of pixels with a channel differing from `cpu`'s by
/// more than [`DIFF_CHANNEL`] that the check before timing accepts.
pub const DIFF_BOUND: f64 = 0.05;

/// A channel difference counted by [`Diff::share_over_32`] is above
/// this.
pub const DIFF_CHANNEL: u8 = 32;

/// The block name of `renderer`'s `frame` block of the unit `unit`.
fn block_name(unit: &str, renderer: &str, frame: &str) -> String {
    format!("baselines/{unit}/{renderer}-{frame}")
}

/// The block names of the `baselines` unit `unit` (`{scene}-{W}x{H}`),
/// in the order the unit runs them: for each renderer of [`RENDERERS`]
/// its `full` block, then for `vello` its `retransform` block.
pub fn baselines_blocks(unit: &str) -> Vec<String> {
    let mut names: Vec<String> = RENDERERS
        .iter()
        .map(|r| block_name(unit, r, "full"))
        .collect();
    names.push(block_name(unit, "vello", "retransform"));
    names
}

/// How two RGBA frames differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diff {
    /// The mean absolute difference per channel, 0 to 255.
    pub mean: f64,
    /// The share of pixels with any channel differing by more than
    /// [`DIFF_CHANNEL`], 0 to 1.
    pub share_over_32: f64,
}

/// How `got` differs from `want`, two RGBA buffers of 4 bytes a pixel;
/// `None` when their lengths differ or are not a multiple of 4. Two
/// empty buffers differ by 0 and 0.
pub fn pixel_diff(got: &[u8], want: &[u8]) -> Option<Diff> {
    if got.len() != want.len() || !got.len().is_multiple_of(4) {
        return None;
    }
    if got.is_empty() {
        return Some(Diff {
            mean: 0.0,
            share_over_32: 0.0,
        });
    }
    let mut sum = 0u64;
    let mut over = 0u64;
    for (p, q) in got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0) {
        let mut far = false;
        for (a, b) in p.iter().zip(q) {
            let d = a.abs_diff(*b);
            sum += u64::from(d);
            far |= d > DIFF_CHANNEL;
        }
        over += u64::from(far);
    }
    Some(Diff {
        mean: sum as f64 / got.len() as f64,
        share_over_32: over as f64 / (got.len() / 4) as f64,
    })
}

/// One drawing call of a translated frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry<'a> {
    /// A fill.
    Fill(FillEntry<'a>),
    /// A layer opened before the fills of group `group` (its number in
    /// the scene's frame), whose opacity is below 255.
    PushLayer {
        /// The group's number, 1 to G.
        group: u32,
        /// The group's opacity, 0 to 254.
        opacity: u8,
    },
    /// The layer opened last, closed after the group's fills.
    PopLayer,
}

/// A fill of a translated frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillEntry<'a> {
    /// The scene's fill.
    pub fill: FillId,
    /// Its path, the scene's anchored path in path units.
    pub path: &'a Path,
    /// Its fill rule.
    pub rule: FillRule,
    /// Its colour, straight (not premultiplied) RGBA, each 0 to 1: the
    /// instance's colour with the instance's opacity in alpha.
    pub color: [f32; 4],
    /// The composed transform from path units to pixels, in `kurbo`'s
    /// coefficient order `[a, b, c, d, e, f]`: (x, y) goes to
    /// (a·x + c·y + e, b·x + d·y + f). A path point p of a fill with
    /// anchor a goes where the view puts the scene point a + F·p, F the
    /// fill's transform.
    pub transform: [f64; 6],
}

/// A premultiplied colour `c` with the opacity `opacity` applied, as
/// straight components 0 to 1; transparent black for `c.a` 0.
fn straight(c: Color, opacity: u8) -> [f32; 4] {
    if c.a == 0 {
        return [0.0; 4];
    }
    let a = f32::from(c.a);
    [
        f32::from(c.r) / a,
        f32::from(c.g) / a,
        f32::from(c.b) / a,
        a / 255.0 * f32::from(opacity) / 255.0,
    ]
}

/// The composed transform of a fill whose anchor plus offset is `a` and
/// whose own transform is `f`, under `view`, in `kurbo`'s order: the
/// linear part L·F, the translation where the view puts `a`.
fn composed(view: &View, a: [f64; 2], f: Transform) -> [f64; 6] {
    let l = view.matrix();
    let m00 = l[0][0] * f.m00 + l[0][1] * f.m10;
    let m01 = l[0][0] * f.m01 + l[0][1] * f.m11;
    let m10 = l[1][0] * f.m00 + l[1][1] * f.m10;
    let m11 = l[1][0] * f.m01 + l[1][1] * f.m11;
    let e = view.apply(a);
    [m00, m10, m01, m11, e[0], e[1]]
}

/// `scene` under `view` as drawing entries in paint order, as the module
/// says: groups are opened and closed as R40 opens and closes them, a
/// group whose opacity is below 255 as a layer. An error for a group
/// clip, for a scene whose instances clip to anything but the surface,
/// and for an instance whose fill or anchor is missing.
pub fn translate<'a>(scene: &'a DemoScene, view: &View) -> Result<Vec<Entry<'a>>, String> {
    if scene.clips != Clips::Surface {
        return Err(format!(
            "scene {}: its instances clip to their windows; the baselines draw scenes that \
             clip to the surface only",
            scene.name
        ));
    }
    let frame = &scene.desc.frame;
    if let Some(g) = frame.groups.iter().position(|g| g.clip.is_some()) {
        return Err(format!(
            "scene {}: group {} has a clip; the baselines draw no group clip",
            scene.name,
            g + 1
        ));
    }
    let mut out = Vec::with_capacity(frame.instances.len());
    // The open groups, outermost first, each with whether it is a layer.
    let mut open: Vec<(u32, bool)> = Vec::new();
    for (k, inst) in frame.instances.iter().enumerate() {
        if inst.group as usize > frame.groups.len() {
            return Err(format!("instance {k}: no group {}", inst.group));
        }
        let chain = frame.chain(inst.group);
        while let Some(&(g, layer)) = open.last() {
            let depth = open.len();
            if depth <= chain.len() && chain[depth - 1] == g {
                break;
            }
            open.pop();
            if layer {
                out.push(Entry::PopLayer);
            }
        }
        while open.len() < chain.len() {
            let g = chain[open.len()];
            let group = frame
                .group(g)
                .ok_or_else(|| format!("instance {k}: no group {g}"))?;
            let layer = group.opacity < 255;
            if layer {
                out.push(Entry::PushLayer {
                    group: g,
                    opacity: group.opacity,
                });
            }
            open.push((g, layer));
        }
        let fill = scene
            .desc
            .fills
            .get(&inst.fill)
            .ok_or_else(|| format!("instance {k}: no {}", inst.fill))?;
        let a = scene
            .anchors
            .get(&inst.fill)
            .ok_or_else(|| format!("instance {k}: no anchor for {}", inst.fill))?;
        let at = [a[0] + f64::from(inst.dx), a[1] + f64::from(inst.dy)];
        out.push(Entry::Fill(FillEntry {
            fill: inst.fill,
            path: &fill.path,
            rule: fill.rule,
            color: straight(inst.color, inst.opacity),
            transform: composed(view, at, fill.transform),
        }));
    }
    for (_, layer) in open.into_iter().rev() {
        if layer {
            out.push(Entry::PopLayer);
        }
    }
    Ok(out)
}

/// What a translated frame gives a baseline: fill entries, distinct
/// paths among them, their path commands (each entry's counted), and
/// layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    fills: usize,
    paths: usize,
    path_commands: usize,
    layers: usize,
}

fn counts(entries: &[Entry<'_>]) -> Counts {
    let mut c = Counts::default();
    let mut paths: BTreeSet<*const Path> = BTreeSet::new();
    for e in entries {
        match e {
            Entry::Fill(f) => {
                c.fills += 1;
                c.path_commands += f.path.commands.len();
                paths.insert(std::ptr::from_ref(f.path));
            }
            Entry::PushLayer { .. } => c.layers += 1,
            Entry::PopLayer => {}
        }
    }
    c.paths = paths.len();
    c
}

// ------------------------------------------------------------- drawing

type VelloColor = vello_common::color::AlphaColor<vello_common::color::Srgb>;

fn kurbo_affine(t: &[f64; 6]) -> Affine {
    Affine::new(*t)
}

fn peniko_rule(rule: FillRule) -> vello_cpu::peniko::Fill {
    match rule {
        FillRule::NonZero => vello_cpu::peniko::Fill::NonZero,
        FillRule::EvenOdd => vello_cpu::peniko::Fill::EvenOdd,
    }
}

/// `path` copied into `out`, which is cleared first.
fn bez_into(path: &Path, out: &mut BezPath) {
    out.truncate(0);
    let p = |q: &spinext_core::Point| kurbo::Point::new(q.x, q.y);
    for cmd in &path.commands {
        match cmd {
            PathCommand::MoveTo(a) => out.move_to(p(a)),
            PathCommand::LineTo(a) => out.line_to(p(a)),
            PathCommand::QuadTo(c, a) => out.quad_to(p(c), p(a)),
            PathCommand::CubicTo(c1, c2, a) => out.curve_to(p(c1), p(c2), p(a)),
            PathCommand::Close => out.close_path(),
        }
    }
}

pub(super) fn surface_rect(size: SurfaceSize) -> kurbo::Rect {
    kurbo::Rect::new(0.0, 0.0, f64::from(size.width), f64::from(size.height))
}

/// The surface's sides as `u16`, as the sparse-strip renderers take
/// them.
fn sides(size: SurfaceSize) -> Result<(u16, u16), String> {
    match (u16::try_from(size.width), u16::try_from(size.height)) {
        (Ok(w), Ok(h)) => Ok((w, h)),
        _ => Err(format!(
            "a surface of {} × {} is past the sparse-strip renderers' sides",
            size.width, size.height
        )),
    }
}

/// Draws the background and `entries` on a sparse-strip context
/// (`vello_cpu::RenderContext` or `vello_hybrid::Scene`, whose drawing
/// calls are the same), as the module says.
macro_rules! draw_sparse {
    ($ctx:expr, $entries:expr, $background:expr, $size:expr, $scratch:expr) => {{
        let ctx = $ctx;
        ctx.set_transform(Affine::IDENTITY);
        ctx.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        ctx.set_paint(VelloColor::new(straight($background, 255)));
        ctx.fill_rect(&surface_rect($size));
        for e in $entries {
            match e {
                Entry::Fill(f) => {
                    bez_into(f.path, $scratch);
                    ctx.set_transform(kurbo_affine(&f.transform));
                    ctx.set_fill_rule(peniko_rule(f.rule));
                    ctx.set_paint(VelloColor::new(f.color));
                    ctx.fill_path($scratch);
                }
                Entry::PushLayer { opacity, .. } => {
                    ctx.push_opacity_layer(f32::from(*opacity) / 255.0)
                }
                Entry::PopLayer => ctx.pop_layer(),
            }
        }
    }};
}

/// A baseline renderer with its surface, made before timing.
pub(super) trait Baseline {
    /// The frame of `entries`: the renderer's scene built and rendered,
    /// to completion, without read-back.
    fn draw(&mut self, entries: &[Entry<'_>]) -> Result<(), String>;
    /// The last frame's pixels, premultiplied RGBA as `Target`'s.
    fn read(&mut self) -> Result<Vec<u8>, String>;
}

/// `vello_cpu` on its own pixmap.
pub(super) struct CpuBaseline {
    pub(super) ctx: vello_cpu::RenderContext,
    pub(super) resources: vello_cpu::Resources,
    pub(super) pixmap: vello_cpu::Pixmap,
    background: Color,
    size: SurfaceSize,
    scratch: BezPath,
}

impl CpuBaseline {
    pub(super) fn new(
        background: Color,
        size: SurfaceSize,
        threads: u16,
    ) -> Result<CpuBaseline, String> {
        if threads == 0 {
            return Err("vello_cpu: 0 threads".to_string());
        }
        let (w, h) = sides(size)?;
        let settings = vello_cpu::RenderSettings {
            level: vello_cpu::Level::try_detect().unwrap_or(vello_cpu::Level::baseline()),
            // 0 is vello_cpu's single-threaded mode; n > 0 is n worker
            // threads besides the calling thread.
            num_threads: if threads == 1 { 0 } else { threads },
        };
        Ok(CpuBaseline {
            ctx: vello_cpu::RenderContext::new_with(w, h, settings),
            resources: vello_cpu::Resources::new(),
            pixmap: vello_cpu::Pixmap::new(w, h),
            background,
            size,
            scratch: BezPath::new(),
        })
    }
}

impl Baseline for CpuBaseline {
    fn draw(&mut self, entries: &[Entry<'_>]) -> Result<(), String> {
        self.ctx.reset();
        draw_sparse!(
            &mut self.ctx,
            entries,
            self.background,
            self.size,
            &mut self.scratch
        );
        self.ctx.flush();
        self.ctx.render(&mut self.pixmap, &mut self.resources);
        Ok(())
    }

    fn read(&mut self) -> Result<Vec<u8>, String> {
        Ok(self.pixmap.data_as_u8_slice().to_vec())
    }
}

/// A `wgpu` device and queue on Metal, offscreen, with no debugging or
/// validation flags.
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    fn new() -> Result<Gpu, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::METAL;
        desc.flags = wgpu::InstanceFlags::empty();
        let instance = wgpu::Instance::new(desc);
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .map_err(|e| format!("no wgpu adapter: {e}"))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| format!("no wgpu device: {e}"))?;
        Ok(Gpu { device, queue })
    }

    /// Waits for the device's work to complete.
    fn wait(&self) -> Result<(), String> {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|e| format!("wgpu poll: {e}"))
    }

    /// An `Rgba8Unorm` texture of `size` with `usage` and `COPY_SRC`.
    fn texture(&self, size: SurfaceSize, usage: wgpu::TextureUsages) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: usage | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    /// The texture's bytes, row by row.
    fn read_back(&self, texture: &wgpu::Texture, size: SurfaceSize) -> Result<Vec<u8>, String> {
        let row = size.width * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(padded) * u64::from(size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.wait()?;
        rx.recv()
            .map_err(|e| format!("read-back: {e}"))?
            .map_err(|e| format!("read-back: {e}"))?;
        let data = slice.get_mapped_range();
        let mut out = Vec::with_capacity((row * size.height) as usize);
        for y in 0..size.height as usize {
            let s = y * padded as usize;
            out.extend_from_slice(&data[s..s + row as usize]);
        }
        Ok(out)
    }
}

/// `vello_hybrid` on its own `wgpu` device, rendering into a texture.
pub(super) struct HybridBaseline {
    gpu: Gpu,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    renderer: vello_hybrid::Renderer,
    pub(super) resources: vello_hybrid::Resources,
    pub(super) scene: vello_hybrid::Scene,
    background: Color,
    size: SurfaceSize,
    scratch: BezPath,
}

impl HybridBaseline {
    pub(super) fn new(background: Color, size: SurfaceSize) -> Result<HybridBaseline, String> {
        let (w, h) = sides(size)?;
        let gpu = Gpu::new()?;
        let texture = gpu.texture(size, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (renderer, resources) = vello_hybrid::Renderer::new(
            &gpu.device,
            &vello_hybrid::RenderTargetConfig {
                format: wgpu::TextureFormat::Rgba8Unorm,
                width: size.width,
                height: size.height,
            },
        );
        Ok(HybridBaseline {
            gpu,
            texture,
            view,
            renderer,
            resources,
            scene: vello_hybrid::Scene::new(w, h),
            background,
            size,
            scratch: BezPath::new(),
        })
    }

    /// Renders the scene to completion.
    pub(super) fn render(&mut self) -> Result<(), String> {
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer
            .render(
                &self.scene,
                &mut self.resources,
                &self.gpu.device,
                &self.gpu.queue,
                &mut encoder,
                &vello_hybrid::RenderSize {
                    width: self.size.width,
                    height: self.size.height,
                },
                &self.view,
                &vello_hybrid::TextureBindings::new(),
                vello_hybrid::ClearSettings::default(),
                vello_hybrid::RenderRegion::Full,
            )
            .map_err(|e| format!("vello_hybrid render: {e:?}"))?;
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.wait()
    }
}

impl Baseline for HybridBaseline {
    fn draw(&mut self, entries: &[Entry<'_>]) -> Result<(), String> {
        self.scene.reset();
        draw_sparse!(
            &mut self.scene,
            entries,
            self.background,
            self.size,
            &mut self.scratch
        );
        self.render()
    }

    fn read(&mut self) -> Result<Vec<u8>, String> {
        self.gpu.read_back(&self.texture, self.size)
    }
}

/// The compute `vello` on its own `wgpu` device, rendering into a
/// storage texture.
pub(super) struct ComputeBaseline {
    gpu: Gpu,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    renderer: vello::Renderer,
    pub(super) scene: vello::Scene,
    params: vello::RenderParams,
    background: Color,
    size: SurfaceSize,
    scratch: BezPath,
}

fn vello_color(c: [f32; 4]) -> vello::peniko::Color {
    vello::peniko::Color::new(c)
}

/// Encodes `entries` onto `sc`, each layer clipped at the identity to
/// its box of [`layer_boxes`] grown by `grow` on each side.
fn encode_vello(sc: &mut vello::Scene, entries: &[Entry<'_>], grow: f64, scratch: &mut BezPath) {
    let boxes = layer_boxes(entries);
    let mut layer = 0usize;
    for e in entries {
        match e {
            Entry::Fill(f) => {
                bez_into(f.path, scratch);
                sc.fill(
                    peniko_rule(f.rule),
                    kurbo_affine(&f.transform),
                    vello_color(f.color),
                    None,
                    &*scratch,
                );
            }
            Entry::PushLayer { opacity, .. } => {
                let clip = boxes[layer].inflate(grow, grow);
                layer += 1;
                sc.push_layer(
                    vello::peniko::Fill::NonZero,
                    vello::peniko::BlendMode::default(),
                    f32::from(*opacity) / 255.0,
                    Affine::IDENTITY,
                    &clip,
                );
            }
            Entry::PopLayer => sc.pop_layer(),
        }
    }
}

/// Premultiplies straight RGBA bytes, rounding to nearest.
fn premultiply(bytes: &mut [u8]) {
    for px in bytes.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        for c in &mut px[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
}

impl ComputeBaseline {
    pub(super) fn new(background: Color, size: SurfaceSize) -> Result<ComputeBaseline, String> {
        let gpu = Gpu::new()?;
        let texture = gpu.texture(size, wgpu::TextureUsages::STORAGE_BINDING);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let renderer = vello::Renderer::new(
            &gpu.device,
            vello::RendererOptions {
                antialiasing_support: vello::AaSupport {
                    area: true,
                    msaa8: false,
                    msaa16: false,
                },
                ..Default::default()
            },
        )
        .map_err(|e| format!("vello renderer: {e}"))?;
        Ok(ComputeBaseline {
            gpu,
            texture,
            view,
            renderer,
            scene: vello::Scene::new(),
            params: vello::RenderParams {
                base_color: vello::peniko::Color::TRANSPARENT,
                width: size.width,
                height: size.height,
                antialiasing_method: vello::AaConfig::Area,
            },
            background,
            size,
            scratch: BezPath::new(),
        })
    }

    /// Starts the frame's scene: reset, the background.
    pub(super) fn begin(&mut self) {
        self.scene.reset();
        self.scene.fill(
            vello::peniko::Fill::NonZero,
            Affine::IDENTITY,
            vello_color(straight(self.background, 255)),
            None,
            &surface_rect(self.size),
        );
    }

    /// Renders the scene to completion.
    pub(super) fn render(&mut self) -> Result<(), String> {
        self.renderer
            .render_to_texture(
                &self.gpu.device,
                &self.gpu.queue,
                &self.scene,
                &self.view,
                &self.params,
            )
            .map_err(|e| format!("vello render: {e}"))?;
        self.gpu.wait()
    }

    /// A `retransform` frame: the background, `content` appended under
    /// `view`'s transform, rendered to completion.
    fn draw_retransform(&mut self, content: &vello::Scene, view: &View) -> Result<(), String> {
        self.begin();
        self.scene.append(content, Some(view_affine(view)));
        self.render()
    }
}

impl Baseline for ComputeBaseline {
    fn draw(&mut self, entries: &[Entry<'_>]) -> Result<(), String> {
        self.begin();
        encode_vello(&mut self.scene, entries, 1.0, &mut self.scratch);
        self.render()
    }

    fn read(&mut self) -> Result<Vec<u8>, String> {
        let mut got = self.gpu.read_back(&self.texture, self.size)?;
        premultiply(&mut got);
        Ok(got)
    }
}

/// `view`'s transform from scene coordinates to pixels, as a `kurbo`
/// affine.
fn view_affine(view: &View) -> Affine {
    let l = view.matrix();
    let t = view.translation();
    Affine::new([l[0][0], l[1][0], l[0][1], l[1][1], t[0], t[1]])
}

/// The box of every point of `f`'s path, control points included,
/// under its transform; `None` without a point.
fn fill_box(f: &FillEntry<'_>) -> Option<kurbo::Rect> {
    let t = kurbo_affine(&f.transform);
    let mut b: Option<kurbo::Rect> = None;
    for cmd in &f.path.commands {
        let pts: &[spinext_core::Point] = match cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => std::slice::from_ref(p),
            PathCommand::QuadTo(c, p) => &[*c, *p],
            PathCommand::CubicTo(c1, c2, p) => &[*c1, *c2, *p],
            PathCommand::Close => &[],
        };
        for p in pts {
            let q = t * kurbo::Point::new(p.x, p.y);
            let r = kurbo::Rect::from_points(q, q);
            b = Some(b.map_or(r, |b| b.union(r)));
        }
    }
    b
}

/// Each layer's box, in the order of the layers' pushes: the union of
/// [`fill_box`] over the fills between its push and its pop, nested
/// layers' included; `Rect::ZERO` for a layer without a point. A push
/// without a pop is closed by the end of the list.
fn layer_boxes(entries: &[Entry<'_>]) -> Vec<kurbo::Rect> {
    let mut boxes: Vec<Option<kurbo::Rect>> = Vec::new();
    // The open layers' indices into `boxes`, outermost first.
    let mut open: Vec<usize> = Vec::new();
    let join = |a: Option<kurbo::Rect>, b: Option<kurbo::Rect>| match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, None) => a,
        (None, b) => b,
    };
    for e in entries {
        match e {
            Entry::Fill(f) => {
                if let Some(&top) = open.last() {
                    boxes[top] = join(boxes[top], fill_box(f));
                }
            }
            Entry::PushLayer { .. } => {
                open.push(boxes.len());
                boxes.push(None);
            }
            Entry::PopLayer => {
                if let Some(done) = open.pop()
                    && let Some(&parent) = open.last()
                {
                    boxes[parent] = join(boxes[parent], boxes[done]);
                }
            }
        }
    }
    while let Some(done) = open.pop() {
        if let Some(&parent) = open.last() {
            boxes[parent] = join(boxes[parent], boxes[done]);
        }
    }
    boxes
        .into_iter()
        .map(|b| b.unwrap_or(kurbo::Rect::ZERO))
        .collect()
}

/// The `retransform` content of `scene` for `views`: its entries in
/// scene coordinates (the identity view) encoded once, each layer's box
/// grown by one pixel at the views' smallest zoom.
fn retransform_content(scene: &DemoScene, views: &[View]) -> Result<vello::Scene, String> {
    let identity = View::new(1.0, 0.0, [0.0, 0.0]).ok_or("no identity view")?;
    let entries = translate(scene, &identity)?;
    let zoom = views.iter().map(|v| v.scale).fold(f64::INFINITY, f64::min);
    if !(zoom.is_finite() && zoom > 0.0) {
        return Err(format!("no smallest zoom among the views: {zoom}"));
    }
    let mut content = vello::Scene::new();
    encode_vello(&mut content, &entries, 1.0 / zoom, &mut BezPath::new());
    Ok(content)
}

/// One frame of `entries` on `b`, read back.
fn frame_of(b: &mut dyn Baseline, entries: &[Entry<'_>]) -> Result<Vec<u8>, String> {
    b.draw(entries)?;
    b.read()
}

/// `vello_cpu`'s frame of `entries` on a surface of `size` over
/// `background`, as RGBA bytes laid out as `spinext_core::Target`'s:
/// `threads` 1 is `vello_cpu`'s single-threaded mode, n above 1 is n
/// worker threads.
pub fn vello_cpu_frame(
    entries: &[Entry<'_>],
    background: Color,
    size: SurfaceSize,
    threads: u16,
) -> Result<Vec<u8>, String> {
    frame_of(&mut CpuBaseline::new(background, size, threads)?, entries)
}

/// `vello_hybrid`'s frame of `entries`, offscreen on its own `wgpu`
/// device, read back, laid out as [`vello_cpu_frame`]'s.
pub fn vello_hybrid_frame(
    entries: &[Entry<'_>],
    background: Color,
    size: SurfaceSize,
) -> Result<Vec<u8>, String> {
    frame_of(&mut HybridBaseline::new(background, size)?, entries)
}

/// The compute `vello`'s frame of `entries`, offscreen on its own `wgpu`
/// device, read back, laid out as [`vello_cpu_frame`]'s.
pub fn vello_frame(
    entries: &[Entry<'_>],
    background: Color,
    size: SurfaceSize,
) -> Result<Vec<u8>, String> {
    frame_of(&mut ComputeBaseline::new(background, size)?, entries)
}

// -------------------------------------------------------------- blocks

/// The check's items of a block whose frame at view A is `got`, against
/// `cpu`'s `want`; an error above [`DIFF_BOUND`].
fn check_items(
    block: &str,
    got: &[u8],
    want: &[u8],
    c: Counts,
    threads: u16,
    source: &str,
) -> Result<Vec<(String, String)>, String> {
    let d = pixel_diff(got, want).ok_or_else(|| {
        format!(
            "{block}: a frame of {} bytes against cpu's {}",
            got.len(),
            want.len()
        )
    })?;
    if d.share_over_32.is_nan() || d.share_over_32 > DIFF_BOUND {
        return Err(format!(
            "{block}: view A differs from cpu's: diff_mean {:.4}, diff_share_over_32 {:.6} \
             (bound {DIFF_BOUND})",
            d.mean, d.share_over_32
        ));
    }
    Ok(vec![
        ("diff_mean".into(), format!("{:.4}", d.mean)),
        (
            "diff_share_over_32".into(),
            format!("{:.6}", d.share_over_32),
        ),
        ("fills".into(), c.fills.to_string()),
        ("paths".into(), c.paths.to_string()),
        ("path_commands".into(), c.path_commands.to_string()),
        ("layers".into(), c.layers.to_string()),
        ("threads".into(), threads.to_string()),
        (
            "note".into(),
            format!(
                "zoom frames alternate views A and B; the check is view A read back once \
                 against cpu's (first preparation); scene file {source}"
            ),
        ),
    ])
}

/// The rows of a frame timed from `t0` and the thread CPU time `c0`.
pub(super) fn rows(t0: Instant, c0: u64) -> FrameOut {
    // The test aid's spin (`--busy-loop`), inside the timed region.
    super::busy::spin("frame", t0);
    let wall = t0.elapsed().as_secs_f64() * 1e6;
    let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
    FrameOut {
        rows: vec![
            ("frame_wall".to_string(), wall),
            ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
        ],
        gpu: None,
        traced: None,
    }
}

/// The `baselines` unit `unit`: its blocks, as the module says.
pub(super) fn baselines_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let samples = h.params.b2b_samples;
    let views = scripted_views(BenchKind::Zoom, u.home, u.dims)
        .ok_or_else(|| format!("baselines {unit}: no second view"))?;
    let scene = &u.demo;
    let first = translate(scene, &views[0]).map_err(|e| format!("baselines {unit}: {e}"))?;
    let c = counts(&first);
    let want = {
        let mut stage = Stage::new(RendererKind::Cpu)?;
        let mut target = Target::new(u.size);
        stage
            .draw_into(scene, &views[0], scene.background, h.tile(), &mut target)
            .map_err(|e| format!("baselines {unit} cpu: {e}"))?;
        target.into_bytes()
    };
    let device = MTLCreateSystemDefaultDevice()
        .ok_or_else(|| format!("baselines {unit}: no Metal device"))?;
    for (r, renderer) in RENDERERS.iter().enumerate() {
        let block = block_name(unit, renderer, "full");
        let (mut b, threads): (Box<dyn Baseline>, u16) = match r {
            0 => (Box::new(CpuBaseline::new(scene.background, u.size, 1)?), 1),
            1 => (Box::new(CpuBaseline::new(scene.background, u.size, 8)?), 8),
            2 => (Box::new(HybridBaseline::new(scene.background, u.size)?), 1),
            _ => (Box::new(ComputeBaseline::new(scene.background, u.size)?), 1),
        };
        let got = frame_of(b.as_mut(), &first).map_err(|e| format!("{block}: {e}"))?;
        let items = check_items(&block, &got, &want, c, threads, u.source)?;
        drop(got);
        // The timed frames continue the alternation: view B next.
        let mut next = 1usize;
        h.block(
            block.clone(),
            Pace::B2b,
            samples,
            &device,
            &mut FrameFn(|| {
                let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
                let t0 = Instant::now();
                let view = views[next];
                next ^= 1;
                let entries = translate(scene, &view)?;
                b.draw(&entries)?;
                drop(entries);
                Ok(rows(t0, c0))
            }),
            items,
        )?;
    }
    let block = block_name(unit, "vello", "retransform");
    let mut b = ComputeBaseline::new(scene.background, u.size)?;
    let content = retransform_content(scene, &views).map_err(|e| format!("{block}: {e}"))?;
    b.draw_retransform(&content, &views[0])
        .map_err(|e| format!("{block}: {e}"))?;
    let got = b.read().map_err(|e| format!("{block}: {e}"))?;
    let items = check_items(&block, &got, &want, c, 1, u.source)?;
    drop(got);
    let mut next = 1usize;
    h.block(
        block.clone(),
        Pace::B2b,
        samples,
        &device,
        &mut FrameFn(|| {
            let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
            let t0 = Instant::now();
            let view = views[next];
            next ^= 1;
            b.draw_retransform(&content, &view)?;
            Ok(rows(t0, c0))
        }),
        items,
    )
}

#[cfg(test)]
mod tests {
    //! The helpers the test files cannot reach. Mutations, each run and
    //! restored (D-19):
    //!
    //! - `translate`'s offset left out (`at` = the anchor alone): caught
    //!   by `an_instance_offset_moves_its_fill`;
    //! - a layer for every group, 255 included (`layer` = true): caught
    //!   by `nested_groups_open_and_close_as_r40_says`;
    //! - `counts`' paths counted per entry (`paths.len()` replaced by
    //!   `c.fills`): caught by `counts_by_hand`;
    //! - `premultiply` truncating (`+ 127` dropped): caught by
    //!   `premultiply_rounds_to_nearest`;
    //! - `fill_box` over end points only (control points skipped):
    //!   caught by `layer_boxes_by_hand`;
    //! - `layer_boxes` not passing a closed layer's box to its parent
    //!   (the join on `PopLayer` removed): caught by
    //!   `layer_boxes_by_hand`.

    use spinext_core::Group;

    use super::*;
    use crate::demo::frame::load_scene;
    use crate::demo::scenes::Home;

    /// Five rectangles, one per instance.
    const RECTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <rect x="0" y="0" width="10" height="10" fill="#ff0000"/>
  <rect x="10" y="0" width="10" height="10" fill="#00ff00"/>
  <rect x="20" y="0" width="10" height="10" fill="#0000ff"/>
  <rect x="30" y="0" width="10" height="10" fill="#808080"/>
  <path d="M 40 0 C 60 -30 70 30 50 10 Z" fill="#000000"/>
</svg>"##;

    fn rects() -> DemoScene {
        load_scene("rects", RECTS, Home::SceneSize, 0).unwrap()
    }

    fn identity() -> View {
        View::new(1.0, 0.0, [0.0, 0.0]).unwrap()
    }

    fn group(parent: u32, opacity: u8) -> Group {
        Group {
            parent,
            opacity,
            clip: None,
        }
    }

    /// The entries as letters: `F`n for the fill of instance n (by its
    /// order in the scene), `(`g for a layer of group g, `)` for a pop.
    fn shape(s: &DemoScene, entries: &[Entry<'_>]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Fill(f) => {
                    let k = s
                        .desc
                        .frame
                        .instances
                        .iter()
                        .position(|i| i.fill == f.fill)
                        .unwrap();
                    format!("F{k}")
                }
                Entry::PushLayer { group, .. } => format!("({group}"),
                Entry::PopLayer => ")".to_string(),
            })
            .collect()
    }

    /// Groups 1 (opacity 128), 2 inside 1 (255, no layer), 3 inside 2
    /// (100); instances in groups 1, 3, 2, 0, 1: the layers open and
    /// close as R40 opens and closes the groups, group 2 passing through,
    /// group 1 reopened after the root's instance.
    #[test]
    fn nested_groups_open_and_close_as_r40_says() {
        let mut s = rects();
        s.desc.frame.groups = vec![group(0, 128), group(1, 255), group(2, 100)];
        for (inst, g) in s.desc.frame.instances.iter_mut().zip([1, 3, 2, 0, 1]) {
            inst.group = g;
        }
        let list = translate(&s, &identity()).unwrap();
        assert_eq!(
            shape(&s, &list),
            [
                "(1", "F0", "(3", "F1", ")", "F2", ")", "F3", "(1", "F4", ")"
            ]
        );
        assert_eq!(
            list[0],
            Entry::PushLayer {
                group: 1,
                opacity: 128
            }
        );
        assert_eq!(
            list[2],
            Entry::PushLayer {
                group: 3,
                opacity: 100
            }
        );
    }

    /// An instance's offset (dx, dy), scene units, moves its fill's
    /// points with the anchor: p goes where the view puts a + d + p.
    #[test]
    fn an_instance_offset_moves_its_fill() {
        let mut s = rects();
        s.desc.frame.instances[2].dx = 7;
        s.desc.frame.instances[2].dy = -3;
        let mut view = identity();
        assert!(view.zoom_about(1.5, [50.0, 50.0]));
        assert!(view.rotate_about(0.3, [50.0, 50.0]));
        let list = translate(&s, &view).unwrap();
        let Entry::Fill(f) = list[2] else { panic!() };
        let a = s.anchors[&f.fill];
        let PathCommand::MoveTo(p) = f.path.commands[0] else {
            panic!()
        };
        let t = f.transform;
        let got = [
            t[0] * p.x + t[2] * p.y + t[4],
            t[1] * p.x + t[3] * p.y + t[5],
        ];
        let want = view.apply([a[0] + 7.0 + p.x, a[1] - 3.0 + p.y]);
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
            "{got:?} {want:?}"
        );
    }

    /// The counts of a list by hand: a path drawn twice counts once among
    /// the paths and twice among the commands.
    #[test]
    fn counts_by_hand() {
        let mut s = rects();
        s.desc.frame.groups = vec![group(0, 10)];
        s.desc.frame.instances[1].group = 1;
        let twice = s.desc.frame.instances[0];
        s.desc.frame.instances.push(twice);
        let list = translate(&s, &identity()).unwrap();
        let commands: usize = s.desc.frame.instances[..5]
            .iter()
            .map(|i| s.desc.fills[&i.fill].path.commands.len())
            .sum();
        let first = s.desc.fills[&twice.fill].path.commands.len();
        assert_eq!(
            counts(&list),
            Counts {
                fills: 6,
                paths: 5,
                path_commands: commands + first,
                layers: 1,
            }
        );
    }

    /// Premultiplying straight bytes rounds to nearest.
    #[test]
    fn premultiply_rounds_to_nearest() {
        let mut px = [255, 128, 1, 128, 200, 0, 255, 0, 3, 3, 3, 255];
        premultiply(&mut px);
        // 128·128/255 = 64.25, 1·128/255 = 0.502.
        assert_eq!(px, [128, 64, 1, 128, 0, 0, 0, 0, 3, 3, 3, 255]);
    }

    /// The layer boxes of a list by hand: a fill outside any layer
    /// (not counted), a layer holding a rectangle scaled by 2 and moved by
    /// (5, 5), and inside it a layer holding a cubic whose control points
    /// reach past its end points, to y = -20 and y = 20.
    #[test]
    fn layer_boxes_by_hand() {
        let mut outside = Path::new();
        outside.move_to(100.0, 100.0).line_to(120.0, 130.0).close();
        let mut rect = Path::new();
        rect.move_to(0.0, 0.0)
            .line_to(10.0, 0.0)
            .line_to(10.0, 10.0)
            .line_to(0.0, 10.0)
            .close();
        let mut curve = Path::new();
        curve
            .move_to(30.0, 0.0)
            .cubic_to(
                spinext_core::Point::new(40.0, -20.0),
                spinext_core::Point::new(50.0, 20.0),
                spinext_core::Point::new(60.0, 0.0),
            )
            .close();
        let fill = |id: u32, path: &'static Path, t: [f64; 6]| {
            Entry::Fill(FillEntry {
                fill: FillId(id),
                path,
                rule: FillRule::NonZero,
                color: [0.0, 0.0, 0.0, 1.0],
                transform: t,
            })
        };
        let (outside, rect, curve): (&'static Path, &'static Path, &'static Path) = (
            Box::leak(Box::new(outside)),
            Box::leak(Box::new(rect)),
            Box::leak(Box::new(curve)),
        );
        let id = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let list = [
            fill(0, outside, id),
            Entry::PushLayer {
                group: 1,
                opacity: 100,
            },
            fill(1, rect, [2.0, 0.0, 0.0, 2.0, 5.0, 5.0]),
            Entry::PushLayer {
                group: 2,
                opacity: 50,
            },
            fill(2, curve, id),
            Entry::PopLayer,
            Entry::PopLayer,
        ];
        assert_eq!(
            layer_boxes(&list),
            [
                kurbo::Rect::new(5.0, -20.0, 60.0, 25.0),
                kurbo::Rect::new(30.0, -20.0, 60.0, 20.0),
            ]
        );
        assert!(layer_boxes(&list[..1]).is_empty());
    }
}
