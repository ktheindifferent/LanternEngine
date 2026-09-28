//! SDL GPU implementation of Lantern's backend-neutral indexed scene packet.
//!
//! This module deliberately owns raw SDL GPU objects and selects Lantern's MSL
//! pack on macOS or its precompiled SPIR-V pack on Linux.

use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::{BuildHasherDefault, Hasher};
use std::mem::size_of;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::OnceLock;
use std::time::Instant;

use sdl3_sys::everything::*;

use crate::assets::TextureMipMode;
use crate::gpu_post::{
    GpuPostUniform, POST_FRAGMENT_SAMPLER_COUNT, POST_FRAGMENT_SPIRV,
    POST_FRAGMENT_UNIFORM_BUFFER_COUNT, POST_METAL_SOURCE, POST_UNIFORM_SLOT, POST_VERTEX_SPIRV,
};
use crate::gpu_shader::{
    GpuDrawUniform, GpuFrameUniform, GpuMatrix4, GpuShadowDrawUniform, GpuShadowFrameUniform,
    GpuVertex, SCENE_BASE_COLOR_TEXTURE_SLOT, SCENE_COLOR_ATTRIBUTE, SCENE_COLOR_OFFSET,
    SCENE_DRAW_UNIFORM_SLOT, SCENE_FRAGMENT_SAMPLER_COUNT, SCENE_FRAGMENT_SPIRV,
    SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT, SCENE_INSTANCE_BUFFER_SLOT,
    SCENE_INSTANCE_MODEL_ATTRIBUTE, SCENE_INSTANCE_MODEL_OFFSET, SCENE_INSTANCE_NORMAL_ATTRIBUTE,
    SCENE_INSTANCE_NORMAL_OFFSET, SCENE_INSTANCE_STRIDE, SCENE_INSTANCED_VERTEX_SPIRV,
    SCENE_METAL_SOURCE, SCENE_NORMAL_ATTRIBUTE, SCENE_NORMAL_OFFSET, SCENE_POSITION_ATTRIBUTE,
    SCENE_POSITION_OFFSET, SCENE_SHADOW_FRAGMENT_SAMPLER_COUNT, SCENE_SHADOW_FRAGMENT_SPIRV,
    SCENE_SHADOW_SAMPLER_SLOT, SCENE_UV_ATTRIBUTE, SCENE_UV_OFFSET, SCENE_VERTEX_BUFFER_SLOT,
    SCENE_VERTEX_SPIRV, SCENE_VERTEX_STRIDE, SCENE_VERTEX_UNIFORM_BUFFER_COUNT,
    SHADOW_DRAW_UNIFORM_SLOT, SHADOW_FRAGMENT_DRAW_UNIFORM_SLOT, SHADOW_FRAGMENT_SAMPLER_COUNT,
    SHADOW_FRAGMENT_SPIRV, SHADOW_FRAGMENT_UNIFORM_BUFFER_COUNT, SHADOW_FRAME_UNIFORM_SLOT,
    SHADOW_INSTANCED_VERTEX_SPIRV, SHADOW_METAL_SOURCE, SHADOW_VERTEX_SPIRV,
    SHADOW_VERTEX_UNIFORM_BUFFER_COUNT,
};
use crate::graphics::{DrawPassVisibility, GraphicsResourceStamp};
use crate::{
    FrameCapture, GraphicsLifecycle, GraphicsMaterial, GraphicsRenderTexture, GraphicsResources,
    MaterialHandle, Mesh, MeshHandle, NativeMultisampling, PbrAlphaMode, PbrTextureBinding,
    ResourceRevision, SceneDraw, SceneModelDraw, ScenePacket, TextureAsset, TextureFilter,
    TextureHandle,
};

use super::{
    NativeShaderBackend, PendingSwapchainFrame, SdlSceneOverlay, SdlScenePresentation, last_error,
};

#[path = "gpu_scene/instances.rs"]
mod instances;
#[path = "gpu_scene/mips.rs"]
mod mips;
#[path = "gpu_scene/model.rs"]
mod model;
#[path = "gpu_scene/targets.rs"]
mod targets;
use instances::{DrawCommand, InstanceStream, PreparedDrawPlan, release_instance_streams};
use mips::{build_texture_mip_upload, srgb_channel_to_linear};
use model::{
    DeformationIdentity, ModelFaceMode, NativeModelGeometry, NativeModelRenderer, model_face_mode,
};
use targets::take_inactive_targets;

const HDR_SCENE_FORMAT: SDL_GPUTextureFormat = SDL_GPU_TEXTUREFORMAT_R16G16B16A16_FLOAT;

/// Fast deterministic hashing for renderer-private numeric resource keys.
/// These handles and revisions are trusted engine values, not attacker-owned
/// strings, so SipHash's collision-hardening cost only taxes every draw in the
/// warm resource-cache lookup path.
struct ResourceCacheHasher(u64);

impl Default for ResourceCacheHasher {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl ResourceCacheHasher {
    #[inline]
    fn write_numeric(&mut self, value: u64) {
        // Derived hashes for typed handles, revisions, and bitwise float keys
        // arrive as a short sequence of integer words. Mix each word directly
        // instead of feeding it through the byte-oriented fallback below.
        let mut word = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
        word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        word ^= word >> 31;
        self.0 = self.0.rotate_left(27).wrapping_mul(0x3c79_ac49_2ba7_b653) ^ word;
    }
}

impl Hasher for ResourceCacheHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.write_numeric(u64::from(value));
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.write_numeric(value);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.write_numeric(value as u64);
    }
}

type ResourceCacheMap<K, V> = HashMap<K, V, BuildHasherDefault<ResourceCacheHasher>>;

// Prevent a game that authors continuously varying per-instance UV scales
// from turning the cross-frame prepared-state cache into an unbounded history.
// Dense surveyed scenes normally use hundreds of exact identities.
const PERSISTENT_STATIC_PREPARED_CACHE_MAX_ENTRIES: usize = 4_096;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct MeshCacheKey {
    handle: MeshHandle,
    revision: ResourceRevision,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct StaticInstanceKey {
    mesh: MeshCacheKey,
    material: MaterialHandle,
    material_revision: ResourceRevision,
    uv_scale_bits: [u32; 2],
}

fn static_instance_key(draw: &SceneDraw) -> StaticInstanceKey {
    StaticInstanceKey {
        mesh: MeshCacheKey {
            handle: draw.mesh,
            revision: draw.mesh_revision,
        },
        material: draw.material,
        material_revision: draw.material_revision,
        uv_scale_bits: [draw.uv_scale.x.to_bits(), draw.uv_scale.y.to_bits()],
    }
}

fn static_scene_run_end(
    draws: &[SceneDraw],
    start: usize,
    key: StaticInstanceKey,
    blended: bool,
) -> usize {
    let mut end = start + 1;
    if blended {
        return end;
    }
    while end < draws.len()
        && draws[end].submission_index == draws[end - 1].submission_index.saturating_add(1)
        && static_instance_key(&draws[end]) == key
    {
        end += 1;
    }
    end
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct TextureCacheKey {
    handle: TextureHandle,
    revision: ResourceRevision,
    color_space: TextureColorSpace,
    mip_mode: TextureMipMode,
}

fn mesh_cache_key_is_current(key: MeshCacheKey, resources: &GraphicsResources) -> bool {
    resources.mesh_revision(key.handle) == Some(key.revision)
}

fn texture_cache_key_is_current(key: TextureCacheKey, resources: &GraphicsResources) -> bool {
    resources.texture_revision(key.handle) == Some(key.revision)
}

fn texture_upload_diagnostics_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("LANTERN_GPU_TEXTURE_DIAGNOSTICS").is_some())
}

fn prepare_cache_diagnostics_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("LANTERN_GPU_PREPARE_CACHE_DIAGNOSTICS").is_some())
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
    first_index: u32,
    vertex_offset: i32,
}

// Static scenes revisit hundreds of small catalog meshes in strict authored
// order. Giving every mesh a separate pair of buffers forced SDL and Vulkan to
// rebind vertex/index state at nearly every command. Append immutable meshes
// into moderately sized pages instead: draw order and bytes remain exact, while
// all meshes sharing a page can keep the same two GPU bindings.
const STATIC_VERTEX_PAGE_BYTES: u32 = 16 * 1_024 * 1_024;
const STATIC_INDEX_PAGE_BYTES: u32 = 4 * 1_024 * 1_024;

struct StaticMeshPage {
    vertex_buffer: *mut SDL_GPUBuffer,
    index_buffer: *mut SDL_GPUBuffer,
    vertex_capacity: u32,
    index_capacity: u32,
    vertex_used: u32,
    index_used: u32,
}

impl StaticMeshPage {
    fn can_fit(&self, vertex_bytes: u32, index_bytes: u32) -> bool {
        self.vertex_used
            .checked_add(vertex_bytes)
            .is_some_and(|end| end <= self.vertex_capacity)
            && self
                .index_used
                .checked_add(index_bytes)
                .is_some_and(|end| end <= self.index_capacity)
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShadowSamplerBindingKey {
    texture: *mut SDL_GPUTexture,
    sampler: *mut SDL_GPUSampler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MaterialSamplerBindingKey {
    textures: [*mut SDL_GPUTexture; 5],
    sampler: *mut SDL_GPUSampler,
    count: u8,
}

#[derive(Clone, Copy)]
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

    fn first_index(&self) -> u32 {
        match self {
            Self::Static(mesh) => mesh.first_index,
            Self::Model(_) => 0,
        }
    }

    fn vertex_offset(&self) -> i32 {
        match self {
            Self::Static(mesh) => mesh.vertex_offset,
            Self::Model(_) => 0,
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

#[derive(Clone, Copy)]
struct PreparedDraw {
    geometry: PreparedGeometry,
    textures: PreparedMaterialTextures,
    sampler: *mut SDL_GPUSampler,
    uniform: GpuDrawUniform,
    shadow_uniform: GpuShadowDrawUniform,
    blend: bool,
    model_face_mode: Option<ModelFaceMode>,
    submission_index: u64,
    static_instance_key: Option<StaticInstanceKey>,
    /// Exact source range in `ScenePacket::draws` when this prepared record
    /// represents a complete adjacent opaque instance run. Keeping only one
    /// heavyweight `PreparedDraw` per run avoids repacking identical material,
    /// texture, and GPU-resource state for every transform.
    static_scene_draw_range: Option<StaticSceneDrawRange>,
    pass_visibility: DrawPassVisibility,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StaticSceneDrawRange {
    start: usize,
    count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorPipelineKey {
    Static { blend: bool, instanced: bool },
    Model { blend: bool, face: ModelFaceMode },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShadowPipelineKey {
    Static { instanced: bool },
    Model(ModelFaceMode),
}

impl PreparedDraw {
    fn refresh_static_instance_state(
        &mut self,
        draw: &SceneDraw,
        start: usize,
        pass_visibility: &[DrawPassVisibility],
    ) {
        self.uniform.model = draw.transform.into();
        self.uniform.normal_matrix = GpuMatrix4::normal_from_mat4(draw.transform);
        self.shadow_uniform.model = draw.transform.into();
        self.submission_index = draw.submission_index;
        self.static_scene_draw_range = (pass_visibility.len() >= 2).then(|| StaticSceneDrawRange {
            start,
            count: u32::try_from(pass_visibility.len())
                .expect("a scene packet cannot contain more than u32::MAX draws"),
        });
        // Prepared resources can survive across frames/cameras, visibility cannot.
        self.pass_visibility = pass_visibility
            .iter()
            .copied()
            .fold(DrawPassVisibility::NONE, DrawPassVisibility::union);
    }

    fn instance_key(&self) -> Option<StaticInstanceKey> {
        (!self.blend && self.model_face_mode.is_none())
            .then_some(self.static_instance_key)
            .flatten()
    }

    fn color_pipeline_key(&self, instanced: bool) -> ColorPipelineKey {
        match self.model_face_mode {
            Some(face) => ColorPipelineKey::Model {
                blend: self.blend,
                face,
            },
            None => ColorPipelineKey::Static {
                blend: self.blend,
                instanced,
            },
        }
    }

    fn shadow_pipeline_key(&self, instanced: bool) -> ShadowPipelineKey {
        match self.model_face_mode {
            Some(face) => ShadowPipelineKey::Model(face),
            None => ShadowPipelineKey::Static { instanced },
        }
    }

    fn shadow_sampler_binding_key(&self) -> ShadowSamplerBindingKey {
        ShadowSamplerBindingKey {
            texture: self.textures.base_color.texture,
            sampler: self.sampler,
        }
    }

    fn material_sampler_binding_key(&self) -> MaterialSamplerBindingKey {
        MaterialSamplerBindingKey {
            textures: [
                self.textures.base_color.texture,
                self.textures.normal.texture,
                self.textures.orm.texture,
                self.textures.emissive.texture,
                self.textures.occlusion.texture,
            ],
            sampler: self.sampler,
            count: if self.geometry.is_model() { 5 } else { 4 },
        }
    }
}

/// Merges two already-monotonic submission streams in linear time. Equal keys
/// prefer the left stream, matching the former stable sort after static draws
/// were appended before model draws.
fn merge_monotonic_by_key<T>(mut left: Vec<T>, right: Vec<T>, key: impl Fn(&T) -> u64) -> Vec<T> {
    if left.is_empty() {
        return right;
    }
    if right.is_empty() {
        return left;
    }

    debug_assert!(left.windows(2).all(|pair| key(&pair[0]) <= key(&pair[1])));
    debug_assert!(right.windows(2).all(|pair| key(&pair[0]) <= key(&pair[1])));

    // Static scenes commonly contain thousands of draws and only one or two
    // animated-model primitives near the end of the submission stream. A
    // conventional merge copies every large `PreparedDraw` into a second
    // allocation merely to insert those few records. Estimate the number of
    // tail elements an in-place insertion would move and use the cheaper path
    // whenever it is no greater than a full merge. `prepare_draws` reserves
    // the combined capacity, so the production path does not reallocate.
    let mut left_cursor = 0;
    let mut insertion_moves = 0_usize;
    for right_item in &right {
        while left_cursor < left.len() && key(&left[left_cursor]) <= key(right_item) {
            left_cursor += 1;
        }
        insertion_moves = insertion_moves.saturating_add(left.len() - left_cursor);
    }
    if insertion_moves <= left.len() + right.len() {
        left.reserve(right.len());
        let mut search_start = 0;
        for right_item in right {
            let right_key = key(&right_item);
            let relative = left[search_start..].partition_point(|item| key(item) <= right_key);
            let insert_at = search_start + relative;
            left.insert(insert_at, right_item);
            search_start = insert_at + 1;
        }
        return left;
    }

    let mut merged = Vec::with_capacity(left.len() + right.len());
    let mut left = left.into_iter().peekable();
    let mut right = right.into_iter().peekable();
    while let (Some(left_item), Some(right_item)) = (left.peek(), right.peek()) {
        if key(left_item) <= key(right_item) {
            merged.push(left.next().expect("peeked left item"));
        } else {
            merged.push(right.next().expect("peeked right item"));
        }
    }
    merged.extend(left);
    merged.extend(right);
    merged
}

/// Raw resource state owned by [`super::SdlGpuContext`].
///
/// It intentionally has no `Drop` implementation: the parent must release it
/// before destroying the SDL GPU device.
pub(super) struct SdlSceneRenderer {
    shader_backend: NativeShaderBackend,
    opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    alpha_pipeline: *mut SDL_GPUGraphicsPipeline,
    instanced_opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_alpha_pipeline: *mut SDL_GPUGraphicsPipeline,
    instanced_shadow_opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_depth_pipeline: *mut SDL_GPUGraphicsPipeline,
    instanced_shadow_depth_pipeline: *mut SDL_GPUGraphicsPipeline,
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
    meshes: ResourceCacheMap<MeshCacheKey, CachedMesh>,
    static_mesh_pages: Vec<StaticMeshPage>,
    textures: ResourceCacheMap<TextureCacheKey, CachedTexture>,
    /// Exact immutable static GPU state retained across ordinary exterior
    /// frames. Transform and submission fields are refreshed per draw; a
    /// graphics-resource stamp change clears every cached pointer before
    /// stale resources are pruned.
    static_prepared_cache: ResourceCacheMap<StaticInstanceKey, PreparedDraw>,
    render_textures: HashMap<TextureHandle, CachedRenderTexture>,
    instance_streams: Vec<InstanceStream>,
    resource_stamp: Option<GraphicsResourceStamp>,
}

impl Default for SdlSceneRenderer {
    fn default() -> Self {
        Self {
            shader_backend: NativeShaderBackend::platform(),
            opaque_pipeline: null_mut(),
            alpha_pipeline: null_mut(),
            instanced_opaque_pipeline: null_mut(),
            shadow_opaque_pipeline: null_mut(),
            shadow_alpha_pipeline: null_mut(),
            instanced_shadow_opaque_pipeline: null_mut(),
            shadow_depth_pipeline: null_mut(),
            instanced_shadow_depth_pipeline: null_mut(),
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
            meshes: ResourceCacheMap::default(),
            static_mesh_pages: Vec::new(),
            textures: ResourceCacheMap::default(),
            static_prepared_cache: ResourceCacheMap::default(),
            render_textures: HashMap::new(),
            instance_streams: Vec::new(),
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
            TextureMipMode::Disabled,
        )?;
        self.ensure_pipelines(device, swapchain_format)
    }

    pub(super) fn multisampling(&self) -> NativeMultisampling {
        self.multisampling
    }

    pub(super) fn maintain_graphics(
        &mut self,
        device: *mut SDL_GPUDevice,
        resources: &GraphicsResources,
        lifecycle: GraphicsLifecycle,
    ) {
        self.reconcile_native_submission(device, resources, &[]);
        match lifecycle {
            GraphicsLifecycle::AuxiliaryTargetsInactive => {}
            GraphicsLifecycle::NativeSceneInactive => {
                self.retain_instance_streams(device, 0);
            }
        }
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

        // Resource and auxiliary-view lifetime is independent of drawable
        // availability. Reconcile before any zero-size or backend error return
        // so a minimized exterior frame cannot retain a former interior's
        // targets, fallback uploads, or extra camera streams.
        self.reconcile_native_submission(device, resources, render_textures);

        let target = pending_frame.target;
        let width = pending_frame.width;
        let height = pending_frame.height;
        // Once acquisition succeeds SDL forbids cancelling this command buffer,
        // even when a minimized window yields no drawable extent.
        if target.is_null() || width == 0 || height == 0 {
            pending_frame.submit("empty native scene")?;
            return Ok(None);
        }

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
                render_texture_index,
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
        let prepared_plan = PreparedDrawPlan::new(&prepared, packet.draws());
        prepared_plan.log_pass_diagnostics(&prepared, packet.shadow().is_some());
        let main_stream_index = render_textures.len();
        if self.instance_streams.len() <= main_stream_index {
            self.instance_streams
                .resize_with(main_stream_index + 1, InstanceStream::default);
        }
        let instance_buffer = match self.instance_streams[main_stream_index].upload(
            device,
            command_buffer,
            &prepared_plan,
            &prepared,
            packet.draws(),
        ) {
            Ok(buffer) => buffer,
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
                let mut bound_draw_buffers = DrawBufferBindingState::default();
                let mut bound_base_sampler = None;
                for command in
                    prepared_plan.commands_for_pass(&prepared, DrawPassVisibility::SHADOW)
                {
                    let draw = &prepared[command.draw_index()];
                    let instanced = command.instance_offset().is_some();
                    let pipeline_key = draw.shadow_pipeline_key(instanced);
                    if bound_pipeline != Some(pipeline_key) {
                        let pipeline = match pipeline_key {
                            ShadowPipelineKey::Static { instanced: true } => {
                                self.instanced_shadow_depth_pipeline
                            }
                            ShadowPipelineKey::Static { instanced: false } => {
                                self.shadow_depth_pipeline
                            }
                            ShadowPipelineKey::Model(face) => {
                                self.model.shadow_depth_pipeline(face)
                            }
                        };
                        unsafe { SDL_BindGPUGraphicsPipeline(shadow_pass, pipeline) };
                        bound_pipeline = Some(pipeline_key);
                    }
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
                    let sampler_key = draw.shadow_sampler_binding_key();
                    if bound_base_sampler != Some(sampler_key) {
                        unsafe {
                            SDL_BindGPUFragmentSamplers(
                                shadow_pass,
                                SCENE_BASE_COLOR_TEXTURE_SLOT,
                                &texture_binding,
                                1,
                            );
                        }
                        bound_base_sampler = Some(sampler_key);
                    }
                    draw_prepared_command(
                        shadow_pass,
                        draw,
                        command,
                        instance_buffer,
                        &mut bound_draw_buffers,
                    );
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
        let mut bound_draw_buffers = DrawBufferBindingState::default();
        let mut bound_material_samplers = None;
        let mut bound_shadow_sampler_slot = None;
        for command in prepared_plan.commands_for_pass(&prepared, DrawPassVisibility::COLOR) {
            let draw = &prepared[command.draw_index()];
            let instanced = command.instance_offset().is_some();
            let pipeline_key = draw.color_pipeline_key(instanced);
            if bound_pipeline != Some(pipeline_key) {
                let pipeline = match pipeline_key {
                    ColorPipelineKey::Model { blend, face } => {
                        self.model
                            .color_pipeline(blend, shadow_frame.is_some(), face)
                    }
                    ColorPipelineKey::Static {
                        blend: true,
                        instanced: false,
                    } => {
                        if shadow_frame.is_some() {
                            self.shadow_alpha_pipeline
                        } else {
                            self.alpha_pipeline
                        }
                    }
                    ColorPipelineKey::Static {
                        blend: false,
                        instanced: false,
                    } => {
                        if shadow_frame.is_some() {
                            self.shadow_opaque_pipeline
                        } else {
                            self.opaque_pipeline
                        }
                    }
                    ColorPipelineKey::Static {
                        blend: false,
                        instanced: true,
                    } => {
                        if shadow_frame.is_some() {
                            self.instanced_shadow_opaque_pipeline
                        } else {
                            self.instanced_opaque_pipeline
                        }
                    }
                    ColorPipelineKey::Static {
                        blend: true,
                        instanced: true,
                    } => unreachable!("blended draws are never instanced"),
                };
                unsafe { SDL_BindGPUGraphicsPipeline(pass, pipeline) };
                bound_pipeline = Some(pipeline_key);
            }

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
            let material_sampler_key = draw.material_sampler_binding_key();
            if bound_material_samplers != Some(material_sampler_key) {
                unsafe {
                    SDL_BindGPUFragmentSamplers(
                        pass,
                        SCENE_BASE_COLOR_TEXTURE_SLOT,
                        material_bindings.as_ptr(),
                        u32::from(material_sampler_key.count),
                    );
                }
                bound_material_samplers = Some(material_sampler_key);
            }
            if shadow_frame.is_some() {
                let shadow_slot = if draw.geometry.is_model() {
                    5
                } else {
                    SCENE_SHADOW_SAMPLER_SLOT
                };
                if bound_shadow_sampler_slot != Some(shadow_slot) {
                    let shadow_binding = SDL_GPUTextureSamplerBinding {
                        texture: self.shadow_texture,
                        sampler: self.shadow_sampler,
                    };
                    unsafe {
                        SDL_BindGPUFragmentSamplers(pass, shadow_slot, &shadow_binding, 1);
                    }
                    bound_shadow_sampler_slot = Some(shadow_slot);
                }
            }
            draw_prepared_command(
                pass,
                draw,
                command,
                instance_buffer,
                &mut bound_draw_buffers,
            );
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
        stream_index: usize,
    ) -> Result<(), String> {
        let prepared_plan = PreparedDrawPlan::new(prepared, packet.draws());
        prepared_plan.log_pass_diagnostics(prepared, packet.shadow().is_some());
        if self.instance_streams.len() <= stream_index {
            self.instance_streams
                .resize_with(stream_index + 1, InstanceStream::default);
        }
        let instance_buffer = self.instance_streams[stream_index].upload(
            device,
            command_buffer,
            &prepared_plan,
            prepared,
            packet.draws(),
        )?;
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
                let mut bound_draw_buffers = DrawBufferBindingState::default();
                let mut bound_base_sampler = None;
                for command in
                    prepared_plan.commands_for_pass(&prepared, DrawPassVisibility::SHADOW)
                {
                    let draw = &prepared[command.draw_index()];
                    let instanced = command.instance_offset().is_some();
                    let pipeline_key = draw.shadow_pipeline_key(instanced);
                    if bound_pipeline != Some(pipeline_key) {
                        let pipeline = match pipeline_key {
                            ShadowPipelineKey::Static { instanced: true } => {
                                self.instanced_shadow_depth_pipeline
                            }
                            ShadowPipelineKey::Static { instanced: false } => {
                                self.shadow_depth_pipeline
                            }
                            ShadowPipelineKey::Model(face) => {
                                self.model.shadow_depth_pipeline(face)
                            }
                        };
                        unsafe { SDL_BindGPUGraphicsPipeline(shadow_pass, pipeline) };
                        bound_pipeline = Some(pipeline_key);
                    }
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
                    let sampler_key = draw.shadow_sampler_binding_key();
                    if bound_base_sampler != Some(sampler_key) {
                        unsafe {
                            SDL_BindGPUFragmentSamplers(
                                shadow_pass,
                                SCENE_BASE_COLOR_TEXTURE_SLOT,
                                &texture_binding,
                                1,
                            );
                        }
                        bound_base_sampler = Some(sampler_key);
                    }
                    draw_prepared_command(
                        shadow_pass,
                        draw,
                        command,
                        instance_buffer,
                        &mut bound_draw_buffers,
                    );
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
        let mut bound_draw_buffers = DrawBufferBindingState::default();
        let mut bound_material_samplers = None;
        let mut bound_shadow_sampler_slot = None;
        for command in prepared_plan.commands_for_pass(&prepared, DrawPassVisibility::COLOR) {
            let draw = &prepared[command.draw_index()];
            let instanced = command.instance_offset().is_some();
            let pipeline_key = draw.color_pipeline_key(instanced);
            if bound_pipeline != Some(pipeline_key) {
                let pipeline = match pipeline_key {
                    ColorPipelineKey::Model { blend, face } => {
                        self.model
                            .color_pipeline(blend, shadow_frame.is_some(), face)
                    }
                    ColorPipelineKey::Static {
                        blend: true,
                        instanced: false,
                    } => {
                        if shadow_frame.is_some() {
                            self.shadow_alpha_pipeline
                        } else {
                            self.alpha_pipeline
                        }
                    }
                    ColorPipelineKey::Static {
                        blend: false,
                        instanced: false,
                    } => {
                        if shadow_frame.is_some() {
                            self.shadow_opaque_pipeline
                        } else {
                            self.opaque_pipeline
                        }
                    }
                    ColorPipelineKey::Static {
                        blend: false,
                        instanced: true,
                    } => {
                        if shadow_frame.is_some() {
                            self.instanced_shadow_opaque_pipeline
                        } else {
                            self.instanced_opaque_pipeline
                        }
                    }
                    ColorPipelineKey::Static {
                        blend: true,
                        instanced: true,
                    } => unreachable!("blended draws are never instanced"),
                };
                unsafe { SDL_BindGPUGraphicsPipeline(pass, pipeline) };
                bound_pipeline = Some(pipeline_key);
            }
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
            let material_sampler_key = draw.material_sampler_binding_key();
            if bound_material_samplers != Some(material_sampler_key) {
                unsafe {
                    SDL_BindGPUFragmentSamplers(
                        pass,
                        SCENE_BASE_COLOR_TEXTURE_SLOT,
                        material_bindings.as_ptr(),
                        u32::from(material_sampler_key.count),
                    );
                }
                bound_material_samplers = Some(material_sampler_key);
            }
            if shadow_frame.is_some() {
                let shadow_slot = if draw.geometry.is_model() {
                    5
                } else {
                    SCENE_SHADOW_SAMPLER_SLOT
                };
                if bound_shadow_sampler_slot != Some(shadow_slot) {
                    let shadow_binding = SDL_GPUTextureSamplerBinding {
                        texture: self.shadow_texture,
                        sampler: self.shadow_sampler,
                    };
                    unsafe {
                        SDL_BindGPUFragmentSamplers(pass, shadow_slot, &shadow_binding, 1);
                    }
                    bound_shadow_sampler_slot = Some(shadow_slot);
                }
            }
            draw_prepared_command(
                pass,
                draw,
                command,
                instance_buffer,
                &mut bound_draw_buffers,
            );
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
        // Leave room for the normally tiny model stream so the adaptive
        // monotonic merge can insert it without moving the complete static
        // packet into a second allocation.
        let mut static_prepared = Vec::with_capacity(packet.draws().len().min(4_096));
        // A surveyed scene commonly revisits the same exact visual identity
        // after other meshes (walls, trim, windows, then the next building).
        // GPU resources and material state are immutable for this borrow, so
        // resolve each distinct key once per packet while retaining the packet's
        // original draw order. The old one-entry cache only helped adjacent
        // runs and repeated thousands of mesh/material/texture cache probes.
        // Ordinary exterior packets have no render-texture substitutions, so
        // their exact immutable GPU state can survive into the next frame.
        // Packets that apply live-window/render-texture substitutions retain a
        // local cache because the same fallback material handle may resolve to
        // a different target texture. An auxiliary exterior packet with no
        // substitutions can safely reuse the exact retained state.
        let retain_static_cache = render_texture_overrides.is_empty();
        let mut static_prepared_cache: ResourceCacheMap<StaticInstanceKey, PreparedDraw> =
            if retain_static_cache {
                std::mem::take(&mut self.static_prepared_cache)
            } else {
                ResourceCacheMap::default()
            };
        let desired_cache_capacity = static_prepared.capacity().min(1_024);
        if static_prepared_cache.capacity() < desired_cache_capacity {
            // `HashMap::reserve` takes additional *length*, not additional
            // capacity. Reserve through the target entry count so a warm but
            // under-capacity map cannot rehash during this packet.
            static_prepared_cache
                .reserve(desired_cache_capacity.saturating_sub(static_prepared_cache.len()));
        }
        let scene_draws = packet.draws();
        let mut static_prepared_cache_hits = 0_usize;
        let mut draw_index = 0;
        while draw_index < scene_draws.len() {
            let draw = &scene_draws[draw_index];
            let instance_key = static_instance_key(draw);
            let mut prepared = if let Some(prepared) =
                static_prepared_cache.get(&instance_key).copied()
            {
                static_prepared_cache_hits += 1;
                // Exact static identities vary only in transform and
                // submission index. Reuse the already-resolved GPU buffers,
                // textures, sampler, blend classification, and material factors.
                prepared
            } else {
                let mesh = resources.mesh(draw.mesh).ok_or_else(|| {
                    format!(
                        "draw {draw_index} lost {} after scene validation",
                        draw.mesh
                    )
                })?;
                if mesh.indices().is_empty() {
                    draw_index += 1;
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
                let texture_filter = material.texture_filter;
                let base_mip_mode = base_color_mip_mode(
                    texture_filter,
                    base_has_alpha,
                    (material.alpha_cutoff > 0.0).then_some(material.alpha_cutoff),
                );
                let textures = self.resolve_material_textures(
                    device,
                    draw_index,
                    draw,
                    material,
                    texture_filter,
                    base_mip_mode,
                    resources,
                    render_texture_overrides,
                )?;
                let sampler = match texture_filter {
                    TextureFilter::Nearest => self.nearest_sampler,
                    TextureFilter::Linear => self.linear_sampler,
                    TextureFilter::Trilinear => self.trilinear_sampler,
                };
                let prepared = PreparedDraw {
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
                    static_instance_key: Some(instance_key),
                    static_scene_draw_range: None,
                    pass_visibility: DrawPassVisibility::BOTH,
                };
                static_prepared_cache.insert(instance_key, prepared);
                prepared
            };

            let run_end =
                static_scene_run_end(scene_draws, draw_index, instance_key, prepared.blend);
            prepared.refresh_static_instance_state(
                draw,
                draw_index,
                &packet.static_pass_visibility()[draw_index..run_end],
            );
            static_prepared.push(prepared);
            draw_index = run_end;
        }
        let static_prepared_cache_entries = static_prepared_cache.len();
        let static_cache_retained = retain_static_cache
            && static_prepared_cache_entries <= PERSISTENT_STATIC_PREPARED_CACHE_MAX_ENTRIES;
        if static_cache_retained {
            self.static_prepared_cache = static_prepared_cache;
        } else if retain_static_cache {
            // Replace rather than clear so an exceptional packet also returns
            // its oversized allocation to the system.
            self.static_prepared_cache = ResourceCacheMap::default();
        }
        if prepare_cache_diagnostics_enabled() {
            eprintln!(
                "Lantern GPU prepare cache: runs={} unique_keys={} cache_hits={} retained={} static_meshes={} static_mesh_pages={}",
                static_prepared.len(),
                static_prepared_cache_entries,
                static_prepared_cache_hits,
                static_cache_retained,
                self.meshes.len(),
                self.static_mesh_pages.len(),
            );
        }
        let mut model_prepared = Vec::with_capacity(packet.model_draws().len());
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
            let texture_filter = TextureFilter::Trilinear;
            let alpha_cutoff = material.and_then(|material| match material.alpha_mode {
                PbrAlphaMode::Mask { cutoff } => Some(cutoff),
                PbrAlphaMode::Opaque | PbrAlphaMode::Blend => None,
            });
            let base_mip_mode = base_color_mip_mode(texture_filter, base_has_alpha, alpha_cutoff);
            let textures = self.resolve_model_material_textures(
                device,
                draw_index,
                draw,
                texture_filter,
                base_mip_mode,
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
            model_prepared.push(PreparedDraw {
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
                static_instance_key: None,
                static_scene_draw_range: None,
                pass_visibility: DrawPassVisibility::BOTH,
            });
        }
        Ok(merge_monotonic_by_key(
            static_prepared,
            model_prepared,
            |draw| draw.submission_index,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_model_material_textures(
        &mut self,
        device: *mut SDL_GPUDevice,
        draw_index: usize,
        draw: &SceneModelDraw,
        texture_filter: TextureFilter,
        base_mip_mode: TextureMipMode,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
    ) -> Result<PreparedMaterialTextures, String> {
        let standard_mip_mode =
            TextureMipMode::for_filter(texture_filter == TextureFilter::Trilinear, None);
        let binding = draw.material_binding;
        Ok(PreparedMaterialTextures {
            base_color: self.resolve_model_texture(
                device,
                draw_index,
                "base-color",
                binding.base_color,
                TextureColorSpace::Srgb,
                base_mip_mode,
                resources,
                render_texture_overrides,
            )?,
            normal: self.resolve_model_texture(
                device,
                draw_index,
                "normal",
                binding.normal,
                TextureColorSpace::Linear,
                standard_mip_mode,
                resources,
                render_texture_overrides,
            )?,
            orm: self.resolve_model_texture(
                device,
                draw_index,
                "metallic-roughness",
                binding.metallic_roughness,
                TextureColorSpace::Linear,
                standard_mip_mode,
                resources,
                render_texture_overrides,
            )?,
            emissive: self.resolve_model_texture(
                device,
                draw_index,
                "emissive",
                binding.emissive,
                TextureColorSpace::Srgb,
                standard_mip_mode,
                resources,
                render_texture_overrides,
            )?,
            occlusion: self.resolve_model_texture(
                device,
                draw_index,
                "occlusion",
                binding.occlusion,
                TextureColorSpace::Linear,
                standard_mip_mode,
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
        mip_mode: TextureMipMode,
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
            mip_mode,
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
        base_mip_mode: TextureMipMode,
        resources: &GraphicsResources,
        render_texture_overrides: &HashMap<TextureHandle, CachedTexture>,
    ) -> Result<PreparedMaterialTextures, String> {
        let standard_mip_mode =
            TextureMipMode::for_filter(texture_filter == TextureFilter::Trilinear, None);
        Ok(PreparedMaterialTextures {
            base_color: self.resolve_optional_texture(
                device,
                draw_index,
                "base-color",
                material.texture,
                draw.texture_revision,
                TextureColorSpace::Srgb,
                base_mip_mode,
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
                standard_mip_mode,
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
                standard_mip_mode,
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
                standard_mip_mode,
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
        mip_mode: TextureMipMode,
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
        self.ensure_texture(device, handle, revision, color_space, mip_mode, texture)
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
        let vertex_bytes = as_bytes(&vertices);
        let index_bytes = as_bytes(&indices);
        let vertex_byte_len = u32::try_from(vertex_bytes.len())
            .map_err(|_| format!("{handle} vertex data exceeds SDL GPU's 4 GiB limit"))?;
        let index_byte_len = u32::try_from(index_bytes.len())
            .map_err(|_| format!("{handle} index data exceeds SDL GPU's 4 GiB limit"))?;
        let page_index = if let Some(index) = self
            .static_mesh_pages
            .iter()
            .rposition(|page| page.can_fit(vertex_byte_len, index_byte_len))
        {
            index
        } else {
            let page = create_static_mesh_page(device, vertex_byte_len, index_byte_len)?;
            self.static_mesh_pages.push(page);
            self.static_mesh_pages.len() - 1
        };
        let page = &self.static_mesh_pages[page_index];
        let vertex_stride =
            u32::try_from(size_of::<GpuVertex>()).expect("native static vertex stride fits u32");
        let index_stride = u32::try_from(size_of::<u32>()).expect("u32 index stride fits u32");
        debug_assert_eq!(page.vertex_used % vertex_stride, 0);
        debug_assert_eq!(page.index_used % index_stride, 0);
        let vertex_offset = i32::try_from(page.vertex_used / vertex_stride)
            .map_err(|_| "static mesh page vertex offset exceeds SDL's i32 limit".to_string())?;
        let first_index = page.index_used / index_stride;
        upload_gpu_buffer_region(
            device,
            page.vertex_buffer,
            page.vertex_used,
            vertex_bytes,
            "scene vertex page",
        )?;
        upload_gpu_buffer_region(
            device,
            page.index_buffer,
            page.index_used,
            index_bytes,
            "scene index page",
        )?;
        let page = &mut self.static_mesh_pages[page_index];
        page.vertex_used += vertex_byte_len;
        page.index_used += index_byte_len;
        let cached = CachedMesh {
            vertex_buffer: page.vertex_buffer,
            index_buffer: page.index_buffer,
            index_count: indices.len() as u32,
            first_index,
            vertex_offset,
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
        mip_mode: TextureMipMode,
        texture: &TextureAsset,
    ) -> Result<CachedTexture, String> {
        let key = TextureCacheKey {
            handle,
            revision,
            color_space,
            mip_mode,
        };
        if let Some(cached) = self.textures.get(&key).copied() {
            return Ok(cached);
        }
        self.evict_stale_texture_revisions(device, handle, revision);

        let width = u32::try_from(texture.width)
            .map_err(|_| format!("{handle} width exceeds SDL GPU limits"))?;
        let height = u32::try_from(texture.height)
            .map_err(|_| format!("{handle} height exceeds SDL GPU limits"))?;
        let diagnostics = texture_upload_diagnostics_enabled();
        let upload_started = diagnostics.then(Instant::now);
        let rgba = texture_rgba_bytes(texture)?;
        let gpu_texture = upload_texture_rgba(device, width, height, &rgba, color_space, mip_mode)?;
        if let Some(started) = upload_started {
            eprintln!(
                "Lantern GPU texture upload: handle={handle} revision={} dimensions={}x{} color_space={color_space:?} mip_mode={mip_mode:?} elapsed_ms={:.3}",
                revision.get(),
                width,
                height,
                started.elapsed().as_secs_f64() * 1_000.0,
            );
        }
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
        // There will be no native packet to prune per-camera instance streams
        // after this transition. Release them with their render targets so a
        // former interior's live-window cameras retain no GPU allocations.
        self.retain_instance_streams(device, 0);
        released
    }

    fn retain_instance_streams(&mut self, device: *mut SDL_GPUDevice, retained: usize) {
        while self.instance_streams.len() > retained {
            if let Some(mut stream) = self.instance_streams.pop() {
                stream.release(device);
            }
        }
    }

    fn reconcile_native_submission(
        &mut self,
        device: *mut SDL_GPUDevice,
        resources: &GraphicsResources,
        render_textures: &[GraphicsRenderTexture],
    ) {
        self.reconcile_resource_registry(device, resources);
        self.prune_render_texture_targets(device, render_textures, resources);
        self.retain_instance_streams(device, render_textures.len() + 1);
    }

    fn reconcile_resource_registry(
        &mut self,
        device: *mut SDL_GPUDevice,
        resources: &GraphicsResources,
    ) {
        let resource_stamp = resources.validation_stamp();
        if self.resource_stamp == Some(resource_stamp) {
            return;
        }
        // Prepared records retain raw GPU buffer, texture, and sampler
        // pointers. Drop them before any stale cache entry is released.
        self.static_prepared_cache.clear();
        self.model
            .prune(device, |handle| resources.model_revision(handle));
        self.prune_stale_resources(device, resources);
        self.resource_stamp = Some(resource_stamp);
    }

    fn evict_mesh_handle(&mut self, device: *mut SDL_GPUDevice, handle: MeshHandle) {
        if self.meshes.keys().any(|key| key.handle == handle) {
            // Mesh entries share page ownership, so a replaced generational
            // handle invalidates the compact layout as one unit. Revisions are
            // rare authoring operations; normal immutable frames never enter
            // this path.
            self.release_static_mesh_pages(device);
        }
    }

    fn release_static_mesh_pages(&mut self, device: *mut SDL_GPUDevice) {
        self.meshes.clear();
        for page in self.static_mesh_pages.drain(..) {
            unsafe {
                SDL_ReleaseGPUBuffer(device, page.index_buffer);
                SDL_ReleaseGPUBuffer(device, page.vertex_buffer);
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
        if !stale_meshes.is_empty() {
            self.release_static_mesh_pages(device);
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
            && !self.instanced_opaque_pipeline.is_null()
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
            if !self.instanced_shadow_opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.instanced_shadow_opaque_pipeline);
                self.instanced_shadow_opaque_pipeline = null_mut();
            }
            if !self.alpha_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.alpha_pipeline);
            }
            if !self.instanced_opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.instanced_opaque_pipeline);
            }
            if !self.opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.opaque_pipeline);
            }
        }
        self.opaque_pipeline = pipelines.opaque;
        self.alpha_pipeline = pipelines.alpha;
        self.instanced_opaque_pipeline = pipelines.instanced_opaque;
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
        if self.shadow_depth_pipeline.is_null() || self.instanced_shadow_depth_pipeline.is_null() {
            let pipelines = match create_shadow_depth_pipelines(
                device,
                self.shadow_depth_format,
                self.shader_backend,
            ) {
                Ok(pipelines) => pipelines,
                Err(err) => {
                    unsafe { SDL_ReleaseGPUSampler(device, self.shadow_sampler) };
                    self.shadow_sampler = null_mut();
                    return Err(err);
                }
            };
            self.shadow_depth_pipeline = pipelines.single;
            self.instanced_shadow_depth_pipeline = pipelines.instanced;
        }
        if self.shadow_opaque_pipeline.is_null()
            || self.shadow_alpha_pipeline.is_null()
            || self.instanced_shadow_opaque_pipeline.is_null()
        {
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
                        SDL_ReleaseGPUGraphicsPipeline(
                            device,
                            self.instanced_shadow_depth_pipeline,
                        );
                        SDL_ReleaseGPUSampler(device, self.shadow_sampler);
                    }
                    self.shadow_depth_pipeline = null_mut();
                    self.instanced_shadow_depth_pipeline = null_mut();
                    self.shadow_sampler = null_mut();
                    return Err(err);
                }
            };
            self.shadow_opaque_pipeline = pipelines.opaque;
            self.shadow_alpha_pipeline = pipelines.alpha;
            self.instanced_shadow_opaque_pipeline = pipelines.instanced_opaque;
        }
        Ok(())
    }

    pub(super) fn release(&mut self, device: *mut SDL_GPUDevice) {
        self.model.release(device);
        self.resource_stamp = None;
        self.static_prepared_cache.clear();
        for (_, render_texture) in self.render_textures.drain() {
            release_render_texture(device, render_texture);
        }
        release_instance_streams(&mut self.instance_streams, device);
        self.release_static_mesh_pages(device);
        unsafe {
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
            if !self.instanced_shadow_opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.instanced_shadow_opaque_pipeline);
                self.instanced_shadow_opaque_pipeline = null_mut();
            }
            if !self.shadow_depth_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_depth_pipeline);
                self.shadow_depth_pipeline = null_mut();
            }
            if !self.instanced_shadow_depth_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.instanced_shadow_depth_pipeline);
                self.instanced_shadow_depth_pipeline = null_mut();
            }
            if !self.instanced_opaque_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.instanced_opaque_pipeline);
                self.instanced_opaque_pipeline = null_mut();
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
    instanced_opaque: *mut SDL_GPUGraphicsPipeline,
}

fn create_scene_pipelines(
    device: *mut SDL_GPUDevice,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    shadows: bool,
    shader_backend: NativeShaderBackend,
) -> Result<ScenePipelines, String> {
    let vertex = create_scene_shader(
        device,
        SDL_GPU_SHADERSTAGE_VERTEX,
        false,
        false,
        shader_backend,
    )?;
    let instanced_vertex = match create_scene_shader(
        device,
        SDL_GPU_SHADERSTAGE_VERTEX,
        false,
        true,
        shader_backend,
    ) {
        Ok(shader) => shader,
        Err(err) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(err);
        }
    };
    let fragment = match create_scene_shader(
        device,
        SDL_GPU_SHADERSTAGE_FRAGMENT,
        shadows,
        false,
        shader_backend,
    ) {
        Ok(shader) => shader,
        Err(err) => {
            unsafe {
                SDL_ReleaseGPUShader(device, instanced_vertex);
                SDL_ReleaseGPUShader(device, vertex);
            }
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
            false,
        ) {
            Ok(pipeline) => pipeline,
            Err(err) => {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(device, opaque) };
                return Err(err);
            }
        };
        let instanced_opaque = match create_scene_pipeline(
            device,
            instanced_vertex,
            fragment,
            color_format,
            depth_format,
            multisampling,
            false,
            true,
        ) {
            Ok(pipeline) => pipeline,
            Err(err) => {
                unsafe {
                    SDL_ReleaseGPUGraphicsPipeline(device, alpha);
                    SDL_ReleaseGPUGraphicsPipeline(device, opaque);
                }
                return Err(err);
            }
        };
        Ok(ScenePipelines {
            opaque,
            alpha,
            instanced_opaque,
        })
    })();
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, instanced_vertex);
        SDL_ReleaseGPUShader(device, vertex);
    }
    pipelines
}

fn create_scene_shader(
    device: *mut SDL_GPUDevice,
    stage: SDL_GPUShaderStage,
    shadows: bool,
    instanced: bool,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let (entrypoint, samplers, uniforms) = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        (
            if instanced {
                c"lantern_scene_instanced_vertex".as_ptr()
            } else {
                c"lantern_scene_vertex".as_ptr()
            },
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
        if instanced {
            SCENE_INSTANCED_VERTEX_SPIRV
        } else {
            SCENE_VERTEX_SPIRV
        }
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

struct ShadowDepthPipelines {
    single: *mut SDL_GPUGraphicsPipeline,
    instanced: *mut SDL_GPUGraphicsPipeline,
}

fn create_shadow_depth_pipelines(
    device: *mut SDL_GPUDevice,
    depth_format: SDL_GPUTextureFormat,
    shader_backend: NativeShaderBackend,
) -> Result<ShadowDepthPipelines, String> {
    let vertex = create_shadow_shader(device, SDL_GPU_SHADERSTAGE_VERTEX, false, shader_backend)?;
    let instanced_vertex =
        match create_shadow_shader(device, SDL_GPU_SHADERSTAGE_VERTEX, true, shader_backend) {
            Ok(shader) => shader,
            Err(err) => {
                unsafe { SDL_ReleaseGPUShader(device, vertex) };
                return Err(err);
            }
        };
    let fragment =
        match create_shadow_shader(device, SDL_GPU_SHADERSTAGE_FRAGMENT, false, shader_backend) {
            Ok(shader) => shader,
            Err(err) => {
                unsafe {
                    SDL_ReleaseGPUShader(device, instanced_vertex);
                    SDL_ReleaseGPUShader(device, vertex);
                }
                return Err(err);
            }
        };
    let pipelines = (|| {
        let single = create_shadow_depth_pipeline(device, vertex, fragment, depth_format, false)?;
        let instanced = match create_shadow_depth_pipeline(
            device,
            instanced_vertex,
            fragment,
            depth_format,
            true,
        ) {
            Ok(pipeline) => pipeline,
            Err(err) => {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(device, single) };
                return Err(err);
            }
        };
        Ok(ShadowDepthPipelines { single, instanced })
    })();
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, instanced_vertex);
        SDL_ReleaseGPUShader(device, vertex);
    }
    pipelines
}

fn create_shadow_depth_pipeline(
    device: *mut SDL_GPUDevice,
    vertex: *mut SDL_GPUShader,
    fragment: *mut SDL_GPUShader,
    depth_format: SDL_GPUTextureFormat,
    instanced: bool,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let (vertex_buffers, attributes) = static_vertex_input(instanced, true);
    let info = SDL_GPUGraphicsPipelineCreateInfo {
        vertex_shader: vertex,
        fragment_shader: fragment,
        vertex_input_state: SDL_GPUVertexInputState {
            vertex_buffer_descriptions: vertex_buffers.as_ptr(),
            num_vertex_buffers: vertex_buffers.len() as u32,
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
    if pipeline.is_null() {
        let kind = if instanced { "instanced " } else { "" };
        Err(last_error(&format!(
            "SDL GPU could not build Lantern's handwritten {kind}shadow-depth pipeline"
        )))
    } else {
        Ok(pipeline)
    }
}

fn create_shadow_shader(
    device: *mut SDL_GPUDevice,
    stage: SDL_GPUShaderStage,
    instanced: bool,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let (entrypoint, samplers, uniforms) = if stage == SDL_GPU_SHADERSTAGE_VERTEX {
        (
            if instanced {
                c"lantern_shadow_instanced_vertex".as_ptr()
            } else {
                c"lantern_shadow_vertex".as_ptr()
            },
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
        if instanced {
            SHADOW_INSTANCED_VERTEX_SPIRV
        } else {
            SHADOW_VERTEX_SPIRV
        }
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

fn static_vertex_input(
    instanced: bool,
    shadow_only: bool,
) -> (
    Vec<SDL_GPUVertexBufferDescription>,
    Vec<SDL_GPUVertexAttribute>,
) {
    let mut vertex_buffers = vec![SDL_GPUVertexBufferDescription {
        slot: SCENE_VERTEX_BUFFER_SLOT,
        pitch: SCENE_VERTEX_STRIDE as u32,
        input_rate: SDL_GPU_VERTEXINPUTRATE_VERTEX,
        instance_step_rate: 0,
    }];
    let mut attributes = vec![SDL_GPUVertexAttribute {
        location: SCENE_POSITION_ATTRIBUTE,
        buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
        format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
        offset: SCENE_POSITION_OFFSET as u32,
    }];
    if !shadow_only {
        attributes.push(SDL_GPUVertexAttribute {
            location: SCENE_NORMAL_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
            offset: SCENE_NORMAL_OFFSET as u32,
        });
    }
    attributes.push(SDL_GPUVertexAttribute {
        location: SCENE_UV_ATTRIBUTE,
        buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
        format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2,
        offset: SCENE_UV_OFFSET as u32,
    });
    if !shadow_only {
        attributes.push(SDL_GPUVertexAttribute {
            location: SCENE_COLOR_ATTRIBUTE,
            buffer_slot: SCENE_VERTEX_BUFFER_SLOT,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
            offset: SCENE_COLOR_OFFSET as u32,
        });
    }
    if instanced {
        vertex_buffers.push(SDL_GPUVertexBufferDescription {
            slot: SCENE_INSTANCE_BUFFER_SLOT,
            pitch: SCENE_INSTANCE_STRIDE as u32,
            input_rate: SDL_GPU_VERTEXINPUTRATE_INSTANCE,
            instance_step_rate: 1,
        });
        for column in 0..4 {
            attributes.push(SDL_GPUVertexAttribute {
                location: SCENE_INSTANCE_MODEL_ATTRIBUTE + column,
                buffer_slot: SCENE_INSTANCE_BUFFER_SLOT,
                format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
                offset: SCENE_INSTANCE_MODEL_OFFSET as u32 + column * 16,
            });
        }
        if !shadow_only {
            for column in 0..4 {
                attributes.push(SDL_GPUVertexAttribute {
                    location: SCENE_INSTANCE_NORMAL_ATTRIBUTE + column,
                    buffer_slot: SCENE_INSTANCE_BUFFER_SLOT,
                    format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
                    offset: SCENE_INSTANCE_NORMAL_OFFSET as u32 + column * 16,
                });
            }
        }
    }
    (vertex_buffers, attributes)
}

#[allow(clippy::too_many_arguments)]
fn create_scene_pipeline(
    device: *mut SDL_GPUDevice,
    vertex_shader: *mut SDL_GPUShader,
    fragment_shader: *mut SDL_GPUShader,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    blend: bool,
    instanced: bool,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    debug_assert!(!blend || !instanced);
    let (vertex_buffers, attributes) = static_vertex_input(instanced, false);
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
            vertex_buffer_descriptions: vertex_buffers.as_ptr(),
            num_vertex_buffers: vertex_buffers.len() as u32,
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
        let kind = if blend {
            "alpha"
        } else if instanced {
            "instanced opaque"
        } else {
            "opaque"
        };
        Err(last_error(&format!(
            "SDL GPU could not build Lantern's handwritten {kind} indexed-scene pipeline"
        )))
    } else {
        Ok(pipeline)
    }
}

fn create_gpu_buffer(
    device: *mut SDL_GPUDevice,
    size: u32,
    usage: SDL_GPUBufferUsageFlags,
    label: &str,
) -> Result<*mut SDL_GPUBuffer, String> {
    if size == 0 {
        return Err(format!("{label} buffer cannot be empty"));
    }
    let buffer_info = SDL_GPUBufferCreateInfo {
        usage,
        size,
        ..Default::default()
    };
    let buffer = unsafe { SDL_CreateGPUBuffer(device, &buffer_info) };
    if buffer.is_null() {
        Err(last_error(&format!(
            "SDL GPU {label} buffer creation failed"
        )))
    } else {
        Ok(buffer)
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
    let buffer = create_gpu_buffer(device, size, usage, label)?;
    if let Err(err) = upload_gpu_buffer_region(device, buffer, 0, bytes, label) {
        unsafe { SDL_ReleaseGPUBuffer(device, buffer) };
        return Err(err);
    }
    Ok(buffer)
}

fn static_mesh_page_capacity(required: u32, default: u32, label: &str) -> Result<u32, String> {
    required
        .max(default)
        .checked_next_power_of_two()
        .ok_or_else(|| format!("{label} page exceeds SDL GPU's 4 GiB buffer limit"))
}

fn create_static_mesh_page(
    device: *mut SDL_GPUDevice,
    vertex_required: u32,
    index_required: u32,
) -> Result<StaticMeshPage, String> {
    let vertex_capacity =
        static_mesh_page_capacity(vertex_required, STATIC_VERTEX_PAGE_BYTES, "static vertex")?;
    let index_capacity =
        static_mesh_page_capacity(index_required, STATIC_INDEX_PAGE_BYTES, "static index")?;
    let vertex_buffer = create_gpu_buffer(
        device,
        vertex_capacity,
        SDL_GPU_BUFFERUSAGE_VERTEX,
        "static vertex page",
    )?;
    let index_buffer = match create_gpu_buffer(
        device,
        index_capacity,
        SDL_GPU_BUFFERUSAGE_INDEX,
        "static index page",
    ) {
        Ok(buffer) => buffer,
        Err(err) => {
            unsafe { SDL_ReleaseGPUBuffer(device, vertex_buffer) };
            return Err(err);
        }
    };
    Ok(StaticMeshPage {
        vertex_buffer,
        index_buffer,
        vertex_capacity,
        index_capacity,
        vertex_used: 0,
        index_used: 0,
    })
}

fn upload_gpu_buffer_region(
    device: *mut SDL_GPUDevice,
    buffer: *mut SDL_GPUBuffer,
    offset: u32,
    bytes: &[u8],
    label: &str,
) -> Result<(), String> {
    let size = u32::try_from(bytes.len())
        .map_err(|_| format!("{label} upload exceeds SDL GPU's 4 GiB transfer limit"))?;
    if size == 0 {
        return Err(format!("{label} upload cannot be empty"));
    }
    offset
        .checked_add(size)
        .ok_or_else(|| format!("{label} upload region exceeds SDL GPU's 4 GiB limit"))?;
    let transfer = create_mapped_upload(device, bytes, label)?;
    let command_buffer = unsafe { SDL_AcquireGPUCommandBuffer(device) };
    if command_buffer.is_null() {
        unsafe { SDL_ReleaseGPUTransferBuffer(device, transfer) };
        return Err(last_error(&format!(
            "SDL GPU {label} upload command-buffer acquisition failed"
        )));
    }
    let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
    if copy_pass.is_null() {
        unsafe {
            SDL_CancelGPUCommandBuffer(command_buffer);
            SDL_ReleaseGPUTransferBuffer(device, transfer);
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
        offset,
        size,
    };
    unsafe {
        SDL_UploadToGPUBuffer(copy_pass, &source, &destination, false);
        SDL_EndGPUCopyPass(copy_pass);
    }
    let submitted = unsafe { SDL_SubmitGPUCommandBuffer(command_buffer) };
    unsafe { SDL_ReleaseGPUTransferBuffer(device, transfer) };
    if !submitted {
        return Err(last_error(&format!("SDL GPU {label} upload failed")));
    }
    Ok(())
}

fn upload_texture_rgba(
    device: *mut SDL_GPUDevice,
    width: u32,
    height: u32,
    rgba: &[u8],
    color_space: TextureColorSpace,
    mip_mode: TextureMipMode,
) -> Result<*mut SDL_GPUTexture, String> {
    let upload = build_texture_mip_upload(width, height, rgba, color_space, mip_mode)?;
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
            // Zero selects SDL's documented tightly-packed defaults. This is
            // required for correctness on Metal, whose upload path derives
            // bytes-per-row from the destination extent.
            pixels_per_row: 0,
            rows_per_layer: 0,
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

fn material_needs_blending(material: &GraphicsMaterial, texture_translucent: bool) -> bool {
    material.opacity < 1.0 || (texture_translucent && material.alpha_cutoff <= 0.0)
}

#[derive(Default)]
struct DrawBufferBindingState {
    vertex: *mut SDL_GPUBuffer,
    instance: *mut SDL_GPUBuffer,
    index: *mut SDL_GPUBuffer,
}

fn draw_prepared_command(
    pass: *mut SDL_GPURenderPass,
    draw: &PreparedDraw,
    command: DrawCommand,
    instance_buffer: *mut SDL_GPUBuffer,
    bound: &mut DrawBufferBindingState,
) {
    let vertex = draw.geometry.vertex_buffer();
    let vertex_changed = bound.vertex != vertex;
    let first_instance = if let Some(instance_offset) = command.instance_offset() {
        debug_assert!(!instance_buffer.is_null());
        let first_instance = u32::try_from(instance_offset)
            .expect("validated instance-stream offsets fit SDL GPU's u32 range");
        let instance_changed = bound.instance != instance_buffer;
        let instance_binding = SDL_GPUBufferBinding {
            buffer: instance_buffer,
            offset: 0,
        };
        if vertex_changed && instance_changed {
            let vertex_bindings = [
                SDL_GPUBufferBinding {
                    buffer: vertex,
                    offset: 0,
                },
                instance_binding,
            ];
            unsafe {
                SDL_BindGPUVertexBuffers(
                    pass,
                    SCENE_VERTEX_BUFFER_SLOT,
                    vertex_bindings.as_ptr(),
                    2,
                );
            }
        } else if vertex_changed {
            let vertex_binding = SDL_GPUBufferBinding {
                buffer: vertex,
                offset: 0,
            };
            unsafe {
                SDL_BindGPUVertexBuffers(pass, SCENE_VERTEX_BUFFER_SLOT, &vertex_binding, 1);
            }
        } else if instance_changed {
            unsafe {
                SDL_BindGPUVertexBuffers(pass, SCENE_INSTANCE_BUFFER_SLOT, &instance_binding, 1);
            }
        }
        bound.instance = instance_buffer;
        first_instance
    } else if vertex_changed {
        let vertex_binding = SDL_GPUBufferBinding {
            buffer: vertex,
            offset: 0,
        };
        unsafe {
            SDL_BindGPUVertexBuffers(pass, SCENE_VERTEX_BUFFER_SLOT, &vertex_binding, 1);
        }
        0
    } else {
        0
    };
    bound.vertex = vertex;

    let index = draw.geometry.index_buffer();
    if bound.index != index {
        let index_binding = SDL_GPUBufferBinding {
            buffer: index,
            offset: 0,
        };
        unsafe {
            SDL_BindGPUIndexBuffer(pass, &index_binding, SDL_GPU_INDEXELEMENTSIZE_32BIT);
        }
        bound.index = index;
    }
    unsafe {
        SDL_DrawGPUIndexedPrimitives(
            pass,
            draw.geometry.index_count(),
            command.instance_count(),
            draw.geometry.first_index(),
            draw.geometry.vertex_offset(),
            first_instance,
        );
    }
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

fn base_color_mip_mode(
    filter: TextureFilter,
    base_has_alpha: bool,
    alpha_cutoff: Option<f32>,
) -> TextureMipMode {
    TextureMipMode::for_filter(
        filter == TextureFilter::Trilinear,
        base_has_alpha.then_some(alpha_cutoff).flatten(),
    )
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
#[path = "gpu_scene/tests.rs"]
mod tests;
