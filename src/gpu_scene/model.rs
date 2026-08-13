//! Native animated-model resources and handwritten Metal pipelines.
//!
//! This is a child of `gpu_scene`, allowing it to reuse the scene fragment
//! shader and raw upload helpers without exposing SDL GPU objects publicly.

use std::collections::HashMap;
use std::ptr::null_mut;

use sdl3_sys::everything::*;

use crate::gpu_shader::{
    GpuMatrix4, GpuModelDeformationUniform, GpuModelMorphDelta, GpuModelVertex,
    MODEL_COLOR_ATTRIBUTE, MODEL_COLOR_OFFSET, MODEL_JOINTS_ATTRIBUTE, MODEL_JOINTS_OFFSET,
    MODEL_METAL_SOURCE, MODEL_NORMAL_OFFSET, MODEL_POSITION_OFFSET, MODEL_TANGENT_ATTRIBUTE,
    MODEL_TANGENT_OFFSET, MODEL_UV0_ATTRIBUTE, MODEL_UV0_OFFSET, MODEL_UV1_ATTRIBUTE,
    MODEL_UV1_OFFSET, MODEL_VERTEX_STORAGE_BUFFER_COUNT, MODEL_VERTEX_STRIDE,
    MODEL_VERTEX_UNIFORM_BUFFER_COUNT, MODEL_WEIGHTS_ATTRIBUTE, MODEL_WEIGHTS_OFFSET,
    SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT, SCENE_METAL_SOURCE, SCENE_NORMAL_ATTRIBUTE,
    SCENE_POSITION_ATTRIBUTE,
};
use crate::{
    Mat4, ModelHandle, ModelPrimitiveAsset, NativeMultisampling, ResourceRevision, SceneModelDraw,
};

use super::{
    as_bytes, create_shadow_shader, last_error, push_vertex_uniform, sdl_sample_count,
    upload_gpu_buffer,
};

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
    opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    alpha_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_opaque_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_alpha_pipeline: *mut SDL_GPUGraphicsPipeline,
    shadow_depth_pipeline: *mut SDL_GPUGraphicsPipeline,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    shadow_depth_format: SDL_GPUTextureFormat,
    primitives: HashMap<PrimitiveKey, NativeModelPrimitive>,
    transient_deformations: Vec<*mut SDL_GPUBuffer>,
}

impl Default for NativeModelRenderer {
    fn default() -> Self {
        Self {
            opaque_pipeline: null_mut(),
            alpha_pipeline: null_mut(),
            shadow_opaque_pipeline: null_mut(),
            shadow_alpha_pipeline: null_mut(),
            shadow_depth_pipeline: null_mut(),
            color_format: SDL_GPUTextureFormat::INVALID,
            depth_format: SDL_GPUTextureFormat::INVALID,
            multisampling: NativeMultisampling::Off,
            shadow_depth_format: SDL_GPUTextureFormat::INVALID,
            primitives: HashMap::new(),
            transient_deformations: Vec::new(),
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
            )?;
            self.release_color_pipelines(device);
            self.opaque_pipeline = normal.opaque;
            self.alpha_pipeline = normal.alpha;
            self.color_format = color_format;
            self.depth_format = depth_format;
            self.multisampling = multisampling;
        }
        if shadows
            && (self.shadow_opaque_pipeline.is_null() || self.shadow_alpha_pipeline.is_null())
        {
            let pipelines = create_model_color_pipelines(
                device,
                color_format,
                depth_format,
                multisampling,
                true,
            )?;
            unsafe {
                if !self.shadow_opaque_pipeline.is_null() {
                    SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_opaque_pipeline);
                }
                if !self.shadow_alpha_pipeline.is_null() {
                    SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_alpha_pipeline);
                }
            }
            self.shadow_opaque_pipeline = pipelines.opaque;
            self.shadow_alpha_pipeline = pipelines.alpha;
        }
        Ok(())
    }

    pub(super) fn ensure_shadow_depth_pipeline(
        &mut self,
        device: *mut SDL_GPUDevice,
        depth_format: SDL_GPUTextureFormat,
    ) -> Result<(), String> {
        if self.shadow_depth_format == depth_format && !self.shadow_depth_pipeline.is_null() {
            return Ok(());
        }
        let pipeline = create_model_shadow_depth_pipeline(device, depth_format)?;
        unsafe {
            if !self.shadow_depth_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_depth_pipeline);
            }
        }
        self.shadow_depth_pipeline = pipeline;
        self.shadow_depth_format = depth_format;
        Ok(())
    }

    pub(super) fn color_pipeline(
        &self,
        blend: bool,
        shadows: bool,
    ) -> *mut SDL_GPUGraphicsPipeline {
        match (blend, shadows) {
            (false, false) => self.opaque_pipeline,
            (true, false) => self.alpha_pipeline,
            (false, true) => self.shadow_opaque_pipeline,
            (true, true) => self.shadow_alpha_pipeline,
        }
    }

    pub(super) fn shadow_depth_pipeline(&self) -> *mut SDL_GPUGraphicsPipeline {
        self.shadow_depth_pipeline
    }

    pub(super) fn begin_frame(&mut self, device: *mut SDL_GPUDevice) {
        for buffer in self.transient_deformations.drain(..) {
            unsafe { SDL_ReleaseGPUBuffer(device, buffer) };
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_geometry(
        &mut self,
        device: *mut SDL_GPUDevice,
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
        let deformation_buffer = self.ensure_deformation(device, draw, frame_deformations)?;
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
        self.begin_frame(device);
        for (_, primitive) in self.primitives.drain() {
            release_primitive(device, primitive);
        }
        self.release_color_pipelines(device);
        unsafe {
            if !self.shadow_depth_pipeline.is_null() {
                SDL_ReleaseGPUGraphicsPipeline(device, self.shadow_depth_pipeline);
                self.shadow_depth_pipeline = null_mut();
            }
        }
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
        let mut packed = Vec::<[f32; 4]>::with_capacity(
            palette
                .len()
                .saturating_mul(4)
                .saturating_add(weights.len().div_ceil(4))
                .max(1),
        );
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
        let buffer = upload_gpu_buffer(
            device,
            as_bytes(&packed),
            SDL_GPU_BUFFERUSAGE_GRAPHICS_STORAGE_READ,
            "model deformation",
        )?;
        frame_cache.insert(identity, buffer);
        self.transient_deformations.push(buffer);
        Ok(buffer)
    }

    fn release_color_pipelines(&mut self, device: *mut SDL_GPUDevice) {
        unsafe {
            for pipeline in [
                &mut self.opaque_pipeline,
                &mut self.alpha_pipeline,
                &mut self.shadow_opaque_pipeline,
                &mut self.shadow_alpha_pipeline,
            ] {
                if !(*pipeline).is_null() {
                    SDL_ReleaseGPUGraphicsPipeline(device, *pipeline);
                    *pipeline = null_mut();
                }
            }
        }
    }
}

fn release_primitive(device: *mut SDL_GPUDevice, primitive: NativeModelPrimitive) {
    unsafe {
        SDL_ReleaseGPUBuffer(device, primitive.morph_buffer);
        SDL_ReleaseGPUBuffer(device, primitive.index_buffer);
        SDL_ReleaseGPUBuffer(device, primitive.vertex_buffer);
    }
}

struct ModelPipelines {
    opaque: *mut SDL_GPUGraphicsPipeline,
    alpha: *mut SDL_GPUGraphicsPipeline,
}

fn create_model_color_pipelines(
    device: *mut SDL_GPUDevice,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    shadows: bool,
) -> Result<ModelPipelines, String> {
    let vertex = create_model_shader(
        device,
        c"lantern_model_vertex".as_ptr(),
        MODEL_VERTEX_UNIFORM_BUFFER_COUNT,
    )?;
    let fragment = match create_model_fragment_shader(device, shadows) {
        Ok(shader) => shader,
        Err(error) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(error);
        }
    };
    let result = (|| {
        let opaque = create_model_pipeline(
            device,
            vertex,
            fragment,
            color_format,
            depth_format,
            multisampling,
            false,
        )?;
        let alpha = match create_model_pipeline(
            device,
            vertex,
            fragment,
            color_format,
            depth_format,
            multisampling,
            true,
        ) {
            Ok(pipeline) => pipeline,
            Err(error) => {
                unsafe { SDL_ReleaseGPUGraphicsPipeline(device, opaque) };
                return Err(error);
            }
        };
        Ok(ModelPipelines { opaque, alpha })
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
) -> Result<*mut SDL_GPUShader, String> {
    let info = SDL_GPUShaderCreateInfo {
        code_size: SCENE_METAL_SOURCE.len(),
        code: SCENE_METAL_SOURCE.as_ptr(),
        entrypoint: if shadows {
            c"lantern_model_shadow_fragment".as_ptr()
        } else {
            c"lantern_model_fragment".as_ptr()
        },
        format: SDL_GPU_SHADERFORMAT_MSL,
        stage: SDL_GPU_SHADERSTAGE_FRAGMENT,
        num_samplers: if shadows { 6 } else { 5 },
        num_uniform_buffers: SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(
            "SDL GPU could not compile Lantern's handwritten model PBR Metal shader",
        ))
    } else {
        Ok(shader)
    }
}

fn create_model_shader(
    device: *mut SDL_GPUDevice,
    entrypoint: *const std::ffi::c_char,
    uniform_buffers: u32,
) -> Result<*mut SDL_GPUShader, String> {
    let info = SDL_GPUShaderCreateInfo {
        code_size: MODEL_METAL_SOURCE.len(),
        code: MODEL_METAL_SOURCE.as_ptr(),
        entrypoint,
        format: SDL_GPU_SHADERFORMAT_MSL,
        stage: SDL_GPU_SHADERSTAGE_VERTEX,
        num_storage_buffers: MODEL_VERTEX_STORAGE_BUFFER_COUNT,
        num_uniform_buffers: uniform_buffers,
        ..Default::default()
    };
    let shader = unsafe { SDL_CreateGPUShader(device, &info) };
    if shader.is_null() {
        Err(last_error(
            "SDL GPU could not compile Lantern's handwritten animated-model Metal shader",
        ))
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

fn create_model_pipeline(
    device: *mut SDL_GPUDevice,
    vertex_shader: *mut SDL_GPUShader,
    fragment_shader: *mut SDL_GPUShader,
    color_format: SDL_GPUTextureFormat,
    depth_format: SDL_GPUTextureFormat,
    multisampling: NativeMultisampling,
    blend: bool,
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
        Err(last_error(
            "SDL GPU could not build Lantern's handwritten animated-model pipeline",
        ))
    } else {
        Ok(pipeline)
    }
}

fn create_model_shadow_depth_pipeline(
    device: *mut SDL_GPUDevice,
    depth_format: SDL_GPUTextureFormat,
) -> Result<*mut SDL_GPUGraphicsPipeline, String> {
    let vertex = create_model_shader(
        device,
        c"lantern_model_shadow_vertex".as_ptr(),
        MODEL_VERTEX_UNIFORM_BUFFER_COUNT,
    )?;
    let fragment = match create_shadow_shader(device, SDL_GPU_SHADERSTAGE_FRAGMENT) {
        Ok(shader) => shader,
        Err(error) => {
            unsafe { SDL_ReleaseGPUShader(device, vertex) };
            return Err(error);
        }
    };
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
            "SDL GPU could not build Lantern's animated-model shadow pipeline",
        ))
    } else {
        Ok(pipeline)
    }
}
