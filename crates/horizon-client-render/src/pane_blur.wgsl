// The picture behind panes (pane.rs), blurred: down and up through halved pictures, each
// step a few bilinear taps (the dual filter of Bjørge, "Bandwidth-Efficient Rendering", 2015).
struct Spread { reach: f32, seen: f32, pad: vec2<f32>, numbers: array<vec4<f32>, 4> }
@group(0) @binding(0) var origin: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var<uniform> spread: Spread;

struct Full {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Full(vec4(p * 2.0 - 1.0, 0.0, 1.0), vec2(p.x, 1.0 - p.y));
}
fn tap(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(origin, smooth_sampler, uv, 0.0).rgb; }

@fragment fn fs_down(in: Full) -> @location(0) vec4<f32> {
    let d = spread.reach * 0.5 / vec2<f32>(textureDimensions(origin));
    var c = tap(in.uv) * 4.0;
    c += tap(in.uv + d) + tap(in.uv - d);
    c += tap(in.uv + vec2(d.x, -d.y)) + tap(in.uv + vec2(-d.x, d.y));
    return vec4(c / 8.0, 1.0);
}
@fragment fn fs_up(in: Full) -> @location(0) vec4<f32> {
    let d = spread.reach * 0.5 / vec2<f32>(textureDimensions(origin));
    var c = tap(in.uv + vec2(d.x * 2.0, 0.0)) + tap(in.uv - vec2(d.x * 2.0, 0.0));
    c += tap(in.uv + vec2(0.0, d.y * 2.0)) + tap(in.uv - vec2(0.0, d.y * 2.0));
    c += (tap(in.uv + d) + tap(in.uv - d)) * 2.0;
    c += (tap(in.uv + vec2(d.x, -d.y)) + tap(in.uv + vec2(-d.x, d.y))) * 2.0;
    return vec4(c / 12.0, 1.0);
}
