//! How a browser moves the content after a key or a click on the bar.

use std::time::{Duration, Instant};

/// Every motion takes as long, however far it goes.
const DURATION: Duration = Duration::from_millis(150);

/// A way that starts and ends slowly.
#[derive(Clone, Copy, Debug)]
pub(super) struct Motion {
    from: f32,
    to: f32,
    start: Instant,
    /// How steep the curve starts, as a part of its even speed.
    slope: f32,
}

impl Motion {
    pub fn new(from: f32, to: f32, start: Instant) -> Self {
        Self {
            from,
            to,
            start,
            slope: 0.,
        }
    }

    pub fn to(&self) -> f32 {
        self.to
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.part(now) >= 1.
    }

    pub fn at(&self, now: Instant) -> f32 {
        if self.is_over(now) {
            return self.to;
        }
        let (_, y) = self.point(self.solve(self.part(now)));
        self.from + (self.to - self.from) * y
    }

    /// Goes on to `to` from where it is, without a jump in its speed.
    pub fn redirect(&self, to: f32, now: Instant) -> Self {
        let mut next = Self::new(self.at(now), to, now);
        let way = next.to - next.from;
        if way != 0. {
            next.slope = self.speed(now) * DURATION.as_secs_f32() / way;
        }
        next
    }

    fn part(&self, now: Instant) -> f32 {
        let gone = now.saturating_duration_since(self.start);
        gone.as_secs_f32() / DURATION.as_secs_f32()
    }

    /// In pixels a second.
    fn speed(&self, now: Instant) -> f32 {
        if self.is_over(now) {
            return 0.;
        }
        let t = self.solve(self.part(now)).clamp(0.001, 0.999);
        let ((x0, y0), (x1, y1)) = (self.point(t - 0.001), self.point(t + 0.001));
        let even = (self.to - self.from) / DURATION.as_secs_f32();
        even * (y1 - y0) / (x1 - x0)
    }

    /// On the curve `cubic-bezier(0.42, 0.42 * slope, 0.58, 1)`.
    fn point(&self, t: f32) -> (f32, f32) {
        let u = 1. - t;
        let (first, second, third) = (3. * u * u * t, 3. * u * t * t, t * t * t);
        let x = 0.42 * first + 0.58 * second + third;
        let y = 0.42 * self.slope * first + second + third;
        (x, y)
    }

    /// Where on the curve `x` is.
    fn solve(&self, x: f32) -> f32 {
        let (mut low, mut high) = (0., 1.);
        for _ in 0..20 {
            let middle = (low + high) / 2.;
            if self.point(middle).0 < x {
                low = middle;
            } else {
                high = middle;
            }
        }
        (low + high) / 2.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn a_page_moves_as_measured() {
        let start = Instant::now();
        let motion = Motion::new(0., 256., start);
        // The browser showed its first frame 6 ms after it had started the motion.
        for (millis, measured) in [
            (0, 0.),
            (29, 19.),
            (50, 59.),
            (78, 136.),
            (106, 209.),
            (134, 250.),
        ] {
            let seen = motion.at(after(start, millis));
            assert!((seen - measured).abs() < 14., "{millis}: {seen}");
        }
        assert!(!motion.is_over(after(start, 149)));
        assert_eq!(motion.at(after(start, 150)), 256.);
    }

    /// Three arrow keys 50 ms apart ran at an even speed in the browser.
    #[test]
    fn a_new_goal_keeps_the_speed() {
        let start = Instant::now();
        let one = Motion::new(0., 40., start);
        let two = one.redirect(80., after(start, 50));
        let three = two.redirect(120., after(start, 100));
        for (motion, millis) in [(one, 50), (two, 100)] {
            let next = if millis == 50 { two } else { three };
            let (before, after) = (
                motion.speed(after(start, millis)),
                next.speed(after(start, millis + 1)),
            );
            assert!((before - after).abs() < before * 0.1, "{before} {after}");
        }
        assert_eq!(three.at(after(start, 250)), 120.);
        assert!(three.at(after(start, 200)) < 120.);
    }
}
