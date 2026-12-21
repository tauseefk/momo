mod brush;
mod export;
mod quad;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

use anyhow::Context as _;
use brush::Brush;
pub use brush::LiveStroke;
pub(crate) use export::encode_png;
use quad::{Quad, View};
use wgpu::CurrentSurfaceTexture;

use crate::document::{HEIGHT, INSET, WIDTH};

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pub brush: Brush,
    pub paper: u32,
    quad: Quad,
    presented: Option<View>,
}

impl Renderer {
    /// # Errors
    /// Returns an error if no compatible adapter, device or canvas format is available.
    pub async fn new(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
    ) -> anyhow::Result<Self> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await?;
        let mut descriptor = wgpu::DeviceDescriptor::default();
        if adapter.get_info().backend == wgpu::Backend::Gl {
            descriptor.required_limits =
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        }
        let (device, queue) = adapter.request_device(&descriptor).await?;
        let mut config = surface
            .get_default_config(&adapter, 0, 0)
            .context("Unsupported canvas surface")?;
        // The brush writes sRGB bytes, so the quad must not encode them a second time.
        config.format = config.format.remove_srgb_suffix();
        anyhow::ensure!(
            matches!(
                config.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            ),
            "Unsupported canvas format: {:?}",
            config.format
        );

        let brush = Brush::new(&device);
        let quad = Quad::new(&device, &brush.canvas, config.format);
        Ok(Self {
            device,
            queue,
            surface,
            config,
            brush,
            paper: 0xff_f0_bc,
            quad,
            presented: None,
        })
    }

    /// Upload straight RGBA8 once on load or when the selected border changes.
    ///
    /// # Errors
    /// Rejects an incorrect byte count before changing the current border.
    pub fn set_border(&mut self, rgba: &[u8]) -> anyhow::Result<()> {
        self.quad.set_border(&self.queue, rgba)?;
        self.presented = None;
        Ok(())
    }

    /// `rect` is the normalized stamp origin and size on the physical surface.
    /// `desk_origin` is a grid dot center in logical pixels relative to that surface.
    ///
    /// # Errors
    /// Returns an error if the surface can no longer provide a frame.
    pub fn draw(
        &mut self,
        width: u32,
        height: u32,
        rect: [f32; 4],
        scale: f32,
        desk_origin: [f32; 2],
    ) -> anyhow::Result<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let view = View {
            rect,
            scale,
            desk_origin,
            paper: self.paper,
        };
        if (width, height) != (self.config.width, self.config.height) {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.presented = None;
        } else if self.presented == Some(view) && !self.brush.is_dirty() {
            // Moving the brush cursor and changing swatches only redraw GPUI.
            return Ok(());
        }
        let frame = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) | CurrentSurfaceTexture::Suboptimal(frame) => {
                frame
            }
            CurrentSurfaceTexture::Occluded => return Ok(()),
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                self.presented = None;
                return Ok(());
            }
            error => anyhow::bail!("Failed to acquire canvas frame: {error:?}"),
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.brush.draw(&self.device, &mut encoder);
        self.quad.draw(&self.queue, &mut encoder, &target, view);
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        self.presented = Some(view);
        Ok(())
    }
}

fn canvas_descriptor() -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("Ink"),
        size: wgpu::Extent3d {
            width: WIDTH.into(),
            height: HEIGHT.into(),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

fn pipeline(
    device: &wgpu::Device,
    label: &str,
    shader: &str,
    target: wgpu::ColorTargetState,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
) -> wgpu::RenderPipeline {
    let label = Some(label);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(
            format!("{}\n{shader}", include_str!("opening.wgsl")).into(),
        ),
    });
    let options = wgpu::PipelineCompilationOptions {
        constants: &[
            ("width", WIDTH.into()),
            ("height", HEIGHT.into()),
            ("inset", INSET.into()),
        ],
        ..Default::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: None,
            compilation_options: options.clone(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: None,
            compilation_options: options,
            targets: &[Some(target)],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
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
    })
}
