// RustV 0.0.2 checks this API while building the Lantern binding.
impl EngineControl {
    /// Replaces the platform clipboard with UTF-8 text after this update.
    pub fn set_clipboard_text(&mut self, text: impl Into<String>) {
        self.requested_clipboard_text = Some(text.into());
    }
}
