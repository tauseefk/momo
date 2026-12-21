use image::{RgbaImage, codecs::png::PngEncoder};

use super::{Brush, Quad, Renderer, View, canvas_descriptor};

pub fn encode_png(snapshot: &RgbaImage) -> image::ImageResult<Vec<u8>> {
    let mut png = Vec::new();
    snapshot.write_with_encoder(PngEncoder::new(&mut png))?;
    Ok(png)
}

impl Renderer {
    /// Submit the current stamp now, before the next edit can change it.
    pub fn snapshot(
        &mut self,
    ) -> impl Future<Output = anyhow::Result<RgbaImage>> + wgpu::WasmNotSend + 'static + use<> {
        if self.brush.is_dirty() {
            // Export consumes pending segments before the surface sees them.
            self.presented = None;
        }
        render(
            &self.device,
            &self.queue,
            &mut self.brush,
            &self.quad,
            self.config.format,
            View::export(self.paper),
        )
    }
}

impl View {
    pub(super) const fn export(paper: u32) -> Self {
        Self {
            rect: [0., 0., 1., 1.],
            desk_origin: [0.; 2],
            scale: 0.,
            paper,
        }
    }
}

pub(super) fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    brush: &mut Brush,
    quad: &Quad,
    format: wgpu::TextureFormat,
    view: View,
) -> impl Future<Output = anyhow::Result<RgbaImage>> + wgpu::WasmNotSend + use<> {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Offscreen stamp"),
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        ..canvas_descriptor()
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    brush.draw(device, &mut encoder);
    quad.draw(
        queue,
        &mut encoder,
        &target.create_view(&wgpu::TextureViewDescriptor::default()),
        view,
    );

    let (width, height) = (target.width(), target.height());
    let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Stamp readback"),
        size: u64::from(stride * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(stride),
                ..Default::default()
            },
        },
        target.size(),
    );
    let submission = queue.submit([encoder.finish()]);
    let (tx, rx) = futures_channel::oneshot::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = tx.send(result);
    });
    let device = device.clone();
    async move {
        // WebGPU returns no submission index. Its map callback runs on the event loop.
        if cfg!(target_arch = "wasm32") {
            device.poll(wgpu::PollType::Poll)?;
        } else {
            anyhow::ensure!(submission.is_some(), "Failed to submit stamp export");
            device.poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: None,
            })?;
        }
        rx.await??;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        let mapped = buffer.get_mapped_range(..)?;
        for row in mapped.chunks_exact(stride as usize) {
            rgba.extend_from_slice(&row[..(width * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        if format == wgpu::TextureFormat::Bgra8Unorm {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        Ok(RgbaImage::from_raw(width, height, rgba).expect("unpadded RGBA rows"))
    }
}
