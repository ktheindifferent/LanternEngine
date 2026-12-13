/// Decoded, interleaved stereo audio suitable for deterministic runtime mixing.
///
/// Lantern keeps decoded clips independent of the output device rate. `Audio`
/// linearly resamples while mixing, which lets authoring retain a source master
/// while packaged games choose the device format.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    sample_rate: u32,
    source_channels: u16,
    samples: Vec<f32>,
}

impl AudioClip {
    pub fn from_stereo_samples(sample_rate: u32, samples: Vec<f32>) -> Result<Self, String> {
        if !(8_000..=192_000).contains(&sample_rate) {
            return Err(format!(
                "audio sample rate {sample_rate} is outside the supported 8000..=192000 Hz range"
            ));
        }
        if samples.is_empty() || !samples.len().is_multiple_of(2) {
            return Err("audio clip must contain complete interleaved stereo frames".to_string());
        }
        if samples.iter().any(|sample| !sample.is_finite()) {
            return Err("audio clip contains a non-finite sample".to_string());
        }
        Ok(Self {
            sample_rate,
            source_channels: 2,
            samples,
        })
    }

    /// Decodes a little-endian RIFF/WAVE source into interleaved stereo f32.
    ///
    /// PCM 16-, 24-, and 32-bit integer data and IEEE-float 32-bit data are
    /// accepted. Mono sources are duplicated into both output channels;
    /// stereo sources retain their authored channels. Multichannel sources are
    /// rejected so a game cannot silently discard a surround layout.
    pub fn from_wav_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err("audio source is not a little-endian RIFF/WAVE file".to_string());
        }

        let declared_size = read_u32(bytes, 4)? as usize + 8;
        if declared_size > bytes.len() {
            return Err(format!(
                "WAVE declares {declared_size} bytes but only {} are available",
                bytes.len()
            ));
        }

        let mut format = None;
        let mut data = None;
        let mut offset = 12_usize;
        while offset + 8 <= declared_size {
            let chunk_id = &bytes[offset..offset + 4];
            let chunk_size = read_u32(bytes, offset + 4)? as usize;
            let start = offset + 8;
            let end = start
                .checked_add(chunk_size)
                .ok_or_else(|| "WAVE chunk size overflowed address space".to_string())?;
            if end > declared_size {
                return Err(format!(
                    "WAVE chunk '{}' exceeds the declared RIFF payload",
                    String::from_utf8_lossy(chunk_id)
                ));
            }
            match chunk_id {
                b"fmt " => {
                    if format.is_some() {
                        return Err("WAVE contains more than one 'fmt ' chunk".to_string());
                    }
                    format = Some(parse_wav_format(&bytes[start..end])?);
                }
                b"data" => {
                    if data.is_some() {
                        return Err("WAVE contains more than one 'data' chunk".to_string());
                    }
                    data = Some(&bytes[start..end]);
                }
                _ => {}
            }
            offset = end + (chunk_size & 1);
        }

        let format = format.ok_or_else(|| "WAVE is missing its 'fmt ' chunk".to_string())?;
        let data = data.ok_or_else(|| "WAVE is missing its 'data' chunk".to_string())?;
        if !(format.channels == 1 || format.channels == 2) {
            return Err(format!(
                "WAVE has {} channels; only mono or stereo is supported",
                format.channels
            ));
        }

        let bytes_per_sample = usize::from(format.bits_per_sample / 8);
        let frame_bytes = bytes_per_sample * usize::from(format.channels);
        if frame_bytes == 0 || !data.len().is_multiple_of(frame_bytes) {
            return Err(format!(
                "WAVE data length {} does not contain complete {}-byte frames",
                data.len(),
                frame_bytes
            ));
        }

        let frame_count = data.len() / frame_bytes;
        if frame_count == 0 {
            return Err("WAVE contains no audio frames".to_string());
        }
        let mut samples = Vec::with_capacity(frame_count * 2);
        for frame in data.chunks_exact(frame_bytes) {
            let left = decode_wav_sample(frame, format.encoding, format.bits_per_sample)?;
            let right = if format.channels == 1 {
                left
            } else {
                decode_wav_sample(
                    &frame[bytes_per_sample..],
                    format.encoding,
                    format.bits_per_sample,
                )?
            };
            samples.extend_from_slice(&[left, right]);
        }
        let mut clip = Self::from_stereo_samples(format.sample_rate, samples)?;
        clip.source_channels = format.channels;
        Ok(clip)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn source_channels(&self) -> u16 {
        self.source_channels
    }

    /// Read the original left/right frames without resampling or copying.
    /// The two samples of a decoded mono frame have the same value.
    pub fn stereo_frames(&self) -> &[[f32; 2]] {
        self.samples.as_chunks::<2>().0
    }

    pub fn frame_count(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn duration_seconds(&self) -> f32 {
        self.frame_count() as f32 / self.sample_rate as f32
    }

    pub fn peak_amplitude(&self) -> f32 {
        self.samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
    }

    pub fn rms_amplitude(&self) -> f32 {
        let energy = self
            .samples
            .iter()
            .map(|sample| sample * sample)
            .sum::<f32>();
        (energy / self.samples.len() as f32).sqrt()
    }

    fn stereo_frame(&self, frame: usize) -> [f32; 2] {
        let index = frame * 2;
        [self.samples[index], self.samples[index + 1]]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioClipCursor {
    frame: f64,
    finished: bool,
}

impl AudioClipCursor {
    pub fn reset(&mut self) {
        self.frame = 0.0;
        self.finished = false;
    }

    pub fn finished(self) -> bool {
        self.finished
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioClipPlayback {
    pub gain: f32,
    pub pan: f32,
    pub rate: f32,
    pub looping: bool,
}

impl Default for AudioClipPlayback {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            rate: 1.0,
            looping: false,
        }
    }
}

pub struct Audio {
    sample_rate: i32,
    volume: f32,
    queue: Vec<f32>,
    segment_start_frame: usize,
    segment_frames: usize,
    timeline_frames: usize,
    segment_active: bool,
}

impl Audio {
    pub fn new(sample_rate: i32, volume: f32) -> Self {
        Self {
            sample_rate,
            volume: volume.clamp(0.0, 1.0),
            queue: Vec::with_capacity(sample_rate as usize),
            segment_start_frame: 0,
            segment_frames: 0,
            timeline_frames: 0,
            segment_active: false,
        }
    }

    pub fn sample_rate(&self) -> i32 {
        self.sample_rate
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    /// Opens one simulation-time mixing segment.
    ///
    /// Engine loops call this before each game update. Sounds emitted in that
    /// update share the segment start instead of serializing behind one
    /// another, while catch-up updates retain their chronological separation.
    pub(crate) fn begin_update(&mut self, seconds: f32) {
        self.segment_active = true;
        self.segment_start_frame = self.timeline_frames;
        let frames = self.seconds_to_frames(seconds);
        self.segment_frames = frames;
        self.timeline_frames = self.timeline_frames.saturating_add(frames);
        self.ensure_frames(self.timeline_frames);
    }

    pub fn tone(&mut self, hz: f32, seconds: f32, gain: f32) {
        let frames = self.seconds_to_frames(seconds);
        let start = self.emission_start(frames);
        for i in 0..frames {
            let t = i as f32 / self.sample_rate as f32;
            let env = 1.0 - i as f32 / frames.max(1) as f32;
            let sample = (t * hz * std::f32::consts::TAU).sin() * gain * env * self.volume;
            let output = (start + i) * 2;
            self.queue[output] += sample;
            self.queue[output + 1] += sample;
        }
    }

    pub fn noise_burst(&mut self, seconds: f32, gain: f32, mut seed: u32) {
        let frames = self.seconds_to_frames(seconds);
        let start = self.emission_start(frames);
        for i in 0..frames {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = ((seed & 0xffff) as f32 / 32768.0 - 1.0) * gain;
            let env = 1.0 - i as f32 / frames.max(1) as f32;
            let sample = noise * env * self.volume;
            let output = (start + i) * 2;
            self.queue[output] += sample;
            self.queue[output + 1] += sample;
        }
    }

    /// Mixes a decoded clip into the current update segment and advances its
    /// caller-owned cursor. Returning `false` means a non-looping clip ended.
    pub fn mix_clip(
        &mut self,
        clip: &AudioClip,
        cursor: &mut AudioClipCursor,
        seconds: f32,
        playback: AudioClipPlayback,
    ) -> bool {
        if cursor.finished && !playback.looping {
            return false;
        }
        // Fixed-step games can deliberately cap simulation catch-up after a
        // slow presentation. The engine opens a segment spanning wall-clock
        // playback time in that case, so sampled voices remain continuous
        // without forcing extra gameplay updates. Direct callers that have
        // not opened a segment retain the explicit duration contract.
        let output_frames = if self.segment_active {
            self.segment_frames
        } else {
            self.seconds_to_frames(seconds)
        };
        if output_frames == 0 || clip.frame_count() == 0 {
            return !cursor.finished;
        }

        let rate = if playback.rate.is_finite() {
            playback.rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let source_step = clip.sample_rate as f64 / self.sample_rate.max(1) as f64 * rate as f64;
        let pan = playback.pan.clamp(-1.0, 1.0);
        let gain = playback.gain.max(0.0) * self.volume;
        let left_gain = gain * (1.0 - pan.max(0.0));
        let right_gain = gain * (1.0 + pan.min(0.0));
        let source_frames = clip.frame_count();
        let start = self.emission_start(output_frames);

        for output_frame in 0..output_frames {
            if cursor.frame >= source_frames as f64 {
                if playback.looping {
                    cursor.frame %= source_frames as f64;
                } else {
                    cursor.finished = true;
                    break;
                }
            }
            let first = cursor.frame.floor() as usize;
            let fraction = (cursor.frame - first as f64) as f32;
            let second = if first + 1 < source_frames {
                first + 1
            } else if playback.looping {
                0
            } else {
                first
            };
            let a = clip.stereo_frame(first);
            let b = clip.stereo_frame(second);
            let left = a[0] + (b[0] - a[0]) * fraction;
            let right = a[1] + (b[1] - a[1]) * fraction;
            let output = (start + output_frame) * 2;
            self.queue[output] += left * left_gain;
            self.queue[output + 1] += right * right_gain;
            cursor.frame += source_step;
        }
        !cursor.finished
    }

    fn seconds_to_frames(&self, seconds: f32) -> usize {
        (self.sample_rate.max(0) as f32 * seconds.max(0.0)) as usize
    }

    fn ensure_frames(&mut self, frames: usize) {
        self.queue.resize(self.queue.len().max(frames * 2), 0.0);
    }

    fn emission_start(&mut self, frames: usize) -> usize {
        let start = if self.segment_active {
            self.segment_start_frame
        } else {
            self.queue.len() / 2
        };
        self.ensure_frames(start.saturating_add(frames));
        start
    }

    pub(crate) fn drain(&mut self) -> &[f32] {
        for sample in &mut self.queue {
            *sample = sample.clamp(-1.0, 1.0);
        }
        &self.queue
    }

    pub(crate) fn clear_queue(&mut self) {
        self.queue.clear();
        self.segment_start_frame = 0;
        self.segment_frames = 0;
        self.timeline_frames = 0;
        self.segment_active = false;
    }
}

#[derive(Clone, Copy)]
struct WavFormat {
    encoding: u16,
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
}

fn parse_wav_format(bytes: &[u8]) -> Result<WavFormat, String> {
    if bytes.len() < 16 {
        return Err("WAVE 'fmt ' chunk is shorter than 16 bytes".to_string());
    }
    let encoding = u16::from_le_bytes([bytes[0], bytes[1]]);
    let channels = u16::from_le_bytes([bytes[2], bytes[3]]);
    let sample_rate = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let block_align = u16::from_le_bytes([bytes[12], bytes[13]]);
    let bits_per_sample = u16::from_le_bytes([bytes[14], bytes[15]]);
    let supported = matches!((encoding, bits_per_sample), (1, 16 | 24 | 32) | (3, 32));
    if !supported {
        return Err(format!(
            "unsupported WAVE encoding {encoding} with {bits_per_sample}-bit samples"
        ));
    }
    let expected_align = channels
        .checked_mul(bits_per_sample / 8)
        .ok_or_else(|| "WAVE block alignment overflowed".to_string())?;
    if block_align != expected_align {
        return Err(format!(
            "WAVE block alignment is {block_align}, expected {expected_align}"
        ));
    }
    Ok(WavFormat {
        encoding,
        channels,
        sample_rate,
        bits_per_sample,
    })
}

fn decode_wav_sample(bytes: &[u8], encoding: u16, bits: u16) -> Result<f32, String> {
    let sample = match (encoding, bits) {
        (1, 16) => i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32_768.0,
        (1, 24) => {
            let raw = i32::from_le_bytes([
                bytes[0],
                bytes[1],
                bytes[2],
                if bytes[2] & 0x80 == 0 { 0 } else { 0xff },
            ]);
            raw as f32 / 8_388_608.0
        }
        (1, 32) => {
            i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32 / 2_147_483_648.0
        }
        (3, 32) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        _ => return Err("unsupported WAVE sample format".to_string()),
    };
    if !sample.is_finite() {
        return Err("WAVE contains a non-finite floating-point sample".to_string());
    }
    Ok(sample.clamp(-1.0, 1.0))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "unexpected end of WAVE data".to_string())?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm16_wav(channels: u16, sample_rate: u32, frames: &[[i16; 2]]) -> Vec<u8> {
        let mut data = Vec::new();
        for frame in frames {
            data.extend_from_slice(&frame[0].to_le_bytes());
            if channels == 2 {
                data.extend_from_slice(&frame[1].to_le_bytes());
            }
        }
        let riff_size = 36 + data.len() as u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        let block_align = channels * 2;
        wav.extend_from_slice(&(sample_rate * u32::from(block_align)).to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        wav
    }

    #[test]
    fn wav_decoder_duplicates_mono_and_retains_stereo() {
        let mono =
            AudioClip::from_wav_bytes(&pcm16_wav(1, 44_100, &[[16_384, 0], [-16_384, 0]])).unwrap();
        assert_eq!(mono.sample_rate(), 44_100);
        assert_eq!(mono.frame_count(), 2);
        assert_eq!(mono.stereo_frame(0), [0.5, 0.5]);
        assert_eq!(mono.stereo_frame(1), [-0.5, -0.5]);

        let stereo = AudioClip::from_wav_bytes(&pcm16_wav(2, 22_050, &[[8_192, -8_192]])).unwrap();
        assert_eq!(stereo.stereo_frame(0), [0.25, -0.25]);
    }

    #[test]
    fn update_segment_mixes_procedural_and_sampled_audio() {
        let error = AudioClip::from_stereo_samples(4, vec![0.25; 8]).unwrap_err();
        assert!(error.contains("sample rate"));
        let clip = AudioClip::from_stereo_samples(8_000, vec![0.25; 16]).unwrap();
        let mut cursor = AudioClipCursor::default();
        let mut audio = Audio::new(8_000, 1.0);
        audio.begin_update(0.001);
        audio.tone(100.0, 0.001, 0.1);
        assert!(audio.mix_clip(
            &clip,
            &mut cursor,
            0.001,
            AudioClipPlayback {
                gain: 0.5,
                looping: true,
                ..AudioClipPlayback::default()
            }
        ));
        assert_eq!(audio.drain().len(), 16);
        assert!(audio.drain().iter().any(|sample| *sample > 0.125));
    }

    #[test]
    fn non_looping_cursor_reports_completion() {
        let clip = AudioClip::from_stereo_samples(8_000, vec![0.5; 16]).unwrap();
        let mut cursor = AudioClipCursor::default();
        let mut audio = Audio::new(8_000, 1.0);
        audio.begin_update(0.002);
        assert!(!audio.mix_clip(&clip, &mut cursor, 0.002, AudioClipPlayback::default()));
        assert!(cursor.finished());
    }

    #[test]
    fn stereo_frames_borrow_the_decoded_master_in_channel_order() {
        let samples = vec![0.75, -0.5, -0.25, 0.0];
        let first = samples.as_ptr();
        let clip = AudioClip::from_stereo_samples(48_000, samples).unwrap();
        assert_eq!(clip.stereo_frames(), &[[0.75, -0.5], [-0.25, 0.0]]);
        assert_eq!(clip.stereo_frames().len(), clip.frame_count());
        assert_eq!(clip.stereo_frames().as_flattened().as_ptr(), first);
    }

    #[test]
    fn repeated_stream_segments_reuse_the_mix_buffer() {
        let clip = AudioClip::from_stereo_samples(8_000, vec![0.25; 1_600]).unwrap();
        let mut cursor = AudioClipCursor::default();
        let mut audio = Audio::new(8_000, 1.0);
        audio.begin_update(0.01);
        audio.mix_clip(
            &clip,
            &mut cursor,
            0.01,
            AudioClipPlayback {
                looping: true,
                ..AudioClipPlayback::default()
            },
        );
        let capacity = audio.queue.capacity();
        for _ in 0..32 {
            audio.clear_queue();
            audio.begin_update(0.01);
            audio.mix_clip(
                &clip,
                &mut cursor,
                0.01,
                AudioClipPlayback {
                    looping: true,
                    ..AudioClipPlayback::default()
                },
            );
            assert_eq!(audio.queue.capacity(), capacity);
        }
    }

    #[test]
    fn sampled_voice_fills_the_open_wall_clock_segment() {
        let clip = AudioClip::from_stereo_samples(8_000, vec![0.25; 3_200]).unwrap();
        let mut cursor = AudioClipCursor::default();
        let mut audio = Audio::new(8_000, 1.0);

        audio.begin_update(0.02);
        assert!(audio.mix_clip(
            &clip,
            &mut cursor,
            0.01,
            AudioClipPlayback {
                looping: true,
                ..AudioClipPlayback::default()
            }
        ));

        assert_eq!(audio.drain().len(), 8_000 * 2 / 50);
        assert_eq!(cursor.frame, 160.0);
    }
}
