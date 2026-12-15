#include <metal_stdlib>

using namespace metal;

// Keep these values synchronized with gpu_shader.rs. The fixed-size frame
// block is intentionally small enough for SDL_PushGPU*UniformData.
#define LANTERN_MAX_POINT_LIGHTS 16
#define LANTERN_MAX_SPOT_LIGHTS 8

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
    // x depth bias, y normal bias, z strength, w mode (0 off, 1 directional,
    // 2 spotlight).
    float4 shadow_parameters;
    // xy inverse map resolution, z selected spotlight index, w reserved.
    float4 shadow_map;
    // x linear HDR output enabled; yzw reserved.
    float4 post_parameters;
};

struct LanternDrawUniform {
    float4x4 model;
    float4x4 normal_matrix;
    float4 base_color;
    float4 emissive_color_intensity;
    // x ambient, y alpha cutoff, z opacity, w specular strength.
    float4 surface_parameters;
    // x roughness, y base-color textured, z explicit alpha, w metallic.
    float4 roughness_texture_flags;
    // x normal textured, y ORM textured, z emissive textured, w reserved.
    float4 material_texture_flags;
    // x normal scale, y occlusion strength, zw texture UV tiling.
    float4 pbr_factors;
    // x model material/linear-factor flag, y alpha mode (0 opaque, 1 mask,
    // 2 blend), zw reserved.
    float4 model_parameters;
};

struct LanternSceneVertex {
    float3 position [[attribute(0)]];
    float3 normal [[attribute(1)]];
    float2 uv [[attribute(2)]];
    float4 color [[attribute(3)]];
};

struct LanternInstancedSceneVertex {
    float3 position [[attribute(0)]];
    float3 normal [[attribute(1)]];
    float2 uv [[attribute(2)]];
    float4 color [[attribute(3)]];
    float4 model_0 [[attribute(4)]];
    float4 model_1 [[attribute(5)]];
    float4 model_2 [[attribute(6)]];
    float4 model_3 [[attribute(7)]];
    float4 normal_0 [[attribute(8)]];
    float4 normal_1 [[attribute(9)]];
    float4 normal_2 [[attribute(10)]];
    float4 normal_3 [[attribute(11)]];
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

struct LanternShadingResult {
    float4 color;
    bool discarded;
};

struct LanternAlphaResult {
    float alpha;
    bool discarded;
};

float3 lantern_safe_normalize(float3 value) {
    float largest = max(max(abs(value.x), abs(value.y)), abs(value.z));
    if (largest <= 0.000000000001 || !isfinite(largest)) {
        return float3(0.0);
    }
    float3 scaled = value / largest;
    return scaled * rsqrt(max(dot(scaled, scaled), 0.000000000001));
}

float3 lantern_srgb_to_linear(float3 color) {
    float3 low = color / 12.92;
    float3 high = pow((color + 0.055) / 1.055, float3(2.4));
    return select(high, low, color <= 0.04045);
}

float3 lantern_linear_to_srgb(float3 color) {
    color = max(color, float3(0.0));
    float3 low = color * 12.92;
    float3 high = 1.055 * pow(color, float3(1.0 / 2.4)) - 0.055;
    return select(high, low, color <= 0.0031308);
}

float lantern_radial_attenuation(float distance, float radius) {
    if (radius <= 0.000001) {
        return 0.0;
    }
    return 1.0 - smoothstep(0.0, radius, distance);
}

float3 lantern_geometric_normal(
    LanternSceneVaryings input,
    bool front_facing,
    float3 dpdx,
    float3 dpdy) {
    float3 normal = input.world_normal;
    if (dot(normal, normal) <= 0.000000000001) {
        normal = cross(dpdx, dpdy);
    }
    if (dot(normal, normal) <= 0.000000000001) {
        normal = float3(0.0, 1.0, 0.0);
    }
    normal = lantern_safe_normalize(normal);
    return front_facing ? normal : -normal;
}

// Lantern normal maps use the conventional +Y (green-up) tangent space. A
// derivative frame keeps the mesh ABI unchanged and gives meshes without
// authored tangents a stable fallback for valid UV charts.
float3 lantern_tangent_space_normal(
    LanternSceneVaryings input,
    float3 normal_sample,
    float normal_scale,
    bool normal_textured,
    bool front_facing) {
    float3 dpdx = dfdx(input.world_position);
    float3 dpdy = dfdy(input.world_position);
    float2 duvdx = dfdx(input.uv);
    float2 duvdy = dfdy(input.uv);
    float3 geometric_normal = lantern_geometric_normal(
        input, front_facing, dpdx, dpdy);
    if (!normal_textured) {
        return geometric_normal;
    }

    float3 authored_tangent = input.world_tangent
        - geometric_normal * dot(geometric_normal, input.world_tangent);
    authored_tangent = lantern_safe_normalize(authored_tangent);
    if (dot(authored_tangent, authored_tangent) > 0.000000000001) {
        float3 tangent_normal = normal_sample * 2.0 - 1.0;
        tangent_normal.xy *= max(normal_scale, 0.0);
        tangent_normal = lantern_safe_normalize(tangent_normal);
        float3 authored_bitangent = cross(geometric_normal, authored_tangent)
            * (input.tangent_sign < 0.0 ? -1.0 : 1.0);
        return lantern_safe_normalize(
            authored_tangent * tangent_normal.x
            + authored_bitangent * tangent_normal.y
            + geometric_normal * tangent_normal.z);
    }

    float determinant = duvdx.x * duvdy.y - duvdx.y * duvdy.x;
    if (!isfinite(determinant) || abs(determinant) <= 0.00000001) {
        return geometric_normal;
    }
    float inverse_determinant = 1.0 / determinant;
    float3 raw_tangent =
        (dpdx * duvdy.y - dpdy * duvdx.y) * inverse_determinant;
    float3 raw_bitangent =
        (dpdy * duvdx.x - dpdx * duvdy.x) * inverse_determinant;
    float3 tangent = raw_tangent
        - geometric_normal * dot(geometric_normal, raw_tangent);
    tangent = lantern_safe_normalize(tangent);
    float3 bitangent_reference = lantern_safe_normalize(raw_bitangent);
    if (dot(tangent, tangent) <= 0.000000000001
        || dot(bitangent_reference, bitangent_reference) <= 0.000000000001) {
        return geometric_normal;
    }
    float handedness = dot(
        cross(geometric_normal, tangent), bitangent_reference) < 0.0
        ? -1.0
        : 1.0;
    float3 bitangent = cross(geometric_normal, tangent) * handedness;
    float3 tangent_normal = normal_sample * 2.0 - 1.0;
    tangent_normal.xy *= max(normal_scale, 0.0);
    if (dot(tangent_normal, tangent_normal) <= 0.000000000001) {
        return geometric_normal;
    }
    tangent_normal = lantern_safe_normalize(tangent_normal);
    float3 mapped_normal = lantern_safe_normalize(
        tangent * tangent_normal.x
        + bitangent * tangent_normal.y
        + geometric_normal * tangent_normal.z);
    return dot(mapped_normal, mapped_normal) <= 0.000000000001
        ? geometric_normal
        : mapped_normal;
}

LanternAlphaResult lantern_resolve_alpha(
    constant LanternDrawUniform& draw,
    float vertex_alpha,
    float4 base_color_sample,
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
            // PBR OPAQUE explicitly ignores factor, vertex, and texture alpha.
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

    // Preserve the legacy GraphicsMaterial alpha contract for static meshes.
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
            : dot(base_color_sample.rgb, float3(0.2126, 0.7152, 0.0722));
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
    float k = (roughness + 1.0);
    k = (k * k) * 0.125;
    return normal_dot_direction
        / max(normal_dot_direction * (1.0 - k) + k, 0.000001);
}

float3 lantern_fresnel_schlick(float cosine, float3 f0) {
    float one_minus_cosine = 1.0 - clamp(cosine, 0.0, 1.0);
    float factor = one_minus_cosine * one_minus_cosine;
    factor = factor * factor * one_minus_cosine;
    return f0 + (1.0 - f0) * factor;
}

float3 lantern_direct_brdf(
    float3 base_color,
    float3 normal,
    float3 light_direction,
    float3 view_direction,
    bool has_view_position,
    float roughness,
    float metallic,
    float dielectric_specular) {
    float3 f0 = mix(
        float3(0.04 * dielectric_specular),
        base_color,
        metallic);
    if (!has_view_position) {
        float3 diffuse_weight = (1.0 - f0) * (1.0 - metallic);
        return diffuse_weight * base_color * (1.0 / 3.14159265359);
    }

    float3 half_direction = lantern_safe_normalize(
        light_direction + view_direction);
    float normal_dot_light = max(dot(normal, light_direction), 0.0);
    float normal_dot_view = max(dot(normal, view_direction), 0.0);
    float normal_dot_half = max(dot(normal, half_direction), 0.0);
    float view_dot_half = max(dot(view_direction, half_direction), 0.0);
    float distribution = lantern_ggx_distribution(normal_dot_half, roughness);
    float geometry = lantern_smith_visibility(normal_dot_light, roughness)
        * lantern_smith_visibility(normal_dot_view, roughness);
    float3 fresnel = lantern_fresnel_schlick(view_dot_half, f0);
    float3 reflected = distribution * geometry * fresnel
        / max(4.0 * normal_dot_view * normal_dot_light, 0.000001);
    float3 diffuse_weight = (1.0 - fresnel) * (1.0 - metallic);
    return diffuse_weight * base_color * (1.0 / 3.14159265359) + reflected;
}

vertex LanternSceneVaryings lantern_scene_vertex(
    LanternSceneVertex input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]]) {
    LanternSceneVaryings output;
    float4 world_position = draw.model * float4(input.position, 1.0);
    float4 clip_position = frame.view_projection * world_position;

    // Lantern's existing cameras use OpenGL-style -w..w clip depth. SDL GPU
    // (including Metal) uses 0..w, so preserve x/y/w and remap z explicitly.
    output.position = float4(
        clip_position.x,
        clip_position.y,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);

    float3x3 normal_matrix = float3x3(
        draw.normal_matrix[0].xyz,
        draw.normal_matrix[1].xyz,
        draw.normal_matrix[2].xyz);
    output.world_position = world_position.xyz / max(abs(world_position.w), 0.000001);
    output.world_normal = lantern_safe_normalize(normal_matrix * input.normal);
    output.world_tangent = float3(0.0);
    output.tangent_sign = 1.0;
    // Lantern TextureAsset and SDL GPU both use top-left texture coordinates.
    output.uv = input.uv * draw.pbr_factors.zw;
    output.second_uv = output.uv;
    output.color = input.color;
    // Perspective-correct interpolation reconstructs the software renderer's
    // positive clip-w view depth for fog.
    output.view_depth = clip_position.w;
    output.shadow_position = frame.shadow_view_projection * world_position;
    return output;
}

vertex LanternSceneVaryings lantern_scene_instanced_vertex(
    LanternInstancedSceneVertex input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]]) {
    LanternSceneVaryings output;
    float4x4 model = float4x4(
        input.model_0,
        input.model_1,
        input.model_2,
        input.model_3);
    float4x4 normal_transform = float4x4(
        input.normal_0,
        input.normal_1,
        input.normal_2,
        input.normal_3);
    float4 world_position = model * float4(input.position, 1.0);
    float4 clip_position = frame.view_projection * world_position;

    output.position = float4(
        clip_position.x,
        clip_position.y,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);

    float3x3 normal_matrix = float3x3(
        normal_transform[0].xyz,
        normal_transform[1].xyz,
        normal_transform[2].xyz);
    output.world_position = world_position.xyz / max(abs(world_position.w), 0.000001);
    output.world_normal = lantern_safe_normalize(normal_matrix * input.normal);
    output.world_tangent = float3(0.0);
    output.tangent_sign = 1.0;
    output.uv = input.uv * draw.pbr_factors.zw;
    output.second_uv = output.uv;
    output.color = input.color;
    output.view_depth = clip_position.w;
    output.shadow_position = frame.shadow_view_projection * world_position;
    return output;
}

float lantern_shadow_visibility(
    LanternSceneVaryings input,
    constant LanternFrameUniform& frame,
    depth2d<float> shadow_texture,
    sampler shadow_sampler) {
    float shadow_mode = frame.shadow_parameters.w;
    if (shadow_mode < 0.5 || input.shadow_position.w <= 0.000001) {
        return 1.0;
    }

    float3 shadow_ndc = input.shadow_position.xyz / input.shadow_position.w;
    float2 shadow_uv = float2(
        shadow_ndc.x * 0.5 + 0.5,
        0.5 - shadow_ndc.y * 0.5);
    float receiver_depth = shadow_ndc.z * 0.5 + 0.5;
    if (shadow_uv.x <= 0.0 || shadow_uv.x >= 1.0
        || shadow_uv.y <= 0.0 || shadow_uv.y >= 1.0
        || receiver_depth <= 0.0 || receiver_depth >= 1.0) {
        return 1.0;
    }

    float3 normal = lantern_safe_normalize(input.world_normal);
    float3 light_direction;
    if (shadow_mode < 1.5) {
        light_direction = lantern_safe_normalize(
            -frame.directional_light.direction_intensity.xyz);
    } else {
        uint spot_index = min(
            uint(frame.shadow_map.z + 0.5),
            uint(LANTERN_MAX_SPOT_LIGHTS - 1));
        light_direction = lantern_safe_normalize(
            frame.spot_lights[spot_index].position_radius.xyz
                - input.world_position);
    }
    float normal_offset = (1.0 - max(dot(normal, light_direction), 0.0))
        * max(frame.shadow_parameters.y, 0.0);
    float compare_depth = receiver_depth
        - max(frame.shadow_parameters.x, 0.0)
        - normal_offset;
    float2 texel = frame.shadow_map.xy;
    float visibility = 0.0;
    for (int offset_y = -1; offset_y <= 1; ++offset_y) {
        for (int offset_x = -1; offset_x <= 1; ++offset_x) {
            visibility += shadow_texture.sample_compare(
                shadow_sampler,
                shadow_uv + float2(offset_x, offset_y) * texel,
                compare_depth);
        }
    }
    visibility *= (1.0 / 9.0);
    return mix(1.0, visibility, clamp(frame.shadow_parameters.z, 0.0, 1.0));
}

LanternShadingResult lantern_shade_scene(
    LanternSceneVaryings input,
    constant LanternFrameUniform& frame,
    constant LanternDrawUniform& draw,
    float4 base_color_sample,
    float3 normal_sample,
    float3 orm_sample,
    float3 emissive_sample,
    float shadow_visibility,
    bool front_facing) {
    LanternShadingResult output;
    output.color = float4(0.0);
    output.discarded = false;
    bool base_color_textured = draw.roughness_texture_flags.y > 0.5;
    bool texture_has_alpha = draw.roughness_texture_flags.z > 0.5;
    bool normal_textured = draw.material_texture_flags.x > 0.5;
    bool orm_textured = draw.material_texture_flags.y > 0.5;
    bool emissive_textured = draw.material_texture_flags.z > 0.5;
    base_color_sample = base_color_textured
        ? base_color_sample
        : float4(1.0);
    // Compute derivatives before any alpha branch can make the fragment quad
    // diverge. The helper itself still bypasses the sampled normal when the
    // material does not provide a map.
    float3 normal = lantern_tangent_space_normal(
        input,
        normal_sample,
        draw.pbr_factors.x,
        normal_textured,
        front_facing);

    LanternAlphaResult alpha = lantern_resolve_alpha(
        draw,
        input.color.a,
        base_color_sample,
        base_color_textured,
        texture_has_alpha);
    if (alpha.discarded) {
        output.discarded = true;
        return output;
    }

    // Base-color and emissive textures use an sRGB GPU format, so filtering
    // occurs in linear space. Authored Color factors still need decoding.
    bool linear_model_factors = draw.model_parameters.x > 0.5;
    float3 base_factor = linear_model_factors
        ? draw.base_color.rgb
        : lantern_srgb_to_linear(draw.base_color.rgb);
    float3 vertex_factor = linear_model_factors
        ? input.color.rgb
        : lantern_srgb_to_linear(input.color.rgb);
    float3 base_color = base_factor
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
    float3 view_direction = has_view_position
        ? lantern_safe_normalize(frame.view_position_enabled.xyz - input.world_position)
        : float3(0.0);

    float3 ambient_color = float3(1.0);
    float ambient_intensity = 1.0;
    if (frame.hemisphere_light.ground_color_enabled.w > 0.5) {
        float sky_amount = clamp(normal.y * 0.5 + 0.5, 0.0, 1.0);
        ambient_color = mix(
            lantern_srgb_to_linear(frame.hemisphere_light.ground_color_enabled.rgb),
            lantern_srgb_to_linear(frame.hemisphere_light.sky_color_intensity.rgb),
            sky_amount);
        ambient_intensity = max(frame.hemisphere_light.sky_color_intensity.w, 0.0);
    }
    float3 lit = base_color * ambient * ambient_intensity * ambient_color
        * occlusion;

    if (frame.directional_light.color_enabled.w > 0.5) {
        float3 light_direction = lantern_safe_normalize(
            -frame.directional_light.direction_intensity.xyz);
        float light_intensity = max(frame.directional_light.direction_intensity.w, 0.0);
        float direct_visibility = frame.shadow_parameters.w > 0.5
                && frame.shadow_parameters.w < 1.5
            ? shadow_visibility
            : 1.0;
        float normal_dot_light = max(dot(normal, light_direction), 0.0);
        if (normal_dot_light > 0.0) {
            float3 brdf = lantern_direct_brdf(
                base_color,
                normal,
                light_direction,
                view_direction,
                has_view_position,
                roughness,
                metallic,
                dielectric_specular);
            float3 radiance = lantern_srgb_to_linear(
                frame.directional_light.color_enabled.rgb) * light_intensity;
            lit += brdf * radiance * normal_dot_light * direct_visibility;
        }
    }

    uint point_count = min(
        frame.light_counts.x,
        uint(LANTERN_MAX_POINT_LIGHTS));
    for (uint light_index = 0; light_index < point_count; ++light_index) {
        LanternPointLight light = frame.point_lights[light_index];
        float3 to_light = light.position_radius.xyz - input.world_position;
        float distance = length(to_light);
        float attenuation = lantern_radial_attenuation(distance, light.position_radius.w);
        float intensity = max(light.color_intensity.w, 0.0) * attenuation;
        if (intensity <= 0.0) {
            continue;
        }
        float3 light_direction = lantern_safe_normalize(to_light);
        float normal_dot_light = max(dot(normal, light_direction), 0.0);
        if (normal_dot_light > 0.0) {
            float3 brdf = lantern_direct_brdf(
                base_color,
                normal,
                light_direction,
                view_direction,
                has_view_position,
                roughness,
                metallic,
                dielectric_specular);
            float3 radiance = lantern_srgb_to_linear(light.color_intensity.rgb)
                * intensity;
            lit += brdf * radiance * normal_dot_light;
        }
    }

    uint spot_count = min(
        frame.light_counts.y,
        uint(LANTERN_MAX_SPOT_LIGHTS));
    for (uint light_index = 0; light_index < spot_count; ++light_index) {
        LanternSpotLight light = frame.spot_lights[light_index];
        float3 from_light = input.world_position - light.position_radius.xyz;
        float distance = length(from_light);
        float radial = lantern_radial_attenuation(distance, light.position_radius.w);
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
        float3 light_direction = lantern_safe_normalize(-from_light);
        bool selected_shadow = frame.shadow_parameters.w > 1.5
            && light_index == uint(frame.shadow_map.z + 0.5);
        float direct_visibility = selected_shadow ? shadow_visibility : 1.0;
        float normal_dot_light = max(dot(normal, light_direction), 0.0);
        if (normal_dot_light > 0.0) {
            float3 brdf = lantern_direct_brdf(
                base_color,
                normal,
                light_direction,
                view_direction,
                has_view_position,
                roughness,
                metallic,
                dielectric_specular);
            float3 radiance = lantern_srgb_to_linear(light.color_intensity.rgb)
                * intensity;
            lit += brdf * radiance * normal_dot_light * direct_visibility;
        }
    }

    float3 emissive_factor = linear_model_factors
        ? draw.emissive_color_intensity.rgb
        : lantern_srgb_to_linear(draw.emissive_color_intensity.rgb);
    lit += emissive_factor
        * (emissive_textured ? emissive_sample : float3(1.0))
        * max(draw.emissive_color_intensity.w, 0.0);

    if (frame.fog.color_enabled.w > 0.5) {
        float fog_amount = clamp(
            (input.view_depth - frame.fog.range.x) * frame.fog.range.z,
            0.0,
            1.0);
        lit = mix(
            lit,
            lantern_srgb_to_linear(frame.fog.color_enabled.rgb),
            fog_amount);
    }

    output.color = frame.post_parameters.x > 0.5
        ? float4(max(lit, float3(0.0)), alpha.alpha)
        : float4(lantern_linear_to_srgb(clamp(lit, 0.0, 1.0)), alpha.alpha);
    return output;
}

fragment float4 lantern_scene_fragment(
    LanternSceneVaryings input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]],
    texture2d<float> base_color_texture [[texture(0)]],
    texture2d<float> normal_texture [[texture(1)]],
    texture2d<float> orm_texture [[texture(2)]],
    texture2d<float> emissive_texture [[texture(3)]],
    sampler base_color_sampler [[sampler(0)]],
    sampler normal_sampler [[sampler(1)]],
    sampler orm_sampler [[sampler(2)]],
    sampler emissive_sampler [[sampler(3)]],
    bool front_facing [[front_facing]]) {
    LanternShadingResult result = lantern_shade_scene(
        input,
        frame,
        draw,
        base_color_texture.sample(base_color_sampler, input.uv),
        normal_texture.sample(normal_sampler, input.uv).rgb,
        orm_texture.sample(orm_sampler, input.uv).rgb,
        emissive_texture.sample(emissive_sampler, input.uv).rgb,
        1.0,
        front_facing);
    if (result.discarded) {
        discard_fragment();
    }
    return result.color;
}

// Bit positions are fixed by PbrTextureSlot in model_graphics.rv.
float2 lantern_model_uv(LanternSceneVaryings input, uint mask, uint bit) {
    return (mask & bit) != 0u ? input.second_uv : input.uv;
}

// Imported metallic-roughness models may author occlusion as an independent
// texture. Their dedicated fragment entry composes glTF-style G/B metallic-
// roughness with occlusion R before entering the shared PBR implementation.
fragment float4 lantern_model_fragment(
    LanternSceneVaryings input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]],
    texture2d<float> base_color_texture [[texture(0)]],
    texture2d<float> normal_texture [[texture(1)]],
    texture2d<float> metallic_roughness_texture [[texture(2)]],
    texture2d<float> emissive_texture [[texture(3)]],
    texture2d<float> occlusion_texture [[texture(4)]],
    sampler base_color_sampler [[sampler(0)]],
    sampler normal_sampler [[sampler(1)]],
    sampler metallic_roughness_sampler [[sampler(2)]],
    sampler emissive_sampler [[sampler(3)]],
    sampler occlusion_sampler [[sampler(4)]],
    bool front_facing [[front_facing]]) {
    uint mask = uint(draw.model_parameters.z);
    LanternSceneVaryings shading = input;
    shading.uv = lantern_model_uv(input, mask, 4u);
    float3 metallic_roughness = metallic_roughness_texture.sample(
        metallic_roughness_sampler, lantern_model_uv(input, mask, 2u)).rgb;
    float occlusion = occlusion_texture.sample(
        occlusion_sampler, lantern_model_uv(input, mask, 8u)).r;
    LanternShadingResult result = lantern_shade_scene(
        shading,
        frame,
        draw,
        base_color_texture.sample(base_color_sampler, lantern_model_uv(input, mask, 1u)),
        normal_texture.sample(normal_sampler, shading.uv).rgb,
        float3(occlusion, metallic_roughness.g, metallic_roughness.b),
        emissive_texture.sample(emissive_sampler, lantern_model_uv(input, mask, 16u)).rgb,
        1.0,
        front_facing);
    if (result.discarded) {
        discard_fragment();
    }
    return result.color;
}

fragment float4 lantern_scene_shadow_fragment(
    LanternSceneVaryings input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]],
    texture2d<float> base_color_texture [[texture(0)]],
    texture2d<float> normal_texture [[texture(1)]],
    texture2d<float> orm_texture [[texture(2)]],
    texture2d<float> emissive_texture [[texture(3)]],
    depth2d<float> shadow_texture [[texture(4)]],
    sampler base_color_sampler [[sampler(0)]],
    sampler normal_sampler [[sampler(1)]],
    sampler orm_sampler [[sampler(2)]],
    sampler emissive_sampler [[sampler(3)]],
    sampler shadow_sampler [[sampler(4)]],
    bool front_facing [[front_facing]]) {
    float visibility = lantern_shadow_visibility(
        input,
        frame,
        shadow_texture,
        shadow_sampler);
    LanternShadingResult result = lantern_shade_scene(
        input,
        frame,
        draw,
        base_color_texture.sample(base_color_sampler, input.uv),
        normal_texture.sample(normal_sampler, input.uv).rgb,
        orm_texture.sample(orm_sampler, input.uv).rgb,
        emissive_texture.sample(emissive_sampler, input.uv).rgb,
        visibility,
        front_facing);
    if (result.discarded) {
        discard_fragment();
    }
    return result.color;
}

fragment float4 lantern_model_shadow_fragment(
    LanternSceneVaryings input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]],
    texture2d<float> base_color_texture [[texture(0)]],
    texture2d<float> normal_texture [[texture(1)]],
    texture2d<float> metallic_roughness_texture [[texture(2)]],
    texture2d<float> emissive_texture [[texture(3)]],
    texture2d<float> occlusion_texture [[texture(4)]],
    depth2d<float> shadow_texture [[texture(5)]],
    sampler base_color_sampler [[sampler(0)]],
    sampler normal_sampler [[sampler(1)]],
    sampler metallic_roughness_sampler [[sampler(2)]],
    sampler emissive_sampler [[sampler(3)]],
    sampler occlusion_sampler [[sampler(4)]],
    sampler shadow_sampler [[sampler(5)]],
    bool front_facing [[front_facing]]) {
    float visibility = lantern_shadow_visibility(
        input, frame, shadow_texture, shadow_sampler);
    uint mask = uint(draw.model_parameters.z);
    LanternSceneVaryings shading = input;
    shading.uv = lantern_model_uv(input, mask, 4u);
    float3 metallic_roughness = metallic_roughness_texture.sample(
        metallic_roughness_sampler, lantern_model_uv(input, mask, 2u)).rgb;
    float occlusion = occlusion_texture.sample(
        occlusion_sampler, lantern_model_uv(input, mask, 8u)).r;
    LanternShadingResult result = lantern_shade_scene(
        shading,
        frame,
        draw,
        base_color_texture.sample(base_color_sampler, lantern_model_uv(input, mask, 1u)),
        normal_texture.sample(normal_sampler, shading.uv).rgb,
        float3(occlusion, metallic_roughness.g, metallic_roughness.b),
        emissive_texture.sample(emissive_sampler, lantern_model_uv(input, mask, 16u)).rgb,
        visibility,
        front_facing);
    if (result.discarded) {
        discard_fragment();
    }
    return result.color;
}
