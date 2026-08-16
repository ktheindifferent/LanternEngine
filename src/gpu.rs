//! Native SDL GPU support.
//!
//! Lantern uses SDL only for portable device, swapchain, and command submission
//! primitives. Shader programs, resource layouts, and render pipelines remain
//! explicit Lantern assets. The first pipeline is a compatibility presenter:
//! it uploads the legacy software [`Frame`] and draws it with a
//! backend-specific full-screen shader. That keeps existing games visible while
//! they migrate individual passes to [`ScenePacket`].

use std::ffi::{CStr, c_void};
use std::ptr::{copy_nonoverlapping, null, null_mut};

use sdl3_sys::everything::*;

use crate::{
    Frame, FrameCapture, GraphicsMaintenance, GraphicsRenderTexture, GraphicsResources,
    NativeMultisampling, ScenePacket,
};

#[path = "gpu_scene.rs"]
mod scene;

use scene::SdlSceneRenderer;

const PRESENT_METAL: &[u8] = include_bytes!("../assets/shaders/present.metal");
const PRESENT_VERTEX_SPIRV: &[u8] = include_bytes!("../assets/shaders/spirv/present.vert.spv");
const PRESENT_FRAGMENT_SPIRV: &[u8] = include_bytes!("../assets/shaders/spirv/present.frag.spv");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativeShaderBackend {
    MetalSource,
    SpirV,
}

impl NativeShaderBackend {
    pub(super) const fn platform() -> Self {
        if cfg!(target_os = "linux") {
            Self::SpirV
        } else {
            Self::MetalSource
        }
    }

    pub(super) const fn format(self) -> SDL_GPUShaderFormat {
        match self {
            Self::MetalSource => SDL_GPU_SHADERFORMAT_MSL,
            Self::SpirV => SDL_GPU_SHADERFORMAT_SPIRV,
        }
    }

    pub(super) const fn entrypoint(
        self,
        metal_entrypoint: *const std::ffi::c_char,
    ) -> *const std::ffi::c_char {
        match self {
            Self::MetalSource => metal_entrypoint,
            Self::SpirV => c"main".as_ptr(),
        }
    }

    pub(super) const fn code<'a>(self, metal: &'a [u8], spirv: &'a [u8]) -> &'a [u8] {
        match self {
            Self::MetalSource => metal,
            Self::SpirV => spirv,
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::MetalSource => "MSL",
            Self::SpirV => "SPIR-V",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SdlSceneOverlay {
    pub(super) pipeline: *mut SDL_GPUGraphicsPipeline,
    pub(super) sampler: *mut SDL_GPUSampler,
    pub(super) texture: *mut SDL_GPUTexture,
    pub(super) upload: *mut SDL_GPUTransferBuffer,
    pub(super) width: u32,
    pub(super) height: u32,
}

#[derive(Clone, Copy)]
pub(super) struct SdlScenePresentation {
    pub(super) pipeline: *mut SDL_GPUGraphicsPipeline,
    pub(super) sampler: *mut SDL_GPUSampler,
}

/// A swapchain image acquired without blocking after input and simulation have
/// advanced for the current engine iteration.
///
/// SDL forbids cancelling a command buffer after it has acquired a swapchain
/// texture. The drop fallback therefore submits an otherwise-empty frame on
/// early returns, preserving that lifetime rule even along error paths.
pub(super) struct PendingSwapchainFrame {
    command_buffer: *mut SDL_GPUCommandBuffer,
    pub(super) target: *mut SDL_GPUTexture,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl PendingSwapchainFrame {
    pub(super) fn command_buffer(&self) -> *mut SDL_GPUCommandBuffer {
        self.command_buffer
    }

    pub(super) fn submit(mut self, label: &str) -> Result<(), String> {
        let command_buffer = std::mem::replace(&mut self.command_buffer, null_mut());
        if unsafe { SDL_SubmitGPUCommandBuffer(command_buffer) } {
            Ok(())
        } else {
            Err(last_error(&format!(
                "SDL GPU {label} command-buffer submission failed"
            )))
        }
    }

    pub(super) fn submit_after_error(self, original: String) -> String {
        match self.submit("failed scene") {
            Ok(()) => original,
            Err(submit) => format!("{original}; additionally, {submit}"),
        }
    }

    pub(super) fn into_command_buffer(mut self) -> *mut SDL_GPUCommandBuffer {
        std::mem::replace(&mut self.command_buffer, null_mut())
    }
}

impl Drop for PendingSwapchainFrame {
    fn drop(&mut self) {
        if !self.command_buffer.is_null() {
            // Best effort only: Drop cannot report an SDL submission error.
            // This path exists to obey SDL's no-cancel-after-acquire rule.
            unsafe { SDL_SubmitGPUCommandBuffer(self.command_buffer) };
            self.command_buffer = null_mut();
        }
    }
}

/// Shader binaries or source formats that Lantern can package for SDL GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeShaderFormat {
    SpirV,
    Dxil,
    MetalSource,
    MetalLibrary,
}

/// Swapchain presentation policy selected for the native window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativePresentMode {
    /// Tear-free first-in-first-out presentation. Universally supported.
    Vsync,
    /// Tear-free latest-frame presentation with lower visual latency.
    Mailbox,
}

/// Information reported by the active SDL GPU device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuAdapterInfo {
    pub backend: String,
    pub shader_formats: Vec<NativeShaderFormat>,
    /// Effective native scene multisampling after adapter fallback.
    pub multisampling: NativeMultisampling,
    /// Effective swapchain presentation policy after platform fallback.
    pub present_mode: NativePresentMode,
}

/// Owns an SDL GPU device claimed against Lantern's native window.
///
/// This type remains crate-private because the SDL window must outlive it; the
/// engine guarantees that the GPU resources are released before the window.
pub(crate) struct SdlGpuContext {
    device: *mut SDL_GPUDevice,
    window: *mut SDL_Window,
    shader_backend: NativeShaderBackend,
    info: GpuAdapterInfo,
    present_pipeline: *mut SDL_GPUGraphicsPipeline,
    overlay_pipeline: *mut SDL_GPUGraphicsPipeline,
    present_sampler: *mut SDL_GPUSampler,
    frame_texture: *mut SDL_GPUTexture,
    frame_upload: *mut SDL_GPUTransferBuffer,
    frame_width: u32,
    frame_height: u32,
    swapchain_format: SDL_GPUTextureFormat,
    pending_frame: Option<PendingSwapchainFrame>,
    scene: SdlSceneRenderer,
}

impl SdlGpuContext {
    pub(crate) fn new(
        window: *mut c_void,
        texture_anisotropy: f32,
        native_multisampling: NativeMultisampling,
    ) -> Result<Self, String> {
        if window.is_null() {
            return Err("SDL GPU requires a valid native window".to_string());
        }

        let shader_backend = NativeShaderBackend::platform();
        let requested = shader_backend.format();
        // SDL GPU debug mode performs validation around every bind and draw.
        // Dense game scenes issue hundreds of those calls per frame, so making
        // it the default for `cargo run` creates severe, uneven frame stalls.
        // Keep it available as an explicit renderer diagnostic instead.
        let debug_mode = std::env::var_os("LANTERN_GPU_DEBUG").is_some();
        let device = unsafe { SDL_CreateGPUDevice(requested, debug_mode, null()) };
        if device.is_null() {
            return Err(last_error("SDL GPU device creation failed"));
        }
        let window = window.cast::<SDL_Window>();
        if !unsafe { SDL_ClaimWindowForGPUDevice(device, window) } {
            unsafe { SDL_DestroyGPUDevice(device) };
            return Err(last_error("SDL GPU could not claim the window"));
        }
        let present_mode = match configure_present_mode(device, window) {
            Ok(mode) => mode,
            Err(err) => {
                unsafe {
                    SDL_ReleaseWindowFromGPUDevice(device, window);
                    SDL_DestroyGPUDevice(device);
                }
                return Err(err);
            }
        };
        // Keep one frame of CPU/GPU overlap so a dense scene does not serialize
        // command encoding behind the previous GPU submission. The engine polls
        // input before trying to acquire an image, while MAILBOX presents the
        // newest completed frame and this bound prevents an unbounded queue.
        if !unsafe { SDL_SetGPUAllowedFramesInFlight(device, 2) } {
            unsafe {
                SDL_ReleaseWindowFromGPUDevice(device, window);
                SDL_DestroyGPUDevice(device);
            }
            return Err(last_error(
                "SDL GPU could not select two balanced frames in flight",
            ));
        }

        let backend_ptr = unsafe { SDL_GetGPUDeviceDriver(device) };
        let backend = if backend_ptr.is_null() {
            "unknown".to_string()
        } else {
            unsafe { CStr::from_ptr(backend_ptr) }
                .to_string_lossy()
                .into_owned()
        };
        let formats = unsafe { SDL_GetGPUShaderFormats(device) };
        let info = GpuAdapterInfo {
            backend,
            shader_formats: shader_formats(formats),
            multisampling: NativeMultisampling::Off,
            present_mode,
        };

        let mut context = Self {
            device,
            window,
            shader_backend,
            info,
            present_pipeline: null_mut(),
            overlay_pipeline: null_mut(),
            present_sampler: null_mut(),
            frame_texture: null_mut(),
            frame_upload: null_mut(),
            frame_width: 0,
            frame_height: 0,
            swapchain_format: SDL_GPUTextureFormat::INVALID,
            pending_frame: None,
            scene: SdlSceneRenderer::default(),
        };
        context.create_present_pipeline()?;
        context.create_present_sampler()?;
        context.scene.initialize(
            context.device,
            context.swapchain_format,
            texture_anisotropy,
            native_multisampling,
            context.shader_backend,
        )?;
        context.info.multisampling = context.scene.multisampling();
        Ok(context)
    }

    /// Waits for and acquires the next swapchain image after event polling and
    /// simulation have completed for this frame.
    ///
    /// SDL recommends the combined wait-and-acquire path for ordinary frame
    /// loops. Repeatedly cancelling command buffers after the nonblocking path
    /// reports a full frames-in-flight queue can starve Metal presentation.
    pub(crate) fn begin_present_frame(&mut self) -> Result<bool, String> {
        if self.pending_frame.is_some() {
            return Err("SDL GPU already has a pending presentation frame".to_string());
        }
        let command_buffer = unsafe { SDL_AcquireGPUCommandBuffer(self.device) };
        if command_buffer.is_null() {
            return Err(last_error(
                "SDL GPU presentation command-buffer acquisition failed",
            ));
        }
        let mut target = null_mut();
        let mut width = 0;
        let mut height = 0;
        if !unsafe {
            SDL_WaitAndAcquireGPUSwapchainTexture(
                command_buffer,
                self.window,
                &mut target,
                &mut width,
                &mut height,
            )
        } {
            unsafe { SDL_CancelGPUCommandBuffer(command_buffer) };
            return Err(last_error("SDL GPU swapchain acquisition failed"));
        }
        if target.is_null() {
            // A minimized or otherwise unavailable window may still produce
            // no texture. No swapchain image was attached to this command
            // buffer, so it remains legal to cancel and skip presentation.
            unsafe { SDL_CancelGPUCommandBuffer(command_buffer) };
            return Ok(false);
        }
        self.pending_frame = Some(PendingSwapchainFrame {
            command_buffer,
            target,
            width,
            height,
        });
        Ok(true)
    }

    fn take_pending_frame(&mut self) -> Result<PendingSwapchainFrame, String> {
        self.pending_frame
            .take()
            .ok_or_else(|| "SDL GPU has no pending presentation frame".to_string())
    }

    pub(crate) fn adapter_info(&self) -> &GpuAdapterInfo {
        &self.info
    }

    /// Reconciles native caches without acquiring or presenting a swapchain
    /// image. SDL defers destruction of resources still referenced by in-flight
    /// command buffers, so this remains safe during compositor starvation.
    pub(crate) fn maintain_graphics(&mut self, maintenance: GraphicsMaintenance<'_>) {
        self.scene.maintain_graphics(
            self.device,
            maintenance.resources(),
            maintenance.lifecycle(),
        );
    }

    /// Draws a validated backend-neutral scene as native indexed GPU meshes.
    ///
    /// Mesh and texture uploads are retained by typed handle and resource
    /// revision, so unchanged scene packets submit only draw commands.
    pub(crate) fn present_scene(
        &mut self,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        render_textures: &[GraphicsRenderTexture],
    ) -> Result<(), String> {
        let pending_frame = self.take_pending_frame()?;
        let result = self.scene.present(
            self.device,
            self.window,
            packet,
            resources,
            render_textures,
            None,
            None,
            pending_frame,
        );
        self.info.multisampling = self.scene.multisampling();
        result.map(|_| ())
    }

    /// Renders a native scene and composites a transparent CPU frame over it.
    ///
    /// The scene renderer owns swapchain acquisition, so it records the overlay
    /// upload and `LOAD` blend pass in the 3D command buffer. When `capture` is
    /// true it explicitly renders through a sampleable target and reads the
    /// final composition once. Ordinary presentation does not allocate, copy,
    /// fence, wait, or map any capture resources.
    pub(crate) fn present_scene_with_overlay_capture(
        &mut self,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        render_textures: &[GraphicsRenderTexture],
        overlay: &Frame,
        capture: bool,
    ) -> Result<Option<FrameCapture>, String> {
        let overlay_visible = frame_has_visible_pixels(overlay);
        if !overlay_visible && !capture {
            return self
                .present_scene(packet, resources, render_textures)
                .map(|()| None);
        }
        let pending_frame = self.take_pending_frame()?;
        let width = match u32::try_from(overlay.width()) {
            Ok(width) => width,
            Err(_) => {
                return Err(pending_frame
                    .submit_after_error("overlay width exceeds SDL GPU limits".to_string()));
            }
        };
        let height = match u32::try_from(overlay.height()) {
            Ok(height) => height,
            Err(_) => {
                return Err(pending_frame
                    .submit_after_error("overlay height exceeds SDL GPU limits".to_string()));
            }
        };
        if (width == 0 || height == 0) && !capture {
            pending_frame.submit("empty scene overlay")?;
            return Ok(None);
        }
        let current_format = unsafe { SDL_GetGPUSwapchainTextureFormat(self.device, self.window) };
        if current_format != self.swapchain_format
            && let Err(err) = self.create_present_pipeline()
        {
            return Err(pending_frame.submit_after_error(err));
        }
        let overlay = if overlay_visible && width > 0 && height > 0 {
            if let Err(err) = self.ensure_frame_resources(width, height) {
                return Err(pending_frame.submit_after_error(err));
            }
            if let Err(err) = self.upload_frame_pixels(overlay) {
                return Err(pending_frame.submit_after_error(err));
            }
            Some(SdlSceneOverlay {
                pipeline: self.overlay_pipeline,
                sampler: self.present_sampler,
                texture: self.frame_texture,
                upload: self.frame_upload,
                width,
                height,
            })
        } else {
            None
        };
        let presentation = capture.then_some(SdlScenePresentation {
            pipeline: self.present_pipeline,
            sampler: self.present_sampler,
        });
        let result = self.scene.present(
            self.device,
            self.window,
            packet,
            resources,
            render_textures,
            overlay,
            presentation,
            pending_frame,
        );
        self.info.multisampling = self.scene.multisampling();
        result
    }

    /// Uploads and displays a software frame through the native GPU swapchain.
    ///
    /// This is deliberately more than a clear-pass smoke test: selecting the
    /// GPU backend is now safe for every legacy `Game`. Once a game submits a
    /// native scene packet, the same command stream can render that packet
    /// before this full-screen overlay/presentation pass.
    pub(crate) fn present_frame(&mut self, frame: &Frame) -> Result<(), String> {
        // A software-presented frame is also an authoritative empty native
        // view set. Tear down former live-camera targets immediately instead
        // of retaining them until some later 3D submission happens to prune.
        self.scene.deactivate_render_textures(self.device);
        self.present_uploaded_frame(frame)
    }

    fn present_uploaded_frame(&mut self, frame: &Frame) -> Result<(), String> {
        let pending_frame = self.take_pending_frame()?;
        let width = match u32::try_from(frame.width()) {
            Ok(width) => width,
            Err(_) => {
                return Err(pending_frame
                    .submit_after_error("frame width exceeds SDL GPU limits".to_string()));
            }
        };
        let height = match u32::try_from(frame.height()) {
            Ok(height) => height,
            Err(_) => {
                return Err(pending_frame
                    .submit_after_error("frame height exceeds SDL GPU limits".to_string()));
            }
        };
        if width == 0 || height == 0 {
            pending_frame.submit("empty software frame")?;
            return Ok(());
        }
        if let Err(err) = self.ensure_frame_resources(width, height) {
            return Err(pending_frame.submit_after_error(err));
        }
        if let Err(err) = self.upload_frame_pixels(frame) {
            return Err(pending_frame.submit_after_error(err));
        }

        let command_buffer = pending_frame.command_buffer();

        let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
        if copy_pass.is_null() {
            let err = last_error("SDL GPU copy-pass creation failed");
            return Err(pending_frame.submit_after_error(err));
        }
        let source = SDL_GPUTextureTransferInfo {
            transfer_buffer: self.frame_upload,
            offset: 0,
            pixels_per_row: width,
            rows_per_layer: height,
        };
        let destination = SDL_GPUTextureRegion {
            texture: self.frame_texture,
            mip_level: 0,
            layer: 0,
            x: 0,
            y: 0,
            z: 0,
            w: width,
            h: height,
            d: 1,
        };
        unsafe {
            SDL_UploadToGPUTexture(copy_pass, &source, &destination, true);
            SDL_EndGPUCopyPass(copy_pass);
        }

        let target = pending_frame.target;
        if target.is_null() {
            pending_frame.submit("empty software frame")?;
            return Ok(());
        }

        let current_format = unsafe { SDL_GetGPUSwapchainTextureFormat(self.device, self.window) };
        if current_format != self.swapchain_format {
            pending_frame.submit("swapchain format transition")?;
            self.create_present_pipeline()?;
            return Ok(());
        }

        let color_target = SDL_GPUColorTargetInfo {
            texture: target,
            clear_color: SDL_FColor {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            load_op: SDL_GPU_LOADOP_CLEAR,
            store_op: SDL_GPU_STOREOP_STORE,
            ..Default::default()
        };
        let pass = unsafe { SDL_BeginGPURenderPass(command_buffer, &color_target, 1, null()) };
        if pass.is_null() {
            let err = last_error("SDL GPU render-pass creation failed");
            return Err(pending_frame.submit_after_error(err));
        }
        let texture_binding = SDL_GPUTextureSamplerBinding {
            texture: self.frame_texture,
            sampler: self.present_sampler,
        };
        unsafe {
            SDL_BindGPUGraphicsPipeline(pass, self.present_pipeline);
            SDL_BindGPUFragmentSamplers(pass, 0, &texture_binding, 1);
            SDL_DrawGPUPrimitives(pass, 3, 1, 0, 0);
            SDL_EndGPURenderPass(pass);
        }
        pending_frame.submit("software frame")?;
        Ok(())
    }

    fn create_present_pipeline(&mut self) -> Result<(), String> {
        if !self.present_pipeline.is_null() {
            unsafe { SDL_ReleaseGPUGraphicsPipeline(self.device, self.present_pipeline) };
            self.present_pipeline = null_mut();
        }
        if !self.overlay_pipeline.is_null() {
            unsafe { SDL_ReleaseGPUGraphicsPipeline(self.device, self.overlay_pipeline) };
            self.overlay_pipeline = null_mut();
        }
        let swapchain_format =
            unsafe { SDL_GetGPUSwapchainTextureFormat(self.device, self.window) };
        if swapchain_format == SDL_GPUTextureFormat::INVALID {
            return Err(last_error("SDL GPU returned an invalid swapchain format"));
        }

        let vertex = self.create_shader(
            c"lantern_present_vertex".as_ptr(),
            SDL_GPU_SHADERSTAGE_VERTEX,
            0,
        )?;
        let fragment = match self.create_shader(
            c"lantern_present_fragment".as_ptr(),
            SDL_GPU_SHADERSTAGE_FRAGMENT,
            1,
        ) {
            Ok(shader) => shader,
            Err(err) => {
                unsafe { SDL_ReleaseGPUShader(self.device, vertex) };
                return Err(err);
            }
        };

        let present = self.create_present_graphics_pipeline(
            vertex,
            fragment,
            swapchain_format,
            SDL_GPUColorTargetBlendState::default(),
        );
        unsafe {
            SDL_ReleaseGPUShader(self.device, fragment);
            SDL_ReleaseGPUShader(self.device, vertex);
        }
        let pipeline = present?;

        let overlay_vertex = match self.create_shader(
            c"lantern_present_vertex".as_ptr(),
            SDL_GPU_SHADERSTAGE_VERTEX,
            0,
        ) {
            Ok(shader) => shader,
            Err(err) => {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(self.device, pipeline) };
                return Err(err);
            }
        };
        let overlay_fragment = match self.create_shader(
            c"lantern_overlay_fragment".as_ptr(),
            SDL_GPU_SHADERSTAGE_FRAGMENT,
            1,
        ) {
            Ok(shader) => shader,
            Err(err) => {
                unsafe {
                    SDL_ReleaseGPUShader(self.device, overlay_vertex);
                    SDL_ReleaseGPUGraphicsPipeline(self.device, pipeline);
                }
                return Err(err);
            }
        };
        let overlay = self.create_present_graphics_pipeline(
            overlay_vertex,
            overlay_fragment,
            swapchain_format,
            straight_alpha_blend_state(),
        );
        unsafe {
            SDL_ReleaseGPUShader(self.device, overlay_fragment);
            SDL_ReleaseGPUShader(self.device, overlay_vertex);
        }
        let overlay = match overlay {
            Ok(overlay) => overlay,
            Err(err) => {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(self.device, pipeline) };
                return Err(err);
            }
        };
        self.present_pipeline = pipeline;
        self.overlay_pipeline = overlay;
        self.swapchain_format = swapchain_format;
        Ok(())
    }

    fn create_present_graphics_pipeline(
        &self,
        vertex: *mut SDL_GPUShader,
        fragment: *mut SDL_GPUShader,
        swapchain_format: SDL_GPUTextureFormat,
        blend_state: SDL_GPUColorTargetBlendState,
    ) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
        let color_target = SDL_GPUColorTargetDescription {
            format: swapchain_format,
            blend_state,
        };
        let info = SDL_GPUGraphicsPipelineCreateInfo {
            vertex_shader: vertex,
            fragment_shader: fragment,
            vertex_input_state: SDL_GPUVertexInputState::default(),
            primitive_type: SDL_GPU_PRIMITIVETYPE_TRIANGLELIST,
            rasterizer_state: SDL_GPURasterizerState {
                fill_mode: SDL_GPU_FILLMODE_FILL,
                cull_mode: SDL_GPU_CULLMODE_NONE,
                front_face: SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE,
                enable_depth_clip: true,
                ..Default::default()
            },
            multisample_state: SDL_GPUMultisampleState {
                sample_count: SDL_GPU_SAMPLECOUNT_1,
                ..Default::default()
            },
            target_info: SDL_GPUGraphicsPipelineTargetInfo {
                color_target_descriptions: &color_target,
                num_color_targets: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let pipeline = unsafe { SDL_CreateGPUGraphicsPipeline(self.device, &info) };
        if pipeline.is_null() {
            return Err(last_error(
                "SDL GPU could not build Lantern's handwritten presentation pipeline",
            ));
        }
        Ok(pipeline)
    }

    fn create_shader(
        &self,
        entrypoint: *const std::ffi::c_char,
        stage: SDL_GPUShaderStage,
        samplers: u32,
    ) -> Result<*mut SDL_GPUShader, String> {
        let spirv = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
            PRESENT_VERTEX_SPIRV
        } else {
            PRESENT_FRAGMENT_SPIRV
        };
        let code = self.shader_backend.code(PRESENT_METAL, spirv);
        let info = SDL_GPUShaderCreateInfo {
            code_size: code.len(),
            code: code.as_ptr(),
            entrypoint: self.shader_backend.entrypoint(entrypoint),
            format: self.shader_backend.format(),
            stage,
            num_samplers: samplers,
            ..Default::default()
        };
        let shader = unsafe { SDL_CreateGPUShader(self.device, &info) };
        if shader.is_null() {
            Err(last_error(&format!(
                "SDL GPU could not load Lantern's {} presentation shader",
                self.shader_backend.label()
            )))
        } else {
            Ok(shader)
        }
    }

    fn create_present_sampler(&mut self) -> Result<(), String> {
        let info = SDL_GPUSamplerCreateInfo {
            min_filter: SDL_GPU_FILTER_LINEAR,
            mag_filter: SDL_GPU_FILTER_LINEAR,
            mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_LINEAR,
            address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
            address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
            address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
            min_lod: 0.0,
            max_lod: 0.0,
            ..Default::default()
        };
        self.present_sampler = unsafe { SDL_CreateGPUSampler(self.device, &info) };
        if self.present_sampler.is_null() {
            Err(last_error("SDL GPU sampler creation failed"))
        } else {
            Ok(())
        }
    }

    fn ensure_frame_resources(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self.frame_width == width
            && self.frame_height == height
            && !self.frame_texture.is_null()
            && !self.frame_upload.is_null()
        {
            return Ok(());
        }
        unsafe {
            if !self.frame_upload.is_null() {
                SDL_ReleaseGPUTransferBuffer(self.device, self.frame_upload);
                self.frame_upload = null_mut();
            }
            if !self.frame_texture.is_null() {
                SDL_ReleaseGPUTexture(self.device, self.frame_texture);
                self.frame_texture = null_mut();
            }
        }

        let byte_len = frame_byte_len(width, height)?;
        let texture_info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format: SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM,
            usage: SDL_GPU_TEXTUREUSAGE_SAMPLER,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            ..Default::default()
        };
        self.frame_texture = unsafe { SDL_CreateGPUTexture(self.device, &texture_info) };
        if self.frame_texture.is_null() {
            return Err(last_error("SDL GPU frame texture creation failed"));
        }
        let upload_info = SDL_GPUTransferBufferCreateInfo {
            usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD,
            size: byte_len,
            ..Default::default()
        };
        self.frame_upload = unsafe { SDL_CreateGPUTransferBuffer(self.device, &upload_info) };
        if self.frame_upload.is_null() {
            unsafe {
                SDL_ReleaseGPUTexture(self.device, self.frame_texture);
                self.frame_texture = null_mut();
            }
            return Err(last_error("SDL GPU frame upload buffer creation failed"));
        }
        self.frame_width = width;
        self.frame_height = height;
        Ok(())
    }

    fn upload_frame_pixels(&mut self, frame: &Frame) -> Result<(), String> {
        let byte_len = usize::try_from(frame_byte_len(self.frame_width, self.frame_height)?)
            .map_err(|_| "frame upload size exceeds host limits".to_string())?;
        let mapped = unsafe { SDL_MapGPUTransferBuffer(self.device, self.frame_upload, true) };
        if mapped.is_null() {
            return Err(last_error("SDL GPU frame upload mapping failed"));
        }
        unsafe {
            #[cfg(target_endian = "little")]
            copy_nonoverlapping(
                frame.pixels().as_ptr().cast::<u8>(),
                mapped.cast::<u8>(),
                byte_len,
            );

            #[cfg(target_endian = "big")]
            for (index, pixel) in frame.pixels().iter().copied().enumerate() {
                let bytes = [
                    (pixel & 0xff) as u8,
                    ((pixel >> 8) & 0xff) as u8,
                    ((pixel >> 16) & 0xff) as u8,
                    ((pixel >> 24) & 0xff) as u8,
                ];
                copy_nonoverlapping(bytes.as_ptr(), mapped.cast::<u8>().add(index * 4), 4);
            }
            SDL_UnmapGPUTransferBuffer(self.device, self.frame_upload);
        }
        Ok(())
    }
}

impl Drop for SdlGpuContext {
    fn drop(&mut self) {
        drop(self.pending_frame.take());
        self.scene.release(self.device);
        unsafe {
            if !self.frame_upload.is_null() {
                SDL_ReleaseGPUTransferBuffer(self.device, self.frame_upload);
            }
            if !self.frame_texture.is_null() {
                SDL_ReleaseGPUTexture(self.device, self.frame_texture);
            }
            if !self.present_sampler.is_null() {
                SDL_ReleaseGPUSampler(self.device, self.present_sampler);
            }
            if !self.present_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(self.device, self.present_pipeline);
            }
            if !self.overlay_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(self.device, self.overlay_pipeline);
            }
            SDL_ReleaseWindowFromGPUDevice(self.device, self.window);
            SDL_DestroyGPUDevice(self.device);
        }
    }
}

fn frame_byte_len(width: u32, height: u32) -> Result<u32, String> {
    width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "frame dimensions overflow SDL GPU upload limits".to_string())
}

fn frame_has_visible_pixels(frame: &Frame) -> bool {
    frame.pixels().iter().any(|pixel| pixel >> 24 != 0)
}

const fn preferred_present_mode(mailbox_supported: bool) -> NativePresentMode {
    if mailbox_supported {
        NativePresentMode::Mailbox
    } else {
        NativePresentMode::Vsync
    }
}

fn configure_present_mode(
    device: *mut SDL_GPUDevice,
    window: *mut SDL_Window,
) -> Result<NativePresentMode, String> {
    let mailbox_supported =
        unsafe { SDL_WindowSupportsGPUPresentMode(device, window, SDL_GPU_PRESENTMODE_MAILBOX) };
    let preferred = preferred_present_mode(mailbox_supported);
    if preferred == NativePresentMode::Vsync {
        // Claiming an SDL GPU window selects SDR VSYNC by default.
        return Ok(NativePresentMode::Vsync);
    }
    if unsafe {
        SDL_SetGPUSwapchainParameters(
            device,
            window,
            SDL_GPU_SWAPCHAINCOMPOSITION_SDR,
            SDL_GPU_PRESENTMODE_MAILBOX,
        )
    } {
        return Ok(NativePresentMode::Mailbox);
    }

    // Support can change while a native surface is being configured. Restore
    // SDL's universally supported tear-free mode instead of failing device
    // creation or falling through to immediate/tearing presentation.
    if unsafe {
        SDL_SetGPUSwapchainParameters(
            device,
            window,
            SDL_GPU_SWAPCHAINCOMPOSITION_SDR,
            SDL_GPU_PRESENTMODE_VSYNC,
        )
    } {
        Ok(NativePresentMode::Vsync)
    } else {
        Err(last_error(
            "SDL GPU could not restore VSYNC swapchain presentation",
        ))
    }
}

fn straight_alpha_blend_state() -> SDL_GPUColorTargetBlendState {
    SDL_GPUColorTargetBlendState {
        src_color_blendfactor: SDL_GPU_BLENDFACTOR_SRC_ALPHA,
        dst_color_blendfactor: SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
        color_blend_op: SDL_GPU_BLENDOP_ADD,
        src_alpha_blendfactor: SDL_GPU_BLENDFACTOR_ONE,
        dst_alpha_blendfactor: SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
        alpha_blend_op: SDL_GPU_BLENDOP_ADD,
        enable_blend: true,
        ..Default::default()
    }
}

fn shader_formats(flags: SDL_GPUShaderFormat) -> Vec<NativeShaderFormat> {
    let mut formats = Vec::new();
    if flags & SDL_GPU_SHADERFORMAT_SPIRV != SDL_GPUShaderFormat::INVALID {
        formats.push(NativeShaderFormat::SpirV);
    }
    if flags & SDL_GPU_SHADERFORMAT_DXIL != SDL_GPUShaderFormat::INVALID {
        formats.push(NativeShaderFormat::Dxil);
    }
    if flags & SDL_GPU_SHADERFORMAT_MSL != SDL_GPUShaderFormat::INVALID {
        formats.push(NativeShaderFormat::MetalSource);
    }
    if flags & SDL_GPU_SHADERFORMAT_METALLIB != SDL_GPUShaderFormat::INVALID {
        formats.push(NativeShaderFormat::MetalLibrary);
    }
    formats
}

fn last_error(context: &str) -> String {
    let detail = unsafe {
        let ptr = SDL_GetError();
        if ptr.is_null() {
            "unknown SDL error".into()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    };
    format!("{context}: {detail}")
}

#[cfg(test)]
mod tests {
    use super::{
        NativePresentMode, NativeShaderBackend, NativeShaderFormat, PRESENT_FRAGMENT_SPIRV,
        PRESENT_METAL, PRESENT_VERTEX_SPIRV, frame_byte_len, frame_has_visible_pixels,
        preferred_present_mode, shader_formats, straight_alpha_blend_state,
    };
    use sdl3_sys::everything::{
        SDL_GPU_BLENDFACTOR_ONE, SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
        SDL_GPU_BLENDFACTOR_SRC_ALPHA, SDL_GPU_BLENDOP_ADD, SDL_GPU_SHADERFORMAT_DXIL,
        SDL_GPU_SHADERFORMAT_METALLIB, SDL_GPU_SHADERFORMAT_SPIRV,
    };

    use crate::Frame;

    #[cfg(target_os = "macos")]
    use super::{NativeMultisampling, SdlGpuContext, last_error};
    #[cfg(target_os = "macos")]
    use crate::{
        Color, GraphicsMaterial, GraphicsResources, Mat4, Mesh, SceneEncoder, ScenePostProcess,
        SceneShadow, TextureAsset, Vec3,
    };
    #[cfg(target_os = "macos")]
    use sdl3_sys::everything::{
        SDL_CreateWindow, SDL_DestroyWindow, SDL_INIT_VIDEO, SDL_Init, SDL_Quit, SDL_WindowFlags,
    };

    #[test]
    fn reports_backend_shader_formats_in_stable_order() {
        assert_eq!(
            shader_formats(
                SDL_GPU_SHADERFORMAT_METALLIB
                    | SDL_GPU_SHADERFORMAT_SPIRV
                    | SDL_GPU_SHADERFORMAT_DXIL,
            ),
            vec![
                NativeShaderFormat::SpirV,
                NativeShaderFormat::Dxil,
                NativeShaderFormat::MetalLibrary,
            ]
        );
    }

    #[test]
    fn mailbox_is_preferred_with_tear_free_vsync_fallback() {
        assert_eq!(preferred_present_mode(true), NativePresentMode::Mailbox);
        assert_eq!(preferred_present_mode(false), NativePresentMode::Vsync);
    }

    #[test]
    fn platform_shader_backend_matches_native_target() {
        #[cfg(target_os = "linux")]
        assert_eq!(NativeShaderBackend::platform(), NativeShaderBackend::SpirV);
        #[cfg(target_os = "macos")]
        assert_eq!(
            NativeShaderBackend::platform(),
            NativeShaderBackend::MetalSource
        );
    }

    #[test]
    fn presentation_spirv_binaries_have_valid_headers() {
        for binary in [PRESENT_VERTEX_SPIRV, PRESENT_FRAGMENT_SPIRV] {
            assert_eq!(&binary[..4], &[0x03, 0x02, 0x23, 0x07]);
            assert_eq!(binary.len() % 4, 0);
        }
    }

    #[test]
    fn presentation_shader_declares_explicit_entrypoints_and_binding() {
        let source = std::str::from_utf8(PRESENT_METAL).expect("Metal source is UTF-8");
        assert!(source.contains("lantern_present_vertex"));
        assert!(source.contains("lantern_present_fragment"));
        assert!(source.contains("lantern_overlay_fragment"));
        assert!(source.contains("[[texture(0)]]"));
        assert!(source.contains("[[sampler(0)]]"));
        assert!(!source.to_ascii_lowercase().contains("wgsl"));
    }

    #[test]
    fn overlay_visibility_uses_argb_alpha_channel() {
        let mut frame = Frame::new(2, 1);
        frame.clear_transparent();
        frame.set_argb(0, 0, 0x00ff_ffff);
        assert!(!frame_has_visible_pixels(&frame));
        frame.set_argb(1, 0, 0x0100_0000);
        assert!(frame_has_visible_pixels(&frame));
    }

    #[test]
    fn overlay_pipeline_uses_straight_source_over_blending() {
        let blend = straight_alpha_blend_state();
        assert!(blend.enable_blend);
        assert!(blend.src_color_blendfactor == SDL_GPU_BLENDFACTOR_SRC_ALPHA);
        assert!(blend.dst_color_blendfactor == SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA);
        assert!(blend.color_blend_op == SDL_GPU_BLENDOP_ADD);
        assert!(blend.src_alpha_blendfactor == SDL_GPU_BLENDFACTOR_ONE);
        assert!(blend.dst_alpha_blendfactor == SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA);
    }

    #[test]
    fn frame_upload_size_is_checked() {
        assert_eq!(frame_byte_len(640, 360), Ok(921_600));
        assert!(frame_byte_len(u32::MAX, 2).is_err());
    }

    /// Exercises shader compilation, buffer/texture uploads, depth allocation,
    /// both scene pipelines, indexed drawing, and swapchain submission on a real
    /// Metal device. It is ignored in normal CI because SDL requires a desktop
    /// window and this test must run on the process main thread.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires an interactive macOS Metal desktop"]
    fn native_indexed_scene_metal_smoke() {
        assert!(
            unsafe { SDL_Init(SDL_INIT_VIDEO) },
            "{}",
            last_error("SDL init failed")
        );
        let window = unsafe {
            SDL_CreateWindow(
                c"Lantern native indexed-scene smoke".as_ptr(),
                480,
                320,
                SDL_WindowFlags::default(),
            )
        };
        assert!(
            !window.is_null(),
            "{}",
            last_error("window creation failed")
        );

        let result = (|| -> Result<(), String> {
            let mut gpu = SdlGpuContext::new(window.cast(), 8.0, NativeMultisampling::X4)?;
            let mut resources = GraphicsResources::new();
            let mesh = resources
                .insert_mesh(Mesh::cube(1.0, Color::WHITE))
                .map_err(|err| err.to_string())?;
            let texture = resources
                .insert_texture(TextureAsset::checkerboard(
                    32,
                    32,
                    4,
                    Color::rgb(196, 48, 38),
                    Color::rgb(238, 206, 152),
                ))
                .map_err(|err| err.to_string())?;
            let opaque = resources
                .insert_material(GraphicsMaterial {
                    texture: Some(texture),
                    specular: 0.35,
                    roughness: 0.5,
                    ..GraphicsMaterial::default()
                })
                .map_err(|err| err.to_string())?;
            let alpha = resources
                .insert_material(GraphicsMaterial {
                    albedo: Color::rgb(80, 140, 220),
                    opacity: 0.55,
                    ambient: 0.55,
                    ..GraphicsMaterial::default()
                })
                .map_err(|err| err.to_string())?;

            let eye = Vec3::new(0.0, 1.4, 4.5);
            let view_projection = Mat4::perspective(60.0_f32.to_radians(), 1.5, 0.1, 100.0)
                * Mat4::look_at(eye, Vec3::ZERO, Vec3::Y);
            let mut encoder = SceneEncoder::new(&resources);
            encoder
                .set_view(view_projection, Some(eye))
                .set_clear_color(Color::rgb(12, 18, 28));
            encoder.draw(mesh, opaque, Mat4::translation(Vec3::new(-0.65, 0.0, 0.0)));
            encoder.draw(
                mesh,
                alpha,
                Mat4::translation(Vec3::new(0.65, 0.15, 0.35))
                    * Mat4::scale(Vec3::new(0.75, 0.75, 0.75)),
            );
            let packet = encoder.finish().map_err(|err| err.to_string())?;
            // Exercise the legacy no-shadow packet first, then use the same
            // cached meshes/textures through the depth pass and PCF pipeline.
            while !gpu.begin_present_frame()? {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            gpu.present_scene(&packet, &resources, &[])?;
            let light_view_projection = Mat4::perspective(65.0_f32.to_radians(), 1.0, 0.1, 20.0)
                * Mat4::look_at(Vec3::new(4.0, 6.0, 3.0), Vec3::ZERO, Vec3::Y);
            let mut shadow_encoder = SceneEncoder::new(&resources);
            shadow_encoder
                .set_view(view_projection, Some(eye))
                .set_clear_color(Color::rgb(12, 18, 28))
                .set_post_process(Some(ScenePostProcess {
                    exposure_ev: 1.0,
                    ..ScenePostProcess::default()
                }))
                .set_shadow(Some(SceneShadow::directional(light_view_projection)));
            shadow_encoder.draw(mesh, opaque, Mat4::translation(Vec3::new(-0.65, 0.0, 0.0)));
            shadow_encoder.draw(
                mesh,
                alpha,
                Mat4::translation(Vec3::new(0.65, 0.15, 0.35))
                    * Mat4::scale(Vec3::new(0.75, 0.75, 0.75)),
            );
            let shadow_packet = shadow_encoder.finish().map_err(|err| err.to_string())?;
            while !gpu.begin_present_frame()? {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            gpu.present_scene(&shadow_packet, &resources, &[])?;
            let mut overlay = Frame::new(480, 320);
            overlay.clear_transparent();
            overlay.rect(8, 8, 48, 32, Color::rgb(255, 0, 255));
            while !gpu.begin_present_frame()? {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let capture = gpu
                .present_scene_with_overlay_capture(
                    &shadow_packet,
                    &resources,
                    &[],
                    &overlay,
                    true,
                )?
                .ok_or_else(|| "interactive Metal capture produced no drawable".to_string())?;
            if capture.width() == 0
                || capture.height() == 0
                || capture.rgba().len() != capture.width() * capture.height() * 4
            {
                return Err("interactive Metal capture returned invalid dimensions".to_string());
            }
            if !capture
                .rgba()
                .chunks_exact(4)
                .any(|pixel| pixel[0] > 200 && pixel[1] < 80 && pixel[2] > 200)
            {
                return Err("interactive Metal capture omitted the final CPU overlay".to_string());
            }
            Ok(())
        })();

        unsafe {
            SDL_DestroyWindow(window);
            SDL_Quit();
        }
        result.expect("native indexed-scene Metal smoke failed");
    }
}
