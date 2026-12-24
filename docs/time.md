# World time and lighting

Use one `WorldClock` per timeline. Advance it during simulation ticks and
read the resulting `DayCycleSample` when drawing. A paused game can call
`sample()` repeatedly without moving the clock.

```rust
use lantern_engine::{DayPhase, WorldClock, WorldClockConfig};

let mut clock = WorldClock::new(WorldClockConfig {
    real_seconds_per_day: 240.0,
    start_hour: 23.5,
    ..WorldClockConfig::default()
});
let sample = clock.advance(10.0);
assert_eq!((sample.day_index, sample.hour), (1, 0.5));
assert_eq!(sample.phase, DayPhase::Night);
assert_eq!(sample.daylight + sample.night, 1.0);
```

Sunrise and sunset mark the centers of dawn and dusk. `twilight_hours` is
the full duration of each transition. Set it to zero for abrupt changes.
The daylight interval can cross midnight. The clock normalizes invalid
settings and limits twilight to prevent the transitions from overlapping.
Negative, zero and non-finite frame durations leave the clock unchanged.

## Save and resume

Save the configuration and both parts of `position()`. Keep the day as a
64-bit unsigned integer and the hour as a double. If the save format reads
all numbers as doubles, store the day as a decimal string. This preserves
single-day changes beyond day 9,007,199,254,740,992.

```rust
use lantern_engine::WorldClock;

let mut original = WorldClock::default();
original.set_position(1_u64 << 54, 12.0);
original.advance(1.0 / 60.0);
let (day, hour) = original.position();
assert!(hour > 12.0);
let mut restored = WorldClock::new(original.config());
restored.set_position(day, hour);
assert_eq!(original.advance(0.125), restored.advance(0.125));
assert_eq!(original.position(), restored.position());
```

`set_position` wraps a finite hour within the supplied day. A non-finite
hour leaves both parts unchanged. The day stops increasing at `u64::MAX`
and lighting continues to cycle. For older saves, `set_elapsed_days`
accepts an absolute, nonnegative number of days. A single floating-point
value loses sub-day precision as the day count grows. The `f32` hour
shown in a lighting sample also has less precision than the saved hour.
