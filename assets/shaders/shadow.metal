#include <metal_stdlib>

using namespace metal;

// This depth-only shader is authored alongside gpu_shader.rs. It deliberately
// consumes Lantern's full interleaved scene vertex stride so shadow and color
// passes share one immutable GPU mesh cache.
struct LanternShadowFrameUniform {
    float4x4 light_view_projection;
};

struct LanternShadowDrawUniform {
    float4x4 model;
    // x alpha cutoff, y opacity/factor alpha, z textured, w explicit alpha.
    float4 alpha_parameters;
    // xy texture UV tiling, zw reserved.
    float4 uv_scale_parameters;
    // x model material flag, y alpha mode (0 opaque, 1 mask, 2 blend).
    float4 model_parameters;
};

struct LanternShadowVertex {
    float3 position [[attribute(0)]];
    float2 uv [[attribute(2)]];
};

struct LanternInstancedShadowVertex {
    float3 position [[attribute(0)]];
    float2 uv [[attribute(2)]];
    float4 model_0 [[attribute(4)]];
    float4 model_1 [[attribute(5)]];
    float4 model_2 [[attribute(6)]];
    float4 model_3 [[attribute(7)]];
};

struct LanternShadowVaryings {
    float4 position [[position]];
    float2 uv;
    float vertex_alpha;
};

vertex LanternShadowVaryings lantern_shadow_vertex(
    LanternShadowVertex input [[stage_in]],
    constant LanternShadowFrameUniform& frame [[buffer(0)]],
    constant LanternShadowDrawUniform& draw [[buffer(1)]]) {
    LanternShadowVaryings output;
    float4 world_position = draw.model * float4(input.position, 1.0);
    float4 clip_position = frame.light_view_projection * world_position;
    output.position = float4(
        clip_position.x,
        clip_position.y,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    output.uv = input.uv * draw.uv_scale_parameters.xy;
    output.vertex_alpha = 1.0;
    return output;
}

vertex LanternShadowVaryings lantern_shadow_instanced_vertex(
    LanternInstancedShadowVertex input [[stage_in]],
    constant LanternShadowFrameUniform& frame [[buffer(0)]],
    constant LanternShadowDrawUniform& draw [[buffer(1)]]) {
    LanternShadowVaryings output;
    float4x4 model = float4x4(
        input.model_0,
        input.model_1,
        input.model_2,
        input.model_3);
    float4 world_position = model * float4(input.position, 1.0);
    float4 clip_position = frame.light_view_projection * world_position;
    output.position = float4(
        clip_position.x,
        clip_position.y,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    output.uv = input.uv * draw.uv_scale_parameters.xy;
    output.vertex_alpha = 1.0;
    return output;
}

// A fragment stage is retained so alpha-tested foliage, fences, and decals
// cast silhouettes instead of solid mesh rectangles. Opaque draws take the
// same path and avoid the texture sample through the uniform branch.
fragment void lantern_shadow_fragment(
    LanternShadowVaryings input [[stage_in]],
    constant LanternShadowDrawUniform& draw [[buffer(0)]],
    texture2d<float> base_color_texture [[texture(0)]],
    sampler base_color_sampler [[sampler(0)]]) {
    bool textured = draw.alpha_parameters.z > 0.5;
    if (draw.model_parameters.x > 0.5) {
        float texture_alpha = textured
            ? base_color_texture.sample(base_color_sampler, input.uv).a
            : 1.0;
        float composed_alpha = clamp(draw.alpha_parameters.y, 0.0, 1.0)
            * clamp(input.vertex_alpha, 0.0, 1.0)
            * clamp(texture_alpha, 0.0, 1.0);
        float alpha_mode = draw.model_parameters.y;
        if (alpha_mode < 0.5) {
            // PBR OPAQUE casts regardless of authored alpha channels.
            return;
        }
        if (alpha_mode < 1.5) {
            if (composed_alpha < clamp(draw.alpha_parameters.x, 0.0, 1.0)) {
                discard_fragment();
            }
            return;
        }
        if (composed_alpha <= 0.0) {
            discard_fragment();
        }
        return;
    }

    float alpha_cutoff = clamp(draw.alpha_parameters.x, 0.0, 1.0);
    float opacity = clamp(draw.alpha_parameters.y, 0.0, 1.0);
    bool texture_has_alpha = draw.alpha_parameters.w > 0.5;
    if (opacity <= 0.0) {
        discard_fragment();
    }
    if (!textured) {
        return;
    }

    float4 texel = base_color_texture.sample(base_color_sampler, input.uv);
    if (alpha_cutoff > 0.0) {
        float cutoff_sample = texture_has_alpha
            ? texel.a
            : dot(texel.rgb, float3(0.2126, 0.7152, 0.0722));
        if (cutoff_sample < alpha_cutoff) {
            discard_fragment();
        }
    } else if (texture_has_alpha && texel.a <= 0.0) {
        discard_fragment();
    }
}
