struct Stroke {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) start: vec2f,
    @location(1) @interpolate(flat) end: vec2f,
    @location(2) @interpolate(flat) radius: f32,
}

@vertex
fn vertex(
    @builtin(vertex_index) index: u32,
    @location(0) start: vec2f,
    @location(1) end: vec2f,
    @location(2) radius: f32,
) -> Stroke {
    let margin = vec2f(radius + 1.0);
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let point = mix(min(start, end) - margin, max(start, end) + margin, corner);
    let clip = point / vec2f(width, height) * vec2f(2, -2) + vec2f(-1, 1);
    return Stroke(vec4f(clip, 0, 1), start, end, radius);
}

@fragment
fn fragment(stroke: Stroke) -> @location(0) vec4f {
    if !inside_opening(stroke.position.xy) { discard; }
    // Distance to the finite segment gives round caps, including a dot for a click.
    let delta = stroke.end - stroke.start;
    let offset = stroke.position.xy - stroke.start;
    let t = clamp(dot(offset, delta) / max(dot(delta, delta), 0.0001), 0.0, 1.0);
    let distance = length(offset - t * delta);
    let coverage = 1.0 - smoothstep(stroke.radius - 0.5, stroke.radius + 0.5, distance);
    return vec4f(coverage);
}
