#version 450
#extension GL_GOOGLE_include_directive : require
#include "../material_sample.glsl"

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

layout(std140, set = 3, binding = 0) uniform LanternFrameUniform {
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

layout(std140, set = 3, binding = 1) uniform LanternDrawUniform {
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

layout(location = 0) in vec3 lantern_world_position;
layout(location = 1) in vec3 lantern_world_normal;
layout(location = 2) in vec3 lantern_world_tangent;
layout(location = 3) in float lantern_tangent_sign;
layout(location = 4) in vec2 lantern_uv;
layout(location = 5) in vec4 lantern_vertex_color;
layout(location = 6) in float lantern_view_depth;
layout(location = 7) in vec4 lantern_shadow_position;
#if defined(LANTERN_MODEL)
layout(location = 8) in vec2 lantern_second_uv;

// Bit positions are fixed by PbrTextureSlot in model_graphics.rv.
vec2 lantern_model_uv(uint bit) {
    return (uint(draw.model_parameters.z) & bit) != 0u ? lantern_second_uv : lantern_uv;
}
#endif
layout(location = 0) out vec4 lantern_color;

layout(set = 2, binding = 0) uniform sampler2D lantern_base_color_texture;
layout(set = 2, binding = 1) uniform sampler2D lantern_normal_texture;
layout(set = 2, binding = 2) uniform sampler2D lantern_orm_texture;
layout(set = 2, binding = 3) uniform sampler2D lantern_emissive_texture;

#if defined(LANTERN_MODEL)
layout(set = 2, binding = 4) uniform sampler2D lantern_occlusion_texture;
#endif

#if defined(LANTERN_SHADOWS) && defined(LANTERN_MODEL)
layout(set = 2, binding = 5) uniform sampler2DShadow lantern_shadow_texture;
#elif defined(LANTERN_SHADOWS)
layout(set = 2, binding = 4) uniform sampler2DShadow lantern_shadow_texture;
#endif

struct LanternSceneVaryings {
    vec3 world_position;
    vec3 world_normal;
    vec3 world_tangent;
    float tangent_sign;
    vec2 uv;
    vec4 color;
    float view_depth;
    vec4 shadow_position;
};

struct LanternShadingResult {
    vec4 color;
    bool discarded;
};

struct LanternAlphaResult {
    float alpha;
    bool discarded;
};

bool lantern_is_finite(float value) {
    return !isnan(value) && !isinf(value);
}

vec3 lantern_safe_normalize(vec3 value) {
    float largest = max(max(abs(value.x), abs(value.y)), abs(value.z));
    if (largest <= 0.000000000001 || !lantern_is_finite(largest)) {
        return vec3(0.0);
    }
    vec3 scaled = value / largest;
    return scaled * inversesqrt(max(dot(scaled, scaled), 0.000000000001));
}

vec3 lantern_srgb_to_linear(vec3 color) {
    vec3 low = color / 12.92;
    vec3 high = pow((color + 0.055) / 1.055, vec3(2.4));
    return mix(high, low, lessThanEqual(color, vec3(0.04045)));
}

vec3 lantern_linear_to_srgb(vec3 color) {
    color = max(color, vec3(0.0));
    vec3 low = color * 12.92;
    vec3 high = 1.055 * pow(color, vec3(1.0 / 2.4)) - 0.055;
    return mix(high, low, lessThanEqual(color, vec3(0.0031308)));
}

float lantern_radial_attenuation(float distance_to_light, float radius) {
    if (radius <= 0.000001) {
        return 0.0;
    }
    return 1.0 - smoothstep(0.0, radius, distance_to_light);
}

vec3 lantern_geometric_normal(
    LanternSceneVaryings input_data,
    bool front_facing,
    vec3 dpdx,
    vec3 dpdy) {
    vec3 normal = input_data.world_normal;
    if (dot(normal, normal) <= 0.000000000001) {
        normal = cross(dpdx, dpdy);
    }
    if (dot(normal, normal) <= 0.000000000001) {
        normal = vec3(0.0, 1.0, 0.0);
    }
    normal = lantern_safe_normalize(normal);
    return front_facing ? normal : -normal;
}

vec3 lantern_tangent_space_normal(
    LanternSceneVaryings input_data,
    vec3 normal_sample,
    float normal_scale,
    bool normal_textured,
    bool front_facing) {
    vec3 dpdx = dFdx(input_data.world_position);
    vec3 dpdy = dFdy(input_data.world_position);
    vec2 duvdx = dFdx(input_data.uv);
    vec2 duvdy = dFdy(input_data.uv);
    vec3 geometric_normal = lantern_geometric_normal(
        input_data, front_facing, dpdx, dpdy);
    if (!normal_textured) {
        return geometric_normal;
    }

    vec3 authored_tangent = input_data.world_tangent
        - geometric_normal * dot(geometric_normal, input_data.world_tangent);
    authored_tangent = lantern_safe_normalize(authored_tangent);
    if (dot(authored_tangent, authored_tangent) > 0.000000000001) {
        vec3 tangent_normal = normal_sample * 2.0 - 1.0;
        tangent_normal.xy *= max(normal_scale, 0.0);
        tangent_normal = lantern_safe_normalize(tangent_normal);
        vec3 authored_bitangent = cross(geometric_normal, authored_tangent)
            * (input_data.tangent_sign < 0.0 ? -1.0 : 1.0);
        return lantern_safe_normalize(
            authored_tangent * tangent_normal.x
            + authored_bitangent * tangent_normal.y
            + geometric_normal * tangent_normal.z);
    }

    float determinant = duvdx.x * duvdy.y - duvdx.y * duvdy.x;
    if (!lantern_is_finite(determinant) || abs(determinant) <= 0.00000001) {
        return geometric_normal;
    }
    float inverse_determinant = 1.0 / determinant;
    vec3 raw_tangent =
        (dpdx * duvdy.y - dpdy * duvdx.y) * inverse_determinant;
    vec3 raw_bitangent =
        (dpdy * duvdx.x - dpdx * duvdy.x) * inverse_determinant;
    vec3 tangent = raw_tangent
        - geometric_normal * dot(geometric_normal, raw_tangent);
    tangent = lantern_safe_normalize(tangent);
    vec3 bitangent_reference = lantern_safe_normalize(raw_bitangent);
    if (dot(tangent, tangent) <= 0.000000000001
        || dot(bitangent_reference, bitangent_reference) <= 0.000000000001) {
        return geometric_normal;
    }
    float handedness = dot(
        cross(geometric_normal, tangent), bitangent_reference) < 0.0
        ? -1.0
        : 1.0;
    vec3 bitangent = cross(geometric_normal, tangent) * handedness;
    vec3 tangent_normal = normal_sample * 2.0 - 1.0;
    tangent_normal.xy *= max(normal_scale, 0.0);
    if (dot(tangent_normal, tangent_normal) <= 0.000000000001) {
        return geometric_normal;
    }
    tangent_normal = lantern_safe_normalize(tangent_normal);
    vec3 mapped_normal = lantern_safe_normalize(
        tangent * tangent_normal.x
        + bitangent * tangent_normal.y
        + geometric_normal * tangent_normal.z);
    return dot(mapped_normal, mapped_normal) <= 0.000000000001
        ? geometric_normal
        : mapped_normal;
}

LanternAlphaResult lantern_resolve_alpha(
    float vertex_alpha,
    vec4 base_color_sample,
    bool base_color_textured,
    bool texture_has_alpha) {
    LanternAlphaResult result;
    result.alpha = 1.0;
    result.discarded = false;

    if (draw.model_parameters.x > 0.5) {
        float texture_alpha = base_color_textured
            ? clamp(base_color_sample.a, 0.0, 1.0)
            : 1.0;
        float composed_alpha = clamp(draw.base_color.a, 0.0, 1.0)
            * clamp(vertex_alpha, 0.0, 1.0)
            * texture_alpha;
        float alpha_mode = draw.model_parameters.y;
        if (alpha_mode < 0.5) {
            return result;
        }
        if (alpha_mode < 1.5) {
            result.discarded = composed_alpha < clamp(
                draw.surface_parameters.y, 0.0, 1.0);
            return result;
        }
        result.alpha = composed_alpha;
        result.discarded = composed_alpha <= 0.0;
        return result;
    }

    float alpha_cutoff = clamp(draw.surface_parameters.y, 0.0, 1.0);
    float opacity = clamp(draw.surface_parameters.z, 0.0, 1.0);
    float texture_alpha = base_color_textured ? base_color_sample.a : 1.0;
    if (opacity <= 0.0) {
        result.discarded = true;
        return result;
    }
    if (base_color_textured && alpha_cutoff > 0.0) {
        float cutoff_sample = texture_has_alpha
            ? base_color_sample.a
            : dot(base_color_sample.rgb, vec3(0.2126, 0.7152, 0.0722));
        if (cutoff_sample < alpha_cutoff) {
            result.discarded = true;
            return result;
        }
        texture_alpha = 1.0;
    } else if (texture_alpha <= 0.0) {
        result.discarded = true;
        return result;
    }
    result.alpha = opacity * texture_alpha;
    return result;
}

float lantern_ggx_distribution(float normal_dot_half, float roughness) {
    float alpha = roughness * roughness;
    float alpha_squared = alpha * alpha;
    float denominator = normal_dot_half * normal_dot_half
        * (alpha_squared - 1.0) + 1.0;
    return alpha_squared
        / max(3.14159265359 * denominator * denominator, 0.000001);
}

float lantern_smith_visibility(float normal_dot_direction, float roughness) {
    float k = roughness + 1.0;
    k = (k * k) * 0.125;
    return normal_dot_direction
        / max(normal_dot_direction * (1.0 - k) + k, 0.000001);
}

vec3 lantern_fresnel_schlick(float cosine, vec3 f0) {
    float one_minus_cosine = 1.0 - clamp(cosine, 0.0, 1.0);
    float factor = one_minus_cosine * one_minus_cosine;
    factor = factor * factor * one_minus_cosine;
    return f0 + (1.0 - f0) * factor;
}

vec3 lantern_direct_brdf(
    vec3 base_color,
    vec3 normal,
    vec3 light_direction,
    vec3 view_direction,
    bool has_view_position,
    float roughness,
    float metallic,
    float dielectric_specular) {
    vec3 f0 = mix(
        vec3(0.04 * dielectric_specular),
        base_color,
        metallic);
    if (!has_view_position) {
        vec3 diffuse_weight = (1.0 - f0) * (1.0 - metallic);
        return diffuse_weight * base_color * (1.0 / 3.14159265359);
    }

    vec3 half_direction = lantern_safe_normalize(
        light_direction + view_direction);
    float normal_dot_light = max(dot(normal, light_direction), 0.0);
    float normal_dot_view = max(dot(normal, view_direction), 0.0);
    float normal_dot_half = max(dot(normal, half_direction), 0.0);
    float view_dot_half = max(dot(view_direction, half_direction), 0.0);
    float distribution = lantern_ggx_distribution(normal_dot_half, roughness);
    float geometry = lantern_smith_visibility(normal_dot_light, roughness)
        * lantern_smith_visibility(normal_dot_view, roughness);
    vec3 fresnel = lantern_fresnel_schlick(view_dot_half, f0);
    vec3 reflected = distribution * geometry * fresnel
        / max(4.0 * normal_dot_view * normal_dot_light, 0.000001);
    vec3 diffuse_weight = (1.0 - fresnel) * (1.0 - metallic);
    return diffuse_weight * base_color * (1.0 / 3.14159265359) + reflected;
}

#if defined(LANTERN_SHADOWS)
float lantern_shadow_visibility(LanternSceneVaryings input_data) {
    float shadow_mode = frame.shadow_parameters.w;
    if (shadow_mode < 0.5 || input_data.shadow_position.w <= 0.000001) {
        return 1.0;
    }

    vec3 shadow_ndc = input_data.shadow_position.xyz / input_data.shadow_position.w;
    vec2 shadow_uv = vec2(
        shadow_ndc.x * 0.5 + 0.5,
        0.5 - shadow_ndc.y * 0.5);
    float receiver_depth = shadow_ndc.z * 0.5 + 0.5;
    if (shadow_uv.x <= 0.0 || shadow_uv.x >= 1.0
        || shadow_uv.y <= 0.0 || shadow_uv.y >= 1.0
        || receiver_depth <= 0.0 || receiver_depth >= 1.0) {
        return 1.0;
    }

    vec3 normal = lantern_safe_normalize(input_data.world_normal);
    vec3 light_direction;
    if (shadow_mode < 1.5) {
        light_direction = lantern_safe_normalize(
            -frame.directional_light.direction_intensity.xyz);
    } else {
        uint spot_index = min(
            uint(frame.shadow_map.z + 0.5),
            uint(LANTERN_MAX_SPOT_LIGHTS - 1));
        light_direction = lantern_safe_normalize(
            frame.spot_lights[spot_index].position_radius.xyz
                - input_data.world_position);
    }
    float normal_offset = (1.0 - max(dot(normal, light_direction), 0.0))
        * max(frame.shadow_parameters.y, 0.0);
    float compare_depth = receiver_depth
        - max(frame.shadow_parameters.x, 0.0)
        - normal_offset;
    vec2 texel = frame.shadow_map.xy;
    float visibility = 0.0;
    for (int offset_y = -1; offset_y <= 1; ++offset_y) {
        for (int offset_x = -1; offset_x <= 1; ++offset_x) {
            visibility += texture(
                lantern_shadow_texture,
                vec3(shadow_uv + vec2(offset_x, offset_y) * texel, compare_depth));
        }
    }
    visibility *= 1.0 / 9.0;
    return mix(1.0, visibility, clamp(frame.shadow_parameters.z, 0.0, 1.0));
}
#endif

LanternShadingResult lantern_shade_scene(
    LanternSceneVaryings input_data,
    vec4 base_color_sample,
    vec3 normal_sample,
    vec3 orm_sample,
    vec3 emissive_sample,
    float shadow_visibility,
    bool front_facing) {
    LanternShadingResult output_data;
    output_data.color = vec4(0.0);
    output_data.discarded = false;
    bool base_color_textured = draw.roughness_texture_flags.y > 0.5;
    bool texture_has_alpha = draw.roughness_texture_flags.z > 0.5;
    bool normal_textured = draw.material_texture_flags.x > 0.5;
    bool orm_textured = draw.material_texture_flags.y > 0.5;
    bool emissive_textured = draw.material_texture_flags.z > 0.5;
    base_color_sample = base_color_textured
        ? base_color_sample
        : vec4(1.0);
    vec3 normal = lantern_tangent_space_normal(
        input_data,
        normal_sample,
        draw.pbr_factors.x,
        normal_textured,
        front_facing);

    LanternAlphaResult alpha = lantern_resolve_alpha(
        input_data.color.a,
        base_color_sample,
        base_color_textured,
        texture_has_alpha);
    if (alpha.discarded) {
        output_data.discarded = true;
        return output_data;
    }

    bool linear_model_factors = draw.model_parameters.x > 0.5;
    vec3 base_factor = linear_model_factors
        ? draw.base_color.rgb
        : lantern_srgb_to_linear(draw.base_color.rgb);
    vec3 vertex_factor = linear_model_factors
        ? input_data.color.rgb
        : lantern_srgb_to_linear(input_data.color.rgb);
    vec3 base_color = base_factor
        * vertex_factor
        * base_color_sample.rgb;
    float ambient = max(draw.surface_parameters.x, 0.0);
    float dielectric_specular = clamp(draw.surface_parameters.w, 0.0, 1.0);
    float roughness = clamp(
        draw.roughness_texture_flags.x * (orm_textured ? orm_sample.g : 1.0),
        0.045,
        1.0);
    float metallic = clamp(
        draw.roughness_texture_flags.w * (orm_textured ? orm_sample.b : 1.0),
        0.0,
        1.0);
    float occlusion = orm_textured
        ? mix(
            1.0,
            clamp(orm_sample.r, 0.0, 1.0),
            clamp(draw.pbr_factors.y, 0.0, 1.0))
        : 1.0;
    bool has_view_position = frame.view_position_enabled.w > 0.5;
    vec3 view_direction = has_view_position
        ? lantern_safe_normalize(frame.view_position_enabled.xyz - input_data.world_position)
        : vec3(0.0);

    vec3 ambient_color = vec3(1.0);
    float ambient_intensity = 1.0;
    if (frame.hemisphere_light.ground_color_enabled.w > 0.5) {
        float sky_amount = clamp(normal.y * 0.5 + 0.5, 0.0, 1.0);
        ambient_color = mix(
            lantern_srgb_to_linear(frame.hemisphere_light.ground_color_enabled.rgb),
            lantern_srgb_to_linear(frame.hemisphere_light.sky_color_intensity.rgb),
            sky_amount);
        ambient_intensity = max(frame.hemisphere_light.sky_color_intensity.w, 0.0);
    }
    vec3 lit = base_color * ambient * ambient_intensity * ambient_color
        * occlusion;

    if (frame.directional_light.color_enabled.w > 0.5) {
        vec3 light_direction = lantern_safe_normalize(
            -frame.directional_light.direction_intensity.xyz);
        float light_intensity = max(frame.directional_light.direction_intensity.w, 0.0);
        float direct_visibility = frame.shadow_parameters.w > 0.5
                && frame.shadow_parameters.w < 1.5
            ? shadow_visibility
            : 1.0;
        float normal_dot_light = max(dot(normal, light_direction), 0.0);
        if (normal_dot_light > 0.0) {
            vec3 brdf = lantern_direct_brdf(
                base_color,
                normal,
                light_direction,
                view_direction,
                has_view_position,
                roughness,
                metallic,
                dielectric_specular);
            vec3 radiance = lantern_srgb_to_linear(
                frame.directional_light.color_enabled.rgb) * light_intensity;
            lit += brdf * radiance * normal_dot_light * direct_visibility;
        }
    }

    uint point_count = min(
        frame.light_counts.x,
        uint(LANTERN_MAX_POINT_LIGHTS));
    for (uint light_index = 0; light_index < point_count; ++light_index) {
        LanternPointLight light = frame.point_lights[light_index];
        vec3 to_light = light.position_radius.xyz - input_data.world_position;
        float distance_to_light = length(to_light);
        float attenuation = lantern_radial_attenuation(distance_to_light, light.position_radius.w);
        float intensity = max(light.color_intensity.w, 0.0) * attenuation;
        if (intensity <= 0.0) {
            continue;
        }
        vec3 light_direction = lantern_safe_normalize(to_light);
        float normal_dot_light = max(dot(normal, light_direction), 0.0);
        if (normal_dot_light > 0.0) {
            vec3 brdf = lantern_direct_brdf(
                base_color,
                normal,
                light_direction,
                view_direction,
                has_view_position,
                roughness,
                metallic,
                dielectric_specular);
            vec3 radiance = lantern_srgb_to_linear(light.color_intensity.rgb)
                * intensity;
            lit += brdf * radiance * normal_dot_light;
        }
    }

    uint spot_count = min(
        frame.light_counts.y,
        uint(LANTERN_MAX_SPOT_LIGHTS));
    for (uint light_index = 0; light_index < spot_count; ++light_index) {
        LanternSpotLight light = frame.spot_lights[light_index];
        vec3 from_light = input_data.world_position - light.position_radius.xyz;
        float distance_to_light = length(from_light);
        float radial = lantern_radial_attenuation(distance_to_light, light.position_radius.w);
        float alignment = dot(
            lantern_safe_normalize(light.direction_inner_cos.xyz),
            lantern_safe_normalize(from_light));
        float inner_cos = light.direction_inner_cos.w;
        float outer_cos = light.outer_cos.x;
        float cone = abs(inner_cos - outer_cos) <= 0.000001
            ? (alignment >= outer_cos ? 1.0 : 0.0)
            : smoothstep(outer_cos, inner_cos, alignment);
        float intensity = max(light.color_intensity.w, 0.0) * radial * cone;
        if (intensity <= 0.0) {
            continue;
        }
        vec3 light_direction = lantern_safe_normalize(-from_light);
        bool selected_shadow = frame.shadow_parameters.w > 1.5
            && light_index == uint(frame.shadow_map.z + 0.5);
        float direct_visibility = selected_shadow ? shadow_visibility : 1.0;
        float normal_dot_light = max(dot(normal, light_direction), 0.0);
        if (normal_dot_light > 0.0) {
            vec3 brdf = lantern_direct_brdf(
                base_color,
                normal,
                light_direction,
                view_direction,
                has_view_position,
                roughness,
                metallic,
                dielectric_specular);
            vec3 radiance = lantern_srgb_to_linear(light.color_intensity.rgb)
                * intensity;
            lit += brdf * radiance * normal_dot_light * direct_visibility;
        }
    }

    vec3 emissive_factor = linear_model_factors
        ? draw.emissive_color_intensity.rgb
        : lantern_srgb_to_linear(draw.emissive_color_intensity.rgb);
    lit += emissive_factor
        * (emissive_textured ? emissive_sample : vec3(1.0))
        * max(draw.emissive_color_intensity.w, 0.0);

    if (frame.fog.color_enabled.w > 0.5) {
        float fog_amount = clamp(
            (input_data.view_depth - frame.fog.range.x) * frame.fog.range.z,
            0.0,
            1.0);
        lit = mix(
            lit,
            lantern_srgb_to_linear(frame.fog.color_enabled.rgb),
            fog_amount);
    }

    output_data.color = frame.post_parameters.x > 0.5
        ? vec4(max(lit, vec3(0.0)), alpha.alpha)
        : vec4(lantern_linear_to_srgb(clamp(lit, 0.0, 1.0)), alpha.alpha);
    return output_data;
}

void main() {
    LanternSceneVaryings input_data;
    input_data.world_position = lantern_world_position;
    input_data.world_normal = lantern_world_normal;
    input_data.world_tangent = lantern_world_tangent;
    input_data.tangent_sign = lantern_tangent_sign;
    input_data.uv = lantern_uv;
    input_data.color = lantern_vertex_color;
    input_data.view_depth = lantern_view_depth;
    input_data.shadow_position = lantern_shadow_position;

#if defined(LANTERN_MODEL)
    // Derivative-based tangent reconstruction uses the normal map's UVs.
    input_data.uv = lantern_model_uv(4u);
    vec4 base_color_sample = lantern_sample(lantern_base_color_texture, lantern_model_uv(1u));
    vec3 normal_sample = lantern_sample(lantern_normal_texture, input_data.uv).rgb;
    vec3 orm_sample = lantern_sample(lantern_orm_texture, lantern_model_uv(2u)).rgb;
    orm_sample.r = lantern_sample(lantern_occlusion_texture, lantern_model_uv(8u)).r;
    vec3 emissive_sample = lantern_sample(lantern_emissive_texture, lantern_model_uv(16u)).rgb;
#else
    vec4 base_color_sample = lantern_sample(lantern_base_color_texture, lantern_uv);
    vec3 normal_sample = lantern_sample(lantern_normal_texture, lantern_uv).rgb;
    vec3 orm_sample = lantern_sample(lantern_orm_texture, lantern_uv).rgb;
    vec3 emissive_sample = lantern_sample(lantern_emissive_texture, lantern_uv).rgb;
#endif
#if defined(LANTERN_SHADOWS)
    float visibility = lantern_shadow_visibility(input_data);
#else
    float visibility = 1.0;
#endif
    LanternShadingResult result = lantern_shade_scene(
        input_data,
        base_color_sample,
        normal_sample,
        orm_sample,
        emissive_sample,
        visibility,
        gl_FrontFacing);
    if (result.discarded) {
        discard;
    }
    lantern_color = result.color;
}
