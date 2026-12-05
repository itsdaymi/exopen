//! CPU rasterisation of objects into premultiplied RGBA layers (tiny-skia).
//!
//! Layers track a dirty rectangle so the UI only uploads the pixels that changed.

use crate::freehand::{self, Piece, Pressure};
use crate::model::{Bounds, Color, HIGHLIGHTER_ALPHA, Object, PEN_SIZE_FACTOR, Pt, Shape, StrokeStyle};
use crate::rough::{self, Op};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Stroke, StrokeDash,
    Transform,
};

/// A rectangle in device pixels. `x1`/`y1` are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PxRect {
    pub fn width(&self) -> u32 {
        (self.x1 - self.x0).max(0) as u32
    }

    pub fn height(&self) -> u32 {
        (self.y1 - self.y0).max(0) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub fn union(&self, o: &PxRect) -> PxRect {
        PxRect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
}

fn paint_for(color: Color, alpha: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    let c = color.with_alpha(alpha);
    paint.set_color_rgba8(c.0, c.1, c.2, c.3);
    paint.anti_alias = true;
    paint
}

fn path_from_ops(ops: &[Op]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for op in ops {
        match *op {
            Op::Move(p) => pb.move_to(p.x, p.y),
            Op::Line(p) => pb.line_to(p.x, p.y),
            Op::Cubic(a, b, c) => pb.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y),
            Op::Close => pb.close(),
        }
    }
    pb.finish()
}

/// Append a circle wound in the same direction as [`freehand::Piece::Quad`].
fn push_circle(pb: &mut PathBuilder, c: Pt, r: f32) {
    // Four cubic arcs; KAPPA is the usual circle approximation constant.
    const KAPPA: f32 = 0.552_284_8;
    let k = r * KAPPA;
    pb.move_to(c.x + r, c.y);
    pb.cubic_to(c.x + r, c.y + k, c.x + k, c.y + r, c.x, c.y + r);
    pb.cubic_to(c.x - k, c.y + r, c.x - r, c.y + k, c.x - r, c.y);
    pb.cubic_to(c.x - r, c.y - k, c.x - k, c.y - r, c.x, c.y - r);
    pb.cubic_to(c.x + k, c.y - r, c.x + r, c.y - k, c.x + r, c.y);
    pb.close();
}

/// Build the fill path for freehand ink, limited to pieces touching `clip`.
pub fn ink_path(spine: &freehand::Spine, clip: Option<&Bounds>) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for piece in freehand::pieces(spine, clip) {
        match piece {
            Piece::Circle { c, r } => push_circle(&mut pb, c, r.max(0.25)),
            Piece::Quad(q) => {
                pb.move_to(q[0].x, q[0].y);
                for p in &q[1..] {
                    pb.line_to(p.x, p.y);
                }
                pb.close();
            }
        }
    }
    pb.finish()
}

/// The centre line and radii for a freehand stroke object.
pub fn ink_spine(obj: &Object) -> freehand::Spine {
    match &obj.shape {
        Shape::Stroke { points, highlighter, real_pressure } => {
            if *highlighter {
                freehand::spine(points, obj.style.width, Pressure::Constant)
            } else if *real_pressure {
                freehand::spine(points, obj.style.width * PEN_SIZE_FACTOR, Pressure::Real)
            } else {
                freehand::spine(points, obj.style.width * PEN_SIZE_FACTOR, Pressure::Simulated)
            }
        }
        _ => Vec::new(),
    }
}

fn dash_for(style: StrokeStyle, width: f32) -> Option<StrokeDash> {
    match style {
        StrokeStyle::Solid => None,
        StrokeStyle::Dashed => StrokeDash::new(vec![8.0 + width, 8.0 + width * 1.5], 0.0),
        StrokeStyle::Dotted => StrokeDash::new(vec![0.1, 4.0 + width * 1.6], 0.0),
    }
}

/// Paint an object at full strength; callers handle element opacity.
fn draw_opaque(target: &mut PixmapMut, obj: &Object, ts: Transform, clip: Option<&Bounds>) {
    let style = &obj.style;
    match &obj.shape {
        Shape::Stroke { highlighter, .. } => {
            let alpha = if *highlighter { HIGHLIGHTER_ALPHA } else { 1.0 };
            if let Some(path) = ink_path(&ink_spine(obj), clip) {
                target.fill_path(&path, &paint_for(style.stroke, alpha), FillRule::Winding, ts, None);
            }
        }
        Shape::Text { .. } => {}
        _ => {
            let sketch = rough::sketch(obj);
            if let (Some(fill), Some(path)) = (style.fill, path_from_ops(&sketch.fill)) {
                target.fill_path(&path, &paint_for(fill, 1.0), FillRule::Winding, ts, None);
            }
            if let (Some(fill), Some(path)) = (style.fill, path_from_ops(&sketch.hatch)) {
                let stroke = Stroke {
                    width: sketch.hatch_width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                target.stroke_path(&path, &paint_for(fill, 1.0), &stroke, ts, None);
            }
            if let Some(path) = path_from_ops(&sketch.outline) {
                let stroke = Stroke {
                    width: style.width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    dash: dash_for(style.stroke_style, style.width),
                    ..Stroke::default()
                };
                target.stroke_path(&path, &paint_for(style.stroke, 1.0), &stroke, ts, None);
            }
            if let Some(path) = path_from_ops(&sketch.head) {
                let stroke = Stroke {
                    width: style.width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                target.stroke_path(&path, &paint_for(style.stroke, 1.0), &stroke, ts, None);
            }
        }
    }
}

/// Paint `obj` into `target`. `ts` maps logical coordinates to target pixels,
/// `alpha` is an extra multiplier (used for fading ink) and `clip` optionally
/// limits freehand ink to the pieces that touch it.
pub fn draw_object(target: &mut PixmapMut, obj: &Object, ts: Transform, alpha: f32, clip: Option<&Bounds>) {
    let opacity = (obj.style.opacity * alpha).clamp(0.0, 1.0);
    if opacity <= 0.003 || obj.is_text() {
        return;
    }
    if opacity >= 0.997 {
        draw_opaque(target, obj, ts, clip);
        return;
    }
    // Translucent elements are drawn opaquely off-screen and then blended as a
    // whole, so overlapping strokes inside one element do not darken each other.
    let b = obj.paint_bounds();
    let b = clip.map_or(b, |c| intersect(&b, c));
    let Some(dev) = device_rect(&b, ts, target.width(), target.height()) else { return };
    let Some(mut tmp) = Pixmap::new(dev.width(), dev.height()) else { return };
    let local = ts.post_translate(-(dev.x0 as f32), -(dev.y0 as f32));
    draw_opaque(&mut tmp.as_mut(), obj, local, clip);
    let paint = PixmapPaint { opacity, ..PixmapPaint::default() };
    target.draw_pixmap(dev.x0, dev.y0, tmp.as_ref(), &paint, Transform::identity(), None);
}

fn intersect(a: &Bounds, b: &Bounds) -> Bounds {
    let min = Pt::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Pt::new(a.max.x.min(b.max.x).max(min.x), a.max.y.min(b.max.y).max(min.y));
    Bounds { min, max }
}

/// Map logical bounds through `ts` (scale + translate only) to a pixel
/// rectangle clamped to a `w` x `h` target. `None` if nothing is visible.
fn device_rect(b: &Bounds, ts: Transform, w: u32, h: u32) -> Option<PxRect> {
    let r = PxRect {
        x0: ((b.min.x * ts.sx + ts.tx).floor() as i32 - 1).max(0),
        y0: ((b.min.y * ts.sy + ts.ty).floor() as i32 - 1).max(0),
        x1: ((b.max.x * ts.sx + ts.tx).ceil() as i32 + 1).min(w as i32),
        y1: ((b.max.y * ts.sy + ts.ty).ceil() as i32 + 1).min(h as i32),
    };
    (!r.is_empty()).then_some(r)
}

/// A full-display raster with dirty tracking.
pub struct Layer {
    pixmap: Pixmap,
    /// Device pixels per logical point.
    scale: f32,
    dirty: Option<PxRect>,
}

impl Layer {
    pub fn new(width: u32, height: u32, scale: f32) -> Option<Self> {
        Some(Self { pixmap: Pixmap::new(width.max(1), height.max(1))?, scale, dirty: None })
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    pub fn pixels(&self) -> &[u8] {
        self.pixmap.data()
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    fn mark(&mut self, r: PxRect) {
        self.dirty = Some(self.dirty.map_or(r, |d| d.union(&r)));
    }

    /// Pixel rectangle covered by logical `bounds`, clamped to the layer.
    pub fn px_rect(&self, bounds: &Bounds) -> Option<PxRect> {
        device_rect(bounds, self.transform(), self.width(), self.height())
    }

    /// Paint one object on top of what is already there.
    pub fn draw(&mut self, obj: &Object, alpha: f32) {
        let Some(r) = self.px_rect(&obj.paint_bounds()) else { return };
        let ts = self.transform();
        draw_object(&mut self.pixmap.as_mut(), obj, ts, alpha, None);
        self.mark(r);
    }

    /// Erase `region` and repaint it from `objects` (in paint order).
    /// Each item carries its alpha multiplier.
    pub fn redraw<'a>(&mut self, region: &Bounds, objects: impl IntoIterator<Item = (&'a Object, f32)>) {
        let Some(r) = self.px_rect(region) else { return };
        let Some(mut tmp) = Pixmap::new(r.width(), r.height()) else { return };
        let ts = self.transform().post_translate(-(r.x0 as f32), -(r.y0 as f32));
        // Logical area actually covered by the pixel rectangle, used to cull ink pieces.
        let clip = Bounds {
            min: Pt::new(r.x0 as f32 / self.scale, r.y0 as f32 / self.scale),
            max: Pt::new(r.x1 as f32 / self.scale, r.y1 as f32 / self.scale),
        };
        for (obj, alpha) in objects {
            if obj.paint_bounds().intersects(&clip) {
                draw_object(&mut tmp.as_mut(), obj, ts, alpha, Some(&clip));
            }
        }
        self.blit(&tmp, r);
    }

    /// Erase `region` and repaint it with a custom painter. The painter gets a
    /// pixmap for the region and the transform from logical to its pixels.
    pub fn redraw_with(&mut self, region: &Bounds, paint: impl FnOnce(&mut PixmapMut, Transform, &Bounds)) {
        let Some(r) = self.px_rect(region) else { return };
        let Some(mut tmp) = Pixmap::new(r.width(), r.height()) else { return };
        let ts = self.transform().post_translate(-(r.x0 as f32), -(r.y0 as f32));
        let clip = Bounds {
            min: Pt::new(r.x0 as f32 / self.scale, r.y0 as f32 / self.scale),
            max: Pt::new(r.x1 as f32 / self.scale, r.y1 as f32 / self.scale),
        };
        paint(&mut tmp.as_mut(), ts, &clip);
        self.blit(&tmp, r);
    }

    /// Replace the pixels of `r` with `src` (which must be exactly `r`-sized).
    fn blit(&mut self, src: &Pixmap, r: PxRect) {
        let stride = self.width() as usize * 4;
        let row = r.width() as usize * 4;
        let dst = self.pixmap.data_mut();
        for (i, line) in src.data().chunks_exact(row).enumerate() {
            let at = (r.y0 as usize + i) * stride + r.x0 as usize * 4;
            dst[at..at + row].copy_from_slice(line);
        }
        self.mark(r);
    }

    /// Erase the whole layer.
    pub fn clear(&mut self) {
        self.pixmap.data_mut().fill(0);
        self.dirty = Some(PxRect { x0: 0, y0: 0, x1: self.width() as i32, y1: self.height() as i32 });
    }

    /// Take the pixels that changed since the last call, as tightly packed RGBA rows.
    pub fn take_dirty(&mut self) -> Option<(PxRect, Vec<u8>)> {
        let r = self.dirty.take()?;
        if r.is_empty() {
            return None;
        }
        let stride = self.width() as usize * 4;
        let row = r.width() as usize * 4;
        let mut out = Vec::with_capacity(row * r.height() as usize);
        let src = self.pixmap.data();
        for y in r.y0..r.y1 {
            let at = y as usize * stride + r.x0 as usize * 4;
            out.extend_from_slice(&src[at..at + row]);
        }
        Some((r, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edges, Sloppiness, StrokePoint, Style};

    fn alpha_at(layer: &Layer, x: u32, y: u32) -> u8 {
        layer.pixels()[(y * layer.width() + x) as usize * 4 + 3]
    }

    fn stroke(points: &[(f32, f32)], highlighter: bool, width: f32) -> Object {
        Object {
            id: 1,
            seed: 7,
            style: Style { width, ..Style::default() },
            shape: Shape::Stroke {
                points: points.iter().map(|&(x, y)| StrokePoint { pos: Pt::new(x, y), pressure: 0.5 }).collect(),
                highlighter,
                real_pressure: false,
            },
        }
    }

    fn rect(a: (f32, f32), b: (f32, f32)) -> Object {
        Object {
            id: 2,
            seed: 7,
            style: Style { sloppiness: Sloppiness::Architect, edges: Edges::Sharp, ..Style::default() },
            shape: Shape::Rect { a: Pt::new(a.0, a.1), b: Pt::new(b.0, b.1) },
        }
    }

    #[test]
    fn stroke_paints_along_its_path_only() {
        let mut layer = Layer::new(200, 100, 1.0).unwrap();
        layer.draw(&stroke(&[(20.0, 50.0), (180.0, 50.0)], true, 10.0), 1.0);
        assert!(alpha_at(&layer, 100, 50) > 0);
        assert_eq!(alpha_at(&layer, 100, 10), 0);
        assert_eq!(alpha_at(&layer, 100, 90), 0);
    }

    #[test]
    fn highlighter_does_not_darken_where_it_crosses_itself() {
        let mut layer = Layer::new(200, 200, 1.0).unwrap();
        // A plus sign drawn in one stroke: the centre is covered twice.
        let dense = |from: (f32, f32), to: (f32, f32)| -> Vec<(f32, f32)> {
            (0..=40)
                .map(|i| {
                    let t = i as f32 / 40.0;
                    (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
                })
                .collect()
        };
        let mut pts = dense((20.0, 100.0), (180.0, 100.0));
        pts.extend(dense((180.0, 100.0), (100.0, 100.0)));
        pts.extend(dense((100.0, 100.0), (100.0, 20.0)));
        pts.extend(dense((100.0, 20.0), (100.0, 180.0)));
        layer.draw(&stroke(&pts, true, 16.0), 1.0);
        let arm = alpha_at(&layer, 40, 100);
        let centre = alpha_at(&layer, 100, 100);
        assert!(arm > 0);
        assert_eq!(arm, centre, "overlap inside one stroke must not accumulate");
    }

    #[test]
    fn dirty_rect_tracks_what_was_drawn() {
        let mut layer = Layer::new(400, 300, 1.0).unwrap();
        assert!(layer.take_dirty().is_none());
        layer.draw(&rect((100.0, 100.0), (200.0, 150.0)), 1.0);
        let (r, bytes) = layer.take_dirty().unwrap();
        assert!(r.x0 <= 98 && r.y0 <= 98 && r.x1 >= 202 && r.y1 >= 152);
        assert!(r.x1 < 400 && r.y1 < 300, "dirty region should be local, got {r:?}");
        assert_eq!(bytes.len(), (r.width() * r.height() * 4) as usize);
        assert!(layer.take_dirty().is_none());
    }

    #[test]
    fn redraw_region_erases_removed_objects_and_keeps_neighbours() {
        let mut layer = Layer::new(400, 200, 1.0).unwrap();
        let a = rect((20.0, 20.0), (120.0, 120.0));
        let b = rect((220.0, 20.0), (320.0, 120.0));
        layer.draw(&a, 1.0);
        layer.draw(&b, 1.0);
        assert!(alpha_at(&layer, 20, 70) > 0 && alpha_at(&layer, 220, 70) > 0);
        // Remove `a`: repaint its area from what is left.
        layer.redraw(&a.paint_bounds(), [(&b, 1.0)]);
        assert_eq!(alpha_at(&layer, 20, 70), 0);
        assert!(alpha_at(&layer, 220, 70) > 0);
    }

    #[test]
    fn redraw_matches_a_fresh_draw() {
        // Repainting part of a stroke through a clipped region must give the same
        // pixels as drawing it whole.
        let pts: Vec<(f32, f32)> =
            (0..80).map(|i| (10.0 + i as f32 * 3.0, 60.0 + (i as f32 * 0.3).sin() * 30.0)).collect();
        let s = stroke(&pts, false, 6.0);
        let mut whole = Layer::new(300, 120, 1.0).unwrap();
        whole.draw(&s, 1.0);
        let mut patched = Layer::new(300, 120, 1.0).unwrap();
        patched.draw(&s, 1.0);
        let region = Bounds::from_points(Pt::new(90.0, 20.0), Pt::new(170.0, 110.0));
        patched.redraw(&region, [(&s, 1.0)]);
        // Clipping at the region boundary can shift an anti-aliased edge pixel by a
        // few levels; anything larger, or more widespread, would be a visible seam.
        let diffs: Vec<u8> =
            whole.pixels().iter().zip(patched.pixels()).map(|(a, b)| a.abs_diff(*b)).filter(|&d| d > 2).collect();
        let worst = diffs.iter().copied().max().unwrap_or(0);
        assert!(worst <= 24 && diffs.len() <= 16, "{} channel values differ, worst by {worst}", diffs.len());
    }

    #[test]
    fn opacity_scales_coverage() {
        let mut full = Layer::new(100, 100, 1.0).unwrap();
        let mut half = Layer::new(100, 100, 1.0).unwrap();
        let mut r = rect((20.0, 20.0), (80.0, 80.0));
        r.style.fill = Some(Color::rgb(0, 0, 0));
        r.style.fill_style = crate::model::FillStyle::Solid;
        full.draw(&r, 1.0);
        half.draw(&r, 0.5);
        assert_eq!(alpha_at(&full, 50, 50), 255);
        let a = alpha_at(&half, 50, 50);
        assert!((120..=135).contains(&a), "half alpha was {a}");
    }

    #[test]
    fn scale_maps_logical_to_device_pixels() {
        let mut layer = Layer::new(400, 400, 2.0).unwrap();
        layer.draw(&stroke(&[(50.0, 50.0), (150.0, 50.0)], true, 10.0), 1.0);
        assert!(alpha_at(&layer, 200, 100) > 0);
        assert_eq!(alpha_at(&layer, 100, 50), 0);
    }

    #[test]
    fn clear_wipes_everything() {
        let mut layer = Layer::new(100, 100, 1.0).unwrap();
        layer.draw(&rect((10.0, 10.0), (90.0, 90.0)), 1.0);
        layer.clear();
        assert!(layer.pixels().iter().all(|&b| b == 0));
        let (r, _) = layer.take_dirty().unwrap();
        assert_eq!(r, PxRect { x0: 0, y0: 0, x1: 100, y1: 100 });
    }
}
