#version 450

layout(location = 0) out vec2 lantern_uv;

void main() {
    const vec2 positions[3] = vec2[3](
        vec2(-1.0, -1.0),
        vec2( 3.0, -1.0),
        vec2(-1.0,  3.0)
    );
    const vec2 coordinates[3] = vec2[3](
        vec2(0.0,  1.0),
        vec2(2.0,  1.0),
        vec2(0.0, -1.0)
    );
    gl_Position = vec4(positions[gl_VertexIndex], 0.0, 1.0);
    lantern_uv = coordinates[gl_VertexIndex];
}
