// Some anisotropic filters return black for a zero-area footprint, for
// instance when every vertex selects the same swatch in an atlas. With
// no change across a pixel the highest resolution mip is the right one.
vec4 lantern_sample(sampler2D tex, vec2 uv) {
    // Keep implicit derivatives in uniform control flow. Explicit gradients
    // can select a different mip even on the same adapter.
    vec4 texel = texture(tex, uv);
    vec2 dx = dFdx(uv);
    vec2 dy = dFdy(uv);
    if (dot(dx, dx) + dot(dy, dy) == 0.0) {
        return textureLod(tex, uv, 0.0);
    }
    return texel;
}
