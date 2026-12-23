// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Device acquisition and the copy-to-surface presentation shim.
//!
//! Owning the A/B textures (design/002, "Image strategy") means the surface
//! is nothing but a place to copy the finished frame; all wgpu handles stay
//! private to this crate.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

/// The wgpu instance/adapter/device/queue bundle. Opaque outside this crate.
#[derive(Debug)]
pub struct Gpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) adapter: wgpu::Adapter,
    /// Bytes written since the last submit. An atomic only to be changed
    /// through a shared reference.
    unsubmitted: AtomicU64,
    /// Kept so the instance outlives everything created from it.
    _instance: wgpu::Instance,
}

/// Why GPU setup failed. Headless callers treat `NoAdapter` as "skip".
#[derive(Debug)]
pub enum GpuError {
    /// No usable GPU adapter (e.g. a CI runner without a GPU).
    NoAdapter,
    /// The adapter refused to give us a device.
    NoDevice(String),
    /// Surface creation or configuration failed.
    Surface(String),
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no usable GPU adapter"),
            Self::NoDevice(e) => write!(f, "adapter gave no device: {e}"),
            Self::Surface(e) => write!(f, "surface setup failed: {e}"),
        }
    }
}

impl std::error::Error for GpuError {}

impl Gpu {
    /// Acquires a GPU with no surface, for headless rendering and tests.
    ///
    /// `Err(GpuError::NoAdapter)` is the expected outcome on GPU-less CI;
    /// tests skip loudly on it (design/002, "Headless tests and goldens").
    pub fn headless() -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        Self::from_instance(instance, None)
    }

    /// Acquires a GPU able to present to `window`, plus the surface itself,
    /// configured at `width`x`height`.
    pub fn windowed(
        window: Arc<impl HasWindowHandle + HasDisplayHandle + Send + Sync + 'static>,
        width: u32,
        height: u32,
    ) -> Result<(Self, PresentSurface), GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window)
            .map_err(|e| GpuError::Surface(e.to_string()))?;
        let gpu = Self::from_instance(instance, Some(&surface))?;

        let caps = surface.get_capabilities(&gpu.adapter);
        // Prefer a non-sRGB format: vello_hybrid writes sRGB-encoded bytes,
        // and byte-copies between our images and the surface must not invite
        // any implicit conversion.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .ok_or_else(|| GpuError::Surface("no non-sRGB surface format".into()))?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
        };
        surface.configure(&gpu.device, &config);
        Ok((gpu, PresentSurface { surface, config }))
    }

    fn from_instance(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, GpuError> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            force_fallback_adapter: false,
            compatible_surface,
        }))
        .map_err(|_| GpuError::NoAdapter)?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| GpuError::NoDevice(e.to_string()))?;
        Ok(Self {
            device,
            queue,
            adapter,
            unsubmitted: AtomicU64::new(0),
            _instance: instance,
        })
    }

    /// Writes all texels of a four-byte texture, tightly packed rows. The
    /// queue orders the write after the work submitted so far and before the
    /// next. wgpu keeps a copy of the bytes until then, so they are counted
    /// ([`unsubmitted_bytes`](Self::unsubmitted_bytes)). Never submits by
    /// itself: the caller decides when enough is waiting.
    pub(crate) fn write_texels(&self, texture: &wgpu::Texture, bytes: &[u8]) {
        self.queue.write_texture(
            texture.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * texture.width()),
                rows_per_image: None,
            },
            texture.size(),
        );
        self.unsubmitted
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
    }

    /// Submits work, and with it everything written so far. An empty list
    /// submits the writes alone.
    pub(crate) fn submit(&self, commands: impl IntoIterator<Item = wgpu::CommandBuffer>) {
        self.queue.submit(commands);
        self.unsubmitted.store(0, Ordering::Relaxed);
    }

    /// The bytes written with [`write_texels`](Self::write_texels) since the
    /// last [`submit`](Self::submit).
    pub(crate) fn unsubmitted_bytes(&self) -> u64 {
        self.unsubmitted.load(Ordering::Relaxed)
    }

    /// The textures and the texture views that exist on this GPU.
    #[cfg(test)]
    pub(crate) fn live_textures(&self) -> (usize, usize) {
        let report = self._instance.generate_report().expect("a native backend");
        (
            report.hub.textures.num_kept_from_user,
            report.hub.texture_views.num_kept_from_user,
        )
    }

    /// A short human-readable description of the adapter, for logs.
    pub fn adapter_summary(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?})", info.name, info.backend)
    }
}

/// The window surface plus its configuration: purely a presentation target.
#[derive(Debug)]
pub struct PresentSurface {
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) config: wgpu::SurfaceConfiguration,
}

impl PresentSurface {
    /// The texture format frames must be in to be copied to this surface.
    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// Reconfigures the surface after a window resize.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        self.surface.configure(&gpu.device, &self.config);
    }
}
