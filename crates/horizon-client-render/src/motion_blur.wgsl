// Motion blur, in linear light: along the way each place took across the screen, and the frames
// before it.
struct Motion {
    // From this frame's clip space to that of a moment ago.
    back: mat4x4<f32>,
    // How much of that way is blurred over, the most of the screen it may cover, samples, and how
    // much of the frames before stays.
    amount: vec4<f32>,
}
@group(0) @binding(0) var now: texture_2d<f32>;
@group(0) @binding(1) var before: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> motion: Motion;
@group(0) @binding(4) var depth: texture_depth_2d;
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
fn light(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3(0.0)), vec3(2.2)); }
fn shown(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3(0.0)), vec3(1.0 / 2.2)); }
@fragment fn fs_smear(in: Out) -> @location(0) vec4<f32> {
    let sharp = textureSampleLevel(now, samp, in.uv, 0.0).rgb;
    let room = vec2<f32>(textureDimensions(depth));
    let far = textureLoad(depth, vec2<i32>(min(in.uv * room, room - 1.0)), 0);
    let then = motion.back * vec4(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0, far, 1.0);
    if then.w <= 1e-6 { return vec4(sharp, 1.0); }
    let was = then.xy / then.w * vec2(0.5, -0.5) + 0.5;
    var way = (in.uv - was) * motion.amount.x;
    let size = vec2<f32>(textureDimensions(now));
    // As long as it may be at most, without a hard end.
    let long = length(way * vec2(size.x / size.y, 1.0));
    way /= 1.0 + long / motion.amount.y;
    let pixels = length(way * size);
    if pixels < 0.75 { return vec4(sharp, 1.0); }
    let count = clamp(ceil(pixels * 0.6), 3.0, motion.amount.z);
    // Each pixel begins at a place of its own between two samples: fine grain instead of steps.
    let grain = fract(52.9829189 * fract(dot(floor(in.clip.xy), vec2(0.06711056, 0.00583715))));
    var sum = vec3(0.0);
    for (var i = 0.0; i < count; i += 1.0) {
        let at = in.uv + way * ((i + grain) / count - 0.5);
        sum += light(textureSampleLevel(now, samp, at, 0.0).rgb);
    }
    return vec4(shown(sum / count), 1.0);
}
struct Trail {
    @location(0) frame: vec4<f32>,
    @location(1) kept: vec4<f32>,
}
@fragment fn fs_trail(in: Out) -> Trail {
    let c = light(textureSampleLevel(now, samp, in.uv, 0.0).rgb);
    let old = textureSampleLevel(before, samp, in.uv, 0.0).rgb;
    let mixed = mix(c, old, motion.amount.w);
    return Trail(vec4(shown(mixed), 1.0), vec4(mixed, 1.0));
}
