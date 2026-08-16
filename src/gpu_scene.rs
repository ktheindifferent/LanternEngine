//! SDL GPU implementation of Lantern's backend-neutral indexed scene packet.
//!
//! This module deliberately owns raw SDL GPU objects and selects Lantern's MSL
//! pack on macOS or its precompiled SPIR-V pack on Linux.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{copy_nonoverlapping, null_mut};

use sdl3_sys::everything::*;

use crate::gpu_post::{
    GpuPostUniform, POST_FRAGMENT_SAMPLER_COUNT, POST_FRAGMENT_SPIRV,
    POST_FRAGMENT_UNIFORM_BUFFER_COUNT, POST_METAL_SOURCE, POST_UNIFORM_SLOT, POST_VERTEX_SPIRV,
};
use crate::gpu_shader::{
    GpuDrawUniform, GpuFrameUniform, GpuShadowDrawUniform, GpuShadowFrameUniform, GpuVertex,
    SCENE_BASE_COLOR_TEXTURE_SLOT, SCENE_COLOR_ATTRIBUTE, SCENE_COLOR_OFFSET,
    SCENE_DRAW_UNIFORM_SLOT, SCENE_FRAGMENT_SAMPLER_COUNT, SCENE_FRAGMENT_SPIRV,
    SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT, SCENE_METAL_SOURCE, SCENE_NORMAL_ATTRIBUTE,
    SCENE_NORMAL_OFFSET, SCENE_POSITION_ATTRIBUTE, SCENE_POSITION_OFFSET,
    SCENE_SHADOW_FRAGMENT_SAMPLER_COUNT, SCENE_SHADOW_FRAGMENT_SPIRV, SCENE_SHADOW_SAMPLER_SLOT,
    SCENE_UV_ATTRIBUTE, SCENE_UV_OFFSET, SCENE_VERTEX_BUFFER_SLOT, SCENE_VERTEX_SPIRV,
    SCENE_VERTEX_STRIDE, SCENE_VERTEX_UNIFORM_BUFFER_COUNT, SHADOW_DRAW_UNIFORM_SLOT,
    SHADOW_FRAGMENT_DRAW_UNIFORM_SLOT, SHADOW_FRAGMENT_SAMPLER_COUNT, SHADOW_FRAGMENT_SPIRV,
    SHADOW_FRAGMENT_UNIFORM_BUFFER_COUNT, SHADOW_FRAME_UNIFORM_SLOT, SHADOW_METAL_SOURCE,
    SHADOW_VERTEX_SPIRV, SHADOW_VERTEX_UNIFORM_BUFFER_COUNT,
};
use crate::graphics::GraphicsResourceStamp;
use crate::{
    FrameCapture, GraphicsMaterial, GraphicsRenderTexture, GraphicsResources, Mesh, MeshHandle,
    NativeMultisampling, PbrAlphaMode, PbrTextureBinding, ResourceRevision, SceneDraw,
    SceneModelDraw, ScenePacket, TextureAsset, TextureFilter, TextureHandle,
};

use super::{
    NativeShaderBackend, PendingSwapchainFrame, SdlSceneOverlay, SdlScenePresentation, last_error,
};

#[path = "gpu_scene/model.rs"]
mod model;
#[path = "gpu_scene/targets.rs"]
mod targets;
use model::{
    DeformationIdentity, ModelFaceMode, NativeModelGeometry, NativeModelRenderer, model_face_mode,
};
use targets::take_inactive_targets;

const HDR_SCENE_FORMAT: SDL_GPUTextureFormat = SDL_GPU_TEXTUREFORMAT_R16G16B16A16_FLOAT;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct MeshCacheKey {
    handle: MeshHandle,
    revision: ResourceRevision,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct TextureCacheKey {
    handle: TextureHandle,
    revision: ResourceRevision,
    color_space: TextureColorSpace,
    mipmapped: bool,
}

fn mesh_cache_key_is_current(key: MeshCacheKey, resources: &GraphicsResources) -> bool {
    resources.mesh_revision(key.handle) == Some(key.revision)
}

fn texture_cache_key_is_current(key: TextureCacheKey, resources: &GraphicsResources) -> bool {
    resources.texture_revision(key.handle) == Some(key.revision)
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum TextureColorSpace {
    Linear,
    Srgb,
}

impl TextureColorSpace {
    fn format(self) -> SDL_GPUTextureFormat {
        match self {
            Self::Linear => SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM,
            Self::Srgb => SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM_SRGB,
        }
    }
}

#[derive(Clone, Copy)]
struct CachedMesh {
    vertex_buffer: *mut SDL_GPUBuffer,
    index_buffer: *mut SDL_GPUBuffer,
    index_count: u32,
}

#[derive(Clone, Copy)]
struct CachedTexture {
    texture: *mut SDL_GPUTexture,
    has_alpha: bool,
    has_translucency: bool,
}

#[derive(Clone, Copy)]
struct CachedRenderTexture {
    texture: *mut SDL_GPUTexture,
    multisample_texture: *mut SDL_GPUTexture,
    depth_texture: *mut SDL_GPUTexture,
    width: u32,
    height: u32,
    format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    fallback_revision: ResourceRevision,
}

impl CachedRenderTexture {
    fn sampled(self) -> CachedTexture {
        CachedTexture {
            texture: self.texture,
            has_alpha: false,
            has_translucency: false,
        }
    }
}

#[derive(Clone, Copy)]
struct SceneSamplers {
    nearest: *mut SDL_GPUSampler,
    linear: *mut SDL_GPUSampler,
    trilinear: *mut SDL_GPUSampler,
}

#[derive(Clone, Copy)]
struct PreparedMaterialTextures {
    base_color: CachedTexture,
    normal: CachedTexture,
    orm: CachedTexture,
    emissive: CachedTexture,
    occlusion: CachedTexture,
}

enum PreparedGeometry {
    Static(CachedMesh),
    Model(NativeModelGeometry),
}

impl PreparedGeometry {
    fn vertex_buffer(&self) -> *mut SDL_GPUBuffer {
        match self {
            Self::Static(mesh) => mesh.vertex_buffer,
            Self::Model(model) => model.primitive.vertex_buffer,
        }
    }

    fn index_buffer(&self) -> *mut SDL_GPUBuffer {
        match self {
            Self::Static(mesh) => mesh.index_buffer,
            Self::Model(model) => model.primitive.index_buffer,
        }
    }

    fn index_count(&self) -> u32 {
        match self {
            Self::Static(mesh) => mesh.index_count,
            Self::Model(model) => model.primitive.index_count,
        }
    }

    fn is_model(&self) -> bool {
        matches!(self, Self::Model(_))
    }

    fn bind_deformation(
        &self,
        command_buffer: *mut SDL_GPUCommandBuffer,
        pass: *mut SDL_GPURenderPass,
    ) {
        if let Self::Model(model) = self {
            model.bind(command_buffer, pass);
        }
    }
}

struct PreparedDraw {
    geometry: PreparedGeometry,
    textures: PreparedMaterialTextures,
    sampler: *mut SDL_GPUSampler,
    uniform: GpuDrawUniform,
    shadow_uniform: GpuShadowDrawUniform,
    blend: bool,
    model_face_mode: Option<ModelFaceMode>,
    submission_index: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorPipelineKey {
    Static { blend: bool },
    Model { blend: bool, face: ModelFaceMode },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShadowPipelineKey {
    Static,
    Model(ModelFaceMode),
}

impl PreparedDraw {
    fn color_pipeline_key(&self) -> ColorPipelineKey {
        match self.model_face_mode {
            Some(face) => ColorPipelineKey::Model {
                blend: self.blend,
                face,
            },
            None => ColorPipelineKey::Static { blend: self.blend },
        }
    }

    fn shadow_pipeline_key(&self) -> ShadowPipelineKey {
        match self.model_face_mode {
            Some(face) => ShadowPipelineKey::Model(face),
            None => ShadowPipelineKey::Static,
        }
    }
}

/// Raw resource state owned by [`super::SdlGpuContext`].
///
/// It intentionally has no `Drop` implementation: the parent must release it
/// before destroying the SDL GPU device.
pub(super) struct SdlSceneRenderer {
    shader_backend: NativeShaderBackend,
    opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    alpha_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_alpha_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_depth_pipeline: *mut SDL_GPUGraphicsPipeline,
    nearest_sampler: *mut SDL_GPUSampler,
    linear_sampler: *mut SDL_GPUSampler,
    trilinear_sampler: *mut SDL_GPUSampler,
    shadow_sampler: *mut SDL_GPUSampler,
    white_texture: *mut SDL_GPUTexture,
    post_pipeline: *mut SDL_GPUGraphicsPipeline,
    post_pipeline_format: SDL_GPUTextureFormat,
    post_sampler: *mut SDL_GPUSampler,
    post_texture: *mut SDL_GPUTexture,
    post_width: u32,
    post_height: u32,
    multisample_color_texture: *mut SDL_GPUTexture,
    multisample_color_width: u32,
    multisample_color_height: u32,
    multisample_color_format: SDL_GPUTextureFormat,
    depth_texture: *mut SDL_GPUTexture,
    depth_width: u32,
    depth_height: u32,
    depth_format: SDL_GPUTextureFormat,
    shadow_texture: *mut SDL_GPUTexture,
    shadow_resolution: u32,
    shadow_depth_format: SDL_GPUTextureFormat,
    swapchain_format: SDL_GPUTextureFormat,
    requested_multisampling: NativeMultisampling,
    multisampling: NativeMultisampling,
    pipeline_multisampling: NativeMultisampling,
    model: NativeModelRenderer,
    capture_texture: *mut SDL_GPUTexture,
    capture_download: *mut SDL_GPUTransferBuffer,
    capture_width: u32,
    capture_height: u32,
    capture_format: SDL_GPUTextureFormat,
    meshes: HashMap<MeshCacheKey, CachedMesh>,
    textures: HashMap<TextureCacheKey, CachedTexture>,
    render_textures: HashMap<TextureHandle, CachedRenderTexture>,
    resource_stamp: Option<GraphicsResourceStamp>,
}

impl Default for SdlSceneRenderer {
    fn default() -> Self {
        Self {
            shader_backend: NativeShaderBackend::platform(),
            opaque_pipeline: null_mut(),
            alpha_pipeline: null_mut(),
            shadow_opaque_pipeline: null_mut(),
            shadow_alpha_pipeline: null_mut(),
            shadow_depth_pipeline: null_mut(),
            nearest_sampler: null_mut(),
            linear_sampler: null_mut(),
            trilinear_sampler: null_mut(),
            shadow_sampler: null_mut(),
            white_texture: null_mut(),
            post_pipeline: null_mut(),
            post_pipeline_format: SDL_GPUTextureFormat::INVALID,
            post_sampler: null_mut(),
            post_texture: null_mut(),
            post_width: 0,
            post_height: 0,
            multisample_color_texture: null_mut(),
            multisample_color_width: 0,
            multisample_color_height: 0,
            multisample_color_format: SDL_GPUTextureFormat::INVALID,
            depth_texture: null_mut(),
            depth_width: 0,
            depth_height: 0,
            depth_format: SDL_GPUTextureFormat::INVALID,
            shadow_texture: null_mut(),
            shadow_resolution: 0,
            shadow_depth_format: SDL_GPUTextureFormat::INVALID,
            swapchain_format: SDL_GPUTextureFormat::INVALID,
            requested_multisampling: NativeMultisampling::Off,
            multisampling: NativeMultisampling::Off,
            pipeline_multisampling: NativeMultisampling::Off,
            model: NativeModelRenderer::default(),
            capture_texture: null_mut(),
            capture_download: null_mut(),
            capture_width: 0,
            capture_height: 0,
            capture_format: SDL_GPUTextureFormat::INVALID,
            meshes: HashMap::new(),
            textures: HashMap::new(),
            render_textures: HashMap::new(),
            resource_stamp: None,
        }
    }
}

impl SdlSceneRenderer {
    pub(super) fn initialize(
        &mut self,
        device: *mut SDL_GPUDevice,
        swapchain_format: SDL_GPUTextureFormat,
        texture_anisotropy: f32,
        native_multisampling: NativeMultisampling,
        shader_backend: NativeShaderBackend,
    ) -> Result<(), String> {
        self.shader_backend = shader_backend;
        self.requested_multisampling = native_multisampling;
        self.depth_format =
            choose_depth_format(device, swapchain_format, self.requested_multisampling)?;
        let samplers = create_scene_samplers(device, texture_anisotropy)?;
        self.nearest_sampler = samplers.nearest;
        self.linear_sampler = samplers.linear;
        self.trilinear_sampler = samplers.trilinear;

        self.white_texture = upload_texture_rgba(
            device,
            1,
            1,
            &[255, 255, 255, 255],
            TextureColorSpace::Linear,
            false,
        )?;
        self.ensure_pipelines(device, swapchain_format)
    }

    pub(super) fn multisampling(&self) -> NativeMultisampling {
        self.multisampling
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn present(
        &mut self,
        device: *mut SDL_GPUDevice,
        window: *mut SDL_Window,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        render_textures: &[GraphicsRenderTexture],
        overlay: Option<SdlSceneOverlay>,
        capture: Option<SdlScenePresentation>,
        pending_frame: PendingSwapchainFrame,
    ) -> Result<Option<FrameCapture>, String> {
        // Engine-facing submission construction verifies the packet's resource
        // stamp (and performs a full revision walk when it changed) immediately
        // before this private backend is called. Avoid another packet walk on
        // the latency-sensitive presentation path.
        let post_process = packet.post_process();
        let command_buffer = pending_frame.command_buffer();

        let swapchain_format = unsafe { SDL_GetGPUSwapchainTextureFormat(device, window) };
        if swapchain_format == SDL_GPUTextureFormat::INVALID {
            let err = last_error("SDL GPU returned an invalid swapchain format");
            return Err(pending_frame.submit_after_error(err));
        }
        let scene_color_format = if post_process.is_some() {
            HDR_SCENE_FORMAT
        } else {
            swapchain_format
        };
        if post_process.is_some()
            && let Err(err) = self.ensure_post_support(device, swapchain_format)
        {
            return Err(pending_frame.submit_after_error(err));
        }
        if let Err(err) = self.ensure_pipelines(device, scene_color_format) {
            return Err(pending_frame.submit_after_error(err));
        }
        let any_shadow = packet.shadow().is_some()
            || render_textures
                .iter()
                .any(|render_texture| render_texture.packet().shadow().is_some());
        let any_models = !packet.model_draws().is_empty()
            || render_textures
                .iter()
                .any(|render_texture| !render_texture.packet().model_draws().is_empty());
        if any_shadow && let Err(err) = self.ensure_shadow_support(device, scene_color_format) {
            return Err(pending_frame.submit_after_error(err));
        }
        if any_models {
            if let Err(err) = self.model.ensure_color_pipelines(
                device,
                scene_color_format,
                self.depth_format,
                self.multisampling,
                any_shadow,
                self.shader_backend,
            ) {
                return Err(pending_frame.submit_after_error(err));
            }
            if any_shadow
                && let Err(err) = self.model.ensure_shadow_depth_pipeline(
                    device,
                    self.shadow_depth_format,
                    self.shader_backend,
                )
            {
                return Err(pending_frame.submit_after_error(err));
            }
        }

        if let Some(overlay) = overlay {
            let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
            if copy_pass.is_null() {
                let err = last_error("SDL GPU overlay copy-pass creation failed");
                return Err(pending_frame.submit_after_error(err));
            }
            let source = SDL_GPUTextureTransferInfo {
                transfer_buffer: overlay.upload,
                offset: 0,
                pixels_per_row: overlay.width,
                rows_per_layer: overlay.height,
            };
            let destination = SDL_GPUTextureRegion {
                texture: overlay.texture,
                mip_level: 0,
                layer: 0,
                x: 0,
                y: 0,
                z: 0,
                w: overlay.width,
                h: overlay.height,
                d: 1,
            };
            unsafe {
                SDL_UploadToGPUTexture(copy_pass, &source, &destination, true);
                SDL_EndGPUCopyPass(copy_pass);
            }
        }

        let target = pending_frame.target;
        let width = pending_frame.width;
        let height = pending_frame.height;

        // Once acquisition succeeds SDL forbids cancelling this command buffer,
        // even when a minimized window yields no drawable texture.
        if target.is_null() || width == 0 || height == 0 {
            pending_frame.submit("empty native scene")?;
            return Ok(None);
        }
        if let Err(err) = self.ensure_depth_target(device, width, height) {
            return Err(pending_frame.submit_after_error(err));
        }
        if post_process.is_some()
            && let Err(err) = self.ensure_post_target(device, width, height)
        {
            return Err(pending_frame.submit_after_error(err));
        }
        let multisample_target = if self.multisampling == NativeMultisampling::Off {
            Ok(())
        } else {
            self.ensure_multisample_color_target(device, width, height, scene_color_format)
        };
        if let Err(err) = multisample_target {
            return Err(pending_frame.submit_after_error(err));
        }
        let capture_layout = if capture.is_some() {
            let layout = match CaptureLayout::new(swapchain_format, width, height) {
                Ok(layout) => layout,
                Err(err) => return Err(pending_frame.submit_after_error(err)),
            };
            if let Err(err) =
                self.ensure_capture_target(device, width, height, swapchain_format, layout)
            {
                return Err(pending_frame.submit_after_error(err));
            }
            Some(layout)
        } else {
            None
        };
        let final_target = if capture_layout.is_some() {
            self.capture_texture
        } else {
            target
        };
        let scene_target = if post_process.is_some() {
            self.post_texture
        } else {
            final_target
        };

        self.model.begin_frame();
        let resource_stamp = resources.validation_stamp();
        if self.resource_stamp != Some(resource_stamp) {
            self.model
                .prune(device, |handle| resources.model_revision(handle));
            self.prune_stale_resources(device, resources);
            self.resource_stamp = Some(resource_stamp);
        }
        self.prune_render_texture_targets(device, render_textures, resources);

        let no_render_texture_overrides = HashMap::new();
        let mut render_texture_overrides = HashMap::with_capacity(render_textures.len());
        let mut frame_deformations = HashMap::new();
        for (render_texture_index, render_texture) in render_textures.iter().enumerate() {
            let target = match self.ensure_render_texture_target(
                device,
                render_texture,
                scene_color_format,
                resources,
            ) {
                Ok(target) => target,
                Err(err) => {
                    return Err(pending_frame.submit_after_error(format!(
                        "render texture {render_texture_index} allocation failed: {err}"
                    )));
                }
            };
            let target_packet = render_texture.packet();
            let prepared = match self.prepare_draws(
                device,
                command_buffer,
                target_packet,
                resources,
                &no_render_texture_overrides,
                &mut frame_deformations,
            ) {
                Ok(prepared) => prepared,
                Err(err) => {
                    return Err(pending_frame.submit_after_error(format!(
                        "render texture {render_texture_index} draw preparation failed: {err}"
                    )));
                }
            };
            if let Err(err) = self.record_render_texture_packet(
                device,
                command_buffer,
                target_packet,
                &prepared,
                target,
            ) {
                return Err(pending_frame.submit_after_error(format!(
                    "render texture {render_texture_index} pass failed: {err}"
                )));
            }
            render_texture_overrides.insert(render_texture.texture(), target.sampled());
        }

        let frame_uniform = match GpuFrameUniform::from_scene_packet(packet) {
            Ok(frame_uniform) => frame_uniform,
            Err(err) => {
                return Err(pending_frame
                    .submit_after_error(format!("native scene uniform packing failed: {err}")));
            }
        };
        let prepared = match self.prepare_draws(
            device,
            command_buffer,
            packet,
            resources,
            &render_texture_overrides,
            &mut frame_deformations,
        ) {
            Ok(prepared) => prepared,
            Err(err) => return Err(pending_frame.submit_after_error(err)),
        };

        let shadow_frame = GpuShadowFrameUniform::from_scene_packet(packet);
        if let Some(shadow) = packet.shadow() {
            if let Err(err) = self.ensure_shadow_target(device, shadow.settings.resolution) {
                return Err(pending_frame.submit_after_error(err));
            }
            if let Some(shadow_frame) = shadow_frame {
                push_vertex_uniform(command_buffer, SHADOW_FRAME_UNIFORM_SLOT, &shadow_frame);
                let shadow_depth_target = SDL_GPUDepthStencilTargetInfo {
                    texture: self.shadow_texture,
                    clear_depth: 1.0,
                    load_op: SDL_GPU_LOADOP_CLEAR,
                    store_op: SDL_GPU_STOREOP_STORE,
                    stencil_load_op: SDL_GPU_LOADOP_DONT_CARE,
                    stencil_store_op: SDL_GPU_STOREOP_DONT_CARE,
                    cycle: true,
                    ..Default::default()
                };
                let shadow_pass = unsafe {
                    SDL_BeginGPURenderPass(
                        command_buffer,
                        std::ptr::null(),
                        0,
                        &shadow_depth_target,
                    )
                };
                if shadow_pass.is_null() {
                    let err = last_error("SDL GPU shadow render-pass creation failed");
                    return Err(pending_frame.submit_after_error(err));
                }
                let mut bound_pipeline = None;
                for draw in &prepared {
                    let pipeline_key = draw.shadow_pipeline_key();
                    if bound_pipeline != Some(pipeline_key) {
                        let pipeline = match pipeline_key {
                            ShadowPipelineKey::Static => self.shadow_depth_pipeline,
                            ShadowPipelineKey::Model(face) => {
                                self.model.shadow_depth_pipeline(face)
                            }
                        };
                        unsafe { SDL_BindGPUGraphicsPipeline(shadow_pass, pipeline) };
                        bound_pipeline = Some(pipeline_key);
                    }
                    let vertex_binding = SDL_GPUBufferBinding {
                        buffer: draw.geometry.vertex_buffer(),
                        offset: 0,
                    };
                    let index_binding = SDL_GPUBufferBinding {
                        buffer: draw.geometry.index_buffer(),
                        offset: 0,
                    };
                    let texture_binding = SDL_GPUTextureSamplerBinding {
                        texture: draw.textures.base_color.texture,
                        sampler: draw.sampler,
                    };
                    push_vertex_uniform(
                        command_buffer,
                        SHADOW_DRAW_UNIFORM_SLOT,
                        &draw.shadow_uniform,
                    );
                    push_fragment_uniform(
                        command_buffer,
                        SHADOW_FRAGMENT_DRAW_UNIFORM_SLOT,
                        &draw.shadow_uniform,
                    );
                    draw.geometry.bind_deformation(command_buffer, shadow_pass);
                    unsafe {
                        SDL_BindGPUVertexBuffers(
                            shadow_pass,
                            SCENE_VERTEX_BUFFER_SLOT,
                            &vertex_binding,
                            1,
                        );
                        SDL_BindGPUIndexBuffer(
                            shadow_pass,
                            &index_binding,
                            SDL_GPU_INDEXELEMENTSIZE_32BIT,
                        );
                        SDL_BindGPUFragmentSamplers(
                            shadow_pass,
                            SCENE_BASE_COLOR_TEXTURE_SLOT,
                            &texture_binding,
                            1,
                        );
                        SDL_DrawGPUIndexedPrimitives(
                            shadow_pass,
                            draw.geometry.index_count(),
                            1,
                            0,
                            0,
                            0,
                        );
                    }
                }
                unsafe { SDL_EndGPURenderPass(shadow_pass) };
            }
        }

        push_vertex_uniform(command_buffer, 0, &frame_uniform);
        push_fragment_uniform(command_buffer, 0, &frame_uniform);

        let clear_color =
            scene_clear_color(packet.environment().clear_color, post_process.is_some());
        let color_target = scene_color_target(
            self.multisample_color_texture,
            scene_target,
            clear_color,
            self.multisampling,
        );
        let depth_target = SDL_GPUDepthStencilTargetInfo {
            texture: self.depth_texture,
            clear_depth: 1.0,
            load_op: SDL_GPU_LOADOP_CLEAR,
            store_op: SDL_GPU_STOREOP_DONT_CARE,
            stencil_load_op: SDL_GPU_LOADOP_DONT_CARE,
            stencil_store_op: SDL_GPU_STOREOP_DONT_CARE,
            cycle: true,
            ..Default::default()
        };
        let pass =
            unsafe { SDL_BeginGPURenderPass(command_buffer, &color_target, 1, &depth_target) };
        if pass.is_null() {
            let err = last_error("SDL GPU indexed-scene render-pass creation failed");
            return Err(pending_frame.submit_after_error(err));
        }

        let mut bound_pipeline = None;
        for draw in &prepared {
            let pipeline_key = draw.color_pipeline_key();
            if bound_pipeline != Some(pipeline_key) {
                let pipeline = match pipeline_key {
                    ColorPipelineKey::Model { blend, face } => {
                        self.model
                            .color_pipeline(blend, shadow_frame.is_some(), face)
                    }
                    ColorPipelineKey::Static { blend: true } => {
                        if shadow_frame.is_some() {
                            self.shadow_alpha_pipeline
                        } else {
                            self.alpha_pipeline
                        }
                    }
                    ColorPipelineKey::Static { blend: false } => {
                        if shadow_frame.is_some() {
                            self.shadow_opaque_pipeline
                        } else {
                            self.opaque_pipeline
                        }
                    }
                };
                unsafe { SDL_BindGPUGraphicsPipeline(pass, pipeline) };
                bound_pipeline = Some(pipeline_key);
            }

            let vertex_binding = SDL_GPUBufferBinding {
                buffer: draw.geometry.vertex_buffer(),
                offset: 0,
            };
            let index_binding = SDL_GPUBufferBinding {
                buffer: draw.geometry.index_buffer(),
                offset: 0,
            };
            let material_bindings = [
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.base_color.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.normal.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.orm.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.emissive.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.occlusion.texture,
                    sampler: draw.sampler,
                },
            ];
            push_vertex_uniform(command_buffer, SCENE_DRAW_UNIFORM_SLOT, &draw.uniform);
            push_fragment_uniform(command_buffer, SCENE_DRAW_UNIFORM_SLOT, &draw.uniform);
            draw.geometry.bind_deformation(command_buffer, pass);
            unsafe {
                SDL_BindGPUVertexBuffers(pass, SCENE_VERTEX_BUFFER_SLOT, &vertex_binding, 1);
                SDL_BindGPUIndexBuffer(pass, &index_binding, SDL_GPU_INDEXELEMENTSIZE_32BIT);
                SDL_BindGPUFragmentSamplers(
                    pass,
                    SCENE_BASE_COLOR_TEXTURE_SLOT,
                    material_bindings.as_ptr(),
                    if draw.geometry.is_model() { 5 } else { 4 },
                );
                if shadow_frame.is_some() {
                    let shadow_binding = SDL_GPUTextureSamplerBinding {
                        texture: self.shadow_texture,
                        sampler: self.shadow_sampler,
                    };
                    SDL_BindGPUFragmentSamplers(
                        pass,
                        if draw.geometry.is_model() {
                            5
                        } else {
                            SCENE_SHADOW_SAMPLER_SLOT
                        },
                        &shadow_binding,
                        1,
                    );
                }
                SDL_DrawGPUIndexedPrimitives(pass, draw.geometry.index_count(), 1, 0, 0, 0);
            }
        }

        unsafe { SDL_EndGPURenderPass(pass) };

        if let Some(post_process) = post_process {
            let color_target = SDL_GPUColorTargetInfo {
                texture: final_target,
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
            let post_pass =
                unsafe { SDL_BeginGPURenderPass(command_buffer, &color_target, 1, null_mut()) };
            if post_pass.is_null() {
                let err = last_error("SDL GPU HDR post render-pass creation failed");
                return Err(pending_frame.submit_after_error(err));
            }
            let binding = SDL_GPUTextureSamplerBinding {
                texture: self.post_texture,
                sampler: self.post_sampler,
            };
            let uniform = GpuPostUniform::new(post_process, width, height);
            push_fragment_uniform(command_buffer, POST_UNIFORM_SLOT, &uniform);
            unsafe {
                SDL_BindGPUGraphicsPipeline(post_pass, self.post_pipeline);
                SDL_BindGPUFragmentSamplers(post_pass, 0, &binding, 1);
                SDL_DrawGPUPrimitives(post_pass, 3, 1, 0, 0);
                SDL_EndGPURenderPass(post_pass);
            }
        }

        if let Some(overlay) = overlay {
            let color_target = SDL_GPUColorTargetInfo {
                texture: final_target,
                load_op: SDL_GPU_LOADOP_LOAD,
                store_op: SDL_GPU_STOREOP_STORE,
                ..Default::default()
            };
            let overlay_pass =
                unsafe { SDL_BeginGPURenderPass(command_buffer, &color_target, 1, null_mut()) };
            if overlay_pass.is_null() {
                let err = last_error("SDL GPU overlay render-pass creation failed");
                return Err(pending_frame.submit_after_error(err));
            }
            let binding = SDL_GPUTextureSamplerBinding {
                texture: overlay.texture,
                sampler: overlay.sampler,
            };
            unsafe {
                SDL_BindGPUGraphicsPipeline(overlay_pass, overlay.pipeline);
                SDL_BindGPUFragmentSamplers(overlay_pass, 0, &binding, 1);
                SDL_DrawGPUPrimitives(overlay_pass, 3, 1, 0, 0);
                SDL_EndGPURenderPass(overlay_pass);
            }
        }

        let Some((presentation, layout)) = capture.zip(capture_layout) else {
            pending_frame.submit("native indexed scene")?;
            return Ok(None);
        };

        let present_target = SDL_GPUColorTargetInfo {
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
        let present_pass =
            unsafe { SDL_BeginGPURenderPass(command_buffer, &present_target, 1, null_mut()) };
        if present_pass.is_null() {
            let err = last_error("SDL GPU capture presentation pass creation failed");
            return Err(pending_frame.submit_after_error(err));
        }
        let capture_binding = SDL_GPUTextureSamplerBinding {
            texture: self.capture_texture,
            sampler: presentation.sampler,
        };
        unsafe {
            SDL_BindGPUGraphicsPipeline(present_pass, presentation.pipeline);
            SDL_BindGPUFragmentSamplers(present_pass, 0, &capture_binding, 1);
            SDL_DrawGPUPrimitives(present_pass, 3, 1, 0, 0);
            SDL_EndGPURenderPass(present_pass);
        }

        let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
        if copy_pass.is_null() {
            let err = last_error("SDL GPU capture copy-pass creation failed");
            return Err(pending_frame.submit_after_error(err));
        }
        let source = SDL_GPUTextureRegion {
            texture: self.capture_texture,
            mip_level: 0,
            layer: 0,
            x: 0,
            y: 0,
            z: 0,
            w: width,
            h: height,
            d: 1,
        };
        let destination = SDL_GPUTextureTransferInfo {
            transfer_buffer: self.capture_download,
            offset: 0,
            pixels_per_row: layout.pixels_per_row,
            rows_per_layer: height,
        };
        unsafe {
            SDL_DownloadFromGPUTexture(copy_pass, &source, &destination);
            SDL_EndGPUCopyPass(copy_pass);
        }

        submit_and_read_capture(
            device,
            pending_frame.into_command_buffer(),
            self.capture_download,
            width,
            height,
            layout,
        )
        .map(Some)
    }

    fn record_render_texture_packet(
        &mut self,
        device: *mut SDL_GPUDevice,
        command_buffer: *mut SDL_GPUCommandBuffer,
        packet: &ScenePacket,
        prepared: &[PreparedDraw],
        target: CachedRenderTexture,
    ) -> Result<(), String> {
        let mut frame_uniform = GpuFrameUniform::from_scene_packet(packet)
            .map_err(|err| format!("native scene uniform packing failed: {err}"))?;
        // A render texture is sampled by a later scene pass, not presented.
        // Preserve linear light in both the HDR and compatibility paths; the
        // main packet performs the sole linear-to-sRGB/tone-map conversion.
        frame_uniform.post_parameters[0] = 1.0;
        let shadow_frame = GpuShadowFrameUniform::from_scene_packet(packet);
        if let Some(shadow) = packet.shadow() {
            self.ensure_shadow_target(device, shadow.settings.resolution)?;
            if let Some(shadow_frame) = shadow_frame {
                push_vertex_uniform(command_buffer, SHADOW_FRAME_UNIFORM_SLOT, &shadow_frame);
                let shadow_depth_target = SDL_GPUDepthStencilTargetInfo {
                    texture: self.shadow_texture,
                    clear_depth: 1.0,
                    load_op: SDL_GPU_LOADOP_CLEAR,
                    store_op: SDL_GPU_STOREOP_STORE,
                    stencil_load_op: SDL_GPU_LOADOP_DONT_CARE,
                    stencil_store_op: SDL_GPU_STOREOP_DONT_CARE,
                    cycle: true,
                    ..Default::default()
                };
                let shadow_pass = unsafe {
                    SDL_BeginGPURenderPass(
                        command_buffer,
                        std::ptr::null(),
                        0,
                        &shadow_depth_target,
                    )
                };
                if shadow_pass.is_null() {
                    return Err(last_error(
                        "SDL GPU render-texture shadow render-pass creation failed",
                    ));
                }
                let mut bound_pipeline = None;
                for draw in prepared {
                    let pipeline_key = draw.shadow_pipeline_key();
                    if bound_pipeline != Some(pipeline_key) {
                        let pipeline = match pipeline_key {
                            ShadowPipelineKey::Static => self.shadow_depth_pipeline,
                            ShadowPipelineKey::Model(face) => {
                                self.model.shadow_depth_pipeline(face)
                            }
                        };
                        unsafe { SDL_BindGPUGraphicsPipeline(shadow_pass, pipeline) };
                        bound_pipeline = Some(pipeline_key);
                    }
                    let vertex_binding = SDL_GPUBufferBinding {
                        buffer: draw.geometry.vertex_buffer(),
                        offset: 0,
                    };
                    let index_binding = SDL_GPUBufferBinding {
                        buffer: draw.geometry.index_buffer(),
                        offset: 0,
                    };
                    let texture_binding = SDL_GPUTextureSamplerBinding {
                        texture: draw.textures.base_color.texture,
                        sampler: draw.sampler,
                    };
                    push_vertex_uniform(
                        command_buffer,
                        SHADOW_DRAW_UNIFORM_SLOT,
                        &draw.shadow_uniform,
                    );
                    push_fragment_uniform(
                        command_buffer,
                        SHADOW_FRAGMENT_DRAW_UNIFORM_SLOT,
                        &draw.shadow_uniform,
                    );
                    draw.geometry.bind_deformation(command_buffer, shadow_pass);
                    unsafe {
                        SDL_BindGPUVertexBuffers(
                            shadow_pass,
                            SCENE_VERTEX_BUFFER_SLOT,
                            &vertex_binding,
                            1,
                        );
                        SDL_BindGPUIndexBuffer(
                            shadow_pass,
                            &index_binding,
                            SDL_GPU_INDEXELEMENTSIZE_32BIT,
                        );
                        SDL_BindGPUFragmentSamplers(
                            shadow_pass,
                            SCENE_BASE_COLOR_TEXTURE_SLOT,
                            &texture_binding,
                            1,
                        );
                        SDL_DrawGPUIndexedPrimitives(
                            shadow_pass,
                            draw.geometry.index_count(),
                            1,
                            0,
                            0,
                            0,
                        );
                    }
                }
                unsafe { SDL_EndGPURenderPass(shadow_pass) };
            }
        }

        push_vertex_uniform(command_buffer, 0, &frame_uniform);
        push_fragment_uniform(command_buffer, 0, &frame_uniform);
        let clear_color = scene_clear_color(packet.environment().clear_color, true);
        let color_target = render_texture_color_target(
            target.multisample_texture,
            target.texture,
            clear_color,
            target.multisampling,
        );
        let depth_target = SDL_GPUDepthStencilTargetInfo {
            texture: target.depth_texture,
            clear_depth: 1.0,
            load_op: SDL_GPU_LOADOP_CLEAR,
            store_op: SDL_GPU_STOREOP_DONT_CARE,
            stencil_load_op: SDL_GPU_LOADOP_DONT_CARE,
            stencil_store_op: SDL_GPU_STOREOP_DONT_CARE,
            cycle: true,
            ..Default::default()
        };
        let pass =
            unsafe { SDL_BeginGPURenderPass(command_buffer, &color_target, 1, &depth_target) };
        if pass.is_null() {
            return Err(last_error(
                "SDL GPU render-texture color render-pass creation failed",
            ));
        }

        let mut bound_pipeline = None;
        for draw in prepared {
            let pipeline_key = draw.color_pipeline_key();
            if bound_pipeline != Some(pipeline_key) {
                let pipeline = match pipeline_key {
                    ColorPipelineKey::Model { blend, face } => {
                        self.model
                            .color_pipeline(blend, shadow_frame.is_some(), face)
                    }
                    ColorPipelineKey::Static { blend: true } => {
                        if shadow_frame.is_some() {
                            self.shadow_alpha_pipeline
                        } else {
                            self.alpha_pipeline
                        }
                    }
                    ColorPipelineKey::Static { blend: false } => {
                        if shadow_frame.is_some() {
                            self.shadow_opaque_pipeline
                        } else {
                            self.opaque_pipeline
                        }
                    }
                };
                unsafe { SDL_BindGPUGraphicsPipeline(pass, pipeline) };
                bound_pipeline = Some(pipeline_key);
            }
            let vertex_binding = SDL_GPUBufferBinding {
                buffer: draw.geometry.vertex_buffer(),
                offset: 0,
            };
            let index_binding = SDL_GPUBufferBinding {
                buffer: draw.geometry.index_buffer(),
                offset: 0,
            };
            let material_bindings = [
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.base_color.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.normal.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.orm.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.emissive.texture,
                    sampler: draw.sampler,
                },
                SDL_GPUTextureSamplerBinding {
                    texture: draw.textures.occlusion.texture,
                    sampler: draw.sampler,
                },
            ];
            push_vertex_uniform(command_buffer, SCENE_DRAW_UNIFORM_SLOT, &draw.uniform);
            push_fragment_uniform(command_buffer, SCENE_DRAW_UNIFORM_SLOT, &draw.uniform);
            draw.geometry.bind_deformation(command_buffer, pass);
            unsafe {
                SDL_BindGPUVertexBuffers(pass, SCENE_VERTEX_BUFFER_SLOT, &vertex_binding, 1);
                SDL_BindGPUIndexBuffer(pass, &index_binding, SDL_GPU_INDEXELEMENTSIZE_32BIT);
                SDL_BindGPUFragmentSamplers(
                    pass,
                    SCENE_BASE_COLOR_TEXTURE_SLOT,
                    material_bindings.as_ptr(),
                    if draw.geometry.is_model() { 5 } else { 4 },
                );
                if shadow_frame.is_some() {
                    let shadow_binding = SDL_GPUTextureSamplerBinding {
                        texture: self.shadow_texture,
                        sampler: self.shadow_sampler,
                    };
                    SDL_BindGPUFragmentSamplers(
                        pass,
                        if draw.geometry.is_model() {
                            5
                        } else {
                            SCENE_SHADOW_SAMPLER_SLOT
                        },
                        &shadow_binding,
                        1,
                    );
                }
                SDL_DrawGPUIndexedPrimitives(pass, draw.geometry.index_count(), 1, 0, 0, 0);
            }
        }
        unsafe { SDL_EndGPURenderPass(pass) };
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_draws(
        &mut self,
        device: *mut SDL_GPUDevice,
        command_buffer: *mut SDL_GPUCommandBuffer,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
        frame_deformations: &mut HashMap<DeformationIdentity, *mut SDL_GPUBuffer>,
    ) -> Result<Vec<PreparedDraw>, String> {
        let mut prepared = Vec::with_capacity(packet.len());
        for (draw_index, draw) in packet.draws().iter().enumerate() {
            let mesh = resources.mesh(draw.mesh).ok_or_else(|| {
                format!(
                    "draw {draw_index} lost {} after scene validation",
                    draw.mesh
                )
            })?;
            if mesh.indices().is_empty() {
                continue;
            }
            let mesh = self.ensure_mesh(device, draw.mesh, draw.mesh_revision, mesh)?;
            let material = resources.material(draw.material).ok_or_else(|| {
                format!(
                    "draw {draw_index} lost {} after scene validation",
                    draw.material
                )
            })?;
            let base_has_alpha = material
                .texture
                .and_then(|handle| resources.texture(handle))
                .is_some_and(TextureAsset::has_alpha);
            let texture_filter = effective_texture_filter(material.texture_filter, base_has_alpha);
            let textures = self.resolve_material_textures(
                device,
                draw_index,
                draw,
                material,
                texture_filter,
                resources,
                render_texture_overrides,
            )?;
            let sampler = match texture_filter {
                TextureFilter::Nearest => self.nearest_sampler,
                TextureFilter::Linear => self.linear_sampler,
                TextureFilter::Trilinear => self.trilinear_sampler,
            };
            prepared.push(PreparedDraw {
                geometry: PreparedGeometry::Static(mesh),
                textures,
                sampler,
                uniform: GpuDrawUniform::from_scene_draw(
                    draw,
                    material,
                    textures.base_color.has_alpha,
                ),
                shadow_uniform: GpuShadowDrawUniform::from_scene_draw(
                    draw,
                    material,
                    textures.base_color.has_alpha,
                ),
                blend: material_needs_blending(material, textures.base_color.has_translucency),
                model_face_mode: None,
                submission_index: draw.submission_index,
            });
        }
        for (draw_index, draw) in packet.model_draws().iter().enumerate() {
            let model = resources.model(draw.model).ok_or_else(|| {
                format!(
                    "model draw {draw_index} lost {} after scene validation",
                    draw.model
                )
            })?;
            let primitive = model
                .meshes
                .get(draw.mesh)
                .and_then(|mesh| mesh.primitives.get(draw.primitive))
                .ok_or_else(|| format!("model draw {draw_index} lost its primitive"))?;
            let uv_set = model_draw_uv_set(draw_index, draw)?;
            let material = draw.material.and_then(|index| model.materials.get(index));
            let base_has_alpha = draw
                .material_binding
                .base_color
                .and_then(|binding| resources.texture(binding.texture))
                .is_some_and(TextureAsset::has_alpha);
            let texture_filter = effective_texture_filter(TextureFilter::Trilinear, base_has_alpha);
            let textures = self.resolve_model_material_textures(
                device,
                draw_index,
                draw,
                texture_filter,
                resources,
                render_texture_overrides,
            )?;
            let sampler = match texture_filter {
                TextureFilter::Nearest => self.nearest_sampler,
                TextureFilter::Linear => self.linear_sampler,
                TextureFilter::Trilinear => self.trilinear_sampler,
            };
            let geometry = self.model.prepare_geometry(
                device,
                command_buffer,
                draw,
                primitive,
                uv_set,
                frame_deformations,
            )?;
            prepared.push(PreparedDraw {
                geometry: PreparedGeometry::Model(geometry),
                textures,
                sampler,
                uniform: GpuDrawUniform::from_model_draw(
                    draw,
                    material,
                    textures.base_color.has_alpha,
                ),
                shadow_uniform: GpuShadowDrawUniform::from_model_draw(
                    draw,
                    material,
                    textures.base_color.has_alpha,
                ),
                blend: material
                    .is_some_and(|material| matches!(material.alpha_mode, PbrAlphaMode::Blend)),
                model_face_mode: Some(model_face_mode(
                    material.is_some_and(|material| material.double_sided),
                    draw.transform,
                )),
                submission_index: draw.submission_index,
            });
        }
        prepared.sort_by_key(|draw| draw.submission_index);
        Ok(prepared)
    }

    fn resolve_model_material_textures(
        &mut self,
        device: *mut SDL_GPUDevice,
        draw_index: usize,
        draw: &SceneModelDraw,
        texture_filter: TextureFilter,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
    ) -> Result<PreparedMaterialTextures, String> {
        let mipmapped = texture_filter == TextureFilter::Trilinear;
        let binding = draw.material_binding;
        Ok(PreparedMaterialTextures {
            base_color: self.resolve_model_texture(
                device,
                draw_index,
                "base-color",
                binding.base_color,
                TextureColorSpace::Srgb,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            normal: self.resolve_model_texture(
                device,
                draw_index,
                "normal",
                binding.normal,
                TextureColorSpace::Linear,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            orm: self.resolve_model_texture(
                device,
                draw_index,
                "metallic-roughness",
                binding.metallic_roughness,
                TextureColorSpace::Linear,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            emissive: self.resolve_model_texture(
                device,
                draw_index,
                "emissive",
                binding.emissive,
                TextureColorSpace::Srgb,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            occlusion: self.resolve_model_texture(
                device,
                draw_index,
                "occlusion",
                binding.occlusion,
                TextureColorSpace::Linear,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_model_texture(
        &mut self,
        device: *mut SDL_GPUDevice,
        draw_index: usize,
        slot_name: &str,
        binding: Option<PbrTextureBinding>,
        color_space: TextureColorSpace,
        mipmapped: bool,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
    ) -> Result<CachedTexture, String> {
        let Some(binding) = binding else {
            return Ok(CachedTexture {
                texture: self.white_texture,
                has_alpha: false,
                has_translucency: false,
            });
        };
        if let Some(texture) = render_texture_overrides.get(&binding.texture).copied() {
            return Ok(texture);
        }
        let texture = resources.texture(binding.texture).ok_or_else(|| {
            format!(
                "model draw {draw_index} lost {slot_name} {} after scene validation",
                binding.texture
            )
        })?;
        self.ensure_texture(
            device,
            binding.texture,
            binding.revision,
            color_space,
            mipmapped,
            texture,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_material_textures(
        &mut self,
        device: *mut SDL_GPUDevice,
        draw_index: usize,
        draw: &SceneDraw,
        material: &GraphicsMaterial,
        texture_filter: TextureFilter,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
    ) -> Result<PreparedMaterialTextures, String> {
        let mipmapped = texture_filter == TextureFilter::Trilinear;
        Ok(PreparedMaterialTextures {
            base_color: self.resolve_optional_texture(
                device,
                draw_index,
                "base-color",
                material.texture,
                draw.texture_revision,
                TextureColorSpace::Srgb,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            normal: self.resolve_optional_texture(
                device,
                draw_index,
                "normal",
                material.normal_texture,
                draw.normal_texture_revision,
                TextureColorSpace::Linear,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            orm: self.resolve_optional_texture(
                device,
                draw_index,
                "ORM",
                material.orm_texture,
                draw.orm_texture_revision,
                TextureColorSpace::Linear,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            emissive: self.resolve_optional_texture(
                device,
                draw_index,
                "emissive",
                material.emissive_texture,
                draw.emissive_texture_revision,
                TextureColorSpace::Srgb,
                mipmapped,
                resources,
                render_texture_overrides,
            )?,
            occlusion: CachedTexture {
                texture: self.white_texture,
                has_alpha: false,
                has_translucency: false,
            },
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_optional_texture(
        &mut self,
        device: *mut SDL_GPUDevice,
        draw_index: usize,
        slot_name: &str,
        handle: Option<TextureHandle>,
        revision: Option<ResourceRevision>,
        color_space: TextureColorSpace,
        mipmapped: bool,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
    ) -> Result<CachedTexture, String> {
        let Some(handle) = handle else {
            return Ok(CachedTexture {
                texture: self.white_texture,
                has_alpha: false,
                has_translucency: false,
            });
        };
        if let Some(texture) = render_texture_overrides.get(&handle).copied() {
            return Ok(texture);
        }
        let revision = revision.ok_or_else(|| {
            format!(
                "draw {draw_index} has a {slot_name}-textured material without a texture revision"
            )
        })?;
        let texture = resources.texture(handle).ok_or_else(|| {
            format!("draw {draw_index} lost {slot_name} {handle} after scene validation")
        })?;
        self.ensure_texture(device, handle, revision, color_space, mipmapped, texture)
    }

    fn ensure_mesh(
        &mut self,
        device: *mut SDL_GPUDevice,
        handle: MeshHandle,
        revision: ResourceRevision,
        mesh: &Mesh,
    ) -> Result<CachedMesh, String> {
        let key = MeshCacheKey { handle, revision };
        if let Some(cached) = self.meshes.get(&key).copied() {
            return Ok(cached);
        }
        self.evict_mesh_handle(device, handle);

        let vertices: Vec<GpuVertex> = mesh.vertices().iter().copied().map(Into::into).collect();
        let indices: Vec<u32> = mesh
            .indices()
            .iter()
            .copied()
            .map(|index| {
                u32::try_from(index)
                    .map_err(|_| format!("{handle} contains an index larger than u32"))
            })
            .collect::<Result<_, _>>()?;
        let vertex_buffer = upload_gpu_buffer(
            device,
            as_bytes(&vertices),
            SDL_GPU_BUFFERUSAGE_VERTEX,
            "scene vertex",
        )?;
        let index_buffer = match upload_gpu_buffer(
            device,
            as_bytes(&indices),
            SDL_GPU_BUFFERUSAGE_INDEX,
            "scene index",
        ) {
            Ok(buffer) => buffer,
            Err(err) => {
                unsafe { SDL_ReleaseGPUBuffer(device, vertex_buffer) };
                return Err(err);
            }
        };
        let cached = CachedMesh {
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
        };
        self.meshes.insert(key, cached);
        Ok(cached)
    }

    fn ensure_texture(
        &mut self,
        device: *mut SDL_GPUDevice,
        handle: TextureHandle,
        revision: ResourceRevision,
        color_space: TextureColorSpace,
        mipmapped: bool,
        texture: &TextureAsset,
    ) -> Result<CachedTexture, String> {
        let key = TextureCacheKey {
            handle,
            revision,
            color_space,
            mipmapped,
        };
        if let Some(cached) = self.textures.get(&key).copied() {
            return Ok(cached);
        }
        self.evict_stale_texture_revisions(device, handle, revision);

        let width = u32::try_from(texture.width)
            .map_err(|_| format!("{handle} width exceeds SDL GPU limits"))?;
        let height = u32::try_from(texture.height)
            .map_err(|_| format!("{handle} height exceeds SDL GPU limits"))?;
        let rgba = texture_rgba_bytes(texture)?;
        let gpu_texture =
            upload_texture_rgba(device, width, height, &rgba, color_space, mipmapped)?;
        let cached = CachedTexture {
            texture: gpu_texture,
            has_alpha: texture.has_alpha(),
            has_translucency: texture.alpha.iter().any(|alpha| *alpha < 255),
        };
        self.textures.insert(key, cached);
        Ok(cached)
    }

    fn ensure_render_texture_target(
        &mut self,
        device: *mut SDL_GPUDevice,
        render_texture: &GraphicsRenderTexture,
        format: SDL_GPUTextureFormat,
        resources: &GraphicsResources,
    ) -> Result<CachedRenderTexture, String> {
        let handle = render_texture.texture();
        let fallback_revision = resources
            .texture_revision(handle)
            .ok_or_else(|| format!("render texture lost fallback {handle} after validation"))?;
        if let Some(cached) = self.render_textures.get(&handle).copied()
            && cached.width == render_texture.width()
            && cached.height == render_texture.height()
            && cached.format == format
            && cached.depth_format == self.depth_format
            && cached.multisampling == self.multisampling
            && cached.fallback_revision == fallback_revision
        {
            return Ok(cached);
        }

        let width = render_texture.width();
        let height = render_texture.height();
        let usage = SDL_GPU_TEXTUREUSAGE_COLOR_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER;
        if !unsafe { SDL_GPUTextureSupportsFormat(device, format, SDL_GPU_TEXTURETYPE_2D, usage) } {
            return Err(format!(
                "SDL GPU scene format {} cannot be used as a sampleable render texture for {handle}",
                format.value()
            ));
        }
        let texture_info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format,
            usage,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            ..Default::default()
        };
        let texture = unsafe { SDL_CreateGPUTexture(device, &texture_info) };
        if texture.is_null() {
            return Err(last_error(&format!(
                "SDL GPU {width}x{height} render-texture creation failed for {handle}"
            )));
        }

        let depth_info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format: self.depth_format,
            usage: SDL_GPU_TEXTUREUSAGE_DEPTH_STENCIL_TARGET,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: sdl_sample_count(self.multisampling),
            ..Default::default()
        };
        let depth_texture = unsafe { SDL_CreateGPUTexture(device, &depth_info) };
        if depth_texture.is_null() {
            unsafe { SDL_ReleaseGPUTexture(device, texture) };
            return Err(last_error(&format!(
                "SDL GPU render-texture depth creation failed for {handle}"
            )));
        }

        let multisample_texture = if self.multisampling == NativeMultisampling::Off {
            null_mut()
        } else {
            let multisample_info = SDL_GPUTextureCreateInfo {
                r#type: SDL_GPU_TEXTURETYPE_2D,
                format,
                usage: SDL_GPU_TEXTUREUSAGE_COLOR_TARGET,
                width,
                height,
                layer_count_or_depth: 1,
                num_levels: 1,
                sample_count: sdl_sample_count(self.multisampling),
                ..Default::default()
            };
            let multisample = unsafe { SDL_CreateGPUTexture(device, &multisample_info) };
            if multisample.is_null() {
                unsafe {
                    SDL_ReleaseGPUTexture(device, depth_texture);
                    SDL_ReleaseGPUTexture(device, texture);
                }
                return Err(last_error(&format!(
                    "SDL GPU render-texture multisample creation failed for {handle}"
                )));
            }
            multisample
        };

        let cached = CachedRenderTexture {
            texture,
            multisample_texture,
            depth_texture,
            width,
            height,
            format,
            depth_format: self.depth_format,
            multisampling: self.multisampling,
            fallback_revision,
        };
        if let Some(previous) = self.render_textures.insert(handle, cached) {
            release_render_texture(device, previous);
        }
        Ok(cached)
    }

    fn prune_render_texture_targets(
        &mut self,
        device: *mut SDL_GPUDevice,
        active: &[GraphicsRenderTexture],
        resources: &GraphicsResources,
    ) {
        let stale = take_inactive_targets(&mut self.render_textures, |handle, cached| {
            let requested = active
                .iter()
                .any(|render_texture| render_texture.texture() == *handle);
            let revision_current =
                resources.texture_revision(*handle) == Some(cached.fallback_revision);
            requested && revision_current
        });
        for (_, cached) in stale {
            release_render_texture(device, cached);
        }
    }

    /// Releases auxiliary camera targets when native scene submission becomes
    /// inactive (for example, an interior exits to software presentation).
    pub(super) fn deactivate_render_textures(&mut self, device: *mut SDL_GPUDevice) -> usize {
        let inactive = take_inactive_targets(&mut self.render_textures, |_, _| false);
        let released = inactive.len();
        for (_, cached) in inactive {
            release_render_texture(device, cached);
        }
        released
    }

    fn evict_mesh_handle(&mut self, device: *mut SDL_GPUDevice, handle: MeshHandle) {
        let stale: Vec<_> = self
            .meshes
            .keys()
            .copied()
            .filter(|key| key.handle == handle)
            .collect();
        for key in stale {
            if let Some(mesh) = self.meshes.remove(&key) {
                unsafe {
                    SDL_ReleaseGPUBuffer(device, mesh.index_buffer);
                    SDL_ReleaseGPUBuffer(device, mesh.vertex_buffer);
                }
            }
        }
    }

    fn evict_stale_texture_revisions(
        &mut self,
        device: *mut SDL_GPUDevice,
        handle: TextureHandle,
        current_revision: ResourceRevision,
    ) {
        let stale: Vec<_> = self
            .textures
            .keys()
            .copied()
            .filter(|key| key.handle == handle && key.revision != current_revision)
            .collect();
        for key in stale {
            if let Some(texture) = self.textures.remove(&key) {
                unsafe { SDL_ReleaseGPUTexture(device, texture.texture) };
            }
        }
    }

    fn prune_stale_resources(&mut self, device: *mut SDL_GPUDevice, resources: &GraphicsResources) {
        let stale_meshes: Vec<_> = self
            .meshes
            .keys()
            .copied()
            .filter(|key| !mesh_cache_key_is_current(*key, resources))
            .collect();
        for key in stale_meshes {
            if let Some(mesh) = self.meshes.remove(&key) {
                unsafe {
                    SDL_ReleaseGPUBuffer(device, mesh.index_buffer);
                    SDL_ReleaseGPUBuffer(device, mesh.vertex_buffer);
                }
            }
        }

        let stale_textures: Vec<_> = self
            .textures
            .keys()
            .copied()
            .filter(|key| !texture_cache_key_is_current(*key, resources))
            .collect();
        for key in stale_textures {
            if let Some(texture) = self.textures.remove(&key) {
                unsafe { SDL_ReleaseGPUTexture(device, texture.texture) };
            }
        }
    }

    fn ensure_depth_target(
        &mut self,
        device: *mut SDL_GPUDevice,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if !self.depth_texture.is_null() && self.depth_width == width && self.depth_height == height
        {
            return Ok(());
        }
        let info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format: self.depth_format,
            usage: SDL_GPU_TEXTUREUSAGE_DEPTH_STENCIL_TARGET,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: sdl_sample_count(self.multisampling),
            ..Default::default()
        };
        let texture = unsafe { SDL_CreateGPUTexture(device, &info) };
        if texture.is_null() {
            return Err(last_error("SDL GPU scene depth-texture creation failed"));
        }
        if !self.depth_texture.is_null() {
            unsafe { SDL_ReleaseGPUTexture(device, self.depth_texture) };
        }
        self.depth_texture = texture;
        self.depth_width = width;
        self.depth_height = height;
        Ok(())
    }

    fn ensure_multisample_color_target(
        &mut self,
        device: *mut SDL_GPUDevice,
        width: u32,
        height: u32,
        format: SDL_GPUTextureFormat,
    ) -> Result<(), String> {
        debug_assert_ne!(self.multisampling, NativeMultisampling::Off);
        if !self.multisample_color_texture.is_null()
            && self.multisample_color_width == width
            && self.multisample_color_height == height
            && self.multisample_color_format == format
        {
            return Ok(());
        }
        let info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format,
            usage: SDL_GPU_TEXTUREUSAGE_COLOR_TARGET,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: sdl_sample_count(self.multisampling),
            ..Default::default()
        };
        let texture = unsafe { SDL_CreateGPUTexture(device, &info) };
        if texture.is_null() {
            return Err(last_error(&format!(
                "SDL GPU {}x multisample color-target creation failed",
                self.multisampling.samples()
            )));
        }
        if !self.multisample_color_texture.is_null() {
            unsafe { SDL_ReleaseGPUTexture(device, self.multisample_color_texture) };
        }
        self.multisample_color_texture = texture;
        self.multisample_color_width = width;
        self.multisample_color_height = height;
        self.multisample_color_format = format;
        Ok(())
    }

    fn ensure_shadow_target(
        &mut self,
        device: *mut SDL_GPUDevice,
        resolution: u32,
    ) -> Result<(), String> {
        if !self.shadow_texture.is_null() && self.shadow_resolution == resolution {
            return Ok(());
        }
        let info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format: self.shadow_depth_format,
            usage: SDL_GPU_TEXTUREUSAGE_DEPTH_STENCIL_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER,
            width: resolution,
            height: resolution,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            ..Default::default()
        };
        let texture = unsafe { SDL_CreateGPUTexture(device, &info) };
        if texture.is_null() {
            return Err(last_error(&format!(
                "SDL GPU {resolution}x{resolution} sampleable shadow-texture creation failed"
            )));
        }
        if !self.shadow_texture.is_null() {
            unsafe { SDL_ReleaseGPUTexture(device, self.shadow_texture) };
        }
        self.shadow_texture = texture;
        self.shadow_resolution = resolution;
        Ok(())
    }

    fn ensure_capture_target(
        &mut self,
        device: *mut SDL_GPUDevice,
        width: u32,
        height: u32,
        format: SDL_GPUTextureFormat,
        layout: CaptureLayout,
    ) -> Result<(), String> {
        if !self.capture_texture.is_null()
            && !self.capture_download.is_null()
            && self.capture_width == width
            && self.capture_height == height
            && self.capture_format == format
        {
            return Ok(());
        }

        let usage = SDL_GPU_TEXTUREUSAGE_COLOR_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER;
        if !unsafe { SDL_GPUTextureSupportsFormat(device, format, SDL_GPU_TEXTURETYPE_2D, usage) } {
            return Err(format!(
                "SDL GPU swapchain format {} cannot be used for a sampleable capture target",
                format.value()
            ));
        }
        let texture_info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format,
            usage,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            ..Default::default()
        };
        let texture = unsafe { SDL_CreateGPUTexture(device, &texture_info) };
        if texture.is_null() {
            return Err(last_error("SDL GPU capture texture creation failed"));
        }
        let download_info = SDL_GPUTransferBufferCreateInfo {
            usage: SDL_GPU_TRANSFERBUFFERUSAGE_DOWNLOAD,
            size: layout.byte_len,
            ..Default::default()
        };
        let download = unsafe { SDL_CreateGPUTransferBuffer(device, &download_info) };
        if download.is_null() {
            unsafe { SDL_ReleaseGPUTexture(device, texture) };
            return Err(last_error(
                "SDL GPU capture download-buffer creation failed",
            ));
        }

        unsafe {
            if !self.capture_download.is_null() {
                SDL_ReleaseGPUTransferBuffer(device, self.capture_download);
            }
            if !self.capture_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.capture_texture);
            }
        }
        self.capture_texture = texture;
        self.capture_download = download;
        self.capture_width = width;
        self.capture_height = height;
        self.capture_format = format;
        Ok(())
    }

    fn ensure_post_target(
        &mut self,
        device: *mut SDL_GPUDevice,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if !self.post_texture.is_null() && self.post_width == width && self.post_height == height {
            return Ok(());
        }
        let info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format: HDR_SCENE_FORMAT,
            usage: SDL_GPU_TEXTUREUSAGE_COLOR_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            ..Default::default()
        };
        let texture = unsafe { SDL_CreateGPUTexture(device, &info) };
        if texture.is_null() {
            return Err(last_error("SDL GPU RGBA16F post target creation failed"));
        }
        if !self.post_texture.is_null() {
            unsafe { SDL_ReleaseGPUTexture(device, self.post_texture) };
        }
        self.post_texture = texture;
        self.post_width = width;
        self.post_height = height;
        Ok(())
    }

    fn ensure_post_support(
        &mut self,
        device: *mut SDL_GPUDevice,
        swapchain_format: SDL_GPUTextureFormat,
    ) -> Result<(), String> {
        let hdr_usage = SDL_GPU_TEXTUREUSAGE_COLOR_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER;
        if !unsafe {
            SDL_GPUTextureSupportsFormat(
                device,
                HDR_SCENE_FORMAT,
                SDL_GPU_TEXTURETYPE_2D,
                hdr_usage,
            )
        } {
            return Err(
                "SDL GPU adapter does not support Lantern's sampleable RGBA16F HDR target"
                    .to_string(),
            );
        }
        if self.post_sampler.is_null() {
            self.post_sampler = create_post_sampler(device)?;
        }
        if self.post_pipeline_format == swapchain_format && !self.post_pipeline.is_null() {
            return Ok(());
        }
        let pipeline = create_post_pipeline(device, swapchain_format, self.shader_backend)?;
        if !self.post_pipeline.is_null() {
            unsafe { SDL_ReleaseGPUGraphicsPipeline(device, self.post_pipeline) };
        }
        self.post_pipeline = pipeline;
        self.post_pipeline_format = swapchain_format;
        Ok(())
    }

    fn ensure_pipelines(
        &mut self,
        device: *mut SDL_GPUDevice,
        swapchain_format: SDL_GPUTextureFormat,
    ) -> Result<(), String> {
        let multisampling = choose_supported_multisampling(self.requested_multisampling, |level| {
            let sample_count = sdl_sample_count(level);
            unsafe {
                SDL_GPUTextureSupportsSampleCount(device, swapchain_format, sample_count)
                    && SDL_GPUTextureSupportsSampleCount(device, self.depth_format, sample_count)
            }
        });
        if self.multisampling != multisampling {
            self.multisampling = multisampling;
            unsafe {
                if !self.depth_texture.is_null() {
                    SDL_ReleaseGPUTexture(device, self.depth_texture);
                    self.depth_texture = null_mut();
                }
                if !self.multisample_color_texture.is_null() {
                    SDL_ReleaseGPUTexture(device, self.multisample_color_texture);
                    self.multisample_color_texture = null_mut();
                }
            }
            self.depth_width = 0;
            self.depth_height = 0;
            self.multisample_color_width = 0;
            self.multisample_color_height = 0;
            self.multisample_color_format = SDL_GPUTextureFormat::INVALID;
        }
        if self.swapchain_format == swapchain_format
            && self.pipeline_multisampling == self.multisampling
            && !self.opaque_pipeline.is_null()
            && !self.alpha_pipeline.is_null()
        {
            return Ok(());
        }
        let pipelines = create_scene_pipelines(
            device,
            swapchain_format,
            self.depth_format,
            self.multisampling,
            false,
            self.shader_backend,
        )?;
        unsafe {
            if !self.shadow_alpha_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_alpha_pipeline);
                self.shadow_alpha_pipeline = null_mut();
            }
            if !self.shadow_opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_opaque_pipeline);
                self.shadow_opaque_pipeline = null_mut();
            }
            if !self.alpha_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.alpha_pipeline);
            }
            if !self.opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.opaque_pipeline);
            }
        }
        self.opaque_pipeline = pipelines.opaque;
        self.alpha_pipeline = pipelines.alpha;
        self.swapchain_format = swapchain_format;
        self.pipeline_multisampling = self.multisampling;
        Ok(())
    }

    /// Lazily creates optional shadow resources so a device that can render a
    /// normal depth-tested scene is never rejected merely for lacking a
    /// sampleable depth format.
    fn ensure_shadow_support(
        &mut self,
        device: *mut SDL_GPUDevice,
        swapchain_format: SDL_GPUTextureFormat,
    ) -> Result<(), String> {
        if self.shadow_depth_format == SDL_GPUTextureFormat::INVALID {
            self.shadow_depth_format = choose_shadow_depth_format(device)?;
        }
        if self.shadow_sampler.is_null() {
            let sampler = create_shadow_sampler(device)?;
            self.shadow_sampler = sampler;
        }
        if self.shadow_depth_pipeline.is_null() {
            let pipeline = match create_shadow_depth_pipeline(
                device,
                self.shadow_depth_format,
                self.shader_backend,
            ) {
                Ok(pipeline) => pipeline,
                Err(err) => {
                    unsafe { SDL_ReleaseGPUSampler(device, self.shadow_sampler) };
                    self.shadow_sampler = null_mut();
                    return Err(err);
                }
            };
            self.shadow_depth_pipeline = pipeline;
        }
        if self.shadow_opaque_pipeline.is_null() || self.shadow_alpha_pipeline.is_null() {
            let pipelines = match create_scene_pipelines(
                device,
                swapchain_format,
                self.depth_format,
                self.multisampling,
                true,
                self.shader_backend,
            ) {
                Ok(pipelines) => pipelines,
                Err(err) => {
                    unsafe {
                        SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_depth_pipeline);
                        SDL_ReleaseGPUSampler(device, self.shadow_sampler);
                    }
                    self.shadow_depth_pipeline = null_mut();
                    self.shadow_sampler = null_mut();
                    return Err(err);
                }
            };
            self.shadow_opaque_pipeline = pipelines.opaque;
            self.shadow_alpha_pipeline = pipelines.alpha;
        }
        Ok(())
    }

    pub(super) fn release(&mut self, device: *mut SDL_GPUDevice) {
        self.model.release(device);
        self.resource_stamp = None;
        for (_, render_texture) in self.render_textures.drain() {
            release_render_texture(device, render_texture);
        }
        unsafe {
            for (_, mesh) in self.meshes.drain() {
                SDL_ReleaseGPUBuffer(device, mesh.index_buffer);
                SDL_ReleaseGPUBuffer(device, mesh.vertex_buffer);
            }
            for (_, texture) in self.textures.drain() {
                SDL_ReleaseGPUTexture(device, texture.texture);
            }
            if !self.multisample_color_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.multisample_color_texture);
                self.multisample_color_texture = null_mut();
            }
            if !self.depth_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.depth_texture);
                self.depth_texture = null_mut();
            }
            if !self.shadow_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.shadow_texture);
                self.shadow_texture = null_mut();
            }
            if !self.capture_download.is_null() {
                SDL_ReleaseGPUTransferBuffer(device, self.capture_download);
                self.capture_download = null_mut();
            }
            if !self.capture_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.capture_texture);
                self.capture_texture = null_mut();
            }
            if !self.post_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.post_texture);
                self.post_texture = null_mut();
            }
            if !self.post_sampler.is_null() {
                SDL_ReleaseGPUSampler(device, self.post_sampler);
                self.post_sampler = null_mut();
            }
            if !self.post_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.post_pipeline);
                self.post_pipeline = null_mut();
            }
            if !self.white_texture.is_null() {
                SDL_ReleaseGPUTexture(device, self.white_texture);
                self.white_texture = null_mut();
            }
            if !self.linear_sampler.is_null() {
                SDL_ReleaseGPUSampler(device, self.linear_sampler);
                self.linear_sampler = null_mut();
            }
            if !self.trilinear_sampler.is_null() {
                SDL_ReleaseGPUSampler(device, self.trilinear_sampler);
                self.trilinear_sampler = null_mut();
            }
            if !self.shadow_sampler.is_null() {
                SDL_ReleaseGPUSampler(device, self.shadow_sampler);
                self.shadow_sampler = null_mut();
            }
            if !self.nearest_sampler.is_null() {
                SDL_ReleaseGPUSampler(device, self.nearest_sampler);
                self.nearest_sampler = null_mut();
            }
            if !self.alpha_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.alpha_pipeline);
                self.alpha_pipeline = null_mut();
            }
            if !self.shadow_alpha_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_alpha_pipeline);
                self.shadow_alpha_pipeline = null_mut();
            }
            if !self.shadow_opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_opaque_pipeline);
                self.shadow_opaque_pipeline = null_mut();
            }
            if !self.shadow_depth_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_depth_pipeline);
                self.shadow_depth_pipeline = null_mut();
            }
            if !self.opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.opaque_pipeline);
                self.opaque_pipeline = null_mut();
            }
        }
    }
}

const MAX_TEXTURE_ANISOTROPY: f32 = 16.0;
const MAX_TEXTURE_MIP_LOD: f32 = 31.0;

#[derive(Clone, Copy)]
struct SceneSamplerDescriptors {
    nearest: SDL_GPUSamplerCreateInfo,
    linear: SDL_GPUSamplerCreateInfo,
    trilinear: SDL_GPUSamplerCreateInfo,
}

fn scene_sampler_descriptors(max_anisotropy: f32) -> SceneSamplerDescriptors {
    let max_anisotropy = if max_anisotropy.is_finite() {
        max_anisotropy.clamp(1.0, MAX_TEXTURE_ANISOTROPY)
    } else {
        1.0
    };
    let nearest = SDL_GPUSamplerCreateInfo {
        min_filter: SDL_GPU_FILTER_NEAREST,
        mag_filter: SDL_GPU_FILTER_NEAREST,
        mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_NEAREST,
        address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        min_lod: 0.0,
        max_lod: 0.0,
        ..Default::default()
    };
    let linear = SDL_GPUSamplerCreateInfo {
        min_filter: SDL_GPU_FILTER_LINEAR,
        mag_filter: SDL_GPU_FILTER_LINEAR,
        mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_NEAREST,
        address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        min_lod: 0.0,
        max_lod: 0.0,
        ..Default::default()
    };
    let trilinear = SDL_GPUSamplerCreateInfo {
        min_filter: SDL_GPU_FILTER_LINEAR,
        mag_filter: SDL_GPU_FILTER_LINEAR,
        mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_LINEAR,
        address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_REPEAT,
        max_anisotropy,
        min_lod: 0.0,
        max_lod: MAX_TEXTURE_MIP_LOD,
        enable_anisotropy: max_anisotropy > 1.0,
        ..Default::default()
    };
    SceneSamplerDescriptors {
        nearest,
        linear,
        trilinear,
    }
}

fn create_scene_samplers(
    device: *mut SDL_GPUDevice,
    max_anisotropy: f32,
) -> Result<SceneSamplers, String> {
    let descriptors = scene_sampler_descriptors(max_anisotropy);
    let nearest = unsafe { SDL_CreateGPUSampler(device, &descriptors.nearest) };
    if nearest.is_null() {
        return Err(last_error("SDL GPU nearest scene sampler creation failed"));
    }
    let linear = unsafe { SDL_CreateGPUSampler(device, &descriptors.linear) };
    if linear.is_null() {
        unsafe { SDL_ReleaseGPUSampler(device, nearest) };
        return Err(last_error("SDL GPU linear scene sampler creation failed"));
    }

    let mut trilinear = unsafe { SDL_CreateGPUSampler(device, &descriptors.trilinear) };
    if trilinear.is_null() && descriptors.trilinear.enable_anisotropy {
        // SDL enables anisotropy on Lantern-created devices by default, but a
        // constrained backend may still reject the requested clamp. Keep the
        // mipmapped path available by retrying without the optional feature.
        SDL_ClearError();
        let fallback = scene_sampler_descriptors(1.0);
        trilinear = unsafe { SDL_CreateGPUSampler(device, &fallback.trilinear) };
    }
    if trilinear.is_null() {
        unsafe {
            SDL_ReleaseGPUSampler(device, linear);
            SDL_ReleaseGPUSampler(device, nearest);
        }
        return Err(last_error(
            "SDL GPU trilinear scene sampler creation failed",
        ));
    }
    Ok(SceneSamplers {
        nearest,
        linear,
        trilinear,
    })
}

fn create_shadow_sampler(device: *mut SDL_GPUDevice) -> Result<*mut SDL_GPUSampler, String> {
    let info = SDL_GPUSamplerCreateInfo {
        min_filter: SDL_GPU_FILTER_NEAREST,
        mag_filter: SDL_GPU_FILTER_NEAREST,
        mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_NEAREST,
        address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
        address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
        address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
        compare_op: SDL_GPU_COMPAREOP_LESS_OR_EQUAL,
        min_lod: 0.0,
        max_lod: 0.0,
        enable_compare: true,
        ..Default::default()
    };
    let sampler = unsafe { SDL_CreateGPUSampler(device, &info) };
    if sampler.is_null() {
        Err(last_error(
            "SDL GPU comparison shadow sampler creation failed",
        ))
    } else {
        Ok(sampler)
    }
}

fn choose_depth_format(
    device: *mut SDL_GPUDevice,
    color_format: SDL_GPUTextureFormat,
    requested_multisampling: NativeMultisampling,
) -> Result<SDL_GPUTextureFormat, String> {
    let formats: Vec<_> = [
        SDL_GPU_TEXTUREFORMAT_D32_FLOAT,
        SDL_GPU_TEXTUREFORMAT_D24_UNORM,
        SDL_GPU_TEXTUREFORMAT_D16_UNORM,
    ]
    .into_iter()
    .filter(|format| unsafe {
        SDL_GPUTextureSupportsFormat(
            device,
            *format,
            SDL_GPU_TEXTURETYPE_2D,
            SDL_GPU_TEXTUREUSAGE_DEPTH_STENCIL_TARGET,
        )
    })
    .collect();
    if formats.is_empty() {
        return Err("SDL GPU adapter supports no Lantern scene depth format".to_string());
    }

    for multisampling in multisampling_candidates(requested_multisampling)
        .iter()
        .copied()
    {
        if multisampling == NativeMultisampling::Off {
            break;
        }
        let sample_count = sdl_sample_count(multisampling);
        if !unsafe { SDL_GPUTextureSupportsSampleCount(device, color_format, sample_count) } {
            continue;
        }
        if let Some(format) = formats.iter().copied().find(|format| unsafe {
            SDL_GPUTextureSupportsSampleCount(device, *format, sample_count)
        }) {
            return Ok(format);
        }
    }
    Ok(formats[0])
}

fn choose_shadow_depth_format(device: *mut SDL_GPUDevice) -> Result<SDL_GPUTextureFormat, String> {
    let usage = SDL_GPU_TEXTUREUSAGE_DEPTH_STENCIL_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER;
    for format in [
        SDL_GPU_TEXTUREFORMAT_D32_FLOAT,
        SDL_GPU_TEXTUREFORMAT_D24_UNORM,
        SDL_GPU_TEXTUREFORMAT_D16_UNORM,
    ] {
        if unsafe { SDL_GPUTextureSupportsFormat(device, format, SDL_GPU_TEXTURETYPE_2D, usage) } {
            return Ok(format);
        }
    }
    Err("SDL GPU adapter supports no sampleable Lantern shadow depth format".to_string())
}

fn choose_supported_multisampling(
    requested: NativeMultisampling,
    mut supports: impl FnMut(NativeMultisampling) -> bool,
) -> NativeMultisampling {
    multisampling_candidates(requested)
        .iter()
        .copied()
        .find(|candidate| *candidate == NativeMultisampling::Off || supports(*candidate))
        .unwrap_or(NativeMultisampling::Off)
}

fn multisampling_candidates(requested: NativeMultisampling) -> &'static [NativeMultisampling] {
    match requested {
        NativeMultisampling::Off => &[NativeMultisampling::Off],
        NativeMultisampling::X2 => &[NativeMultisampling::X2, NativeMultisampling::Off],
        NativeMultisampling::X4 => &[
            NativeMultisampling::X4,
            NativeMultisampling::X2,
            NativeMultisampling::Off,
        ],
    }
}

fn sdl_sample_count(multisampling: NativeMultisampling) -> SDL_GPUSampleCount {
    match multisampling {
        NativeMultisampling::Off => SDL_GPU_SAMPLECOUNT_1,
        NativeMultisampling::X2 => SDL_GPU_SAMPLECOUNT_2,
        NativeMultisampling::X4 => SDL_GPU_SAMPLECOUNT_4,
    }
}

fn scene_clear_color(color: crate::Color, linear_hdr: bool) -> SDL_FColor {
    let rgb = if linear_hdr {
        [color.r(), color.g(), color.b()].map(srgb_channel_to_linear)
    } else {
        [color.r(), color.g(), color.b()].map(|channel| f32::from(channel) / 255.0)
    };
    SDL_FColor {
        r: rgb[0],
        g: rgb[1],
        b: rgb[2],
        a: 1.0,
    }
}

fn scene_color_target(
    multisample_texture: *mut SDL_GPUTexture,
    resolve_texture: *mut SDL_GPUTexture,
    clear_color: SDL_FColor,
    multisampling: NativeMultisampling,
) -> SDL_GPUColorTargetInfo {
    if multisampling == NativeMultisampling::Off {
        SDL_GPUColorTargetInfo {
            texture: resolve_texture,
            clear_color,
            load_op: SDL_GPU_LOADOP_CLEAR,
            store_op: SDL_GPU_STOREOP_STORE,
            ..Default::default()
        }
    } else {
        debug_assert!(!multisample_texture.is_null());
        SDL_GPUColorTargetInfo {
            texture: multisample_texture,
            clear_color,
            load_op: SDL_GPU_LOADOP_CLEAR,
            store_op: SDL_GPU_STOREOP_RESOLVE,
            resolve_texture,
            cycle: true,
            ..Default::default()
        }
    }
}

fn render_texture_color_target(
    multisample_texture: *mut SDL_GPUTexture,
    resolve_texture: *mut SDL_GPUTexture,
    clear_color: SDL_FColor,
    multisampling: NativeMultisampling,
) -> SDL_GPUColorTargetInfo {
    let mut target = scene_color_target(
        multisample_texture,
        resolve_texture,
        clear_color,
        multisampling,
    );
    target.cycle = true;
    if multisampling != NativeMultisampling::Off {
        target.cycle_resolve_texture = true;
    }
    target
}

fn release_render_texture(device: *mut SDL_GPUDevice, cached: CachedRenderTexture) {
    unsafe {
        if !cached.multisample_texture.is_null() {
            SDL_ReleaseGPUTexture(device, cached.multisample_texture);
        }
        SDL_ReleaseGPUTexture(device, cached.depth_texture);
        SDL_ReleaseGPUTexture(device, cached.texture);
    }
}

fn create_post_sampler(device: *mut SDL_GPUDevice) -> Result<*mut SDL_GPUSampler, String> {
    let info = SDL_GPUSamplerCreateInfo {
        min_filter: SDL_GPU_FILTER_LINEAR,
        mag_filter: SDL_GPU_FILTER_LINEAR,
        mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_NEAREST,
        address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
        address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
        address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
        min_lod: 0.0,
        max_lod: 0.0,
        ..Default::default()
    };
    let sampler = unsafe { SDL_CreateGPUSampler(device, &info) };
    if sampler.is_null() {
        Err(last_error("SDL GPU HDR post sampler creation failed"))
    } else {
        Ok(sampler)
    }
}

fn create_post_pipeline(
    device: *mut SDL_GPUDevice,
    color_format: SDL_GPUTextureFormat,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let vertex = create_post_shader(device, SDL_GPU_SHADERSTAGE_VERTEX, shader_backend)?;
    let fragment = match create_post_shader(device, SDL_GPU_SHADERSTAGE_FRAGMENT, shader_backend) {
        Ok(shader) => shader,
        Err(err) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(err);
        }
    };
    let color_target = SDL_GPUColorTargetDescription {
        format: color_format,
        blend_state: SDL_GPUColorTargetBlendState::default(),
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
    let pipeline = unsafe { SDL_CreateGPUGraphicsPipeline(device, &info) };
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, vertex);
    }
    if pipeline.is_null() {
        Err(last_error(
            "SDL GPU could not build Lantern's handwritten HDR post pipeline",
        ))
    } else {
        Ok(pipeline)
    }
}

fn create_post_shader(
    device: *mut SDL_GPUDevice,
    stage: SDL_GPUShaderStage,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let (entrypoint, samplers, uniforms) = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        (c"lantern_post_vertex".as_ptr(), 0, 0)
    } else {
        (
            c"lantern_post_fragment".as_ptr(),
            POST_FRAGMENT_SAMPLER_COUNT,
            POST_FRAGMENT_UNIFORM_BUFFER_COUNT,
        )
    };
    let spirv = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        POST_VERTEX_SPIRV
    } else {
        POST_FRAGMENT_SPIRV
    };
    let code = shader_backend.code(POST_METAL_SOURCE, spirv);
    let info = SDL_GPUShaderCreateInfo {
        code_size: code.len(),
        code: code.as_ptr(),
        entrypoint: shader_backend.entrypoint(entrypoint),
        format: shader_backend.format(),
        stage,
        num_samplers: samplers,
        num_uniform_buffers: uniforms,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(&format!(
            "SDL GPU could not load Lantern's {} HDR post shader",
            shader_backend.label()
        )))
    } else {
        Ok(shader)
    }
}

struct ScenePipelines {
    opaque: *mut SDL_GPUGraphicsPipeline,
    alpha: *mut SDL_GPUGraphicsPipeline,
}

fn create_scene_pipelines(
    device: *mut SDL_GPUDevice,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    shadows: bool,
    shader_backend: NativeShaderBackend,
) -> Result<ScenePipelines, String> {
    let vertex = create_scene_shader(device, SDL_GPU_SHADERSTAGE_VERTEX, false, shader_backend)?;
    let fragment = match create_scene_shader(
        device,
        SDL_GPU_SHADERSTAGE_FRAGMENT,
        shadows,
        shader_backend,
    ) {
        Ok(shader) => shader,
        Err(err) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(err);
        }
    };
    let pipelines = (|| {
        let opaque = create_scene_pipeline(
            device,
            vertex,
            fragment,
            color_format,
            depth_format,
            multisampling,
            false,
        )?;
        let alpha = match create_scene_pipeline(
            device,
            vertex,
            fragment,
            color_format,
            depth_format,
            multisampling,
            true,
        ) {
            Ok(pipeline) => pipeline,
            Err(err) => {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(device, opaque) };
                return Err(err);
            }
        };
        Ok(ScenePipelines { opaque, alpha })
    })();
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, vertex);
    }
    pipelines
}

fn create_scene_shader(
    device: *mut SDL_GPUDevice,
    stage: SDL_GPUShaderStage,
    shadows: bool,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let (entrypoint, samplers, uniforms) = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        (
            c"lantern_scene_vertex".as_ptr(),
            0,
            SCENE_VERTEX_UNIFORM_BUFFER_COUNT,
        )
    } else {
        (
            if shadows {
                c"lantern_scene_shadow_fragment".as_ptr()
            } else {
                c"lantern_scene_fragment".as_ptr()
            },
            if shadows {
                SCENE_SHADOW_FRAGMENT_SAMPLER_COUNT
            } else {
                SCENE_FRAGMENT_SAMPLER_COUNT
            },
            SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT,
        )
    };
    let spirv = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        SCENE_VERTEX_SPIRV
    } else if shadows {
        SCENE_SHADOW_FRAGMENT_SPIRV
    } else {
        SCENE_FRAGMENT_SPIRV
    };
    let code = shader_backend.code(SCENE_METAL_SOURCE, spirv);
    let info = SDL_GPUShaderCreateInfo {
        code_size: code.len(),
        code: code.as_ptr(),
        entrypoint: shader_backend.entrypoint(entrypoint),
        format: shader_backend.format(),
        stage,
        num_samplers: samplers,
        num_uniform_buffers: uniforms,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(&format!(
            "SDL GPU could not load Lantern's {} indexed-scene shader",
            shader_backend.label()
        )))
    } else {
        Ok(shader)
    }
}

fn create_shadow_depth_pipeline(
    device: *mut SDL_GPUDevice,
    depth_format: SDL_GPUTextureFormat,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let vertex = create_shadow_shader(device, SDL_GPU_SHADERSTAGE_VERTEX, shader_backend)?;
    let fragment = match create_shadow_shader(device, SDL_GPU_SHADERSTAGE_FRAGMENT, shader_backend)
    {
        Ok(shader) => shader,
        Err(err) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(err);
        }
    };
    let vertex_buffer = SDL_GPUVertexBufferDescription {
        slot: SCENE_VERTEX_BUFFER_SLOT,
        pitch: SCENE_VERTEX_STRIDE as u32,
        input_rate: SDL_GPU_VERTEXINPUTRATE_VERTEX,
        instance_step_rate: 0,
    };
    let attributes = [
        SDL_GPUVertexAttribute {
            location: SCENE_POSITION_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
            offset: SCENE_POSITION_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: SCENE_UV_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2,
            offset: SCENE_UV_OFFSET as u32,
        },
    ];
    let info = SDL_GPUGraphicsPipelineCreateInfo {
        vertex_shader: vertex,
        fragment_shader: fragment,
        vertex_input_state: SDL_GPUVertexInputState {
            vertex_buffer_descriptions: &vertex_buffer,
            num_vertex_buffers: 1,
            vertex_attributes: attributes.as_ptr(),
            num_vertex_attributes: attributes.len() as u32,
        },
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
        depth_stencil_state: SDL_GPUDepthStencilState {
            compare_op: SDL_GPU_COMPAREOP_LESS,
            enable_depth_test: true,
            enable_depth_write: true,
            ..Default::default()
        },
        target_info: SDL_GPUGraphicsPipelineTargetInfo {
            color_target_descriptions: std::ptr::null(),
            num_color_targets: 0,
            depth_stencil_format: depth_format,
            has_depth_stencil_target: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let pipeline = unsafe { SDL_CreateGPUGraphicsPipeline(device, &info) };
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, vertex);
    }
    if pipeline.is_null() {
        Err(last_error(
            "SDL GPU could not build Lantern's handwritten shadow-depth pipeline",
        ))
    } else {
        Ok(pipeline)
    }
}

fn create_shadow_shader(
    device: *mut SDL_GPUDevice,
    stage: SDL_GPUShaderStage,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let (entrypoint, samplers, uniforms) = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        (
            c"lantern_shadow_vertex".as_ptr(),
            0,
            SHADOW_VERTEX_UNIFORM_BUFFER_COUNT,
        )
    } else {
        (
            c"lantern_shadow_fragment".as_ptr(),
            SHADOW_FRAGMENT_SAMPLER_COUNT,
            SHADOW_FRAGMENT_UNIFORM_BUFFER_COUNT,
        )
    };
    let spirv = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        SHADOW_VERTEX_SPIRV
    } else {
        SHADOW_FRAGMENT_SPIRV
    };
    let code = shader_backend.code(SHADOW_METAL_SOURCE, spirv);
    let info = SDL_GPUShaderCreateInfo {
        code_size: code.len(),
        code: code.as_ptr(),
        entrypoint: shader_backend.entrypoint(entrypoint),
        format: shader_backend.format(),
        stage,
        num_samplers: samplers,
        num_uniform_buffers: uniforms,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(&format!(
            "SDL GPU could not load Lantern's {} shadow-depth shader",
            shader_backend.label()
        )))
    } else {
        Ok(shader)
    }
}

fn create_scene_pipeline(
    device: *mut SDL_GPUDevice,
    vertex_shader: *mut SDL_GPUShader,
    fragment_shader: *mut SDL_GPUShader,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    blend: bool,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let vertex_buffer = SDL_GPUVertexBufferDescription {
        slot: SCENE_VERTEX_BUFFER_SLOT,
        pitch: SCENE_VERTEX_STRIDE as u32,
        input_rate: SDL_GPU_VERTEXINPUTRATE_VERTEX,
        instance_step_rate: 0,
    };
    let attributes = [
        SDL_GPUVertexAttribute {
            location: SCENE_POSITION_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
            offset: SCENE_POSITION_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: SCENE_NORMAL_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
            offset: SCENE_NORMAL_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: SCENE_UV_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2,
            offset: SCENE_UV_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: SCENE_COLOR_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
            offset: SCENE_COLOR_OFFSET as u32,
        },
    ];
    let blend_state = if blend {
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
    } else {
        SDL_GPUColorTargetBlendState::default()
    };
    let color_target = SDL_GPUColorTargetDescription {
        format: color_format,
        blend_state,
    };
    let info = SDL_GPUGraphicsPipelineCreateInfo {
        vertex_shader,
        fragment_shader,
        vertex_input_state: SDL_GPUVertexInputState {
            vertex_buffer_descriptions: &vertex_buffer,
            num_vertex_buffers: 1,
            vertex_attributes: attributes.as_ptr(),
            num_vertex_attributes: attributes.len() as u32,
        },
        primitive_type: SDL_GPU_PRIMITIVETYPE_TRIANGLELIST,
        rasterizer_state: SDL_GPURasterizerState {
            fill_mode: SDL_GPU_FILLMODE_FILL,
            cull_mode: SDL_GPU_CULLMODE_NONE,
            front_face: SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE,
            enable_depth_clip: true,
            ..Default::default()
        },
        multisample_state: SDL_GPUMultisampleState {
            sample_count: sdl_sample_count(multisampling),
            ..Default::default()
        },
        depth_stencil_state: SDL_GPUDepthStencilState {
            compare_op: SDL_GPU_COMPAREOP_LESS,
            enable_depth_test: true,
            enable_depth_write: !blend,
            ..Default::default()
        },
        target_info: SDL_GPUGraphicsPipelineTargetInfo {
            color_target_descriptions: &color_target,
            num_color_targets: 1,
            depth_stencil_format: depth_format,
            has_depth_stencil_target: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let pipeline = unsafe { SDL_CreateGPUGraphicsPipeline(device, &info) };
    if pipeline.is_null() {
        let kind = if blend { "alpha" } else { "opaque" };
        Err(last_error(&format!(
            "SDL GPU could not build Lantern's handwritten {kind} indexed-scene pipeline"
        )))
    } else {
        Ok(pipeline)
    }
}

fn upload_gpu_buffer(
    device: *mut SDL_GPUDevice,
    bytes: &[u8],
    usage: SDL_GPUBufferUsageFlags,
    label: &str,
) -> Result<*mut SDL_GPUBuffer, String> {
    let size = u32::try_from(bytes.len())
        .map_err(|_| format!("{label} upload exceeds SDL GPU's 4 GiB buffer limit"))?;
    if size == 0 {
        return Err(format!("{label} upload cannot be empty"));
    }
    let buffer_info = SDL_GPUBufferCreateInfo {
        usage,
        size,
        ..Default::default()
    };
    let buffer = unsafe { SDL_CreateGPUBuffer(device, &buffer_info) };
    if buffer.is_null() {
        return Err(last_error(&format!(
            "SDL GPU {label}-buffer creation failed"
        )));
    }
    let transfer = match create_mapped_upload(device, bytes, label) {
        Ok(transfer) => transfer,
        Err(err) => {
            unsafe { SDL_ReleaseGPUBuffer(device, buffer) };
            return Err(err);
        }
    };
    let command_buffer = unsafe { SDL_AcquireGPUCommandBuffer(device) };
    if command_buffer.is_null() {
        unsafe {
            SDL_ReleaseGPUTransferBuffer(device, transfer);
            SDL_ReleaseGPUBuffer(device, buffer);
        }
        return Err(last_error(&format!(
            "SDL GPU {label} upload command-buffer acquisition failed"
        )));
    }
    let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
    if copy_pass.is_null() {
        unsafe {
            SDL_CancelGPUCommandBuffer(command_buffer);
            SDL_ReleaseGPUTransferBuffer(device, transfer);
            SDL_ReleaseGPUBuffer(device, buffer);
        }
        return Err(last_error(&format!(
            "SDL GPU {label} upload copy-pass creation failed"
        )));
    }
    let source = SDL_GPUTransferBufferLocation {
        transfer_buffer: transfer,
        offset: 0,
    };
    let destination = SDL_GPUBufferRegion {
        buffer,
        offset: 0,
        size,
    };
    unsafe {
        SDL_UploadToGPUBuffer(copy_pass, &source, &destination, false);
        SDL_EndGPUCopyPass(copy_pass);
    }
    let submitted = unsafe { SDL_SubmitGPUCommandBuffer(command_buffer) };
    unsafe { SDL_ReleaseGPUTransferBuffer(device, transfer) };
    if !submitted {
        unsafe { SDL_ReleaseGPUBuffer(device, buffer) };
        return Err(last_error(&format!("SDL GPU {label} upload failed")));
    }
    Ok(buffer)
}

fn upload_texture_rgba(
    device: *mut SDL_GPUDevice,
    width: u32,
    height: u32,
    rgba: &[u8],
    color_space: TextureColorSpace,
    mipmapped: bool,
) -> Result<*mut SDL_GPUTexture, String> {
    let upload = build_texture_mip_upload(width, height, rgba, color_space, mipmapped)?;
    let info = SDL_GPUTextureCreateInfo {
        r#type: SDL_GPU_TEXTURETYPE_2D,
        format: color_space.format(),
        usage: SDL_GPU_TEXTUREUSAGE_SAMPLER,
        width,
        height,
        layer_count_or_depth: 1,
        num_levels: upload.levels.len() as u32,
        sample_count: SDL_GPU_SAMPLECOUNT_1,
        ..Default::default()
    };
    let texture = unsafe { SDL_CreateGPUTexture(device, &info) };
    if texture.is_null() {
        return Err(last_error("SDL GPU scene texture creation failed"));
    }
    let transfer = match create_mapped_upload(device, &upload.bytes, "scene texture mip chain") {
        Ok(transfer) => transfer,
        Err(err) => {
            unsafe { SDL_ReleaseGPUTexture(device, texture) };
            return Err(err);
        }
    };
    let command_buffer = unsafe { SDL_AcquireGPUCommandBuffer(device) };
    if command_buffer.is_null() {
        unsafe {
            SDL_ReleaseGPUTransferBuffer(device, transfer);
            SDL_ReleaseGPUTexture(device, texture);
        }
        return Err(last_error(
            "SDL GPU texture upload command-buffer acquisition failed",
        ));
    }
    let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
    if copy_pass.is_null() {
        unsafe {
            SDL_CancelGPUCommandBuffer(command_buffer);
            SDL_ReleaseGPUTransferBuffer(device, transfer);
            SDL_ReleaseGPUTexture(device, texture);
        }
        return Err(last_error(
            "SDL GPU texture upload copy-pass creation failed",
        ));
    }
    for (mip_level, level) in upload.levels.iter().enumerate() {
        let source = SDL_GPUTextureTransferInfo {
            transfer_buffer: transfer,
            offset: level.offset,
            pixels_per_row: level.row_pitch / 4,
            rows_per_layer: level.height,
        };
        let destination = SDL_GPUTextureRegion {
            texture,
            mip_level: mip_level as u32,
            layer: 0,
            x: 0,
            y: 0,
            z: 0,
            w: level.width,
            h: level.height,
            d: 1,
        };
        unsafe { SDL_UploadToGPUTexture(copy_pass, &source, &destination, false) };
    }
    unsafe {
        SDL_EndGPUCopyPass(copy_pass);
    }
    let submitted = unsafe { SDL_SubmitGPUCommandBuffer(command_buffer) };
    unsafe { SDL_ReleaseGPUTransferBuffer(device, transfer) };
    if !submitted {
        unsafe { SDL_ReleaseGPUTexture(device, texture) };
        return Err(last_error("SDL GPU texture upload failed"));
    }
    Ok(texture)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextureMipUploadLevel {
    width: u32,
    height: u32,
    offset: u32,
    row_pitch: u32,
    byte_len: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TextureMipUpload {
    bytes: Vec<u8>,
    levels: Vec<TextureMipUploadLevel>,
}

fn build_texture_mip_upload(
    width: u32,
    height: u32,
    rgba: &[u8],
    color_space: TextureColorSpace,
    mipmapped: bool,
) -> Result<TextureMipUpload, String> {
    let expected = texture_byte_len(width, height)?;
    if width == 0 || height == 0 {
        return Err("RGBA texture upload dimensions cannot be zero".to_string());
    }
    if rgba.len() != expected as usize {
        return Err(format!(
            "RGBA texture upload has {} bytes but {width}x{height} requires {expected}",
            rgba.len()
        ));
    }

    let level_count = if mipmapped {
        texture_mip_level_count(width, height)
    } else {
        1
    };
    let estimated_len = texture_mip_upload_byte_len(width, height, level_count)?;
    let mut bytes = Vec::with_capacity(estimated_len as usize);
    let mut levels = Vec::with_capacity(level_count as usize);
    let mut level_width = width;
    let mut level_height = height;
    let mut level_rgba = rgba.to_vec();
    loop {
        let unaligned_offset = u32::try_from(bytes.len())
            .map_err(|_| "texture mip offsets exceed SDL GPU's 4 GiB limit".to_string())?;
        let offset = align_texture_upload(unaligned_offset, TEXTURE_UPLOAD_OFFSET_ALIGNMENT)?;
        bytes.resize(offset as usize, 0);
        let byte_len = texture_byte_len(level_width, level_height)?;
        let row_pitch = align_texture_upload(
            level_width
                .checked_mul(4)
                .ok_or_else(|| "texture mip row size exceeds SDL GPU limits".to_string())?,
            TEXTURE_UPLOAD_ROW_ALIGNMENT,
        )?;
        let storage_len = row_pitch
            .checked_mul(level_height)
            .ok_or_else(|| "texture mip storage exceeds SDL GPU limits".to_string())?;
        let storage_end = offset
            .checked_add(storage_len)
            .ok_or_else(|| "texture mip chain exceeds SDL GPU upload limits".to_string())?;
        bytes.resize(storage_end as usize, 0);
        let packed_row_len = level_width as usize * 4;
        for row in 0..level_height as usize {
            let source_start = row * packed_row_len;
            let destination_start = offset as usize + row * row_pitch as usize;
            bytes[destination_start..destination_start + packed_row_len]
                .copy_from_slice(&level_rgba[source_start..source_start + packed_row_len]);
        }
        levels.push(TextureMipUploadLevel {
            width: level_width,
            height: level_height,
            offset,
            row_pitch,
            byte_len,
        });
        if level_width == 1 && level_height == 1 {
            break;
        }
        if levels.len() == level_count as usize {
            break;
        }

        let next_width = (level_width / 2).max(1);
        let next_height = (level_height / 2).max(1);
        level_rgba = downsample_rgba_level(
            level_width,
            level_height,
            &level_rgba,
            next_width,
            next_height,
            color_space,
        );
        level_width = next_width;
        level_height = next_height;
    }
    debug_assert_eq!(levels.len(), level_count as usize);
    debug_assert_eq!(bytes.len(), estimated_len as usize);
    Ok(TextureMipUpload { bytes, levels })
}

fn texture_mip_level_count(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return 0;
    }
    u32::BITS - width.max(height).leading_zeros()
}

const TEXTURE_UPLOAD_ROW_ALIGNMENT: u32 = 256;
const TEXTURE_UPLOAD_OFFSET_ALIGNMENT: u32 = 512;

#[cfg(test)]
fn texture_mip_chain_byte_len(width: u32, height: u32) -> Result<u32, String> {
    texture_mip_upload_byte_len(width, height, texture_mip_level_count(width, height))
}

fn texture_mip_upload_byte_len(width: u32, height: u32, level_count: u32) -> Result<u32, String> {
    let mut width = width;
    let mut height = height;
    let mut total = 0_u32;
    if width == 0 || height == 0 || level_count == 0 {
        return Err("texture mip-chain dimensions cannot be zero".to_string());
    }
    for level in 0..level_count {
        total = align_texture_upload(total, TEXTURE_UPLOAD_OFFSET_ALIGNMENT)?;
        let row_pitch = align_texture_upload(
            width
                .checked_mul(4)
                .ok_or_else(|| "texture mip row size exceeds SDL GPU limits".to_string())?,
            TEXTURE_UPLOAD_ROW_ALIGNMENT,
        )?;
        total = total
            .checked_add(
                row_pitch
                    .checked_mul(height)
                    .ok_or_else(|| "texture mip storage exceeds SDL GPU limits".to_string())?,
            )
            .ok_or_else(|| "texture mip chain exceeds SDL GPU upload limits".to_string())?;
        if level + 1 == level_count {
            return Ok(total);
        }
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    unreachable!("nonzero mip count must return from the loop")
}

fn align_texture_upload(value: u32, alignment: u32) -> Result<u32, String> {
    debug_assert!(alignment.is_power_of_two());
    value
        .checked_add(alignment - 1)
        .map(|value| value & !(alignment - 1))
        .ok_or_else(|| "texture upload alignment exceeds SDL GPU limits".to_string())
}

fn downsample_rgba_level(
    source_width: u32,
    source_height: u32,
    source: &[u8],
    width: u32,
    height: u32,
    color_space: TextureColorSpace,
) -> Vec<u8> {
    let mut output = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let start_y = ((u64::from(y) * u64::from(source_height)) / u64::from(height)) as u32;
        let end_y = (((u64::from(y) + 1) * u64::from(source_height)) / u64::from(height))
            .max(u64::from(start_y + 1)) as u32;
        for x in 0..width {
            let start_x = ((u64::from(x) * u64::from(source_width)) / u64::from(width)) as u32;
            let end_x = (((u64::from(x) + 1) * u64::from(source_width)) / u64::from(width))
                .max(u64::from(start_x + 1)) as u32;
            let mut rgb = [0.0_f32; 3];
            let mut alpha_sum = 0.0_f32;
            let mut color_weight = 0.0_f32;
            let mut samples = 0_u32;
            for source_y in start_y..end_y {
                for source_x in start_x..end_x {
                    let index = ((source_y * source_width + source_x) * 4) as usize;
                    let alpha = f32::from(source[index + 3]) / 255.0;
                    alpha_sum += alpha;
                    let weight = match color_space {
                        // Straight-alpha color maps exclude transparent RGB so
                        // hidden matte colors cannot bleed into mip edges.
                        TextureColorSpace::Srgb => alpha,
                        // Normal/ORM maps are data. Their alpha channel is not
                        // a coverage signal and must not bias RGB reduction.
                        TextureColorSpace::Linear => 1.0,
                    };
                    color_weight += weight;
                    for channel in 0..3 {
                        let encoded = source[index + channel];
                        let value = match color_space {
                            TextureColorSpace::Linear => f32::from(encoded) / 255.0,
                            TextureColorSpace::Srgb => srgb_channel_to_linear(encoded),
                        };
                        rgb[channel] += value * weight;
                    }
                    samples += 1;
                }
            }
            let inverse_color_weight = 1.0 / color_weight.max(f32::EPSILON);
            for value in &mut rgb {
                *value *= inverse_color_weight;
            }
            output.extend(rgb.map(|value| match color_space {
                TextureColorSpace::Linear => linear_channel_to_u8(value),
                TextureColorSpace::Srgb => linear_channel_to_srgb(value),
            }));
            output.push(linear_channel_to_u8(alpha_sum / samples as f32));
        }
    }
    output
}

fn srgb_channel_to_linear(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_channel_to_srgb(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    linear_channel_to_u8(encoded)
}

fn linear_channel_to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn create_mapped_upload(
    device: *mut SDL_GPUDevice,
    bytes: &[u8],
    label: &str,
) -> Result<*mut SDL_GPUTransferBuffer, String> {
    let size = u32::try_from(bytes.len())
        .map_err(|_| format!("{label} upload exceeds SDL GPU's 4 GiB transfer limit"))?;
    let info = SDL_GPUTransferBufferCreateInfo {
        usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD,
        size,
        ..Default::default()
    };
    let transfer = unsafe { SDL_CreateGPUTransferBuffer(device, &info) };
    if transfer.is_null() {
        return Err(last_error(&format!(
            "SDL GPU {label} transfer-buffer creation failed"
        )));
    }
    let mapped = unsafe { SDL_MapGPUTransferBuffer(device, transfer, false) };
    if mapped.is_null() {
        unsafe { SDL_ReleaseGPUTransferBuffer(device, transfer) };
        return Err(last_error(&format!(
            "SDL GPU {label} transfer-buffer mapping failed"
        )));
    }
    unsafe {
        copy_nonoverlapping(bytes.as_ptr(), mapped.cast::<u8>(), bytes.len());
        SDL_UnmapGPUTransferBuffer(device, transfer);
    }
    Ok(transfer)
}

fn texture_rgba_bytes(texture: &TextureAsset) -> Result<Vec<u8>, String> {
    let expected_pixels = texture
        .width
        .checked_mul(texture.height)
        .ok_or_else(|| "texture dimensions overflow host address space".to_string())?;
    if texture.pixels.len() != expected_pixels {
        return Err(format!(
            "texture has {} colors but dimensions require {expected_pixels}",
            texture.pixels.len()
        ));
    }
    if !texture.alpha.is_empty() && texture.alpha.len() != expected_pixels {
        return Err(format!(
            "texture has {} alpha samples but dimensions require {expected_pixels}",
            texture.alpha.len()
        ));
    }
    let byte_len = expected_pixels
        .checked_mul(4)
        .ok_or_else(|| "texture RGBA byte size overflows host address space".to_string())?;
    let mut rgba = Vec::with_capacity(byte_len);
    for (index, color) in texture.pixels.iter().copied().enumerate() {
        rgba.extend_from_slice(&[
            color.r(),
            color.g(),
            color.b(),
            texture.alpha.get(index).copied().unwrap_or(255),
        ]);
    }
    Ok(rgba)
}

fn texture_byte_len(width: u32, height: u32) -> Result<u32, String> {
    width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "texture dimensions overflow SDL GPU upload limits".to_string())
}

fn material_needs_blending(material: &GraphicsMaterial, texture_translucent: bool) -> bool {
    material.opacity < 1.0 || (texture_translucent && material.alpha_cutoff <= 0.0)
}

fn model_draw_uv_set(draw_index: usize, draw: &SceneModelDraw) -> Result<u8, String> {
    let mut bindings = draw.material_binding.textures();
    let Some((_, first)) = bindings.next() else {
        return Ok(0);
    };
    if bindings.any(|(_, binding)| binding.tex_coord != first.tex_coord) {
        return Err(format!(
            "model draw {draw_index} mixes UV sets within one material; the native PBR pass requires one UV set per primitive"
        ));
    }
    Ok(first.tex_coord)
}

fn effective_texture_filter(filter: TextureFilter, base_has_alpha: bool) -> TextureFilter {
    if filter == TextureFilter::Trilinear && base_has_alpha {
        // Match the software renderer: without explicit alpha-coverage
        // preservation, cutout silhouettes and their shadows thin in mips.
        TextureFilter::Linear
    } else {
        filter
    }
}

fn as_bytes<T: Copy>(values: &[T]) -> &[u8] {
    let len = values.len().saturating_mul(size_of::<T>());
    // SAFETY: `T: Copy` upload values are read as their stable byte
    // representation, and the returned slice cannot outlive `values`.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast::<u8>(), len) }
}

fn push_vertex_uniform<T>(command_buffer: *mut SDL_GPUCommandBuffer, slot: u32, value: &T) {
    unsafe {
        SDL_PushGPUVertexUniformData(
            command_buffer,
            slot,
            (value as *const T).cast::<c_void>(),
            size_of::<T>() as u32,
        )
    }
}

fn push_fragment_uniform<T>(command_buffer: *mut SDL_GPUCommandBuffer, slot: u32, value: &T) {
    unsafe {
        SDL_PushGPUFragmentUniformData(
            command_buffer,
            slot,
            (value as *const T).cast::<c_void>(),
            size_of::<T>() as u32,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptureChannelOrder {
    Rgba,
    Bgra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CaptureLayout {
    row_pitch: u32,
    pixels_per_row: u32,
    byte_len: u32,
    channel_order: CaptureChannelOrder,
}

impl CaptureLayout {
    fn new(format: SDL_GPUTextureFormat, width: u32, height: u32) -> Result<Self, String> {
        let channel_order = if format == SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM
            || format == SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM_SRGB
        {
            CaptureChannelOrder::Rgba
        } else if format == SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM
            || format == SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM_SRGB
        {
            CaptureChannelOrder::Bgra
        } else {
            return Err(format!(
                "native frame capture requires an RGBA8 or BGRA8 SDR swapchain, got SDL format {}",
                format.value()
            ));
        };

        let packed_pitch = width
            .checked_mul(4)
            .ok_or_else(|| "native frame capture row size exceeds SDL GPU limits".to_string())?;
        // D3D12 requires 256-byte rows. Keeping that alignment everywhere
        // avoids SDL allocating an implicit repack buffer on that backend.
        let row_pitch = packed_pitch
            .checked_add(255)
            .map(|value| value & !255)
            .ok_or_else(|| "native frame capture row alignment overflowed".to_string())?;
        let byte_len = row_pitch
            .checked_mul(height)
            .ok_or_else(|| "native frame capture exceeds SDL GPU's 4 GiB limit".to_string())?;
        Ok(Self {
            row_pitch,
            pixels_per_row: row_pitch / 4,
            byte_len,
            channel_order,
        })
    }
}

fn submit_and_read_capture(
    device: *mut SDL_GPUDevice,
    command_buffer: *mut SDL_GPUCommandBuffer,
    download: *mut SDL_GPUTransferBuffer,
    width: u32,
    height: u32,
    layout: CaptureLayout,
) -> Result<FrameCapture, String> {
    let fence = unsafe { SDL_SubmitGPUCommandBufferAndAcquireFence(command_buffer) };
    if fence.is_null() {
        return Err(last_error(
            "SDL GPU capture command-buffer submission failed",
        ));
    }
    let waited = unsafe { SDL_WaitForGPUFences(device, true, &fence, 1) };
    if !waited {
        let mut err = last_error("SDL GPU capture fence wait failed");
        // Preserve transfer-buffer lifetime safety even if the narrower fence
        // wait itself fails. SDL defers released resource destruction, but an
        // idle wait also prevents this buffer from being recycled too early.
        let idle = unsafe { SDL_WaitForGPUIdle(device) };
        let idle_err = (!idle).then(|| last_error("GPU idle fallback also failed"));
        unsafe { SDL_ReleaseGPUFence(device, fence) };
        if let Some(idle_err) = idle_err {
            err.push_str("; ");
            err.push_str(&idle_err);
        }
        return Err(err);
    }

    let mapped = unsafe { SDL_MapGPUTransferBuffer(device, download, false) };
    if mapped.is_null() {
        unsafe { SDL_ReleaseGPUFence(device, fence) };
        return Err(last_error("SDL GPU capture download-buffer mapping failed"));
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(mapped.cast::<u8>(), layout.byte_len as usize) };
    let width =
        usize::try_from(width).map_err(|_| "native capture width exceeds host limits".to_string());
    let height = usize::try_from(height)
        .map_err(|_| "native capture height exceeds host limits".to_string());
    let row_pitch = usize::try_from(layout.row_pitch)
        .map_err(|_| "native capture row pitch exceeds host limits".to_string());
    let capture = match (width, height, row_pitch) {
        (Ok(width), Ok(height), Ok(row_pitch)) => match layout.channel_order {
            CaptureChannelOrder::Rgba => {
                FrameCapture::from_strided_rgba(width, height, row_pitch, bytes)
            }
            CaptureChannelOrder::Bgra => {
                FrameCapture::from_strided_bgra(width, height, row_pitch, bytes)
            }
        },
        (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => Err(err),
    };
    unsafe {
        SDL_UnmapGPUTransferBuffer(device, download);
        SDL_ReleaseGPUFence(device, fence);
    }
    capture
}

#[cfg(test)]
mod tests {
    use crate::{
        Color, GraphicsMaterial, GraphicsResources, NativeMultisampling, TextureAsset,
        TextureFilter,
    };

    use super::{
        CaptureChannelOrder, CaptureLayout, MAX_TEXTURE_MIP_LOD, MeshCacheKey, TextureCacheKey,
        TextureColorSpace, build_texture_mip_upload, choose_supported_multisampling,
        material_needs_blending, mesh_cache_key_is_current, render_texture_color_target,
        scene_clear_color, scene_color_target, scene_sampler_descriptors, sdl_sample_count,
        texture_byte_len, texture_cache_key_is_current, texture_mip_chain_byte_len,
        texture_mip_level_count, texture_rgba_bytes,
    };

    #[test]
    fn multisampling_falls_back_through_supported_quality_levels() {
        assert_eq!(
            choose_supported_multisampling(NativeMultisampling::X4, |level| {
                level == NativeMultisampling::X2
            }),
            NativeMultisampling::X2
        );
        assert_eq!(
            choose_supported_multisampling(NativeMultisampling::X4, |_| false),
            NativeMultisampling::Off
        );
        assert_eq!(
            choose_supported_multisampling(NativeMultisampling::X2, |level| {
                level == NativeMultisampling::X2
            }),
            NativeMultisampling::X2
        );
        assert_eq!(
            choose_supported_multisampling(NativeMultisampling::Off, |_| {
                panic!("disabled multisampling must not query adapter support")
            }),
            NativeMultisampling::Off
        );
        assert!(sdl_sample_count(NativeMultisampling::X4) == super::SDL_GPU_SAMPLECOUNT_4);
    }

    #[test]
    fn multisample_scene_target_resolves_once_into_single_sample_output() {
        let multisample = std::ptr::dangling_mut::<super::SDL_GPUTexture>();
        let resolved = std::ptr::without_provenance_mut::<super::SDL_GPUTexture>(2);
        let clear = super::SDL_FColor {
            r: 0.1,
            g: 0.2,
            b: 0.3,
            a: 1.0,
        };

        let target = scene_color_target(multisample, resolved, clear, NativeMultisampling::X4);
        assert_eq!(target.texture, multisample);
        assert_eq!(target.resolve_texture, resolved);
        assert!(target.store_op == super::SDL_GPU_STOREOP_RESOLVE);
        assert!(target.cycle);

        let target = scene_color_target(
            std::ptr::null_mut(),
            resolved,
            clear,
            NativeMultisampling::Off,
        );
        assert_eq!(target.texture, resolved);
        assert!(target.resolve_texture.is_null());
        assert!(target.store_op == super::SDL_GPU_STOREOP_STORE);
    }

    #[test]
    fn persistent_render_texture_cycles_color_and_resolve_storage() {
        let multisample = std::ptr::dangling_mut::<super::SDL_GPUTexture>();
        let resolved = std::ptr::without_provenance_mut::<super::SDL_GPUTexture>(2);
        let target = render_texture_color_target(
            multisample,
            resolved,
            super::SDL_FColor::default(),
            NativeMultisampling::X4,
        );

        assert!(target.cycle);
        assert!(target.cycle_resolve_texture);
        assert_eq!(target.texture, multisample);
        assert_eq!(target.resolve_texture, resolved);

        let target = render_texture_color_target(
            std::ptr::null_mut(),
            resolved,
            super::SDL_FColor::default(),
            NativeMultisampling::Off,
        );
        assert!(target.cycle);
        assert!(!target.cycle_resolve_texture);
        assert_eq!(target.texture, resolved);
    }

    #[test]
    fn hdr_clear_color_is_decoded_to_linear_while_compatibility_stays_encoded() {
        let color = Color::rgb(128, 64, 255);
        let compatibility = scene_clear_color(color, false);
        assert!((compatibility.r - 128.0 / 255.0).abs() < 0.0001);
        assert!((compatibility.g - 64.0 / 255.0).abs() < 0.0001);
        assert_eq!(compatibility.b, 1.0);

        let hdr = scene_clear_color(color, true);
        assert!((hdr.r - 0.215_86).abs() < 0.0001);
        assert!((hdr.g - 0.051_27).abs() < 0.0001);
        assert_eq!(hdr.b, 1.0);
        assert_eq!(hdr.a, 1.0);
    }

    #[test]
    fn capture_rows_use_cross_backend_alignment_without_repacking_pixels() {
        let rgba = CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM, 65, 3)
            .expect("RGBA8 capture layout");
        assert_eq!(rgba.row_pitch, 512);
        assert_eq!(rgba.pixels_per_row, 128);
        assert_eq!(rgba.byte_len, 1_536);
        assert_eq!(rgba.channel_order, CaptureChannelOrder::Rgba);

        let bgra = CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM_SRGB, 64, 2)
            .expect("BGRA8 capture layout");
        assert_eq!(bgra.row_pitch, 256);
        assert_eq!(bgra.byte_len, 512);
        assert_eq!(bgra.channel_order, CaptureChannelOrder::Bgra);
    }

    #[test]
    fn capture_layout_rejects_hdr_and_overflowing_targets() {
        assert!(
            CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_R16G16B16A16_FLOAT, 320, 200).is_err()
        );
        assert!(
            CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM, u32::MAX, 2).is_err()
        );
    }

    #[test]
    fn cache_keys_include_typed_handle_and_revision() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(crate::Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let first_mesh_revision = resources.mesh_revision(mesh).unwrap();
        let first_mesh_key = MeshCacheKey {
            handle: mesh,
            revision: first_mesh_revision,
        };
        assert!(mesh_cache_key_is_current(first_mesh_key, &resources));
        resources
            .replace_mesh(mesh, crate::Mesh::cube(2.0, Color::WHITE))
            .unwrap();
        let second_mesh_revision = resources.mesh_revision(mesh).unwrap();
        assert!(!mesh_cache_key_is_current(first_mesh_key, &resources));
        assert_ne!(
            MeshCacheKey {
                handle: mesh,
                revision: first_mesh_revision,
            },
            MeshCacheKey {
                handle: mesh,
                revision: second_mesh_revision,
            }
        );

        let texture = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let first_texture_revision = resources.texture_revision(texture).unwrap();
        let first_texture_key = TextureCacheKey {
            handle: texture,
            revision: first_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mipmapped: false,
        };
        assert!(texture_cache_key_is_current(first_texture_key, &resources));
        resources
            .replace_texture(texture, TextureAsset::solid(2, 1, Color::BLACK))
            .unwrap();
        let second_texture_revision = resources.texture_revision(texture).unwrap();
        assert!(!texture_cache_key_is_current(first_texture_key, &resources));
        assert_ne!(
            TextureCacheKey {
                handle: texture,
                revision: first_texture_revision,
                color_space: TextureColorSpace::Linear,
                mipmapped: false,
            },
            TextureCacheKey {
                handle: texture,
                revision: second_texture_revision,
                color_space: TextureColorSpace::Linear,
                mipmapped: false,
            }
        );
        assert_ne!(
            TextureCacheKey {
                handle: texture,
                revision: second_texture_revision,
                color_space: TextureColorSpace::Srgb,
                mipmapped: false,
            },
            TextureCacheKey {
                handle: texture,
                revision: second_texture_revision,
                color_space: TextureColorSpace::Srgb,
                mipmapped: true,
            }
        );
        assert_ne!(
            TextureCacheKey {
                handle: texture,
                revision: second_texture_revision,
                color_space: TextureColorSpace::Linear,
                mipmapped: false,
            },
            TextureCacheKey {
                handle: texture,
                revision: second_texture_revision,
                color_space: TextureColorSpace::Srgb,
                mipmapped: false,
            }
        );

        let current_mesh_key = MeshCacheKey {
            handle: mesh,
            revision: second_mesh_revision,
        };
        let current_texture_key = TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mipmapped: false,
        };
        resources.remove_mesh(mesh).unwrap();
        resources.remove_texture(texture).unwrap();
        assert!(!mesh_cache_key_is_current(current_mesh_key, &resources));
        assert!(!texture_cache_key_is_current(
            current_texture_key,
            &resources
        ));
    }

    #[test]
    fn texture_upload_interleaves_optional_alpha() {
        let texture = TextureAsset {
            width: 2,
            height: 1,
            pixels: vec![Color::rgb(1, 2, 3), Color::rgb(4, 5, 6)],
            alpha: vec![7, 8],
        };
        assert_eq!(
            texture_rgba_bytes(&texture).unwrap(),
            vec![1, 2, 3, 7, 4, 5, 6, 8]
        );

        let opaque = TextureAsset::solid(1, 1, Color::rgb(9, 10, 11));
        assert_eq!(texture_rgba_bytes(&opaque).unwrap(), vec![9, 10, 11, 255]);
    }

    #[test]
    fn gpu_mip_layout_covers_npot_and_single_texel_textures() {
        let rgba = vec![255; 7 * 3 * 4];
        let upload =
            build_texture_mip_upload(7, 3, &rgba, TextureColorSpace::Linear, true).unwrap();
        assert_eq!(texture_mip_level_count(7, 3), 3);
        assert_eq!(texture_mip_chain_byte_len(7, 3), Ok(1_792));
        assert_eq!(
            upload
                .levels
                .iter()
                .map(|level| (
                    level.width,
                    level.height,
                    level.offset,
                    level.row_pitch,
                    level.byte_len
                ))
                .collect::<Vec<_>>(),
            [
                (7, 3, 0, 256, 84),
                (3, 1, 1_024, 256, 12),
                (1, 1, 1_536, 256, 4)
            ]
        );
        assert_eq!(upload.bytes.len(), 1_792);

        let single =
            build_texture_mip_upload(1, 1, &[1, 2, 3, 4], TextureColorSpace::Srgb, true).unwrap();
        assert_eq!(texture_mip_level_count(1, 1), 1);
        assert_eq!(single.levels.len(), 1);
        assert_eq!(&single.bytes[..4], &[1, 2, 3, 4]);
        assert!(single.bytes[4..].iter().all(|byte| *byte == 0));

        let base_only =
            build_texture_mip_upload(7, 3, &rgba, TextureColorSpace::Linear, false).unwrap();
        assert_eq!(base_only.levels.len(), 1);
        assert_eq!(base_only.bytes.len(), 768);
    }

    #[test]
    fn gpu_mips_include_npot_edges_and_filter_alpha_without_color_fringes() {
        let source = [
            255, 0, 0, 255, // opaque red
            0, 255, 0, 255, // opaque green
            0, 0, 255, 0, // transparent blue must not tint the mip
        ];
        let linear =
            build_texture_mip_upload(3, 1, &source, TextureColorSpace::Linear, true).unwrap();
        let linear_last = linear.levels.last().unwrap();
        assert_eq!(
            &linear.bytes[linear_last.offset as usize..linear_last.offset as usize + 4],
            &[85, 85, 85, 170]
        );

        let srgb = build_texture_mip_upload(3, 1, &source, TextureColorSpace::Srgb, true).unwrap();
        let srgb_last = srgb.levels.last().unwrap();
        assert_eq!(
            &srgb.bytes[srgb_last.offset as usize..srgb_last.offset as usize + 4],
            &[188, 188, 0, 170]
        );
    }

    #[test]
    fn gpu_sampler_modes_keep_bilinear_base_only_and_mipmapped_anisotropic_distinct() {
        let samplers = scene_sampler_descriptors(8.0);
        assert!(samplers.nearest.min_filter == super::SDL_GPU_FILTER_NEAREST);
        assert_eq!(samplers.nearest.max_lod, 0.0);
        assert!(samplers.linear.min_filter == super::SDL_GPU_FILTER_LINEAR);
        assert!(samplers.linear.mipmap_mode == super::SDL_GPU_SAMPLERMIPMAPMODE_NEAREST);
        assert_eq!(samplers.linear.max_lod, 0.0);
        assert!(samplers.trilinear.mipmap_mode == super::SDL_GPU_SAMPLERMIPMAPMODE_LINEAR);
        assert_eq!(samplers.trilinear.max_lod, MAX_TEXTURE_MIP_LOD);
        assert_eq!(samplers.trilinear.max_anisotropy, 8.0);
        assert!(samplers.trilinear.enable_anisotropy);

        let fallback = scene_sampler_descriptors(1.0);
        assert!(!fallback.trilinear.enable_anisotropy);
        assert_eq!(fallback.trilinear.max_anisotropy, 1.0);
        assert_eq!(scene_sampler_descriptors(0.0).trilinear.max_anisotropy, 1.0);
        assert_eq!(
            scene_sampler_descriptors(999.0).trilinear.max_anisotropy,
            16.0
        );
        assert_eq!(
            scene_sampler_descriptors(f32::NAN).trilinear.max_anisotropy,
            1.0
        );

        assert_eq!(
            super::effective_texture_filter(TextureFilter::Trilinear, true),
            TextureFilter::Linear
        );
        assert_eq!(
            super::effective_texture_filter(TextureFilter::Trilinear, false),
            TextureFilter::Trilinear
        );
    }

    #[test]
    fn material_color_spaces_choose_srgb_only_for_color_data() {
        assert!(
            TextureColorSpace::Srgb.format() == super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM_SRGB
        );
        assert!(TextureColorSpace::Linear.format() == super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM);
    }

    #[test]
    fn blend_classification_keeps_cutouts_depth_writing() {
        let mut material = GraphicsMaterial::default();
        assert!(!material_needs_blending(&material, false));
        assert!(material_needs_blending(&material, true));

        material.alpha_cutoff = 0.5;
        assert!(!material_needs_blending(&material, true));
        material.opacity = 0.75;
        assert!(material_needs_blending(&material, true));
    }

    #[test]
    fn texture_upload_size_is_checked() {
        assert_eq!(texture_byte_len(1920, 1080), Ok(8_294_400));
        assert!(texture_byte_len(u32::MAX, 2).is_err());
    }
}
