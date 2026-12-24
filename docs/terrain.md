# Grounding and picking on a height field

Use one `HeightField2D` for mesh construction, motion and selection. A field
with 33 samples on an axis has 32 cells. Supply heights row by row, starting
at the minimum z and moving along x. The constructor checks that adjacent
world coordinates remain distinct when rounded to the mesh's precision.

## Choose the surface for an object

For a character moving between grid points, `sample` returns a smooth
bilinear height in constant time. For a decal or prop that needs to touch
the rendered triangle, `mesh_surface` returns its point and face normal.
Both return `None` outside the field. The face normal describes the slope
of one triangle. The renderer can still interpolate the lighting normals
from surrounding vertices.

```rust
use lantern_engine::{HeightField2D, Vec2, Vec3};

let field = HeightField2D::from_samples(
    Vec2::new(0.0, 0.0), 2, 2, 1.0, vec![0.0, 2.0, 2.0, 0.0],
).unwrap();
assert_eq!(field.sample(0.5, 0.5), Some(1.0));
let prop = field.mesh_surface(0.5, 0.5).unwrap();
assert_eq!(prop.point, Vec3::new(0.5, 2.0, 0.5));
assert_eq!(prop.normal, Vec3::new(-2.0, 1.0, -2.0) / 3.0);
```

The two high corners form a ridge on the shared diagonal. Face zero
contains the minimum x/z corner and owns that diagonal. Face one contains
the maximum corner. For a point exactly on a grid boundary, sampling
selects the cell with the larger index except at the final edge.

## Pick through the camera

Construct a `Ray3` from an eye position and direction. `Ray3::new` normalizes
the direction so the limit and returned distance use world units. Pass
`f32::INFINITY` when there is no nearer limit. A ray can hit either side
of a triangle. Both ends of the interval count, including a ray that
starts on the mesh.

```rust
use lantern_engine::{HeightField2D, Ray3, Vec2, Vec3};

let hill = HeightField2D::from_samples(
    Vec2::new(0.0, 0.0), 2, 2, 1.0, vec![0.0, 2.0, 2.0, 0.0],
).unwrap();
let ray = Ray3::new(Vec3::new(-2.0, 1.5, 0.5), Vec3::X);
assert!(hill.raycast(ray, 2.0).is_none());
let contact = hill.raycast(ray, 2.25).unwrap();
assert_eq!(contact.distance, 2.25);
assert_eq!(contact.surface.point, Vec3::new(0.25, 1.5, 0.5));
assert_eq!((contact.surface.cell_x, contact.surface.cell_z), (0, 0));
assert_eq!(contact.surface.triangle, 0);
```

This ray would intersect the ridge twice. The query tests both sides of
the diagonal in travel order and stops at the nearer hit. It locates the
entry cell by binary search, then visits only crossed cells. A corner step
advances along both axes. For a shared edge the first cell encountered by
the ray supplies the normal. The indices always identify the cell in the
full field, regardless of how `build_chunks` splits the mesh. Neither
query needs to build or retain a mesh.
