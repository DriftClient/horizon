// What a pass of the executable is given (`horizon_hooks::shaders`). Its own code follows this.
struct Scene {
    // Places are blocks from the camera.
    clip_from_place: mat4x4<f32>,
    place_from_clip: mat4x4<f32>,
    // The camera's place in blocks within 4096, and seconds.
    eye: vec4<f32>,
    // Where the sun is, and how much day there is from 0 to 1.
    sun: vec4<f32>,
    // The camera's right and up.
    right: vec4<f32>,
    up: vec4<f32>,
    // Width and height in pixels.
    view: vec4<f32>,
    numbers: array<vec4<f32>, 256>,
}
@group(0) @binding(0) var<uniform> scene: Scene;
