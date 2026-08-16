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

layout(location = 0) in vec3 lantern_position;
layout(location = 1) in vec3 lantern_normal;
layout(location = 2) in vec2 lantern_uv_in;
layout(location = 3) in vec4 lantern_color_in;
layout(location = 4) in vec4 lantern_instance_model_0;
layout(location = 5) in vec4 lantern_instance_model_1;
layout(location = 6) in vec4 lantern_instance_model_2;
layout(location = 7) in vec4 lantern_instance_model_3;
layout(location = 8) in vec4 lantern_instance_normal_0;
layout(location = 9) in vec4 lantern_instance_normal_1;
layout(location = 10) in vec4 lantern_instance_normal_2;
layout(location = 11) in vec4 lantern_instance_normal_3;

layout(location = 0) out vec3 lantern_world_position;
layout(location = 1) out vec3 lantern_world_normal;
layout(location = 2) out vec3 lantern_world_tangent;
layout(location = 3) out float lantern_tangent_sign;
layout(location = 4) out vec2 lantern_uv;
layout(location = 5) out vec4 lantern_color;
layout(location = 6) out float lantern_view_depth;
layout(location = 7) out vec4 lantern_shadow_position;

vec3 lantern_safe_normalize(vec3 value) {
    float largest = max(max(abs(value.x), abs(value.y)), abs(value.z));
    if (largest <= 0.000000000001 || isnan(largest) || isinf(largest)) {
        return vec3(0.0);
    }
    vec3 scaled = value / largest;
    return scaled * inversesqrt(max(dot(scaled, scaled), 0.000000000001));
}

void main() {
    mat4 model = mat4(
        lantern_instance_model_0,
        lantern_instance_model_1,
        lantern_instance_model_2,
        lantern_instance_model_3);
    mat4 normal_transform = mat4(
        lantern_instance_normal_0,
        lantern_instance_normal_1,
        lantern_instance_normal_2,
        lantern_instance_normal_3);
    vec4 world_position = model * vec4(lantern_position, 1.0);
    vec4 clip_position = frame.view_projection * world_position;
    gl_Position = vec4(
        clip_position.xy,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);

    lantern_world_position = world_position.xyz / max(abs(world_position.w), 0.000001);
    lantern_world_normal = lantern_safe_normalize(mat3(normal_transform) * lantern_normal);
    lantern_world_tangent = vec3(0.0);
    lantern_tangent_sign = 1.0;
    lantern_uv = lantern_uv_in * draw.pbr_factors.zw;
    lantern_color = lantern_color_in;
    lantern_view_depth = clip_position.w;
    lantern_shadow_position = frame.shadow_view_projection * world_position;
}
