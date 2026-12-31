//! Motion blur of the world (`horizon_hooks::look::Picture`), under the HUD. Two kinds that go
//! together: a blur along the way each place took across the screen as the camera moved, as a
//! camera's open shutter sees it, and a trail of the frames before. Both are as long at any frame
//! rate. The first is drawn before the hand, which moves with the camera and stays sharp; the
//! trail before or after it. Works on a frame that can be copied from, as [`crate::menu_blur`]
//! does. Nothing is made while neither is wanted.
use glam::{DMat4, DVec3, DVec4, Mat4};
use horizon_hooks::look::Picture;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    back: [[f32; 4]; 4],
    amount: [f32; 4],
}

/// More than the 8 bits of a frame, or a long trail never fades out.
const KEPT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The most of the screen's height a blur covers.
const LONGEST: f32 = 0.3;
/// The camera turned further than this has too little in common with now, in radians.
const FURTHEST: f64 = 0.35;
/// After a pause this long the frame before has nothing to do with this one.
const PAUSE: Duration = Duration::from_millis(250);
/// Blocks between two frames that are a teleport.
const JUMP: f64 = 8.0;

/// Where the camera was at a frame.
#[derive(Clone, Copy, Debug)]
struct Pose {
    at: Instant,
    view_proj: DMat4,
    camera: DVec3,
    ahead: DVec3,
}

/// The camera over the last moments.
#[derive(Debug, Default)]
struct Path(VecDeque<Pose>);

impl Path {
    /// The camera at a new frame; how long after the one before, if that belongs to it.
    fn step(&mut self, at: Instant, view_proj: Mat4, camera: DVec3) -> Option<f32> {
        let view_proj = view_proj.as_dmat4();
        let ahead = view_proj.inverse() * DVec4::new(0.0, 0.0, 0.01, 1.0);
        let ahead = (ahead.truncate() / ahead.w).normalize_or_zero();
        let since = self.0.back().and_then(|last| {
            let since = at.duration_since(last.at);
            let near = last.camera.distance(camera) < JUMP;
            (near && since < PAUSE).then_some(since.as_secs_f32())
        });
        if since.is_none() {
            self.0.clear();
        }
        while self
            .0
            .front()
            .is_some_and(|p| at.duration_since(p.at) > PAUSE)
        {
            self.0.pop_front();
        }
        self.0.push_back(Pose {
            at,
            view_proj,
            camera,
            ahead,
        });
        since
    }

    /// From the clip space of now to that about `open` seconds ago, and how much of the way
    /// between them `open` is.
    fn back(&self, open: f32) -> Option<(Mat4, f32)> {
        let now = self.0.back()?;
        let mut found = None;
        for pose in self.0.iter().rev().skip(1) {
            if found.is_some() && pose.ahead.dot(now.ahead) < FURTHEST.cos() {
                break;
            }
            let age = now.at.duration_since(pose.at).as_secs_f32();
            found = Some((pose, age));
            if age >= open {
                break;
            }
        }
        let (then, age) = found.filter(|(_, age)| *age > 0.0)?;
        let moved = DMat4::from_translation(now.camera - then.camera);
        let back = then.view_proj * moved * now.view_proj.inverse();
        Some((back.as_mat4(), (open / age).min(4.0)))
    }
}

/// How much of the frames before stays after `seconds`, for the strength asked for at 60 frames
/// a second. A frame that takes very long does not end the trail, or it would flash sharp.
fn kept(blur: f32, seconds: f32) -> f32 {
    blur.clamp(0.0, 0.95)
        .powf((seconds * 60.0).clamp(0.01, 3.0))
}

struct Targets {
    /// The frame as it came.
    source: (wgpu::Texture, wgpu::TextureView),
    /// The trail, the one to read and the one to write.
    kept: [wgpu::TextureView; 2],
}

pub struct MotionBlur {
    layout: wgpu::BindGroupLayout,
    smear: wgpu::RenderPipeline,
    trail: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    nearest: wgpu::Sampler,
    /// One for each pass of a frame, and of a generated frame.
    uniforms: [wgpu::Buffer; 4],
    /// Everything is far away, for a world without a depth to read.
    far: wgpu::TextureView,
    targets: Option<Targets>,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    path: Path,
    depth: Option<wgpu::TextureView>,
    /// Between the last two frames shown.
    since: Option<f32>,
    /// There is a trail to go on from.
    begun: bool,
    used: usize,
}

impl MotionBlur {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let format = format.remove_srgb_suffix();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Motion blur"),
            source: wgpu::ShaderSource::Wgsl(include_str!("motion_blur.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let colour = wgpu::TextureSampleType::Float { filterable: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Motion blur bindings"),
            entries: &[
                entry(0, texture(colour)),
                entry(1, texture(colour)),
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
                entry(4, texture(wgpu::TextureSampleType::Depth)),
                entry(
                    5,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Motion blur"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let target = |format, write_mask| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask,
            })
        };
        let onto = target(format, wgpu::ColorWrites::COLOR);
        let pipeline = |entry, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Motion blur"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let smear = pipeline("fs_smear", std::slice::from_ref(&onto));
        let trail = pipeline("fs_trail", &[onto, target(KEPT, wgpu::ColorWrites::ALL)]);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Motion blur"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let uniforms = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Motion blur"),
                size: std::mem::size_of::<Uniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        // A new texture is all 0, which is far away.
        let far = texture_of(
            device,
            [1, 1],
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        Self {
            layout,
            smear,
            trail,
            sampler,
            nearest: device.create_sampler(&wgpu::SamplerDescriptor::default()),
            uniforms,
            far: far.1,
            targets: None,
            size: [0; 2],
            format,
            path: Path::default(),
            depth: None,
            since: None,
            begun: false,
            used: 0,
        }
    }

    /// A new frame, seen from `camera` through `view_proj` (without jitter); `depth` is the
    /// world's, of any size. Before it is drawn, and any frame generated for it.
    pub fn step(&mut self, view_proj: Mat4, camera: DVec3, depth: Option<wgpu::TextureView>) {
        self.since = self.path.step(Instant::now(), view_proj, camera);
        self.begun &= self.since.is_some();
        (self.depth, self.used) = (depth, 0);
    }

    /// The targets for a frame of `size`; none where there was no room for them.
    fn ready(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        if self.size == size {
            // Without room it stays so until the window changes.
            return self.targets.is_some();
        }
        (self.size, self.begun, self.targets) = (size, false, None);
        let kind = crate::gfx::frame_targets::Kind::MenuBlur;
        let (draw, copy) = (
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            wgpu::TextureUsages::COPY_DST,
        );
        self.targets = crate::gfx::frame_targets::made(device, kind, || Targets {
            source: texture_of(device, size, self.format, copy),
            kept: [(); 2].map(|()| texture_of(device, size, KEPT, draw).1),
        });
        self.targets.is_some()
    }

    /// Blur `frame` along the way the camera went, through `target`, its non-sRGB view.
    pub fn smear(&mut self, on: &mut Onto, picture: Picture) {
        if picture.smear <= 0.0 {
            return;
        }
        let Some((back, part)) = self.path.back(picture.smear) else {
            return;
        };
        let amount = [
            part,
            LONGEST,
            picture.smear_samples.clamp(4, 64) as f32,
            0.0,
        ];
        self.draw(on, back, amount, false);
    }

    /// Lay the frames before over `frame`; `share` is the part of the time since the last frame
    /// that this one shows.
    pub fn trail(&mut self, on: &mut Onto, picture: Picture, share: f32) {
        if picture.blur <= 0.0 {
            self.begun = false;
            return;
        }
        let seconds = self.since.unwrap_or(0.0) * share;
        if self.size != on.size {
            self.begun = false;
        }
        let stays = if self.begun {
            kept(picture.blur, seconds)
        } else {
            0.0
        };
        if self.draw(on, Mat4::IDENTITY, [0.0, 1.0, 1.0, stays], true) {
            self.begun = true;
            if let Some(targets) = &mut self.targets {
                targets.kept.swap(0, 1);
            }
        }
    }

    fn draw(&mut self, on: &mut Onto, back: Mat4, amount: [f32; 4], trail: bool) -> bool {
        if !self.ready(on.device, on.size) {
            return false;
        }
        let Some(targets) = &self.targets else {
            return false;
        };
        let Some(uniform) = self.uniforms.get(self.used) else {
            return false;
        };
        self.used += 1;
        let data = Uniform {
            back: back.to_cols_array_2d(),
            amount,
        };
        on.queue.write_buffer(uniform, 0, bytemuck::bytes_of(&data));
        let whole = wgpu::Extent3d {
            width: on.size[0],
            height: on.size[1],
            depth_or_array_layers: 1,
        };
        let (from, to) = (on.frame.as_image_copy(), targets.source.0.as_image_copy());
        on.encoder.copy_texture_to_texture(from, to, whole);
        let view = wgpu::BindingResource::TextureView;
        let depth = self.depth.as_ref().filter(|_| !trail).unwrap_or(&self.far);
        let resources = [
            view(&targets.source.1),
            view(&targets.kept[0]),
            wgpu::BindingResource::Sampler(&self.sampler),
            uniform.as_entire_binding(),
            view(depth),
            wgpu::BindingResource::Sampler(&self.nearest),
        ];
        let entries: Vec<_> = (0..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let group = on.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Motion blur"),
            layout: &self.layout,
            entries: &entries,
        });
        let onto = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let attachments = [onto(on.target), onto(&targets.kept[1])];
        let mut pass = on.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Motion blur"),
            color_attachments: &attachments[..1 + usize::from(trail)],
            ..Default::default()
        });
        pass.set_pipeline(if trail { &self.trail } else { &self.smear });
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        true
    }
}

/// The frame it is drawn on.
pub struct Onto<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub frame: &'a wgpu::Texture,
    /// The frame's non-sRGB view.
    pub target: &'a wgpu::TextureView,
    pub size: [u32; 2],
}

fn texture_of(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Motion blur target"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_is_as_long_at_any_frame_rate() {
        let after =
            |rate: f32| (0..(rate / 10.0) as u32).fold(1.0, |k, _| k * kept(0.6, 1.0 / rate));
        assert!((after(60.0) - after(240.0)).abs() < 1e-3);
        assert_eq!(kept(0.0, 0.01), 0.0);
    }

    /// How far the middle of the screen moves in the blur, turning evenly at a frame rate.
    fn way(rate: u32) -> f32 {
        let start = Instant::now();
        let mut path = Path::default();
        for i in 0..rate / 10 {
            let seconds = f64::from(i) / f64::from(rate);
            let look = Mat4::from_rotation_y(seconds as f32);
            let at = start + Duration::from_secs_f64(seconds);
            path.step(
                at,
                crate::gfx::world_projection(70.0, 1.6, 500.0) * look,
                DVec3::ZERO,
            );
        }
        let (back, part) = path.back(1.0 / 50.0).unwrap();
        let then = back * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
        then.x / then.w * part
    }

    #[test]
    fn the_blur_is_as_long_at_any_frame_rate() {
        let slow = way(60);
        assert!(slow.abs() > 0.005, "{slow}");
        for rate in [30, 144, 500] {
            assert!((way(rate) / slow - 1.0).abs() < 0.05, "{rate}");
        }
    }

    #[test]
    fn a_teleport_or_a_pause_is_no_motion() {
        let (now, mut path) = (Instant::now(), Path::default());
        let look = crate::gfx::world_projection(70.0, 1.6, 500.0);
        let later = |ms| now + Duration::from_millis(ms);
        assert_eq!(path.step(now, look, DVec3::ZERO), None);
        assert!(path.step(later(10), look, DVec3::ZERO).is_some());
        assert_eq!(path.step(later(20), look, DVec3::X * 100.0), None);
        assert!(path.back(0.02).is_none());
        assert_eq!(path.step(later(900), look, DVec3::X * 100.0), None);
    }
}
