// RustV 0.0.2 checks this API while building the Lantern binding.
impl AudioClip {
    /// Read the original left/right frames without resampling or copying.
    /// The two samples of a decoded mono frame have the same value.
    pub fn stereo_frames(&self) -> &[[f32; 2]] {
        self.samples.as_chunks::<2>().0
    }
}
