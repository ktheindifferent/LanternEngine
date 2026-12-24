#include <metal_stdlib>

using namespace metal;

#define LANTERN_MAX_POINT_LIGHTS 16
#define LANTERN_MAX_SPOT_LIGHTS 8

// Frame and draw declarations mirror scene.metal. The fragment stage remains
// the shared handwritten PBR shader; this file owns only animated vertices.
struct LanternDirectionalLight {
    float4 direction_intensity;
    float4 color_enabled;
};

struct LanternHemisphereLight {
    float4 sky_color_intensity;
    float4 ground_color_enabled;
};

struct LanternFog {
    float4 color_enabled;
    float4 range;
};

struct LanternPointLight {
    float4 position_radius;
    float4 color_intensity;
};

struct LanternSpotLight {
    float4 position_radius;
    float4 direction_inner_cos;
    float4 color_intensity;
    float4 outer_cos;
};

struct LanternFrameUniform {
    float4x4 view_projection;
    float4 view_position_enabled;
    LanternDirectionalLight directional_light;
    LanternHemisphereLight hemisphere_light;
    LanternFog fog;
    uint4 light_counts;
    LanternPointLight point_lights[LANTERN_MAX_POINT_LIGHTS];
    LanternSpotLight spot_lights[LANTERN_MAX_SPOT_LIGHTS];
    float4x4 shadow_view_projection;
    float4 shadow_parameters;
    float4 shadow_map;
    float4 post_parameters;
};

struct LanternDrawUniform {
    float4x4 model;
    float4x4 normal_matrix;
    float4 base_color;
    float4 emissive_color_intensity;
    float4 surface_parameters;
    float4 roughness_texture_flags;
    float4 material_texture_flags;
    float4 pbr_factors;
    float4 model_parameters;
};

struct LanternModelDeformationUniform {
    // Joint count, morph count, vertex count, base-color UV set for shadow coverage.
    uint4 counts;
    // Offset of packed morph-weight float4 records.
    uint4 layout;
};

struct LanternModelMorphDelta {
    float4 position;
    float4 normal;
    float4 tangent;
};

struct LanternModelVertex {
    float3 position [[attribute(0)]];
    float3 normal [[attribute(1)]];
    float4 tangent [[attribute(2)]];
    float2 uv0 [[attribute(3)]];
    float2 uv1 [[attribute(4)]];
    float4 color [[attribute(5)]];
    ushort4 joints [[attribute(6)]];
    float4 weights [[attribute(7)]];
};

struct LanternSceneVaryings {
    float4 position [[position]];
    float3 world_position;
    float3 world_normal;
    float3 world_tangent;
    float tangent_sign;
    float2 uv;
    float4 color;
    float view_depth;
    float4 shadow_position;
    float2 second_uv;
};

struct LanternDeformedVertex {
    float3 position;
    float3 normal;
    float3 tangent;
    float tangent_orientation;
};

float3 lantern_model_safe_normalize(float3 value) {
    float largest = max(max(abs(value.x), abs(value.y)), abs(value.z));
    if (largest <= 0.000000000001 || !isfinite(largest)) {
        return float3(0.0);
    }
    float3 scaled = value / largest;
    return scaled * rsqrt(max(dot(scaled, scaled), 0.000000000001));
}

float lantern_model_determinant(float3x3 matrix) {
    return dot(matrix[0], cross(matrix[1], matrix[2]));
}

float lantern_model_orientation_sign(float3x3 matrix) {
    float value = lantern_model_determinant(matrix);
    return isfinite(value) && value < -0.00000001 ? -1.0 : 1.0;
}

float3 lantern_model_transform_normal(float3x3 matrix, float3 normal) {
    float3 cofactor_x = cross(matrix[1], matrix[2]);
    float3 cofactor_y = cross(matrix[2], matrix[0]);
    float3 cofactor_z = cross(matrix[0], matrix[1]);
    float value = dot(matrix[0], cofactor_x);
    if (!isfinite(value) || abs(value) <= 0.00000001) {
        return matrix * normal;
    }
    return (cofactor_x * normal.x
        + cofactor_y * normal.y
        + cofactor_z * normal.z) / value;
}

float lantern_model_morph_weight(
    uint target,
    constant LanternModelDeformationUniform& deformation,
    device const float4* deformation_data) {
    uint vector_index = deformation.layout.x + target / 4;
    return deformation_data[vector_index][target % 4];
}

float4x4 lantern_model_joint_matrix(
    uint joint,
    device const float4* deformation_data) {
    uint offset = joint * 4;
    return float4x4(
        deformation_data[offset],
        deformation_data[offset + 1],
        deformation_data[offset + 2],
        deformation_data[offset + 3]);
}

LanternDeformedVertex lantern_deform_model_vertex(
    LanternModelVertex input,
    uint vertex_id,
    constant LanternModelDeformationUniform& deformation,
    device const float4* deformation_data,
    device const LanternModelMorphDelta* morph_deltas) {
    LanternDeformedVertex result;
    result.position = input.position;
    result.normal = input.normal;
    result.tangent = input.tangent.xyz;
    result.tangent_orientation = 1.0;

    uint morph_count = deformation.counts.y;
    uint vertex_count = deformation.counts.z;
    for (uint target = 0; target < morph_count; ++target) {
        float weight = lantern_model_morph_weight(
            target, deformation, deformation_data);
        if (weight == 0.0) {
            continue;
        }
        uint delta_index = target * vertex_count + vertex_id;
        LanternModelMorphDelta delta = morph_deltas[delta_index];
        result.position += delta.position.xyz * weight;
        result.normal += delta.normal.xyz * weight;
        result.tangent += delta.tangent.xyz * weight;
    }

    if (deformation.counts.x > 0) {
        float4x4 skin = float4x4(0.0);
        float valid_weight_sum = 0.0;
        for (uint influence = 0; influence < 4; ++influence) {
            float weight = input.weights[influence];
            uint joint = uint(input.joints[influence]);
            if (weight > 0.0 && joint < deformation.counts.x) {
                skin += lantern_model_joint_matrix(joint, deformation_data)
                    * weight;
                valid_weight_sum += weight;
            }
        }
        if (valid_weight_sum > 0.000001) {
            // Model validation permits small quantization error around one.
            // Normalize accepted weights so that error never scales positions.
            skin *= 1.0 / valid_weight_sum;
            result.position = (skin * float4(result.position, 1.0)).xyz;
            float3x3 skin_direction = float3x3(
                skin[0].xyz, skin[1].xyz, skin[2].xyz);
            result.normal = lantern_model_transform_normal(
                skin_direction, result.normal);
            result.tangent = skin_direction * result.tangent;
            result.tangent_orientation *= lantern_model_orientation_sign(
                skin_direction);
        }
    }
    return result;
}

vertex LanternSceneVaryings lantern_model_vertex(
    LanternModelVertex input [[stage_in]],
    uint vertex_id [[vertex_id]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]],
    constant LanternModelDeformationUniform& deformation [[buffer(2)]],
    device const float4* deformation_data [[buffer(3)]],
    device const LanternModelMorphDelta* morph_deltas [[buffer(4)]]) {
    LanternDeformedVertex deformed = lantern_deform_model_vertex(
        input, vertex_id, deformation, deformation_data, morph_deltas);
    LanternSceneVaryings output;
    float4 world_position = draw.model * float4(deformed.position, 1.0);
    float4 clip_position = frame.view_projection * world_position;
    output.position = float4(
        clip_position.x,
        clip_position.y,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    float3x3 normal_matrix = float3x3(
        draw.normal_matrix[0].xyz,
        draw.normal_matrix[1].xyz,
        draw.normal_matrix[2].xyz);
    float3x3 model_direction = float3x3(
        draw.model[0].xyz,
        draw.model[1].xyz,
        draw.model[2].xyz);
    output.world_position = world_position.xyz / max(abs(world_position.w), 0.000001);
    output.world_normal = lantern_model_safe_normalize(
        normal_matrix * deformed.normal);
    output.world_tangent = lantern_model_safe_normalize(
        model_direction * deformed.tangent);
    output.tangent_sign = input.tangent.w
        * deformed.tangent_orientation
        * lantern_model_orientation_sign(model_direction);
    output.uv = input.uv0 * draw.pbr_factors.zw;
    output.second_uv = input.uv1 * draw.pbr_factors.zw;
    output.color = input.color;
    output.view_depth = clip_position.w;
    output.shadow_position = frame.shadow_view_projection * world_position;
    return output;
}

struct LanternShadowFrameUniform {
    float4x4 light_view_projection;
};

struct LanternShadowDrawUniform {
    float4x4 model;
    float4 alpha_parameters;
    float4 uv_scale_parameters;
    float4 model_parameters;
};

struct LanternShadowVaryings {
    float4 position [[position]];
    float2 uv;
    float vertex_alpha;
};

vertex LanternShadowVaryings lantern_model_shadow_vertex(
    LanternModelVertex input [[stage_in]],
    uint vertex_id [[vertex_id]],
    constant LanternShadowFrameUniform& frame [[buffer(0)]],
    constant LanternShadowDrawUniform& draw [[buffer(1)]],
    constant LanternModelDeformationUniform& deformation [[buffer(2)]],
    device const float4* deformation_data [[buffer(3)]],
    device const LanternModelMorphDelta* morph_deltas [[buffer(4)]]) {
    LanternDeformedVertex deformed = lantern_deform_model_vertex(
        input, vertex_id, deformation, deformation_data, morph_deltas);
    LanternShadowVaryings output;
    float4 world_position = draw.model * float4(deformed.position, 1.0);
    float4 clip_position = frame.light_view_projection * world_position;
    output.position = float4(
        clip_position.x,
        clip_position.y,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    output.uv = (deformation.counts.w == 1 ? input.uv1 : input.uv0)
        * draw.uv_scale_parameters.xy;
    output.vertex_alpha = input.color.a;
    return output;
}
