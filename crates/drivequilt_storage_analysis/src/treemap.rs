//! Squarified treemap layout (Bruls, Huizing, van Wijk).
//!
//! Adapted from MIT-licensed `RustyFiles` (`gelenmedya/rustyfiles` @
//! `03ba0a3b34fe286dcbbce846059f08ed0445d697`, `crates/rf-core/src/treemap.rs`).
//!
//! Copyright (c) 2026 Özer Güzel (gelenmedya) — MIT License.

/// Axis-aligned rectangle in layout coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left coordinate.
    pub x: f32,
    /// Top coordinate.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// Creates a new rectangle.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Area of the rectangle.
    #[must_use]
    pub fn area(self) -> f32 {
        self.w * self.h
    }
}

/// Worst aspect ratio in a candidate row (1.0 is a square).
fn worst(row: &[f64], sum: f64, side: f64) -> f64 {
    if sum <= 0.0 || side <= 0.0 {
        return f64::MAX;
    }
    let (mut min, mut max) = (f64::MAX, 0.0_f64);
    for &a in row {
        min = min.min(a);
        max = max.max(a);
    }
    let s2 = side * side;
    ((s2 * max) / (sum * sum)).max((sum * sum) / (s2 * min))
}

/// Lays out `weights` inside `bounds` using the squarified treemap algorithm.
///
/// Weights should be sorted descending for optimal aspect ratios; zero weights receive
/// empty rectangles. Output order matches input order and tiles `bounds` without overlap.
#[must_use]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn squarify(weights: &[u64], bounds: Rect) -> Vec<Rect> {
    let mut out = vec![Rect::new(bounds.x, bounds.y, 0.0, 0.0); weights.len()];
    let total: f64 = weights.iter().map(|&w| w as f64).sum();
    if total <= 0.0 || bounds.w <= 0.0 || bounds.h <= 0.0 {
        return out;
    }
    let scale = f64::from(bounds.area()) / total;
    let (mut left, mut top, mut width, mut height) = (
        f64::from(bounds.x),
        f64::from(bounds.y),
        f64::from(bounds.w),
        f64::from(bounds.h),
    );
    let areas: Vec<f64> = weights.iter().map(|&v| v as f64 * scale).collect();
    let count = areas.iter().position(|&a| a <= 0.0).unwrap_or(areas.len());
    let mut start = 0;
    while start < count {
        let side = width.min(height);
        let mut end = start + 1;
        let mut sum = areas[start];
        while end < count {
            let next = sum + areas[end];
            if worst(&areas[start..=end], next, side) <= worst(&areas[start..end], sum, side) {
                sum = next;
                end += 1;
            } else {
                break;
            }
        }
        let last = end == count;
        if width >= height {
            let col_w = if last {
                width
            } else {
                (sum / height).min(width)
            };
            let mut cur_y = top;
            for (k, &area) in areas.iter().enumerate().take(end).skip(start) {
                let cell_h = if k == end - 1 {
                    top + height - cur_y
                } else {
                    area / col_w
                };
                out[k] = Rect::new(left as f32, cur_y as f32, col_w as f32, cell_h as f32);
                cur_y += cell_h;
            }
            left += col_w;
            width -= col_w;
        } else {
            let row_h = if last {
                height
            } else {
                (sum / width).min(height)
            };
            let mut cur_x = left;
            for (k, &area) in areas.iter().enumerate().take(end).skip(start) {
                let cell_w = if k == end - 1 {
                    left + width - cur_x
                } else {
                    area / row_h
                };
                out[k] = Rect::new(cur_x as f32, top as f32, cell_w as f32, row_h as f32);
                cur_x += cell_w;
            }
            top += row_h;
            height -= row_h;
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlap(a: &Rect, b: &Rect) -> f32 {
        let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }

    #[test]
    fn fills_area_without_overlap() {
        let bounds = Rect::new(0.0, 0.0, 600.0, 400.0);
        let weights = [6, 6, 4, 3, 2, 2, 1];
        let rects = squarify(&weights, bounds);
        assert_eq!(rects.len(), weights.len());
        let sum: f32 = rects.iter().map(|r| r.area()).sum();
        assert!((sum - bounds.area()).abs() < bounds.area() * 0.001);
        for a in 0..rects.len() {
            let ar = (rects[a].w / rects[a].h).max(rects[a].h / rects[a].w);
            assert!(ar < 4.0, "bad aspect ratio: {:?}", rects[a]);
            for b in a + 1..rects.len() {
                assert!(overlap(&rects[a], &rects[b]) <= 0.5);
            }
        }
    }

    #[test]
    fn handles_zero_and_empty_inputs() {
        assert_eq!(squarify(&[], Rect::new(0.0, 0.0, 10.0, 10.0)), []);
        let r = squarify(&[10, 5, 0, 0], Rect::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!(r[2].area(), 0.0);
        assert_eq!(r[3].area(), 0.0);
    }
}
