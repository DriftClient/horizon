//! Passes of the executable (`horizon_hooks::shaders`): one in the sky's place, others after the
//! rest of the world. Pipelines are made when a shader first draws; one the device refuses draws
//! nothing and says why once.
use glam::{DVec3, Mat4, Vec3};
use horizon_hooks::shaders::{self, NUMBERS, Pass, Point, SLOTS};
use std::sync::Arc;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    clip_from_place: [[f32; 4]; 4],
    place_from_clip: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    view: [f32; 4],
    numbers: [[f32; 4]; NUMBERS],
}

/// What a frame's shaders are told.
pub(super) struct Now {
    pub clip_from_place: Mat4,
    pub view: Mat4,
    pub camera: DVec3,
    pub sun: Vec3,
    pub day: f32,
    pub size: [u32; 2],
}

struct Made {
    point: Point,
    wgsl: Arc<str>,
    /// `None` when the device refused it.
    pipeline: Option<wgpu::RenderPipeline>,
}

pub(super) struct Brought {
    layout: wgpu::BindGroupLayout,
    target: (wgpu::TextureFormat, bool),
    made: [Option<Made>; SLOTS],
    buffers: [Option<(wgpu::Buffer, wgpu::BindGroup)>; SLOTS],
    drawn: [Option<Arc<Pass>>; SLOTS],
}

/// The whole shader of a pass.
fn source(wgsl: &str) -> String {
    let given = [super::wgsl_prefix::HDR_LIGHT, include_str!("brought.wgsl")];
    [given[0], given[1], wgsl].join("\n")
}

impl Brought {
    /// For a frame of this format, holding linear light if so.
    pub(super) fn new(device: &wgpu::Device, target: (wgpu::TextureFormat, bool)) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Brought pass"),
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
        Self {
            layout,
            target,
            made: Default::default(),
            buffers: Default::default(),
            drawn: Default::default(),
        }
    }

    fn make(&self, device: &wgpu::Device, pass: &Pass) -> Option<wgpu::RenderPipeline> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Brought pass"),
            source: wgpu::ShaderSource::Wgsl(source(&pass.wgsl).into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Brought pass"),
            bind_group_layouts: &[Some(&self.layout)],
            ..Default::default()
        });
        let (format, linear) = self.target;
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        // What is under a pass keeps its alpha.
        let kept = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Brought pass"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &super::linear_blend::frame_constants(format, linear),
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: (pass.point == Point::World).then_some(wgpu::BlendState {
                        color: over,
                        alpha: kept,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        match pollster::block_on(scope.pop()) {
            None => Some(pipeline),
            Some(error) => {
                log::warn!("Horizon renderer: a shader of the executable was refused: {error}");
                None
            }
        }
    }

    /// Before the frame's passes. `sky`: this frame has an Overworld sky the game draws itself.
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: &Now,
        sky: bool,
        world: bool,
    ) {
        self.drawn = Default::default();
        if !sky && !world {
            return;
        }
        let slots = shaders::engine::slots();
        if slots.iter().all(Option::is_none) {
            (self.made, self.buffers) = Default::default();
            return;
        }
        let within = |v: f64| v.rem_euclid(4096.0) as f32;
        let turned = now.view.inverse();
        let axis = |v: Vec3| {
            let v = turned.transform_vector3(v).normalize_or_zero();
            [v.x, v.y, v.z, 0.0]
        };
        for (slot, pass) in slots.into_iter().enumerate() {
            let Some(pass) = pass else {
                (self.made[slot], self.buffers[slot]) = (None, None);
                continue;
            };
            let wanted = match pass.point {
                Point::Sky => sky,
                Point::World => world,
            };
            if !wanted {
                continue;
            }
            let same = |m: &Made| m.point == pass.point && m.wgsl == pass.wgsl;
            if !self.made[slot].as_ref().is_some_and(same) {
                self.made[slot] = Some(Made {
                    pipeline: self.make(device, &pass),
                    point: pass.point,
                    wgsl: pass.wgsl.clone(),
                });
            }
            if self.made[slot]
                .as_ref()
                .is_none_or(|m| m.pipeline.is_none())
            {
                continue;
            }
            let (buffer, _) = self.buffers[slot].get_or_insert_with(|| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Brought pass"),
                    size: std::mem::size_of::<Uniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Brought pass"),
                    layout: &self.layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                });
                (buffer, group)
            });
            let mut numbers = [[0.0; 4]; NUMBERS];
            for (to, from) in numbers.iter_mut().zip(&pass.numbers) {
                *to = *from;
            }
            let uniform = Uniform {
                clip_from_place: now.clip_from_place.to_cols_array_2d(),
                place_from_clip: now.clip_from_place.inverse().to_cols_array_2d(),
                eye: [
                    within(now.camera.x),
                    within(now.camera.y),
                    within(now.camera.z),
                    shaders::clock(),
                ],
                sun: [now.sun.x, now.sun.y, now.sun.z, now.day],
                right: axis(Vec3::X),
                up: axis(Vec3::Y),
                view: [now.size[0] as f32, now.size[1] as f32, 0.0, 0.0],
                numbers,
            };
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(&uniform));
            self.drawn[slot] = Some(pass);
        }
    }

    /// Whether this frame's sky is the executable's.
    pub(super) fn has_sky(&self) -> bool {
        self.drawn.iter().flatten().any(|p| p.point == Point::Sky)
    }

    /// Draw the passes of `point`. The caller binds its own group again.
    pub(super) fn draw(&self, to: &mut wgpu::RenderPass<'_>, point: Point) {
        for (slot, pass) in self.drawn.iter().enumerate() {
            let Some(pass) = pass.as_ref().filter(|p| p.point == point) else {
                continue;
            };
            let pipeline = self.made[slot].as_ref().and_then(|m| m.pipeline.as_ref());
            if let (Some(pipeline), Some((_, group))) = (pipeline, &self.buffers[slot]) {
                to.set_pipeline(pipeline);
                to.set_bind_group(0, group, &[]);
                to.draw(0..pass.vertices, 0..pass.instances);
            }
        }
    }
}

/// The fog a frame draws with, changed as the executable says.
pub(super) fn fogged((mut colour, mut fog): ([f32; 4], [f32; 4])) -> ([f32; 4], [f32; 4]) {
    let own = shaders::engine::fog();
    if let Some(own) = own.colour {
        colour[..3].copy_from_slice(&own);
    }
    if own.reach < 1.0 {
        fog = fog.map(|v| if v > 0.0 { v * own.reach } else { v });
    }
    (colour, fog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_pass_validates_after_what_it_is_given() {
        let own = "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                return scene.clip_from_place * vec4(f32(i), scene.numbers[255].xyz);
            }
            @fragment fn fs() -> @location(0) vec4<f32> { return frame_stored(scene.sun); }";
        let module = naga::front::wgsl::parse_str(&source(own)).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}
