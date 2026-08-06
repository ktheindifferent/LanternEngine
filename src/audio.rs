pub struct Audio {
    sample_rate: i32,
    volume: f32,
    queue: Vec<f32>,
}

impl Audio {
    pub fn new(sample_rate: i32, volume: f32) -> Self {
        Self {
            sample_rate,
            volume: volume.clamp(0.0, 1.0),
            queue: Vec::with_capacity(sample_rate as usize),
        }
    }

    pub fn sample_rate(&self) -> i32 {
        self.sample_rate
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub fn tone(&mut self, hz: f32, seconds: f32, gain: f32) {
        let samples = (self.sample_rate as f32 * seconds).max(0.0) as usize;
        for i in 0..samples {
            let t = i as f32 / self.sample_rate as f32;
            let env = 1.0 - i as f32 / samples.max(1) as f32;
            let s = (t * hz * std::f32::consts::TAU).sin() * gain * env * self.volume;
            self.queue.push(s);
            self.queue.push(s);
        }
    }

    pub fn noise_burst(&mut self, seconds: f32, gain: f32, mut seed: u32) {
        let samples = (self.sample_rate as f32 * seconds).max(0.0) as usize;
        for i in 0..samples {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = ((seed & 0xffff) as f32 / 32768.0 - 1.0) * gain;
            let env = 1.0 - i as f32 / samples.max(1) as f32;
            let s = n * env * self.volume;
            self.queue.push(s);
            self.queue.push(s);
        }
    }

    pub(crate) fn drain(&mut self) -> &[f32] {
        &self.queue
    }

    pub(crate) fn clear_queue(&mut self) {
        self.queue.clear();
    }
}
