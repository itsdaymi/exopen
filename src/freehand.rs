//! Freehand ink: turns pointer samples into a variable-width stroke.
//!
//! Pressure handling follows the approach of perfect-freehand (MIT, Steve Ruiz),
//! the library behind Excalidraw's pen: without a real pen, pressure is
//! simulated from drawing speed so fast strokes thin out and slow ones swell.

use crate::model::{Bounds, Pt, StrokePoint};

/// How the stroke radius is chosen at each sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressure {
    /// Uniform width (highlighter).
    Constant,
    /// Derived from drawing speed (mouse).
    Simulated,
    /// Taken from the samples (pen tablets).
    Real,
}

/// How strongly pressure changes the width.
const THINNING: f32 = 0.6;
const RATE_OF_PRESSURE_CHANGE: f32 = 0.275;
/// How much each new sample is pulled towards the previous one while drawing.
pub const STREAMLINE: f32 = 0.45;

/// A centre-line sample with the stroke radius at that point.
pub type Spine = Vec<(Pt, f32)>;

fn radius_for(size: f32, pressure: f32) -> f32 {
    let t = (0.5 - THINNING * (0.5 - pressure)).clamp(0.0, 1.0);
    size * (t * std::f32::consts::FRAC_PI_2).sin() * 0.5
}

/// Low-pass filter a raw pointer sample against the last accepted point.
pub fn streamline(prev: Pt, raw: Pt) -> Pt {
    prev.lerp(raw, 1.0 - STREAMLINE)
}

/// Compute the centre line and radius of a stroke, smoothing sparse samples.
pub fn spine(points: &[StrokePoint], size: f32, mode: Pressure) -> Spine {
    if points.is_empty() {
        return Vec::new();
    }
    let size = size.max(0.5);
    let mut raw: Spine = Vec::with_capacity(points.len());
    let mut pressure = 0.5f32;
    let mut prev = points[0].pos;
    for p in points {
        let radius = match mode {
            Pressure::Constant => size * 0.5,
            Pressure::Real => radius_for(size * 2.0, p.pressure.clamp(0.0, 1.0)),
            Pressure::Simulated => {
                let speed = (p.pos.dist(prev) / (size * 2.0)).min(1.0);
                let target = (1.0 - speed).min(1.0);
                pressure = (pressure + (target - pressure) * (speed * RATE_OF_PRESSURE_CHANGE)).min(1.0);
                radius_for(size * 2.0, pressure)
            }
        };
        raw.push((p.pos, radius));
        prev = p.pos;
    }
    smooth(&raw)
}

/// Round off the corners between samples with quadratic curves through the
/// segment midpoints, so fast, sparse strokes do not look like polylines.
fn smooth(raw: &Spine) -> Spine {
    if raw.len() < 3 {
        return raw.clone();
    }
    let mut out = Vec::with_capacity(raw.len() * 2);
    out.push(raw[0]);
    for i in 1..raw.len() - 1 {
        let (p0, r0) = raw[i - 1];
        let (p1, r1) = raw[i];
        let (p2, r2) = raw[i + 1];
        let start = p0.lerp(p1, 0.5);
        let end = p1.lerp(p2, 0.5);
        let (rs, re) = ((r0 + r1) * 0.5, (r1 + r2) * 0.5);
        let span = start.dist(p1) + p1.dist(end);
        let steps = ((span / 4.0).ceil() as usize).clamp(1, 12);
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let a = start.lerp(p1, t);
            let b = p1.lerp(end, t);
            // Radius follows the same quadratic blend as the position.
            let ra = rs + (r1 - rs) * t;
            let rb = r1 + (re - r1) * t;
            out.push((a.lerp(b, t), ra + (rb - ra) * t));
        }
    }
    out.push(raw[raw.len() - 1]);
    out
}

/// An outline polygon piece: either a round cap or the body between two samples.
/// All pieces share one winding direction so a non-zero fill unions them.
pub enum Piece {
    Circle { c: Pt, r: f32 },
    Quad([Pt; 4]),
}

/// Break a spine into fillable pieces, skipping those entirely outside `clip`.
pub fn pieces(spine: &Spine, clip: Option<&Bounds>) -> Vec<Piece> {
    let mut out = Vec::new();
    let visible = |b: Bounds| clip.is_none_or(|c| c.intersects(&b));
    if let Some(&(c, r)) = spine.first()
        && visible(Bounds::from_points(c, c).expand(r))
    {
        out.push(Piece::Circle { c, r });
    }
    for w in spine.windows(2) {
        let ((p0, r0), (p1, r1)) = (w[0], w[1]);
        if !visible(Bounds::from_points(p0, p1).expand(r0.max(r1))) {
            continue;
        }
        let d = p1 - p0;
        let len = d.x.hypot(d.y);
        if len > 1e-3 {
            let n = Pt::new(-d.y / len, d.x / len);
            // Positive shoelace area, the same direction circles are emitted in.
            out.push(Piece::Quad([p0 + n * r0, p0 - n * r0, p1 - n * r1, p1 + n * r1]));
        }
        out.push(Piece::Circle { c: p1, r: r1 });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(coords: &[(f32, f32)]) -> Vec<StrokePoint> {
        coords.iter().map(|&(x, y)| StrokePoint { pos: Pt::new(x, y), pressure: 0.5 }).collect()
    }

    #[test]
    fn constant_pressure_has_uniform_radius() {
        let s = spine(&pts(&[(0.0, 0.0), (10.0, 0.0), (20.0, 5.0), (40.0, 5.0)]), 12.0, Pressure::Constant);
        assert!(s.iter().all(|&(_, r)| (r - 6.0).abs() < 1e-4));
    }

    #[test]
    fn fast_strokes_are_thinner_than_slow_ones() {
        let slow: Vec<_> = (0..60).map(|i| (i as f32 * 0.5, 0.0)).collect();
        let fast: Vec<_> = (0..60).map(|i| (i as f32 * 30.0, 0.0)).collect();
        let avg = |s: Spine| s.iter().map(|&(_, r)| r).sum::<f32>() / s.len() as f32;
        let slow_r = avg(spine(&pts(&slow), 6.0, Pressure::Simulated));
        let fast_r = avg(spine(&pts(&fast), 6.0, Pressure::Simulated));
        assert!(fast_r < slow_r * 0.8, "fast {fast_r} slow {slow_r}");
    }

    #[test]
    fn real_pressure_drives_radius() {
        let mut p = pts(&[(0.0, 0.0), (5.0, 0.0)]);
        p[0].pressure = 0.1;
        p[1].pressure = 1.0;
        let s = spine(&p, 6.0, Pressure::Real);
        assert!(s[0].1 < s[1].1);
    }

    #[test]
    fn smoothing_keeps_end_points() {
        let p = pts(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)]);
        let s = spine(&p, 4.0, Pressure::Constant);
        assert_eq!(s.first().unwrap().0, Pt::new(0.0, 0.0));
        assert_eq!(s.last().unwrap().0, Pt::new(50.0, 50.0));
        assert!(s.len() > 3);
        // The sharp corner itself is cut by the curve.
        assert!(!s.iter().any(|&(p, _)| p == Pt::new(50.0, 0.0)));
    }

    #[test]
    fn single_point_makes_a_dot() {
        let s = spine(&pts(&[(5.0, 5.0)]), 8.0, Pressure::Constant);
        let p = pieces(&s, None);
        assert_eq!(p.len(), 1);
        assert!(matches!(p[0], Piece::Circle { r, .. } if (r - 4.0).abs() < 1e-4));
    }

    #[test]
    fn clip_skips_far_away_pieces() {
        let coords: Vec<_> = (0..100).map(|i| (i as f32 * 10.0, 0.0)).collect();
        let s = spine(&pts(&coords), 4.0, Pressure::Constant);
        let all = pieces(&s, None).len();
        let clip = Bounds::from_points(Pt::new(0.0, -10.0), Pt::new(30.0, 10.0));
        let some = pieces(&s, Some(&clip)).len();
        assert!(some > 0 && some < all / 4);
    }

    #[test]
    fn quads_share_one_winding_direction() {
        let s = spine(&pts(&[(0.0, 0.0), (30.0, 10.0), (10.0, 40.0), (-20.0, 5.0)]), 6.0, Pressure::Constant);
        for piece in pieces(&s, None) {
            if let Piece::Quad(q) = piece {
                let area: f32 = (0..4).map(|i| q[i].x * q[(i + 1) % 4].y - q[(i + 1) % 4].x * q[i].y).sum();
                assert!(area > 0.0, "quad wound the wrong way: {area}");
            }
        }
    }
}
