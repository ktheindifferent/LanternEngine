//! Native animated-model resources and backend-specific pipelines.
//!
//! This is a child of `gpu_scene`, allowing it to reuse the scene fragment
//! shader and raw upload helpers without exposing SDL GPU objects publicly.

use std::collections::HashMap;
use std::ptr::{copy_nonoverlapping, null_mut};

use sdl3_sys::everything::*;

use crate::gpu_shader::{
    GpuMatrix4, GpuModelDeformationUniform, GpuModelMorphDelta, GpuModelVertex,
    MODEL_COLOR_ATTRIBUTE, MODEL_COLOR_OFFSET, MODEL_FRAGMENT_SPIRV, MODEL_JOINTS_ATTRIBUTE,
    MODEL_JOINTS_OFFSET, MODEL_METAL_SOURCE, MODEL_NORMAL_OFFSET, MODEL_POSITION_OFFSET,
    MODEL_SHADOW_FRAGMENT_SPIRV, MODEL_SHADOW_VERTEX_SPIRV, MODEL_TANGENT_ATTRIBUTE,
    MODEL_TANGENT_OFFSET, MODEL_UV0_ATTRIBUTE, MODEL_UV0_OFFSET, MODEL_UV1_ATTRIBUTE,
    MODEL_UV1_OFFSET, MODEL_VERTEX_SPIRV, MODEL_VERTEX_STORAGE_BUFFER_COUNT, MODEL_VERTEX_STRIDE,
    MODEL_VERTEX_UNIFORM_BUFFER_COUNT, MODEL_WEIGHTS_ATTRIBUTE, MODEL_WEIGHTS_OFFSET,
    SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT, SCENE_METAL_SOURCE, SCENE_NORMAL_ATTRIBUTE,
    SCENE_POSITION_ATTRIBUTE,
};
use crate::{
    Mat4, ModelHandle, ModelPrimitiveAsset, NativeMultisampling, ResourceRevision, SceneModelDraw,
};

use super::{
    NativeShaderBackend, as_bytes, create_shadow_shader, last_error, push_vertex_uniform,
    sdl_sample_count, upload_gpu_buffer,
};

const MODEL_FACE_MODE_COUNT: usize = 4;

/// Native face classification for one animated-model draw.
///
/// Mirrored instances use clockwise fronts so their authored outward faces
/// remain visible and continue to reach the fragment shader as front-facing.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(super) enum ModelFaceMode {
    #[default]
    FrontCcw,
    FrontCw,
    DoubleSidedCcw,
    DoubleSidedCw,
}

impl ModelFaceMode {
    const ALL: [Self; MODEL_FACE_MODE_COUNT] = [
        Self::FrontCcw,
        Self::FrontCw,
        Self::DoubleSidedCcw,
        Self::DoubleSidedCw,
    ];

    const fn index(self) -> usize {
        match self {
            Self::FrontCcw => 0,
            Self::FrontCw => 1,
            Self::DoubleSidedCcw => 2,
            Self::DoubleSidedCw => 3,
        }
    }
}

pub(super) fn model_face_mode(double_sided: bool, transform: Mat4) -> ModelFaceMode {
    let determinant = upper_3x3_determinant(transform);
    let mirrored = determinant.is_finite() && determinant < -0.000_000_01;
    match (double_sided, mirrored) {
        (false, false) => ModelFaceMode::FrontCcw,
        (false, true) => ModelFaceMode::FrontCw,
        (true, false) => ModelFaceMode::DoubleSidedCcw,
        (true, true) => ModelFaceMode::DoubleSidedCw,
    }
}

fn upper_3x3_determinant(matrix: Mat4) -> f32 {
    let [a, b, c] = [matrix.m[0][0], matrix.m[0][1], matrix.m[0][2]];
    let [d, e, f] = [matrix.m[1][0], matrix.m[1][1], matrix.m[1][2]];
    let [g, h, i] = [matrix.m[2][0], matrix.m[2][1], matrix.m[2][2]];
    a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct PrimitiveKey {
    handle: ModelHandle,
    revision: ResourceRevision,
    mesh: u32,
    primitive: u32,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct DeformationIdentity {
    palette: usize,
    palette_len: usize,
    weights: usize,
    weights_len: usize,
}

#[derive(Clone, Copy)]
pub(super) struct NativeModelPrimitive {
    pub(super) vertex_buffer: *mut SDL_GPUBuffer,
    pub(super) index_buffer: *mut SDL_GPUBuffer,
    pub(super) morph_buffer: *mut SDL_GPUBuffer,
    pub(super) index_count: u32,
    pub(super) vertex_count: u32,
    pub(super) morph_count: u32,
}

#[derive(Clone, Copy)]
pub(super) struct NativeModelGeometry {
    pub(super) primitive: NativeModelPrimitive,
    pub(super) deformation_buffer: *mut SDL_GPUBuffer,
    pub(super) deformation_uniform: GpuModelDeformationUniform,
}

impl NativeModelGeometry {
    pub(super) fn bind(
        self,
        command_buffer: *mut SDL_GPUCommandBuffer,
        pass: *mut SDL_GPURenderPass,
    ) {
        push_vertex_uniform(command_buffer, 2, &self.deformation_uniform);
        let buffers = [self.deformation_buffer, self.primitive.morph_buffer];
        unsafe {
            SDL_BindGPUVertexStorageBuffers(
                pass,
                0,
                buffers.as_ptr(),
                MODEL_VERTEX_STORAGE_BUFFER_COUNT,
            );
        }
    }
}

pub(super) struct NativeModelRenderer {
    color_pipelines: ModelPipelines,
    shadow_color_pipelines: ModelPipelines,
    shadow_depth_pipelines: ModelFacePipelines,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    shadow_depth_format: SDL_GPUTextureFormat,
    primitives: HashMap<PrimitiveKey, NativeModelPrimitive>,
    deformation_slots: Vec<DeformationBufferSlot>,
    deformation_slots_used: usize,
}

struct DeformationBufferSlot {
    buffer: *mut SDL_GPUBuffer,
    upload: *mut SDL_GPUTransferBuffer,
    capacity: u32,
}

impl Default for NativeModelRenderer {
    fn default() -> Self {
        Self {
            color_pipelines: ModelPipelines::default(),
            shadow_color_pipelines: ModelPipelines::default(),
            shadow_depth_pipelines: ModelFacePipelines::default(),
            color_format: SDL_GPUTextureFormat::INVALID,
            depth_format: SDL_GPUTextureFormat::INVALID,
            multisampling: NativeMultisampling::Off,
            shadow_depth_format: SDL_GPUTextureFormat::INVALID,
            primitives: HashMap::new(),
            deformation_slots: Vec::new(),
            deformation_slots_used: 0,
        }
    }
}

impl NativeModelRenderer {
    pub(super) fn ensure_color_pipelines(
        &mut self,
        device: *mut SDL_GPUDevice,
        color_format: SDL_GPUTextureFormat,
        depth_format: SDL_GPUTextureFormat,
        multisampling: NativeMultisampling,
        shadows: bool,
        shader_backend: NativeShaderBackend,
    ) -> Result<(), String> {
        if self.color_format != color_format
            || self.depth_format != depth_format
            || self.multisampling != multisampling
        {
            let normal = create_model_color_pipelines(
                device,
                color_format,
                depth_format,
                multisampling,
                false,
                shader_backend,
            )?;
            self.release_color_pipelines(device);
            self.color_pipelines = normal;
            self.color_format = color_format;
            self.depth_format = depth_format;
            self.multisampling = multisampling;
        }
        if shadows && !self.shadow_color_pipelines.is_complete() {
            let pipelines = create_model_color_pipelines(
                device,
                color_format,
                depth_format,
                multisampling,
                true,
                shader_backend,
            )?;
            self.shadow_color_pipelines.release(device);
            self.shadow_color_pipelines = pipelines;
        }
        Ok(())
    }

    pub(super) fn ensure_shadow_depth_pipeline(
        &mut self,
        device: *mut SDL_GPUDevice,
        depth_format: SDL_GPUTextureFormat,
        shader_backend: NativeShaderBackend,
    ) -> Result<(), String> {
        if self.shadow_depth_format == depth_format && self.shadow_depth_pipelines.is_complete() {
            return Ok(());
        }
        let pipelines = create_model_shadow_depth_pipelines(device, depth_format, shader_backend)?;
        self.shadow_depth_pipelines.release(device);
        self.shadow_depth_pipelines = pipelines;
        self.shadow_depth_format = depth_format;
        Ok(())
    }

    pub(super) fn color_pipeline(
        &self,
        blend: bool,
        shadows: bool,
        face_mode: ModelFaceMode,
    ) -> *mut SDL_GPUGraphicsPipeline {
        let pipelines = if shadows {
            &self.shadow_color_pipelines
        } else {
            &self.color_pipelines
        };
        pipelines.pipeline(blend, face_mode)
    }

    pub(super) fn shadow_depth_pipeline(
        &self,
        face_mode: ModelFaceMode,
    ) -> *mut SDL_GPUGraphicsPipeline {
        self.shadow_depth_pipelines.pipeline(face_mode)
    }

    pub(super) fn begin_frame(&mut self) {
        // Deformation storage is persistent. Mapping and uploading with `cycle`
        // below lets SDL select backing memory that is not referenced by an
        // older in-flight frame, without allocating and destroying Vulkan
        // buffers on every animation sample.
        self.deformation_slots_used = 0;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_geometry(
        &mut self,
        device: *mut SDL_GPUDevice,
        command_buffer: *mut SDL_GPUCommandBuffer,
        draw: &SceneModelDraw,
        primitive: &ModelPrimitiveAsset,
        uv_set: u8,
        frame_deformations: &mut HashMap<DeformationIdentity, *mut SDL_GPUBuffer>,
    ) -> Result<NativeModelGeometry, String> {
        let primitive = self.ensure_primitive(
            device,
            draw.model,
            draw.model_revision,
            draw.mesh,
            draw.primitive,
            primitive,
        )?;
        debug_assert_eq!(primitive.morph_count as usize, draw.morph_weights.len());
        let deformation_buffer =
            self.ensure_deformation(device, command_buffer, draw, frame_deformations)?;
        let deformation_uniform = GpuModelDeformationUniform::new(
            draw.skin_palette.as_deref().map_or(0, <[Mat4]>::len),
            draw.morph_weights.len(),
            primitive.vertex_count as usize,
            uv_set,
        )?;
        Ok(NativeModelGeometry {
            primitive,
            deformation_buffer,
            deformation_uniform,
        })
    }

    pub(super) fn prune(
        &mut self,
        device: *mut SDL_GPUDevice,
        current_revision: impl Fn(ModelHandle) -> Option<ResourceRevision>,
    ) {
        let stale: Vec<_> = self
            .primitives
            .keys()
            .copied()
            .filter(|key| current_revision(key.handle) != Some(key.revision))
            .collect();
        for key in stale {
            if let Some(primitive) = self.primitives.remove(&key) {
                release_primitive(device, primitive);
            }
        }
    }

    pub(super) fn release(&mut self, device: *mut SDL_GPUDevice) {
        for slot in self.deformation_slots.drain(..) {
            release_deformation_slot(device, slot);
        }
        self.deformation_slots_used = 0;
        for (_, primitive) in self.primitives.drain() {
            release_primitive(device, primitive);
        }
        self.release_color_pipelines(device);
        self.shadow_depth_pipelines.release(device);
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_primitive(
        &mut self,
        device: *mut SDL_GPUDevice,
        handle: ModelHandle,
        revision: ResourceRevision,
        mesh: usize,
        primitive: usize,
        asset: &ModelPrimitiveAsset,
    ) -> Result<NativeModelPrimitive, String> {
        let key = PrimitiveKey {
            handle,
            revision,
            mesh: u32::try_from(mesh)
                .map_err(|_| format!("{handle} mesh index exceeds native u32 limits"))?,
            primitive: u32::try_from(primitive)
                .map_err(|_| format!("{handle} primitive index exceeds native u32 limits"))?,
        };
        if let Some(cached) = self.primitives.get(&key).copied() {
            return Ok(cached);
        }

        let stale: Vec<_> = self
            .primitives
            .keys()
            .copied()
            .filter(|key| key.handle == handle && key.revision != revision)
            .collect();
        for key in stale {
            if let Some(primitive) = self.primitives.remove(&key) {
                release_primitive(device, primitive);
            }
        }

        let vertices: Vec<GpuModelVertex> =
            asset.vertices.iter().copied().map(Into::into).collect();
        let indices = if asset.indices.is_empty() {
            (0..vertices.len())
                .map(|index| {
                    u32::try_from(index)
                        .map_err(|_| format!("{handle} vertex index exceeds native u32 limits"))
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            asset.indices.clone()
        };
        let mut morph_deltas = Vec::with_capacity(
            asset
                .morph_targets
                .len()
                .saturating_mul(vertices.len())
                .max(1),
        );
        for target in &asset.morph_targets {
            for vertex in 0..vertices.len() {
                morph_deltas.push(GpuModelMorphDelta::from_target_vertex(target, vertex));
            }
        }
        if morph_deltas.is_empty() {
            morph_deltas.push(GpuModelMorphDelta::default());
        }

        let vertex_buffer = upload_gpu_buffer(
            device,
            as_bytes(&vertices),
            SDL_GPU_BUFFERUSAGE_VERTEX,
            "model vertex",
        )?;
        let index_buffer = match upload_gpu_buffer(
            device,
            as_bytes(&indices),
            SDL_GPU_BUFFERUSAGE_INDEX,
            "model index",
        ) {
            Ok(buffer) => buffer,
            Err(error) => {
                unsafe { SDL_ReleaseGPUBuffer(device, vertex_buffer) };
                return Err(error);
            }
        };
        let morph_buffer = match upload_gpu_buffer(
            device,
            as_bytes(&morph_deltas),
            SDL_GPU_BUFFERUSAGE_GRAPHICS_STORAGE_READ,
            "model morph",
        ) {
            Ok(buffer) => buffer,
            Err(error) => {
                unsafe {
                    SDL_ReleaseGPUBuffer(device, index_buffer);
                    SDL_ReleaseGPUBuffer(device, vertex_buffer);
                }
                return Err(error);
            }
        };
        let cached = NativeModelPrimitive {
            vertex_buffer,
            index_buffer,
            morph_buffer,
            index_count: indices.len() as u32,
            vertex_count: vertices.len() as u32,
            morph_count: asset.morph_targets.len() as u32,
        };
        self.primitives.insert(key, cached);
        Ok(cached)
    }

    fn ensure_deformation(
        &mut self,
        device: *mut SDL_GPUDevice,
        command_buffer: *mut SDL_GPUCommandBuffer,
        draw: &SceneModelDraw,
        frame_cache: &mut HashMap<DeformationIdentity, *mut SDL_GPUBuffer>,
    ) -> Result<*mut SDL_GPUBuffer, String> {
        let palette = draw.skin_palette.as_deref().unwrap_or(&[]);
        let weights = draw.morph_weights.as_ref();
        let identity = DeformationIdentity {
            palette: palette.as_ptr() as usize,
            palette_len: palette.len(),
            weights: weights.as_ptr() as usize,
            weights_len: weights.len(),
        };
        if let Some(buffer) = frame_cache.get(&identity).copied() {
            return Ok(buffer);
        }
        let packed = pack_deformation(palette, weights)?;
        let bytes = as_bytes(&packed);
        let required = u32::try_from(bytes.len())
            .map_err(|_| "model deformation upload exceeds SDL GPU limits".to_string())?;
        let slot_index = self.ensure_deformation_slot(device, required)?;
        let slot = &self.deformation_slots[slot_index];

        let mapped = unsafe { SDL_MapGPUTransferBuffer(device, slot.upload, true) };
        if mapped.is_null() {
            return Err(last_error(
                "SDL GPU model-deformation upload mapping failed",
            ));
        }
        unsafe {
            copy_nonoverlapping(bytes.as_ptr(), mapped.cast::<u8>(), bytes.len());
            SDL_UnmapGPUTransferBuffer(device, slot.upload);
        }

        let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
        if copy_pass.is_null() {
            return Err(last_error(
                "SDL GPU model-deformation upload copy-pass creation failed",
            ));
        }
        let source = SDL_GPUTransferBufferLocation {
            transfer_buffer: slot.upload,
            offset: 0,
        };
        let destination = SDL_GPUBufferRegion {
            buffer: slot.buffer,
            offset: 0,
            size: required,
        };
        unsafe {
            SDL_UploadToGPUBuffer(copy_pass, &source, &destination, true);
            SDL_EndGPUCopyPass(copy_pass);
        }

        let buffer = slot.buffer;
        frame_cache.insert(identity, buffer);
        Ok(buffer)
    }

    fn ensure_deformation_slot(
        &mut self,
        device: *mut SDL_GPUDevice,
        required: u32,
    ) -> Result<usize, String> {
        let next = self.deformation_slots_used;
        if let Some(reusable) =
            reusable_deformation_slot_index(&self.deformation_slots, next, required)
        {
            self.deformation_slots.swap(next, reusable);
            self.deformation_slots_used += 1;
            return Ok(next);
        }

        let capacity = deformation_slot_capacity(required)?;
        let replacement = create_deformation_slot(device, capacity)?;
        if next < self.deformation_slots.len() {
            let stale = std::mem::replace(&mut self.deformation_slots[next], replacement);
            release_deformation_slot(device, stale);
        } else {
            self.deformation_slots.push(replacement);
        }
        self.deformation_slots_used += 1;
        Ok(next)
    }

    fn release_color_pipelines(&mut self, device: *mut SDL_GPUDevice) {
        self.color_pipelines.release(device);
        self.shadow_color_pipelines.release(device);
    }
}

fn pack_deformation(palette: &[Mat4], weights: &[f32]) -> Result<Vec<[f32; 4]>, String> {
    let matrix_vectors = palette
        .len()
        .checked_mul(4)
        .ok_or_else(|| "model deformation palette is too large".to_string())?;
    let capacity = matrix_vectors
        .checked_add(weights.len().div_ceil(4))
        .ok_or_else(|| "model deformation data is too large".to_string())?
        .max(1);
    let mut packed = Vec::with_capacity(capacity);
    for matrix in palette.iter().copied() {
        packed.extend_from_slice(&GpuMatrix4::from(matrix).columns);
    }
    for chunk in weights.chunks(4) {
        let mut values = [0.0; 4];
        values[..chunk.len()].copy_from_slice(chunk);
        packed.push(values);
    }
    if packed.is_empty() {
        packed.push([0.0; 4]);
    }
    Ok(packed)
}

fn reusable_deformation_slot_index(
    slots: &[DeformationBufferSlot],
    first_unused: usize,
    required: u32,
) -> Option<usize> {
    slots
        .iter()
        .enumerate()
        .skip(first_unused)
        .filter(|(_, slot)| slot.capacity >= required)
        .min_by_key(|(_, slot)| slot.capacity)
        .map(|(index, _)| index)
}

fn deformation_slot_capacity(required: u32) -> Result<u32, String> {
    required
        .max(256)
        .checked_next_power_of_two()
        .ok_or_else(|| "model deformation buffer size exceeds SDL GPU limits".to_string())
}

fn create_deformation_slot(
    device: *mut SDL_GPUDevice,
    capacity: u32,
) -> Result<DeformationBufferSlot, String> {
    let buffer_info = SDL_GPUBufferCreateInfo {
        usage: SDL_GPU_BUFFERUSAGE_GRAPHICS_STORAGE_READ,
        size: capacity,
        ..Default::default()
    };
    let buffer = unsafe { SDL_CreateGPUBuffer(device, &buffer_info) };
    if buffer.is_null() {
        return Err(last_error(
            "SDL GPU persistent model-deformation buffer creation failed",
        ));
    }
    let upload_info = SDL_GPUTransferBufferCreateInfo {
        usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD,
        size: capacity,
        ..Default::default()
    };
    let upload = unsafe { SDL_CreateGPUTransferBuffer(device, &upload_info) };
    if upload.is_null() {
        unsafe { SDL_ReleaseGPUBuffer(device, buffer) };
        return Err(last_error(
            "SDL GPU persistent model-deformation upload creation failed",
        ));
    }
    Ok(DeformationBufferSlot {
        buffer,
        upload,
        capacity,
    })
}

fn release_deformation_slot(device: *mut SDL_GPUDevice, slot: DeformationBufferSlot) {
    unsafe {
        SDL_ReleaseGPUTransferBuffer(device, slot.upload);
        SDL_ReleaseGPUBuffer(device, slot.buffer);
    }
}

fn release_primitive(device: *mut SDL_GPUDevice, primitive: NativeModelPrimitive) {
    unsafe {
        SDL_ReleaseGPUBuffer(device, primitive.morph_buffer);
        SDL_ReleaseGPUBuffer(device, primitive.index_buffer);
        SDL_ReleaseGPUBuffer(device, primitive.vertex_buffer);
    }
}

#[derive(Clone, Copy)]
struct ModelFacePipelines {
    values: [*mut SDL_GPUGraphicsPipeline; MODEL_FACE_MODE_COUNT],
}

impl Default for ModelFacePipelines {
    fn default() -> Self {
        Self {
            values: [null_mut(); MODEL_FACE_MODE_COUNT],
        }
    }
}

impl ModelFacePipelines {
    fn pipeline(&self, face_mode: ModelFaceMode) -> *mut SDL_GPUGraphicsPipeline {
        self.values[face_mode.index()]
    }

    fn set(&mut self, face_mode: ModelFaceMode, pipeline: *mut SDL_GPUGraphicsPipeline) {
        self.values[face_mode.index()] = pipeline;
    }

    fn is_complete(&self) -> bool {
        self.values.iter().all(|pipeline| !pipeline.is_null())
    }

    fn release(&mut self, device: *mut SDL_GPUDevice) {
        for pipeline in &mut self.values {
            if !pipeline.is_null() {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(device, *pipeline) };
                *pipeline = null_mut();
            }
        }
    }
}

#[derive(Default)]
struct ModelPipelines {
    opaque: ModelFacePipelines,
    alpha: ModelFacePipelines,
}

impl ModelPipelines {
    fn pipeline(&self, blend: bool, face_mode: ModelFaceMode) -> *mut SDL_GPUGraphicsPipeline {
        if blend {
            self.alpha.pipeline(face_mode)
        } else {
            self.opaque.pipeline(face_mode)
        }
    }

    fn is_complete(&self) -> bool {
        self.opaque.is_complete() && self.alpha.is_complete()
    }

    fn release(&mut self, device: *mut SDL_GPUDevice) {
        self.alpha.release(device);
        self.opaque.release(device);
    }
}

fn create_model_color_pipelines(
    device: *mut SDL_GPUDevice,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    shadows: bool,
    shader_backend: NativeShaderBackend,
) -> Result<ModelPipelines, String> {
    let vertex = create_model_shader(
        device,
        c"lantern_model_vertex".as_ptr(),
        MODEL_VERTEX_SPIRV,
        MODEL_VERTEX_UNIFORM_BUFFER_COUNT,
        shader_backend,
    )?;
    let fragment = match create_model_fragment_shader(device, shadows, shader_backend) {
        Ok(shader) => shader,
        Err(error) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(error);
        }
    };
    let result = (|| {
        let mut pipelines = ModelPipelines::default();
        for face_mode in ModelFaceMode::ALL {
            let opaque = match create_model_pipeline(
                device,
                vertex,
                fragment,
                color_format,
                depth_format,
                multisampling,
                false,
                face_mode,
            ) {
                Ok(pipeline) => pipeline,
                Err(error) => {
                    pipelines.release(device);
                    return Err(error);
                }
            };
            pipelines.opaque.set(face_mode, opaque);
            let alpha = match create_model_pipeline(
                device,
                vertex,
                fragment,
                color_format,
                depth_format,
                multisampling,
                true,
                face_mode,
            ) {
                Ok(pipeline) => pipeline,
                Err(error) => {
                    pipelines.release(device);
                    return Err(error);
                }
            };
            pipelines.alpha.set(face_mode, alpha);
        }
        Ok(pipelines)
    })();
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, vertex);
    }
    result
}

fn create_model_fragment_shader(
    device: *mut SDL_GPUDevice,
    shadows: bool,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let spirv = if shadows {
        MODEL_SHADOW_FRAGMENT_SPIRV
    } else {
        MODEL_FRAGMENT_SPIRV
    };
    let code = shader_backend.code(SCENE_METAL_SOURCE, spirv);
    let info = SDL_GPUShaderCreateInfo {
        code_size: code.len(),
        code: code.as_ptr(),
        entrypoint: shader_backend.entrypoint(if shadows {
            c"lantern_model_shadow_fragment".as_ptr()
        } else {
            c"lantern_model_fragment".as_ptr()
        }),
        format: shader_backend.format(),
        stage: SDL_GPU_SHADERSTAGE_FRAGMENT,
        num_samplers: if shadows { 6 } else { 5 },
        num_uniform_buffers: SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(&format!(
            "SDL GPU could not load Lantern's {} model PBR shader",
            shader_backend.label()
        )))
    } else {
        Ok(shader)
    }
}

fn create_model_shader(
    device: *mut SDL_GPUDevice,
    entrypoint: *const std::ffi::c_char,
    spirv: &[u8],
    uniform_buffers: u32,
    shader_backend: NativeShaderBackend,
) -> Result<*mut SDL_GPUShader, String> {
    let code = shader_backend.code(MODEL_METAL_SOURCE, spirv);
    let info = SDL_GPUShaderCreateInfo {
        code_size: code.len(),
        code: code.as_ptr(),
        entrypoint: shader_backend.entrypoint(entrypoint),
        format: shader_backend.format(),
        stage: SDL_GPU_SHADERSTAGE_VERTEX,
        num_storage_buffers: MODEL_VERTEX_STORAGE_BUFFER_COUNT,
        num_uniform_buffers: uniform_buffers,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(&format!(
            "SDL GPU could not load Lantern's {} animated-model shader",
            shader_backend.label()
        )))
    } else {
        Ok(shader)
    }
}

fn model_vertex_input() -> (SDL_GPUVertexBufferDescription, [SDL_GPUVertexAttribute; 8]) {
    let vertex_buffer = SDL_GPUVertexBufferDescription {
        slot: 0,
        pitch: MODEL_VERTEX_STRIDE as u32,
        input_rate: SDL_GPU_VERTEXINPUTRATE_VERTEX,
        instance_step_rate: 0,
    };
    let attributes = [
        SDL_GPUVertexAttribute {
            location: SCENE_POSITION_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
            offset: MODEL_POSITION_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: SCENE_NORMAL_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT3,
            offset: MODEL_NORMAL_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: MODEL_TANGENT_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
            offset: MODEL_TANGENT_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: MODEL_UV0_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2,
            offset: MODEL_UV0_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: MODEL_UV1_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2,
            offset: MODEL_UV1_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: MODEL_COLOR_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
            offset: MODEL_COLOR_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: MODEL_JOINTS_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_USHORT4,
            offset: MODEL_JOINTS_OFFSET as u32,
        },
        SDL_GPUVertexAttribute {
            location: MODEL_WEIGHTS_ATTRIBUTE,
            buffer_slot: 0,
            format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4,
            offset: MODEL_WEIGHTS_OFFSET as u32,
        },
    ];
    (vertex_buffer, attributes)
}

#[allow(clippy::too_many_arguments)]
fn create_model_pipeline(
    device: *mut SDL_GPUDevice,
    vertex_shader: *mut SDL_GPUShader,
    fragment_shader: *mut SDL_GPUShader,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    blend: bool,
    face_mode: ModelFaceMode,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let (vertex_buffer, attributes) = model_vertex_input();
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
        rasterizer_state: model_rasterizer_state(face_mode),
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
        Err(last_error(
            "SDL GPU could not build Lantern's handwritten animated-model pipeline",
        ))
    } else {
        Ok(pipeline)
    }
}

fn model_rasterizer_state(face_mode: ModelFaceMode) -> SDL_GPURasterizerState {
    SDL_GPURasterizerState {
        fill_mode: SDL_GPU_FILLMODE_FILL,
        cull_mode: if matches!(
            face_mode,
            ModelFaceMode::DoubleSidedCcw | ModelFaceMode::DoubleSidedCw
        ) {
            SDL_GPU_CULLMODE_NONE
        } else {
            SDL_GPU_CULLMODE_BACK
        },
        front_face: if matches!(
            face_mode,
            ModelFaceMode::FrontCw | ModelFaceMode::DoubleSidedCw
        ) {
            SDL_GPU_FRONTFACE_CLOCKWISE
        } else {
            SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE
        },
        enable_depth_clip: true,
        ..Default::default()
    }
}

fn create_model_shadow_depth_pipelines(
    device: *mut SDL_GPUDevice,
    depth_format: SDL_GPUTextureFormat,
    shader_backend: NativeShaderBackend,
) -> Result<ModelFacePipelines, String> {
    let vertex = create_model_shader(
        device,
        c"lantern_model_shadow_vertex".as_ptr(),
        MODEL_SHADOW_VERTEX_SPIRV,
        MODEL_VERTEX_UNIFORM_BUFFER_COUNT,
        shader_backend,
    )?;
    let fragment =
        match create_shadow_shader(device, SDL_GPU_SHADERSTAGE_FRAGMENT, false, shader_backend) {
            Ok(shader) => shader,
            Err(error) => {
                unsafe { SDL_ReleaseGPUShader(device, vertex) };
                return Err(error);
            }
        };
    let result = (|| {
        let mut pipelines = ModelFacePipelines::default();
        for face_mode in ModelFaceMode::ALL {
            let pipeline = match create_model_shadow_depth_pipeline(
                device,
                vertex,
                fragment,
                depth_format,
                face_mode,
            ) {
                Ok(pipeline) => pipeline,
                Err(error) => {
                    pipelines.release(device);
                    return Err(error);
                }
            };
            pipelines.set(face_mode, pipeline);
        }
        Ok(pipelines)
    })();
    unsafe {
        SDL_ReleaseGPUShader(device, fragment);
        SDL_ReleaseGPUShader(device, vertex);
    }
    result
}

fn create_model_shadow_depth_pipeline(
    device: *mut SDL_GPUDevice,
    vertex: *mut SDL_GPUShader,
    fragment: *mut SDL_GPUShader,
    depth_format: SDL_GPUTextureFormat,
    face_mode: ModelFaceMode,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let (vertex_buffer, attributes) = model_vertex_input();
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
        rasterizer_state: model_rasterizer_state(face_mode),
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
        Err(last_error(
            "SDL GPU could not build Lantern's animated-model shadow pipeline",
        ))
    } else {
        Ok(pipeline)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Mat4, Vec3};

    use super::{
        DeformationBufferSlot, ModelFaceMode, ModelPipelines, deformation_slot_capacity,
        model_face_mode, model_rasterizer_state, pack_deformation, reusable_deformation_slot_index,
    };

    #[test]
    fn model_face_mode_preserves_authored_fronts_for_mirrored_instances() {
        assert_eq!(
            model_face_mode(false, Mat4::translation(Vec3::new(4.0, 2.0, -3.0))),
            ModelFaceMode::FrontCcw
        );
        assert_eq!(
            model_face_mode(false, Mat4::scale(Vec3::new(-1.0, 1.0, 1.0))),
            ModelFaceMode::FrontCw
        );
        assert_eq!(
            model_face_mode(false, Mat4::scale(Vec3::new(-1.0, -1.0, 1.0))),
            ModelFaceMode::FrontCcw
        );
        assert_eq!(
            model_face_mode(true, Mat4::scale(Vec3::new(-1.0, 1.0, 1.0))),
            ModelFaceMode::DoubleSidedCw
        );
        assert_eq!(
            model_face_mode(true, Mat4::IDENTITY),
            ModelFaceMode::DoubleSidedCcw
        );
        assert_eq!(
            model_face_mode(false, Mat4::scale(Vec3::new(0.0, -1.0, 1.0))),
            ModelFaceMode::FrontCcw
        );
    }

    #[test]
    fn model_rasterizer_states_match_material_sidedness_and_winding() {
        let single = model_rasterizer_state(ModelFaceMode::FrontCcw);
        assert!(single.cull_mode == super::SDL_GPU_CULLMODE_BACK);
        assert!(single.front_face == super::SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE);

        let mirrored = model_rasterizer_state(ModelFaceMode::FrontCw);
        assert!(mirrored.cull_mode == super::SDL_GPU_CULLMODE_BACK);
        assert!(mirrored.front_face == super::SDL_GPU_FRONTFACE_CLOCKWISE);

        let double_sided = model_rasterizer_state(ModelFaceMode::DoubleSidedCcw);
        assert!(double_sided.cull_mode == super::SDL_GPU_CULLMODE_NONE);
        assert!(double_sided.front_face == super::SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE);

        let mirrored_double_sided = model_rasterizer_state(ModelFaceMode::DoubleSidedCw);
        assert!(mirrored_double_sided.cull_mode == super::SDL_GPU_CULLMODE_NONE);
        assert!(mirrored_double_sided.front_face == super::SDL_GPU_FRONTFACE_CLOCKWISE);
    }

    #[test]
    fn model_pipeline_lookup_distinguishes_alpha_and_every_face_mode() {
        let mut pipelines = ModelPipelines::default();
        for (index, face_mode) in ModelFaceMode::ALL.into_iter().enumerate() {
            pipelines.opaque.set(
                face_mode,
                std::ptr::without_provenance_mut::<super::SDL_GPUGraphicsPipeline>(index + 1),
            );
            pipelines.alpha.set(
                face_mode,
                std::ptr::without_provenance_mut::<super::SDL_GPUGraphicsPipeline>(index + 5),
            );
        }

        assert!(pipelines.is_complete());
        assert_eq!(pipelines.pipeline(false, ModelFaceMode::FrontCcw).addr(), 1);
        assert_eq!(
            pipelines
                .pipeline(false, ModelFaceMode::DoubleSidedCw)
                .addr(),
            4
        );
        assert_eq!(pipelines.pipeline(true, ModelFaceMode::FrontCw).addr(), 6);
        assert_eq!(
            pipelines
                .pipeline(true, ModelFaceMode::DoubleSidedCw)
                .addr(),
            8
        );
    }

    #[test]
    fn deformation_packing_preserves_full_matrices_and_morph_weights() {
        let translated = Mat4::translation(Vec3::new(3.0, -2.0, 7.0));
        let packed = pack_deformation(&[Mat4::IDENTITY, translated], &[0.1, 0.2, 0.3, 0.4, 0.5])
            .expect("valid deformation");

        assert_eq!(packed.len(), 10);
        assert_eq!(packed[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(packed[7], [3.0, -2.0, 7.0, 1.0]);
        assert_eq!(packed[8], [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(packed[9], [0.5, 0.0, 0.0, 0.0]);
        assert_eq!(pack_deformation(&[], &[]).unwrap(), vec![[0.0; 4]]);
    }

    #[test]
    fn deformation_slots_reuse_best_fit_after_each_frame() {
        let slot = |capacity| DeformationBufferSlot {
            buffer: std::ptr::null_mut(),
            upload: std::ptr::null_mut(),
            capacity,
        };
        let slots = [slot(4096), slot(512), slot(2048)];

        assert_eq!(reusable_deformation_slot_index(&slots, 0, 500), Some(1));
        assert_eq!(reusable_deformation_slot_index(&slots, 1, 1500), Some(2));
        assert_eq!(reusable_deformation_slot_index(&slots, 2, 4097), None);
        assert_eq!(deformation_slot_capacity(3840).unwrap(), 4096);
        assert_eq!(deformation_slot_capacity(16).unwrap(), 256);
    }
}
