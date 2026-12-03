//! Compositing on the CPU ([`cpu`]), plus the early Phase 0 GPU path behind
//! the `gpu` feature.

pub mod caption;
pub mod cpu;
pub mod family;
pub mod flow;
mod font;
pub mod gradient;
mod layout;
pub mod look;
pub mod reveal;
pub mod shape;
pub mod text;
pub mod visualizer;

#[cfg(feature = "gpu")]
use anyhow::{Context, Result};

/// A borrowed 8-bit planar YUV 4:2:0 picture. Strides may exceed the width.
pub struct Yuv420<'a> {
    pub width: u32,
    pub height: u32,
    pub planes: [&'a [u8]; 3],
    pub strides: [u32; 3],
    /// Per-pixel opacity at full resolution, with its stride. Opaque when `None`.
    pub alpha: Option<(&'a [u8], u32)>,
}

/// Where a layer lands on the canvas, in canvas fractions.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// Layer size relative to the canvas (1.0 = fills it).
    pub scale: [f32; 2],
    /// Layer center relative to the canvas center, in NDC (-1..1).
    pub offset: [f32; 2],
    pub opacity: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
            opacity: 1.0,
        }
    }
}

#[cfg(feature = "gpu")]
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    rect: [f32; 4],
    style: [f32; 4],
}

#[cfg(feature = "gpu")]
struct Source {
    size: (u32, u32),
    planes: [wgpu::Texture; 3],
    bind_group: wgpu::BindGroup,
}

#[cfg(feature = "gpu")]
pub struct Compositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    target: wgpu::Texture,
    target_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded_row: u32,
    width: u32,
    height: u32,
    source: Option<Source>,
    pub background: [f64; 4],
}

#[cfg(feature = "gpu")]
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[cfg(feature = "gpu")]
impl Compositor {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context(
            "no graphics adapter available (need Vulkan or OpenGL ES, hardware or software)",
        )?;
        let adapter_info = adapter.get_info();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .context("could not open graphics device")?;

        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(2),
                texture_entry(3),
                texture_entry(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("layer"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("layer"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("params"),
            size: size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let padded_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: padded_row as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Ok(Compositor {
            device,
            queue,
            adapter_info,
            pipeline,
            layout,
            sampler,
            params,
            target,
            target_view,
            readback,
            padded_row,
            width,
            height,
            source: None,
            background: [0.0, 0.0, 0.0, 1.0],
        })
    }

    /// Human-readable name of the device doing the rendering.
    pub fn adapter(&self) -> String {
        format!(
            "{} ({:?}, {:?})",
            self.adapter_info.name, self.adapter_info.device_type, self.adapter_info.backend
        )
    }

    fn source_for(&mut self, width: u32, height: u32) -> &Source {
        if self
            .source
            .as_ref()
            .is_none_or(|s| s.size != (width, height))
        {
            let plane = |w, h| {
                self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("plane"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::R8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
            let planes = [plane(width, height), plane(cw, ch), plane(cw, ch)];
            let views = planes
                .each_ref()
                .map(|t| t.create_view(&Default::default()));
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("layer"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&views[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&views[1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&views[2]),
                    },
                ],
            });
            self.source = Some(Source {
                size: (width, height),
                planes,
                bind_group,
            });
        }
        self.source.as_ref().unwrap()
    }

    /// Composites one frame and writes tightly packed RGBA rows into `out`
    /// (`width * height * 4` bytes).
    pub fn render(
        &mut self,
        frame: &Yuv420<'_>,
        placement: Placement,
        out: &mut [u8],
    ) -> Result<()> {
        let row = self.width as usize * 4;
        anyhow::ensure!(
            out.len() == row * self.height as usize,
            "output buffer has the wrong size"
        );

        self.source_for(frame.width, frame.height);
        let source = self.source.as_ref().unwrap();
        for (i, texture) in source.planes.iter().enumerate() {
            let size = texture.size();
            self.queue.write_texture(
                texture.as_image_copy(),
                frame.planes[i],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(frame.strides[i]),
                    rows_per_image: None,
                },
                size,
            );
        }
        let params = Params {
            rect: [
                placement.scale[0],
                placement.scale[1],
                placement.offset[0],
                placement.offset[1],
            ],
            style: [placement.opacity, 0.0, 0.0, 0.0],
        };
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let [r, g, b, a] = self.background;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &source.bind_group, &[]);
            pass.draw(0..4, 0..1);
        }
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: None,
                },
            },
            self.target.size(),
        );
        self.queue.submit([encoder.finish()]);

        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        {
            let data = slice.get_mapped_range()?;
            for (dst, src) in out
                .chunks_exact_mut(row)
                .zip(data.chunks_exact(self.padded_row as usize))
            {
                dst.copy_from_slice(&src[..row]);
            }
        }
        self.readback.unmap();
        Ok(())
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;

    #[test]
    fn renders_a_centered_gray_layer_over_the_background() {
        let (w, h) = (64u32, 36u32);
        let mut compositor = Compositor::new(w, h).unwrap();
        compositor.background = [1.0, 0.0, 0.0, 1.0];

        // Y=126 with neutral chroma is mid gray (128) in BT.709 limited range.
        let luma = vec![126u8; 32 * 18];
        let chroma = vec![128u8; 16 * 9];
        let frame = Yuv420 {
            width: 32,
            height: 18,
            planes: [&luma, &chroma, &chroma],
            strides: [32, 16, 16],
            alpha: None,
        };
        let mut out = vec![0u8; (w * h * 4) as usize];
        compositor
            .render(
                &frame,
                Placement {
                    scale: [0.5, 0.5],
                    ..Default::default()
                },
                &mut out,
            )
            .unwrap();

        let pixel = |x: u32, y: u32| &out[((y * w + x) * 4) as usize..][..4];
        assert_eq!(pixel(1, 1), [255, 0, 0, 255], "corner shows the background");
        let center = pixel(w / 2, h / 2);
        for channel in &center[..3] {
            assert!(
                channel.abs_diff(128) <= 1,
                "center is mid gray, got {center:?}"
            );
        }
    }
}
