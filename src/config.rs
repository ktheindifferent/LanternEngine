#[cfg(target_os = "emscripten")]
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(target_os = "emscripten")]
static BROWSER_LOW_POWER_ADAPTER: AtomicU32 = AtomicU32::new(1);

/// Reports the browser adapter tier configured by the JavaScript host before
/// application startup. Native targets always return `false`.
///
/// The Emscripten host must call `lantern_browser_configure` from its
/// `onRuntimeInitialized` callback, before `main`. Passing the numeric result
/// across the WASM boundary keeps strict Content Security Policies intact;
/// querying JavaScript through Emscripten's string-eval helpers would require
/// `unsafe-eval` and can prevent the application main loop from starting.
pub fn browser_low_power_adapter() -> bool {
    #[cfg(target_os = "emscripten")]
    {
        BROWSER_LOW_POWER_ADAPTER.load(Ordering::Relaxed) != 0
    }
    #[cfg(not(target_os = "emscripten"))]
    {
        false
    }
}

/// Configures the browser adapter tier without evaluating JavaScript strings.
/// Returns one for a valid `0`/`1` value and zero for malformed input.
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn lantern_browser_configure(low_power: u32) -> u32 {
    if low_power > 1 {
        return 0;
    }
    BROWSER_LOW_POWER_ADAPTER.store(low_power, Ordering::Relaxed);
    1
}

/// Selects the graphics implementation requested by an [`EngineConfig`].
///
/// `Auto` allows the engine to prefer a platform hardware backend and fall
/// back to the software renderer when hardware initialization is unavailable.
/// Selecting a hardware backend explicitly lets applications treat that
/// initialization failure as fatal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphicsBackendKind {
    #[default]
    Auto,
    SdlGpu,
    /// OpenGL ES 3 / WebGL 2 scene rendering for Emscripten browser builds.
    ///
    /// This consumes the same backend-neutral [`crate::ScenePacket`] data as
    /// SDL GPU, including authored PBR texture slots. It is intentionally an
    /// explicit backend because SDL GPU does not currently expose WebGL.
    WebGl,
    Software,
}

/// Selects how the software framebuffer fills the SDL window.
///
/// Games normally preserve their authored aspect ratio. Browser-hosted tools
/// can either scale that logical frame or make the framebuffer follow the
/// drawable when using every available CSS pixel is more important.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoftwarePresentation {
    /// Fits the complete logical framebuffer inside the window and leaves
    /// gutters when the two aspect ratios differ.
    #[default]
    Letterbox,
    /// Scales the logical framebuffer independently on each axis so it covers
    /// the complete window without gutters.
    Stretch,
    /// Resizes the software framebuffer to the current drawable and renders
    /// one application pixel per output pixel. This is the sharpest option
    /// for resizable tools whose layout follows the received frame, including
    /// GPU-backed applications that present a CPU-authored 2D surface.
    MatchDrawable,
}

/// Selects the pixel extent used by [`crate::Game::render_graphics_overlay`].
///
/// This affects only the CPU overlay composited over a native GPU scene. The
/// software renderer normally uses the logical `width` and `height` configured
/// on [`EngineConfig`]; [`SoftwarePresentation::MatchDrawable`] is the explicit
/// exception.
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

/// Requested multisample anti-aliasing quality for GPU 3D scene packets.
///
/// Lantern chooses the requested count when both the swapchain color format
/// and scene depth format support it. If an adapter cannot provide that exact
/// count, the native backend falls back through the lower levels instead of
/// preventing the game from starting. WebGL requests the same default-
/// framebuffer sample count. Software rendering and the CPU overlay are
/// unaffected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum NativeMultisampling {
    /// One raster sample per pixel. This disables multisample anti-aliasing.
    Off,
    /// Two raster samples per pixel. This is Lantern's conservative default.
    #[default]
    X2,
    /// Four raster samples per pixel for cleaner geometric edges at a higher
    /// color, depth, and fragment-shading cost.
    X4,
}

impl NativeMultisampling {
    /// Returns the requested raster samples per pixel.
    pub const fn samples(self) -> u8 {
        match self {
            Self::Off => 1,
            Self::X2 => 2,
            Self::X4 => 4,
        }
    }
}

pub struct EngineConfig {
    pub title: String,
    pub width: usize,
    pub height: usize,
    pub scale: i32,
    pub fullscreen: bool,
    /// Lets the platform window manager draw native title-bar decorations.
    ///
    /// Disable this for applications that draw their own close, minimize, and
    /// maximize controls and register a hit-test region through
    /// [`crate::Engine::set_window_drag_region`].
    pub window_decorations: bool,
    /// Controls how the software framebuffer fills a differently shaped
    /// window or browser canvas.
    pub software_presentation: SoftwarePresentation,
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
    /// physical drawable size in GPU mode. Software presentation follows
    /// [`SoftwarePresentation`] independently.
    pub graphics_overlay_resolution: GraphicsOverlayResolution,
    /// Number of presented GPU frames between CPU overlay redraws/uploads.
    ///
    /// `1` refreshes every presented frame. Values above one let games keep a
    /// full-cadence 3D scene while updating maps, text, and other CPU-authored
    /// HUD elements less often. Capture requests and drawable resizes always
    /// force an immediate overlay refresh.
    pub graphics_overlay_frame_interval: u32,
    /// Maximum anisotropy requested for native trilinear texture sampling.
    /// Values are clamped to the portable 1x..=16x range; non-finite values
    /// disable anisotropy while retaining mipmapped trilinear filtering.
    pub texture_anisotropy: f32,
    /// Multisample anti-aliasing requested for GPU 3D scene packets.
    ///
    /// The native backend resolves the multisampled scene once before its CPU
    /// overlay or capture presentation pass. Unsupported counts gracefully
    /// fall back to a lower count. Emscripten uses the requested count when
    /// creating its WebGL default framebuffer. This setting has no effect on
    /// the software renderer or headless framebuffer tests.
    pub native_multisampling: NativeMultisampling,
    pub capture_mouse: bool,
    /// Uses the desktop's acceleration curve for relative mouse motion.
    ///
    /// This is useful for touchpads and other high-resolution pointing
    /// devices whose raw relative deltas can feel uneven. Lantern leaves it
    /// disabled by default so applications retain raw-mouse behavior unless
    /// they opt in.
    pub relative_mouse_system_scale: bool,
    /// Keeps the application's update loop running while its Android activity
    /// is paused (for example, while the screen is locked).
    ///
    /// SDL blocks its event loop on pause by default. Media players and other
    /// applications with an Android foreground service can opt in so timers,
    /// network sessions, and playback queues continue to advance. Lantern
    /// suppresses presentation and throttles the loop while backgrounded.
    /// This setting has no effect on other platforms.
    pub android_background_updates: bool,
    /// Opens Lantern's built-in SDL audio stream.
    ///
    /// Specialized media applications can disable it when they own a
    /// dedicated streaming backend. Procedural tones and [`crate::Audio`]
    /// mixing are discarded while disabled.
    pub audio_enabled: bool,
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
    /// Writes the first presented frame to this PPM path, then exits the run
    /// loop. This supports deterministic screenshot and visual-regression
    /// startup flows without coupling Lantern to an application's environment
    /// variable names.
    ///
    /// Games can map their own command-line option or environment variable
    /// into this field. Captures requested after startup should use
    /// [`crate::EngineControl::capture_frame`] instead.
    pub startup_capture_path: Option<String>,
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
            window_decorations: true,
            software_presentation: SoftwarePresentation::Letterbox,
            high_pixel_density: false,
            graphics_overlay_resolution: GraphicsOverlayResolution::Logical,
            graphics_overlay_frame_interval: 1,
            texture_anisotropy: 8.0,
            native_multisampling: NativeMultisampling::default(),
            capture_mouse: true,
            relative_mouse_system_scale: false,
            android_background_updates: false,
            audio_enabled: true,
            audio_volume: 0.7,
            log_path: None,
            target_fps: Some(500),
            fixed_timestep: None,
            max_fixed_updates_per_frame: 8,
            startup_capture_path: None,
            graphics_backend: GraphicsBackendKind::Auto,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EngineConfig, GraphicsBackendKind, GraphicsOverlayResolution, NativeMultisampling,
        SoftwarePresentation,
    };

    #[test]
    fn engine_config_uses_automatic_graphics_selection_by_default() {
        let config = EngineConfig::new("test", 320, 180);

        assert_eq!(config.graphics_backend, GraphicsBackendKind::Auto);
        assert_eq!(
            config.software_presentation,
            SoftwarePresentation::Letterbox
        );
        assert!(!config.high_pixel_density);
        assert!(config.window_decorations);
        assert!(config.audio_enabled);
        assert_eq!(
            config.graphics_overlay_resolution,
            GraphicsOverlayResolution::Logical
        );
        assert_eq!(config.graphics_overlay_frame_interval, 1);
        assert_eq!(config.texture_anisotropy, 8.0);
        assert_eq!(config.native_multisampling, NativeMultisampling::X2);
        assert!(!config.relative_mouse_system_scale);
        assert!(!config.android_background_updates);
        assert_eq!(config.startup_capture_path, None);
    }

    #[test]
    fn startup_capture_path_is_application_configurable() {
        let mut config = EngineConfig::new("capture", 320, 180);
        config.startup_capture_path = Some("target/qa/capture.ppm".to_string());

        assert_eq!(
            config.startup_capture_path.as_deref(),
            Some("target/qa/capture.ppm")
        );
    }

    #[test]
    fn native_multisampling_reports_raster_sample_counts() {
        assert_eq!(NativeMultisampling::Off.samples(), 1);
        assert_eq!(NativeMultisampling::X2.samples(), 2);
        assert_eq!(NativeMultisampling::X4.samples(), 4);
    }
}
