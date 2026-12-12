// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The owned A/B frame images (design/002, "Image strategy").
//!
//! Persistent textures owned here rather than ephemeral surface textures:
//! ownership is what makes image ages deterministic. Freed by RAII drop.

use shapeland_frameloop::ImageId;

/// The pair of persistent frame textures the loop alternates between.
#[derive(Debug)]
pub(crate) struct FrameImages {
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: wgpu::TextureFormat,
}

impl FrameImages {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let make = |label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                // Render target for vello, blit source and destination for
                // the forward copies, readback, and copy-to-surface.
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let textures = [
            make("shapeland frame image A"),
            make("shapeland frame image B"),
        ];
        let views = [
            textures[0].create_view(&wgpu::TextureViewDescriptor::default()),
            textures[1].create_view(&wgpu::TextureViewDescriptor::default()),
        ];
        Self {
            textures,
            views,
            width,
            height,
            format,
        }
    }

    pub(crate) fn texture(&self, id: ImageId) -> &wgpu::Texture {
        &self.textures[id.0]
    }

    pub(crate) fn view(&self, id: ImageId) -> &wgpu::TextureView {
        &self.views[id.0]
    }
}
