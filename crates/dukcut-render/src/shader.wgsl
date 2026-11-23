struct Params {
    // xy = half-size of the layer in NDC, zw = center offset in NDC.
    rect: vec4f,
    // x = opacity.
    style: vec4f,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var y_tex: texture_2d<f32>;
@group(0) @binding(3) var u_tex: texture_2d<f32>;
@group(0) @binding(4) var v_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    let ndc = (corner * 2.0 - 1.0) * params.rect.xy + params.rect.zw;
    var out: VsOut;
    out.pos = vec4f(ndc.x, -ndc.y, 0.0, 1.0);
    out.uv = corner;
    return out;
}

// BT.709 limited range. Other matrices/ranges arrive with real color management.
@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let y = textureSample(y_tex, samp, in.uv).r - 16.0 / 255.0;
    let u = textureSample(u_tex, samp, in.uv).r - 0.5;
    let v = textureSample(v_tex, samp, in.uv).r - 0.5;
    let rgb = vec3f(
        1.164384 * y + 1.792741 * v,
        1.164384 * y - 0.213249 * u - 0.532909 * v,
        1.164384 * y + 2.112402 * u,
    );
    return vec4f(rgb, params.style.x);
}
