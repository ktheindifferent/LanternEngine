//! Stable CPU-to-shader layouts for Lantern's native indexed-scene pipeline.
//!
//! The layouts in this module deliberately contain only scalar arrays and
//! other `#[repr(C)]` types. SDL's pushed uniforms follow std140 alignment, so
//! every uniform structure and field starts on a 16-byte boundary. The matching
//! declarations live in the matching MSL and SPIR-V shader packs.
//!
//! [`Mat4`] stores rows and multiplies column vectors, while native shaders store
//! matrix columns. [`GpuMatrix4`] performs that transpose while packing, keeping the
//! engine's existing camera and transform conventions unchanged.
//! Material textures use fixed base-color, normal, ORM, and emissive slots;
//! shadowed scene fragments append the comparison texture after those slots.

use std::error::Error;
use std::fmt;
use std::mem::{offset_of, size_of};

use crate::{
    Color, DirectionalLight, Fog, GraphicsMaterial, HemisphereLight, Mat4, ModelVertex,
    MorphTargetAsset, PbrAlphaMode, PbrMaterialAsset, PointLight, SceneDraw, SceneModelDraw,
    ScenePacket, ShadowLight, SpotLight, Vec3, Vertex,
};

/// Handwritten MSL source for the indexed scene pipeline.
pub const SCENE_METAL_SOURCE: &[u8] = include_bytes!("../assets/shaders/scene.metal");
pub(crate) const SCENE_VERTEX_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/scene.vert.spv");
pub(crate) const SCENE_INSTANCED_VERTEX_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/scene_instanced.vert.spv");
pub(crate) const SCENE_FRAGMENT_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/scene.frag.spv");
pub(crate) const SCENE_SHADOW_FRAGMENT_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/scene_shadow.frag.spv");
pub(crate) const MODEL_FRAGMENT_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/model.frag.spv");
pub(crate) const MODEL_SHADOW_FRAGMENT_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/model_shadow.frag.spv");
pub const SCENE_VERTEX_ENTRY: &str = "lantern_scene_vertex";
pub const SCENE_FRAGMENT_ENTRY: &str = "lantern_scene_fragment";
pub const SCENE_SHADOW_FRAGMENT_ENTRY: &str = "lantern_scene_shadow_fragment";

/// Handwritten MSL source for the alpha-aware shadow depth pass.
pub const SHADOW_METAL_SOURCE: &[u8] = include_bytes!("../assets/shaders/shadow.metal");
pub(crate) const SHADOW_VERTEX_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/shadow.vert.spv");
pub(crate) const SHADOW_INSTANCED_VERTEX_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/shadow_instanced.vert.spv");
pub(crate) const SHADOW_FRAGMENT_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/shadow.frag.spv");
pub const SHADOW_VERTEX_ENTRY: &str = "lantern_shadow_vertex";
pub const SHADOW_FRAGMENT_ENTRY: &str = "lantern_shadow_fragment";

/// SDL GPU resource slots used by both shader stages.
pub const SCENE_FRAME_UNIFORM_SLOT: u32 = 0;
pub const SCENE_DRAW_UNIFORM_SLOT: u32 = 1;
pub const SCENE_BASE_COLOR_TEXTURE_SLOT: u32 = 0;
pub const SCENE_BASE_COLOR_SAMPLER_SLOT: u32 = 0;
pub const SCENE_NORMAL_TEXTURE_SLOT: u32 = 1;
pub const SCENE_NORMAL_SAMPLER_SLOT: u32 = 1;
pub const SCENE_ORM_TEXTURE_SLOT: u32 = 2;
pub const SCENE_ORM_SAMPLER_SLOT: u32 = 2;
pub const SCENE_EMISSIVE_TEXTURE_SLOT: u32 = 3;
pub const SCENE_EMISSIVE_SAMPLER_SLOT: u32 = 3;
pub const SCENE_SHADOW_TEXTURE_SLOT: u32 = 4;
pub const SCENE_SHADOW_SAMPLER_SLOT: u32 = 4;
pub const SCENE_VERTEX_BUFFER_SLOT: u32 = 0;
pub const SCENE_INSTANCE_BUFFER_SLOT: u32 = 1;
pub const SCENE_VERTEX_UNIFORM_BUFFER_COUNT: u32 = 2;
pub const SCENE_FRAGMENT_UNIFORM_BUFFER_COUNT: u32 = 2;
pub const SCENE_FRAGMENT_SAMPLER_COUNT: u32 = 4;
pub const SCENE_SHADOW_FRAGMENT_SAMPLER_COUNT: u32 = 5;

/// Shadow depth-pass binding counts and slots. Vertex and fragment stages have
/// separate uniform namespaces, so the compact draw block occupies fragment
/// slot zero while vertex slot zero remains the light camera.
pub const SHADOW_FRAME_UNIFORM_SLOT: u32 = 0;
pub const SHADOW_DRAW_UNIFORM_SLOT: u32 = 1;
pub const SHADOW_FRAGMENT_DRAW_UNIFORM_SLOT: u32 = 0;
pub const SHADOW_VERTEX_UNIFORM_BUFFER_COUNT: u32 = 2;
pub const SHADOW_FRAGMENT_UNIFORM_BUFFER_COUNT: u32 = 1;
pub const SHADOW_FRAGMENT_SAMPLER_COUNT: u32 = 1;

/// Handwritten MSL source for morphing and four-influence skinning.
pub const MODEL_METAL_SOURCE: &[u8] = include_bytes!("../assets/shaders/model.metal");
pub(crate) const MODEL_VERTEX_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/model.vert.spv");
pub(crate) const MODEL_SHADOW_VERTEX_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/model_shadow.vert.spv");
pub const MODEL_VERTEX_ENTRY: &str = "lantern_model_vertex";
pub const MODEL_SHADOW_VERTEX_ENTRY: &str = "lantern_model_shadow_vertex";
pub const MODEL_DEFORMATION_UNIFORM_SLOT: u32 = 2;
pub const MODEL_VERTEX_UNIFORM_BUFFER_COUNT: u32 = 3;
pub const MODEL_VERTEX_STORAGE_BUFFER_COUNT: u32 = 2;
pub const MODEL_DEFORMATION_STORAGE_SLOT: u32 = 0;
pub const MODEL_MORPH_STORAGE_SLOT: u32 = 1;

/// Vertex attribute locations consumed by `lantern_scene_vertex`.
pub const SCENE_POSITION_ATTRIBUTE: u32 = 0;
pub const SCENE_NORMAL_ATTRIBUTE: u32 = 1;
pub const SCENE_UV_ATTRIBUTE: u32 = 2;
pub const SCENE_COLOR_ATTRIBUTE: u32 = 3;
/// Per-instance static-scene attributes consumed by the instanced color and
/// shadow vertex variants. Matrices occupy four consecutive column locations.
pub const SCENE_INSTANCE_MODEL_ATTRIBUTE: u32 = 4;
pub const SCENE_INSTANCE_NORMAL_ATTRIBUTE: u32 = 8;

/// Additional vertex attributes in the animated-model pipeline.
pub const MODEL_TANGENT_ATTRIBUTE: u32 = 2;
pub const MODEL_UV0_ATTRIBUTE: u32 = 3;
pub const MODEL_UV1_ATTRIBUTE: u32 = 4;
pub const MODEL_COLOR_ATTRIBUTE: u32 = 5;
pub const MODEL_JOINTS_ATTRIBUTE: u32 = 6;
pub const MODEL_WEIGHTS_ATTRIBUTE: u32 = 7;

/// Fixed light-array capacities in [`GpuFrameUniform`].
///
/// Keeping the arrays bounded makes the uniform ABI portable and keeps one
/// frame block comfortably below SDL GPU's pushed-uniform limits.
pub const SCENE_MAX_POINT_LIGHTS: usize = 16;
pub const SCENE_MAX_SPOT_LIGHTS: usize = 8;

/// Native-shader column-major representation of a Lantern matrix.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuMatrix4 {
    pub columns: [[f32; 4]; 4],
}

impl GpuMatrix4 {
    pub const ZERO: Self = Self {
        columns: [[0.0; 4]; 4],
    };

    pub const IDENTITY: Self = Self {
        columns: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// Packs Lantern's row-major array as native shader matrix columns.
    pub const fn from_mat4(matrix: Mat4) -> Self {
        Self {
            columns: [
                [
                    matrix.m[0][0],
                    matrix.m[1][0],
                    matrix.m[2][0],
                    matrix.m[3][0],
                ],
                [
                    matrix.m[0][1],
                    matrix.m[1][1],
                    matrix.m[2][1],
                    matrix.m[3][1],
                ],
                [
                    matrix.m[0][2],
                    matrix.m[1][2],
                    matrix.m[2][2],
                    matrix.m[3][2],
                ],
                [
                    matrix.m[0][3],
                    matrix.m[1][3],
                    matrix.m[2][3],
                    matrix.m[3][3],
                ],
            ],
        }
    }

    /// Builds the inverse-transpose matrix used to transform surface normals.
    ///
    /// Singular transforms fall back to the model's upper-left matrix, matching
    /// the software renderer's finite fallback once the shader normalizes the
    /// transformed vector.
    pub fn normal_from_mat4(matrix: Mat4) -> Self {
        let [a, b, c] = [matrix.m[0][0], matrix.m[0][1], matrix.m[0][2]];
        let [d, e, f] = [matrix.m[1][0], matrix.m[1][1], matrix.m[1][2]];
        let [g, h, i] = [matrix.m[2][0], matrix.m[2][1], matrix.m[2][2]];
        let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        let normal = if determinant.abs() <= 0.000_001 {
            Mat4 {
                m: [
                    [a, b, c, 0.0],
                    [d, e, f, 0.0],
                    [g, h, i, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
            }
        } else {
            let inverse = determinant.recip();
            Mat4 {
                m: [
                    [
                        (e * i - f * h) * inverse,
                        (f * g - d * i) * inverse,
                        (d * h - e * g) * inverse,
                        0.0,
                    ],
                    [
                        (c * h - b * i) * inverse,
                        (a * i - c * g) * inverse,
                        (b * g - a * h) * inverse,
                        0.0,
                    ],
                    [
                        (b * f - c * e) * inverse,
                        (c * d - a * f) * inverse,
                        (a * e - b * d) * inverse,
                        0.0,
                    ],
                    [0.0, 0.0, 0.0, 1.0],
                ],
            }
        };
        Self::from_mat4(normal)
    }
}

impl Default for GpuMatrix4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl From<Mat4> for GpuMatrix4 {
    fn from(value: Mat4) -> Self {
        Self::from_mat4(value)
    }
}

/// Interleaved vertex consumed by the native indexed-mesh pipeline.
///
/// Configure one SDL GPU vertex buffer with `SCENE_VERTEX_STRIDE` and four
/// `FLOAT3`, `FLOAT3`, `FLOAT2`, and `FLOAT4` attributes at the exported
/// offsets below. Mesh indices are uploaded separately as `u32` values.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl From<Vertex> for GpuVertex {
    fn from(vertex: Vertex) -> Self {
        Self {
            position: [vertex.pos.x, vertex.pos.y, vertex.pos.z],
            normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
            uv: [vertex.uv.x, vertex.uv.y],
            color: color4(vertex.color, 1.0),
        }
    }
}

pub const SCENE_VERTEX_STRIDE: usize = size_of::<GpuVertex>();
pub const SCENE_POSITION_OFFSET: usize = offset_of!(GpuVertex, position);
pub const SCENE_NORMAL_OFFSET: usize = offset_of!(GpuVertex, normal);
pub const SCENE_UV_OFFSET: usize = offset_of!(GpuVertex, uv);
pub const SCENE_COLOR_OFFSET: usize = offset_of!(GpuVertex, color);

/// Per-instance static-scene data streamed by the native GPU backend.
///
/// The material remains in the normal per-draw uniform because an instanced
/// run requires one mesh/material pair. Transform-dependent state lives here
/// so non-uniform scales remain pixel-equivalent to individual draws.
/// Instanced runs require identical UV tiling and retain it in the ordinary
/// draw uniform.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuSceneInstance {
    pub model: GpuMatrix4,
    pub normal_matrix: GpuMatrix4,
}

impl GpuSceneInstance {
    pub fn new(transform: Mat4) -> Self {
        Self {
            model: transform.into(),
            normal_matrix: GpuMatrix4::normal_from_mat4(transform),
        }
    }
}

pub const SCENE_INSTANCE_STRIDE: usize = size_of::<GpuSceneInstance>();
pub const SCENE_INSTANCE_MODEL_OFFSET: usize = offset_of!(GpuSceneInstance, model);
pub const SCENE_INSTANCE_NORMAL_OFFSET: usize = offset_of!(GpuSceneInstance, normal_matrix);

/// Full authored vertex consumed by the native animated-model pipeline.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuModelVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv0: [f32; 2],
    pub uv1: [f32; 2],
    pub color: [f32; 4],
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

impl From<ModelVertex> for GpuModelVertex {
    fn from(vertex: ModelVertex) -> Self {
        Self {
            position: [vertex.position.x, vertex.position.y, vertex.position.z],
            normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
            tangent: vertex.tangent,
            uv0: [vertex.tex_coord_0.x, vertex.tex_coord_0.y],
            uv1: [vertex.tex_coord_1.x, vertex.tex_coord_1.y],
            color: vertex.color,
            joints: vertex.joints,
            weights: vertex.weights,
        }
    }
}

pub const MODEL_VERTEX_STRIDE: usize = size_of::<GpuModelVertex>();
pub const MODEL_POSITION_OFFSET: usize = offset_of!(GpuModelVertex, position);
pub const MODEL_NORMAL_OFFSET: usize = offset_of!(GpuModelVertex, normal);
pub const MODEL_TANGENT_OFFSET: usize = offset_of!(GpuModelVertex, tangent);
pub const MODEL_UV0_OFFSET: usize = offset_of!(GpuModelVertex, uv0);
pub const MODEL_UV1_OFFSET: usize = offset_of!(GpuModelVertex, uv1);
pub const MODEL_COLOR_OFFSET: usize = offset_of!(GpuModelVertex, color);
pub const MODEL_JOINTS_OFFSET: usize = offset_of!(GpuModelVertex, joints);
pub const MODEL_WEIGHTS_OFFSET: usize = offset_of!(GpuModelVertex, weights);

/// One target/vertex deformation record in target-major order.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuModelMorphDelta {
    pub position: [f32; 4],
    pub normal: [f32; 4],
    pub tangent: [f32; 4],
}

impl GpuModelMorphDelta {
    pub fn from_target_vertex(target: &MorphTargetAsset, vertex: usize) -> Self {
        fn delta(values: &[Vec3], vertex: usize) -> [f32; 4] {
            values
                .get(vertex)
                .map_or([0.0; 4], |value| [value.x, value.y, value.z, 0.0])
        }
        Self {
            position: delta(&target.position_deltas, vertex),
            normal: delta(&target.normal_deltas, vertex),
            tangent: delta(&target.tangent_deltas, vertex),
        }
    }
}

/// Per-primitive deformation metadata. Palette matrices occupy four `float4`
/// records each in storage buffer zero; packed morph weights follow them.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuModelDeformationUniform {
    /// Joint count, morph count, vertex count, and selected UV set.
    pub counts: [u32; 4],
    /// Morph-weight `float4` offset followed by reserved values.
    pub layout: [u32; 4],
}

impl GpuModelDeformationUniform {
    pub fn new(joints: usize, morphs: usize, vertices: usize, uv_set: u8) -> Result<Self, String> {
        let joints = u32::try_from(joints)
            .map_err(|_| "model skin palette exceeds native u32 limits".to_string())?;
        let morphs = u32::try_from(morphs)
            .map_err(|_| "model morph count exceeds native u32 limits".to_string())?;
        let vertices = u32::try_from(vertices)
            .map_err(|_| "model vertex count exceeds native u32 limits".to_string())?;
        Ok(Self {
            counts: [joints, morphs, vertices, u32::from(uv_set)],
            layout: [joints.saturating_mul(4), 0, 0, 0],
        })
    }
}

/// Directional-light std140 block: xyz direction + intensity, then RGB color
/// + enabled flag.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuDirectionalLight {
    pub direction_intensity: [f32; 4],
    pub color_enabled: [f32; 4],
}

impl GpuDirectionalLight {
    fn from_light(light: DirectionalLight) -> Self {
        Self {
            direction_intensity: vec3(light.direction.normalized(), light.intensity),
            color_enabled: color4(light.color, 1.0),
        }
    }
}

/// Hemisphere-light std140 block. Alpha components hold intensity and enabled.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuHemisphereLight {
    pub sky_color_intensity: [f32; 4],
    pub ground_color_enabled: [f32; 4],
}

impl GpuHemisphereLight {
    fn from_light(light: HemisphereLight) -> Self {
        Self {
            sky_color_intensity: color4(light.sky_color, light.intensity),
            ground_color_enabled: color4(light.ground_color, 1.0),
        }
    }
}

/// Fog std140 block. `range` stores start, end, and reciprocal range.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuFog {
    pub color_enabled: [f32; 4],
    pub range: [f32; 4],
}

impl GpuFog {
    fn from_fog(fog: Fog) -> Self {
        Self {
            color_enabled: color4(fog.color, 1.0),
            range: [fog.start, fog.end, (fog.end - fog.start).recip(), 0.0],
        }
    }
}

/// Point-light std140 block.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuPointLight {
    pub position_radius: [f32; 4],
    pub color_intensity: [f32; 4],
}

impl From<PointLight> for GpuPointLight {
    fn from(light: PointLight) -> Self {
        Self {
            position_radius: vec3(light.position, light.radius),
            color_intensity: color4(light.color, light.intensity),
        }
    }
}

/// Spotlight std140 block. Cone half-angles are packed as cosines so fragments
/// avoid per-light trigonometry.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuSpotLight {
    pub position_radius: [f32; 4],
    pub direction_inner_cos: [f32; 4],
    pub color_intensity: [f32; 4],
    pub outer_cos: [f32; 4],
}

impl From<SpotLight> for GpuSpotLight {
    fn from(light: SpotLight) -> Self {
        Self {
            position_radius: vec3(light.position, light.radius),
            direction_inner_cos: vec3(light.direction.normalized(), light.inner_angle.cos()),
            color_intensity: color4(light.color, light.intensity),
            outer_cos: [light.outer_angle.cos(), 0.0, 0.0, 0.0],
        }
    }
}

/// Frame-wide std140 data bound at [`SCENE_FRAME_UNIFORM_SLOT`] in both shader
/// stages.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuFrameUniform {
    pub view_projection: GpuMatrix4,
    /// xyz view position; w is one when the packet supplied a view position.
    pub view_position_enabled: [f32; 4],
    pub directional_light: GpuDirectionalLight,
    pub hemisphere_light: GpuHemisphereLight,
    pub fog: GpuFog,
    /// x point count, y spot count; remaining components are reserved.
    pub light_counts: [u32; 4],
    pub point_lights: [GpuPointLight; SCENE_MAX_POINT_LIGHTS],
    pub spot_lights: [GpuSpotLight; SCENE_MAX_SPOT_LIGHTS],
    pub shadow_view_projection: GpuMatrix4,
    /// Depth bias, normal bias, strength, and source mode.
    pub shadow_parameters: [f32; 4],
    /// Inverse map size in xy and selected spotlight index in z.
    pub shadow_map: [f32; 4],
    /// x is one when fragments must retain linear HDR output for post-process.
    pub post_parameters: [f32; 4],
}

impl Default for GpuFrameUniform {
    fn default() -> Self {
        Self {
            view_projection: GpuMatrix4::IDENTITY,
            view_position_enabled: [0.0; 4],
            directional_light: GpuDirectionalLight::default(),
            hemisphere_light: GpuHemisphereLight::default(),
            fog: GpuFog::default(),
            light_counts: [0; 4],
            point_lights: [GpuPointLight::default(); SCENE_MAX_POINT_LIGHTS],
            spot_lights: [GpuSpotLight::default(); SCENE_MAX_SPOT_LIGHTS],
            shadow_view_projection: GpuMatrix4::IDENTITY,
            shadow_parameters: [0.0; 4],
            shadow_map: [1.0, 1.0, 0.0, 0.0],
            post_parameters: [0.0; 4],
        }
    }
}

impl GpuFrameUniform {
    /// Packs the frame and rejects light counts that cannot fit the stable ABI.
    /// Light ordering is preserved exactly.
    pub fn from_scene_packet(packet: &ScenePacket) -> Result<Self, GpuShaderLayoutError> {
        let environment = packet.environment();
        if environment.point_lights.len() > SCENE_MAX_POINT_LIGHTS {
            return Err(GpuShaderLayoutError::TooManyPointLights {
                actual: environment.point_lights.len(),
                maximum: SCENE_MAX_POINT_LIGHTS,
            });
        }
        if environment.spot_lights.len() > SCENE_MAX_SPOT_LIGHTS {
            return Err(GpuShaderLayoutError::TooManySpotLights {
                actual: environment.spot_lights.len(),
                maximum: SCENE_MAX_SPOT_LIGHTS,
            });
        }

        let mut packed = Self {
            view_projection: packet.view_projection().into(),
            ..Self::default()
        };
        if let Some(position) = packet.view_position() {
            packed.view_position_enabled = vec3(position, 1.0);
        }
        if let Some(light) = environment.directional_light {
            packed.directional_light = GpuDirectionalLight::from_light(light);
        }
        if let Some(light) = environment.ambient_light {
            packed.hemisphere_light = GpuHemisphereLight::from_light(light);
        }
        if let Some(fog) = environment.fog {
            packed.fog = GpuFog::from_fog(fog);
        }
        packed.light_counts = [
            environment.point_lights.len() as u32,
            environment.spot_lights.len() as u32,
            0,
            0,
        ];
        for (target, light) in packed
            .point_lights
            .iter_mut()
            .zip(environment.point_lights.iter().copied())
        {
            *target = light.into();
        }
        for (target, light) in packed
            .spot_lights
            .iter_mut()
            .zip(environment.spot_lights.iter().copied())
        {
            *target = light.into();
        }
        if let Some(shadow) = packet.shadow() {
            let (mode, light_index) = match shadow.light {
                ShadowLight::Directional => (1.0, 0.0),
                ShadowLight::SpotLight(index) => (2.0, index as f32),
            };
            let inverse_resolution = (shadow.settings.resolution as f32).recip();
            packed.shadow_view_projection = shadow.light_view_projection.into();
            packed.shadow_parameters = [
                shadow.settings.depth_bias,
                shadow.settings.normal_bias,
                shadow.settings.strength,
                mode,
            ];
            packed.shadow_map = [inverse_resolution, inverse_resolution, light_index, 0.0];
        }
        packed.post_parameters[0] = if packet.post_process().is_some() {
            1.0
        } else {
            0.0
        };
        Ok(packed)
    }
}

impl TryFrom<&ScenePacket> for GpuFrameUniform {
    type Error = GpuShaderLayoutError;

    fn try_from(value: &ScenePacket) -> Result<Self, Self::Error> {
        Self::from_scene_packet(value)
    }
}

/// Light-camera uniform used by the handwritten depth-only pass.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuShadowFrameUniform {
    pub light_view_projection: GpuMatrix4,
}

impl GpuShadowFrameUniform {
    pub fn from_scene_packet(packet: &ScenePacket) -> Option<Self> {
        packet.shadow().map(|shadow| Self {
            light_view_projection: shadow.light_view_projection.into(),
        })
    }
}

/// Compact per-draw block shared by the shadow vertex and fragment stages.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuShadowDrawUniform {
    pub model: GpuMatrix4,
    /// Alpha cutoff, opacity/factor alpha, textured flag, and explicit-alpha
    /// flag. Model draws use the material's base-color factor alpha in `y`.
    pub alpha_parameters: [f32; 4],
    /// Composed U/V texture tiling followed by two reserved values.
    pub uv_scale_parameters: [f32; 4],
    /// Model-material flag and [`PbrAlphaMode`] code followed by reserved values.
    /// Static scene draws leave this block zeroed.
    pub model_parameters: [f32; 4],
}

impl GpuShadowDrawUniform {
    pub fn from_scene_draw(
        draw: &SceneDraw,
        material: &GraphicsMaterial,
        texture_has_alpha: bool,
    ) -> Self {
        let textured = material.texture.is_some();
        Self {
            model: draw.transform.into(),
            alpha_parameters: [
                material.alpha_cutoff,
                material.opacity,
                if textured { 1.0 } else { 0.0 },
                if textured && texture_has_alpha {
                    1.0
                } else {
                    0.0
                },
            ],
            uv_scale_parameters: [
                material.uv_scale.x * draw.uv_scale.x,
                material.uv_scale.y * draw.uv_scale.y,
                0.0,
                0.0,
            ],
            model_parameters: [0.0; 4],
        }
    }

    pub fn from_model_draw(
        draw: &SceneModelDraw,
        material: Option<&PbrMaterialAsset>,
        texture_has_alpha: bool,
    ) -> Self {
        let (alpha_cutoff, factor_alpha, alpha_mode) = model_alpha(material);
        let textured = draw.material_binding.base_color.is_some();
        Self {
            model: draw.transform.into(),
            alpha_parameters: [
                alpha_cutoff,
                factor_alpha,
                if textured { 1.0 } else { 0.0 },
                if textured && texture_has_alpha {
                    1.0
                } else {
                    0.0
                },
            ],
            uv_scale_parameters: [1.0, 1.0, 0.0, 0.0],
            model_parameters: [1.0, alpha_mode, 0.0, 0.0],
        }
    }
}

/// Per-draw std140 data bound at [`SCENE_DRAW_UNIFORM_SLOT`] in both stages.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuDrawUniform {
    pub model: GpuMatrix4,
    pub normal_matrix: GpuMatrix4,
    pub base_color: [f32; 4],
    /// RGB emissive color and emissive intensity in w.
    pub emissive_color_intensity: [f32; 4],
    /// Ambient, alpha cutoff, opacity, and specular strength.
    pub surface_parameters: [f32; 4],
    /// Roughness, base-color-textured flag, explicit-alpha flag, and metallic.
    pub roughness_texture_flags: [f32; 4],
    /// Normal, ORM, and emissive texture flags followed by one reserved value.
    pub material_texture_flags: [f32; 4],
    /// Normal scale, occlusion strength, and composed U/V texture tiling.
    pub pbr_factors: [f32; 4],
    /// Model-material flag and [`PbrAlphaMode`] code followed by reserved values.
    /// The first flag also tells the shared fragment shader that model color
    /// factors are already linear rather than authored `Color` sRGB values.
    pub model_parameters: [f32; 4],
}

impl Default for GpuDrawUniform {
    fn default() -> Self {
        Self {
            model: GpuMatrix4::IDENTITY,
            normal_matrix: GpuMatrix4::IDENTITY,
            base_color: [1.0; 4],
            emissive_color_intensity: [0.0; 4],
            surface_parameters: [0.24, 0.0, 1.0, 0.0],
            roughness_texture_flags: [0.75, 0.0, 0.0, 0.0],
            material_texture_flags: [0.0; 4],
            pbr_factors: [1.0, 1.0, 1.0, 1.0],
            model_parameters: [0.0; 4],
        }
    }
}

impl GpuDrawUniform {
    /// Packs a validated scene draw and its resolved material.
    ///
    /// `texture_has_alpha` must describe the resolved texture asset. Backends
    /// should pass false for an untextured material and bind a one-pixel white
    /// fallback texture because the shader interface always declares slot zero.
    pub fn from_scene_draw(
        draw: &SceneDraw,
        material: &GraphicsMaterial,
        texture_has_alpha: bool,
    ) -> Self {
        let textured = material.texture.is_some();
        Self {
            model: draw.transform.into(),
            normal_matrix: GpuMatrix4::normal_from_mat4(draw.transform),
            base_color: color4(material.albedo, 1.0),
            emissive_color_intensity: color4(material.emissive, material.emissive_intensity),
            surface_parameters: [
                material.ambient,
                material.alpha_cutoff,
                material.opacity,
                material.specular,
            ],
            roughness_texture_flags: [
                material.roughness,
                if textured { 1.0 } else { 0.0 },
                if textured && texture_has_alpha {
                    1.0
                } else {
                    0.0
                },
                material.metallic,
            ],
            material_texture_flags: [
                if material.normal_texture.is_some() {
                    1.0
                } else {
                    0.0
                },
                if material.orm_texture.is_some() {
                    1.0
                } else {
                    0.0
                },
                if material.emissive_texture.is_some() {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
            pbr_factors: [
                material.normal_scale,
                material.occlusion_strength,
                material.uv_scale.x * draw.uv_scale.x,
                material.uv_scale.y * draw.uv_scale.y,
            ],
            model_parameters: [0.0; 4],
        }
    }

    /// Packs one renderer-neutral metallic-roughness model material.
    pub fn from_model_draw(
        draw: &SceneModelDraw,
        material: Option<&PbrMaterialAsset>,
        texture_has_alpha: bool,
    ) -> Self {
        let fallback = PbrMaterialAsset::default();
        let material = material.unwrap_or(&fallback);
        let textured = draw.material_binding.base_color.is_some();
        let (alpha_cutoff, _factor_alpha, alpha_mode) = model_alpha(Some(material));
        let has_metallic_roughness = draw.material_binding.metallic_roughness.is_some();
        let has_occlusion = draw.material_binding.occlusion.is_some();
        Self {
            model: draw.transform.into(),
            normal_matrix: GpuMatrix4::normal_from_mat4(draw.transform),
            base_color: material.base_color_factor,
            emissive_color_intensity: [
                material.emissive_factor.x,
                material.emissive_factor.y,
                material.emissive_factor.z,
                material.emissive_strength,
            ],
            // Model factor alpha lives in `base_color[3]` and is composed with
            // vertex/texture alpha in the shader. Keep legacy opacity neutral.
            surface_parameters: [0.24, alpha_cutoff, 1.0, 1.0],
            roughness_texture_flags: [
                material.roughness_factor,
                if textured { 1.0 } else { 0.0 },
                if textured && texture_has_alpha {
                    1.0
                } else {
                    0.0
                },
                material.metallic_factor,
            ],
            material_texture_flags: [
                if draw.material_binding.normal.is_some() {
                    1.0
                } else {
                    0.0
                },
                if has_metallic_roughness || has_occlusion {
                    1.0
                } else {
                    0.0
                },
                if draw.material_binding.emissive.is_some() {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
            pbr_factors: [
                material.normal_scale,
                if has_occlusion {
                    material.occlusion_strength
                } else {
                    0.0
                },
                1.0,
                1.0,
            ],
            model_parameters: [1.0, alpha_mode, 0.0, 0.0],
        }
    }
}

fn model_alpha(material: Option<&PbrMaterialAsset>) -> (f32, f32, f32) {
    let Some(material) = material else {
        return (0.0, 1.0, 0.0);
    };
    match material.alpha_mode {
        PbrAlphaMode::Opaque => (0.0, material.base_color_factor[3], 0.0),
        PbrAlphaMode::Mask { cutoff } => (cutoff, material.base_color_factor[3], 1.0),
        PbrAlphaMode::Blend => (0.0, material.base_color_factor[3], 2.0),
    }
}

/// A packet cannot be represented by the shader's fixed uniform arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuShaderLayoutError {
    TooManyPointLights { actual: usize, maximum: usize },
    TooManySpotLights { actual: usize, maximum: usize },
}

impl fmt::Display for GpuShaderLayoutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyPointLights { actual, maximum } => write!(
                formatter,
                "scene has {actual} point lights; native shader supports at most {maximum}"
            ),
            Self::TooManySpotLights { actual, maximum } => write!(
                formatter,
                "scene has {actual} spotlights; native shader supports at most {maximum}"
            ),
        }
    }
}

impl Error for GpuShaderLayoutError {}

fn vec3(value: Vec3, w: f32) -> [f32; 4] {
    [value.x, value.y, value.z, w]
}

fn color4(value: Color, alpha: f32) -> [f32; 4] {
    const SCALE: f32 = 1.0 / 255.0;
    [
        f32::from(value.r()) * SCALE,
        f32::from(value.g()) * SCALE,
        f32::from(value.b()) * SCALE,
        alpha,
    ]
}

#[cfg(test)]
mod tests {
    use std::mem::{align_of, offset_of, size_of};

    use crate::{
        Color, Fog, GraphicsMaterial, GraphicsResources, HemisphereLight, Mat4, ModelAsset,
        ModelGraphicsBindings, ModelMeshAsset, ModelNodeAsset, ModelPose, ModelPrimitiveAsset,
        ModelVertex, MorphTargetAsset, PbrAlphaMode, PbrMaterialAsset, PointLight, SceneEncoder,
        ScenePostProcess, SceneShadow, ShadowLight, ShadowMapSettings, SpotLight, Vec2, Vec3,
        Vertex,
    };

    use super::{
        GpuDirectionalLight, GpuDrawUniform, GpuFog, GpuFrameUniform, GpuHemisphereLight,
        GpuMatrix4, GpuModelDeformationUniform, GpuModelMorphDelta, GpuModelVertex, GpuPointLight,
        GpuSceneInstance, GpuShaderLayoutError, GpuShadowDrawUniform, GpuShadowFrameUniform,
        GpuSpotLight, GpuVertex, MODEL_COLOR_OFFSET, MODEL_FRAGMENT_SPIRV, MODEL_JOINTS_OFFSET,
        MODEL_METAL_SOURCE, MODEL_NORMAL_OFFSET, MODEL_POSITION_OFFSET,
        MODEL_SHADOW_FRAGMENT_SPIRV, MODEL_SHADOW_VERTEX_SPIRV, MODEL_TANGENT_OFFSET,
        MODEL_UV0_OFFSET, MODEL_UV1_OFFSET, MODEL_VERTEX_SPIRV, MODEL_VERTEX_STORAGE_BUFFER_COUNT,
        MODEL_VERTEX_STRIDE, MODEL_VERTEX_UNIFORM_BUFFER_COUNT, MODEL_WEIGHTS_OFFSET,
        SCENE_BASE_COLOR_SAMPLER_SLOT, SCENE_BASE_COLOR_TEXTURE_SLOT, SCENE_COLOR_OFFSET,
        SCENE_EMISSIVE_SAMPLER_SLOT, SCENE_EMISSIVE_TEXTURE_SLOT, SCENE_FRAGMENT_SAMPLER_COUNT,
        SCENE_FRAGMENT_SPIRV, SCENE_INSTANCE_MODEL_OFFSET, SCENE_INSTANCE_NORMAL_OFFSET,
        SCENE_INSTANCE_STRIDE, SCENE_INSTANCED_VERTEX_SPIRV, SCENE_MAX_POINT_LIGHTS,
        SCENE_MAX_SPOT_LIGHTS, SCENE_METAL_SOURCE, SCENE_NORMAL_OFFSET, SCENE_NORMAL_SAMPLER_SLOT,
        SCENE_NORMAL_TEXTURE_SLOT, SCENE_ORM_SAMPLER_SLOT, SCENE_ORM_TEXTURE_SLOT,
        SCENE_POSITION_OFFSET, SCENE_SHADOW_FRAGMENT_SAMPLER_COUNT, SCENE_SHADOW_FRAGMENT_SPIRV,
        SCENE_SHADOW_SAMPLER_SLOT, SCENE_SHADOW_TEXTURE_SLOT, SCENE_UV_OFFSET, SCENE_VERTEX_SPIRV,
        SCENE_VERTEX_STRIDE, SHADOW_FRAGMENT_SPIRV, SHADOW_INSTANCED_VERTEX_SPIRV,
        SHADOW_METAL_SOURCE, SHADOW_VERTEX_SPIRV, model_alpha,
    };

    #[test]
    fn vertex_layout_is_stable() {
        assert_eq!(align_of::<GpuVertex>(), 4);
        assert_eq!(size_of::<GpuVertex>(), 48);
        assert_eq!(SCENE_VERTEX_STRIDE, 48);
        assert_eq!(SCENE_POSITION_OFFSET, 0);
        assert_eq!(SCENE_NORMAL_OFFSET, 12);
        assert_eq!(SCENE_UV_OFFSET, 24);
        assert_eq!(SCENE_COLOR_OFFSET, 32);
    }

    #[test]
    fn static_instance_layout_is_stable() {
        assert_eq!(align_of::<GpuSceneInstance>(), 16);
        assert_eq!(size_of::<GpuSceneInstance>(), 128);
        assert_eq!(SCENE_INSTANCE_STRIDE, 128);
        assert_eq!(SCENE_INSTANCE_MODEL_OFFSET, 0);
        assert_eq!(SCENE_INSTANCE_NORMAL_OFFSET, 64);
    }

    #[test]
    fn animated_model_layout_matches_handwritten_metal_abi() {
        assert_eq!(align_of::<GpuModelVertex>(), 4);
        assert_eq!(size_of::<GpuModelVertex>(), 96);
        assert_eq!(MODEL_VERTEX_STRIDE, 96);
        assert_eq!(MODEL_POSITION_OFFSET, 0);
        assert_eq!(MODEL_NORMAL_OFFSET, 12);
        assert_eq!(MODEL_TANGENT_OFFSET, 24);
        assert_eq!(MODEL_UV0_OFFSET, 40);
        assert_eq!(MODEL_UV1_OFFSET, 48);
        assert_eq!(MODEL_COLOR_OFFSET, 56);
        assert_eq!(MODEL_JOINTS_OFFSET, 72);
        assert_eq!(MODEL_WEIGHTS_OFFSET, 80);
        assert_eq!(align_of::<GpuModelMorphDelta>(), 16);
        assert_eq!(size_of::<GpuModelMorphDelta>(), 48);
        assert_eq!(align_of::<GpuModelDeformationUniform>(), 16);
        assert_eq!(size_of::<GpuModelDeformationUniform>(), 32);
        assert_eq!(MODEL_VERTEX_UNIFORM_BUFFER_COUNT, 3);
        assert_eq!(MODEL_VERTEX_STORAGE_BUFFER_COUNT, 2);

        let source = std::str::from_utf8(MODEL_METAL_SOURCE).expect("model Metal source is UTF-8");
        assert!(source.contains("lantern_model_vertex"));
        assert!(source.contains("lantern_model_shadow_vertex"));
        assert!(source.contains("target * vertex_count + vertex_id"));
        assert!(source.contains("influence < 4"));
        assert!(source.contains("skin *= 1.0 / valid_weight_sum"));
        assert!(source.contains("lantern_model_transform_normal"));
        assert!(source.contains("cofactor_x * normal.x"));
        assert!(source.contains("cofactor_y * normal.y"));
        assert!(source.contains("cofactor_z * normal.z"));
        assert!(source.contains("model_direction * deformed.tangent"));
        assert!(source.contains("lantern_model_orientation_sign(model_direction)"));
        assert!(source.contains("output.vertex_alpha = input.color.a"));
        assert!(source.contains("[[buffer(3)]]"));
        assert!(source.contains("[[buffer(4)]]"));
        assert!(!source.to_ascii_lowercase().contains("wgsl"));
    }

    #[test]
    fn native_scene_spirv_pack_has_valid_headers() {
        for binary in [
            SCENE_VERTEX_SPIRV,
            SCENE_INSTANCED_VERTEX_SPIRV,
            SCENE_FRAGMENT_SPIRV,
            SCENE_SHADOW_FRAGMENT_SPIRV,
            SHADOW_VERTEX_SPIRV,
            SHADOW_INSTANCED_VERTEX_SPIRV,
            SHADOW_FRAGMENT_SPIRV,
            MODEL_VERTEX_SPIRV,
            MODEL_SHADOW_VERTEX_SPIRV,
            MODEL_FRAGMENT_SPIRV,
            MODEL_SHADOW_FRAGMENT_SPIRV,
        ] {
            assert_eq!(&binary[..4], &[0x03, 0x02, 0x23, 0x07]);
            assert_eq!(binary.len() % 4, 0);
        }
    }

    #[test]
    fn metal_scene_pack_declares_instanced_color_and_shadow_entries() {
        let scene = std::str::from_utf8(SCENE_METAL_SOURCE).expect("scene Metal source is UTF-8");
        assert!(scene.contains("lantern_scene_instanced_vertex"));
        assert!(scene.contains("[[attribute(11)]]"));
        let shadow =
            std::str::from_utf8(SHADOW_METAL_SOURCE).expect("shadow Metal source is UTF-8");
        assert!(shadow.contains("lantern_shadow_instanced_vertex"));
        assert!(shadow.contains("[[attribute(7)]]"));
    }

    #[test]
    fn model_morph_records_zero_fill_unauthored_channels() {
        let target = MorphTargetAsset {
            position_deltas: vec![Vec3::new(1.0, 2.0, 3.0)],
            tangent_deltas: vec![Vec3::new(4.0, 5.0, 6.0)],
            ..MorphTargetAsset::default()
        };
        let delta = GpuModelMorphDelta::from_target_vertex(&target, 0);
        assert_eq!(delta.position, [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(delta.normal, [0.0; 4]);
        assert_eq!(delta.tangent, [4.0, 5.0, 6.0, 0.0]);

        let deformation = GpuModelDeformationUniform::new(3, 5, 17, 1).unwrap();
        assert_eq!(deformation.counts, [3, 5, 17, 1]);
        assert_eq!(deformation.layout[0], 12);
    }

    #[test]
    fn material_and_shadow_sampler_slots_are_contiguous() {
        assert_eq!(
            [
                SCENE_BASE_COLOR_TEXTURE_SLOT,
                SCENE_NORMAL_TEXTURE_SLOT,
                SCENE_ORM_TEXTURE_SLOT,
                SCENE_EMISSIVE_TEXTURE_SLOT,
                SCENE_SHADOW_TEXTURE_SLOT,
            ],
            [0, 1, 2, 3, 4]
        );
        assert_eq!(
            [
                SCENE_BASE_COLOR_SAMPLER_SLOT,
                SCENE_NORMAL_SAMPLER_SLOT,
                SCENE_ORM_SAMPLER_SLOT,
                SCENE_EMISSIVE_SAMPLER_SLOT,
                SCENE_SHADOW_SAMPLER_SLOT,
            ],
            [0, 1, 2, 3, 4]
        );
        assert_eq!(SCENE_FRAGMENT_SAMPLER_COUNT, 4);
        assert_eq!(SCENE_SHADOW_FRAGMENT_SAMPLER_COUNT, 5);
    }

    #[test]
    fn uniform_layouts_match_metal_std140_declarations() {
        assert_eq!(
            (align_of::<GpuMatrix4>(), size_of::<GpuMatrix4>()),
            (16, 64)
        );
        assert_eq!(
            (
                align_of::<GpuDirectionalLight>(),
                size_of::<GpuDirectionalLight>()
            ),
            (16, 32)
        );
        assert_eq!(size_of::<GpuHemisphereLight>(), 32);
        assert_eq!(size_of::<GpuFog>(), 32);
        assert_eq!(size_of::<GpuPointLight>(), 32);
        assert_eq!(size_of::<GpuSpotLight>(), 64);

        assert_eq!(align_of::<GpuFrameUniform>(), 16);
        assert_eq!(size_of::<GpuFrameUniform>(), 1_328);
        assert_eq!(offset_of!(GpuFrameUniform, view_projection), 0);
        assert_eq!(offset_of!(GpuFrameUniform, view_position_enabled), 64);
        assert_eq!(offset_of!(GpuFrameUniform, directional_light), 80);
        assert_eq!(offset_of!(GpuFrameUniform, hemisphere_light), 112);
        assert_eq!(offset_of!(GpuFrameUniform, fog), 144);
        assert_eq!(offset_of!(GpuFrameUniform, light_counts), 176);
        assert_eq!(offset_of!(GpuFrameUniform, point_lights), 192);
        assert_eq!(offset_of!(GpuFrameUniform, spot_lights), 704);
        assert_eq!(offset_of!(GpuFrameUniform, shadow_view_projection), 1_216);
        assert_eq!(offset_of!(GpuFrameUniform, shadow_parameters), 1_280);
        assert_eq!(offset_of!(GpuFrameUniform, shadow_map), 1_296);
        assert_eq!(offset_of!(GpuFrameUniform, post_parameters), 1_312);

        assert_eq!(align_of::<GpuShadowFrameUniform>(), 16);
        assert_eq!(size_of::<GpuShadowFrameUniform>(), 64);
        assert_eq!(align_of::<GpuShadowDrawUniform>(), 16);
        assert_eq!(size_of::<GpuShadowDrawUniform>(), 112);
        assert_eq!(offset_of!(GpuShadowDrawUniform, model), 0);
        assert_eq!(offset_of!(GpuShadowDrawUniform, alpha_parameters), 64);
        assert_eq!(offset_of!(GpuShadowDrawUniform, uv_scale_parameters), 80);
        assert_eq!(offset_of!(GpuShadowDrawUniform, model_parameters), 96);

        assert_eq!(align_of::<GpuDrawUniform>(), 16);
        assert_eq!(size_of::<GpuDrawUniform>(), 240);
        assert_eq!(offset_of!(GpuDrawUniform, model), 0);
        assert_eq!(offset_of!(GpuDrawUniform, normal_matrix), 64);
        assert_eq!(offset_of!(GpuDrawUniform, base_color), 128);
        assert_eq!(offset_of!(GpuDrawUniform, emissive_color_intensity), 144);
        assert_eq!(offset_of!(GpuDrawUniform, surface_parameters), 160);
        assert_eq!(offset_of!(GpuDrawUniform, roughness_texture_flags), 176);
        assert_eq!(offset_of!(GpuDrawUniform, material_texture_flags), 192);
        assert_eq!(offset_of!(GpuDrawUniform, pbr_factors), 208);
        assert_eq!(offset_of!(GpuDrawUniform, model_parameters), 224);
        assert_eq!(
            GpuDrawUniform::default().roughness_texture_flags,
            [0.75, 0.0, 0.0, 0.0]
        );
        assert_eq!(GpuDrawUniform::default().material_texture_flags, [0.0; 4]);
        assert_eq!(GpuDrawUniform::default().pbr_factors, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(GpuDrawUniform::default().model_parameters, [0.0; 4]);
        assert!(size_of::<GpuFrameUniform>() < 4_096);
    }

    #[test]
    fn matrix_packing_preserves_lantern_multiplication() {
        let matrix = Mat4::translation(Vec3::new(4.0, -2.0, 7.0))
            * Mat4::rotation_y(0.6)
            * Mat4::scale(Vec3::new(2.0, 3.0, 0.5));
        let point = Vec3::new(0.25, -1.0, 2.0);
        let expected = matrix.transform_point(point);
        let packed = GpuMatrix4::from_mat4(matrix);
        let actual = multiply_columns(packed, [point.x, point.y, point.z, 1.0]);
        assert_array_near(actual, expected);
    }

    #[test]
    fn normal_matrix_matches_software_under_non_uniform_scale() {
        let transform = Mat4::rotation_y(0.7) * Mat4::scale(Vec3::new(3.0, 0.5, 2.0));
        let normal = Vec3::new(-1.0, 1.0, 0.0).normalized();
        let expected = transform.transform_normal(normal);
        let packed = GpuMatrix4::normal_from_mat4(transform);
        let vector = multiply_columns(packed, [normal.x, normal.y, normal.z, 0.0]);
        let actual = Vec3::new(vector[0], vector[1], vector[2]).normalized();
        assert!((actual - expected).len() < 0.0001);
    }

    #[test]
    fn vertex_and_draw_pack_engine_values() {
        let vertex = GpuVertex::from(Vertex::with_normal_uv(
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::Y,
            Vec2::new(0.25, 0.75),
            Color::rgb(64, 128, 255),
        ));
        assert_eq!(vertex.position, [1.0, 2.0, 3.0]);
        assert_eq!(vertex.normal, [0.0, 1.0, 0.0]);
        assert_eq!(vertex.uv, [0.25, 0.75]);
        assert!((vertex.color[0] - 64.0 / 255.0).abs() < 0.0001);
        assert_eq!(vertex.color[3], 1.0);

        let mut resources = GraphicsResources::new();
        let texture = resources
            .insert_texture(crate::TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let normal_texture = resources
            .insert_texture(crate::TextureAsset::solid(1, 1, Color::rgb(128, 128, 255)))
            .unwrap();
        let orm_texture = resources
            .insert_texture(crate::TextureAsset::solid(1, 1, Color::rgb(255, 128, 64)))
            .unwrap();
        let emissive_texture = resources
            .insert_texture(crate::TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let material = GraphicsMaterial {
            albedo: Color::rgb(200, 100, 50),
            texture: Some(texture),
            normal_texture: Some(normal_texture),
            orm_texture: Some(orm_texture),
            emissive_texture: Some(emissive_texture),
            ambient: 0.3,
            emissive: Color::rgb(12, 24, 48),
            emissive_intensity: 2.0,
            alpha_cutoff: 0.4,
            opacity: 0.8,
            specular: 0.7,
            roughness: 0.2,
            metallic: 0.6,
            normal_scale: 0.8,
            occlusion_strength: 0.4,
            uv_scale: crate::Vec2::new(2.0, 3.0),
            ..GraphicsMaterial::default()
        };
        let mesh = resources
            .insert_mesh(crate::Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let material_handle = resources.insert_material(material.clone()).unwrap();
        let mut encoder = SceneEncoder::new(&resources);
        encoder.draw_tiled(
            mesh,
            material_handle,
            Mat4::translation(Vec3::new(2.0, 0.0, 0.0)),
            crate::Vec2::new(4.0, 5.0),
        );
        let packet = encoder.finish().unwrap();
        let packed = GpuDrawUniform::from_scene_draw(&packet.draws()[0], &material, true);
        let shadow_packed =
            GpuShadowDrawUniform::from_scene_draw(&packet.draws()[0], &material, true);
        assert_eq!(packed.surface_parameters, [0.3, 0.4, 0.8, 0.7]);
        assert_eq!(packed.roughness_texture_flags, [0.2, 1.0, 1.0, 0.6]);
        assert_eq!(packed.material_texture_flags, [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(packed.pbr_factors, [0.8, 0.4, 8.0, 15.0]);
        assert_eq!(packed.model_parameters, [0.0; 4]);
        assert_eq!(shadow_packed.uv_scale_parameters, [8.0, 15.0, 0.0, 0.0]);
        assert_eq!(shadow_packed.model_parameters, [0.0; 4]);
        assert_eq!(packed.emissive_color_intensity[3], 2.0);
    }

    #[test]
    fn model_alpha_modes_pack_factor_alpha_separately_from_mode() {
        let mut material = PbrMaterialAsset {
            base_color_factor: [0.25, 0.5, 0.75, 0.35],
            ..PbrMaterialAsset::default()
        };

        material.alpha_mode = PbrAlphaMode::Opaque;
        assert_eq!(model_alpha(Some(&material)), (0.0, 0.35, 0.0));
        material.alpha_mode = PbrAlphaMode::Mask { cutoff: 0.42 };
        assert_eq!(model_alpha(Some(&material)), (0.42, 0.35, 1.0));
        material.alpha_mode = PbrAlphaMode::Blend;
        assert_eq!(model_alpha(Some(&material)), (0.0, 0.35, 2.0));
        assert_eq!(model_alpha(None), (0.0, 1.0, 0.0));
    }

    #[test]
    fn model_draw_uniforms_preserve_mask_factor_for_color_and_shadow() {
        let mut vertices = vec![
            ModelVertex::new(Vec3::ZERO, Vec3::Z, Vec2::new(0.0, 0.0)),
            ModelVertex::new(Vec3::X, Vec3::Z, Vec2::new(1.0, 0.0)),
            ModelVertex::new(Vec3::Y, Vec3::Z, Vec2::new(0.0, 1.0)),
        ];
        vertices[0].color[3] = 0.4;
        assert_eq!(GpuModelVertex::from(vertices[0]).color[3], 0.4);
        let model_asset = ModelAsset {
            nodes: vec![ModelNodeAsset {
                mesh: Some(0),
                ..ModelNodeAsset::default()
            }],
            meshes: vec![ModelMeshAsset {
                primitives: vec![ModelPrimitiveAsset {
                    vertices,
                    indices: vec![0, 1, 2],
                    material: Some(0),
                    ..ModelPrimitiveAsset::default()
                }],
                ..ModelMeshAsset::default()
            }],
            materials: vec![PbrMaterialAsset {
                base_color_factor: [0.25, 0.5, 0.75, 0.35],
                alpha_mode: PbrAlphaMode::Mask { cutoff: 0.42 },
                ..PbrMaterialAsset::default()
            }],
            ..ModelAsset::default()
        };
        let mut resources = GraphicsResources::new();
        let model = resources.insert_model(model_asset).unwrap();
        let bindings =
            ModelGraphicsBindings::resolve(resources.model(model).unwrap(), &resources, |_| None)
                .unwrap();
        let pose = ModelPose::from_bind_pose(resources.model(model).unwrap());
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .draw_model(model, &bindings, &pose, Mat4::IDENTITY)
            .unwrap();
        let packet = encoder.finish().unwrap();
        let draw = &packet.model_draws()[0];
        let material = &resources.model(model).unwrap().materials[0];

        let color = GpuDrawUniform::from_model_draw(draw, Some(material), false);
        let shadow = GpuShadowDrawUniform::from_model_draw(draw, Some(material), false);
        assert_eq!(color.base_color[3], 0.35);
        assert_eq!(color.surface_parameters[1..3], [0.42, 1.0]);
        assert_eq!(color.model_parameters, [1.0, 1.0, 0.0, 0.0]);
        assert_eq!(shadow.alpha_parameters, [0.42, 0.35, 0.0, 0.0]);
        assert_eq!(shadow.model_parameters, [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn frame_packing_preserves_light_order_and_features() {
        let resources = GraphicsResources::new();
        let point_lights = [
            PointLight {
                position: Vec3::new(1.0, 2.0, 3.0),
                color: Color::rgb(255, 64, 32),
                intensity: 2.0,
                radius: 10.0,
            },
            PointLight {
                position: Vec3::new(4.0, 5.0, 6.0),
                color: Color::WHITE,
                intensity: 0.5,
                radius: 3.0,
            },
        ];
        let spot_lights = [SpotLight {
            position: Vec3::new(7.0, 8.0, 9.0),
            direction: Vec3::new(0.0, -2.0, 0.0),
            color: Color::rgb(10, 20, 30),
            intensity: 4.0,
            radius: 12.0,
            inner_angle: 0.2,
            outer_angle: 0.5,
        }];
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_view(Mat4::IDENTITY, Some(Vec3::new(3.0, 4.0, 5.0)))
            .set_ambient_light(Some(HemisphereLight {
                sky_color: Color::rgb(40, 80, 120),
                ground_color: Color::rgb(20, 10, 5),
                intensity: 0.6,
            }))
            .set_fog(Some(Fog {
                color: Color::rgb(90, 100, 110),
                start: 10.0,
                end: 50.0,
            }))
            .set_point_lights(&point_lights)
            .set_spot_lights(&spot_lights);
        let packet = encoder.finish().unwrap();
        let packed = GpuFrameUniform::from_scene_packet(&packet).unwrap();
        assert_eq!(packed.light_counts, [2, 1, 0, 0]);
        assert_eq!(packed.view_position_enabled, [3.0, 4.0, 5.0, 1.0]);
        assert_eq!(
            packed.point_lights[0].position_radius,
            [1.0, 2.0, 3.0, 10.0]
        );
        assert_eq!(packed.point_lights[1].position_radius, [4.0, 5.0, 6.0, 3.0]);
        assert_eq!(
            packed.spot_lights[0].direction_inner_cos[0..3],
            [0.0, -1.0, 0.0]
        );
        assert!((packed.fog.range[2] - 0.025).abs() < 0.0001);
        assert_eq!(packed.shadow_parameters, [0.0; 4]);
        assert_eq!(packed.post_parameters, [0.0; 4]);

        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_post_process(Some(ScenePostProcess::default()));
        let packet = encoder.finish().unwrap();
        assert_eq!(
            GpuFrameUniform::from_scene_packet(&packet)
                .unwrap()
                .post_parameters,
            [1.0, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn frame_and_depth_pass_pack_the_same_shadow_camera() {
        let resources = GraphicsResources::new();
        let spotlight = SpotLight {
            position: Vec3::new(1.0, 4.0, 2.0),
            direction: Vec3::new(0.0, -1.0, 0.0),
            color: Color::WHITE,
            intensity: 3.0,
            radius: 20.0,
            inner_angle: 0.25,
            outer_angle: 0.5,
        };
        let light_view_projection = Mat4::perspective(1.0, 1.0, 0.1, 20.0)
            * Mat4::look_at(
                spotlight.position,
                spotlight.position + spotlight.direction,
                Vec3::Z,
            );
        let shadow = SceneShadow::new(
            ShadowLight::SpotLight(0),
            light_view_projection,
            ShadowMapSettings {
                resolution: 2_048,
                depth_bias: 0.002,
                normal_bias: 0.004,
                strength: 0.7,
            },
        );
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_spot_lights(&[spotlight])
            .set_shadow(Some(shadow));
        let packet = encoder.finish().unwrap();
        let frame = GpuFrameUniform::from_scene_packet(&packet).unwrap();
        let depth = GpuShadowFrameUniform::from_scene_packet(&packet).unwrap();
        assert_eq!(frame.shadow_view_projection, depth.light_view_projection);
        assert_eq!(frame.shadow_parameters, [0.002, 0.004, 0.7, 2.0]);
        assert_eq!(frame.shadow_map, [1.0 / 2_048.0, 1.0 / 2_048.0, 0.0, 0.0]);
    }

    #[test]
    fn frame_packing_rejects_over_capacity_light_arrays() {
        let resources = GraphicsResources::new();
        let point = PointLight {
            position: Vec3::ZERO,
            color: Color::WHITE,
            intensity: 1.0,
            radius: 1.0,
        };
        let points = vec![point; SCENE_MAX_POINT_LIGHTS + 1];
        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_point_lights(&points);
        let packet = encoder.finish().unwrap();
        assert_eq!(
            GpuFrameUniform::from_scene_packet(&packet),
            Err(GpuShaderLayoutError::TooManyPointLights {
                actual: SCENE_MAX_POINT_LIGHTS + 1,
                maximum: SCENE_MAX_POINT_LIGHTS,
            })
        );

        let spot = SpotLight {
            position: Vec3::ZERO,
            direction: Vec3::Z,
            color: Color::WHITE,
            intensity: 1.0,
            radius: 1.0,
            inner_angle: 0.1,
            outer_angle: 0.2,
        };
        let spots = vec![spot; SCENE_MAX_SPOT_LIGHTS + 1];
        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_spot_lights(&spots);
        let packet = encoder.finish().unwrap();
        assert_eq!(
            GpuFrameUniform::from_scene_packet(&packet),
            Err(GpuShaderLayoutError::TooManySpotLights {
                actual: SCENE_MAX_SPOT_LIGHTS + 1,
                maximum: SCENE_MAX_SPOT_LIGHTS,
            })
        );
    }

    #[test]
    fn shader_source_carries_the_same_abi_and_required_features() {
        let source = std::str::from_utf8(SCENE_METAL_SOURCE).unwrap();
        for declaration in [
            "#define LANTERN_MAX_POINT_LIGHTS 16",
            "#define LANTERN_MAX_SPOT_LIGHTS 8",
            "struct LanternFrameUniform",
            "struct LanternDrawUniform",
            "[[attribute(0)]]",
            "[[attribute(3)]]",
            "[[buffer(0)]]",
            "[[buffer(1)]]",
            "[[texture(0)]]",
            "[[sampler(0)]]",
            "lantern_scene_vertex",
            "lantern_scene_fragment",
            "lantern_scene_shadow_fragment",
            "discard_fragment",
            "[[texture(1)]]",
            "[[sampler(1)]]",
            "[[texture(2)]]",
            "[[texture(3)]]",
            "[[texture(4)]]",
            "lantern_srgb_to_linear",
            "lantern_linear_to_srgb",
            "lantern_tangent_space_normal",
            "lantern_resolve_alpha",
            "composed_alpha = clamp(draw.base_color.a",
            "* clamp(vertex_alpha, 0.0, 1.0)",
            "draw.model_parameters.y",
            "lantern_direct_brdf",
            "lantern_ggx_distribution",
            "lantern_smith_visibility",
            "lantern_fresnel_schlick",
            "(1.0 - fresnel) * (1.0 - metallic)",
            "orm_sample.r",
            "orm_sample.g",
            "orm_sample.b",
            "dfdx",
            "dfdy",
            "sample_compare",
        ] {
            assert!(source.contains(declaration), "missing {declaration}");
        }
        assert!(
            source.contains("0.5 * (clip_position.z + clip_position.w)"),
            "shader must remap Lantern -w..w clip depth to SDL GPU 0..w"
        );
        assert!(
            source.contains("output.uv = input.uv * draw.pbr_factors.zw;"),
            "shader must apply UV tiling without flipping Lantern coordinates"
        );
    }

    #[test]
    fn shadow_shader_carries_depth_and_alpha_cutout_abi() {
        let source = std::str::from_utf8(SHADOW_METAL_SOURCE).unwrap();
        for declaration in [
            "struct LanternShadowFrameUniform",
            "struct LanternShadowDrawUniform",
            "lantern_shadow_vertex",
            "lantern_shadow_fragment",
            "[[attribute(0)]]",
            "[[attribute(2)]]",
            "[[buffer(0)]]",
            "[[buffer(1)]]",
            "[[texture(0)]]",
            "discard_fragment",
            "composed_alpha = clamp(draw.alpha_parameters.y",
            "* clamp(input.vertex_alpha, 0.0, 1.0)",
            "draw.model_parameters.y",
        ] {
            assert!(source.contains(declaration), "missing {declaration}");
        }
        assert!(source.contains("0.5 * (clip_position.z + clip_position.w)"));
        assert!(source.contains("output.uv = input.uv * draw.uv_scale_parameters.xy;"));
    }

    #[test]
    fn upload_types_are_send_sync_and_static() {
        fn assert_upload<T: Copy + Send + Sync + 'static>() {}
        assert_upload::<GpuVertex>();
        assert_upload::<GpuFrameUniform>();
        assert_upload::<GpuDrawUniform>();
        assert_upload::<GpuShadowFrameUniform>();
        assert_upload::<GpuShadowDrawUniform>();
    }

    fn multiply_columns(matrix: GpuMatrix4, vector: [f32; 4]) -> [f32; 4] {
        let mut result = [0.0; 4];
        for (row, value) in result.iter_mut().enumerate() {
            *value = matrix.columns[0][row] * vector[0]
                + matrix.columns[1][row] * vector[1]
                + matrix.columns[2][row] * vector[2]
                + matrix.columns[3][row] * vector[3];
        }
        result
    }

    fn assert_array_near(actual: [f32; 4], expected: [f32; 4]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
        }
    }
}
