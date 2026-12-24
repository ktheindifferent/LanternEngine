# Navigation and continuous collision

Use a grid for route planning and a box for motion within a frame. The
grid has integer cell coordinates. Box and ray coordinates are world units.
The engine leaves the conversion between those spaces to the game.

## Shared destinations

Create one `GridPathfinder` for each set of concurrent searches. Its queue,
visit markers, parent storage and path buffer are reused. For one actor,
`find_path` returns a borrowed path including both endpoints. Call
`next_step` if only the next cell is needed.

When actors share the same destination and obstacles, one reverse breadth-first
search can serve them all.

```rust
use lantern_engine::GridPathfinder;

let mut grid = GridPathfinder::new(5, 5).unwrap();
let exit = (4, 0);
let field = grid.routes_to(exit, |(x, y)| x == 1 && y < 4).unwrap();
assert_eq!(field.distance((0, 0)), Some(12));
assert_eq!(field.next_step((0, 0)), Some((0, 1)));
assert_eq!(field.next_step((2, 0)), Some((3, 0)));
assert_eq!(field.path_from((0, 0)).unwrap().count(), 13);
```

Each next step checks up to four neighbors and breaks ties east, west,
south, then north. `path_from` streams the cells without allocating.
The view borrows the pathfinder and stores distances for this obstacle
snapshot. Rebuild it after a door opens or the destination changes.

A blocked cell has no distance, but an actor that starts there can leave
through a reachable neighbor. A blocked or out-of-bounds destination
cannot create a field. An actor already at a valid destination stays put.

## Moving boxes

Use `sweep` when the whole displacement follows one straight segment.
It returns the first contact fraction in `0..=1` and the outward face normal.
An initial overlap produces a zero fraction and a zero normal. Face contact
allows tangential and outward movement. Simultaneous contacts prefer X, Y,
then Z.

```rust
use lantern_engine::{Aabb, Vec3};

let actor = Aabb::new(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0));
let wall = Aabb::new(Vec3::new(3.0, 0.0, -5.0), Vec3::new(3.01, 2.0, 5.0));
let delta = Vec3::new(8.0, 0.0, 1.0);
let hit = actor.sweep(delta, wall).unwrap();
assert_eq!(hit.fraction, 0.25);
assert_eq!(hit.normal, Vec3::new(-1.0, 0.0, 0.0));
assert_eq!(actor.clip_move(delta, &[wall]), Vec3::new(2.0, 0.0, 1.0));
```

`clip_move` traces X, Y and Z consecutively. It accepts a borrowed collider
slice and stops each segment at the nearest obstructing face. This is useful
for a character sliding along a wall. `resolve_aabb_move` retains the
all-or-nothing behavior on each axis. Both detect a thin wall even when
the proposed endpoint lies beyond it. Neither solves initial penetration.

For picking, construct a `Ray3` with `Ray3::new`. It normalizes every finite
nonzero direction, so `ray_intersection` returns a distance in world units.
A zero direction queries the origin. Points on a box boundary count as
inside. The distance limit is inclusive and can be `f32::INFINITY`.
