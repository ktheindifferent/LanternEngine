# Clip playback and waveform previews

An `AudioClip` owns the decoded stereo master. Keep an `AudioClipCursor`
per voice so several sounds can play from the same clip. In a game update,
call `audio.mix_clip(&clip, &mut cursor, dt, playback)` once for each
active voice. It returns `false` when a non-looping clip has ended, even
if the final frame landed exactly at the end of the update.

## Mix into a callback buffer

Use `mix_into` to mix into your own stereo buffer. Clear the buffer once
per callback, then add each voice. Each sample pair counts as one output
frame. The returned count can be shorter than the block and the rest of
the buffer keeps its previous contents.

```rust
use lantern_engine::{AudioClip, AudioClipCursor, AudioClipPlayback};

let clip = AudioClip::from_stereo_samples(
    24_000,
    vec![0.0, 0.0, 1.0, -1.0],
).unwrap();
let mut cursor = AudioClipCursor::default();
let playback = AudioClipPlayback { gain: 0.5, ..AudioClipPlayback::default() };
let mut block = [0.0; 10];
let frames = clip.mix_into(&mut cursor, &mut block, 48_000, playback).unwrap();
assert_eq!(frames, 4);
assert_eq!(block, [0.0, 0.0, 0.25, -0.25, 0.5, -0.5, 0.5, -0.5, 0.0, 0.0]);
assert!(cursor.finished());
assert_eq!(cursor.position(), 2.0);
```

The mixer interpolates between adjacent frames. Looping blends the last
frame toward the first and wraps the cursor. Playback speed accepts
0.25–4.0 and pan ranges from −1.0 (left) to 1.0 (right). Gain is
nonnegative. The mixer preserves headroom. Limit or clamp once at the
output boundary if your device requires normalized samples. A zero output
rate or incomplete stereo pair returns an error without advancing the
cursor or touching the buffer.

## Show and seek the same timeline

Load WAV data with `AudioClip::from_wav_bytes` or supply interleaved,
finite left/right samples at 8,000–192,000 Hz. `waveform_peaks` fills one
absolute peak per display column across both channels. It repeats frames
for very short sounds. `stereo_samples` borrows the decoded samples when
you need a different visualization.

```rust
use lantern_engine::{AudioClip, AudioClipCursor};

let clip = AudioClip::from_stereo_samples(
    8_000,
    vec![0.1, -0.4, 0.3, 0.2, 0.9, 0.2, 0.6, -0.5],
).unwrap();
let mut columns = [0.0; 2];
clip.waveform_peaks(&mut columns);
assert_eq!(columns, [0.4, 0.9]);

let mut cursor = AudioClipCursor::default();
let target = 0.625 * clip.frame_count() as f64;
assert!(cursor.seek(&clip, target));
let seconds = cursor.position() / f64::from(clip.sample_rate());
assert_eq!(seconds, 2.5 / 8_000.0);
assert!(!cursor.seek(&clip, -1.0));
assert_eq!(cursor.position(), target);
```

Positions count **source frames**, including the fractional part used by
resampling. Divide by the source sample rate for the mixed time or by
the frame count for normalized progress. The cursor tracks the last
mixed block. Hardware buffering can delay what you hear. Seeking to the
frame count marks the clip finished. Use `reset()` to play from the start.
