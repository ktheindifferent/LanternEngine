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

/// Selects the pixel extent used by [`crate::Game::render_graphics_overlay`].
///
/// This affects only the CPU overlay composited over a native GPU scene. The
/// software renderer always uses the logical `width` and `height` configured
/// on [`EngineConfig`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphicsOverlayResolution {
    /// Keeps HUD coordinates and pixel cost tied to the configured logical
    /// framebuffer size. This preserves the behavior of existing games.
    #[default]
    Logical,
    /// Authors the overlay at the native window drawable's physical pixel
    /// extent, allowing crisp CPU text and line art on HiDPI displays.
    Drawable,
}

pub struct EngineConfig {
    pub title: String,
    pub width: usize,
    pub height: usize,
    pub scale: i32,
    pub fullscreen: bool,
    /// Requests a native GPU drawable at the display's full pixel density.
    ///
    /// `width`, `height`, and `scale` continue to describe the logical window
    /// size. On a Retina/HiDPI display the drawable may therefore contain more
    /// pixels than the logical window. This is opt-in so existing games and
    /// the explicit software presenter keep their current sizing behavior.
    pub high_pixel_density: bool,
    /// Pixel extent used by the CPU overlay over native GPU scene packets.
    ///
    /// [`GraphicsOverlayResolution::Logical`] is the backward-compatible
    /// default. [`GraphicsOverlayResolution::Drawable`] tracks the current
    /// physical drawable size in GPU mode. The explicit software backend and
    /// automatic GPU fallback continue to use the logical framebuffer size.
    pub graphics_overlay_resolution: GraphicsOverlayResolution,
    /// Maximum anisotropy requested for native trilinear texture sampling.
    /// Values are clamped to the portable 1x..=16x range; non-finite values
    /// disable anisotropy while retaining mipmapped trilinear filtering.
    pub texture_anisotropy: f32,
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
            high_pixel_density: false,
            graphics_overlay_resolution: GraphicsOverlayResolution::Logical,
            texture_anisotropy: 8.0,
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
    use super::{EngineConfig, GraphicsBackendKind, GraphicsOverlayResolution};

    #[test]
    fn engine_config_uses_automatic_graphics_selection_by_default() {
        let config = EngineConfig::new("test", 320, 180);

        assert_eq!(config.graphics_backend, GraphicsBackendKind::Auto);
        assert!(!config.high_pixel_density);
        assert_eq!(
            config.graphics_overlay_resolution,
            GraphicsOverlayResolution::Logical
        );
        assert_eq!(config.texture_anisotropy, 8.0);
    }
}
