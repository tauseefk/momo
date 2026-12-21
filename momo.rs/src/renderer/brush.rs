use momo_utils::CatmullRom;
use wgpu::util::DeviceExt as _;

use crate::document::{HEIGHT, Stroke, Tool, WIDTH};

/// Only the in-progress gesture needs the spline. Replay uses the emitted polyline.
pub struct LiveStroke {
    stroke: Stroke,
    curve: CatmullRom,
    last: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Segment {
    from: [f32; 2],
    to: [f32; 2],
    radius: f32,
    rgba: [u8; 4],
}

pub struct Brush {
    pub(super) canvas: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    pending: Vec<Segment>,
    clear: bool,
}

impl Brush {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let canvas = device.create_texture(&super::canvas_descriptor());
        // Coverage * tool RGBA + (1 - coverage) * cached premultiplied ink.
        // A transparent blend constant gives destination-out in the same pipeline.
        let blend = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            ..wgpu::BlendComponent::OVER
        };
        let pipeline = super::pipeline(
            device,
            "Brush",
            include_str!("brush.wgsl"),
            wgpu::ColorTargetState {
                format: canvas.format(),
                blend: Some(wgpu::BlendState {
                    color: blend,
                    alpha: blend,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            },
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Segment>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32],
            })],
        );
        Self {
            canvas: canvas.create_view(&wgpu::TextureViewDescriptor::default()),
            pipeline,
            pending: Vec::new(),
            clear: true,
        }
    }

    pub fn start(&mut self, at: [f32; 2], tool: Tool, diameter: f32) -> LiveStroke {
        self.segment(at, at, tool, diameter);
        LiveStroke {
            stroke: Stroke {
                tool,
                diameter,
                points: vec![at],
            },
            curve: CatmullRom::new(at),
            last: at,
        }
    }

    pub fn extend(&mut self, live: &mut LiveStroke, to: [f32; 2]) {
        live.curve
            .push(to, |p| self.append(&mut live.stroke, &mut live.last, p));
    }

    pub fn finish(&mut self, mut live: LiveStroke) -> Stroke {
        live.curve
            .finish(|p| self.append(&mut live.stroke, &mut live.last, p));
        live.stroke
    }

    fn append(&mut self, stroke: &mut Stroke, last: &mut [f32; 2], to: [f32; 2]) {
        // V1 points must stay on the stamp. Split at each crossing before clamping
        // so diagonals keep their angle and off-paper travel follows the hidden rim.
        let from = std::mem::replace(last, to);
        let mut crossings = [0.; 4];
        let mut count = 0;
        for (axis, size) in [WIDTH, HEIGHT].into_iter().enumerate() {
            let (a, b) = (from[axis], to[axis]);
            for edge in [0., f32::from(size)] {
                if a.min(b) < edge && edge < a.max(b) {
                    crossings[count] = (edge - a) / (b - a);
                    count += 1;
                }
            }
        }
        crossings[..count].sort_unstable_by(f32::total_cmp);
        for &t in &crossings[..count] {
            let at = std::array::from_fn(|i| (to[i] - from[i]).mul_add(t, from[i]));
            self.append_bounded(stroke, at);
        }
        self.append_bounded(stroke, to);
    }

    fn append_bounded(&mut self, stroke: &mut Stroke, [x, y]: [f32; 2]) {
        let to = [
            x.clamp(0., f32::from(WIDTH).next_down()),
            y.clamp(0., f32::from(HEIGHT).next_down()),
        ];
        let from = *stroke.points.last().expect("a stroke starts with a dot");
        if (from[0] - to[0]).abs().max((from[1] - to[1]).abs()) > f32::EPSILON {
            self.segment(from, to, stroke.tool, stroke.diameter);
            stroke.points.push(to);
        }
    }

    pub(super) fn segment(&mut self, from: [f32; 2], to: [f32; 2], tool: Tool, diameter: f32) {
        let rgba = match tool {
            Tool::Pen(ink) => {
                let [_, r, g, b] = ink.to_be_bytes();
                [r, g, b, 255]
            }
            Tool::Eraser => [0; 4],
        };
        self.pending.push(Segment {
            from,
            to,
            radius: diameter * 0.5,
            rgba,
        });
    }

    pub fn replay(&mut self, strokes: &[Stroke]) {
        self.clear();
        for stroke in strokes {
            if let Some(&first) = stroke.points.first() {
                let mut from = first;
                for &to in &stroke.points {
                    self.segment(from, to, stroke.tool, stroke.diameter);
                    from = to;
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.clear = true;
    }

    pub(super) const fn is_dirty(&self) -> bool {
        self.clear || !self.pending.is_empty()
    }

    pub(super) fn draw(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        let load = if self.clear {
            self.clear = false;
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else if self.pending.is_empty() {
            return;
        } else {
            wgpu::LoadOp::Load
        };
        let mut pass = super::color_pass(encoder, "Brush", &self.canvas, load);
        if !self.pending.is_empty() {
            let segments = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Brush segments"),
                contents: bytemuck::cast_slice(&self.pending),
                usage: wgpu::BufferUsages::VERTEX,
            });
            pass.set_pipeline(&self.pipeline);
            let mut start = 0;
            for run in self.pending.chunk_by(|a, b| a.rgba == b.rgba) {
                let [r, g, b, a] = run[0].rgba.map(|v| f64::from(v) / 255.);
                pass.set_blend_constant(wgpu::Color { r, g, b, a });
                // WebGL2 needs the first instance to be zero, even for later ink runs.
                pass.set_vertex_buffer(0, segments.slice(start..));
                pass.draw(0..4, 0..u32::try_from(run.len()).unwrap());
                start += size_of_val(run) as u64;
            }
            self.pending.clear();
        }
    }
}
