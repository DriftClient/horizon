// The world's picture as the player wants it: sharpness, colours, and the frames before it.
struct Taste {
    // One pixel across and down; how much of the frames before stays; sharpness.
    step_blur: vec4<f32>,
    // Saturation, contrast, warmth; unused.
    colour: vec4<f32>,
}
@group(0) @binding(0) var now: texture_2d<f32>;
@group(0) @binding(1) var before: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> taste: Taste;
struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn vs_main(@builtin(vertex_index) i: u32) -> Out {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Out;
    out.clip = vec4(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2(p.x, 1.0 - p.y);
    return out;
}
fn seen(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(now, samp, uv, 0.0).rgb; }
@fragment fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let step = taste.step_blur.xy;
    var c = seen(in.uv);
    let sharp = taste.step_blur.w;
    if sharp > 0.0 {
        let left = seen(in.uv - vec2(step.x, 0.0));
        let right = seen(in.uv + vec2(step.x, 0.0));
        let up = seen(in.uv - vec2(0.0, step.y));
        let down = seen(in.uv + vec2(0.0, step.y));
        let raised = c + (c * 4.0 - left - right - up - down) * sharp * 0.35;
        // Never brighter or darker than what is around it, or edges get halos.
        let low = min(c, min(min(left, right), min(up, down)));
        let high = max(c, max(max(left, right), max(up, down)));
        c = clamp(raised, low, high);
    }
    let grey = dot(c, vec3(0.299, 0.587, 0.114));
    c = mix(vec3(grey), c, taste.colour.x);
    c = (c - 0.5) * taste.colour.y + 0.5;
    c *= vec3(1.0 + taste.colour.z * 0.12, 1.0, 1.0 - taste.colour.z * 0.12);
    let blur = taste.step_blur.z;
    if blur > 0.0 { c = mix(c, textureSampleLevel(before, samp, in.uv, 0.0).rgb, blur); }
    return vec4(clamp(c, vec3(0.0), vec3(1.0)), 1.0);
}
