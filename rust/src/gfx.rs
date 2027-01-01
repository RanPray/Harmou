//! Draws one list of quads per frame, straight to the screen. After Androi's renderer (GPL-3.0), without its glass.
use crate::atlas::{self, Atlas};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Quad {
    pub rect: [f32; 4],
    pub data: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
    /// Radius, kind (see shape.wgsl), softness, phase.
    pub params: [f32; 4],
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    globals: wgpu::Buffer,
    atlas: wgpu::Texture,
    group: wgpu::BindGroup,
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    pipe: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    quads: Option<(wgpu::Buffer, u64)>,
}

/// The adapter and device for a surface, or for pictures without one.
pub async fn device(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::LowPower, compatible_surface: surface, ..Default::default() })
        .await
        .map_err(|e| e.to_string())?;
    let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor { label: Some("harmou"), required_limits: limits, memory_hints: wgpu::MemoryHints::MemoryUsage, ..Default::default() })
        .await
        .map_err(|e| e.to_string())?;
    Ok((adapter, device, queue))
}

pub fn instance(display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>) -> wgpu::Instance {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    d.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    d.display = display;
    wgpu::Instance::new(d)
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let globals = device.create_buffer(&wgpu::BufferDescriptor { label: Some("globals"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d { width: atlas::SIZE, height: atlas::SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shape"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shape"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&atlas.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shape"), source: wgpu::ShaderSource::Wgsl(include_str!("shape.wgsl").into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        Renderer { device, queue, globals, atlas, group, layout, shader, pipe: None, quads: None }
    }

    fn pipe(&mut self, format: wgpu::TextureFormat) {
        if matches!(&self.pipe, Some((f, _)) if *f == format) { return; }
        let attributes: Vec<_> = (0..5).map(|i| wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16 * i as u64, shader_location: i }).collect();
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let pipe = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shape"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Quad>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState { color: over, alpha: over }), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipe = Some((format, pipe));
    }

    /// Draws `quads` over `clear` into `view`, which is `w` x `h` pixels.
    pub fn render(&mut self, view: &wgpu::TextureView, format: wgpu::TextureFormat, (w, h): (u32, u32), clear: [f32; 4], quads: &[Quad], atlas: &mut Atlas) {
        self.pipe(format);
        if std::mem::take(&mut atlas.dirty) {
            self.queue.write_texture(
                self.atlas.as_image_copy(),
                &atlas.data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(atlas::SIZE), rows_per_image: Some(atlas::SIZE) },
                self.atlas.size(),
            );
        }
        let srgb = format.has_srgb_suffix();
        self.queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&[w as f32, h as f32, srgb as u8 as f32, 0.0]));
        let bytes: &[u8] = bytemuck::cast_slice(quads);
        if !matches!(&self.quads, Some((_, room)) if *room >= bytes.len() as u64) {
            let size = (bytes.len() as u64).next_power_of_two().max(4096);
            let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("quads"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.quads = Some((b, size));
        }
        let buffer = &self.quads.as_ref().unwrap().0;
        self.queue.write_buffer(buffer, 0, bytes);
        let c = clear.map(|v| if srgb { v.powf(2.2) } else { v } as f64);
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: c[0], g: c[1], b: c[2], a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            p.set_pipeline(&self.pipe.as_ref().unwrap().1);
            p.set_bind_group(0, &self.group, &[]);
            p.set_vertex_buffer(0, buffer.slice(..));
            p.draw(0..6, 0..quads.len() as u32);
        }
        self.queue.submit([enc.finish()]);
    }
}
