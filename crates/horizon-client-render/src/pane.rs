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
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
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
    /// How far the blur reaches, and what the buffers were last told.
    reach: f32,
    told: Option<Spread>,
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

/// A part of the window in its pixels: left, top, right, bottom.
type Part = [u32; 4];

/// How far a blur of so many halvings can see, in window pixels: each step down reaches one and a
/// half texels of what it reads, each step up two, and those double with every halving.
const fn sight(levels: usize) -> u32 {
    (6 << levels) + 4
}

/// The parts of a window of `size` the blur has to work on for panes at `areas`, none over
/// another. All of it where little would be left out.
fn parts(areas: &[[f32; 4]], size: [u32; 2], levels: usize) -> Vec<Part> {
    let sight = sight(levels) as f32;
    let mut all: Vec<Part> = Vec::new();
    for [left, top, right, bottom] in areas {
        let least = |v: f32| (v - sight).floor().max(0.0) as u32;
        let most = |v: f32, side: u32| ((v + sight).ceil().max(0.0) as u32).min(side);
        let mut part = [
            least(*left),
            least(*top),
            most(*right, size[0]),
            most(*bottom, size[1]),
        ];
        if right <= left || bottom <= top || part[0] >= part[2] || part[1] >= part[3] {
            continue;
        }
        // Grown together with one it touches it can touch another.
        while let Some(i) = all
            .iter()
            .position(|o| part[0] <= o[2] && o[0] <= part[2] && part[1] <= o[3] && o[1] <= part[3])
        {
            let o = all.swap_remove(i);
            part = [
                part[0].min(o[0]),
                part[1].min(o[1]),
                part[2].max(o[2]),
                part[3].max(o[3]),
            ];
        }
        all.push(part);
    }
    let covered = |p: &Part| u64::from(p[2] - p[0]) * u64::from(p[3] - p[1]);
    let whole = u64::from(size[0]) * u64::from(size[1]);
    if all.iter().map(covered).sum::<u64>() * 10 > whole * 7 {
        return vec![[0, 0, size[0], size[1]]];
    }
    all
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
            reach: 1.0,
            told: None,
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
    fn tell(&mut self, queue: &wgpu::Queue) {
        let spread = Spread {
            reach: self.reach,
            seen: 1.0,
            pad: [0.0; 2],
            numbers: self.numbers,
        };
        // Each write takes a buffer of its own on the way: most frames have nothing new to say.
        if self.told.replace(spread) == Some(spread) {
            return;
        }
        for (buffer, seen) in self.spread.iter().zip([1.0, 1.0, 0.0]) {
            let spread = Spread { seen, ..spread };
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

    /// Blur `frame` as it is now for the panes that follow, which lie at `areas`. Until this ran,
    /// and where it can't, panes are plain.
    fn look(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        size: [u32; 2],
        blur: f32,
        areas: &[[f32; 4]],
    ) {
        let (levels, reach) = steps(blur, size[1]);
        let parts = parts(areas, size, levels);
        if !self.ready(device, size, levels) {
            return;
        }
        self.reach = reach;
        self.tell(queue);
        let Some(t) = &self.targets else { return };
        for [left, top, right, bottom] in &parts {
            let origin = wgpu::Origin3d {
                x: *left,
                y: *top,
                z: 0,
            };
            let at = |texture| wgpu::TexelCopyTextureInfo {
                origin,
                ..wgpu::Texture::as_image_copy(texture)
            };
            let extent = wgpu::Extent3d {
                width: right - left,
                height: bottom - top,
                depth_or_array_layers: 1,
            };
            encoder.copy_texture_to_texture(at(frame), at(&t.source), extent);
        }
        let mut step = |pipeline: &wgpu::RenderPipeline, from: &wgpu::BindGroup, level: usize| {
            let to = &t.views[level];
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
            let halved = level as u32 + 1;
            let [wide, tall] = size.map(|v| (v >> halved).max(1));
            for part in &parts {
                let (x, y) = (part[0] >> halved, part[1] >> halved);
                let right = part[2].div_ceil(1 << halved).min(wide);
                let bottom = part[3].div_ceil(1 << halved).min(tall);
                if right > x && bottom > y {
                    pass.set_scissor_rect(x, y, right - x, bottom - y);
                    pass.draw(0..3, 0..1);
                }
            }
        };
        for (level, from) in t.down.iter().enumerate() {
            step(&self.down, from, level);
        }
        for (level, from) in t.up.iter().enumerate().rev() {
            step(&self.up, from, level);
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

/// Where in `vertices` the frame has to be looked at: before the first pane of each layer. With
/// where the panes lie that see it, in window pixels: left, top, right, bottom.
pub(crate) fn looks(
    batch: &HudBatch,
    vertices: &std::ops::Range<u32>,
) -> Vec<(u32, Vec<[f32; 4]>)> {
    let mut last = None;
    let mut all: Vec<(u32, Vec<[f32; 4]>)> = Vec::new();
    for (range, blend) in &batch.blends {
        if let Blend::Pane(layer) = blend
            && range.start >= vertices.start
            && range.start < vertices.end
        {
            if last != Some(*layer) && all.len() < FRESH {
                last = Some(*layer);
                all.push((range.start, Vec::new()));
            }
            let Some((_, areas)) = all.last_mut() else {
                continue;
            };
            // A pane is two triangles; panes in a row are one run.
            let run = &batch.vertices[range.start as usize..range.end as usize];
            areas.extend(run.chunks(6).map(|pane| {
                let start = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                pane.iter().fold(start, |[l, t, r, b], vertex| {
                    let [x, y] = vertex.pos.map(|v| v * batch.scale);
                    [l.min(x), t.min(y), r.max(x), b.max(y)]
                })
            }));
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
                    panes.tell(behind.queue);
                }
            } else {
                self.panes = None;
            }
        }
        let mut at = vertices.start;
        for (stop, areas) in looks {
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
                    &areas,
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
        let at = |from: u32| -> Vec<u32> {
            let looks = looks(&batch, &(from..batch.vertices.len() as u32));
            looks.into_iter().map(|(at, _)| at).collect()
        };
        assert_eq!(at(0), [0]);
        batch.pane(&pane(60.0, true));
        let at = |from: u32| -> Vec<u32> {
            let looks = looks(&batch, &(from..batch.vertices.len() as u32));
            looks.into_iter().map(|(at, _)| at).collect()
        };
        assert_eq!(at(0), [0, 18]);
        // A part that starts later looks for itself.
        assert_eq!(at(6), [12, 18]);
        // Each knows where its own panes lie.
        let areas = looks(&batch, &(0..batch.vertices.len() as u32));
        assert_eq!((areas[0].1.len(), areas[1].1.len()), (2, 1));
        assert!(areas[1].1[0][0] >= 59.0 * batch.scale);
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
    fn only_what_panes_can_see_is_blurred() {
        let size = [1920, 1080];
        let near = [
            [10.0, 10.0, 110.0, 40.0],
            [10.0, 50.0, 90.0, 80.0],
            [1800.0, 1000.0, 1900.0, 1070.0],
        ];
        let sight = sight(3);
        let all = parts(&near, size, 3);
        // Two that see the same share a part, and none leaves the window.
        assert_eq!(all[0], [0, 0, 110 + sight, 80 + sight]);
        assert_eq!(all[1], [1800 - sight, 1000 - sight, 1920, 1080]);
        assert_eq!(all.len(), 2);
        let wide = [[0.0, 0.0, 1920.0, 800.0]];
        assert_eq!(parts(&wide, size, 3), [[0, 0, 1920, 1080]]);
        assert!(parts(&[[0.0; 4]], size, 3).is_empty());
        // As far as the taps in `pane_blur.wgsl` go.
        for levels in 1..=LEVELS {
            let down: f32 = (0..levels).map(|i| 1.5 * f32::from(1u16 << i)).sum();
            let up: f32 = (1..levels).map(|i| 2.0 * f32::from(2u16 << i)).sum();
            assert!(super::sight(levels) as f32 >= down + up + 2.0);
        }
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

    #[test]
    fn a_mask_fades_what_is_inside_it_towards_its_soft_sides() {
        let mut batch = HudBatch::scratch([100, 100]);
        batch.pane(&pane(0.0, false));
        let first = batch.vertices.len();
        let quad = |x: f32| [[x, 0.0], [x, 100.0], [x + 10.0, 100.0], [x + 10.0, 0.0]];
        batch.quad(quad(0.0), [[0.0; 2]; 4], u32::MAX);
        batch.quad(quad(60.0), [[0.0; 2]; 4], u32::MAX);
        let mask = horizon_hooks::screens::Mask {
            area: [0.0, 0.0, 50.0, 100.0],
            soft: [0.0, 20.0, 0.0, 0.0],
        };
        batch.soften_since(first, &mask);
        let alpha = |x: f32, y: f32| -> Vec<u32> {
            let mut found: Vec<u32> = batch.vertices[first..]
                .iter()
                .filter(|v| v.pos == [x, y])
                .map(|v| v.color >> 24)
                .collect();
            found.dedup();
            found
        };
        assert_eq!((alpha(0.0, 0.0), alpha(0.0, 20.0)), (vec![0], vec![255]));
        assert_eq!(alpha(0.0, 100.0), [255], "a sharp side");
        assert_eq!(alpha(60.0, 0.0), [255], "outside");
        // The pane before it is still a pane, and what follows is none.
        assert_eq!(looks(&batch, &(0..batch.vertices.len() as u32)).len(), 1);
        assert_eq!(batch.blends[0].0, 0..first as u32);
        batch.mask_since(first, &mask);
        assert!(batch.vertices[first..].iter().all(|v| v.pos[0] <= 50.0));
    }
}
