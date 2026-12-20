//! Damped harmonic spring physics for smooth, interruptible UI animations.
//!
//! Springs settle cleanly to their exact target once both position error and
//! velocity fall below epsilon, allowing the native message loop to stop its
//! animation timer and sleep at 0% idle CPU/GPU.

const MAX_DT_SECS: f32 = 0.05;
const MAX_SUBSTEP_SECS: f32 = 1.0 / 240.0;

#[derive(Debug, Clone)]
pub struct Spring {
    value: f32,
    target: f32,
    velocity: f32,
    stiffness: f32,
    damping: f32,
    position_eps: f32,
    velocity_eps: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
            position_eps: 0.05,
            velocity_eps: 0.05,
        }
    }

    pub fn with_epsilon(mut self, position_eps: f32, velocity_eps: f32) -> Self {
        self.position_eps = position_eps;
        self.velocity_eps = velocity_eps;
        self
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    #[allow(dead_code)]
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    #[allow(dead_code)]
    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() <= self.position_eps
            && self.velocity.abs() <= self.velocity_eps
    }

    /// Advances the spring by `dt_secs`. Returns `true` if the spring is still
    /// moving after this step, or `false` if it has settled onto `target`.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }

        let mut remaining = dt_secs.clamp(0.0, MAX_DT_SECS);
        while remaining > 0.0 {
            let dt = remaining.min(MAX_SUBSTEP_SECS);
            let displacement = self.target - self.value;
            let force = displacement * self.stiffness;
            let damper = self.velocity * self.damping;
            self.velocity += (force - damper) * dt;
            self.value += self.velocity * dt;
            remaining -= dt;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_and_settles_to_target() {
        let mut spring = Spring::new(0.0, 320.0, 28.0);
        spring.set_target(100.0);

        let mut moving = true;
        for _ in 0..240 {
            moving = spring.step(1.0 / 60.0);
            if !moving {
                break;
            }
        }

        assert!(!moving);
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 100.0);
    }

    #[test]
    fn stays_finite_and_stable_under_large_dt() {
        let mut spring = Spring::new(0.0, 420.0, 24.0);
        spring.set_target(200.0);

        for _ in 0..120 {
            spring.step(5.0);
            assert!(spring.value().is_finite());
            assert!(spring.value() >= -50.0 && spring.value() <= 350.0);
        }

        assert!(spring.is_settled());
        assert_eq!(spring.value(), 200.0);
    }

    #[test]
    fn retargets_mid_flight_smoothly() {
        let mut spring = Spring::new(0.0, 300.0, 26.0);
        spring.set_target(100.0);
        for _ in 0..6 {
            spring.step(1.0 / 60.0);
        }
        let mid_value = spring.value();
        assert!(mid_value > 0.0 && mid_value < 100.0);

        spring.set_target(20.0);
        let first_step = {
            spring.step(1.0 / 60.0);
            spring.value()
        };
        assert!((first_step - mid_value).abs() < 30.0);

        for _ in 0..240 {
            if !spring.step(1.0 / 60.0) {
                break;
            }
        }
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 20.0);
    }
}
