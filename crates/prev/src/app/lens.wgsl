// The same pass crops the original art and presents the cached glass composite.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> style: vec4<f32>;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) i: u32) -> Vertex {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Vertex(vec4<f32>(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0), uv);
}

@fragment
fn fragment(in: Vertex) -> @location(0) vec4<f32> {
    // Keep the "A" in frame when the window is wider than the art.
    let anchor = vec2(0.5, 0.2);
    let uv = (in.uv - anchor) * style.xy + anchor;
    let color = textureSample(picture, linear_sampler, uv);
    // Colors here are linear. Shade copy and controls without dulling the files.
    let navy = vec3(0.004, 0.007, 0.033) + color.rgb * 0.026;
    let shade = style.z * (1.0 - smoothstep(0.48, 0.78, in.uv.x));
    let rgb = mix(color.rgb, navy, shade);
    if style.w > 0.5 {
        let encoded = select(12.92 * rgb, 1.055 * pow(max(rgb, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, rgb > vec3(0.0031308));
        return vec4(encoded, color.a);
    }
    return vec4(rgb, color.a);
}
