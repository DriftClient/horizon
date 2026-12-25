//! The finished world as the player wants it (`horizon_hooks::look::Picture`), before the HUD is
//! drawn over it: sharpness, saturation, contrast, warmth, and motion blur, for which the frame
//! before is kept. Works in the frame's own (gamma) values and needs a frame that can be copied
//! from, as [`crate::menu_blur`] does. Nothing is made while every value is vanilla's.
use horizon_hooks::look::Picture;
use std::time::Instant;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    step_blur: [f32; 4],
    colour: [f32; 4],
}

pub struct PicturePass {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    /// The frame as it came, and the one before as it was shown.
    targets: Option<[(wgpu::Texture, wgpu::TextureView); 2]>,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    /// When the one before was drawn.
    last: Option<Instant>,
}

/// How much of the frames before stays after `seconds`, for the strength asked for at 60 frames
/// a second: the trail is as long at any frame rate.
fn kept(blur: f32, seconds: f32) -> f32 {
    blur.clamp(0.0, 0.95)
        .powf((seconds * 60.0).clamp(0.05, 60.0))
}

impl PicturePass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let format = format.remove_srgb_suffix();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Picture"),
            source: wgpu::ShaderSource::Wgsl(include_str!("picture.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Picture bindings"),
            entries: &[
                entry(0, texture),
                entry(1, texture),
                entry(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    3,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Picture"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Picture pass"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Picture"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Picture"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            layout,
            pipeline,
            sampler,
            uniform,
            targets: None,
            size: [0; 2],
            format,
            last: None,
        }
    }

    /// The targets for a frame of `size`; none where there was no room for them.
    fn ready(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        if self.size == size {
            // Without room it stays so until the window changes.
            return self.targets.is_some();
        }
        (self.size, self.last, self.targets) = (size, None, None);
        let make = || {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Picture target"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&Default::default());
            (texture, view)
        };
        let kind = crate::gfx::frame_targets::Kind::MenuBlur;
        self.targets = crate::gfx::frame_targets::made(device, kind, || [make(), make()]);
        self.targets.is_some()
    }

    /// Draw `frame` anew through `target`, its non-sRGB view.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        target: &wgpu::TextureView,
        size: [u32; 2],
        picture: Picture,
    ) {
        if !self.ready(device, size) {
            return;
        }
        let now = Instant::now();
        let since = self.last.replace(now).map(|at| now.duration_since(at));
        // After a pause the frame before has nothing to do with this one.
        let since = since.map(|t| t.as_secs_f32()).filter(|t| *t < 0.25);
        let blur = since.map_or(0.0, |seconds| kept(picture.blur, seconds));
        let Some([source, before]) = &self.targets else {
            return;
        };
        let whole = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(frame.as_image_copy(), source.0.as_image_copy(), whole);
        let data = Uniform {
            step_blur: [
                1.0 / size[0] as f32,
                1.0 / size[1] as f32,
                blur,
                picture.sharpness.clamp(0.0, 1.0),
            ],
            colour: [
                picture.saturation.clamp(0.0, 2.0),
                picture.contrast.clamp(0.5, 1.5),
                picture.warmth.clamp(-1.0, 1.0),
                0.0,
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&data));
        let view = wgpu::BindingResource::TextureView;
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Picture"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view(&source.1),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: view(&before.1),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        if picture.blur > 0.0 {
            encoder.copy_texture_to_texture(frame.as_image_copy(), before.0.as_image_copy(), whole);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::kept;

    #[test]
    fn the_trail_is_as_long_at_any_frame_rate() {
        let after =
            |rate: f32| (0..(rate / 10.0) as u32).fold(1.0, |k, _| k * kept(0.6, 1.0 / rate));
        assert!((after(60.0) - after(240.0)).abs() < 1e-3);
        assert_eq!(kept(0.0, 0.01), 0.0);
    }
}
