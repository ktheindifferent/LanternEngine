# Run Lantern with RustV

Enable Cargo’s `rustv` feature to use the engine code in [src/rustv](../src/rustv). Existing callers keep their `Vec3`, `Mat4`, `Camera3D`, `Aabb` and `Color` types. The regular build uses the original Rust implementation. Both configurations use the same assets and game code.

## Try it

Start with the [native prerequisites](../README.md). Run `cargo test --locked` in the LanternEngine checkout to try the default engine. This path needs no RustV installation.

For the optional feature, use a [RustV](https://github.com/ktheindifferent/RustV) development compiler with `emit-sync --slices` and scientific notation. The 0.0.1 compiler predates these features. If you have a compatible source checkout, run `make compiler` there. Select the resulting host executable by absolute path, or put `rustv1` on `PATH`. From the LanternEngine checkout, run

```sh
export RUSTV_COMPILER=/path/to/RustV/build/rustv1
cargo test --locked --features rustv
scripts/check-rustv.sh
```

To opt in from a game that already uses Lantern as a dependency, add `--features lantern_engine/rustv` to the game’s Cargo command. To use a second checkout or package, update `RUSTV_COMPILER`. Use a host executable even when the game targets another platform.

Cargo runs the compiler at build time and compiles the generated safe Rust module for the game’s target. The output stays under `OUT_DIR`. No generated source, runtime interpreter, extra Cargo dependency or second graphics loop is needed. A missing compiler or invalid RustV source fails the build.

## Where to change the engine

| Engine behavior | RustV implementation |
| --- | --- |
| Vector arithmetic and normalization thresholds | [vector.rv](../src/rustv/vector.rv) |
| Quaternion rotation and shortest-arc interpolation | [rotation.rv](../src/rustv/rotation.rv) |
| Matrices, perspective, scene transforms and inverse-transpose normals | [matrix.rv](../src/rustv/matrix.rv) |
| 2D projection and grid traversal, 3D screen rays and mouse look | [camera.rv](../src/rustv/camera.rv) |
| Ray intersections and axis-aligned boxes | [bounds.rv](../src/rustv/bounds.rv) |
| View planes, culling and transformed bounds | [frustum.rv](../src/rustv/frustum.rv) |
| Stick filtering, camera look, crouch clearance, acceleration and gravity | [controller.rv](../src/rustv/controller.rv) |
| Pointer motion, pressure, tilt, focus changes and cancellations | [pointer.rv](../src/rustv/pointer.rv) |
| Framebuffer colors, multiplication, shading and blending | [color.rv](../src/rustv/color.rv) |

The Rust files beside those modules adapt public types and callbacks. For example, a grid ray’s next cell and wall distance are computed in RustV. Its caller still supplies the map lookup. Rust owns the window, storage, SDL and graphics resources, scene graph, model loading and other parts of the engine. The feature alone leaves the SDL source selection unchanged. The RustV development SDK can also link the engine with its own SDL build.

## Read a stroke

Inside an update, `input.contacts()` yields at most 16 finger and pen samples in press order. Use the short-lived `id` to associate a sample with its previous position. The original hardware identifiers stay private to each window. A tap can begin and end during one update. Check both edges before dropping its ID.

```rust
for point in input.contacts() {
    if point.canceled { continue; }
    let start = (point.x - point.dx, point.y - point.dy);
    let end = (point.x, point.y);
    draw_segment(start, end, point.pressure, point.eraser);
}
```

Read `input.window_focused()` for the current state. Check `input.focus_lost()` and `input.focus_gained()` for changes. Both can be true if focus leaves and returns between ticks. A lost window cancels its active strokes. Lantern accounts for the renderer’s logical viewport before recording a sample. Synthetic touches from a mouse or pen are filtered out.

`AudioClip::stereo_frames()` borrows the decoded master as stereo pairs in left/right order. Read a window with `clip.stereo_frames().get(first..end)`. The underlying storage stays with the clip.

## Check a change

The [trace program](../examples/rustv_trace.rs) runs the public engine API over 4,096 deterministic scenes without opening a window. It covers signed zero, tiny and non-finite values, antipodal rotations, collapsed scales, parallel rays, empty viewports, mirrored models, analog movement and the order of game-supplied collision queries. The script compares the ordered output byte for byte and reports the first differing line. Finite floats use round-trippable representations. NaN payloads are ignored.

For a closer look at a difference, save both runs and inspect the named records around the reported line.

```sh
cargo run --locked --example rustv_trace -- rust > target/rust.trace
cargo run --locked --features rustv --example rustv_trace -- rustv > target/rustv.trace
diff -u target/rust.trace target/rustv.trace
```

Keep the trace focused on game-visible behavior. When adding a new RustV routine, cover it in the owning module’s tests and add a representative call to the trace.
