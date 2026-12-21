//! Stroke processing adapted from `point_processor.rs` and `batteries.rs` in
//! [awrse's `awe` crate](https://github.com/tauseefk/awrse/tree/b6c5c505f48de75b9c8e431c18a0a39c355436e2/awe.rs/awe/src).

type Point = [f32; 2];

/// Streaming Catmull–Rom interpolation in document pixels.
/// Draw the starting dot immediately, then connect each emitted point in order.
pub struct CatmullRom {
    dots: [Point; 3],
    tip: Point,
}

impl CatmullRom {
    #[must_use]
    pub const fn new(start: Point) -> Self {
        Self {
            dots: [start; 3],
            tip: start,
        }
    }

    /// A new sample more than one pixel away fixes the preceding span's tangent.
    pub fn push(&mut self, point: Point, mut emit: impl FnMut(Point)) {
        self.tip = point;
        let [_, p1, p2] = self.dots;
        if distance_squared(p2, point) > 1. {
            self.span(point, &mut emit);
            self.dots = [p1, p2, point];
        }
    }

    /// Repeat the last control point and retain even a subpixel release motion.
    pub fn finish(self, mut emit: impl FnMut(Point)) {
        let end = self.dots[2];
        self.span(end, &mut emit);
        if self.tip != end {
            emit(self.tip);
        }
    }

    fn span(&self, next: Point, emit: &mut impl FnMut(Point)) {
        let [p0, p1, p2] = self.dots;
        if p1 != p2 {
            let bezier = catmull_rom_to_bezier([p0, p1, p2, next]);
            flatten(bezier, 10, emit);
        }
    }
}

fn catmull_rom_to_bezier([p0, p1, p2, p3]: [Point; 4]) -> [Point; 4] {
    let handle = |at: Point, toward: Point, away: Point| {
        let dx = (toward[0] - away[0]) / 6.;
        let dy = (toward[1] - away[1]) / 6.;
        // A fast flick between two short moves can pull the curve backwards.
        // Limit both handles at a knot equally, ignoring duplicated endpoints.
        let limit_squared = distance_squared(at, toward).min(distance_squared(at, away));
        let length_squared = dx * dx + dy * dy;
        let scale = if limit_squared > 0. && length_squared > limit_squared {
            (limit_squared / length_squared).sqrt()
        } else {
            1.
        };
        [at[0] + dx * scale, at[1] + dy * scale]
    };
    [p1, handle(p1, p2, p0), handle(p2, p1, p3), p2]
}

fn distance_squared(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

fn midpoint(a: Point, b: Point) -> Point {
    [a[0].midpoint(b[0]), a[1].midpoint(b[1])]
}

// The brush draws connected segments, not spaced dabs. Subdivide with de Casteljau
// only while a handle is more than a quarter pixel from the straight segment.
fn flatten([d0, d1, d2, d3]: [Point; 4], depth: u8, emit: &mut impl FnMut(Point)) {
    let [dx, dy] = [d3[0] - d0[0], d3[1] - d0[1]];
    let length_squared = distance_squared(d0, d3);
    let close = |p: Point| {
        let projection = (p[0] - d0[0]) * dx + (p[1] - d0[1]) * dy;
        let t = (projection / length_squared.max(f32::EPSILON)).clamp(0., 1.);
        distance_squared(p, [d0[0] + t * dx, d0[1] + t * dy]) <= 0.25 * 0.25
    };
    if depth == 0 || (close(d1) && close(d2)) {
        emit(d3);
        return;
    }

    let d01 = midpoint(d0, d1);
    let d12 = midpoint(d1, d2);
    let d23 = midpoint(d2, d3);
    let d012 = midpoint(d01, d12);
    let d123 = midpoint(d12, d23);
    let bez = midpoint(d012, d123);
    flatten([d0, d01, d012, bez], depth - 1, emit);
    flatten([bez, d123, d23, d3], depth - 1, emit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_pass_through_the_knots_and_bow_out_at_a_turn() {
        let [a, b, c, d] = [[0., 80.], [0., 0.], [80., 0.], [80., 80.]];
        let mut curve = CatmullRom::new(a);
        let mut points = vec![a];
        curve.push(b, |p| points.push(p));
        assert_eq!(points, [a]);
        curve.push(c, |p| points.push(p));
        assert_eq!(points.last(), Some(&b));
        curve.push(d, |p| points.push(p));
        // At t = 1/2 the Catmull–Rom weights are [-1, 9, 9, -1] / 16.
        assert!(points.contains(&[40., -10.]));
        assert_eq!(points.last(), Some(&c));
        curve.finish(|p| points.push(p));
        assert_eq!(points.last(), Some(&d));
        assert!(points.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn dots_short_drags_and_straight_spans_keep_exact_endpoints() {
        let start = [100., 200.];
        let end = [1100., 200.];
        let tip = [1100.25, 200.5];
        for (moves, expected) in [
            (vec![start, start], vec![start]),
            (vec![[100.5, 200.]], vec![start, [100.5, 200.]]),
            (vec![end, end], vec![start, end]),
            (vec![[101., 200.], end, tip], vec![start, end, tip]),
            (
                vec![[102., 200.], [1098., 200.], end],
                vec![start, [102., 200.], [1098., 200.], end],
            ),
        ] {
            let mut curve = CatmullRom::new(start);
            let mut points = vec![start];
            for point in moves {
                curve.push(point, |p| points.push(p));
            }
            curve.finish(|p| points.push(p));
            assert_eq!(points, expected);
        }
    }
}
