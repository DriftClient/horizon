//! Rectangles of the HUD and menus drawn with the executable's own shader
//! (`horizon_hooks::shaders::Pane`), which sees the frame so far, blurred once for all panes that
//! lie side by side. That needs a frame that can be copied from, as [`crate::menu_blur`] does; the
//! shader is told when there is none. Nothing is made until something draws a pane.
use crate::gfx::hud_coverage::Pipeline;
use crate::hud::{Blend, HudBatch, HudVertex};
use horizon_hooks::shaders::{PANE_NUMBERS, Pane, PaneShader, engine::pane_shader};

/// Times a frame is blurred again for panes that lie over others.
const FRESH: usize = 4;
/// Halved pictures at most.
const LEVELS: usize = 5;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Spread {
    reach: f32,
    seen: f32,
    pad: [f32; 2],
    numbers: [[f32; 4]; PANE_NUMBERS],
}

struct Targets {
    size: [u32; 2],
    levels: usize,
    source: wgpu::Texture,
    views: Vec<wgpu::TextureView>,
    /// From the copy or the picture above into each, and from the one below back into it.
    down: Vec<wgpu::BindGroup>,
    up: Vec<wgpu::BindGroup>,
    seen: wgpu::BindGroup,
}

pub(crate) struct PanePass {
    layout: wgpu::BindGroupLayout,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    pane_layout: wgpu::PipelineLayout,
    target: wgpu::TextureFormat,
    coverage: bool,
    /// The executable's shader, and what came of it: `None` when the device refused it.
    made: Option<(std::sync::Arc<str>, Option<Pipeline>)>,
    numbers: [[f32; 4]; PANE_NUMBERS],
    hud: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    /// For the blur, for panes, and for panes with nothing behind them.
    spread: [wgpu::Buffer; 3],
    format: wgpu::TextureFormat,
    blind: wgpu::BindGroup,
    targets: Option<Targets>,
    /// The size there was no room for.
    refused: Option<[u32; 2]>,
}

/// How many halvings a blur from 0 to 1 takes in a frame this high, and how far its taps lie.
fn steps(blur: f32, height: u32) -> (usize, f32) {
    // Doubles with each halving, so half of it already is a visible blur.
    let wanted = (blur.clamp(0.0, 1.0) * 4.0 + (height as f32 / 1080.0).log2()).max(0.0);
    let levels = (wanted.ceil() as usize).clamp(1, LEVELS);
    (levels, (wanted / levels as f32).clamp(0.35, 1.0) * 1.5)
}

impl PanePass {
    /// `format` and `uniform` are the HUD's.
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        uniform: &wgpu::Buffer,
        coverage: bool,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Panes"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pane_blur.wgsl").into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let numbers = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let pixel = wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Behind panes"),
            entries: &[
                entry(
                    0,
                    pixel,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    pixel,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(2, pixel, numbers),
            ],
        });
        let hud_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Panes on the HUD"),
            entries: &[entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, numbers)],
        });
        let hud = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Panes on the HUD"),
            layout: &hud_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let blur_format = format.remove_srgb_suffix();
        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Pane blur"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let step = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Pane blur"),
                layout: Some(&blur_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_full"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(blur_format.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let (down, up) = (step("fs_down"), step("fs_up"));
        let pane_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Panes"),
            bind_group_layouts: &[Some(&layout), Some(&hud_layout)],
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Panes"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let spread: [wgpu::Buffer; 3] = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Panes"),
                size: std::mem::size_of::<Spread>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        // Zeroed, as buffers start: nothing is seen.
        let nothing = texture(device, blur_format, [1, 1]);
        let view = nothing.create_view(&Default::default());
        let blind = group(device, &layout, &sampler, &view, &spread[2]);
        Self {
            layout,
            down,
            up,
            pane_layout,
            target: format,
            coverage,
            made: None,
            numbers: Default::default(),
            hud,
            sampler,
            spread,
            format: blur_format,
            blind,
            targets: None,
            refused: None,
        }
    }

    /// Take on the executable's shader and its numbers. Whether panes can be drawn.
    pub(crate) fn dress(&mut self, device: &wgpu::Device, own: &PaneShader) -> bool {
        self.numbers = own.numbers;
        if (self.made.as_ref()).is_none_or(|(wgsl, _)| *wgsl != own.wgsl) {
            self.made = Some((own.wgsl.clone(), self.make(device, &own.wgsl)));
        }
        matches!(self.made, Some((_, Some(_))))
    }

    fn make(&self, device: &wgpu::Device, wgsl: &str) -> Option<Pipeline> {
        let source = [include_str!("pane.wgsl"), wgsl].join("\n");
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Panes"),
            source: wgpu::ShaderSource::Wgsl(source.as_str().into()),
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            log::warn!("Horizon renderer: the executable's pane shader was refused: {error}");
            return None;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let attributes = wgpu::vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Unorm8x4,3=>Float32,4=>Float32x2,5=>Uint32];
        let pipeline = Pipeline::new(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("Panes"),
                layout: Some(&self.pane_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_pane"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<HudVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_pane"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.target,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            },
            wgpu::ShaderSource::Wgsl(source.into()),
            self.coverage,
        );
        match pollster::block_on(scope.pop()) {
            None => pipeline,
            Some(error) => {
                log::warn!("Horizon renderer: the executable's pane shader was refused: {error}");
                None
            }
        }
    }

    /// Say how a blur is made and what the shader is told. Until this ran, panes see nothing.
    fn tell(&self, queue: &wgpu::Queue, reach: f32) {
        for (buffer, seen) in self.spread.iter().zip([1.0, 1.0, 0.0]) {
            let spread = Spread {
                reach,
                seen,
                pad: [0.0; 2],
                numbers: self.numbers,
            };
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(&spread));
        }
    }

    fn ready(&mut self, device: &wgpu::Device, size: [u32; 2], levels: usize) -> bool {
        if self.refused == Some(size) {
            return false;
        }
        if (self.targets.as_ref()).is_some_and(|t| t.size == size && t.levels == levels) {
            return true;
        }
        self.targets = None;
        let format = self.format;
        let make = || {
            let source = texture(device, format, size);
            let halves: Vec<_> = (1..=levels as u32)
                .map(|i| {
                    let half = size.map(|v| (v >> i).max(1));
                    texture(device, format, half).create_view(&Default::default())
                })
                .collect();
            (source, halves)
        };
        let kind = crate::gfx::frame_targets::Kind::MenuBlur;
        let Some((source, views)) = crate::gfx::frame_targets::made(device, kind, make) else {
            self.refused = Some(size);
            return false;
        };
        self.refused = None;
        let whole = source.create_view(&Default::default());
        let of = |view, spread| group(device, &self.layout, &self.sampler, view, spread);
        let blur = &self.spread[0];
        self.targets = Some(Targets {
            down: std::iter::once(&whole)
                .chain(&views[..levels - 1])
                .map(|view| of(view, blur))
                .collect(),
            up: views[1..].iter().map(|view| of(view, blur)).collect(),
            seen: of(&views[0], &self.spread[1]),
            size,
            levels,
            source,
            views,
        });
        true
    }

    /// Blur `frame` as it is now for the panes that follow. Until this ran, and where it can't,
    /// panes are plain.
    fn look(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        size: [u32; 2],
        blur: f32,
    ) {
        let (levels, reach) = steps(blur, size[1]);
        if !self.ready(device, size, levels) {
            return;
        }
        let Some(t) = &self.targets else { return };
        self.tell(queue, reach);
        encoder.copy_texture_to_texture(
            frame.as_image_copy(),
            t.source.as_image_copy(),
            t.source.size(),
        );
        let mut step = |pipeline: &wgpu::RenderPipeline, from: &wgpu::BindGroup, to| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Pane blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, from, &[]);
            pass.draw(0..3, 0..1);
        };
        for (from, to) in t.down.iter().zip(&t.views) {
            step(&self.down, from, to);
        }
        for (from, to) in t.up.iter().zip(&t.views).rev() {
            step(&self.up, from, to);
        }
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        range: std::ops::Range<u32>,
        seen: bool,
        coverage: bool,
    ) {
        let picture = match &self.targets {
            Some(t) if seen => &t.seen,
            _ => &self.blind,
        };
        let Some((_, Some(pipeline))) = &self.made else {
            return;
        };
        pass.set_pipeline(pipeline.get(coverage));
        pass.set_bind_group(0, picture, &[]);
        pass.set_bind_group(1, &self.hud, &[]);
        pass.draw(range, 0..1);
    }
}

fn texture(device: &wgpu::Device, format: wgpu::TextureFormat, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Panes"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    spread: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Panes"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: spread.as_entire_binding(),
            },
        ],
    })
}

impl HudBatch {
    /// A pane over what this batch drew so far.
    pub fn pane(&mut self, pane: &Pane) {
        let [x, y, w, h] = pane.area;
        if pane.fresh {
            self.pane_layer = self.pane_layer.wrapping_add(1);
        }
        let [left, top, right, bottom] = pane.cut;
        let all = [x, y, w, h, left, top, right, bottom];
        let shown = all.iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0;
        // A pixel more, so a soft edge isn't cut.
        let grow = 1.0 / self.scale.max(0.1);
        let (left, top) = ((x - grow).max(left), (y - grow).max(top));
        let (right, bottom) = ((x + w + grow).min(right), (y + h + grow).min(bottom));
        let shown = shown && right > left && bottom > top;
        // One that shows nothing still says that the frame is wanted as it is here.
        if !shown && !pane.fresh {
            return;
        }
        self.pane_blur = pane.blur;
        let start = self.vertices.len();
        let mut points = [[left, top], [left, bottom], [right, bottom], [right, top]];
        let mut uv = points.map(|[px, py]| [px - x - w / 2.0, py - y - h / 2.0]);
        let mut half = [w * self.scale / 2.0, h * self.scale / 2.0];
        if !shown {
            (points, uv, half) = Default::default();
        }
        let uv = uv.map(|at| at.map(|v| v * self.scale));
        let [a, r, g, b] = pane.colour.to_be_bytes();
        self.quad(points, uv, crate::hud::rgba(r, g, b, a));
        for vertex in &mut self.vertices[start..] {
            (vertex.glint_uv, vertex.cit_tint) = (half, pane.data);
        }
        self.blend_since(start, Blend::Pane(self.pane_layer));
    }
}

/// What the HUD draws on, for panes that show it.
pub(crate) struct Behind<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// `None` where the frame can't be copied or isn't put together yet.
    pub frame: Option<&'a wgpu::Texture>,
}

/// Where in `vertices` the frame has to be looked at: before the first pane of each layer.
pub(crate) fn looks(batch: &HudBatch, vertices: &std::ops::Range<u32>) -> Vec<u32> {
    let mut last = None;
    let mut all = Vec::new();
    for (range, blend) in &batch.blends {
        if let Blend::Pane(layer) = blend
            && range.start >= vertices.start
            && range.start < vertices.end
            && last != Some(*layer)
            && all.len() < FRESH
        {
            last = Some(*layer);
            all.push(range.start);
        }
    }
    all
}

impl crate::hud::HudRenderer {
    /// Draw part of the prepared batch with its panes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_with_panes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        coverage: Option<&wgpu::TextureView>,
        depth: &wgpu::TextureView,
        batch: &HudBatch,
        size: [u32; 2],
        vertices: std::ops::Range<u32>,
        mut timing: Option<&mut crate::gfx::pack_timing::PassTiming>,
        behind: &Behind<'_>,
    ) {
        let looks = looks(batch, &vertices);
        self.panes_seen = false;
        if !looks.is_empty() {
            if let Some(own) = pane_shader() {
                let panes = self.make_panes(behind.device);
                if panes.dress(behind.device, &own) {
                    panes.tell(behind.queue, 1.0);
                }
            } else {
                self.panes = None;
            }
        }
        let mut at = vertices.start;
        for stop in looks {
            self.draw_range(
                encoder,
                target,
                coverage,
                depth,
                batch,
                size,
                at..stop,
                timing.as_deref_mut(),
            );
            at = stop;
            if let (Some(frame), Some(panes)) = (behind.frame, &mut self.panes) {
                panes.look(
                    behind.device,
                    behind.queue,
                    encoder,
                    frame,
                    size,
                    batch.pane_blur,
                );
                self.panes_seen = panes.targets.is_some();
            }
        }
        self.draw_range(
            encoder,
            target,
            coverage,
            depth,
            batch,
            size,
            at..vertices.end,
            timing,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(x: f32, fresh: bool) -> Pane {
        Pane {
            area: [x, 0.0, 20.0, 10.0],
            cut: [0.0, 0.0, 100.0, 100.0],
            colour: 0x4011_2233,
            data: 7,
            blur: 0.5,
            fresh,
        }
    }

    #[test]
    fn panes_side_by_side_share_one_look_and_a_fresh_one_asks_again() {
        let mut batch = HudBatch::scratch([100, 100]);
        batch.pane(&pane(0.0, false));
        batch.quad([[0.0; 2]; 4], [[0.0; 2]; 4], u32::MAX);
        batch.pane(&pane(30.0, false));
        assert_eq!(looks(&batch, &(0..batch.vertices.len() as u32)), [0]);
        batch.pane(&pane(60.0, true));
        assert_eq!(looks(&batch, &(0..batch.vertices.len() as u32)), [0, 18]);
        // A part that starts later looks for itself.
        assert_eq!(looks(&batch, &(6..batch.vertices.len() as u32)), [12, 18]);
        // Cut away entirely it draws nothing.
        let before = batch.vertices.len();
        batch.pane(&Pane {
            cut: [90.0, 90.0, 91.0, 91.0],
            ..pane(0.0, false)
        });
        batch.pane(&Pane {
            area: [f32::NAN; 4],
            ..pane(0.0, false)
        });
        assert_eq!(batch.vertices.len(), before);
    }

    #[test]
    fn a_stronger_blur_takes_more_steps_and_none_stays_small() {
        let (few, _) = steps(0.0, 1080);
        let (many, reach) = steps(1.0, 1080);
        assert!(few == 1 && many == 4 && reach > 1.0);
        assert!(steps(1.0, 8640).0 <= LEVELS);
    }

    #[test]
    fn the_shaders_validate() {
        let own = "@fragment fn fs_pane(in: PaneIn) -> @location(0) vec4<f32> {
            return vec4(behind(in.clip.xy), 1.0) * pane_given.numbers[3]; }";
        let pane = [include_str!("pane.wgsl"), own].join("\n");
        for wgsl in [include_str!("pane_blur.wgsl"), &pane] {
            let module = naga::front::wgsl::parse_str(wgsl).unwrap();
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
        }
    }
}
