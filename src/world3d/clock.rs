const HOURS_PER_DAY: f32 = 24.0;
const MIN_REAL_SECONDS_PER_DAY: f32 = 0.001;

/// Configures a deterministic world clock whose calendar advances from real
/// gameplay seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldClockConfig {
    /// Real seconds required to advance one complete 24-hour world day.
    pub real_seconds_per_day: f32,
    /// Initial clock hour. Values outside one day wrap into `0.0..24.0`.
    pub start_hour: f32,
    /// Center of the dawn transition.
    pub sunrise_hour: f32,
    /// Center of the dusk transition.
    pub sunset_hour: f32,
    /// Total duration, in world hours, of each dawn and dusk transition.
    pub twilight_hours: f32,
}

impl Default for WorldClockConfig {
    fn default() -> Self {
        Self {
            real_seconds_per_day: 24.0 * 60.0,
            start_hour: 8.0,
            sunrise_hour: 6.0,
            sunset_hour: 18.0,
            twilight_hours: 1.5,
        }
    }
}

impl WorldClockConfig {
    /// Returns a finite, non-overlapping configuration suitable for runtime
    /// use. Invalid fields fall back to their defaults.
    pub fn normalized(self) -> Self {
        let defaults = Self::default();
        let real_seconds_per_day = if self.real_seconds_per_day.is_finite()
            && self.real_seconds_per_day >= MIN_REAL_SECONDS_PER_DAY
        {
            self.real_seconds_per_day
        } else {
            defaults.real_seconds_per_day
        };
        let start_hour = finite_hour_or(self.start_hour, defaults.start_hour);
        let mut sunrise_hour = finite_hour_or(self.sunrise_hour, defaults.sunrise_hour);
        let mut sunset_hour = finite_hour_or(self.sunset_hour, defaults.sunset_hour);
        if forward_hours(sunrise_hour, sunset_hour) <= f32::EPSILON {
            sunrise_hour = defaults.sunrise_hour;
            sunset_hour = defaults.sunset_hour;
        }

        let daylight_hours = forward_hours(sunrise_hour, sunset_hour);
        let night_hours = HOURS_PER_DAY - daylight_hours;
        let max_twilight = daylight_hours.min(night_hours);
        let twilight_hours = if self.twilight_hours.is_finite() {
            self.twilight_hours.clamp(0.0, max_twilight)
        } else {
            defaults.twilight_hours.min(max_twilight)
        };

        Self {
            real_seconds_per_day,
            start_hour,
            sunrise_hour,
            sunset_hour,
            twilight_hours,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayPhase {
    Dawn,
    Day,
    Dusk,
    Night,
}

impl DayPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dawn => "dawn",
            Self::Day => "day",
            Self::Dusk => "dusk",
            Self::Night => "night",
        }
    }
}

/// A render- and gameplay-friendly sample of the current world time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayCycleSample {
    pub day_index: u64,
    pub hour: f32,
    pub day_fraction: f32,
    pub phase: DayPhase,
    /// Smooth `0.0..1.0` daylight strength across dawn and dusk.
    pub daylight: f32,
    /// The complement of `daylight`.
    pub night: f32,
    /// Smooth `0.0..1.0` emphasis centered on dawn or dusk.
    pub twilight: f32,
}

impl DayCycleSample {
    pub fn is_day(self) -> bool {
        self.daylight >= 0.5
    }

    pub fn is_night(self) -> bool {
        !self.is_day()
    }
}

/// A deterministic, cyclic 24-hour world clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldClock {
    config: WorldClockConfig,
    absolute_hours: f64,
}

impl Default for WorldClock {
    fn default() -> Self {
        Self::new(WorldClockConfig::default())
    }
}

impl WorldClock {
    pub fn new(config: WorldClockConfig) -> Self {
        let config = config.normalized();
        Self {
            config,
            absolute_hours: config.start_hour as f64,
        }
    }

    pub fn config(self) -> WorldClockConfig {
        self.config
    }

    /// Advances the clock and returns its new sample. Non-positive and
    /// non-finite deltas leave the clock unchanged.
    pub fn advance(&mut self, real_seconds: f32) -> DayCycleSample {
        if real_seconds.is_finite() && real_seconds > 0.0 {
            let hours = real_seconds as f64 * HOURS_PER_DAY as f64
                / self.config.real_seconds_per_day as f64;
            let next = self.absolute_hours + hours;
            if next.is_finite() {
                self.absolute_hours = next.max(0.0);
            }
        }
        self.sample()
    }

    /// Sets the hour within the current day. Finite values wrap into one day;
    /// non-finite values are ignored.
    pub fn set_hour(&mut self, hour: f32) {
        if !hour.is_finite() {
            return;
        }
        let day = (self.absolute_hours / HOURS_PER_DAY as f64).floor();
        self.absolute_hours = day * HOURS_PER_DAY as f64 + normalize_hour(hour) as f64;
    }

    /// Sets a precise calendar position for save restoration or deterministic
    /// tests. The supplied hour wraps without changing `day_index`.
    pub fn set_day_and_hour(&mut self, day_index: u64, hour: f32) {
        if !hour.is_finite() {
            return;
        }
        self.absolute_hours = day_index as f64 * HOURS_PER_DAY as f64 + normalize_hour(hour) as f64;
    }

    /// Returns the absolute world timeline in days, including the fractional
    /// current day. This value can be stored and restored directly.
    pub fn elapsed_days(self) -> f64 {
        self.absolute_hours / HOURS_PER_DAY as f64
    }

    /// Restores the absolute world timeline. Negative and non-finite values
    /// are ignored.
    pub fn set_elapsed_days(&mut self, elapsed_days: f64) {
        if elapsed_days.is_finite() && elapsed_days >= 0.0 {
            let hours = elapsed_days * HOURS_PER_DAY as f64;
            if hours.is_finite() {
                self.absolute_hours = hours;
            }
        }
    }

    pub fn sample(self) -> DayCycleSample {
        let day = (self.absolute_hours / HOURS_PER_DAY as f64).floor();
        let day_index = if day >= u64::MAX as f64 {
            u64::MAX
        } else {
            day.max(0.0) as u64
        };
        let hour = self.absolute_hours.rem_euclid(HOURS_PER_DAY as f64) as f32;
        sample_cycle(self.config, day_index, hour)
    }
}

fn sample_cycle(config: WorldClockConfig, day_index: u64, hour: f32) -> DayCycleSample {
    let day_fraction = hour / HOURS_PER_DAY;
    if config.twilight_hours <= f32::EPSILON {
        let daylight = if cyclic_interval_contains(hour, config.sunrise_hour, config.sunset_hour) {
            1.0
        } else {
            0.0
        };
        return DayCycleSample {
            day_index,
            hour,
            day_fraction,
            phase: if daylight > 0.0 {
                DayPhase::Day
            } else {
                DayPhase::Night
            },
            daylight,
            night: 1.0 - daylight,
            twilight: 0.0,
        };
    }

    let half_twilight = config.twilight_hours * 0.5;
    let dawn_distance = signed_cyclic_hours(hour, config.sunrise_hour);
    let dusk_distance = signed_cyclic_hours(hour, config.sunset_hour);
    let (phase, daylight, twilight) = if dawn_distance.abs() <= half_twilight {
        let progress = ((dawn_distance + half_twilight) / config.twilight_hours).clamp(0.0, 1.0);
        (
            DayPhase::Dawn,
            smoothstep(progress),
            twilight_emphasis(progress),
        )
    } else if dusk_distance.abs() <= half_twilight {
        let progress = ((dusk_distance + half_twilight) / config.twilight_hours).clamp(0.0, 1.0);
        (
            DayPhase::Dusk,
            1.0 - smoothstep(progress),
            twilight_emphasis(progress),
        )
    } else {
        let day_start = normalize_hour(config.sunrise_hour + half_twilight);
        let day_end = normalize_hour(config.sunset_hour - half_twilight);
        if cyclic_interval_contains(hour, day_start, day_end) {
            (DayPhase::Day, 1.0, 0.0)
        } else {
            (DayPhase::Night, 0.0, 0.0)
        }
    };

    DayCycleSample {
        day_index,
        hour,
        day_fraction,
        phase,
        daylight,
        night: 1.0 - daylight,
        twilight,
    }
}

fn normalize_hour(hour: f32) -> f32 {
    hour.rem_euclid(HOURS_PER_DAY)
}

fn finite_hour_or(value: f32, fallback: f32) -> f32 {
    normalize_hour(if value.is_finite() { value } else { fallback })
}

fn forward_hours(from: f32, to: f32) -> f32 {
    (to - from).rem_euclid(HOURS_PER_DAY)
}

fn signed_cyclic_hours(hour: f32, center: f32) -> f32 {
    (hour - center + HOURS_PER_DAY * 0.5).rem_euclid(HOURS_PER_DAY) - HOURS_PER_DAY * 0.5
}

fn cyclic_interval_contains(hour: f32, start: f32, end: f32) -> bool {
    forward_hours(start, hour) < forward_hours(start, end)
}

fn smoothstep(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

fn twilight_emphasis(progress: f32) -> f32 {
    let centered = 1.0 - (progress * 2.0 - 1.0).abs();
    smoothstep(centered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock_at(hour: f32) -> WorldClock {
        let mut clock = WorldClock::new(WorldClockConfig {
            start_hour: hour,
            sunrise_hour: 6.0,
            sunset_hour: 18.0,
            twilight_hours: 2.0,
            ..WorldClockConfig::default()
        });
        clock.set_hour(hour);
        clock
    }

    #[test]
    fn clock_advances_across_midnight_and_counts_days() {
        let mut clock = WorldClock::new(WorldClockConfig {
            real_seconds_per_day: 24.0,
            start_hour: 23.0,
            ..WorldClockConfig::default()
        });

        let sample = clock.advance(2.0);

        assert_eq!(sample.day_index, 1);
        assert!((sample.hour - 1.0).abs() < 0.0001);
        assert!((clock.elapsed_days() - 25.0 / 24.0).abs() < 0.0001);
    }

    #[test]
    fn dawn_and_dusk_produce_smooth_complementary_light() {
        let expected = [
            (5.0, DayPhase::Dawn, 0.0, 0.0),
            (6.0, DayPhase::Dawn, 0.5, 1.0),
            (7.0, DayPhase::Dawn, 1.0, 0.0),
            (12.0, DayPhase::Day, 1.0, 0.0),
            (17.0, DayPhase::Dusk, 1.0, 0.0),
            (18.0, DayPhase::Dusk, 0.5, 1.0),
            (19.0, DayPhase::Dusk, 0.0, 0.0),
        ];

        for (hour, phase, daylight, twilight) in expected {
            let sample = clock_at(hour).sample();
            assert_eq!(sample.phase, phase, "unexpected phase at {hour}");
            assert!((sample.daylight - daylight).abs() < 0.0001);
            assert!((sample.night - (1.0 - daylight)).abs() < 0.0001);
            assert!((sample.twilight - twilight).abs() < 0.0001);
        }
    }

    #[test]
    fn daylight_schedule_can_cross_midnight() {
        let mut clock = WorldClock::new(WorldClockConfig {
            sunrise_hour: 20.0,
            sunset_hour: 4.0,
            twilight_hours: 0.0,
            ..WorldClockConfig::default()
        });

        clock.set_hour(22.0);
        assert_eq!(clock.sample().phase, DayPhase::Day);
        clock.set_hour(2.0);
        assert_eq!(clock.sample().phase, DayPhase::Day);
        clock.set_hour(12.0);
        assert_eq!(clock.sample().phase, DayPhase::Night);
    }

    #[test]
    fn zero_twilight_has_exact_sunrise_and_sunset_boundaries() {
        let mut clock = WorldClock::new(WorldClockConfig {
            sunrise_hour: 6.0,
            sunset_hour: 18.0,
            twilight_hours: 0.0,
            ..WorldClockConfig::default()
        });

        clock.set_hour(5.999);
        assert!(clock.sample().is_night());
        clock.set_hour(6.0);
        assert!(clock.sample().is_day());
        clock.set_hour(18.0);
        assert!(clock.sample().is_night());
    }

    #[test]
    fn setters_wrap_hours_and_ignore_invalid_time() {
        let mut clock = WorldClock::default();
        clock.set_day_and_hour(7, 49.0);
        assert_eq!(clock.sample().day_index, 7);
        assert!((clock.sample().hour - 1.0).abs() < 0.0001);

        clock.set_hour(-1.0);
        assert!((clock.sample().hour - 23.0).abs() < 0.0001);
        let before = clock;
        clock.set_hour(f32::NAN);
        clock.set_elapsed_days(f64::INFINITY);
        clock.advance(f32::NAN);
        clock.advance(-10.0);
        assert_eq!(clock, before);
    }

    #[test]
    fn invalid_config_is_normalized_without_non_finite_samples() {
        let clock = WorldClock::new(WorldClockConfig {
            real_seconds_per_day: 0.0,
            start_hour: f32::NAN,
            sunrise_hour: f32::INFINITY,
            sunset_hour: f32::NEG_INFINITY,
            twilight_hours: f32::NAN,
        });
        let config = clock.config();
        let sample = clock.sample();

        assert_eq!(config, WorldClockConfig::default());
        assert!(sample.hour.is_finite());
        assert!(sample.daylight.is_finite());
        assert!(sample.twilight.is_finite());
    }

    #[test]
    fn elapsed_day_state_roundtrips_for_persistence() {
        let mut clock = WorldClock::default();
        clock.set_elapsed_days(12.75);
        let restored = WorldClock::new(clock.config());
        let mut restored = restored;
        restored.set_elapsed_days(clock.elapsed_days());

        assert_eq!(restored.sample().day_index, 12);
        assert!((restored.sample().hour - 18.0).abs() < 0.0001);
        assert_eq!(restored.sample(), clock.sample());
    }
}
