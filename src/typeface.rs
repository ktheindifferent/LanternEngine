// RustV 0.0.2 checks this API while building the Lantern binding.
impl TrueTypeFont {
    /// Parses a font from TTF, OTF, or TTC bytes.
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Result<Self, String> {
        let font = Font::from_bytes(bytes.as_ref(), FontSettings::default())
            .map_err(|error| format!("could not parse font: {error}"))?;
        Ok(Self {
            font,
            state: Mutex::new(TypefaceState {
                layout: Layout::new(CoordinateSystem::PositiveYDown),
                glyphs: HashMap::new(),
            }),
        })
    }
}
