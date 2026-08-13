#include <metal_stdlib>

using namespace metal;

struct LanternPresentVertex {
    float4 position [[position]];
    float2 uv;
};

vertex LanternPresentVertex lantern_present_vertex(uint vertex_id [[vertex_id]]) {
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

    LanternPresentVertex output;
    output.position = float4(positions[vertex_id], 0.0, 1.0);
    output.uv = coordinates[vertex_id];
    return output;
}

fragment float4 lantern_present_fragment(
    LanternPresentVertex input [[stage_in]],
    texture2d<float> source [[texture(0)]],
    sampler source_sampler [[sampler(0)]]) {
    return source.sample(source_sampler, input.uv);
}

// CPU overlays use straight (unpremultiplied) alpha. The matching SDL GPU
// pipeline applies source.rgb * source.a + destination.rgb * (1 - source.a).
// Keeping this entry point distinct prevents an accidental blend-state change
// from altering legacy full-frame presentation.
fragment float4 lantern_overlay_fragment(
    LanternPresentVertex input [[stage_in]],
    texture2d<float> source [[texture(0)]],
    sampler source_sampler [[sampler(0)]]) {
    return source.sample(source_sampler, input.uv);
}
