#include <metal_stdlib>

using namespace metal;

struct LanternPostVertex {
    float4 position [[position]];
    float2 uv;
};

struct LanternPostUniform {
    // x exposure multiplier, y tone-map selector, z bloom intensity,
    // w bloom threshold in linear scene units.
    float4 exposure_tone_bloom;
    // x vignette intensity, y roundness, z grain intensity, w grain seed.
    float4 vignette_grain;
    // xy inverse texture extent, zw texture extent.
    float4 texture_geometry;
};

vertex LanternPostVertex lantern_post_vertex(uint vertex_id [[vertex_id]]) {
    const float2 positions[3] = {
        float2(-1.0, -1.0),
        float2( 3.0, -1.0),
        float2(-1.0,  3.0)
    };
    const float2 coordinates[3] = {
        float2(0.0, 1.0),
        float2(2.0, 1.0),
        float2(0.0, -1.0)
    };
    LanternPostVertex output;
    output.position = float4(positions[vertex_id], 0.0, 1.0);
    output.uv = coordinates[vertex_id];
    return output;
}

float3 lantern_linear_to_srgb(float3 color) {
    color = max(color, float3(0.0));
    float3 low = color * 12.92;
    float3 high = 1.055 * pow(color, float3(1.0 / 2.4)) - 0.055;
    return select(high, low, color <= 0.0031308);
}

float3 lantern_aces(float3 color) {
    // Compact ACES approximation with a firm highlight shoulder.
    return clamp(
        (color * (2.51 * color + 0.03))
            / (color * (2.43 * color + 0.59) + 0.14),
        0.0,
        1.0);
}

float3 lantern_reinhard(float3 color) {
    return color / (1.0 + color);
}

float lantern_hash(float3 value) {
    return fract(sin(dot(value, float3(12.9898, 78.233, 37.719))) * 43758.5453);
}

float3 lantern_bloom_tap(
    texture2d<float> source,
    sampler source_sampler,
    float2 uv,
    float threshold) {
    float3 color = source.sample(source_sampler, uv).rgb;
    float brightness = max(max(color.r, color.g), color.b);
    float knee = max(threshold * 0.25, 0.001);
    float contribution = smoothstep(threshold, threshold + knee, brightness);
    return color * contribution;
}

fragment float4 lantern_post_fragment(
    LanternPostVertex input [[stage_in]],
    texture2d<float> source [[texture(0)]],
    sampler source_sampler [[sampler(0)]],
    constant LanternPostUniform& post [[buffer(0)]]) {
    float4 scene = source.sample(source_sampler, input.uv);
    float3 hdr = max(scene.rgb, float3(0.0));

    float bloom_intensity = post.exposure_tone_bloom.z;
    if (bloom_intensity > 0.0) {
        float2 texel = post.texture_geometry.xy;
        float threshold = post.exposure_tone_bloom.w;
        float3 bloom = float3(0.0);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2( 1.5,  0.0), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2(-1.5,  0.0), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2( 0.0,  1.5), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2( 0.0, -1.5), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2( 3.0,  3.0), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2(-3.0,  3.0), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2( 3.0, -3.0), threshold);
        bloom += lantern_bloom_tap(source, source_sampler, input.uv + texel * float2(-3.0, -3.0), threshold);
        hdr += bloom * (bloom_intensity * 0.125);
    }

    hdr *= post.exposure_tone_bloom.x;
    float3 mapped = post.exposure_tone_bloom.y < 0.5
        ? lantern_reinhard(hdr)
        : lantern_aces(hdr);

    float2 centered = input.uv * 2.0 - 1.0;
    float radius = clamp(length(centered) * 0.70710678, 0.0, 1.0);
    float vignette = 1.0 - post.vignette_grain.x
        * pow(radius, post.vignette_grain.y);
    mapped *= max(vignette, 0.0);

    float grain = lantern_hash(float3(
        floor(input.uv * post.texture_geometry.zw),
        post.vignette_grain.w)) - 0.5;
    float grain_response = 0.25 + sqrt(clamp(
        dot(mapped, float3(0.2126, 0.7152, 0.0722)), 0.0, 1.0));
    mapped += grain * post.vignette_grain.z * grain_response;

    return float4(lantern_linear_to_srgb(clamp(mapped, 0.0, 1.0)), scene.a);
}
