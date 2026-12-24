#version 450
#extension GL_GOOGLE_include_directive : require
#include "../material_sample.glsl"

layout(location = 0) in vec2 lantern_uv;
layout(location = 1) in float lantern_vertex_alpha;
layout(set = 2, binding = 0) uniform sampler2D lantern_base_color_texture;

layout(std140, set = 3, binding = 0) uniform LanternShadowDrawUniform {
    mat4 model;
    vec4 alpha_parameters;
    vec4 uv_scale_parameters;
    vec4 model_parameters;
} draw;

void main() {
    bool textured = draw.alpha_parameters.z > 0.5;
    if (draw.model_parameters.x > 0.5) {
        float texture_alpha = textured
            ? lantern_sample(lantern_base_color_texture, lantern_uv).a
            : 1.0;
        float composed_alpha = clamp(draw.alpha_parameters.y, 0.0, 1.0)
            * clamp(lantern_vertex_alpha, 0.0, 1.0)
            * clamp(texture_alpha, 0.0, 1.0);
        float alpha_mode = draw.model_parameters.y;
        if (alpha_mode < 0.5) {
            return;
        }
        if (alpha_mode < 1.5) {
            if (composed_alpha < clamp(draw.alpha_parameters.x, 0.0, 1.0)) {
                discard;
            }
            return;
        }
        if (composed_alpha <= 0.0) {
            discard;
        }
        return;
    }

    float alpha_cutoff = clamp(draw.alpha_parameters.x, 0.0, 1.0);
    float opacity = clamp(draw.alpha_parameters.y, 0.0, 1.0);
    bool texture_has_alpha = draw.alpha_parameters.w > 0.5;
    if (opacity <= 0.0) {
        discard;
    }
    if (!textured) {
        return;
    }

    vec4 texel = lantern_sample(lantern_base_color_texture, lantern_uv);
    if (alpha_cutoff > 0.0) {
        float cutoff_sample = texture_has_alpha
            ? texel.a
            : dot(texel.rgb, vec3(0.2126, 0.7152, 0.0722));
        if (cutoff_sample < alpha_cutoff) {
            discard;
        }
    } else if (texture_has_alpha && texel.a <= 0.0) {
        discard;
    }
}
