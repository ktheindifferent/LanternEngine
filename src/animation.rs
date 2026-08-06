#[derive(Clone, Copy, Default)]
pub struct Timer {
    remaining: f32,
}

impl Timer {
    pub fn new(seconds: f32) -> Self {
        Self {
            remaining: seconds.max(0.0),
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        self.remaining = (self.remaining - dt).max(0.0);
        self.done()
    }

    pub fn reset(&mut self, seconds: f32) {
        self.remaining = seconds.max(0.0);
    }

    pub fn done(self) -> bool {
        self.remaining <= 0.0
    }

    pub fn remaining(self) -> f32 {
        self.remaining
    }

    pub fn fraction(self, duration: f32) -> f32 {
        if duration <= 0.0 {
            0.0
        } else {
            (self.remaining / duration).clamp(0.0, 1.0)
        }
    }
}

pub fn pulse(time: f32, hz: f32, low: f32, high: f32) -> f32 {
    let t = (time * hz * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    low + (high - low) * t
}
