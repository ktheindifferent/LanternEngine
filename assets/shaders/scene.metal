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
};

struct LanternDrawUniform {
    float4x4 model;
    float4x4 normal_matrix;
    float4 base_color;
    float4 emissive_color_intensity;
    // x ambient, y alpha cutoff, z opacity, w specular strength.
    float4 surface_parameters;
    // x roughness, y textured, z texture has explicit alpha, w reserved.
    float4 roughness_texture_flags;
};

struct LanternSceneVertex {
    float3 position [[attribute(0)]];
    float3 normal [[attribute(1)]];
    float2 uv [[attribute(2)]];
    float4 color [[attribute(3)]];
};

struct LanternSceneVaryings {
    float4 position [[position]];
    float3 world_position;
    float3 world_normal;
    float2 uv;
    float4 color;
    float view_depth;
    float4 shadow_position;
};

struct LanternShadingResult {
    float4 color;
    bool discarded;
};

float3 lantern_safe_normalize(float3 value) {
    float length_squared = dot(value, value);
    if (length_squared <= 0.000000000001) {
        return float3(0.0);
    }
    return value * rsqrt(length_squared);
}

float lantern_radial_attenuation(float distance, float radius) {
    if (radius <= 0.000001) {
        return 0.0;
    }
    return 1.0 - smoothstep(0.0, radius, distance);
}

float lantern_specular_factor(
    float3 normal,
    float3 light_direction,
    float3 view_direction,
    float strength,
    float roughness) {
    if (strength <= 0.0) {
        return 0.0;
    }
    float3 half_direction = lantern_safe_normalize(light_direction + view_direction);
    float smoothness = 1.0 - clamp(roughness, 0.0, 1.0);
    float exponent = 4.0 + smoothness * smoothness * 124.0;
    return pow(max(dot(normal, half_direction), 0.0), exponent) * strength;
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
    // Lantern TextureAsset and SDL GPU both use top-left texture coordinates.
    output.uv = input.uv;
    output.color = input.color;
    // Perspective-correct interpolation reconstructs the software renderer's
    // positive clip-w view depth for fog.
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
    float4 texel,
    float shadow_visibility) {
    LanternShadingResult output;
    output.color = float4(0.0);
    output.discarded = false;
    bool textured = draw.roughness_texture_flags.y > 0.5;
    bool texture_has_alpha = draw.roughness_texture_flags.z > 0.5;
    texel = textured ? texel : float4(1.0);

    float alpha_cutoff = clamp(draw.surface_parameters.y, 0.0, 1.0);
    float opacity = clamp(draw.surface_parameters.z, 0.0, 1.0);
    float texture_alpha = textured ? texel.a : 1.0;
    if (opacity <= 0.0) {
        output.discarded = true;
        return output;
    }
    if (textured && alpha_cutoff > 0.0) {
        float cutoff_sample = texture_has_alpha
            ? texel.a
            : dot(texel.rgb, float3(0.2126, 0.7152, 0.0722));
        if (cutoff_sample < alpha_cutoff) {
            output.discarded = true;
            return output;
        }
        texture_alpha = 1.0;
    } else if (texture_alpha <= 0.0) {
        output.discarded = true;
        return output;
    }

    float final_alpha = opacity * texture_alpha;
    float3 albedo = draw.base_color.rgb * input.color.rgb * texel.rgb;
    float3 normal = lantern_safe_normalize(input.world_normal);
    float ambient = max(draw.surface_parameters.x, 0.0);
    float specular = max(draw.surface_parameters.w, 0.0);
    float roughness = clamp(draw.roughness_texture_flags.x, 0.0, 1.0);
    bool has_view_position = frame.view_position_enabled.w > 0.5;
    float3 view_direction = has_view_position
        ? lantern_safe_normalize(frame.view_position_enabled.xyz - input.world_position)
        : float3(0.0);

    float3 ambient_color = float3(1.0);
    float ambient_intensity = 1.0;
    if (frame.hemisphere_light.ground_color_enabled.w > 0.5) {
        float sky_amount = clamp(normal.y * 0.5 + 0.5, 0.0, 1.0);
        ambient_color = mix(
            frame.hemisphere_light.ground_color_enabled.rgb,
            frame.hemisphere_light.sky_color_intensity.rgb,
            sky_amount);
        ambient_intensity = max(frame.hemisphere_light.sky_color_intensity.w, 0.0);
    }
    float3 lit = albedo * ambient * ambient_intensity * ambient_color;

    if (frame.directional_light.color_enabled.w > 0.5) {
        float3 light_direction = lantern_safe_normalize(
            -frame.directional_light.direction_intensity.xyz);
        float light_intensity = max(frame.directional_light.direction_intensity.w, 0.0);
        float direct_visibility = frame.shadow_parameters.w > 0.5
                && frame.shadow_parameters.w < 1.5
            ? shadow_visibility
            : 1.0;
        float diffuse = max(dot(normal, light_direction), 0.0)
            * light_intensity * direct_visibility;
        lit += albedo * frame.directional_light.color_enabled.rgb * diffuse;
        if (has_view_position) {
            float highlight = lantern_specular_factor(
                normal,
                light_direction,
                view_direction,
                specular,
                roughness) * light_intensity * direct_visibility;
            lit += frame.directional_light.color_enabled.rgb * highlight;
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
        float diffuse = max(dot(normal, light_direction), 0.0) * intensity;
        lit += albedo * light.color_intensity.rgb * diffuse;
        if (has_view_position) {
            float highlight = lantern_specular_factor(
                normal,
                light_direction,
                view_direction,
                specular,
                roughness) * intensity;
            lit += light.color_intensity.rgb * highlight;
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
        float diffuse = max(dot(normal, light_direction), 0.0)
            * intensity * direct_visibility;
        lit += albedo * light.color_intensity.rgb * diffuse;
        if (has_view_position) {
            float highlight = lantern_specular_factor(
                normal,
                light_direction,
                view_direction,
                specular,
                roughness) * intensity * direct_visibility;
            lit += light.color_intensity.rgb * highlight;
        }
    }

    lit += draw.emissive_color_intensity.rgb
        * max(draw.emissive_color_intensity.w, 0.0);

    if (frame.fog.color_enabled.w > 0.5) {
        float fog_amount = clamp(
            (input.view_depth - frame.fog.range.x) * frame.fog.range.z,
            0.0,
            1.0);
        lit = mix(lit, frame.fog.color_enabled.rgb, fog_amount);
    }

    output.color = float4(clamp(lit, 0.0, 1.0), final_alpha);
    return output;
}

fragment float4 lantern_scene_fragment(
    LanternSceneVaryings input [[stage_in]],
    constant LanternFrameUniform& frame [[buffer(0)]],
    constant LanternDrawUniform& draw [[buffer(1)]],
    texture2d<float> base_color_texture [[texture(0)]],
    sampler base_color_sampler [[sampler(0)]]) {
    float4 texel = base_color_texture.sample(base_color_sampler, input.uv);
    LanternShadingResult result = lantern_shade_scene(
        input, frame, draw, texel, 1.0);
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
    depth2d<float> shadow_texture [[texture(1)]],
    sampler base_color_sampler [[sampler(0)]],
    sampler shadow_sampler [[sampler(1)]]) {
    float4 texel = base_color_texture.sample(base_color_sampler, input.uv);
    float visibility = lantern_shadow_visibility(
        input,
        frame,
        shadow_texture,
        shadow_sampler);
    LanternShadingResult result = lantern_shade_scene(
        input, frame, draw, texel, visibility);
    if (result.discarded) {
        discard_fragment();
    }
    return result.color;
}
