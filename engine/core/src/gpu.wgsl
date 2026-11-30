// Separable convolution for the blur family, the GPU twin of `filters::separable`.
// Pixels are packed RGBA8. Samples are clamped to the edge, like the CPU path. The
// horizontal pass keeps full float precision; only the vertical pass rounds.

struct Params { width: u32, height: u32, rad: u32, pad: u32 }
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> weights: array<f32>;
@group(0) @binding(2) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read_write> mid: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> dst: array<u32>;

fn unpack(v: u32) -> vec4<f32> {
    return vec4<f32>(f32(v & 255u), f32((v >> 8u) & 255u), f32((v >> 16u) & 255u), f32(v >> 24u));
}

@compute @workgroup_size(16, 16)
fn horizontal(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.width || id.y >= p.height) { return; }
    var acc = vec4<f32>(0.0);
    let n = 2u * p.rad + 1u;
    let last = i32(p.width) - 1;
    for (var i = 0u; i < n; i = i + 1u) {
        let sx = clamp(i32(id.x) + i32(i) - i32(p.rad), 0, last);
        acc = acc + unpack(src[id.y * p.width + u32(sx)]) * weights[i];
    }
    mid[id.y * p.width + id.x] = acc;
}

@compute @workgroup_size(16, 16)
fn vertical(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.width || id.y >= p.height) { return; }
    var acc = vec4<f32>(0.0);
    let n = 2u * p.rad + 1u;
    let last = i32(p.height) - 1;
    for (var i = 0u; i < n; i = i + 1u) {
        let sy = clamp(i32(id.y) + i32(i) - i32(p.rad), 0, last);
        acc = acc + mid[u32(sy) * p.width + id.x] * weights[i];
    }
    let c = vec4<u32>(clamp(round(acc), vec4<f32>(0.0), vec4<f32>(255.0)));
    dst[id.y * p.width + id.x] = c.x | (c.y << 8u) | (c.z << 16u) | (c.w << 24u);
}
