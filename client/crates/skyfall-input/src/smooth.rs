//! Humanised cursor movement.
//!
//! The model tells us a target pixel; we glide there with an ease-in-out
//! curve instead of teleporting. Pure math -- tested on every platform;
//! the Win32 implementation just feeds the produced points to SendInput
//! with a small delay between them.

use skyfall_protocol::VirtualPoint;

/// A precomputed glide from `from` to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmoothPath {
    from: VirtualPoint,
    to: VirtualPoint,
    steps: u32,
}

/// Below this distance, don't bother animating.
pub const MIN_ANIMATE_DISTANCE: i64 = 8;
/// Default number of interpolation steps.
pub const DEFAULT_STEPS: u32 = 24;

impl SmoothPath {
    pub fn new(from: VirtualPoint, to: VirtualPoint) -> Self {
        let dist = Self::distance(from, to);
        let steps = if dist < MIN_ANIMATE_DISTANCE {
            1
        } else {
            // Longer moves get a few more steps, capped.
            (DEFAULT_STEPS.min(8 + (dist / 40) as u32)).max(4)
        };
        Self { from, to, steps }
    }

    pub fn distance(a: VirtualPoint, b: VirtualPoint) -> i64 {
        let dx = (a.x as i64 - b.x as i64) as f64;
        let dy = (a.y as i64 - b.y as i64) as f64;
        (dx * dx + dy * dy).sqrt() as i64
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// The i-th point of the glide, `i` in `1..=steps`. The last point is
    /// exactly `to`.
    pub fn point(&self, i: u32) -> VirtualPoint {
        let i = i.clamp(1, self.steps);
        if i == self.steps {
            return self.to;
        }
        let t = i as f64 / self.steps as f64;
        // Ease-in-out (smoothstep): slow start, fast middle, slow landing.
        let e = t * t * (3.0 - 2.0 * t);
        let x = self.from.x as f64 + (self.to.x as f64 - self.from.x as f64) * e;
        let y = self.from.y as f64 + (self.to.y as f64 - self.from.y as f64) * e;
        VirtualPoint { x: x.round() as i32, y: y.round() as i32 }
    }

    /// All points in order, ending exactly at `to`.
    pub fn points(&self) -> Vec<VirtualPoint> {
        (1..=self.steps).map(|i| self.point(i)).collect()
    }

    /// Delay between steps: a bit slower for long jumps, ~4-10 ms.
    pub fn step_delay_ms(&self) -> u64 {
        let dist = Self::distance(self.from, self.to);
        if self.steps <= 1 {
            0
        } else {
            (4 + dist as u64 / 300).clamp(4, 10)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> VirtualPoint {
        VirtualPoint { x, y }
    }

    #[test]
    fn ends_exactly_at_target() {
        let path = SmoothPath::new(p(0, 0), p(1000, 700));
        let pts = path.points();
        assert_eq!(pts.last(), Some(&p(1000, 700)));
    }

    #[test]
    fn monotonic_towards_target() {
        let path = SmoothPath::new(p(10, 10), p(500, 300));
        let mut last = p(10, 10);
        for pt in path.points() {
            assert!(pt.x >= last.x && pt.y >= last.y, "{pt:?} went backwards from {last:?}");
            last = pt;
        }
    }

    #[test]
    fn no_overshoot() {
        let path = SmoothPath::new(p(0, 0), p(100, 50));
        for pt in path.points() {
            assert!((0..=100).contains(&pt.x));
            assert!((0..=50).contains(&pt.y));
        }
    }

    #[test]
    fn short_move_is_single_step() {
        let path = SmoothPath::new(p(5, 5), p(7, 6));
        assert_eq!(path.steps(), 1);
        assert_eq!(path.points(), vec![p(7, 6)]);
    }

    #[test]
    fn easing_is_slower_at_the_start() {
        // With smoothstep the first step moves less than the middle step.
        let path = SmoothPath::new(p(0, 0), p(1000, 0));
        let pts = path.points();
        let first = pts[0].x - 0;
        let mid = pts[pts.len() / 2].x - pts[pts.len() / 2 - 1].x;
        assert!(first < mid, "first step {first} should be smaller than mid step {mid}");
    }

    #[test]
    fn negative_coords_work() {
        let path = SmoothPath::new(p(-500, 300), p(200, -100));
        assert_eq!(path.points().last(), Some(&p(200, -100)));
    }

    #[test]
    fn delay_is_sane() {
        assert!((4..=10).contains(&SmoothPath::new(p(0, 0), p(900, 900)).step_delay_ms()));
        assert_eq!(SmoothPath::new(p(0, 0), p(1, 1)).step_delay_ms(), 0);
    }
}
