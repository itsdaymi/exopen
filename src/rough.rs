//! Hand-drawn ("sketchy") geometry for shapes.
//!
//! The line, ellipse and hachure algorithms follow rough.js (MIT, Preet Shihn),
//! which is what gives Excalidraw its look. Everything is driven by a seeded
//! generator so a shape keeps the same wobble every time it is redrawn.

use crate::model::{Bounds, FillStyle, Object, Pt, Shape, StrokeStyle, arrow_head_len, corner_cut};

/// A path instruction in logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Move(Pt),
    Line(Pt),
    Cubic(Pt, Pt, Pt),
    Close,
}

/// Everything needed to paint one shape, back to front.
#[derive(Default, Debug)]
pub struct Sketch {
    /// Closed area for a solid background.
    pub fill: Vec<Op>,
    /// Hatching strokes for hachure and cross-hatch backgrounds.
    pub hatch: Vec<Op>,
    /// Width to stroke `hatch` with.
    pub hatch_width: f32,
    /// The outline strokes.
    pub outline: Vec<Op>,
    /// An arrow's head. Kept apart so it stays solid on a dashed or dotted arrow.
    pub head: Vec<Op>,
}

/// The pseudo-random generator rough.js uses, so results are stable per seed.
struct Rng(i32);

impl Rng {
    fn new(seed: u32) -> Self {
        // A zero seed would stay zero forever.
        Self((seed as i32).wrapping_abs().max(1))
    }

    /// Uniform in 0..1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(48271);
        ((self.0 & 0x7fff_ffff) as f64 / 2_147_483_648.0) as f32
    }
}

struct Pen {
    rng: Rng,
    roughness: f32,
    bowing: f32,
    max_offset: f32,
    /// Keep line end points exactly on their vertices.
    preserve_vertices: bool,
    /// Draw every line twice, like a pencil going back over itself.
    multi_stroke: bool,
    ops: Vec<Op>,
}

impl Pen {
    fn new(seed: u32, roughness: f32, multi_stroke: bool) -> Self {
        Self {
            rng: Rng::new(seed),
            roughness,
            bowing: 1.0,
            max_offset: 2.0,
            preserve_vertices: roughness < 2.0,
            multi_stroke: multi_stroke && roughness > 0.0,
            ops: Vec::new(),
        }
    }

    fn offset(&mut self, min: f32, max: f32, gain: f32) -> f32 {
        self.roughness * gain * (self.rng.next() * (max - min) + min)
    }

    fn offset_sym(&mut self, x: f32, gain: f32) -> f32 {
        self.offset(-x, x, gain)
    }

    fn line(&mut self, a: Pt, b: Pt) {
        self.line_pass(a, b, false);
        if self.multi_stroke {
            self.line_pass(a, b, true);
        }
    }

    fn line_pass(&mut self, a: Pt, b: Pt, overlay: bool) {
        let length_sq = (a.x - b.x).powi(2) + (a.y - b.y).powi(2);
        let length = length_sq.sqrt();
        let gain = if length < 200.0 {
            1.0
        } else if length > 500.0 {
            0.4
        } else {
            -0.001_666_8 * length + 1.233_334
        };
        let mut offset = self.max_offset;
        if offset * offset * 100.0 > length_sq {
            offset = length / 10.0;
        }
        let spread = if overlay { offset * 0.5 } else { offset };
        let diverge = 0.2 + self.rng.next() * 0.2;
        let mid_x = self.bowing * self.max_offset * (b.y - a.y) / 200.0;
        let mid_y = self.bowing * self.max_offset * (a.x - b.x) / 200.0;
        let mid_x = self.offset_sym(mid_x, gain);
        let mid_y = self.offset_sym(mid_y, gain);

        let start = if self.preserve_vertices {
            a
        } else {
            Pt::new(a.x + self.offset_sym(spread, gain), a.y + self.offset_sym(spread, gain))
        };
        self.ops.push(Op::Move(start));
        let c1 = Pt::new(
            mid_x + a.x + (b.x - a.x) * diverge + self.offset_sym(spread, gain),
            mid_y + a.y + (b.y - a.y) * diverge + self.offset_sym(spread, gain),
        );
        let c2 = Pt::new(
            mid_x + a.x + 2.0 * (b.x - a.x) * diverge + self.offset_sym(spread, gain),
            mid_y + a.y + 2.0 * (b.y - a.y) * diverge + self.offset_sym(spread, gain),
        );
        let end = if self.preserve_vertices {
            b
        } else {
            Pt::new(b.x + self.offset_sym(spread, gain), b.y + self.offset_sym(spread, gain))
        };
        self.ops.push(Op::Cubic(c1, c2, end));
    }

    /// A rounded corner from `start` to `end`, bending towards `corner`.
    fn corner(&mut self, start: Pt, corner: Pt, end: Pt) {
        let passes = if self.multi_stroke { 2 } else { 1 };
        for pass in 0..passes {
            let spread = if pass == 0 { 1.0 } else { 0.6 };
            let jitter =
                |pen: &mut Pen, p: Pt| Pt::new(p.x + pen.offset_sym(spread, 1.0), p.y + pen.offset_sym(spread, 1.0));
            let (s, e) = if self.preserve_vertices { (start, end) } else { (jitter(self, start), jitter(self, end)) };
            // A quadratic curve written as a cubic, with wobbly control points.
            let c1 = jitter(self, start.lerp(corner, 2.0 / 3.0));
            let c2 = jitter(self, end.lerp(corner, 2.0 / 3.0));
            self.ops.push(Op::Move(s));
            self.ops.push(Op::Cubic(c1, c2, e));
        }
    }

    /// A closed polygon, optionally with rounded corners.
    fn polygon(&mut self, corners: &[Pt], radius: f32) {
        let n = corners.len();
        if radius <= 0.5 {
            for i in 0..n {
                self.line(corners[i], corners[(i + 1) % n]);
            }
            return;
        }
        let cuts: Vec<(Pt, Pt)> =
            (0..n).map(|i| corner_cut(corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n], radius)).collect();
        for i in 0..n {
            let (start, end) = cuts[i];
            self.corner(start, corners[i], end);
            self.line(end, cuts[(i + 1) % n].0);
        }
    }

    fn ellipse(&mut self, c: Pt, rx: f32, ry: f32) {
        let perimeter = std::f32::consts::TAU * ((rx * rx + ry * ry) / 2.0).sqrt();
        const CURVE_STEPS: f32 = 9.0;
        let steps = CURVE_STEPS.max(CURVE_STEPS / 200f32.sqrt() * perimeter.sqrt()).ceil();
        let increment = std::f32::consts::TAU / steps;
        let inner = self.offset(0.4, 1.0, 1.0);
        let overlap = increment * self.offset(0.1, inner.max(0.1), 1.0);
        self.ellipse_pass(increment, c, rx, ry, 1.0, overlap);
        if self.multi_stroke {
            self.ellipse_pass(increment, c, rx, ry, 1.5, 0.0);
        }
    }

    fn ellipse_pass(&mut self, increment: f32, c: Pt, rx: f32, ry: f32, offset: f32, overlap: f32) {
        use std::f32::consts::{FRAC_PI_2, TAU};
        if self.roughness == 0.0 {
            // No wobble: emit a clean closed curve.
            let mut pts = Vec::new();
            let mut angle = 0.0;
            while angle < TAU - 1e-4 {
                pts.push(Pt::new(c.x + rx * angle.cos(), c.y + ry * angle.sin()));
                angle += increment;
            }
            self.closed_curve(&pts);
            return;
        }
        let rad_offset = self.offset_sym(0.5, 1.0) - FRAC_PI_2;
        let mut pts = Vec::new();
        let at = |pen: &mut Pen, scale: f32, angle: f32| {
            Pt::new(
                pen.offset_sym(offset, 1.0) + c.x + scale * rx * angle.cos(),
                pen.offset_sym(offset, 1.0) + c.y + scale * ry * angle.sin(),
            )
        };
        pts.push(at(self, 0.9, rad_offset - increment));
        let end = TAU + rad_offset - 0.01;
        let mut angle = rad_offset;
        while angle < end {
            pts.push(at(self, 1.0, angle));
            angle += increment;
        }
        pts.push(at(self, 1.0, rad_offset + TAU + overlap * 0.5));
        pts.push(at(self, 0.98, rad_offset + overlap));
        pts.push(at(self, 0.9, rad_offset + overlap * 0.5));
        self.open_curve(&pts);
    }

    /// Catmull-Rom spline through `pts[1..len-1]`, as cubic segments.
    fn open_curve(&mut self, pts: &[Pt]) {
        if pts.len() < 4 {
            return;
        }
        self.ops.push(Op::Move(pts[1]));
        for i in 1..pts.len() - 2 {
            let (p0, p1, p2, p3) = (pts[i - 1], pts[i], pts[i + 1], pts[i + 2]);
            let c1 = Pt::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
            let c2 = Pt::new(p2.x + (p1.x - p3.x) / 6.0, p2.y + (p1.y - p3.y) / 6.0);
            self.ops.push(Op::Cubic(c1, c2, p2));
        }
    }

    fn closed_curve(&mut self, pts: &[Pt]) {
        let n = pts.len();
        if n < 3 {
            return;
        }
        self.ops.push(Op::Move(pts[0]));
        for i in 0..n {
            let (p0, p1, p2, p3) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
            let c1 = Pt::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
            let c2 = Pt::new(p2.x + (p1.x - p3.x) / 6.0, p2.y + (p1.y - p3.y) / 6.0);
            self.ops.push(Op::Cubic(c1, c2, p2));
        }
        self.ops.push(Op::Close);
    }
}

/// Excalidraw tones the roughness down on small shapes so they stay legible.
fn adjusted_roughness(obj: &Object) -> f32 {
    let roughness = obj.style.sloppiness.roughness();
    let g = obj.geometry_bounds();
    let (max, min) = (g.width().max(g.height()), g.width().min(g.height()));
    let linear = matches!(obj.shape, Shape::Line { .. } | Shape::Arrow { .. });
    // Big enough to carry the full effect; lines only have a length to go by.
    if max >= 50.0 && (min >= 20.0 || linear) {
        return roughness;
    }
    (roughness / if max < 10.0 { 3.0 } else { 2.0 }).min(2.5)
}

/// Parallel scan lines clipped to a polygon, travelling in direction `angle`.
fn hachure_lines(poly: &[Pt], gap: f32, angle: f32) -> Vec<(Pt, Pt)> {
    let gap = gap.max(1.0);
    let rotate = |p: Pt, a: f32| {
        let (s, c) = a.sin_cos();
        Pt::new(p.x * c - p.y * s, p.x * s + p.y * c)
    };
    // Rotate so the hatch direction becomes horizontal, scan, rotate back.
    let pts: Vec<Pt> = poly.iter().map(|&p| rotate(p, -angle)).collect();
    let Some(b) = Bounds::of(pts.iter().copied()) else { return Vec::new() };
    let mut lines = Vec::new();
    let mut y = b.min.y + gap * 0.5;
    let n = pts.len();
    let mut xs = Vec::new();
    while y < b.max.y {
        xs.clear();
        for i in 0..n {
            let (p, q) = (pts[i], pts[(i + 1) % n]);
            if (p.y <= y) != (q.y <= y) {
                xs.push(p.x + (y - p.y) / (q.y - p.y) * (q.x - p.x));
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] > 0.5 {
                lines.push((rotate(Pt::new(pair[0], y), angle), rotate(Pt::new(pair[1], y), angle)));
            }
        }
        y += gap;
    }
    lines
}

/// Direction of hachure lines: rough.js's default -41 degree hachure, which
/// reads as "/" strokes on screen.
const HACHURE_ANGLE: f32 = -49.0;

/// Build the sketch for a shape. Freehand strokes and text are not sketched.
pub fn sketch(obj: &Object) -> Sketch {
    let style = &obj.style;
    let roughness = adjusted_roughness(obj);
    let solid_line = style.stroke_style == StrokeStyle::Solid;
    let mut pen = Pen::new(obj.seed, roughness, solid_line);
    let mut out = Sketch::default();

    match &obj.shape {
        Shape::Rect { a, b } => {
            let r = Bounds::from_points(*a, *b);
            let corners = [r.min, Pt::new(r.max.x, r.min.y), r.max, Pt::new(r.min.x, r.max.y)];
            pen.polygon(&corners, obj.corner_radius());
        }
        Shape::Diamond { a, b } => {
            let r = Bounds::from_points(*a, *b);
            let c = r.center();
            let corners = [Pt::new(c.x, r.min.y), Pt::new(r.max.x, c.y), Pt::new(c.x, r.max.y), Pt::new(r.min.x, c.y)];
            pen.polygon(&corners, obj.corner_radius());
        }
        Shape::Ellipse { a, b } => {
            let r = Bounds::from_points(*a, *b);
            pen.ellipse(r.center(), r.width() * 0.5, r.height() * 0.5);
        }
        Shape::Line { a, b } => pen.line(*a, *b),
        Shape::Arrow { a, b } => {
            pen.line(*a, *b);
            let shaft = std::mem::take(&mut pen.ops);
            let head = arrow_head_len(Bounds::from_points(*a, *b), style.width);
            let dir = (b.y - a.y).atan2(b.x - a.x);
            if head > 1.0 {
                for side in [-1.0f32, 1.0] {
                    let ang = dir + std::f32::consts::PI + side * 20f32.to_radians();
                    pen.line(*b, Pt::new(b.x + head * ang.cos(), b.y + head * ang.sin()));
                }
            }
            out.head = std::mem::replace(&mut pen.ops, shaft);
        }
        Shape::Stroke { .. } | Shape::Text { .. } => return out,
    }
    out.outline = std::mem::take(&mut pen.ops);

    if style.fill.is_some()
        && let Some(poly) = obj.polygon()
        && poly.len() >= 3
    {
        match style.fill_style {
            FillStyle::Solid => {
                out.fill.push(Op::Move(poly[0]));
                out.fill.extend(poly[1..].iter().map(|&p| Op::Line(p)));
                out.fill.push(Op::Close);
            }
            FillStyle::Hachure | FillStyle::CrossHatch => {
                let gap = style.width * 4.0;
                let base = HACHURE_ANGLE.to_radians();
                let angles: &[f32] = if style.fill_style == FillStyle::CrossHatch {
                    &[base, base + std::f32::consts::FRAC_PI_2]
                } else {
                    &[base]
                };
                for &angle in angles {
                    for (p, q) in hachure_lines(&poly, gap, angle) {
                        pen.line(p, q);
                    }
                }
                out.hatch = std::mem::take(&mut pen.ops);
                out.hatch_width = (style.width * 0.5).max(1.0);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Color, Edges, Sloppiness, Style};

    fn shape(shape: Shape, sloppiness: Sloppiness) -> Object {
        Object { id: 1, seed: 12345, style: Style { sloppiness, edges: Edges::Sharp, ..Style::default() }, shape }
    }

    fn rect(sloppiness: Sloppiness) -> Object {
        shape(Shape::Rect { a: Pt::new(100.0, 100.0), b: Pt::new(400.0, 300.0) }, sloppiness)
    }

    fn points(ops: &[Op]) -> Vec<Pt> {
        ops.iter()
            .flat_map(|op| match *op {
                Op::Move(p) | Op::Line(p) => vec![p],
                Op::Cubic(a, b, c) => vec![a, b, c],
                Op::Close => vec![],
            })
            .collect()
    }

    /// Largest distance of any outline point from the ideal rectangle edge.
    fn max_deviation(obj: &Object) -> f32 {
        let g = obj.geometry_bounds();
        points(&sketch(obj).outline)
            .iter()
            .map(|p| {
                let dx = (p.x - g.min.x).abs().min((p.x - g.max.x).abs());
                let dy = (p.y - g.min.y).abs().min((p.y - g.max.y).abs());
                dx.min(dy)
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn same_seed_gives_same_sketch() {
        let a = sketch(&rect(Sloppiness::Cartoonist));
        let b = sketch(&rect(Sloppiness::Cartoonist));
        assert_eq!(a.outline, b.outline);
    }

    #[test]
    fn different_seed_changes_sketch() {
        let a = rect(Sloppiness::Artist);
        let mut b = rect(Sloppiness::Artist);
        b.seed = 999;
        assert_ne!(sketch(&a).outline, sketch(&b).outline);
    }

    #[test]
    fn architect_is_exact() {
        assert!(max_deviation(&rect(Sloppiness::Architect)) < 1e-3);
    }

    #[test]
    fn sloppiness_levels_get_progressively_rougher() {
        let architect = max_deviation(&rect(Sloppiness::Architect));
        let artist = max_deviation(&rect(Sloppiness::Artist));
        let cartoonist = max_deviation(&rect(Sloppiness::Cartoonist));
        assert!(architect < artist, "{architect} < {artist}");
        assert!(artist < cartoonist, "{artist} < {cartoonist}");
    }

    #[test]
    fn architect_draws_each_edge_once_and_artist_twice() {
        let moves = |o: &Object| sketch(o).outline.iter().filter(|op| matches!(op, Op::Move(_))).count();
        assert_eq!(moves(&rect(Sloppiness::Architect)), 4);
        assert_eq!(moves(&rect(Sloppiness::Artist)), 8);
    }

    #[test]
    fn dashed_strokes_are_not_doubled() {
        let mut r = rect(Sloppiness::Artist);
        r.style.stroke_style = StrokeStyle::Dashed;
        let moves = sketch(&r).outline.iter().filter(|op| matches!(op, Op::Move(_))).count();
        assert_eq!(moves, 4);
    }

    #[test]
    fn arrow_head_is_kept_apart_from_the_shaft() {
        let arrow = shape(Shape::Arrow { a: Pt::new(100.0, 100.0), b: Pt::new(400.0, 300.0) }, Sloppiness::Architect);
        let sk = sketch(&arrow);
        // One stroke for the shaft, two for the head, both ending at the tip.
        assert_eq!(sk.outline.iter().filter(|op| matches!(op, Op::Move(_))).count(), 1);
        assert_eq!(sk.head.iter().filter(|op| matches!(op, Op::Move(_))).count(), 2);
        assert!(points(&sk.head).iter().any(|p| p.dist(Pt::new(400.0, 300.0)) < 0.01));
        // Other shapes have no head.
        assert!(sketch(&rect(Sloppiness::Artist)).head.is_empty());
    }

    #[test]
    fn sketch_stays_inside_paint_bounds() {
        for sloppiness in [Sloppiness::Architect, Sloppiness::Artist, Sloppiness::Cartoonist] {
            for seed in 1..200u32 {
                for s in [
                    Shape::Rect { a: Pt::new(100.0, 100.0), b: Pt::new(700.0, 500.0) },
                    Shape::Diamond { a: Pt::new(100.0, 100.0), b: Pt::new(260.0, 400.0) },
                    Shape::Ellipse { a: Pt::new(100.0, 100.0), b: Pt::new(500.0, 180.0) },
                    Shape::Arrow { a: Pt::new(100.0, 100.0), b: Pt::new(130.0, 600.0) },
                    Shape::Line { a: Pt::new(100.0, 100.0), b: Pt::new(900.0, 110.0) },
                ] {
                    let mut o = shape(s, sloppiness);
                    o.seed = seed;
                    o.style.fill = Some(Color::rgb(1, 2, 3));
                    let sk = sketch(&o);
                    // Stroke width is painted on top of the path, so leave room for half of it.
                    let limit = o.paint_bounds().expand(-o.style.width * 0.5);
                    for p in points(&sk.outline).iter().chain(&points(&sk.hatch)).chain(&points(&sk.head)) {
                        assert!(limit.contains(*p), "{:?} seed {seed}: {p:?} outside {limit:?}", o.shape);
                    }
                }
            }
        }
    }

    #[test]
    fn hachure_lines_stay_inside_polygon_bounds() {
        let poly = [Pt::new(0.0, 0.0), Pt::new(100.0, 0.0), Pt::new(100.0, 60.0), Pt::new(0.0, 60.0)];
        let lines = hachure_lines(&poly, 8.0, HACHURE_ANGLE.to_radians());
        assert!(lines.len() > 5);
        let b = Bounds::of(poly).unwrap().expand(0.01);
        for (p, q) in lines {
            assert!(b.contains(p) && b.contains(q));
        }
    }

    #[test]
    fn fill_styles_produce_the_right_layers() {
        let mut r = rect(Sloppiness::Artist);
        assert!(sketch(&r).fill.is_empty() && sketch(&r).hatch.is_empty());
        r.style.fill = Some(Color::rgb(0, 0, 0));
        r.style.fill_style = FillStyle::Solid;
        assert!(!sketch(&r).fill.is_empty() && sketch(&r).hatch.is_empty());
        r.style.fill_style = FillStyle::Hachure;
        let hachure = sketch(&r).hatch.len();
        assert!(hachure > 0 && sketch(&r).fill.is_empty());
        r.style.fill_style = FillStyle::CrossHatch;
        assert!(sketch(&r).hatch.len() > hachure);
    }

    #[test]
    fn tiny_shapes_are_toned_down() {
        let tiny = shape(Shape::Rect { a: Pt::new(0.0, 0.0), b: Pt::new(8.0, 8.0) }, Sloppiness::Cartoonist);
        assert!(adjusted_roughness(&tiny) < Sloppiness::Cartoonist.roughness());
        assert_eq!(adjusted_roughness(&rect(Sloppiness::Cartoonist)), 2.0);
    }
}
