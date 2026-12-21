#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct View {
    pub rect: [f32; 4],
    pub desk_origin: [f32; 2],
    pub scale: f32,
    pub paper: u32,
}

pub(super) struct Quad {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    border: wgpu::Texture,
}

impl Quad {
    pub(super) fn new(
        device: &wgpu::Device,
        canvas: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) -> Self {
        let pipeline = super::pipeline(
            device,
            "Quad",
            include_str!("quad.wgsl"),
            format.into(),
            &[],
        );
        let border = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Border"),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            ..super::canvas_descriptor()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Stamp view"),
            size: size_of::<View>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Quad canvas"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(canvas),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &border.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
            ],
        });
        Self {
            pipeline,
            bindings,
            uniforms,
            border,
        }
    }

    pub(super) fn set_border(&self, queue: &wgpu::Queue, rgba: &[u8]) -> anyhow::Result<()> {
        let stride = self.border.width() * 4;
        anyhow::ensure!(
            rgba.len() == (stride * self.border.height()) as usize,
            "Expected a {} × {} RGBA8 border",
            self.border.width(),
            self.border.height()
        );
        queue.write_texture(
            self.border.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(stride),
                ..Default::default()
            },
            self.border.size(),
        );
        Ok(())
    }

    pub(super) fn draw(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        view: View,
    ) {
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&view));
        let mut pass = super::color_pass(
            encoder,
            "Quad",
            target,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..4, 0..1);
    }
}
