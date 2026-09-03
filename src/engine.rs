use std::collections::HashSet;
use std::error::Error;
#[cfg(target_os = "emscripten")]
use std::ffi::c_void;
use std::fmt;
use std::time::{Duration, Instant};

use crate::{
    Audio, EngineConfig, Frame, FrameCapture, GpuAdapterInfo, GraphicsBackendKind,
    GraphicsOverlayResolution, GraphicsResources, Input, Log, PresentationInput, ScenePacket,
    SceneValidationReport, SoftwarePresentation, TextureHandle, gpu, sdl,
};

/// Maximum number of native camera views that one graphics submission may
/// render into textures.
///
/// Render textures are intentionally capped because every view repeats scene
/// culling, draw preparation, and GPU rasterization. Games should activate
/// only the cameras visible in the current room/shot and use the registered
/// texture as their deterministic fallback.
pub const MAX_GRAPHICS_RENDER_TEXTURES: usize = 32;

/// Largest width or height accepted for a submission render texture.
pub const MAX_GRAPHICS_RENDER_TEXTURE_EDGE: u32 = 2_048;

#[cfg(any(target_os = "emscripten", test))]
const MAX_BROWSER_DRAWABLE_EDGE: u32 = 8_192;

#[cfg(any(target_os = "emscripten", test))]
const fn browser_drawable_extent_safe(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_BROWSER_DRAWABLE_EDGE
        && height <= MAX_BROWSER_DRAWABLE_EDGE
}

/// Physical pixel extent of the native window drawable.
///
/// This is intentionally backend-neutral: games can use it to choose camera
/// aspect ratios, render-target sizes, or screenshot expectations without
/// accessing SDL window or swapchain handles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawableExtent {
    pub width: u32,
    pub height: u32,
}

/// Extent of the native window coordinate space used by pointer events.
///
/// Unlike [`DrawableExtent`], this is not a physical-pixel measurement. On a
/// high-density display a 1,000 by 625 window can have a 2,000 by 1,250
/// drawable while SDL mouse and touch events still use the former extent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowExtent {
    pub width: u32,
    pub height: u32,
}

/// Native desktop-window state exposed without leaking SDL handles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    pub fullscreen: bool,
    pub maximized: bool,
    pub minimized: bool,
}

impl WindowExtent {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns width divided by height, or `None` for a zero-sized window.
    pub fn aspect_ratio(self) -> Option<f32> {
        (!self.is_empty()).then_some(self.width as f32 / self.height as f32)
    }
}

impl DrawableExtent {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns width divided by height, or `None` for a zero-sized drawable.
    pub fn aspect_ratio(self) -> Option<f32> {
        (!self.is_empty()).then_some(self.width as f32 / self.height as f32)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Diagnostics {
    pub frame_seconds: f32,
    pub audio_sample_rate: i32,
    pub fullscreen: bool,
    pub mouse_captured: bool,
    /// The graphics implementation selected for this run.
    pub graphics_backend: GraphicsBackendKind,
    /// Current physical pixel extent of the native drawable.
    pub drawable_extent: DrawableExtent,
}

/// GPU scene-cache lifetime declared before Lantern attempts swapchain
/// acquisition.
///
/// Games only need to report transitions that make cached native work
/// inactive. Omitting maintenance preserves all native scene caches for the
/// next submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsLifecycle {
    /// No auxiliary camera target can be submitted, but the native main scene
    /// remains active. Lantern releases camera targets and their extra instance
    /// streams while retaining one reusable stream for the main scene.
    AuxiliaryTargetsInactive,
    /// The game cannot submit any native scene. Lantern releases auxiliary
    /// targets and every scene instance stream.
    NativeSceneInactive,
}

/// A pre-acquire native cache-maintenance request paired with the current
/// graphics resource registry.
///
/// Carrying the registry lets Lantern prune removed or replaced GPU meshes,
/// models, and textures even while the compositor supplies no swapchain image.
/// This is intentionally separate from [`GraphicsSubmission`]: maintenance
/// performs no rendering and is safe to dispatch before image acquisition.
#[derive(Clone, Copy)]
pub struct GraphicsMaintenance<'a> {
    resources: &'a GraphicsResources,
    lifecycle: GraphicsLifecycle,
}

impl<'a> GraphicsMaintenance<'a> {
    pub const fn new(resources: &'a GraphicsResources, lifecycle: GraphicsLifecycle) -> Self {
        Self {
            resources,
            lifecycle,
        }
    }

    pub const fn auxiliary_targets_inactive(resources: &'a GraphicsResources) -> Self {
        Self::new(resources, GraphicsLifecycle::AuxiliaryTargetsInactive)
    }

    pub const fn native_scene_inactive(resources: &'a GraphicsResources) -> Self {
        Self::new(resources, GraphicsLifecycle::NativeSceneInactive)
    }

    pub const fn resources(self) -> &'a GraphicsResources {
        self.resources
    }

    pub const fn lifecycle(self) -> GraphicsLifecycle {
        self.lifecycle
    }
}

pub trait Game {
    /// Applies input that should affect the next frame presented.
    ///
    /// Lantern calls this exactly once after polling events and before any
    /// fixed simulation updates. A native compositor can temporarily have no
    /// swapchain image ready; Lantern still calls this hook while retrying so
    /// event processing and camera state never wait behind a GPU fence.
    /// Fixed-step games should handle relative camera look here with
    /// [`PresentationInput`] so iterations without a simulation tick do not
    /// accumulate mouse motion into a later jump.
    /// Relative mouse motion remains available on [`Input`] for compatibility;
    /// a game that consumes it here must not apply it again in [`Self::update`].
    fn update_frame(&mut self, _input: &PresentationInput, _control: &mut EngineControl) {}

    /// Applies presentation-rate input with access to held keyboard state.
    ///
    /// This additive hook preserves the original [`Self::update_frame`]
    /// contract while allowing camera controls such as held arrow keys to run
    /// independently of a fixed simulation tick. Its default implementation
    /// delegates to `update_frame`, so existing games continue to work.
    fn update_frame_with_input(
        &mut self,
        _input: &Input,
        presentation_input: &PresentationInput,
        control: &mut EngineControl,
    ) {
        self.update_frame(presentation_input, control);
    }

    fn update(&mut self, input: &Input, audio: &mut Audio, control: &mut EngineControl, dt: f32);

    /// Draws the complete software scene and interface.
    ///
    /// `frame` uses the configured logical extent by default. With
    /// [`SoftwarePresentation::MatchDrawable`], it instead follows the live
    /// drawable so responsive applications can render one-to-one pixels.
    fn render(&mut self, frame: &mut Frame);

    /// Reports whether this update changed anything that needs presenting.
    ///
    /// The default keeps the continuous-rendering behavior expected by games.
    /// Event-driven desktop utilities may return `false` while their image is
    /// unchanged; Lantern will skip software drawing, framebuffer upload, and
    /// swapchain presentation. Native event polling then sleeps on SDL's event
    /// queue with a bounded timeout, waking immediately for input while still
    /// running periodic updates. A framebuffer resize or frame-capture request
    /// always forces a render.
    fn redraw_requested(&self) -> bool {
        true
    }

    /// Draws CPU-side UI over a native GPU scene.
    ///
    /// Lantern clears `frame` to transparent black before calling this hook,
    /// then uploads and straight-alpha composites it over the native scene.
    /// Its dimensions are the configured logical framebuffer by default, or
    /// the current physical drawable when
    /// [`EngineConfig::graphics_overlay_resolution`] requests it.
    /// Existing games need not implement it. Software and headless backends
    /// continue to call only [`Self::render`], where the game should draw its
    /// complete scene and interface as before.
    fn render_graphics_overlay(&mut self, _frame: &mut Frame) {}

    /// Optionally maintains native GPU caches before swapchain acquisition.
    ///
    /// Lantern calls this after the current update and before its swapchain
    /// acquire attempt on the SDL GPU backend. Unlike
    /// [`Self::graphics_submission`], it therefore still runs while a window is
    /// minimized or the compositor has no image ready. Games with transient
    /// camera textures should remove their game-side feed resources here and
    /// return the matching [`GraphicsMaintenance`] state when those cameras or
    /// the entire native scene become inactive.
    ///
    /// Returning `None` preserves all native caches. Software and headless
    /// backends do not call this hook.
    fn graphics_maintenance(&mut self) -> Result<Option<GraphicsMaintenance<'_>>, String> {
        Ok(None)
    }

    /// Optionally builds this frame as a backend-neutral native 3D scene.
    ///
    /// The default keeps existing games on Lantern's software renderer. When
    /// the active engine backend is SDL GPU and a game returns a submission,
    /// Lantern skips the normal software render and submits its indexed meshes
    /// directly. Headless and explicit software runs still call [`Self::render`].
    fn graphics_submission(&mut self) -> Result<Option<GraphicsSubmission<'_>>, String> {
        Ok(None)
    }

    /// Receives an explicitly requested frame as owned, top-left RGBA8 display
    /// pixels after native 3D rendering and CPU overlay composition.
    ///
    /// Call [`EngineControl::capture_frame_pixels`] during `update` to request
    /// this one-shot callback. Software backends provide the equivalent pixels
    /// from their completed [`Frame`].
    fn frame_captured(&mut self, _capture: FrameCapture) {}
}

/// One auxiliary scene rendered into a registered texture before the main
/// scene packet.
///
/// `texture` is both the native render-target identity and its fallback. The
/// registered [`crate::TextureAsset`] remains authoritative for software
/// rendering and for submissions that do not activate this camera. During a
/// native submission Lantern substitutes the freshly rendered GPU texture for
/// base-color and emissive bindings that reference the same handle.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsRenderTexture {
    texture: TextureHandle,
    width: u32,
    height: u32,
    packet: ScenePacket,
}

impl GraphicsRenderTexture {
    pub const fn new(texture: TextureHandle, width: u32, height: u32, packet: ScenePacket) -> Self {
        Self {
            texture,
            width,
            height,
            packet,
        }
    }

    /// Registered fallback texture replaced by this camera for the frame.
    pub const fn texture(&self) -> TextureHandle {
        self.texture
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn packet(&self) -> &ScenePacket {
        &self.packet
    }
}

/// Cross-packet validation failure for native render textures.
#[derive(Clone, Debug, PartialEq)]
pub enum GraphicsSubmissionError {
    MainScene(SceneValidationReport),
    RenderTextureScene {
        render_texture_index: usize,
        report: SceneValidationReport,
    },
    TooManyRenderTextures {
        count: usize,
        maximum: usize,
    },
    InvalidRenderTextureExtent {
        render_texture_index: usize,
        width: u32,
        height: u32,
    },
    DuplicateRenderTexture {
        render_texture_index: usize,
        texture: TextureHandle,
    },
    MissingRenderTextureFallback {
        render_texture_index: usize,
        texture: TextureHandle,
    },
    InconsistentRenderTextureShadowResolution {
        render_texture_index: usize,
        expected: u32,
        actual: u32,
    },
    RenderTextureFeedback {
        render_texture_index: usize,
        texture: TextureHandle,
    },
    UnsupportedRenderTextureSlot {
        draw_kind: &'static str,
        draw_index: usize,
        slot: &'static str,
        texture: TextureHandle,
    },
}

impl fmt::Display for GraphicsSubmissionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MainScene(report) => write!(formatter, "main scene is invalid: {report}"),
            Self::RenderTextureScene {
                render_texture_index,
                report,
            } => write!(
                formatter,
                "render texture {render_texture_index} scene is invalid: {report}"
            ),
            Self::TooManyRenderTextures { count, maximum } => write!(
                formatter,
                "graphics submission requests {count} render textures; maximum is {maximum}"
            ),
            Self::InvalidRenderTextureExtent {
                render_texture_index,
                width,
                height,
            } => write!(
                formatter,
                "render texture {render_texture_index} has invalid {width}x{height} extent; each edge must be 1..={MAX_GRAPHICS_RENDER_TEXTURE_EDGE}"
            ),
            Self::DuplicateRenderTexture {
                render_texture_index,
                texture,
            } => write!(
                formatter,
                "render texture {render_texture_index} duplicates target {texture}"
            ),
            Self::MissingRenderTextureFallback {
                render_texture_index,
                texture,
            } => write!(
                formatter,
                "render texture {render_texture_index} target {texture} has no registered fallback texture"
            ),
            Self::InconsistentRenderTextureShadowResolution {
                render_texture_index,
                expected,
                actual,
            } => write!(
                formatter,
                "render texture {render_texture_index} requests a {actual}px shadow map, but this submission already uses {expected}px; all passes in one submission must share a shadow resolution"
            ),
            Self::RenderTextureFeedback {
                render_texture_index,
                texture,
            } => write!(
                formatter,
                "render texture {render_texture_index} samples active target {texture}; feedback and render-texture dependency cycles are unsupported"
            ),
            Self::UnsupportedRenderTextureSlot {
                draw_kind,
                draw_index,
                slot,
                texture,
            } => write!(
                formatter,
                "{draw_kind} {draw_index} binds active render texture {texture} as {slot}; render textures may replace only base-color or emissive slots"
            ),
        }
    }
}

impl Error for GraphicsSubmissionError {}

/// One scene packet paired with the registry that owns all of its handles.
///
/// The borrow prevents games from mutating or dropping resources until the
/// active backend has encoded the packet. Construction verifies revisions, so
/// stale hot-reload packets fail before reaching backend-specific code; a
/// packet finished against an unchanged registry reuses that validation proof.
pub struct GraphicsSubmission<'a> {
    resources: &'a GraphicsResources,
    packet: ScenePacket,
    render_textures: Vec<GraphicsRenderTexture>,
}

impl<'a> GraphicsSubmission<'a> {
    pub fn new(
        resources: &'a GraphicsResources,
        packet: ScenePacket,
    ) -> Result<Self, SceneValidationReport> {
        packet.validate(resources)?;
        Ok(Self {
            resources,
            packet,
            render_textures: Vec::new(),
        })
    }

    /// Builds a main scene with native camera views rendered into registered
    /// fallback textures first.
    ///
    /// Auxiliary packets cannot sample any active render texture. This rules
    /// out read/write feedback and dependency cycles while retaining a simple,
    /// deterministic pass order. Camera views remain linear regardless of
    /// their packet's post-process request; presentation effects are applied
    /// only once by the main packet.
    pub fn with_render_textures(
        resources: &'a GraphicsResources,
        packet: ScenePacket,
        render_textures: impl IntoIterator<Item = GraphicsRenderTexture>,
    ) -> Result<Self, GraphicsSubmissionError> {
        packet
            .validate(resources)
            .map_err(GraphicsSubmissionError::MainScene)?;
        let render_textures: Vec<_> = render_textures.into_iter().collect();
        validate_render_textures(resources, &packet, &render_textures)?;
        Ok(Self {
            resources,
            packet,
            render_textures,
        })
    }

    pub fn resources(&self) -> &'a GraphicsResources {
        self.resources
    }

    pub fn packet(&self) -> &ScenePacket {
        &self.packet
    }

    pub fn render_textures(&self) -> &[GraphicsRenderTexture] {
        &self.render_textures
    }

    pub fn into_packet(self) -> ScenePacket {
        self.packet
    }

    pub fn into_parts(self) -> (ScenePacket, Vec<GraphicsRenderTexture>) {
        (self.packet, self.render_textures)
    }
}

fn validate_render_textures(
    resources: &GraphicsResources,
    main_packet: &ScenePacket,
    render_textures: &[GraphicsRenderTexture],
) -> Result<(), GraphicsSubmissionError> {
    if render_textures.len() > MAX_GRAPHICS_RENDER_TEXTURES {
        return Err(GraphicsSubmissionError::TooManyRenderTextures {
            count: render_textures.len(),
            maximum: MAX_GRAPHICS_RENDER_TEXTURES,
        });
    }

    let mut active_targets = HashSet::with_capacity(render_textures.len());
    let mut shadow_resolution = main_packet
        .shadow()
        .map(|shadow| shadow.settings.resolution);
    for (render_texture_index, render_texture) in render_textures.iter().enumerate() {
        if render_texture.width == 0
            || render_texture.height == 0
            || render_texture.width > MAX_GRAPHICS_RENDER_TEXTURE_EDGE
            || render_texture.height > MAX_GRAPHICS_RENDER_TEXTURE_EDGE
        {
            return Err(GraphicsSubmissionError::InvalidRenderTextureExtent {
                render_texture_index,
                width: render_texture.width,
                height: render_texture.height,
            });
        }
        if !active_targets.insert(render_texture.texture) {
            return Err(GraphicsSubmissionError::DuplicateRenderTexture {
                render_texture_index,
                texture: render_texture.texture,
            });
        }
        if resources.texture(render_texture.texture).is_none() {
            return Err(GraphicsSubmissionError::MissingRenderTextureFallback {
                render_texture_index,
                texture: render_texture.texture,
            });
        }
        render_texture
            .packet
            .validate(resources)
            .map_err(|report| GraphicsSubmissionError::RenderTextureScene {
                render_texture_index,
                report,
            })?;
        if let Some(actual) = render_texture
            .packet
            .shadow()
            .map(|shadow| shadow.settings.resolution)
        {
            if let Some(expected) = shadow_resolution {
                if actual != expected {
                    return Err(
                        GraphicsSubmissionError::InconsistentRenderTextureShadowResolution {
                            render_texture_index,
                            expected,
                            actual,
                        },
                    );
                }
            } else {
                shadow_resolution = Some(actual);
            }
        }
    }

    validate_render_texture_slots(resources, main_packet, &active_targets)?;
    for (render_texture_index, render_texture) in render_textures.iter().enumerate() {
        if let Some(texture) =
            first_packet_target_reference(resources, &render_texture.packet, &active_targets)
        {
            return Err(GraphicsSubmissionError::RenderTextureFeedback {
                render_texture_index,
                texture,
            });
        }
    }
    Ok(())
}

fn validate_render_texture_slots(
    resources: &GraphicsResources,
    packet: &ScenePacket,
    active_targets: &HashSet<TextureHandle>,
) -> Result<(), GraphicsSubmissionError> {
    for (draw_index, draw) in packet.draws().iter().enumerate() {
        let Some(material) = resources.material(draw.material) else {
            continue;
        };
        for (slot, texture) in [
            ("normal", material.normal_texture),
            ("occlusion/roughness/metallic", material.orm_texture),
        ] {
            if let Some(texture) = texture
                && active_targets.contains(&texture)
            {
                return Err(GraphicsSubmissionError::UnsupportedRenderTextureSlot {
                    draw_kind: "draw",
                    draw_index,
                    slot,
                    texture,
                });
            }
        }
    }
    for (draw_index, draw) in packet.model_draws().iter().enumerate() {
        for (slot, binding) in [
            ("normal", draw.material_binding.normal),
            (
                "occlusion/roughness/metallic",
                draw.material_binding.metallic_roughness,
            ),
            ("occlusion", draw.material_binding.occlusion),
        ] {
            if let Some(binding) = binding
                && active_targets.contains(&binding.texture)
            {
                return Err(GraphicsSubmissionError::UnsupportedRenderTextureSlot {
                    draw_kind: "model draw",
                    draw_index,
                    slot,
                    texture: binding.texture,
                });
            }
        }
    }
    Ok(())
}

fn first_packet_target_reference(
    resources: &GraphicsResources,
    packet: &ScenePacket,
    active_targets: &HashSet<TextureHandle>,
) -> Option<TextureHandle> {
    for draw in packet.draws() {
        let material = resources.material(draw.material)?;
        if let Some(texture) = [
            material.texture,
            material.normal_texture,
            material.orm_texture,
            material.emissive_texture,
        ]
        .into_iter()
        .flatten()
        .find(|texture| active_targets.contains(texture))
        {
            return Some(texture);
        }
    }
    for draw in packet.model_draws() {
        if let Some(texture) = [
            draw.material_binding.base_color,
            draw.material_binding.normal,
            draw.material_binding.metallic_roughness,
            draw.material_binding.emissive,
            draw.material_binding.occlusion,
        ]
        .into_iter()
        .flatten()
        .map(|binding| binding.texture)
        .find(|texture| active_targets.contains(texture))
        {
            return Some(texture);
        }
    }
    None
}

/// Platform cursor shapes for editor-style and pointer-driven applications.
///
/// The enum stays backend-neutral; SDL system cursors are resolved inside the
/// platform layer so applications never retain or free native handles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemCursor {
    #[default]
    Default,
    Pointer,
    Text,
    Crosshair,
    Progress,
    Wait,
    Move,
    NotAllowed,
    ResizeHorizontal,
    ResizeVertical,
    ResizeNwSe,
    ResizeNeSw,
}

pub struct EngineControl {
    fullscreen: bool,
    pub(crate) requested_fullscreen: Option<bool>,
    window_state: WindowState,
    pub(crate) requested_maximized: Option<bool>,
    pub(crate) requested_minimize: bool,
    mouse_captured: bool,
    pub(crate) requested_mouse_capture: Option<bool>,
    pub(crate) requested_system_cursor: Option<SystemCursor>,
    pub(crate) requested_text_input: Option<bool>,
    pub(crate) requested_clipboard_text: Option<String>,
    pub(crate) requested_audio_volume: Option<f32>,
    requested_gamepad_rumble: Option<GamepadRumble>,
    pub(crate) requested_capture: Option<String>,
    pub(crate) requested_capture_pixels: bool,
    quit: bool,
    frame_seconds: f32,
    diagnostics: Diagnostics,
    window_extent: WindowExtent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GamepadRumble {
    low_frequency: f32,
    high_frequency: f32,
    duration_ms: u32,
}

impl Default for EngineControl {
    fn default() -> Self {
        Self::new(Diagnostics::default())
    }
}

impl EngineControl {
    fn new(diagnostics: Diagnostics) -> Self {
        Self {
            fullscreen: diagnostics.fullscreen,
            requested_fullscreen: None,
            window_state: WindowState {
                fullscreen: diagnostics.fullscreen,
                ..WindowState::default()
            },
            requested_maximized: None,
            requested_minimize: false,
            mouse_captured: diagnostics.mouse_captured,
            requested_mouse_capture: None,
            requested_system_cursor: None,
            requested_text_input: None,
            requested_clipboard_text: None,
            requested_audio_volume: None,
            requested_gamepad_rumble: None,
            requested_capture: None,
            requested_capture_pixels: false,
            quit: false,
            frame_seconds: diagnostics.frame_seconds,
            diagnostics,
            window_extent: WindowExtent::default(),
        }
    }

    fn with_window_extent(mut self, window_extent: WindowExtent) -> Self {
        self.window_extent = window_extent;
        self
    }

    fn with_window_state(mut self, window_state: WindowState) -> Self {
        self.fullscreen = window_state.fullscreen;
        self.window_state = window_state;
        self
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        self.requested_fullscreen = Some(fullscreen);
    }

    pub fn toggle_fullscreen(&mut self) {
        self.set_fullscreen(!self.fullscreen);
    }

    /// Returns the current native desktop-window state.
    pub fn window_state(&self) -> WindowState {
        self.window_state
    }

    /// Requests a normal maximized or restored desktop window.
    pub fn set_maximized(&mut self, maximized: bool) {
        self.window_state.maximized = maximized;
        self.window_state.minimized = false;
        self.requested_maximized = Some(maximized);
    }

    /// Toggles between maximized and restored desktop-window states.
    pub fn toggle_maximized(&mut self) {
        self.set_maximized(!self.window_state.maximized);
    }

    /// Requests that the desktop window be minimized after this update.
    pub fn minimize_window(&mut self) {
        self.window_state.minimized = true;
        self.requested_minimize = true;
    }

    pub fn mouse_captured(&self) -> bool {
        self.mouse_captured
    }

    pub fn set_mouse_capture(&mut self, captured: bool) {
        self.mouse_captured = captured;
        self.requested_mouse_capture = Some(captured);
    }

    /// Selects the platform cursor shown after this update.
    ///
    /// Applications can issue this request every frame. Lantern keeps the
    /// native cursor resource alive and only replaces it when the requested
    /// shape changes.
    pub fn set_system_cursor(&mut self, cursor: SystemCursor) {
        self.requested_system_cursor = Some(cursor);
    }

    /// Enables or disables the platform text-input/IME stream after this
    /// update. Applications should enable it only while a text field is active.
    pub fn set_text_input(&mut self, active: bool) {
        self.requested_text_input = Some(active);
    }

    /// Replaces the platform clipboard with UTF-8 text after this update.
    pub fn set_clipboard_text(&mut self, text: impl Into<String>) {
        self.requested_clipboard_text = Some(text.into());
    }

    /// Applies master gain before this frame's samples are queued.
    pub fn set_audio_volume(&mut self, volume: f32) {
        self.requested_audio_volume = Some(volume.clamp(0.0, 1.0));
    }

    /// Requests optional whole-controller haptics after the current update.
    /// Multiple requests in one fixed-step catch-up frame are merged so the
    /// strongest feedback is retained. Unsupported pads fail silently.
    pub fn rumble_gamepad(&mut self, low_frequency: f32, high_frequency: f32, duration: Duration) {
        let requested = GamepadRumble {
            low_frequency: low_frequency.clamp(0.0, 1.0),
            high_frequency: high_frequency.clamp(0.0, 1.0),
            duration_ms: duration.as_millis().min(5_000) as u32,
        };
        self.requested_gamepad_rumble = Some(match self.requested_gamepad_rumble {
            Some(current) => GamepadRumble {
                low_frequency: current.low_frequency.max(requested.low_frequency),
                high_frequency: current.high_frequency.max(requested.high_frequency),
                duration_ms: current.duration_ms.max(requested.duration_ms),
            },
            None => requested,
        });
    }

    pub fn capture_frame(&mut self, path: impl Into<String>) {
        self.requested_capture = Some(path.into());
    }

    /// Requests one owned capture of the frame presented after this update.
    /// The result is delivered through [`Game::frame_captured`].
    pub fn capture_frame_pixels(&mut self) {
        self.requested_capture_pixels = true;
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }

    pub fn frame_seconds(&self) -> f32 {
        self.frame_seconds
    }

    pub fn diagnostics(&self) -> Diagnostics {
        self.diagnostics
    }

    /// Returns the native coordinate extent used by pointer events.
    pub fn window_extent(&self) -> WindowExtent {
        self.window_extent
    }
}

#[derive(Default)]
struct PendingCaptureRequests {
    path: Option<String>,
    pixels: bool,
}

impl PendingCaptureRequests {
    fn absorb(&mut self, control: &mut EngineControl) {
        if let Some(path) = control.requested_capture.take() {
            self.path = Some(path);
        }
        self.pixels |= control.requested_capture_pixels;
        control.requested_capture_pixels = false;
    }

    fn requested(&self, startup_path: Option<&str>) -> bool {
        self.path.is_some() || self.pixels || startup_path.is_some()
    }

    fn clear(&mut self) {
        self.path = None;
        self.pixels = false;
    }
}

pub struct Engine {
    // GPU resources must be released before the SDL window in `sdl`.
    gpu: Option<gpu::SdlGpuContext>,
    #[cfg(target_os = "emscripten")]
    webgl: Option<crate::webgl::WebGlContext>,
    sdl: sdl::SdlApp,
    input: Input,
    // `frame` normally keeps the authored logical extent. MatchDrawable
    // software apps resize it to the live drawable before update/render.
    frame: Frame,
    logical_frame_extent: (usize, usize),
    graphics_overlay_frame: Frame,
    graphics_overlay_resolution: GraphicsOverlayResolution,
    graphics_overlay_frame_interval: u32,
    graphics_overlay_present_index: u64,
    software_presentation: SoftwarePresentation,
    audio: Audio,
    log: Log,
    #[cfg_attr(target_os = "emscripten", allow(dead_code))]
    target_frame: Option<Duration>,
    fixed_timestep: Option<f32>,
    max_fixed_updates_per_frame: u32,
    fixed_accumulator: f64,
    graphics_backend: GraphicsBackendKind,
    drawable_extent: DrawableExtent,
    window_extent: WindowExtent,
    startup_capture_path: Option<String>,
    pending_capture: PendingCaptureRequests,
}

struct RunClock {
    #[cfg(not(target_os = "emscripten"))]
    last_ticks: u64,
    #[cfg(not(target_os = "emscripten"))]
    perf_freq: f64,
    #[cfg(target_os = "emscripten")]
    last: Instant,
    capture_path: Option<String>,
}

/// Keeps requestAnimationFrame-driven browser builds at the configured
/// presentation rate. Browsers invoke the main-loop callback at the display's
/// refresh rate, which can be far above a game's target FPS and otherwise
/// wastes enough GPU time to make a WebGL tab unresponsive.
#[cfg(any(target_os = "emscripten", test))]
#[derive(Clone, Copy, Debug)]
struct FrameDeadlinePacer {
    target_frame: Option<Duration>,
    next_frame: Option<Instant>,
}

#[cfg(any(target_os = "emscripten", test))]
impl FrameDeadlinePacer {
    fn new(target_frame: Option<Duration>) -> Self {
        Self {
            target_frame,
            next_frame: None,
        }
    }

    fn ready(&mut self, now: Instant) -> bool {
        let Some(target_frame) = self.target_frame else {
            return true;
        };
        let Some(deadline) = self.next_frame else {
            self.next_frame = Some(now + target_frame);
            return true;
        };

        // A small tolerance prevents normal timer jitter from alternating a
        // nominal 60 Hz display between 60 and 30 FPS.
        let tolerance = target_frame.min(Duration::from_millis(1));
        if now + tolerance < deadline {
            return false;
        }

        if now.saturating_duration_since(deadline) >= target_frame.saturating_mul(4) {
            // Do not render a burst of catch-up frames after a suspended tab.
            self.next_frame = Some(now + target_frame);
        } else {
            let mut following = deadline + target_frame;
            while following <= now {
                following += target_frame;
            }
            self.next_frame = Some(following);
        }
        true
    }
}

impl RunClock {
    #[cfg(not(target_os = "emscripten"))]
    fn new(capture_path: Option<String>) -> Self {
        Self {
            last_ticks: 0,
            perf_freq: 0.0,
            capture_path,
        }
    }

    #[cfg(not(target_os = "emscripten"))]
    fn tick(&mut self, sdl: &sdl::SdlApp) -> f32 {
        if self.last_ticks == 0 {
            self.last_ticks = sdl.now_ticks();
            self.perf_freq = sdl.performance_frequency();
            return 0.0;
        }

        let now = sdl.now_ticks();
        let freq = self.perf_freq.max(1.0);
        let dt = (now.saturating_sub(self.last_ticks)) as f64 / freq;
        self.last_ticks = now;
        // Keep enough real elapsed time for the fixed-step accumulator to
        // recover from ordinary stalls. Variable-step games still receive a
        // tighter clamp at their update call site.
        dt.min(0.25) as f32
    }

    #[cfg(target_os = "emscripten")]
    fn new(capture_path: Option<String>) -> Self {
        Self {
            last: Instant::now(),
            capture_path,
        }
    }

    #[cfg(target_os = "emscripten")]
    fn tick(&mut self) -> f32 {
        let frame_start = Instant::now();
        let dt = (frame_start - self.last).as_secs_f32().min(0.25);
        self.last = frame_start;
        dt
    }
}

fn graphics_overlay_extent(
    resolution: GraphicsOverlayResolution,
    backend: GraphicsBackendKind,
    logical_extent: (usize, usize),
    drawable_extent: DrawableExtent,
) -> (usize, usize) {
    if resolution == GraphicsOverlayResolution::Drawable
        && matches!(
            backend,
            GraphicsBackendKind::SdlGpu | GraphicsBackendKind::WebGl
        )
        && !drawable_extent.is_empty()
    {
        (
            drawable_extent.width as usize,
            drawable_extent.height as usize,
        )
    } else {
        logical_extent
    }
}

fn resize_frame_if_needed(frame: &mut Frame, extent: (usize, usize)) {
    if (frame.width(), frame.height()) != extent {
        *frame = Frame::new(extent.0, extent.1);
    }
}

fn presentation_required(
    redraw_requested: bool,
    software_frame_resized: bool,
    graphics_overlay_resized: bool,
    capture_requested: bool,
) -> bool {
    redraw_requested || software_frame_resized || graphics_overlay_resized || capture_requested
}

fn graphics_overlay_update_required(
    present_index: u64,
    frame_interval: u32,
    resized: bool,
    capture_requested: bool,
) -> bool {
    resized || capture_requested || present_index.is_multiple_of(u64::from(frame_interval.max(1)))
}

fn software_frame_extent(
    presentation: SoftwarePresentation,
    _backend: GraphicsBackendKind,
    logical_extent: (usize, usize),
    drawable_extent: DrawableExtent,
) -> (usize, usize) {
    if presentation == SoftwarePresentation::MatchDrawable && !drawable_extent.is_empty() {
        (
            drawable_extent.width as usize,
            drawable_extent.height as usize,
        )
    } else {
        logical_extent
    }
}

fn accumulate_fixed_steps(
    accumulator: &mut f64,
    elapsed: f32,
    fixed_dt: f32,
    max_updates: u32,
) -> u32 {
    if !elapsed.is_finite()
        || elapsed < 0.0
        || !fixed_dt.is_finite()
        || fixed_dt <= 0.0
        || max_updates == 0
    {
        return 0;
    }

    let fixed_dt = fixed_dt as f64;
    let budget = fixed_dt * max_updates as f64;
    *accumulator = (*accumulator + elapsed as f64).min(budget);
    let updates = (((*accumulator / fixed_dt) + f64::EPSILON).floor() as u32).min(max_updates);
    *accumulator = (*accumulator - fixed_dt * updates as f64).max(0.0);
    updates
}

fn fixed_audio_step_seconds(
    accumulator_before: f64,
    accumulator_after: f64,
    elapsed: f32,
    updates: u32,
) -> f32 {
    if updates == 0 || !elapsed.is_finite() || elapsed < 0.0 {
        return 0.0;
    }
    let wall_seconds = (accumulator_before.max(0.0) + elapsed as f64 - accumulator_after.max(0.0))
        .clamp(0.0, 0.25);
    (wall_seconds / updates as f64) as f32
}

#[allow(clippy::too_many_arguments)]
fn update_game_for_presentation<G: Game>(
    game: &mut G,
    input: &mut Input,
    presentation_input: &PresentationInput,
    audio: &mut Audio,
    control: &mut EngineControl,
    elapsed: f32,
    fixed_timestep: Option<f32>,
    max_fixed_updates_per_frame: u32,
    fixed_accumulator: &mut f64,
) -> u32 {
    game.update_frame_with_input(input, presentation_input, control);
    if control.quit {
        return 0;
    }

    if let Some(fixed_dt) = fixed_timestep {
        let max_updates = max_fixed_updates_per_frame.max(1);
        let accumulator_before = *fixed_accumulator;
        let updates = accumulate_fixed_steps(fixed_accumulator, elapsed, fixed_dt, max_updates);
        let audio_step_seconds =
            fixed_audio_step_seconds(accumulator_before, *fixed_accumulator, elapsed, updates);
        let mut completed = 0;
        for _ in 0..updates {
            if control.quit {
                break;
            }
            audio.begin_update(audio_step_seconds);
            game.update(input, audio, control, fixed_dt);
            completed += 1;
            // Edge-triggered input and relative mouse/wheel motion belong
            // only to the first catch-up tick. Held state remains visible.
            input.consume_transient();
        }
        completed
    } else {
        let dt = elapsed.min(0.05);
        audio.begin_update(dt);
        game.update(input, audio, control, dt);
        1
    }
}

#[cfg(target_os = "emscripten")]
struct BrowserRunLoop<G: Game> {
    engine: Engine,
    game: G,
    clock: RunClock,
    pacer: FrameDeadlinePacer,
}

#[cfg(target_os = "emscripten")]
unsafe extern "C" {
    fn emscripten_cancel_main_loop();
    fn emscripten_set_main_loop_arg(
        func: extern "C" fn(*mut c_void),
        arg: *mut c_void,
        fps: i32,
        simulate_infinite_loop: i32,
    );
}

impl Engine {
    pub fn new(
        title: &str,
        width: usize,
        height: usize,
        scale: i32,
        fullscreen: bool,
    ) -> Result<Self, String> {
        let mut config = EngineConfig::new(title, width, height);
        config.scale = scale;
        config.fullscreen = fullscreen;
        Self::from_config(config)
    }

    pub fn from_config(config: EngineConfig) -> Result<Self, String> {
        #[cfg(not(target_os = "emscripten"))]
        if config.graphics_backend == GraphicsBackendKind::WebGl {
            return Err(
                "the WebGl backend is available only for Emscripten browser builds".to_string(),
            );
        }
        let mut log = Log::new(config.log_path.as_deref());
        log.info(&format!(
            "starting SDL title='{}' size={}x{} scale={} fullscreen={} window_decorations={} software_presentation={:?} high_pixel_density={} overlay_resolution={:?} overlay_frame_interval={} native_multisampling={:?} capture_mouse={} relative_mouse_system_scale={} android_background_updates={} audio_enabled={}",
            config.title,
            config.width,
            config.height,
            config.scale,
            config.fullscreen,
            config.window_decorations,
            config.software_presentation,
            config.high_pixel_density,
            config.graphics_overlay_resolution,
            config.graphics_overlay_frame_interval.max(1),
            config.native_multisampling,
            config.capture_mouse,
            config.relative_mouse_system_scale,
            config.android_background_updates,
            config.audio_enabled,
        ));
        let window_backend = match config.graphics_backend {
            GraphicsBackendKind::Software => GraphicsBackendKind::Software,
            GraphicsBackendKind::WebGl => GraphicsBackendKind::WebGl,
            GraphicsBackendKind::Auto | GraphicsBackendKind::SdlGpu => GraphicsBackendKind::SdlGpu,
        };
        let mut sdl = match sdl::SdlApp::new(
            &config.title,
            config.width as i32,
            config.height as i32,
            config.scale,
            config.fullscreen,
            config.window_decorations,
            config.software_presentation,
            config.high_pixel_density,
            config.capture_mouse,
            config.relative_mouse_system_scale,
            config.android_background_updates,
            config.audio_enabled,
            window_backend,
            config.native_multisampling,
        ) {
            Ok(sdl) => sdl,
            Err(err) => {
                log.warn(&format!("SDL initialization failed: {err}"));
                return Err(err);
            }
        };
        #[cfg(target_os = "android")]
        crate::platform::initialize_android_context()?;
        #[cfg(not(target_os = "emscripten"))]
        {
            let (sdl_major, sdl_minor, sdl_micro) = sdl.runtime_version();
            log.info(&format!(
                "SDL runtime version={sdl_major}.{sdl_minor}.{sdl_micro}"
            ));
        }
        let sample_rate = sdl.audio_sample_rate();
        #[cfg(target_os = "emscripten")]
        let mut webgl = None;
        let (gpu, graphics_backend) = match config.graphics_backend {
            GraphicsBackendKind::Software => (None, GraphicsBackendKind::Software),
            GraphicsBackendKind::Auto => {
                match gpu::SdlGpuContext::new(
                    sdl.raw_window(),
                    config.texture_anisotropy,
                    config.native_multisampling,
                ) {
                    Ok(gpu) => {
                        log.info(&format!(
                            "SDL GPU initialized backend='{}' shaders={:?} multisampling={:?} present={:?}",
                            gpu.adapter_info().backend,
                            gpu.adapter_info().shader_formats,
                            gpu.adapter_info().multisampling,
                            gpu.adapter_info().present_mode,
                        ));
                        (Some(gpu), GraphicsBackendKind::SdlGpu)
                    }
                    Err(err) => {
                        log.warn(&format!(
                            "SDL GPU initialization failed; falling back to software: {err}"
                        ));
                        sdl.enable_software_presenter(
                            config.height as i32,
                            config.software_presentation,
                        )?;
                        (None, GraphicsBackendKind::Software)
                    }
                }
            }
            GraphicsBackendKind::SdlGpu => {
                let gpu = gpu::SdlGpuContext::new(
                    sdl.raw_window(),
                    config.texture_anisotropy,
                    config.native_multisampling,
                )?;
                log.info(&format!(
                    "SDL GPU initialized backend='{}' shaders={:?} multisampling={:?} present={:?}",
                    gpu.adapter_info().backend,
                    gpu.adapter_info().shader_formats,
                    gpu.adapter_info().multisampling,
                    gpu.adapter_info().present_mode,
                ));
                (Some(gpu), GraphicsBackendKind::SdlGpu)
            }
            GraphicsBackendKind::WebGl => {
                #[cfg(target_os = "emscripten")]
                {
                    let context = crate::webgl::WebGlContext::new(&sdl, config.texture_anisotropy)?;
                    log.info("WebGL 2 initialized with instanced PBR scene rendering");
                    webgl = Some(context);
                    (None, GraphicsBackendKind::WebGl)
                }
                #[cfg(not(target_os = "emscripten"))]
                unreachable!("native WebGl requests are rejected before SDL initialization")
            }
        };
        let target_frame = config
            .target_fps
            .filter(|fps| *fps > 0)
            .map(|fps| Duration::from_secs_f32(1.0 / fps as f32));
        let fixed_timestep = config
            .fixed_timestep
            .filter(|dt| dt.is_finite() && *dt > 0.0);
        let (window_width, window_height) = sdl.window_extent()?;
        let (drawable_width, drawable_height) = sdl.drawable_extent()?;
        #[cfg(target_os = "emscripten")]
        if config.software_presentation == SoftwarePresentation::MatchDrawable
            && graphics_backend == GraphicsBackendKind::Software
        {
            sdl.sync_browser_drawable_extent(drawable_width, drawable_height)?;
        }
        log.info(&format!(
            "native window extent={}x{} drawable extent={}x{}",
            window_width, window_height, drawable_width, drawable_height
        ));
        let logical_frame_extent = (config.width, config.height);
        let drawable_extent = DrawableExtent::new(drawable_width, drawable_height);
        let window_extent = WindowExtent::new(window_width, window_height);
        let graphics_overlay_extent = graphics_overlay_extent(
            config.graphics_overlay_resolution,
            graphics_backend,
            logical_frame_extent,
            drawable_extent,
        );
        let software_frame_extent = software_frame_extent(
            config.software_presentation,
            graphics_backend,
            logical_frame_extent,
            drawable_extent,
        );
        let mut engine = Self {
            gpu,
            #[cfg(target_os = "emscripten")]
            webgl,
            sdl,
            input: Input::default(),
            frame: Frame::new(software_frame_extent.0, software_frame_extent.1),
            logical_frame_extent,
            graphics_overlay_frame: Frame::new(
                graphics_overlay_extent.0,
                graphics_overlay_extent.1,
            ),
            graphics_overlay_resolution: config.graphics_overlay_resolution,
            graphics_overlay_frame_interval: config.graphics_overlay_frame_interval.max(1),
            graphics_overlay_present_index: 0,
            software_presentation: config.software_presentation,
            audio: Audio::new(sample_rate, config.audio_volume),
            log,
            target_frame,
            fixed_timestep,
            max_fixed_updates_per_frame: config.max_fixed_updates_per_frame.max(1),
            fixed_accumulator: 0.0,
            graphics_backend,
            drawable_extent,
            window_extent,
            startup_capture_path: config.startup_capture_path,
            pending_capture: PendingCaptureRequests::default(),
        };
        engine.log.info("engine initialized");
        engine.log.info(if config.audio_enabled {
            "audio initialized"
        } else {
            "built-in audio disabled"
        });
        Ok(engine)
    }

    pub fn set_audio_volume(&mut self, volume: f32) {
        self.audio.set_volume(volume);
    }

    pub fn run<G: Game>(&mut self, game: &mut G) -> Result<(), String> {
        let mut clock = RunClock::new(self.startup_capture_path.take());
        let frame_diagnostics = std::env::var_os("LANTERN_FRAME_DIAGNOSTICS").is_some();
        let mut diagnostic_start = Instant::now();
        let mut diagnostic_frames = 0_u64;
        while !self.input.quit {
            self.run_frame(game, &mut clock)?;
            if frame_diagnostics {
                diagnostic_frames += 1;
                let elapsed = diagnostic_start.elapsed();
                if elapsed >= Duration::from_secs(5) {
                    self.log.info(&format!(
                        "frame diagnostics elapsed_s={:.3} frames={} average_fps={:.2} average_frame_ms={:.3} drawable={}x{} backend={:?}",
                        elapsed.as_secs_f64(),
                        diagnostic_frames,
                        diagnostic_frames as f64 / elapsed.as_secs_f64(),
                        elapsed.as_secs_f64() * 1_000.0 / diagnostic_frames as f64,
                        self.drawable_extent.width,
                        self.drawable_extent.height,
                        self.graphics_backend,
                    ));
                    diagnostic_start = Instant::now();
                    diagnostic_frames = 0;
                }
            }
        }
        Ok(())
    }

    fn run_frame<G: Game>(&mut self, game: &mut G, clock: &mut RunClock) -> Result<(), String> {
        // SDL's nonblocking Android pause mode lets media/network state keep
        // advancing with the display off. Ten updates per second are ample
        // for queue transitions and receiver health while avoiding a hidden
        // full-rate render loop.
        #[cfg(target_os = "android")]
        if self.sdl.backgrounded() {
            std::thread::sleep(Duration::from_millis(100));
        }
        #[cfg(not(target_os = "emscripten"))]
        if !game.redraw_requested() {
            self.sdl.wait_for_event_timeout(
                self.target_frame
                    .unwrap_or_else(|| Duration::from_millis(16)),
            );
        }
        // Variable-step input is frame-scoped. Fixed-step input remains
        // pending across presentation frames until a simulation tick consumes
        // it, preventing clicks and key presses from disappearing when the
        // render loop temporarily runs faster than the simulation.
        if self.fixed_timestep.is_none() {
            self.input.begin_frame();
        }
        let mut presentation_input = self.sdl.poll(&mut self.input);

        #[cfg(not(target_os = "emscripten"))]
        let frame_start = self.sdl.now_ticks();
        #[cfg(not(target_os = "emscripten"))]
        let dt = clock.tick(&self.sdl);
        #[cfg(target_os = "emscripten")]
        let dt = clock.tick();
        presentation_input.frame_seconds = dt;
        if let Ok((drawable_width, drawable_height)) = self.sdl.drawable_extent() {
            #[cfg(target_os = "emscripten")]
            let (mut width, mut height) = (drawable_width, drawable_height);
            #[cfg(not(target_os = "emscripten"))]
            let (width, height) = (drawable_width, drawable_height);
            #[cfg(target_os = "emscripten")]
            if self.graphics_backend == GraphicsBackendKind::WebGl {
                if !browser_drawable_extent_safe(width, height) {
                    return Err(format!(
                        "browser drawable {width}x{height} exceeds the {MAX_BROWSER_DRAWABLE_EDGE}px safety limit"
                    ));
                }
                // JavaScript owns WebGL backing pixels. Record its bounded
                // extent for SDL input/window bookkeeping, but never pass
                // physical pixels to SDL_SetWindowSize: Firefox interprets
                // those as CSS coordinates and reapplies device scale.
                self.sdl.observe_browser_drawable_extent(width, height)?;
            }
            #[cfg(target_os = "emscripten")]
            if self.software_presentation == SoftwarePresentation::MatchDrawable
                && self.graphics_backend == GraphicsBackendKind::Software
            {
                self.sdl.sync_browser_drawable_extent(width, height)?;
            }
            #[cfg(target_os = "emscripten")]
            if self.software_presentation != SoftwarePresentation::MatchDrawable
                && self.graphics_backend == GraphicsBackendKind::Software
                && (width as usize, height as usize) != self.logical_frame_extent
            {
                let logical_width = u32::try_from(self.logical_frame_extent.0)
                    .map_err(|_| "logical software width exceeds browser limits".to_string())?;
                let logical_height = u32::try_from(self.logical_frame_extent.1)
                    .map_err(|_| "logical software height exceeds browser limits".to_string())?;
                self.sdl.enforce_browser_software_extent(
                    logical_width,
                    logical_height,
                    self.software_presentation,
                )?;
                (width, height) = (logical_width, logical_height);
            }
            self.drawable_extent = DrawableExtent::new(width, height);
        }
        if let Ok((width, height)) = self.sdl.window_extent() {
            self.window_extent = WindowExtent::new(width, height);
        }
        let software_frame_extent = software_frame_extent(
            self.software_presentation,
            self.graphics_backend,
            self.logical_frame_extent,
            self.drawable_extent,
        );
        let software_frame_resized =
            (self.frame.width(), self.frame.height()) != software_frame_extent;
        resize_frame_if_needed(&mut self.frame, software_frame_extent);

        let mut control = EngineControl::new(Diagnostics {
            frame_seconds: dt,
            audio_sample_rate: self.audio.sample_rate(),
            fullscreen: self.sdl.fullscreen(),
            mouse_captured: self.sdl.mouse_captured(),
            graphics_backend: self.graphics_backend,
            drawable_extent: self.drawable_extent,
        })
        .with_window_extent(self.window_extent)
        .with_window_state(WindowState {
            fullscreen: self.sdl.fullscreen(),
            maximized: self.sdl.maximized(),
            minimized: self.sdl.minimized(),
        });
        update_game_for_presentation(
            game,
            &mut self.input,
            &presentation_input,
            &mut self.audio,
            &mut control,
            dt,
            self.fixed_timestep,
            self.max_fixed_updates_per_frame,
            &mut self.fixed_accumulator,
        );
        // An unavailable/minimized swapchain can skip presentation after the
        // game requested a one-shot capture. Retain it until an image is
        // actually rendered instead of silently dropping the request.
        self.pending_capture.absorb(&mut control);
        if let Some(fullscreen) = control.requested_fullscreen {
            if let Err(err) = self.sdl.set_fullscreen(fullscreen) {
                self.log.warn(&format!("fullscreen change failed: {err}"));
                return Err(err);
            }
            self.log.info(if fullscreen {
                "fullscreen enabled"
            } else {
                "fullscreen disabled"
            });
        }
        if let Some(maximized) = control.requested_maximized {
            if let Err(err) = self.sdl.set_maximized(maximized) {
                self.log
                    .warn(&format!("window maximize change failed: {err}"));
                return Err(err);
            }
            self.log.info(if maximized {
                "window maximized"
            } else {
                "window restored"
            });
        }
        if control.requested_minimize {
            if let Err(err) = self.sdl.minimize() {
                self.log.warn(&format!("window minimize failed: {err}"));
                return Err(err);
            }
            self.log.info("window minimized");
        }
        if let Some(captured) = control.requested_mouse_capture
            && captured != self.sdl.mouse_captured()
        {
            if let Err(err) = self.sdl.set_mouse_capture(captured) {
                self.log
                    .warn(&format!("mouse capture change failed: {err}"));
                return Err(err);
            }
            // Motion sampled in the old cursor mode must never become the
            // first relative-camera delta after a capture transition.
            self.input.consume_mouse_motion();
            self.log.info(if captured {
                "mouse captured"
            } else {
                "mouse released"
            });
        }
        if let Some(cursor) = control.requested_system_cursor
            && let Err(err) = self.sdl.set_system_cursor(cursor)
        {
            // A compositor can decline an optional cursor shape even while the
            // window remains usable. Keep the application alive with its last
            // valid cursor and retain the diagnostic for platform QA.
            self.log
                .warn(&format!("system cursor change failed: {err}"));
        }
        if let Some(active) = control.requested_text_input
            && let Err(err) = self.sdl.set_text_input(active)
        {
            self.log.warn(&format!("text input change failed: {err}"));
            return Err(err);
        }
        if let Some(text) = control.requested_clipboard_text.as_deref()
            && let Err(err) = self.sdl.set_clipboard_text(text)
        {
            self.log.warn(&format!("clipboard update failed: {err}"));
        }
        if control.quit {
            self.input.quit = true;
        }
        if let Some(volume) = control.requested_audio_volume {
            self.audio.set_volume(volume);
        }
        if let Some(rumble) = control.requested_gamepad_rumble {
            let _ = self.sdl.rumble_gamepad(
                rumble.low_frequency,
                rumble.high_frequency,
                rumble.duration_ms,
            );
        }
        if let Err(err) = self.sdl.queue_audio(self.audio.drain()) {
            self.log.warn(&format!("audio queue failed: {err}"));
            return Err(err);
        }
        self.audio.clear_queue();
        let capture_requested = self
            .pending_capture
            .requested(clock.capture_path.as_deref());
        #[cfg(target_os = "android")]
        if self.sdl.backgrounded() && !capture_requested {
            return Ok(());
        }
        let graphics_overlay_extent = graphics_overlay_extent(
            self.graphics_overlay_resolution,
            self.graphics_backend,
            (self.frame.width(), self.frame.height()),
            self.drawable_extent,
        );
        let graphics_overlay_resized = (
            self.graphics_overlay_frame.width(),
            self.graphics_overlay_frame.height(),
        ) != graphics_overlay_extent;
        resize_frame_if_needed(&mut self.graphics_overlay_frame, graphics_overlay_extent);
        let should_present = presentation_required(
            game.redraw_requested(),
            software_frame_resized,
            graphics_overlay_resized,
            capture_requested,
        );
        if !should_present {
            return Ok(());
        }
        let update_graphics_overlay = graphics_overlay_update_required(
            self.graphics_overlay_present_index,
            self.graphics_overlay_frame_interval,
            graphics_overlay_resized,
            capture_requested,
        );
        self.graphics_overlay_present_index = self.graphics_overlay_present_index.wrapping_add(1);

        if let Some(gpu) = &mut self.gpu {
            // Maintenance intentionally precedes swapchain acquisition. A
            // minimized window must not extend a former interior camera's
            // CPU/GPU resource lifetime.
            let acquired = prepare_native_presentation(game, gpu)?;
            // A minimized or otherwise unavailable window has no drawable.
            // Skip this render and retry after a short yield while continuing
            // to poll and simulate on subsequent iterations.
            if !acquired {
                #[cfg(not(target_os = "emscripten"))]
                if !self.input.quit {
                    std::thread::sleep(Duration::from_millis(1));
                }
                return Ok(());
            }
        }

        let mut rendered_software = false;
        let mut rendered_native_scene = false;
        let mut captured_frame = None;
        #[cfg(target_os = "emscripten")]
        let rendered_webgl = if let Some(webgl) = &mut self.webgl {
            if update_graphics_overlay {
                self.graphics_overlay_frame.clear_transparent();
                game.render_graphics_overlay(&mut self.graphics_overlay_frame);
            }
            if let Some(submission) = game.graphics_submission()? {
                if !submission.render_textures().is_empty() {
                    return Err(
                        "WebGL 2 does not yet support GraphicsRenderTexture submissions"
                            .to_string(),
                    );
                }
                rendered_native_scene = true;
                captured_frame = webgl.present_scene_with_overlay_capture(
                    submission.packet(),
                    submission.resources(),
                    &self.graphics_overlay_frame,
                    self.drawable_extent.width,
                    self.drawable_extent.height,
                    update_graphics_overlay,
                    capture_requested,
                )?;
            } else {
                game.render(&mut self.frame);
                rendered_software = true;
                captured_frame = webgl.present_frame_capture(
                    &self.frame,
                    self.drawable_extent.width,
                    self.drawable_extent.height,
                    capture_requested,
                )?;
            }
            self.sdl.swap_webgl()?;
            true
        } else {
            false
        };
        #[cfg(not(target_os = "emscripten"))]
        let rendered_webgl = false;

        if rendered_webgl {
            // The WebGL path already presented above.
        } else if let Some(gpu) = &mut self.gpu {
            // Build the owned CPU overlay before borrowing game resources for
            // the native submission. This ordering keeps the API safe for
            // games that store their GraphicsResources internally.
            if update_graphics_overlay {
                self.graphics_overlay_frame.clear_transparent();
                game.render_graphics_overlay(&mut self.graphics_overlay_frame);
            }
            if let Some(submission) = game.graphics_submission()? {
                rendered_native_scene = true;
                captured_frame = gpu.present_scene_with_overlay_capture(
                    submission.packet(),
                    submission.resources(),
                    submission.render_textures(),
                    &self.graphics_overlay_frame,
                    capture_requested,
                )?;
            } else {
                game.render(&mut self.frame);
                rendered_software = true;
                gpu.present_frame(&self.frame)?;
            }
        } else {
            game.render(&mut self.frame);
            rendered_software = true;
            if let Err(err) = self.sdl.present(&self.frame) {
                self.log.warn(&format!("present failed: {err}"));
                return Err(err);
            }
        }
        if capture_requested && rendered_native_scene && captured_frame.is_none() {
            return Err(
                "native frame capture was requested but the swapchain has no drawable texture"
                    .to_string(),
            );
        }
        for path in [
            self.pending_capture.path.as_deref(),
            clock.capture_path.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if rendered_software {
                self.frame.write_ppm(path)?;
            } else if let Some(capture) = captured_frame.as_ref() {
                capture.write_ppm(path).map_err(|err| err.to_string())?;
            }
        }
        if self.pending_capture.pixels {
            let capture = captured_frame
                .take()
                .unwrap_or_else(|| FrameCapture::from_frame(&self.frame));
            game.frame_captured(capture);
        }
        self.pending_capture.clear();
        if clock.capture_path.is_some() {
            self.input.quit = true;
        }

        #[cfg(not(target_os = "emscripten"))]
        if game.redraw_requested() {
            self.pace_frame(frame_start);
        }

        Ok(())
    }

    #[cfg(not(target_os = "emscripten"))]
    fn pace_frame(&self, frame_start: u64) {
        let Some(target_frame) = self.target_frame else {
            return;
        };
        let elapsed_ticks = self.sdl.now_ticks().saturating_sub(frame_start);
        let perf_freq = self.sdl.performance_frequency().max(1.0);
        let elapsed = Duration::from_secs_f64(elapsed_ticks as f64 / perf_freq);
        if elapsed < target_frame {
            std::thread::sleep(target_frame - elapsed);
        }
    }

    /// Returns the graphics implementation chosen during initialization.
    pub fn graphics_backend(&self) -> GraphicsBackendKind {
        self.graphics_backend
    }

    /// Reports the active hardware adapter without exposing SDL GPU handles.
    pub fn gpu_adapter_info(&self) -> Option<&GpuAdapterInfo> {
        self.gpu.as_ref().map(gpu::SdlGpuContext::adapter_info)
    }

    /// Queries the native drawable's current physical pixel extent.
    pub fn drawable_extent(&self) -> Result<DrawableExtent, String> {
        let (width, height) = self.sdl.drawable_extent()?;
        Ok(DrawableExtent::new(width, height))
    }

    /// Queries the window-coordinate extent used by native pointer events.
    pub fn window_extent(&self) -> Result<WindowExtent, String> {
        let (width, height) = self.sdl.window_extent()?;
        Ok(WindowExtent::new(width, height))
    }

    /// Sets the smallest resizable desktop-window extent accepted by SDL.
    pub fn set_minimum_window_extent(&mut self, width: u32, height: u32) -> Result<(), String> {
        self.sdl.set_minimum_window_extent(width, height)
    }

    /// Assigns a draggable logical-window region and invisible resize border
    /// for an application that draws its own desktop title bar.
    #[cfg(not(target_os = "emscripten"))]
    pub fn set_window_drag_region(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        resize_border: u32,
    ) -> Result<(), String> {
        self.sdl
            .set_window_drag_region(x, y, width, height, resize_border)
    }

    /// Sets the native desktop application icon from tightly packed RGBA8 pixels.
    #[cfg(not(target_os = "emscripten"))]
    pub fn set_window_icon_rgba(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), String> {
        self.sdl.set_window_icon_rgba(width, height, pixels)
    }

    #[cfg(target_os = "emscripten")]
    pub fn run_browser<G: Game + 'static>(mut self, game: G) -> Result<(), String> {
        let startup_capture_path = self.startup_capture_path.take();
        let pacer = FrameDeadlinePacer::new(self.target_frame);
        let state = Box::new(BrowserRunLoop {
            engine: self,
            game,
            clock: RunClock::new(startup_capture_path),
            pacer,
        });
        let ptr = Box::into_raw(state).cast::<c_void>();
        unsafe {
            emscripten_set_main_loop_arg(browser_tick::<G>, ptr, 0, 0);
        }
        Ok(())
    }
}

trait NativePresentationBackend {
    fn maintain_graphics(&mut self, maintenance: GraphicsMaintenance<'_>);
    fn begin_present_frame(&mut self) -> Result<bool, String>;
}

impl NativePresentationBackend for gpu::SdlGpuContext {
    fn maintain_graphics(&mut self, maintenance: GraphicsMaintenance<'_>) {
        gpu::SdlGpuContext::maintain_graphics(self, maintenance);
    }

    fn begin_present_frame(&mut self) -> Result<bool, String> {
        gpu::SdlGpuContext::begin_present_frame(self)
    }
}

fn prepare_native_presentation<G: Game>(
    game: &mut G,
    backend: &mut impl NativePresentationBackend,
) -> Result<bool, String> {
    if let Some(maintenance) = game.graphics_maintenance()? {
        backend.maintain_graphics(maintenance);
    }
    backend.begin_present_frame()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::{
        Audio, Color, EngineControl, Frame, Game, GraphicsBackendKind, GraphicsMaterial,
        GraphicsOverlayResolution, GraphicsResources, Input, Mat4, Mesh, PresentationInput,
        SceneEncoder, SceneShadow, ShadowMapSettings, SoftwarePresentation, TextureAsset,
    };

    use super::{
        DrawableExtent, FrameDeadlinePacer, GamepadRumble, GraphicsLifecycle, GraphicsMaintenance,
        GraphicsRenderTexture, GraphicsSubmission, GraphicsSubmissionError,
        NativePresentationBackend, PendingCaptureRequests, RunClock, SystemCursor, WindowExtent,
        WindowState, accumulate_fixed_steps, browser_drawable_extent_safe,
        fixed_audio_step_seconds, graphics_overlay_extent, graphics_overlay_update_required,
        prepare_native_presentation, presentation_required, resize_frame_if_needed,
        software_frame_extent, update_game_for_presentation,
    };

    struct SoftwareOnlyGame;

    impl Game for SoftwareOnlyGame {
        fn update(
            &mut self,
            _input: &Input,
            _audio: &mut Audio,
            _control: &mut EngineControl,
            _dt: f32,
        ) {
        }

        fn render(&mut self, frame: &mut Frame) {
            frame.clear(Color::rgb(23, 47, 89));
        }
    }

    struct MaintenanceGame {
        resources: GraphicsResources,
        maintenance_calls: usize,
    }

    impl MaintenanceGame {
        fn new() -> Self {
            Self {
                resources: GraphicsResources::new(),
                maintenance_calls: 0,
            }
        }
    }

    impl Game for MaintenanceGame {
        fn update(
            &mut self,
            _input: &Input,
            _audio: &mut Audio,
            _control: &mut EngineControl,
            _dt: f32,
        ) {
        }

        fn render(&mut self, _frame: &mut Frame) {}

        fn graphics_maintenance(&mut self) -> Result<Option<GraphicsMaintenance<'_>>, String> {
            self.maintenance_calls += 1;
            Ok(Some(GraphicsMaintenance::auxiliary_targets_inactive(
                &self.resources,
            )))
        }
    }

    #[derive(Default)]
    struct StarvedPresentationBackend {
        events: Vec<&'static str>,
        maintained_domain: Option<u64>,
        maintained_lifecycle: Option<GraphicsLifecycle>,
    }

    impl NativePresentationBackend for StarvedPresentationBackend {
        fn maintain_graphics(&mut self, maintenance: GraphicsMaintenance<'_>) {
            self.events.push("maintenance");
            self.maintained_domain = Some(maintenance.resources().domain());
            self.maintained_lifecycle = Some(maintenance.lifecycle());
        }

        fn begin_present_frame(&mut self) -> Result<bool, String> {
            self.events.push("acquire");
            Ok(false)
        }
    }

    #[derive(Default)]
    struct PresentationLookGame {
        yaw: f32,
        presented_yaw: Vec<f32>,
        held_right_frames: u32,
        fixed_updates: u32,
        fixed_mouse_total: f32,
    }

    impl Game for PresentationLookGame {
        fn update_frame_with_input(
            &mut self,
            input: &Input,
            presentation_input: &PresentationInput,
            _control: &mut EngineControl,
        ) {
            self.yaw += presentation_input.mouse_dx;
            self.presented_yaw.push(self.yaw);
            self.held_right_frames += u32::from(input.down(crate::Key::Right));
        }

        fn update(
            &mut self,
            input: &Input,
            _audio: &mut Audio,
            _control: &mut EngineControl,
            _dt: f32,
        ) {
            self.fixed_updates += 1;
            self.fixed_mouse_total += input.mouse_dx;
        }

        fn render(&mut self, _frame: &mut Frame) {}
    }

    #[test]
    fn software_game_render_contract_remains_complete_and_overlay_is_optional() {
        let mut game = SoftwareOnlyGame;
        let mut frame = Frame::new(2, 1);
        frame.clear_transparent();
        game.render_graphics_overlay(&mut frame);
        assert_eq!(frame.pixels(), &[0, 0]);

        game.render(&mut frame);
        assert_eq!(frame.pixels(), &[Color::rgb(23, 47, 89).argb(); 2]);
    }

    #[test]
    fn graphics_maintenance_dispatches_before_an_unavailable_acquire() {
        let mut game = MaintenanceGame::new();
        let expected_domain = game.resources.domain();
        let mut backend = StarvedPresentationBackend::default();

        let acquired = prepare_native_presentation(&mut game, &mut backend).unwrap();

        assert!(!acquired);
        assert_eq!(game.maintenance_calls, 1);
        assert_eq!(backend.events, ["maintenance", "acquire"]);
        assert_eq!(backend.maintained_domain, Some(expected_domain));
        assert_eq!(
            backend.maintained_lifecycle,
            Some(GraphicsLifecycle::AuxiliaryTargetsInactive)
        );
    }

    #[test]
    fn graphics_maintenance_constructors_preserve_registry_and_scope() {
        let resources = GraphicsResources::new();
        let auxiliary = GraphicsMaintenance::auxiliary_targets_inactive(&resources);
        let inactive = GraphicsMaintenance::native_scene_inactive(&resources);

        assert_eq!(auxiliary.resources().domain(), resources.domain());
        assert_eq!(
            auxiliary.lifecycle(),
            GraphicsLifecycle::AuxiliaryTargetsInactive
        );
        assert_eq!(inactive.resources().domain(), resources.domain());
        assert_eq!(inactive.lifecycle(), GraphicsLifecycle::NativeSceneInactive);
    }

    #[test]
    fn pixel_capture_request_is_explicit_and_one_shot_per_control_frame() {
        let mut control = EngineControl::new(Default::default());
        assert!(!control.requested_capture_pixels);

        control.capture_frame_pixels();

        assert!(control.requested_capture_pixels);
        assert!(control.requested_capture.is_none());
    }

    #[test]
    fn text_input_request_tracks_the_latest_focus_state() {
        let mut control = EngineControl::new(Default::default());
        assert_eq!(control.requested_text_input, None);

        control.set_text_input(true);
        assert_eq!(control.requested_text_input, Some(true));

        control.set_text_input(false);
        assert_eq!(control.requested_text_input, Some(false));
    }

    #[test]
    fn system_cursor_request_tracks_the_latest_interaction_state() {
        let mut control = EngineControl::new(Default::default());
        assert_eq!(control.requested_system_cursor, None);

        control.set_system_cursor(SystemCursor::ResizeHorizontal);
        assert_eq!(
            control.requested_system_cursor,
            Some(SystemCursor::ResizeHorizontal)
        );

        control.set_system_cursor(SystemCursor::Text);
        assert_eq!(control.requested_system_cursor, Some(SystemCursor::Text));
    }

    #[test]
    fn clipboard_request_retains_owned_utf8_text() {
        let mut control = EngineControl::new(Default::default());
        assert!(control.requested_clipboard_text.is_none());

        control.set_clipboard_text("selected moon 🌙");

        assert_eq!(
            control.requested_clipboard_text.as_deref(),
            Some("selected moon 🌙")
        );
    }

    #[test]
    fn gamepad_rumble_requests_are_clamped_and_merged() {
        let mut control = EngineControl::new(Default::default());
        control.rumble_gamepad(-0.5, 0.8, Duration::from_millis(45));
        control.rumble_gamepad(0.6, 1.7, Duration::from_millis(80));

        assert_eq!(
            control.requested_gamepad_rumble,
            Some(GamepadRumble {
                low_frequency: 0.6,
                high_frequency: 1.0,
                duration_ms: 80,
            })
        );
    }

    #[test]
    fn capture_requests_survive_a_skipped_gpu_presentation() {
        let mut pending = PendingCaptureRequests::default();
        let mut requested = EngineControl::new(Default::default());
        requested.capture_frame("target/qa/deferred.ppm");
        requested.capture_frame_pixels();

        pending.absorb(&mut requested);
        assert!(pending.requested(None));
        assert_eq!(pending.path.as_deref(), Some("target/qa/deferred.ppm"));
        assert!(pending.pixels);

        // Absorbing a later update with no capture request models an
        // unavailable swapchain retry and must not discard the pending work.
        let mut retry = EngineControl::new(Default::default());
        pending.absorb(&mut retry);
        assert!(pending.requested(None));
        assert_eq!(pending.path.as_deref(), Some("target/qa/deferred.ppm"));
        assert!(pending.pixels);

        pending.clear();
        assert!(!pending.requested(None));
    }

    #[test]
    fn run_clock_uses_only_the_capture_path_supplied_by_the_application() {
        let clock = RunClock::new(Some("target/qa/startup.ppm".to_string()));

        assert_eq!(clock.capture_path.as_deref(), Some("target/qa/startup.ppm"));
        assert!(RunClock::new(None).capture_path.is_none());
    }

    #[test]
    fn drawable_extent_reports_pixels_and_safe_aspect_ratio() {
        let extent = DrawableExtent::new(2560, 1440);
        assert_eq!(extent.width, 2560);
        assert_eq!(extent.height, 1440);
        assert!(!extent.is_empty());
        assert_eq!(extent.aspect_ratio(), Some(16.0 / 9.0));

        assert!(DrawableExtent::new(1280, 0).is_empty());
        assert_eq!(DrawableExtent::new(1280, 0).aspect_ratio(), None);
    }

    #[test]
    fn browser_drawable_extent_rejects_runaway_backing_stores() {
        assert!(browser_drawable_extent_safe(1_366, 768));
        assert!(browser_drawable_extent_safe(7_680, 4_320));
        assert!(!browser_drawable_extent_safe(0, 768));
        assert!(!browser_drawable_extent_safe(8_193, 4_320));
        assert!(!browser_drawable_extent_safe(u32::MAX, u32::MAX));
    }

    #[test]
    fn window_extent_reports_pointer_coordinates_and_safe_aspect_ratio() {
        let extent = WindowExtent::new(1_000, 625);
        assert_eq!(extent.width, 1_000);
        assert_eq!(extent.height, 625);
        assert!(!extent.is_empty());
        assert_eq!(extent.aspect_ratio(), Some(1.6));

        assert!(WindowExtent::new(1_000, 0).is_empty());
        assert_eq!(WindowExtent::new(1_000, 0).aspect_ratio(), None);

        let control = EngineControl::new(Default::default()).with_window_extent(extent);
        assert_eq!(control.window_extent(), extent);
    }

    #[test]
    fn window_controls_track_maximize_restore_and_minimize_requests() {
        let mut control = EngineControl::new(Default::default()).with_window_state(WindowState {
            fullscreen: false,
            maximized: true,
            minimized: false,
        });

        control.toggle_maximized();
        assert_eq!(control.requested_maximized, Some(false));
        assert!(!control.window_state().maximized);

        control.minimize_window();
        assert!(control.requested_minimize);
        assert!(control.window_state().minimized);
    }

    #[test]
    fn graphics_overlay_defaults_to_logical_extent() {
        let extent = graphics_overlay_extent(
            GraphicsOverlayResolution::Logical,
            GraphicsBackendKind::SdlGpu,
            (640, 360),
            DrawableExtent::new(1280, 720),
        );

        assert_eq!(extent, (640, 360));
    }

    #[test]
    fn drawable_overlay_tracks_physical_gpu_extent_only() {
        let physical = graphics_overlay_extent(
            GraphicsOverlayResolution::Drawable,
            GraphicsBackendKind::SdlGpu,
            (640, 360),
            DrawableExtent::new(1280, 720),
        );
        let software = graphics_overlay_extent(
            GraphicsOverlayResolution::Drawable,
            GraphicsBackendKind::Software,
            (640, 360),
            DrawableExtent::new(1280, 720),
        );
        let minimized = graphics_overlay_extent(
            GraphicsOverlayResolution::Drawable,
            GraphicsBackendKind::SdlGpu,
            (640, 360),
            DrawableExtent::new(0, 0),
        );

        assert_eq!(physical, (1280, 720));
        assert_eq!(software, (640, 360));
        assert_eq!(minimized, (640, 360));
    }

    #[test]
    fn match_drawable_tracks_physical_extent_for_software_and_gpu_presenters() {
        let physical = software_frame_extent(
            SoftwarePresentation::MatchDrawable,
            GraphicsBackendKind::Software,
            (640, 360),
            DrawableExtent::new(1280, 720),
        );
        let letterboxed = software_frame_extent(
            SoftwarePresentation::Letterbox,
            GraphicsBackendKind::Software,
            (640, 360),
            DrawableExtent::new(1280, 720),
        );
        let gpu = software_frame_extent(
            SoftwarePresentation::MatchDrawable,
            GraphicsBackendKind::SdlGpu,
            (640, 360),
            DrawableExtent::new(1280, 720),
        );
        let minimized = software_frame_extent(
            SoftwarePresentation::MatchDrawable,
            GraphicsBackendKind::Software,
            (640, 360),
            DrawableExtent::new(0, 0),
        );

        assert_eq!(physical, (1280, 720));
        assert_eq!(letterboxed, (640, 360));
        assert_eq!(gpu, (1280, 720));
        assert_eq!(minimized, (640, 360));
    }

    #[test]
    fn native_overlay_frame_reallocates_only_when_extent_changes() {
        let mut frame = Frame::new(640, 360);
        frame.rect(0, 0, 1, 1, Color::WHITE);

        resize_frame_if_needed(&mut frame, (640, 360));
        assert_eq!(frame.pixels()[0], Color::WHITE.argb());

        resize_frame_if_needed(&mut frame, (1280, 720));
        assert_eq!((frame.width(), frame.height()), (1280, 720));
        assert!(frame.pixels().iter().all(|pixel| *pixel == 0));
    }

    #[test]
    fn idle_games_skip_presentation_unless_an_engine_owned_surface_changed() {
        assert!(!presentation_required(false, false, false, false));
        assert!(presentation_required(true, false, false, false));
        assert!(presentation_required(false, true, false, false));
        assert!(presentation_required(false, false, true, false));
        assert!(presentation_required(false, false, false, true));
    }

    #[test]
    fn browser_pacer_honors_sixty_fps_on_high_refresh_displays() {
        let start = std::time::Instant::now();
        let mut pacer =
            FrameDeadlinePacer::new(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
        let rendered = (0..=240)
            .filter(|tick| {
                pacer.ready(start + std::time::Duration::from_secs_f64(f64::from(*tick) / 240.0))
            })
            .count();

        assert!(
            (60..=62).contains(&rendered),
            "unexpected rendered frame count {rendered}"
        );
    }

    #[test]
    fn browser_pacer_does_not_burst_after_a_suspended_tab() {
        let start = std::time::Instant::now();
        let target = std::time::Duration::from_secs_f64(1.0 / 60.0);
        let mut pacer = FrameDeadlinePacer::new(Some(target));

        assert!(pacer.ready(start));
        assert!(pacer.ready(start + std::time::Duration::from_secs(2)));
        assert!(!pacer.ready(start + std::time::Duration::from_secs(2) + target / 4));
    }

    #[test]
    fn gpu_overlay_interval_never_defers_resize_or_capture_updates() {
        assert!(graphics_overlay_update_required(0, 2, false, false));
        assert!(!graphics_overlay_update_required(1, 2, false, false));
        assert!(graphics_overlay_update_required(2, 2, false, false));
        assert!(graphics_overlay_update_required(1, 2, true, false));
        assert!(graphics_overlay_update_required(1, 2, false, true));
        assert!(graphics_overlay_update_required(37, 0, false, false));
    }

    #[test]
    fn fixed_step_accumulates_fractional_render_frames() {
        let mut accumulator = 0.0;
        let step = 1.0 / 60.0;

        assert_eq!(
            accumulate_fixed_steps(&mut accumulator, step * 0.25, step, 8),
            0
        );
        assert_eq!(
            accumulate_fixed_steps(&mut accumulator, step * 0.25, step, 8),
            0
        );
        assert_eq!(
            accumulate_fixed_steps(&mut accumulator, step * 0.50, step, 8),
            1
        );
        assert!(accumulator < step as f64);
    }

    #[test]
    fn presentation_mouse_look_advances_on_frames_without_a_fixed_update() {
        let mut game = PresentationLookGame::default();
        let mut input = Input::default();
        input.set_key_down(crate::Key::Right, true);
        let mut audio = Audio::new(44_100, 0.0);
        let mut control = EngineControl::new(Default::default());
        let mut accumulator = 0.0;

        for _ in 0..4 {
            let frame_input = PresentationInput {
                mouse_dx: 0.5,
                mouse_dy: 0.0,
                frame_seconds: 1.0 / 120.0,
            };
            // SDL retains this aggregate for fixed-step compatibility while
            // exposing only the fresh half-count to update_frame.
            input.mouse_dx += frame_input.mouse_dx;
            update_game_for_presentation(
                &mut game,
                &mut input,
                &frame_input,
                &mut audio,
                &mut control,
                1.0 / 120.0,
                Some(1.0 / 60.0),
                8,
                &mut accumulator,
            );
        }

        assert_eq!(game.presented_yaw, vec![0.5, 1.0, 1.5, 2.0]);
        assert_eq!(game.held_right_frames, 4);
        assert_eq!(game.fixed_updates, 2);
        assert_eq!(game.fixed_mouse_total, 2.0);
    }

    #[test]
    fn fixed_step_catches_up_but_caps_overload() {
        let mut accumulator = 0.0;

        assert_eq!(
            accumulate_fixed_steps(&mut accumulator, 0.5, 1.0 / 60.0, 4),
            4
        );
        assert!(accumulator < 1.0 / 60.0);
    }

    #[test]
    fn fixed_audio_cadence_covers_wall_time_when_simulation_catchup_is_capped() {
        let step = 1.0 / 60.0;
        let mut accumulator = 0.0;
        let before = accumulator;
        let updates = accumulate_fixed_steps(&mut accumulator, 0.1, step, 3);

        assert_eq!(updates, 3);
        let audio_step = fixed_audio_step_seconds(before, accumulator, 0.1, updates);
        assert!((audio_step * updates as f32 - 0.1).abs() < 1.0e-6);
        assert_eq!(audio_step, 0.1 / 3.0);
    }

    #[test]
    fn fixed_audio_cadence_retains_fractional_frames_until_an_update_runs() {
        let step = 1.0 / 60.0;
        let mut accumulator = 0.0;

        let before = accumulator;
        let updates = accumulate_fixed_steps(&mut accumulator, step * 0.5, step, 3);
        assert_eq!(updates, 0);
        assert_eq!(
            fixed_audio_step_seconds(before, accumulator, step * 0.5, updates),
            0.0
        );

        let before = accumulator;
        let updates = accumulate_fixed_steps(&mut accumulator, step * 0.5, step, 3);
        assert_eq!(updates, 1);
        let audio_step = fixed_audio_step_seconds(before, accumulator, step * 0.5, updates);
        assert!((audio_step - step).abs() < 1.0e-6);
    }

    #[test]
    fn fixed_step_rejects_invalid_timing() {
        let mut accumulator = 0.0;

        assert_eq!(
            accumulate_fixed_steps(&mut accumulator, f32::NAN, 1.0 / 60.0, 8),
            0
        );
        assert_eq!(accumulate_fixed_steps(&mut accumulator, 0.1, 0.0, 8), 0);
        assert_eq!(
            accumulate_fixed_steps(&mut accumulator, 0.1, 1.0 / 60.0, 0),
            0
        );
        assert_eq!(accumulator, 0.0);
    }

    #[test]
    fn graphics_submission_keeps_packet_and_registry_together() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        let mut encoder = SceneEncoder::new(&resources);
        encoder.draw(mesh, material, Mat4::IDENTITY);
        let packet = encoder.finish().unwrap();

        let submission = GraphicsSubmission::new(&resources, packet).unwrap();

        assert_eq!(submission.resources().domain(), resources.domain());
        assert_eq!(submission.packet().len(), 1);
        assert_eq!(submission.into_packet().draws()[0].mesh, mesh);
    }

    #[test]
    fn render_texture_submission_keeps_registered_fallback_and_camera_packet() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let fallback = resources
            .insert_texture(TextureAsset::solid(4, 4, Color::rgb(20, 40, 60)))
            .unwrap();
        let camera_material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        let window_material = resources
            .insert_material(GraphicsMaterial {
                albedo: Color::BLACK,
                emissive: Color::WHITE,
                emissive_texture: Some(fallback),
                emissive_intensity: 1.0,
                ..GraphicsMaterial::default()
            })
            .unwrap();

        let camera_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, camera_material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let main_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, window_material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let render_texture = GraphicsRenderTexture::new(fallback, 320, 180, camera_packet.clone());

        let submission =
            GraphicsSubmission::with_render_textures(&resources, main_packet, [render_texture])
                .unwrap();

        assert_eq!(submission.render_textures().len(), 1);
        assert_eq!(submission.render_textures()[0].texture(), fallback);
        assert_eq!(submission.render_textures()[0].packet(), &camera_packet);
        assert_eq!(resources.texture(fallback).unwrap().width, 4);
    }

    #[test]
    fn render_texture_submission_rejects_feedback_and_data_texture_slots() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let fallback = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::BLACK))
            .unwrap();
        let feedback_material = resources
            .insert_material(GraphicsMaterial {
                texture: Some(fallback),
                ..GraphicsMaterial::default()
            })
            .unwrap();
        let normal_material = resources
            .insert_material(GraphicsMaterial {
                normal_texture: Some(fallback),
                ..GraphicsMaterial::default()
            })
            .unwrap();
        let camera_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, feedback_material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let main_packet = SceneEncoder::new(&resources).finish().unwrap();

        let error = GraphicsSubmission::with_render_textures(
            &resources,
            main_packet,
            [GraphicsRenderTexture::new(fallback, 160, 90, camera_packet)],
        )
        .err()
        .unwrap();
        assert!(matches!(
            error,
            GraphicsSubmissionError::RenderTextureFeedback { texture, .. }
                if texture == fallback
        ));

        let main_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, normal_material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let camera_packet = SceneEncoder::new(&resources).finish().unwrap();
        let error = GraphicsSubmission::with_render_textures(
            &resources,
            main_packet,
            [GraphicsRenderTexture::new(fallback, 160, 90, camera_packet)],
        )
        .err()
        .unwrap();
        assert!(matches!(
            error,
            GraphicsSubmissionError::UnsupportedRenderTextureSlot {
                draw_kind: "draw",
                draw_index: 0,
                slot: "normal",
                texture,
            } if texture == fallback
        ));
    }

    #[test]
    fn render_texture_submission_rejects_invalid_extent_and_mismatched_shadows() {
        let mut resources = GraphicsResources::new();
        let fallback = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::BLACK))
            .unwrap();
        let main_packet = SceneEncoder::new(&resources).finish().unwrap();
        let camera_packet = SceneEncoder::new(&resources).finish().unwrap();
        let error = GraphicsSubmission::with_render_textures(
            &resources,
            main_packet.clone(),
            [GraphicsRenderTexture::new(fallback, 0, 90, camera_packet)],
        )
        .err()
        .unwrap();
        assert!(matches!(
            error,
            GraphicsSubmissionError::InvalidRenderTextureExtent {
                render_texture_index: 0,
                width: 0,
                height: 90,
            }
        ));

        let camera_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.set_post_process(Some(Default::default()));
            encoder.finish().unwrap()
        };
        let submission = GraphicsSubmission::with_render_textures(
            &resources,
            main_packet,
            [GraphicsRenderTexture::new(fallback, 160, 90, camera_packet)],
        )
        .unwrap();
        assert!(
            submission.render_textures()[0]
                .packet()
                .post_process()
                .is_some()
        );

        let main_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.set_shadow(Some(SceneShadow::directional(Mat4::IDENTITY)));
            encoder.finish().unwrap()
        };
        let camera_packet = {
            let mut encoder = SceneEncoder::new(&resources);
            let mut shadow = SceneShadow::directional(Mat4::IDENTITY);
            shadow.settings = ShadowMapSettings {
                resolution: 512,
                ..ShadowMapSettings::default()
            };
            encoder.set_shadow(Some(shadow));
            encoder.finish().unwrap()
        };
        let error = GraphicsSubmission::with_render_textures(
            &resources,
            main_packet,
            [GraphicsRenderTexture::new(fallback, 160, 90, camera_packet)],
        )
        .err()
        .unwrap();
        assert_eq!(
            error,
            GraphicsSubmissionError::InconsistentRenderTextureShadowResolution {
                render_texture_index: 0,
                expected: 1_024,
                actual: 512,
            }
        );

        let main_packet = SceneEncoder::new(&resources).finish().unwrap();
        let camera_packet = SceneEncoder::new(&resources).finish().unwrap();
        let render_textures = (0..=super::MAX_GRAPHICS_RENDER_TEXTURES)
            .map(|_| GraphicsRenderTexture::new(fallback, 64, 64, camera_packet.clone()));
        let error =
            GraphicsSubmission::with_render_textures(&resources, main_packet, render_textures)
                .err()
                .unwrap();
        assert_eq!(
            error,
            GraphicsSubmissionError::TooManyRenderTextures {
                count: super::MAX_GRAPHICS_RENDER_TEXTURES + 1,
                maximum: super::MAX_GRAPHICS_RENDER_TEXTURES,
            }
        );
    }
}

#[cfg(target_os = "emscripten")]
extern "C" fn browser_tick<G: Game>(ptr: *mut c_void) {
    let state = unsafe { &mut *ptr.cast::<BrowserRunLoop<G>>() };
    if !state.pacer.ready(Instant::now()) {
        return;
    }
    match state.engine.run_frame(&mut state.game, &mut state.clock) {
        Ok(()) if state.engine.input.quit => unsafe {
            drop(Box::from_raw(ptr.cast::<BrowserRunLoop<G>>()));
            emscripten_cancel_main_loop();
        },
        Ok(()) => {}
        Err(err) => {
            state
                .engine
                .log
                .warn(&format!("browser loop failed: {err}"));
            unsafe {
                drop(Box::from_raw(ptr.cast::<BrowserRunLoop<G>>()));
                emscripten_cancel_main_loop();
            }
        }
    }
}
