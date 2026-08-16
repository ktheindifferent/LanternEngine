#version 450

layout(location = 0) in vec3 lantern_position;
layout(location = 2) in vec2 lantern_uv_in;
layout(location = 0) out vec2 lantern_uv;
layout(location = 1) out float lantern_vertex_alpha;

layout(std140, set = 1, binding = 0) uniform LanternShadowFrameUniform {
    mat4 light_view_projection;
} frame;

layout(std140, set = 1, binding = 1) uniform LanternShadowDrawUniform {
    mat4 model;
    vec4 alpha_parameters;
    vec4 uv_scale_parameters;
    vec4 model_parameters;
} draw;

void main() {
    vec4 world_position = draw.model * vec4(lantern_position, 1.0);
    vec4 clip_position = frame.light_view_projection * world_position;
    gl_Position = vec4(
        clip_position.xy,
        0.5 * (clip_position.z + clip_position.w),
        clip_position.w);
    lantern_uv = lantern_uv_in * draw.uv_scale_parameters.xy;
    lantern_vertex_alpha = 1.0;
}
