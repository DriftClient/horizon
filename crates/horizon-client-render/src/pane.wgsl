// What the shader of panes is given (`horizon_hooks::shaders::Pane`). Its own code follows this
// and has `@fragment fn fs_pane(in: PaneIn) -> @location(0) vec4<f32>`.
struct Behind { reach: f32, seen: f32, pad: vec2<f32>, numbers: array<vec4<f32>, 4> }
@group(0) @binding(0) var behind_picture: texture_2d<f32>;
@group(0) @binding(1) var behind_sampler: sampler;
@group(0) @binding(2) var<uniform> pane_given: Behind;
struct PaneHud { size: vec4<f32> }
@group(1) @binding(0) var<uniform> pane_hud: PaneHud;

struct PaneIn {
    // `clip.xy` is the place in window pixels.
    @builtin(position) clip: vec4<f32>,
    // The place from the pane's middle, and half the pane's size, in window pixels.
    @location(0) at: vec2<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) half_size: vec2<f32>,
    @location(3) @interpolate(flat) data: u32,
}
// Whether there is a picture to see through this pane.
fn has_behind() -> bool { return pane_given.seen > 0.5; }
// The blurred frame at a place in window pixels.
fn behind(pixel: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(behind_picture, behind_sampler, pixel / pane_hud.size.xy, 0.0).rgb;
}
@vertex fn vs_pane(
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) depth: f32,
    @location(4) half_size: vec2<f32>,
    @location(5) data: u32,
) -> PaneIn {
    let pixels = pos * pane_hud.size.z;
    let clip = vec4(pixels.x / pane_hud.size.x * 2.0 - 1.0, 1.0 - pixels.y / pane_hud.size.y * 2.0, depth, 1.0);
    return PaneIn(clip, uv, color, half_size, data);
}
