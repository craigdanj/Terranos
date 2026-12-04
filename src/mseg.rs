//! MSEG: a multi-segment curve drawn by the user, used as an envelope (one
//! pass, then hold the last point) or an LFO (loop).
//!
//! A shape is up to [`MSEG_POINTS`] points with x (time, 0..1) and y (level,
//! 0..1). Each segment bends by its curve amount: 0 is a straight line,
//! positive values rise late (exponential-looking), negative values rise early.

use crate::params::{MsegParams, MSEG_POINTS};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub n: usize,
    pub x: [f32; MSEG_POINTS],
    pub y: [f32; MSEG_POINTS],
    pub c: [f32; MSEG_POINTS],
}

impl Default for Shape {
    fn default() -> Self {
        let mut s = Shape { n: 2, x: [1.0; MSEG_POINTS], y: [0.0; MSEG_POINTS], c: [0.0; MSEG_POINTS] };
        s.x[0] = 0.0;
        s
    }
}

/// Bend a 0..1 fraction by a curve amount (−1..1).
#[inline]
pub fn bend(t: f32, c: f32) -> f32 {
    if c.abs() < 1e-4 {
        t
    } else {
        t.powf((c * 2.0).exp2())
    }
}

impl Shape {
    /// Read a shape out of its parameters. Points are kept in time order and
    /// the first and last are pinned to x = 0 and x = 1.
    pub fn from_params(m: &MsegParams) -> Self {
        let n = (m.points.get().round() as usize).clamp(2, MSEG_POINTS);
        let mut s = Shape { n, ..Default::default() };
        let mut last = 0.0f32;
        for i in 0..n {
            let x = if i == 0 {
                0.0
            } else if i == n - 1 {
                1.0
            } else {
                m.x[i].get().clamp(last, 1.0)
            };
            last = x;
            s.x[i] = x;
            s.y[i] = m.y[i].get().clamp(0.0, 1.0);
            s.c[i] = m.curve[i].get().clamp(-1.0, 1.0);
        }
        s
    }

    /// Write this shape into its parameters (for the editor and presets).
    pub fn store(&self, m: &MsegParams) {
        let _ = m.points.set(self.n as f32);
        for i in 0..MSEG_POINTS {
            let _ = m.x[i].set(self.x[i]);
            let _ = m.y[i].set(self.y[i]);
            let _ = m.curve[i].set(self.c[i]);
        }
    }

    /// Level at time `t` (0..1).
    #[inline]
    pub fn eval(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        for i in 0..self.n - 1 {
            let (x0, x1) = (self.x[i], self.x[i + 1]);
            if t <= x1 || i == self.n - 2 {
                let w = x1 - x0;
                let f = if w <= 1e-6 { 1.0 } else { ((t - x0) / w).clamp(0.0, 1.0) };
                return self.y[i] + (self.y[i + 1] - self.y[i]) * bend(f, self.c[i]);
            }
        }
        self.y[self.n - 1]
    }

    /// Insert a point at (x, y); returns its index. Fails when full.
    pub fn insert(&mut self, x: f32, y: f32) -> Option<usize> {
        if self.n >= MSEG_POINTS {
            return None;
        }
        let x = x.clamp(0.0, 1.0);
        let at = (1..self.n).find(|&i| self.x[i] >= x).unwrap_or(self.n - 1).max(1);
        for i in (at..self.n).rev() {
            self.x[i + 1] = self.x[i];
            self.y[i + 1] = self.y[i];
            self.c[i + 1] = self.c[i];
        }
        self.x[at] = x;
        self.y[at] = y.clamp(0.0, 1.0);
        // the new point splits a segment: both halves keep its curve
        self.c[at] = self.c[at - 1];
        self.n += 1;
        Some(at)
    }

    /// Remove an inner point (the end points stay).
    pub fn remove(&mut self, i: usize) {
        if i == 0 || i + 1 >= self.n || self.n <= 2 {
            return;
        }
        for j in i..self.n - 1 {
            self.x[j] = self.x[j + 1];
            self.y[j] = self.y[j + 1];
            self.c[j] = self.c[j + 1];
        }
        self.n -= 1;
        self.x[self.n..].fill(1.0);
        self.y[self.n..].fill(0.0);
        self.c[self.n..].fill(0.0);
    }

    /// Move point i, keeping time order and pinned ends.
    pub fn move_point(&mut self, i: usize, x: f32, y: f32) {
        if i >= self.n {
            return;
        }
        self.y[i] = y.clamp(0.0, 1.0);
        if i > 0 && i + 1 < self.n {
            self.x[i] = x.clamp(self.x[i - 1], self.x[i + 1]);
        }
    }

    pub fn from_points(pts: &[(f32, f32, f32)]) -> Self {
        let mut s = Shape { n: pts.len().clamp(2, MSEG_POINTS), ..Default::default() };
        for (i, &(x, y, c)) in pts.iter().take(s.n).enumerate() {
            s.x[i] = x;
            s.y[i] = y;
            s.c[i] = c;
        }
        s.x[0] = 0.0;
        s.x[s.n - 1] = 1.0;
        s
    }
}

/// Ready-made shapes for the editor's preset menu.
pub fn presets() -> Vec<(&'static str, Shape)> {
    let p = Shape::from_points;
    vec![
        ("Envelope", p(&[(0.0, 0.0, -0.3), (0.06, 1.0, -0.5), (0.4, 0.45, -0.4), (1.0, 0.0, 0.0)])),
        ("Triangle", p(&[(0.0, 0.0, 0.0), (0.5, 1.0, 0.0), (1.0, 0.0, 0.0)])),
        ("Ramp up", p(&[(0.0, 0.0, 0.0), (1.0, 1.0, 0.0)])),
        ("Ramp down", p(&[(0.0, 1.0, 0.0), (1.0, 0.0, 0.0)])),
        ("Pluck", p(&[(0.0, 1.0, -0.8), (1.0, 0.0, 0.0)])),
        ("Swell", p(&[(0.0, 0.0, 0.7), (1.0, 1.0, 0.0)])),
        ("Square", p(&[(0.0, 1.0, 0.0), (0.5, 1.0, 0.0), (0.5, 0.0, 0.0), (1.0, 0.0, 0.0)])),
        (
            "Steps",
            p(&[
                (0.0, 0.0, 0.0),
                (0.25, 0.0, 0.0),
                (0.25, 0.33, 0.0),
                (0.5, 0.33, 0.0),
                (0.5, 0.66, 0.0),
                (0.75, 0.66, 0.0),
                (0.75, 1.0, 0.0),
                (1.0, 1.0, 0.0),
            ]),
        ),
        ("Bounce", p(&[(0.0, 1.0, 0.6), (0.4, 0.0, -0.6), (0.6, 0.5, 0.6), (0.8, 0.0, -0.6), (0.9, 0.2, 0.6), (1.0, 0.0, 0.0)])),
        ("Flat", p(&[(0.0, 1.0, 0.0), (1.0, 1.0, 0.0)])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_and_bent_segments() {
        let s = Shape::from_points(&[(0.0, 0.0, 0.0), (1.0, 1.0, 0.0)]);
        assert!((s.eval(0.25) - 0.25).abs() < 1e-6);
        let late = Shape::from_points(&[(0.0, 0.0, 0.5), (1.0, 1.0, 0.0)]);
        let early = Shape::from_points(&[(0.0, 0.0, -0.5), (1.0, 1.0, 0.0)]);
        assert!(late.eval(0.5) < 0.5 && early.eval(0.5) > 0.5);
        assert!((late.eval(1.0) - 1.0).abs() < 1e-6 && late.eval(0.0).abs() < 1e-6);
    }

    #[test]
    fn multi_point_and_vertical_steps() {
        let s = presets().into_iter().find(|p| p.0 == "Square").unwrap().1;
        assert_eq!(s.eval(0.25), 1.0);
        assert_eq!(s.eval(0.75), 0.0);
        let e = presets()[0].1;
        assert!((e.eval(0.06) - 1.0).abs() < 1e-5);
        assert!((e.eval(0.4) - 0.45).abs() < 1e-5);
    }

    #[test]
    fn edit_points() {
        let mut s = Shape::from_points(&[(0.0, 0.0, 0.3), (1.0, 1.0, 0.0)]);
        let i = s.insert(0.5, 0.8).unwrap();
        assert_eq!((i, s.n), (1, 3));
        assert_eq!(s.c[1], 0.3);
        s.move_point(1, 2.0, 0.2); // can't pass the end
        assert_eq!((s.x[1], s.y[1]), (1.0, 0.2));
        s.move_point(0, 0.5, 0.5); // ends keep their time
        assert_eq!(s.x[0], 0.0);
        s.remove(1);
        assert_eq!(s.n, 2);
        s.remove(0);
        assert_eq!(s.n, 2);
        while s.insert(0.5, 0.5).is_some() {}
        assert_eq!(s.n, MSEG_POINTS);
    }
}
