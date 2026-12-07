//! [`Renderer`] (window surface) and [`OffscreenRenderer`] (texture) over the shared engine.

use crate::engine::Engine;
use crate::types::{FontRole, FontWeight, Frame, RenderError};

fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    })
}

fn request_adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, RenderError> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        compatible_surface: surface,
        ..Default::default()
    }))
    .map_err(|e| RenderError::NoAdapter(e.to_string()))
}

/// Draws frames into a window surface.
pub struct Renderer {
    engine: Engine,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    // Keeps the instance alive as long as the surface.
    _instance: wgpu::Instance,
}

impl Renderer {
    /// Creates the instance, surface, adapter, device and pipelines.
    pub fn new(
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let instance = instance();
        let surface = instance
            .create_surface(target)
            .map_err(|e| RenderError::Surface(e.to_string()))?;
        let adapter = request_adapter(&instance, Some(&surface))?;
        let caps = surface.get_capabilities(&adapter);
        // Prefer a non-sRGB format so palette hex values come out unchanged.
        let format = [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ]
        .into_iter()
        .find(|f| caps.formats.contains(f))
        .or_else(|| caps.formats.first().copied())
        .ok_or_else(|| RenderError::Surface("surface reports no formats".into()))?;
        let (width, height) = (width.max(1), height.max(1));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        let engine = Engine::new(&adapter, format, (width, height))?;
        surface.configure(engine.device(), &config);
        Ok(Self {
            engine,
            surface,
            config,
            _instance: instance,
        })
    }

    /// Reconfigures the surface; ignores a zero size.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.engine.size = (width, height);
        self.surface.configure(self.engine.device(), &self.config);
    }

    /// Cell size in pixels for a monospace font size: advance of `M` by 1.2 × size, rounded up.
    pub fn cell_size(&mut self, font_size: f32) -> (f32, f32) {
        self.engine.cell_size(font_size)
    }

    /// Width in pixels of `text` on one line, `tracking` included (see [`crate::TextRun`]).
    pub fn measure(
        &mut self,
        text: &str,
        size: f32,
        role: FontRole,
        weight: FontWeight,
        tracking: f32,
    ) -> f32 {
        self.engine.measure(text, size, role, weight, tracking)
    }

    /// Sets the monospace family by name (ASCII case-insensitive); `None` restores the built-in
    /// preference. Returns `false` when `family` is not installed, in which case the built-in
    /// preference is used. Cell sizes and shaped text are dropped, so re-query `cell_size`.
    pub fn set_mono_family(&mut self, family: Option<&str>) -> bool {
        self.engine.set_mono_family(family)
    }

    /// Draws a frame and presents it. A lost or outdated surface is reconfigured and the frame
    /// skipped (`Ok`); a timeout or occluded window also skips quietly.
    pub fn render(&mut self, frame: &Frame) -> Result<(), RenderError> {
        use wgpu::CurrentSurfaceTexture as Cst;
        let (texture, suboptimal) = match self.surface.get_current_texture() {
            Cst::Success(t) => (t, false),
            Cst::Suboptimal(t) => (t, true),
            Cst::Timeout | Cst::Occluded => return Ok(()),
            Cst::Outdated | Cst::Lost => {
                self.surface.configure(self.engine.device(), &self.config);
                return Ok(());
            }
            Cst::Validation => {
                return Err(RenderError::Surface(
                    "validation error acquiring the surface texture".into(),
                ));
            }
        };
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let encoder = self.engine.encode(frame, &view)?;
        self.engine.queue().submit(Some(encoder.finish()));
        self.engine.queue().present(texture);
        self.engine.trim();
        if suboptimal {
            self.surface.configure(self.engine.device(), &self.config);
        }
        Ok(())
    }

    /// `"name (backend)"` of the adapter in use.
    pub fn adapter_info(&self) -> String {
        self.engine.adapter_info()
    }

    /// Drops the cached rows of a grid (when its session closes).
    pub fn forget_grid(&mut self, id: u64) {
        self.engine.forget_grid(id);
    }
}

/// Draws frames into an off-screen `Rgba8Unorm` texture (self-test and tests).
pub struct OffscreenRenderer {
    engine: Engine,
    texture: wgpu::Texture,
    width: u32,
    height: u32,
    _instance: wgpu::Instance,
}

impl OffscreenRenderer {
    /// Creates the engine and the target texture. `NoAdapter` when the machine has no adapter.
    pub fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        let (width, height) = (width.max(1), height.max(1));
        let instance = instance();
        let adapter = request_adapter(&instance, None)?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let engine = Engine::new(&adapter, format, (width, height))?;
        let texture = engine.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("menel offscreen"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Ok(Self {
            engine,
            texture,
            width,
            height,
            _instance: instance,
        })
    }

    /// Cell size in pixels for a monospace font size.
    pub fn cell_size(&mut self, font_size: f32) -> (f32, f32) {
        self.engine.cell_size(font_size)
    }

    /// Width in pixels of `text` on one line, `tracking` included (see [`crate::TextRun`]).
    pub fn measure(
        &mut self,
        text: &str,
        size: f32,
        role: FontRole,
        weight: FontWeight,
        tracking: f32,
    ) -> f32 {
        self.engine.measure(text, size, role, weight, tracking)
    }

    /// Draws a frame and returns `width * height * 4` RGBA bytes, rows without padding.
    pub fn render_to_rgba(&mut self, frame: &Frame) -> Result<Vec<u8>, RenderError> {
        let view = self
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.engine.encode(frame, &view)?;

        let unpadded = self.width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let readback = self.engine.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("menel readback"),
            size: u64::from(padded) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.engine.queue().submit(Some(encoder.finish()));
        self.engine.trim();

        let (tx, rx) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.engine
            .device()
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::Device(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::Device(e.to_string()))?
            .map_err(|e| RenderError::Device(e.to_string()))?;

        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|e| RenderError::Device(e.to_string()))?;
        let mut out = Vec::with_capacity((unpadded * self.height) as usize);
        for row in mapped.chunks(padded as usize).take(self.height as usize) {
            out.extend_from_slice(&row[..unpadded as usize]);
        }
        drop(mapped);
        readback.unmap();
        Ok(out)
    }

    /// `"name (backend)"` of the adapter in use.
    pub fn adapter_info(&self) -> String {
        self.engine.adapter_info()
    }
}
