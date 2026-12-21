struct View {
    rect: vec4f,
    desk_origin: vec2f,
    scale: f32,
    paper: u32,
}

@group(0) @binding(0) var canvas: texture_2d<f32>;
@group(0) @binding(1) var canvas_sampler: sampler;
@group(0) @binding(2) var<uniform> view: View;
@group(0) @binding(3) var border: texture_2d<f32>;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let clip = corner * vec2f(2, -2) + vec2f(-1, 1);
    return Vertex(vec4f(clip, 0, 1), (corner - view.rect.xy) / view.rect.zw);
}

// The border and the result are straight RGBA. Only the ink is premultiplied.
fn stamp(uv: vec2f) -> vec4f {
    if any(uv < vec2f(0)) || any(uv >= vec2f(1)) { return vec4f(0); }
    let trim = textureSampleLevel(border, canvas_sampler, uv, 0);
    if !inside_opening(uv * vec2f(width, height)) { return trim; }
    let ink = textureSampleLevel(canvas, canvas_sampler, uv, 0);
    let paper = unpack4x8unorm(view.paper).bgr;
    let art = ink.rgb + paper * (1.0 - ink.a);
    return vec4f(mix(art, trim.rgb, trim.a), 1);
}

@fragment
fn fragment(input: Vertex) -> @location(0) vec4f {
    let color = stamp(input.uv);
    if view.scale == 0.0 { return color; } // Document export, no desk or shadow.

    let grid = (input.position.xy / view.scale - view.desk_origin) / 21.0;
    let radius = length((grid - round(grid)) * 21.0);
    let desk = mix(vec3f(189, 204, 236), vec3f(226, 235, 255), smoothstep(1.25, 1.5, radius));
    let shadow = stamp(input.uv - dpdy(input.uv) * (6.0 * view.scale)).a;
    let base = mix(desk, vec3f(84, 65, 101), shadow * (48.0 / 255.0));
    return vec4f(mix(base / 255.0, color.rgb, color.a), 1);
}
