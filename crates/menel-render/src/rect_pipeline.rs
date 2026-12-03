//! Instanced rounded-rectangle pipeline.

use std::borrow::Cow;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::types::{RectPrim, Rgba};

const SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    srgb: f32,
    pad: f32,
}
@group(0) @binding(0) var<uniform> screen: Screen;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) radius: f32,
    @location(4) border_color: vec4<f32>,
    @location(5) border_width: f32,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) radius: f32,
    @location(4) border_color: vec4<f32>,
    @location(5) border_width: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let local = corner * inst.size;
    let px = inst.pos + local;
    var out: VsOut;
    out.clip = vec4<f32>(px.x / screen.size.x * 2.0 - 1.0, 1.0 - px.y / screen.size.y * 2.0, 0.0, 1.0);
    out.local = local;
    out.size = inst.size;
    out.color = inst.color;
    out.radius = inst.radius;
    out.border_color = inst.border_color;
    out.border_width = inst.border_width;
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var alpha = in.color.a;
    var band = 0.0;
    if in.radius > 0.0 || in.border_width > 0.0 {
        let half = in.size * 0.5;
        let q = abs(in.local - half) - (half - vec2<f32>(in.radius));
        let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - in.radius;
        let cover = clamp(0.5 - d, 0.0, 1.0);
        alpha = alpha * cover;
        // The band is the part of the shape within border_width of its edge.
        band = in.border_color.a * cover * clamp(d + in.border_width + 0.5, 0.0, 1.0);
    }
    var rgb = in.color.rgb;
    var border_rgb = in.border_color.rgb;
    if screen.srgb > 0.5 {
        rgb = srgb_to_linear(rgb);
        border_rgb = srgb_to_linear(border_rgb);
    }
    if band <= 0.0 {
        return vec4<f32>(rgb, alpha);
    }
    // Border over fill, in straight alpha.
    let out_a = band + alpha * (1.0 - band);
    let out_rgb = (border_rgb * band + rgb * alpha * (1.0 - band)) / out_a;
    return vec4<f32>(out_rgb, out_a);
}
"#;

/// One rectangle as the GPU sees it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct RectInstance {
    pos: [f32; 2],
    size: [f32; 2],
    color: [u8; 4],
    radius: f32,
    border_color: [u8; 4],
    /// 0 when there is no visible border.
    border_width: f32,
}

impl RectInstance {
    /// Converts a primitive; `None` when it would draw nothing (a transparent fill with a
    /// visible border still draws).
    pub(crate) fn from_prim(p: &RectPrim) -> Option<Self> {
        let r = p.rect;
        if r.w <= 0.0 || r.h <= 0.0 {
            return None;
        }
        let border = p
            .border
            .filter(|b| b.width > 0.0 && b.color.a > 0)
            .map(|b| (b.width.min(r.w.min(r.h) / 2.0), b.color));
        if p.color.a == 0 && border.is_none() {
            return None;
        }
        let (border_width, border_color) = border.unwrap_or((0.0, Rgba::hex(0).with_alpha(0)));
        Some(Self {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            color: [p.color.r, p.color.g, p.color.b, p.color.a],
            radius: p.radius.clamp(0.0, r.w.min(r.h) / 2.0),
            border_color: [
                border_color.r,
                border_color.g,
                border_color.b,
                border_color.a,
            ],
            border_width,
        })
    }
}

pub(crate) struct RectPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    capacity: usize,
    srgb: bool,
}

impl RectPipeline {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let srgb = format.is_srgb();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("menel rects"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("menel rects screen"),
            contents: bytemuck::cast_slice(&[1.0f32, 1.0, if srgb { 1.0 } else { 0.0 }, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("menel rects layout"),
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
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("menel rects bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("menel rects pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2,
            1 => Float32x2,
            2 => Unorm8x4,
            3 => Float32,
            4 => Unorm8x4,
            5 => Float32,
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("menel rects pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<RectInstance>() as u64,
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
        let capacity = 256;
        Self {
            pipeline,
            uniform,
            bind_group,
            instances: Self::instance_buffer(device, capacity),
            capacity,
            srgb,
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("menel rect instances"),
            size: (capacity * size_of::<RectInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Uploads the screen size and all instances of the frame (one buffer, grown when needed).
    pub(crate) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        instances: &[RectInstance],
    ) {
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&[
                size.0 as f32,
                size.1 as f32,
                if self.srgb { 1.0 } else { 0.0 },
                0.0,
            ]),
        );
        if instances.len() > self.capacity {
            self.capacity = instances.len().next_power_of_two();
            self.instances = Self::instance_buffer(device, self.capacity);
        }
        if !instances.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(instances));
        }
    }

    /// Draws instances `range` of the uploaded buffer.
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..4, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Border, Rect};

    fn prim(fill: Rgba, border: Option<Border>) -> RectPrim {
        RectPrim {
            rect: Rect {
                x: 1.0,
                y: 2.0,
                w: 40.0,
                h: 20.0,
            },
            color: fill,
            radius: 4.0,
            border,
        }
    }

    fn border(width: f32, a: u8) -> Option<Border> {
        Some(Border {
            width,
            color: Rgba::hex(0x64C7D8).with_alpha(a),
        })
    }

    #[test]
    fn no_border_keeps_zero_width() {
        let i = RectInstance::from_prim(&prim(Rgba::hex(0x112233), None)).unwrap();
        assert_eq!(i.border_width, 0.0);
        assert_eq!(i.border_color, [0, 0, 0, 0]);
        assert_eq!(i.color, [0x11, 0x22, 0x33, 255]);
    }

    #[test]
    fn visible_border_is_encoded() {
        let i = RectInstance::from_prim(&prim(Rgba::hex(0x112233), border(2.0, 255))).unwrap();
        assert_eq!(i.border_width, 2.0);
        assert_eq!(i.border_color, [0x64, 0xC7, 0xD8, 255]);
    }

    #[test]
    fn transparent_fill_with_border_is_kept() {
        let clear = Rgba::hex(0).with_alpha(0);
        let i = RectInstance::from_prim(&prim(clear, border(1.0, 200))).unwrap();
        assert_eq!(i.color[3], 0);
        assert_eq!(i.border_width, 1.0);
    }

    #[test]
    fn invisible_borders_are_dropped() {
        let clear = Rgba::hex(0).with_alpha(0);
        assert!(RectInstance::from_prim(&prim(clear, border(1.0, 0))).is_none());
        assert!(RectInstance::from_prim(&prim(clear, border(0.0, 255))).is_none());
        let i = RectInstance::from_prim(&prim(Rgba::hex(1), border(0.0, 255))).unwrap();
        assert_eq!(i.border_width, 0.0);
    }

    #[test]
    fn border_width_is_capped_at_half_the_short_side() {
        let i = RectInstance::from_prim(&prim(Rgba::hex(1), border(50.0, 255))).unwrap();
        assert_eq!(i.border_width, 10.0);
    }
}
