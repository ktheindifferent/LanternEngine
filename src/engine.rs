#[cfg(target_os = "emscripten")]
use std::ffi::c_void;
use std::time::Duration;
#[cfg(target_os = "emscripten")]
use std::time::Instant;

use crate::{
    Audio, EngineConfig, Frame, FrameCapture, GpuAdapterInfo, GraphicsBackendKind,
    GraphicsOverlayResolution, GraphicsResources, Input, Log, PresentationInput, ScenePacket,
    SceneValidationReport, gpu, sdl,
};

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
    fn render(&mut self, frame: &mut Frame);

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

/// One scene packet paired with the registry that owns all of its handles.
///
/// The borrow prevents games from mutating or dropping resources until the
/// active backend has encoded the packet. Construction revalidates revisions,
/// so stale hot-reload packets fail before reaching backend-specific code.
pub struct GraphicsSubmission<'a> {
    resources: &'a GraphicsResources,
    packet: ScenePacket,
}

impl<'a> GraphicsSubmission<'a> {
    pub fn new(
        resources: &'a GraphicsResources,
        packet: ScenePacket,
    ) -> Result<Self, SceneValidationReport> {
        packet.validate(resources)?;
        Ok(Self { resources, packet })
    }

    pub fn resources(&self) -> &'a GraphicsResources {
        self.resources
    }

    pub fn packet(&self) -> &ScenePacket {
        &self.packet
    }

    pub fn into_packet(self) -> ScenePacket {
        self.packet
    }
}

pub struct EngineControl {
    fullscreen: bool,
    pub(crate) requested_fullscreen: Option<bool>,
    mouse_captured: bool,
    pub(crate) requested_mouse_capture: Option<bool>,
    pub(crate) requested_capture: Option<String>,
    pub(crate) requested_capture_pixels: bool,
    quit: bool,
    frame_seconds: f32,
    diagnostics: Diagnostics,
}

impl EngineControl {
    fn new(diagnostics: Diagnostics) -> Self {
        Self {
            fullscreen: diagnostics.fullscreen,
            requested_fullscreen: None,
            mouse_captured: diagnostics.mouse_captured,
            requested_mouse_capture: None,
            requested_capture: None,
            requested_capture_pixels: false,
            quit: false,
            frame_seconds: diagnostics.frame_seconds,
            diagnostics,
        }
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

    pub fn mouse_captured(&self) -> bool {
        self.mouse_captured
    }

    pub fn set_mouse_capture(&mut self, captured: bool) {
        self.mouse_captured = captured;
        self.requested_mouse_capture = Some(captured);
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
    sdl: sdl::SdlApp,
    input: Input,
    // `frame` always keeps the logical software-renderer extent. Native scene
    // overlays have independent sizing so a GPU game that declines to submit
    // a scene on one frame still receives the established logical render frame.
    frame: Frame,
    graphics_overlay_frame: Frame,
    graphics_overlay_resolution: GraphicsOverlayResolution,
    audio: Audio,
    log: Log,
    #[cfg_attr(target_os = "emscripten", allow(dead_code))]
    target_frame: Option<Duration>,
    fixed_timestep: Option<f32>,
    max_fixed_updates_per_frame: u32,
    fixed_accumulator: f64,
    graphics_backend: GraphicsBackendKind,
    drawable_extent: DrawableExtent,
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
        && backend == GraphicsBackendKind::SdlGpu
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
        let updates = accumulate_fixed_steps(fixed_accumulator, elapsed, fixed_dt, max_updates);
        let mut completed = 0;
        for _ in 0..updates {
            if control.quit {
                break;
            }
            game.update(input, audio, control, fixed_dt);
            completed += 1;
            // Edge-triggered input and relative mouse/wheel motion belong
            // only to the first catch-up tick. Held state remains visible.
            input.consume_transient();
        }
        completed
    } else {
        game.update(input, audio, control, elapsed.min(0.05));
        1
    }
}

#[cfg(target_os = "emscripten")]
struct BrowserRunLoop<G: Game> {
    engine: Engine,
    game: G,
    clock: RunClock,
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
        let mut log = Log::new(config.log_path.as_deref());
        log.info(&format!(
            "starting SDL title='{}' size={}x{} scale={} fullscreen={} high_pixel_density={} overlay_resolution={:?} native_multisampling={:?} capture_mouse={} relative_mouse_system_scale={}",
            config.title,
            config.width,
            config.height,
            config.scale,
            config.fullscreen,
            config.high_pixel_density,
            config.graphics_overlay_resolution,
            config.native_multisampling,
            config.capture_mouse,
            config.relative_mouse_system_scale,
        ));
        let mut sdl = match sdl::SdlApp::new(
            &config.title,
            config.width as i32,
            config.height as i32,
            config.scale,
            config.fullscreen,
            config.high_pixel_density,
            config.capture_mouse,
            config.relative_mouse_system_scale,
            if config.graphics_backend == GraphicsBackendKind::Software {
                GraphicsBackendKind::Software
            } else {
                GraphicsBackendKind::SdlGpu
            },
        ) {
            Ok(sdl) => sdl,
            Err(err) => {
                log.warn(&format!("SDL initialization failed: {err}"));
                return Err(err);
            }
        };
        #[cfg(not(target_os = "emscripten"))]
        {
            let (sdl_major, sdl_minor, sdl_micro) = sdl.runtime_version();
            log.info(&format!(
                "SDL runtime version={sdl_major}.{sdl_minor}.{sdl_micro}"
            ));
        }
        let sample_rate = sdl.audio_sample_rate();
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
                        sdl.enable_software_presenter(config.height as i32)?;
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
        };
        let target_frame = config
            .target_fps
            .filter(|fps| *fps > 0)
            .map(|fps| Duration::from_secs_f32(1.0 / fps as f32));
        let fixed_timestep = config
            .fixed_timestep
            .filter(|dt| dt.is_finite() && *dt > 0.0);
        let (drawable_width, drawable_height) = sdl.drawable_extent()?;
        log.info(&format!(
            "native drawable extent={}x{}",
            drawable_width, drawable_height
        ));
        let logical_frame_extent = (config.width, config.height);
        let drawable_extent = DrawableExtent::new(drawable_width, drawable_height);
        let graphics_overlay_extent = graphics_overlay_extent(
            config.graphics_overlay_resolution,
            graphics_backend,
            logical_frame_extent,
            drawable_extent,
        );
        let mut engine = Self {
            gpu,
            sdl,
            input: Input::default(),
            frame: Frame::new(logical_frame_extent.0, logical_frame_extent.1),
            graphics_overlay_frame: Frame::new(
                graphics_overlay_extent.0,
                graphics_overlay_extent.1,
            ),
            graphics_overlay_resolution: config.graphics_overlay_resolution,
            audio: Audio::new(sample_rate, config.audio_volume),
            log,
            target_frame,
            fixed_timestep,
            max_fixed_updates_per_frame: config.max_fixed_updates_per_frame.max(1),
            fixed_accumulator: 0.0,
            graphics_backend,
            drawable_extent,
            startup_capture_path: config.startup_capture_path,
            pending_capture: PendingCaptureRequests::default(),
        };
        engine.log.info("engine initialized");
        engine.log.info("audio initialized");
        Ok(engine)
    }

    pub fn set_audio_volume(&mut self, volume: f32) {
        self.audio.set_volume(volume);
    }

    pub fn run<G: Game>(&mut self, game: &mut G) -> Result<(), String> {
        let mut clock = RunClock::new(self.startup_capture_path.take());
        while !self.input.quit {
            self.run_frame(game, &mut clock)?;
        }
        Ok(())
    }

    fn run_frame<G: Game>(&mut self, game: &mut G, clock: &mut RunClock) -> Result<(), String> {
        // Variable-step input is frame-scoped. Fixed-step input remains
        // pending across presentation frames until a simulation tick consumes
        // it, preventing clicks and key presses from disappearing when the
        // render loop temporarily runs faster than the simulation.
        if self.fixed_timestep.is_none() {
            self.input.begin_frame();
        }
        let presentation_input = self.sdl.poll(&mut self.input);

        #[cfg(not(target_os = "emscripten"))]
        let frame_start = self.sdl.now_ticks();
        #[cfg(not(target_os = "emscripten"))]
        let dt = clock.tick(&self.sdl);
        #[cfg(target_os = "emscripten")]
        let dt = clock.tick();
        if let Ok((width, height)) = self.sdl.drawable_extent() {
            self.drawable_extent = DrawableExtent::new(width, height);
        }

        let mut control = EngineControl::new(Diagnostics {
            frame_seconds: dt,
            audio_sample_rate: self.audio.sample_rate(),
            fullscreen: self.sdl.fullscreen(),
            mouse_captured: self.sdl.mouse_captured(),
            graphics_backend: self.graphics_backend,
            drawable_extent: self.drawable_extent,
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
        // A nonblocking swapchain retry can skip presentation after the game
        // requested a one-shot capture. Retain it until an image is actually
        // rendered instead of silently dropping the request.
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
        if let Some(captured) = control.requested_mouse_capture {
            if captured != self.sdl.mouse_captured() {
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
        }
        if control.quit {
            self.input.quit = true;
        }
        if let Err(err) = self.sdl.queue_audio(self.audio.drain()) {
            self.log.warn(&format!("audio queue failed: {err}"));
            return Err(err);
        }
        self.audio.clear_queue();
        let capture_requested = self
            .pending_capture
            .requested(clock.capture_path.as_deref());

        // Never put event polling or game updates behind a compositor/GPU
        // fence. SDL's nonblocking acquire reports an unavailable image with a
        // null texture; skip this render and retry after a short yield while
        // continuing to poll and simulate on subsequent iterations.
        if let Some(gpu) = &mut self.gpu
            && !gpu.try_begin_present_frame()?
        {
            #[cfg(not(target_os = "emscripten"))]
            if !self.input.quit {
                std::thread::sleep(Duration::from_millis(1));
            }
            return Ok(());
        }

        let mut rendered_software = false;
        let mut rendered_native_scene = false;
        let mut captured_frame = None;
        let graphics_overlay_extent = graphics_overlay_extent(
            self.graphics_overlay_resolution,
            self.graphics_backend,
            (self.frame.width(), self.frame.height()),
            self.drawable_extent,
        );
        resize_frame_if_needed(&mut self.graphics_overlay_frame, graphics_overlay_extent);
        if let Some(gpu) = &mut self.gpu {
            // Build the owned CPU overlay before borrowing game resources for
            // the native submission. This ordering keeps the API safe for
            // games that store their GraphicsResources internally.
            self.graphics_overlay_frame.clear_transparent();
            game.render_graphics_overlay(&mut self.graphics_overlay_frame);
            if let Some(submission) = game.graphics_submission()? {
                rendered_native_scene = true;
                captured_frame = gpu.present_scene_with_overlay_capture(
                    submission.packet(),
                    submission.resources(),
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
        {
            if let Some(target_frame) = self.target_frame {
                let elapsed_ticks = self.sdl.now_ticks().saturating_sub(frame_start);
                let perf_freq = self.sdl.performance_frequency().max(1.0);
                let elapsed = Duration::from_secs_f64(elapsed_ticks as f64 / perf_freq);
                if elapsed < target_frame {
                    std::thread::sleep(target_frame - elapsed);
                }
            }
        }

        Ok(())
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

    #[cfg(target_os = "emscripten")]
    pub fn run_browser<G: Game + 'static>(mut self, game: G) -> Result<(), String> {
        let startup_capture_path = self.startup_capture_path.take();
        let state = Box::new(BrowserRunLoop {
            engine: self,
            game,
            clock: RunClock::new(startup_capture_path),
        });
        let ptr = Box::into_raw(state).cast::<c_void>();
        unsafe {
            emscripten_set_main_loop_arg(browser_tick::<G>, ptr, 0, 0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Audio, Color, EngineControl, Frame, Game, GraphicsBackendKind, GraphicsMaterial,
        GraphicsOverlayResolution, GraphicsResources, Input, Mat4, Mesh, PresentationInput,
        SceneEncoder,
    };

    use super::{
        DrawableExtent, GraphicsSubmission, PendingCaptureRequests, RunClock,
        accumulate_fixed_steps, graphics_overlay_extent, resize_frame_if_needed,
        update_game_for_presentation,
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
    fn pixel_capture_request_is_explicit_and_one_shot_per_control_frame() {
        let mut control = EngineControl::new(Default::default());
        assert!(!control.requested_capture_pixels);

        control.capture_frame_pixels();

        assert!(control.requested_capture_pixels);
        assert!(control.requested_capture.is_none());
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
}

#[cfg(target_os = "emscripten")]
extern "C" fn browser_tick<G: Game>(ptr: *mut c_void) {
    let state = unsafe { &mut *ptr.cast::<BrowserRunLoop<G>>() };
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
