override width: f32;
override height: f32;
override inset: f32;

// The ink and paper share one rounded opening in document pixels.
fn inside_opening(point: vec2f) -> bool {
    let radius = 14.0;
    let center = vec2f(width, height) * 0.5;
    let corner = abs(point - center) - center + vec2f(inset + radius);
    return length(max(corner, vec2f(0))) <= radius;
}
