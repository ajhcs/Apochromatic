// The lens samples the just-drawn toolbar, including anti-aliased glyphs.
// The magnification eases to 1:1 at the boundary so no light or image leaks.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) rect: vec4<f32>,
    @location(2) params: vec4<f32>,
    @location(3) view: vec2<f32>,
}
@vertex fn vertex(@builtin(vertex_index) i:u32,
    @location(0) rect:vec4<f32>, @location(1) params:vec4<f32>, @location(2) view:vec2<f32>) -> Vertex {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Vertex(vec4(uv * vec2(2., -2.) + vec2(-1., 1.), 0., 1.), uv, rect, params, view);
}

// Positive inside the glass. A long button has a cylindrical midsection
// with hemispherical end caps, while a square button becomes a round lens.
fn profile(p: vec2<f32>, half_size: vec2<f32>) -> vec3<f32> {
    let r = min(half_size.x, half_size.y);
    let core = half_size - r;
    let radial = p - clamp(p, -core, core);
    return vec3(radial / max(length(radial), 0.001), r - length(radial));
}

// This is one continuous view through the glass. The mapping of source
// radius to visible radius never reverses, even where the glass rolls off.
// Limit every filter footprint to the original control, including at 1x.
fn sample_at(point:vec2<f32>, rect:vec4<f32>, scale:f32, dims:vec2<f32>) -> vec3<f32> {
    let px = clamp(rect.zw * 0.5 + point * scale, vec2(0.5), rect.zw - 0.5);
    return textureSampleLevel(source, linear_sampler, (rect.xy + px) / dims, 0.).rgb;
}

// The focus plane falls away more rapidly across the curvature than
// along its tangent. A broad, anisotropic filter blurs ink into the edge
// without drawing an inverted or displaced second image of the control.
fn defocus(input:Vertex, pos:vec2<f32>, n:vec2<f32>, spread:f32, dims:vec2<f32>, center:vec3<f32>) -> vec3<f32> {
    let scale = input.params.z;
    // Overlapping taps along the radius avoid the hard echoes a sparse
    // filter produces on thin, high-contrast icon strokes at 2x and 4x.
    let r = spread * n;
    let t = spread * 0.50 * vec2(-n.y,n.x);
    var sum = center * 0.10;
    var weight = 0.10;
    for(var i = -6; i <= 6; i++) {
        let u = f32(i) / 4.;
        let w = exp2(-1.80 * u * u);
        let mid = pos + r * u;
        let left = mid - t * 0.84;
        let right = mid + t * 0.84;
        sum += w * (0.50 * sample_at(mid, input.rect, scale, dims)
                  + 0.25 * sample_at(left, input.rect, scale, dims)
                  + 0.25 * sample_at(right, input.rect, scale, dims));
        weight += w;
    }
    return sum / weight;
}

@fragment fn fragment(input:Vertex) -> @location(0) vec4<f32> {
    let strength = input.params.x;
    let dark = input.params.y;
    let scale = input.params.z;
    let lift = input.params.w;
    let half_size = 0.5 * input.rect.zw / scale;
    let p = (input.uv * 2. - 1.) * half_size;
    let extent = max(half_size - 2.65, vec2(0.5));
    let radius = min(extent.x,extent.y);
    let top = p + vec2(0., lift * 0.80);
    let prof = profile(top, extent);
    let n = prof.xy;
    let depth = prof.z;
    let aa = 0.62 / scale;
    let surface = smoothstep(-aa, aa, depth);
    let base_d = profile(p - vec2(0., 0.72 * lift), extent).z;
    let base = smoothstep(-aa, aa, base_d);
    if (depth < -aa && base_d < -aa) { discard; }

    let dimensions = vec2<f32>(textureDimensions(source));
    let uv = (input.rect.xy + input.uv * input.rect.zw) / dimensions;
    let original = textureSampleLevel(source, linear_sampler, uv, 0.);
    let aspect = min(1., extent.y / extent.x);
    let icon = smoothstep(0.62, 0.94, aspect);
    // Preserve the text baseline under a long barrel. A small tilt shifts
    // the focus near the rim, while the central image stays stationary.
    let radial = clamp(1. - depth / radius, 0., 1.);
    // Keep the entire glyph on the clear part of the lens. Only the
    // outer shoulder tilts and loses focus, even on a small round button.
    let slope = smoothstep(mix(0.80, 0.74, icon), 0.99, radial);
    let bend = smoothstep(0.76, 1., radial);
    let zoom = (0.069 + 0.068 * lift) * strength * icon;
    let rolloff = (1. - bend) * zoom;
    let tilt = input.view * min(1.3, radius * 0.085);
    let point = p * (1. - rolloff) - slope * (tilt + n * (1. - icon) * 0.62);
    var through = sample_at(point, input.rect, scale, dimensions);
    if (slope > 0.035) {
        let aperture = min(2.45, radius * 0.15) * slope * (0.8 + 0.20 * lift);
        let soft = defocus(input, point, n, aperture, dimensions, through);
        through = mix(through, soft, smoothstep(0., 0.43, slope));
    } else if (icon > 0.) {
        // Compensate for the bilinear sampling of magnified vector strokes.
        let dx = vec2(1. / scale, 0.);
        let dy = vec2(0., 1. / scale);
        let neighbours = sample_at(point+dx, input.rect, scale, dimensions)
                       + sample_at(point-dx, input.rect, scale, dimensions)
                       + sample_at(point+dy, input.rect, scale, dimensions)
                       + sample_at(point-dy, input.rect, scale, dimensions);
        through = clamp(through + (through - neighbours * 0.25) * 0.35, vec3(0.), vec3(1.));
    }
    // Transmission drops gradually with the thickness of the curved edge.
    // No mirrored surface, specular strip, or detached ring of glyph pixels.
    let falloff = smoothstep(0.61, 1., radial);
    let edge = 1. - smoothstep(0., 0.84 + aa, depth);
    let vertical = clamp(0.5 - top.y / (2. * radius), 0., 1.);
    let orientation = clamp(0.55 - 0.34*n.y - 0.16*n.x, 0., 1.);
    let fog = mix(vec3(0.81,0.84,0.89), vec3(0.105,0.12,0.15), dark);
    var glass = mix(through, fog, 0.29 * falloff + 0.06 * edge);
    glass *= 1. - (0.012 + 0.105 * (1. - orientation)) * falloff;
    glass += vec3(0.024,0.026,0.029) * vertical * (0.50 + dark * 0.42);
    glass = mix(glass, vec3(1.), edge * orientation * (0.82 - 0.37 * dark));
    // A diffuse contact shadow is strongest under the raised bottom lip.
    let wall = mix(original.rgb * (0.85 - 0.085 * lift), glass, 0.45);
    let color = mix(mix(original.rgb, wall, base), glass, surface);
    return vec4(mix(original.rgb, color, strength), original.a);
}
