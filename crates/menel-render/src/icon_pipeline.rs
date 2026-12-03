//! Textured-quad pipeline for [`IconPrim`]s. Each `(icon, size, colour)` is rasterised once by
//! [`crate::icons`] and kept as its own small texture; a frame draws one quad per icon.

use std::borrow::Cow;
use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::icons;
use crate::types::{Icon, IconPrim};

const SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    srgb: f32,
    pad: f32,
}
@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: f32,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let px = inst.pos + corner * inst.size;
    var out: VsOut;
    out.clip = vec4<f32>(px.x / screen.size.x * 2.0 - 1.0, 1.0 - px.y / screen.size.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(tex, samp, in.uv);
    var rgb = texel.rgb;
    if screen.srgb > 0.5 {
        rgb = srgb_to_linear(rgb);
    }
    return vec4<f32>(rgb, texel.a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct IconInstance {
    pos: [f32; 2],
    size: f32,
}

type Key = (Icon, u32, [u8; 4]);

struct Cached {
    bind_group: wgpu::BindGroup,
    last_used: u64,
}

pub(crate) struct IconPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    screen_group: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    instances: wgpu::Buffer,
    capacity: usize,
    srgb: bool,
    cache: HashMap<Key, Cached>,
    /// Texture key of each uploaded instance, in draw order.
    draws: Vec<Key>,
    frame: u64,
}

impl IconPipeline {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let srgb = format.is_srgb();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("menel icons"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("menel icons screen"),
            contents: bytemuck::cast_slice(&[1.0f32, 1.0, if srgb { 1.0 } else { 0.0 }, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("menel icons screen layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let screen_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("menel icons screen group"),
            layout: &screen_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("menel icons texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("menel icons sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("menel icons pipeline layout"),
            bind_group_layouts: &[Some(&screen_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("menel icons pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<IconInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let capacity = 64;
        Self {
            pipeline,
            uniform,
            screen_group,
            texture_layout,
            sampler,
            instances: Self::instance_buffer(device, capacity),
            capacity,
            srgb,
            cache: HashMap::new(),
            draws: Vec::new(),
            frame: 0,
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("menel icon instances"),
            size: (capacity * size_of::<IconInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Rasterises the icons not cached yet and uploads this frame's instances. Call once per
    /// frame, before [`Self::render`].
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport_size: (u32, u32),
        icons: &[IconPrim],
    ) {
        self.frame += 1;
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&[
                viewport_size.0 as f32,
                viewport_size.1 as f32,
                if self.srgb { 1.0 } else { 0.0 },
                0.0,
            ]),
        );

        self.draws.clear();
        let mut instances = Vec::with_capacity(icons.len());
        for prim in icons {
            let r = prim.rect;
            let side = r.w.min(r.h).round();
            if side < 1.0 || prim.color.a == 0 {
                continue;
            }
            let size = side as u32;
            let key = (
                prim.icon,
                size,
                [prim.color.r, prim.color.g, prim.color.b, prim.color.a],
            );
            if !self.touch(key) {
                let cached = self.upload(device, queue, key, prim);
                self.cache.insert(key, cached);
            }
            // Whole-pixel origin keeps texels aligned with screen pixels (no blur).
            instances.push(IconInstance {
                pos: [
                    (r.x + (r.w - side) / 2.0).round(),
                    (r.y + (r.h - side) / 2.0).round(),
                ],
                size: side,
            });
            self.draws.push(key);
        }

        if instances.len() > self.capacity {
            self.capacity = instances.len().next_power_of_two();
            self.instances = Self::instance_buffer(device, self.capacity);
        }
        if !instances.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&instances));
        }
    }

    fn touch(&mut self, key: Key) -> bool {
        match self.cache.get_mut(&key) {
            Some(c) => {
                c.last_used = self.frame;
                true
            }
            None => false,
        }
    }

    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: Key,
        prim: &IconPrim,
    ) -> Cached {
        let size = key.1;
        let pixels = icons::rasterize(prim.icon, size, prim.color);
        let extent = wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("menel icon"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size * 4),
                rows_per_image: Some(size),
            },
            extent,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("menel icon bind group"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Cached {
            bind_group,
            last_used: self.frame,
        }
    }

    /// Draws the icons uploaded by the last [`Self::prepare`].
    pub(crate) fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.draws.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.screen_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        for (i, key) in self.draws.iter().enumerate() {
            if let Some(c) = self.cache.get(key) {
                pass.set_bind_group(1, &c.bind_group, &[]);
                pass.draw(0..4, i as u32..i as u32 + 1);
            }
        }
    }

    /// Drops textures the last frame did not use; call once per frame after `prepare` so sizes
    /// left behind by a scale change do not accumulate.
    pub(crate) fn trim(&mut self) {
        let frame = self.frame;
        self.cache.retain(|_, c| c.last_used == frame);
    }
}
