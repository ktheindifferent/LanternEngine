#version 450

#define LANTERN_MAX_POINT_LIGHTS 16
#define LANTERN_MAX_SPOT_LIGHTS 8

struct LanternDirectionalLight {
    vec4 direction_intensity;
    vec4 color_enabled;
};

struct LanternHemisphereLight {
    vec4 sky_color_intensity;
    vec4 ground_color_enabled;
};

struct LanternFog {
    vec4 color_enabled;
    vec4 range;
};

struct LanternPointLight {
    vec4 position_radius;
    vec4 color_intensity;
};

struct LanternSpotLight {
    vec4 position_radius;
    vec4 direction_inner_cos;
    vec4 color_intensity;
    vec4 outer_cos;
};

struct LanternModelMorphDelta {
    vec4 position;
    vec4 normal;
    vec4 tangent;
};

struct LanternDeformedVertex {
    vec3 position;
    vec3 normal;
    vec3 tangent;
    float tangent_orientation;
};

#if defined(LANTERN_SHADOW_PASS)
layout(std140, set = 1, binding = 0) uniform LanternShadowFrameUniform {
    mat4 light_view_projection;
} frame;

layout(std140, set = 1, binding = 1) uniform LanternShadowDrawUniform {
    mat4 model;
    vec4 alpha_parameters;
    vec4 uv_scale_parameters;
    vec4 model_parameters;
} draw;
#else
layout(std140, set = 1, binding = 0) uniform LanternFrameUniform {
    mat4 view_projection;
    vec4 view_position_enabled;
    LanternDirectionalLight directional_light;
    LanternHemisphereLight hemisphere_light;
    LanternFog fog;
    uvec4 light_counts;
    LanternPointLight point_lights[LANTERN_MAX_POINT_LIGHTS];
    LanternSpotLight spot_lights[LANTERN_MAX_SPOT_LIGHTS];
    mat4 shadow_view_projection;
    vec4 shadow_parameters;
    vec4 shadow_map;
    vec4 post_parameters;
} frame;

layout(std140, set = 1, binding = 1) uniform LanternDrawUniform {
    mat4 model;
    mat4 normal_matrix;
    vec4 base_color;
    vec4 emissive_color_intensity;
    vec4 surface_parameters;
    vec4 roughness_texture_flags;
    vec4 material_texture_flags;
    vec4 pbr_factors;
    vec4 model_parameters;
} draw;
#endif

layout(std140, set = 1, binding = 2) uniform LanternModelDeformationUniform {
    uvec4 counts;
    uvec4 data_layout;
} deformation;

layout(std430, set = 0, binding = 0) readonly buffer LanternDeformationData {
    vec4 values[];
} deformation_data;

layout(std430, set = 0, binding = 1) readonly buffer LanternMorphDeltas {
    LanternModelMorphDelta values[];
} morph_deltas;

layout(location = 0) in vec3 lantern_position;
layout(location = 1) in vec3 lantern_normal;
layout(location = 2) in vec4 lantern_tangent;
layout(location = 3) in vec2 lantern_uv0;
layout(location = 4) in vec2 lantern_uv1;
layout(location = 5) in vec4 lantern_color_in;
layout(location = 6) in uvec4 lantern_joints;
layout(location = 7) in vec4 lantern_weights;

#if defined(LANTERN_SHADOW_PASS)
layout(location = 0) out vec2 lantern_uv;
layout(location = 1) out float lantern_vertex_alpha;
#else
layout(location = 0) out vec3 lantern_world_position;
layout(location = 1) out vec3 lantern_world_normal;
layout(location = 2) out vec3 lantern_world_tangent;
layout(location = 3) out float lantern_tangent_sign;
layout(location = 4) out vec2 lantern_uv;
layout(location = 5) out vec4 lantern_color;
layout(location = 6) out float lantern_view_depth;
layout(location = 7) out vec4 lantern_shadow_position;
layout(location = 8) out vec2 lantern_second_uv;
#endif

bool lantern_is_finite(float value) {
    return !isnan(value) && !isinf(value);
}

vec3 lantern_model_safe_normalize(vec3 value) {
    float largest = max(max(abs(value.x), abs(value.y)), abs(value.z));
    if (largest <= 0.000000000001 || !lantern_is_finite(largest)) {
        return vec3(0.0);
    }
    vec3 scaled = value / largest;
    return scaled * inversesqrt(max(dot(scaled, scaled), 0.000000000001));
}

float lantern_model_determinant(mat3 matrix) {
    return dot(matrix[0], cross(matrix[1], matrix[2]));
}

float lantern_model_orientation_sign(mat3 matrix) {
    float value = lantern_model_determinant(matrix);
    return lantern_is_finite(value) && value < -0.00000001 ? -1.0 : 1.0;
}

vec3 lantern_model_transform_normal(mat3 matrix, vec3 normal) {
    vec3 cofactor_x = cross(matrix[1], matrix[2]);
    vec3 cofactor_y = cross(matrix[2], matrix[0]);
    vec3 cofactor_z = cross(matrix[0], matrix[1]);
    float value = dot(matrix[0], cofactor_x);
    if (!lantern_is_finite(value) || abs(value) <= 0.00000001) {
        return matrix * normal;
    }
    return (cofactor_x * normal.x
        + cofactor_y * normal.y
        + cofactor_z * normal.z) / value;
}

float lantern_model_morph_weight(uint target) {
    uint vector_index = deformation.data_layout.x + target / 4;
    return deformation_data.values[vector_index][target % 4];
}

mat4 lantern_model_joint_matrix(uint joint) {
    uint offset = joint * 4;
    return mat4(
        deformation_data.values[offset],
        deformation_data.values[offset + 1],
        deformation_data.values[offset + 2],
        deformation_data.values[offset + 3]);
}

LanternDeformedVertex lantern_deform_model_vertex() {
    LanternDeformedVertex result;
    result.position = lantern_position;
    result.normal = lantern_normal;
    result.tangent = lantern_tangent.xyz;
    result.tangent_orientation = 1.0;

    uint morph_count = deformation.counts.y;
    uint vertex_count = deformation.counts.z;
    for (uint target = 0; target < morph_count; ++target) {
        float weight = lantern_model_morph_weight(target);
        if (weight == 0.0) {
            continue;
        }
        uint delta_index = target * vertex_count + uint(gl_VertexIndex);
        LanternModelMorphDelta delta = morph_deltas.values[delta_index];
        result.position += delta.position.xyz * weight;
        result.normal += delta.normal.xyz * weight;
        result.tangent += delta.tangent.xyz * weight;
    }

    if (deformation.counts.x > 0) {
        mat4 skin = mat4(0.0);
        float valid_weight_sum = 0.0;
        for (uint influence = 0; influence < 4; ++influence) {
            float weight = lantern_weights[influence];
            uint joint = lantern_joints[influence];
            if (weight > 0.0 && joint < deformation.counts.x) {
                skin += lantern_model_joint_matrix(joint) * weight;
                valid_weight_sum += weight;
            }
        }
        if (valid_weight_sum > 0.000001) {
            skin *= 1.0 / valid_weight_sum;
            result.position = (skin * vec4(result.position, 1.0)).xyz;
            mat3 skin_direction = mat3(skin);
            result.normal = lantern_model_transform_normal(
                skin_direction, result.normal);
            result.tangent = skin_direction * result.tangent;
            result.tangent_orientation *= lantern_model_orientation_sign(
                skin_direction);
        }
    }
    return result;
}

void main() {
    LanternDeformedVertex deformed = lantern_deform_model_vertex();
    vec4 world_position = draw.model * vec4(deformed.position, 1.0);
#if defined(LANTERN_SHADOW_PASS)
    vec4 clip_position = frame.light_view_projection * world_position;
    gl_Position = vec4(
        clip_position.xy,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    lantern_uv = (deformation.counts.w == 1 ? lantern_uv1 : lantern_uv0)
        * draw.uv_scale_parameters.xy;
    lantern_vertex_alpha = lantern_color_in.a;
#else
    vec4 clip_position = frame.view_projection * world_position;
    gl_Position = vec4(
        clip_position.xy,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    mat3 normal_matrix = mat3(draw.normal_matrix);
    mat3 model_direction = mat3(draw.model);
    lantern_world_position = world_position.xyz / max(abs(world_position.w), 0.000001);
    lantern_world_normal = lantern_model_safe_normalize(
        normal_matrix * deformed.normal);
    lantern_world_tangent = lantern_model_safe_normalize(
        model_direction * deformed.tangent);
    lantern_tangent_sign = lantern_tangent.w
        * deformed.tangent_orientation
        * lantern_model_orientation_sign(model_direction);
    lantern_uv = lantern_uv0 * draw.pbr_factors.zw;
    lantern_second_uv = lantern_uv1 * draw.pbr_factors.zw;
    lantern_color = lantern_color_in;
    lantern_view_depth = clip_position.w;
    lantern_shadow_position = frame.shadow_view_projection * world_position;
#endif
}
