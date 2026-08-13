/// Selects the graphics implementation requested by an [`EngineConfig`].
///
/// `Auto` allows the engine to prefer SDL GPU and fall back to the software
/// renderer when hardware initialization is unavailable. Selecting `SdlGpu`
/// explicitly lets applications treat that initialization failure as fatal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphicsBackendKind {
    #[default]
    Auto,
    SdlGpu,
    Software,
}

pub struct EngineConfig {
    pub title: String,
    pub width: usize,
    pub height: usize,
    pub scale: i32,
    pub fullscreen: bool,
    pub capture_mouse: bool,
    pub audio_volume: f32,
    pub log_path: Option<String>,
    pub target_fps: Option<u32>,
    pub fixed_timestep: Option<f32>,
    /// Maximum fixed simulation steps allowed before one presentation.
    ///
    /// This bounds catch-up work after a stall and prevents a permanently
    /// overloaded game from entering a spiral of death. Excess accumulated
    /// time is discarded once this budget is exhausted.
    pub max_fixed_updates_per_frame: u32,
    pub graphics_backend: GraphicsBackendKind,
}

impl EngineConfig {
    pub fn new(title: impl Into<String>, width: usize, height: usize) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            scale: 4,
            fullscreen: false,
            capture_mouse: true,
            audio_volume: 0.7,
            log_path: None,
            target_fps: Some(500),
            fixed_timestep: None,
            max_fixed_updates_per_frame: 8,
            graphics_backend: GraphicsBackendKind::Auto,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EngineConfig, GraphicsBackendKind};

    #[test]
    fn engine_config_uses_automatic_graphics_selection_by_default() {
        let config = EngineConfig::new("test", 320, 180);

        assert_eq!(config.graphics_backend, GraphicsBackendKind::Auto);
    }
}
