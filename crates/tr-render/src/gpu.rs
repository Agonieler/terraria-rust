//! Native wgpu presentation for straight-alpha RGBA8 images and compiled quads.
//! The caller owns the surface and presents its texture after submission.

use crate::atlas::{CompiledFrame, GpuVertex, TextureAtlas};
use crate::software::RgbaImage;
use std::sync::Arc;

pub const SPRITE_SHADER_WGSL: &str = r#"
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var nearest_sampler: sampler;
struct Viewport {
    viewport_size: vec2<f32>,
    origin: vec2<f32>,
}
@group(1) @binding(0) var<uniform> view: Viewport;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) light: vec3<f32>,
}

@vertex
fn vs_main(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>,
           @location(2) color: vec4<f32>, @location(3) light: vec3<f32>) -> VertexOutput {
    let local = (pos - view.origin) / view.viewport_size;
    let ndc = local * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return VertexOutput(vec4<f32>(ndc, 0.0, 1.0), uv, color, light);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(atlas, nearest_sampler, in.uv);
    let rgba = texel * in.color * vec4<f32>(in.light, 1.0);
    if (rgba.a < 0.004) { discard; }
    return rgba;
}
"#;

pub const BLIT_SHADER_WGSL: &str = r#"
@group(0) @binding(0) var framebuffer: texture_2d<f32>;
@group(0) @binding(1) var nearest_sampler: sampler;
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VertexOutput {
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let ndc = uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return VertexOutput(vec4<f32>(ndc, 0.0, 1.0), uv);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(framebuffer, nearest_sampler, in.uv);
}
"#;

pub const SPRITE_VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: GpuVertex::STRIDE as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![
        0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x3
    ],
};

struct Pipeline {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    render: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl Pipeline {
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        source: &'static str,
        buffers: &[wgpu::VertexBufferLayout<'_>],
        topology: wgpu::PrimitiveTopology,
        blend: Option<wgpu::BlendState>,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RGBA8 shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let render = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("RGBA8 pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            device,
            queue,
            format,
            render,
            sampler,
        }
    }

    fn submit(
        &self,
        view: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
        draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            draw(&mut pass);
        }
        self.queue.submit([encoder.finish()]);
    }
}

struct SampledImage {
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
}

impl SampledImage {
    fn new(pipeline: &Pipeline, width: u32, height: u32) -> Self {
        // Match the target transfer function so an sRGB swapchain does not
        // apply a second gamma conversion to the software renderer's bytes.
        let format = if pipeline.format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let texture = pipeline.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("RGBA8 upload"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let group = pipeline
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RGBA8 image and sampler"),
                layout: &pipeline.render.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                    },
                ],
            });
        Self { texture, group }
    }

    fn upload(&self, queue: &wgpu::Queue, pixels: &[u8]) {
        // write_texture accepts tightly packed rows even for odd widths.
        queue.write_texture(
            self.texture.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(self.texture.width() * 4),
                ..Default::default()
            },
            self.texture.size(),
        );
    }
}

/// A four-vertex fullscreen strip. The upload texture is reused across frames.
pub struct GpuFramebufferBlitter {
    pipeline: Pipeline,
    image: Option<SampledImage>,
}

impl GpuFramebufferBlitter {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self::with_blend(device, queue, format, None)
    }

    fn with_blend(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        blend: Option<wgpu::BlendState>,
    ) -> Self {
        Self {
            pipeline: Pipeline::new(
                device,
                queue,
                format,
                BLIT_SHADER_WGSL,
                &[],
                wgpu::PrimitiveTopology::TriangleStrip,
                blend,
            ),
            image: None,
        }
    }

    fn upload(&mut self, image: &RgbaImage) {
        if image.bounds().is_empty() {
            self.image = None;
            return;
        }
        let (width, height) = (image.width, image.height);
        if self
            .image
            .as_ref()
            .is_none_or(|old| old.texture.width() != width || old.texture.height() != height)
        {
            self.image = Some(SampledImage::new(&self.pipeline, width, height));
        }
        self.image
            .as_ref()
            .unwrap()
            .upload(&self.pipeline.queue, &image.pixels);
    }

    fn draw(&self, view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) {
        let Some(target) = &self.image else { return };
        let pipeline = &self.pipeline;
        pipeline.submit(view, load, |pass| {
            pass.set_pipeline(&pipeline.render);
            pass.set_bind_group(0, &target.group, &[]);
            pass.draw(0..4, 0..1);
        });
    }

    pub fn present_rgba(&mut self, view: &wgpu::TextureView, image: &RgbaImage) {
        self.upload(image);
        self.draw(view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
    }
}

/// A growable vertex or index buffer. Serialize directly into staging memory.
struct StreamBuffer {
    buffer: wgpu::Buffer,
}

impl StreamBuffer {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages, size: u64) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprite stream"),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                size,
                mapped_at_creation: false,
            }),
        }
    }

    fn write<T, const N: usize>(
        &mut self,
        pipeline: &Pipeline,
        items: &[T],
        encode: impl Fn(&T) -> [u8; N],
    ) {
        let size = (items.len() * N) as u64;
        if self.buffer.size() < size {
            *self = Self::new(
                &pipeline.device,
                self.buffer.usage(),
                size.next_power_of_two(),
            );
        }
        let mut staging = pipeline
            .queue
            .write_buffer_with(&self.buffer, 0, wgpu::BufferSize::new(size).unwrap())
            .unwrap();
        for (dst, item) in staging.chunks_exact_mut(N).zip(items) {
            dst.copy_from_slice(&encode(item));
        }
    }
}

/// Indexed, alpha-blended draw batches with one texture binding per atlas page.
pub struct GpuSpritePipeline {
    pipeline: Pipeline,
    viewport: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    vertices: StreamBuffer,
    indices: StreamBuffer,
    pages: Vec<(Arc<()>, SampledImage)>,
}

impl GpuSpritePipeline {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let vertices = StreamBuffer::new(&device, wgpu::BufferUsages::VERTEX, 4);
        let indices = StreamBuffer::new(&device, wgpu::BufferUsages::INDEX, 4);
        let pipeline = Pipeline::new(
            device,
            queue,
            format,
            SPRITE_SHADER_WGSL,
            &[SPRITE_VERTEX_LAYOUT],
            wgpu::PrimitiveTopology::TriangleList,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        let viewport = pipeline.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport size and origin"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = pipeline
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sprite viewport"),
                layout: &pipeline.render.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: viewport.as_entire_binding(),
                }],
            });
        Self {
            pipeline,
            viewport,
            view_group,
            vertices,
            indices,
            pages: Vec::new(),
        }
    }

    fn sync_pages(&mut self, atlas: &TextureAtlas) {
        let (width, height) = atlas.page_dimensions();
        if self.pages.first().is_some_and(|(_, page)| {
            page.texture.width() != width || page.texture.height() != height
        }) {
            self.pages.clear();
        }
        self.pages.truncate(atlas.page_count());
        for i in 0..atlas.page_count() {
            let revision = atlas.page_revision(i as u16);
            if let Some((old, _)) = self.pages.get_mut(i) {
                if Arc::ptr_eq(old, revision) {
                    continue;
                }
                *old = revision.clone();
            } else {
                self.pages.push((
                    revision.clone(),
                    SampledImage::new(&self.pipeline, width, height),
                ));
            }
            self.pages[i]
                .1
                .upload(&self.pipeline.queue, atlas.page_pixels(i as u16).unwrap());
        }
    }

    /// Record a bundle for a single-sample color pass. Submit it before the
    /// next call, which reuses the same viewport, vertex and index buffers.
    pub fn draw_compiled_frame(
        &mut self,
        frame: &CompiledFrame,
        atlas: &TextureAtlas,
    ) -> wgpu::RenderBundle {
        self.sync_pages(atlas);
        let pipeline = &self.pipeline;
        let mut bundle =
            pipeline
                .device
                .create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                    label: Some("sprite batches"),
                    color_formats: &[Some(pipeline.format)],
                    depth_stencil: None,
                    sample_count: 1,
                    multiview: None,
                });
        let rect = frame.viewport;
        if !rect.is_empty() && !frame.vertices.is_empty() && !frame.indices.is_empty() {
            let values = [
                rect.width as f32,
                rect.height as f32,
                rect.x as f32,
                rect.y as f32,
            ];
            pipeline.queue.write_buffer(
                &self.viewport,
                0,
                values.map(f32::to_le_bytes).as_flattened(),
            );
            self.vertices
                .write(pipeline, &frame.vertices, GpuVertex::to_le_bytes);
            self.indices
                .write(pipeline, &frame.indices, |i| i.to_le_bytes());
            bundle.set_pipeline(&pipeline.render);
            bundle.set_bind_group(1, &self.view_group, &[]);
            bundle.set_vertex_buffer(0, self.vertices.buffer.slice(..));
            bundle.set_index_buffer(self.indices.buffer.slice(..), wgpu::IndexFormat::Uint32);
            for batch in &frame.batches {
                let (_, page) = &self.pages[usize::from(batch.atlas_page)];
                bundle.set_bind_group(0, &page.group, &[]);
                bundle.draw_indexed(batch.index_range(), 0, 0..1);
            }
        }
        bundle.finish(&Default::default())
    }
}

/// Owns both presentation paths for one device and surface format.
pub struct WgpuRenderer {
    sprites: GpuSpritePipeline,
    blitter: GpuFramebufferBlitter,
    overlay: GpuFramebufferBlitter,
}

impl WgpuRenderer {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        surface_format: wgpu::TextureFormat,
    ) -> Self {
        Self {
            sprites: GpuSpritePipeline::new(device.clone(), queue.clone(), surface_format),
            blitter: GpuFramebufferBlitter::new(device.clone(), queue.clone(), surface_format),
            overlay: GpuFramebufferBlitter::with_blend(
                device,
                queue,
                surface_format,
                Some(wgpu::BlendState::ALPHA_BLENDING),
            ),
        }
    }

    pub fn upload_atlas_pages(&mut self, atlas: &mut TextureAtlas) {
        self.sprites.sync_pages(atlas);
        atlas.take_dirty_pages();
    }

    pub fn present_rgba(&mut self, view: &wgpu::TextureView, image: &RgbaImage) {
        self.blitter.present_rgba(view, image);
    }

    /// Blend straight-alpha UI pixels over a previously submitted world pass.
    pub fn present_rgba_overlay(&mut self, view: &wgpu::TextureView, image: &RgbaImage) {
        self.overlay.upload(image);
        self.redraw_rgba_overlay(view);
    }

    /// Reuse the last overlay without rasterizing or uploading it again.
    pub fn redraw_rgba_overlay(&self, view: &wgpu::TextureView) {
        self.overlay.draw(view, wgpu::LoadOp::Load);
    }

    pub fn present_compiled_frame(
        &mut self,
        view: &wgpu::TextureView,
        frame: &CompiledFrame,
        atlas: &mut TextureAtlas,
    ) {
        let bundle = self.sprites.draw_compiled_frame(frame, atlas);
        atlas.take_dirty_pages();
        let [r, g, b, a] = frame.clear_color.map(f64::from);
        self.sprites.pipeline.submit(
            view,
            wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
            |pass| {
                pass.execute_bundles([&bundle]);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::naga::{
        ShaderStage,
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };

    #[test]
    fn both_wgsl_programs_validate_without_a_device() {
        for source in [SPRITE_SHADER_WGSL, BLIT_SHADER_WGSL] {
            let module = wgsl::parse_str(source).unwrap();
            Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(&module)
                .unwrap();
            let entries: Vec<_> = module
                .entry_points
                .iter()
                .map(|e| (e.name.as_str(), e.stage))
                .collect();
            assert_eq!(
                entries,
                [
                    ("vs_main", ShaderStage::Vertex),
                    ("fs_main", ShaderStage::Fragment)
                ]
            );
        }
    }

    #[test]
    fn layout_matches_serialized_vertex_fields() {
        let layout = SPRITE_VERTEX_LAYOUT;
        let v = GpuVertex {
            pos: [1., 2.],
            uv: [3., 4.],
            color: [5., 6., 7., 8.],
            light: [9., 10., 11.],
        };
        let bytes = v.to_le_bytes();
        assert_eq!(layout.array_stride, 44);
        assert_eq!(layout.array_stride as usize, bytes.len());
        assert_eq!(layout.attributes.len(), 4);
        for (i, (offset, fields)) in [(0, &v.pos[..]), (8, &v.uv), (16, &v.color), (32, &v.light)]
            .into_iter()
            .enumerate()
        {
            let attribute = layout.attributes[i];
            assert_eq!(attribute.shader_location, i as u32);
            assert_eq!(attribute.offset as usize, offset);
            assert_eq!(attribute.format.size() as usize, fields.len() * 4);
            for (chunk, field) in bytes[offset..].chunks_exact(4).zip(fields) {
                assert_eq!(chunk, field.to_le_bytes());
            }
        }
    }
}
