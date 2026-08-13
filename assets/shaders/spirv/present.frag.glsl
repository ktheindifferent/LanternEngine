#version 450

layout(location = 0) in vec2 lantern_uv;
layout(location = 0) out vec4 lantern_color;
layout(set = 2, binding = 0) uniform sampler2D lantern_source;

void main() {
    lantern_color = texture(lantern_source, lantern_uv);
}
