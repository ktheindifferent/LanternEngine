# Picking a mesh or texture

Use `ScreenPick` when the visible triangle and its texture coordinates
matter. A world collider is still useful for broad selection. For the
surface itself, supply the mesh's current positions and the same transform
as the draw call.

Screen coordinates start at the top left of the viewport. Subtract any
panel offset first. When you have integer pixel indices, add one half to
each coordinate to match the rasterizer's sample location.

```rust
use lantern_engine::{Mat4, Mesh, ScreenPick, Vec2};

fn pick_uv(
    mesh: &Mesh,
    model_to_clip: Mat4,
    viewport: Vec2,
    pixel_x: i32,
    pixel_y: i32,
) -> Option<(usize, Vec2)> {
    let point = Vec2::new(pixel_x as f32 + 0.5, pixel_y as f32 + 0.5);
    let sample = ScreenPick::new(point, viewport)?;
    let (face, hit) = sample.mesh(mesh, model_to_clip)?;
    let indices = &mesh.indices()[face * 3..face * 3 + 3];
    let uv = |i: usize| mesh.vertices()[indices[i]].uv;
    Some((face, hit.uv(uv(0), uv(1), uv(2))))
}
```

The transform is usually `projection * view * model`. The mesh query
scans indexed triples in source order, skips invalid indices and ignores
a trailing incomplete triple. The nearest visible hit wins. Equal depths
keep the earliest face, which makes shared-edge selections stable.

## Animated meshes and textured tools

For skinned, deformed or unindexed geometry, call `sample.triangle(a, b, c)`
with three homogeneous clip positions. Use `Mat4::transform_point` on
the posed positions, preserving all four components. Reuse the sample
across every candidate in the viewport.

The hit contains normalized depth from −1 at the near plane to 1 at the
far plane. A vertex may pass behind the eye. The sample can still hit a
visible portion of its triangle. Interpolation weights refer to the three
original vertices in input order, even at a clip boundary. Use `hit.uv`
for the selected texture set or `hit.interpolate` for positions and
other three-component values. Normalize an interpolated normal.

Both windings are accepted. The query checks geometric visibility against
the six clip planes. It leaves backface policy, cutout textures, alpha and
other occluders to the caller. For tools that skip transparent texels,
iterate faces, inspect the interpolated UV, then keep the closest accepted
sample. Use the same material and texture addressing rules as the draw.
