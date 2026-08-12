//! Deterministic, renderer-independent 3D particle simulation.
//!
//! A [`ParticleSystem3D`] owns one bounded emitter and a fixed maximum number
//! of particles. Emission consumes a small, platform-stable pseudo-random
//! sequence, so resetting a system with the same seed reproduces the same
//! particles. Rendering is deliberately left to the game or renderer.

use crate::{Aabb, Vec3};

const MIN_LIFETIME: f32 = 0.000_001;
const UNIT_SCALE: f32 = 1.0 / 16_777_216.0;

/// A deterministic world-space wind-acceleration field.
///
/// `steady` is always present. `gust` is a signed acceleration amplitude
/// modulated by a smooth deterministic wave. Frequencies are measured in
/// cycles per second and cycles per world unit respectively.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindField3D {
    pub steady: Vec3,
    pub gust: Vec3,
    pub gust_frequency: f32,
    pub spatial_frequency: f32,
    pub phase: f32,
}

impl Default for WindField3D {
    fn default() -> Self {
        Self::calm()
    }
}

impl WindField3D {
    /// A field with no wind acceleration.
    pub const fn calm() -> Self {
        Self {
            steady: Vec3::ZERO,
            gust: Vec3::ZERO,
            gust_frequency: 0.0,
            spatial_frequency: 0.0,
            phase: 0.0,
        }
    }

    /// A spatially and temporally constant wind acceleration.
    pub const fn constant(acceleration: Vec3) -> Self {
        Self {
            steady: acceleration,
            ..Self::calm()
        }
    }

    /// Adds a deterministic gust component to this field.
    pub fn with_gust(
        mut self,
        amplitude: Vec3,
        cycles_per_second: f32,
        cycles_per_unit: f32,
    ) -> Self {
        self.gust = amplitude;
        self.gust_frequency = cycles_per_second;
        self.spatial_frequency = cycles_per_unit;
        self
    }

    /// Samples world-space wind acceleration at a position and elapsed time.
    ///
    /// Non-finite inputs and fields are treated as zero component-by-component,
    /// so malformed weather data cannot introduce NaNs into the simulation.
    pub fn acceleration_at(self, position: Vec3, elapsed: f32) -> Vec3 {
        let steady = finite_vec_or_zero(self.steady);
        let gust = finite_vec_or_zero(self.gust);
        if gust == Vec3::ZERO {
            return steady;
        }

        let position = finite_vec_or_zero(position);
        let elapsed = finite_or(elapsed, 0.0) as f64;
        let temporal_frequency = finite_or(self.gust_frequency, 0.0) as f64;
        let spatial_frequency = finite_or(self.spatial_frequency, 0.0) as f64;
        let phase_offset = finite_or(self.phase, 0.0) as f64;
        let spatial_projection = position.x as f64 * 0.754_877_666
            + position.y as f64 * 0.569_840_296
            + position.z as f64 * 0.438_289_732;
        let cycles = elapsed * temporal_frequency + spatial_projection * spatial_frequency;
        let phase =
            (phase_offset + cycles * std::f64::consts::TAU).rem_euclid(std::f64::consts::TAU);
        let wave = (phase.sin() * 0.72 + (phase * 2.0 + 1.913).sin() * 0.28) as f32;

        finite_vec_or_zero(steady + gust * wave)
    }
}

/// Bounds and physical ranges used to create particles.
///
/// Reversed bounds and ranges are accepted and normalized at emission time.
/// Non-finite values fall back to safe defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleEmitter3D {
    pub bounds: Aabb,
    pub velocity_min: Vec3,
    pub velocity_max: Vec3,
    pub lifetime_min: f32,
    pub lifetime_max: f32,
    /// Exponential velocity damping in inverse seconds.
    pub drag: f32,
    pub gravity_scale: f32,
    pub wind_scale: f32,
}

impl Default for ParticleEmitter3D {
    fn default() -> Self {
        Self::point(Vec3::ZERO)
    }
}

impl ParticleEmitter3D {
    pub fn new(bounds: Aabb) -> Self {
        Self {
            bounds,
            velocity_min: Vec3::ZERO,
            velocity_max: Vec3::ZERO,
            lifetime_min: 1.0,
            lifetime_max: 1.0,
            drag: 0.0,
            gravity_scale: 1.0,
            wind_scale: 1.0,
        }
    }

    pub fn point(position: Vec3) -> Self {
        Self::new(Aabb::new(position, position))
    }

    pub fn with_velocity_range(mut self, min: Vec3, max: Vec3) -> Self {
        self.velocity_min = min;
        self.velocity_max = max;
        self
    }

    pub fn with_lifetime_range(mut self, min: f32, max: f32) -> Self {
        self.lifetime_min = min;
        self.lifetime_max = max;
        self
    }

    pub fn with_drag(mut self, drag: f32) -> Self {
        self.drag = drag;
        self
    }

    pub fn with_gravity_scale(mut self, scale: f32) -> Self {
        self.gravity_scale = scale;
        self
    }

    pub fn with_wind_scale(mut self, scale: f32) -> Self {
        self.wind_scale = scale;
        self
    }

    /// Returns the finite, ordered form used for future emissions.
    pub fn normalized(self) -> Self {
        let (min_x, max_x) = ordered_finite(self.bounds.min.x, self.bounds.max.x, 0.0);
        let (min_y, max_y) = ordered_finite(self.bounds.min.y, self.bounds.max.y, 0.0);
        let (min_z, max_z) = ordered_finite(self.bounds.min.z, self.bounds.max.z, 0.0);
        let (velocity_min_x, velocity_max_x) =
            ordered_finite(self.velocity_min.x, self.velocity_max.x, 0.0);
        let (velocity_min_y, velocity_max_y) =
            ordered_finite(self.velocity_min.y, self.velocity_max.y, 0.0);
        let (velocity_min_z, velocity_max_z) =
            ordered_finite(self.velocity_min.z, self.velocity_max.z, 0.0);
        let (lifetime_min, lifetime_max) =
            ordered_finite(self.lifetime_min, self.lifetime_max, 1.0);

        Self {
            bounds: Aabb::new(
                Vec3::new(min_x, min_y, min_z),
                Vec3::new(max_x, max_y, max_z),
            ),
            velocity_min: Vec3::new(velocity_min_x, velocity_min_y, velocity_min_z),
            velocity_max: Vec3::new(velocity_max_x, velocity_max_y, velocity_max_z),
            lifetime_min: lifetime_min.max(MIN_LIFETIME),
            lifetime_max: lifetime_max.max(MIN_LIFETIME),
            drag: finite_or(self.drag, 0.0).max(0.0),
            gravity_scale: finite_or(self.gravity_scale, 0.0),
            wind_scale: finite_or(self.wind_scale, 0.0),
        }
    }
}

/// One renderer-independent particle and its simulation state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle3D {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
    pub drag: f32,
    pub gravity_scale: f32,
    pub wind_scale: f32,
}

impl Particle3D {
    pub fn is_alive(self) -> bool {
        self.age.is_finite()
            && self.lifetime.is_finite()
            && self.age >= 0.0
            && self.lifetime > 0.0
            && self.age < self.lifetime
    }

    pub fn normalized_age(self) -> f32 {
        if !self.age.is_finite() || !self.lifetime.is_finite() || self.lifetime <= 0.0 {
            1.0
        } else {
            (self.age / self.lifetime).clamp(0.0, 1.0)
        }
    }

    pub fn remaining_lifetime(self) -> f32 {
        if !self.age.is_finite() || !self.lifetime.is_finite() {
            0.0
        } else {
            (self.lifetime - self.age).max(0.0)
        }
    }
}

/// A deterministic fixed-capacity particle simulation for one emitter.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleSystem3D {
    emitter: ParticleEmitter3D,
    particles: Vec<Particle3D>,
    capacity: usize,
    respawn: bool,
    rng: DeterministicRng,
    elapsed: f32,
}

impl ParticleSystem3D {
    /// Creates an empty system. Call [`Self::emit`] or
    /// [`Self::emit_to_capacity`] to populate it.
    pub fn new(emitter: ParticleEmitter3D, capacity: usize, seed: u64) -> Self {
        Self {
            emitter,
            particles: Vec::with_capacity(capacity),
            capacity,
            respawn: false,
            rng: DeterministicRng::new(seed),
            elapsed: 0.0,
        }
    }

    pub fn emitter(&self) -> &ParticleEmitter3D {
        &self.emitter
    }

    /// Future emissions use edits made through this reference. Existing
    /// particles retain the physical values copied when they were emitted.
    pub fn emitter_mut(&mut self) -> &mut ParticleEmitter3D {
        &mut self.emitter
    }

    pub fn particles(&self) -> &[Particle3D] {
        &self.particles
    }

    /// Allows game-side collision, sorting, or custom forces. Invalid
    /// particles are safely removed or respawned during the next update.
    pub fn particles_mut(&mut self) -> &mut [Particle3D] {
        &mut self.particles
    }

    pub fn len(&self) -> usize {
        self.particles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Changes the hard particle limit. Shrinking deterministically keeps the
    /// earliest particles and drops particles from the end.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
        self.particles.truncate(capacity);
        if capacity > self.particles.capacity() {
            self.particles
                .reserve(capacity.saturating_sub(self.particles.len()));
        }
    }

    pub fn respawn_enabled(&self) -> bool {
        self.respawn
    }

    /// When enabled, expired or invalid particles are immediately replaced
    /// from the emitter, preserving the current live count and hard capacity.
    pub fn set_respawn_enabled(&mut self, enabled: bool) {
        self.respawn = enabled;
    }

    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    /// Emits up to `count` particles without exceeding the hard capacity and
    /// returns the number actually emitted.
    pub fn emit(&mut self, count: usize) -> usize {
        let emit_count = count.min(self.capacity.saturating_sub(self.particles.len()));
        let emitter = self.emitter.normalized();
        for _ in 0..emit_count {
            self.particles.push(emitter.emit(&mut self.rng));
        }
        emit_count
    }

    /// Fills every currently available slot and returns the number emitted.
    pub fn emit_to_capacity(&mut self) -> usize {
        self.emit(self.capacity.saturating_sub(self.particles.len()))
    }

    /// Removes every live particle without changing time or random state.
    pub fn clear(&mut self) {
        self.particles.clear();
    }

    /// Clears particles, rewinds simulation time, and restarts deterministic
    /// emission from `seed`.
    pub fn reset(&mut self, seed: u64) {
        self.particles.clear();
        self.rng = DeterministicRng::new(seed);
        self.elapsed = 0.0;
    }

    /// Advances particles with semi-implicit velocity integration.
    ///
    /// `gravity` and [`WindField3D`] are world-space accelerations. Drag uses
    /// exponential damping, remaining stable for large valid time steps.
    /// Non-positive or non-finite `dt` is a strict no-op: particles, elapsed
    /// time, and random state remain unchanged.
    pub fn update(&mut self, dt: f32, gravity: Vec3, wind: WindField3D) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }

        let emitter = self.emitter.normalized();
        let gravity = finite_vec_or_zero(gravity);
        let sample_time = self.elapsed;
        let next_elapsed = self.elapsed + dt;
        self.elapsed = if next_elapsed.is_finite() {
            next_elapsed
        } else {
            self.elapsed
        };

        let mut index = 0;
        while index < self.particles.len() {
            if advance_particle(&mut self.particles[index], dt, gravity, wind, sample_time) {
                index += 1;
            } else if self.respawn {
                self.particles[index] = emitter.emit(&mut self.rng);
                index += 1;
            } else {
                self.particles.remove(index);
            }
        }
    }
}

impl ParticleEmitter3D {
    fn emit(self, rng: &mut DeterministicRng) -> Particle3D {
        Particle3D {
            position: random_vec_in_range(rng, self.bounds.min, self.bounds.max),
            velocity: random_vec_in_range(rng, self.velocity_min, self.velocity_max),
            age: 0.0,
            lifetime: lerp(self.lifetime_min, self.lifetime_max, rng.next_unit()),
            drag: self.drag,
            gravity_scale: self.gravity_scale,
            wind_scale: self.wind_scale,
        }
    }
}

fn advance_particle(
    particle: &mut Particle3D,
    dt: f32,
    gravity: Vec3,
    wind: WindField3D,
    elapsed: f32,
) -> bool {
    if !particle.is_alive()
        || !vec_is_finite(particle.position)
        || !vec_is_finite(particle.velocity)
    {
        return false;
    }

    let gravity_scale = finite_or(particle.gravity_scale, 0.0);
    let wind_scale = finite_or(particle.wind_scale, 0.0);
    let drag = finite_or(particle.drag, 0.0).max(0.0);
    let acceleration =
        gravity * gravity_scale + wind.acceleration_at(particle.position, elapsed) * wind_scale;
    let damping = (-drag * dt).exp();
    let velocity = (particle.velocity + acceleration * dt) * damping;
    let position = particle.position + velocity * dt;
    let age = particle.age + dt;

    if !vec_is_finite(velocity)
        || !vec_is_finite(position)
        || !age.is_finite()
        || age >= particle.lifetime
    {
        return false;
    }

    particle.velocity = velocity;
    particle.position = position;
    particle.age = age;
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn next_unit(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * UNIT_SCALE
    }
}

fn random_vec_in_range(rng: &mut DeterministicRng, min: Vec3, max: Vec3) -> Vec3 {
    Vec3::new(
        lerp(min.x, max.x, rng.next_unit()),
        lerp(min.y, max.y, rng.next_unit()),
        lerp(min.z, max.z, rng.next_unit()),
    )
}

fn ordered_finite(a: f32, b: f32, fallback: f32) -> (f32, f32) {
    let a = finite_or(a, fallback);
    let b = finite_or(b, fallback);
    (a.min(b), a.max(b))
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn finite_vec_or_zero(value: Vec3) -> Vec3 {
    Vec3::new(
        finite_or(value.x, 0.0),
        finite_or(value.y, 0.0),
        finite_or(value.z, 0.0),
    )
}

fn vec_is_finite(value: Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    a * (1.0 - t) + b * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varied_emitter() -> ParticleEmitter3D {
        ParticleEmitter3D::new(Aabb::new(
            Vec3::new(-2.0, 1.0, 4.0),
            Vec3::new(3.0, 5.0, 9.0),
        ))
        .with_velocity_range(Vec3::new(-1.0, 0.5, 2.0), Vec3::new(1.0, 2.5, 4.0))
        .with_lifetime_range(0.75, 2.25)
        .with_drag(0.3)
        .with_gravity_scale(0.8)
        .with_wind_scale(1.2)
    }

    #[test]
    fn wind_samples_are_deterministic_and_spatial() {
        let field = WindField3D::constant(Vec3::new(1.0, 0.0, -0.5)).with_gust(
            Vec3::new(0.8, 0.2, 0.4),
            0.7,
            0.13,
        );
        let position = Vec3::new(3.0, 1.0, -2.0);

        let first = field.acceleration_at(position, 4.5);
        assert_eq!(first, field.acceleration_at(position, 4.5));
        assert_ne!(first, field.acceleration_at(position + Vec3::X, 4.5));
        assert_ne!(first, field.acceleration_at(position, 4.75));
        assert_eq!(
            WindField3D::constant(Vec3::new(2.0, 3.0, 4.0)).acceleration_at(position, 100.0),
            Vec3::new(2.0, 3.0, 4.0)
        );
    }

    #[test]
    fn seeded_emission_is_reproducible_and_capacity_bounded() {
        let emitter = varied_emitter();
        let mut first = ParticleSystem3D::new(emitter, 4, 77);
        let mut second = ParticleSystem3D::new(emitter, 4, 77);

        assert_eq!(first.emit(20), 4);
        assert_eq!(second.emit(20), 4);
        assert_eq!(first, second);
        assert_eq!(first.len(), first.capacity());

        let bounds = emitter.normalized().bounds;
        assert!(first.particles().iter().all(|particle| {
            bounds.contains(particle.position) && (0.75..=2.25).contains(&particle.lifetime)
        }));

        let mut different = ParticleSystem3D::new(emitter, 4, 78);
        different.emit_to_capacity();
        assert_ne!(first.particles(), different.particles());
    }

    #[test]
    fn reset_replays_the_seeded_emission_sequence() {
        let mut system = ParticleSystem3D::new(varied_emitter(), 3, 919);
        system.emit_to_capacity();
        let expected = system.particles().to_vec();

        system.update(0.25, Vec3::new(0.0, -9.8, 0.0), WindField3D::calm());
        system.reset(919);
        system.emit_to_capacity();

        assert_eq!(system.particles(), expected);
        assert_eq!(system.elapsed(), 0.0);
    }

    #[test]
    fn update_applies_gravity_wind_drag_and_lifetime() {
        let emitter = ParticleEmitter3D::point(Vec3::ZERO)
            .with_velocity_range(Vec3::X, Vec3::X)
            .with_lifetime_range(5.0, 5.0)
            .with_drag(0.5)
            .with_gravity_scale(0.5)
            .with_wind_scale(2.0);
        let mut system = ParticleSystem3D::new(emitter, 1, 1);
        system.emit_to_capacity();

        system.update(
            0.5,
            Vec3::new(0.0, -4.0, 0.0),
            WindField3D::constant(Vec3::new(1.0, 0.0, 0.5)),
        );

        let particle = system.particles()[0];
        let damping = (-0.5_f32 * 0.5).exp();
        let expected_velocity = Vec3::new(2.0, -1.0, 0.5) * damping;
        assert!((particle.velocity.x - expected_velocity.x).abs() < 0.000_01);
        assert!((particle.velocity.y - expected_velocity.y).abs() < 0.000_01);
        assert!((particle.velocity.z - expected_velocity.z).abs() < 0.000_01);
        assert_eq!(particle.position, particle.velocity * 0.5);
        assert_eq!(particle.age, 0.5);
        assert!(particle.normalized_age() > 0.0);
        assert!(particle.remaining_lifetime() < particle.lifetime);
    }

    #[test]
    fn expired_particles_are_removed_or_respawned() {
        let emitter = ParticleEmitter3D::point(Vec3::ZERO)
            .with_velocity_range(Vec3::ZERO, Vec3::ZERO)
            .with_lifetime_range(0.1, 0.1);
        let mut system = ParticleSystem3D::new(emitter, 3, 12);
        system.emit_to_capacity();
        system.update(0.2, Vec3::ZERO, WindField3D::calm());
        assert!(system.is_empty());

        system.reset(12);
        system.set_respawn_enabled(true);
        system.emit_to_capacity();
        system.update(0.2, Vec3::ZERO, WindField3D::calm());
        assert_eq!(system.len(), 3);
        assert!(system.particles().iter().all(|particle| {
            particle.is_alive() && particle.age == 0.0 && particle.lifetime == 0.1
        }));

        system.set_capacity(2);
        assert_eq!(system.len(), 2);
        assert_eq!(system.capacity(), 2);
    }

    #[test]
    fn invalid_dt_is_a_strict_noop() {
        let mut system = ParticleSystem3D::new(varied_emitter(), 2, 44);
        system.set_respawn_enabled(true);
        system.emit_to_capacity();
        let expected = system.clone();

        system.update(f32::NAN, Vec3::Y, WindField3D::default());
        system.update(f32::INFINITY, Vec3::Y, WindField3D::default());
        system.update(-1.0, Vec3::Y, WindField3D::default());
        system.update(0.0, Vec3::Y, WindField3D::default());

        assert_eq!(system, expected);
    }

    #[test]
    fn malformed_inputs_do_not_poison_particles() {
        let emitter = ParticleEmitter3D {
            bounds: Aabb::new(
                Vec3::new(f32::NAN, 2.0, 4.0),
                Vec3::new(f32::INFINITY, -2.0, -4.0),
            ),
            velocity_min: Vec3::new(f32::NAN, 3.0, 1.0),
            velocity_max: Vec3::new(2.0, f32::INFINITY, -1.0),
            lifetime_min: f32::NAN,
            lifetime_max: -10.0,
            drag: f32::NAN,
            gravity_scale: f32::INFINITY,
            wind_scale: f32::NAN,
        };
        let mut system = ParticleSystem3D::new(emitter, 1, 5);
        system.set_respawn_enabled(true);
        system.emit_to_capacity();
        system.update(
            0.25,
            Vec3::new(f32::NAN, -9.8, f32::INFINITY),
            WindField3D {
                steady: Vec3::new(f32::NAN, 1.0, f32::INFINITY),
                gust: Vec3::new(1.0, f32::NAN, 0.0),
                gust_frequency: f32::INFINITY,
                spatial_frequency: f32::NAN,
                phase: f32::INFINITY,
            },
        );

        let particle = system.particles()[0];
        assert!(vec_is_finite(particle.position));
        assert!(vec_is_finite(particle.velocity));
        assert!(particle.lifetime >= MIN_LIFETIME);
    }
}
