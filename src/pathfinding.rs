//! Allocation-stable pathfinding over reusable rectangular grids.

use std::{collections::VecDeque, error::Error, fmt};

/// Integer cell coordinate used by [`GridPathfinder`].
pub type GridPoint = (usize, usize);

/// Reusable four-neighbor breadth-first pathfinder.
///
/// Queue, parent, visitation, and result buffers are allocated by [`Self::new`]
/// and retained across searches. This is intended for many agents sharing a
/// stable map where rebuilding temporary vectors every simulation tick would
/// otherwise dominate pathfinding cost.
#[derive(Debug)]
pub struct GridPathfinder {
    width: usize,
    height: usize,
    generation: u32,
    visited: Vec<u32>,
    parents: Vec<usize>,
    queue: VecDeque<usize>,
    path: Vec<GridPoint>,
}

impl GridPathfinder {
    /// Allocates scratch storage for a non-empty `width` by `height` grid.
    pub fn new(width: usize, height: usize) -> Result<Self, GridPathError> {
        if width == 0 || height == 0 {
            return Err(GridPathError::EmptyGrid { width, height });
        }
        let cells = width
            .checked_mul(height)
            .ok_or(GridPathError::CellCountOverflow { width, height })?;
        Ok(Self {
            width,
            height,
            generation: 0,
            visited: vec![0; cells],
            parents: vec![usize::MAX; cells],
            queue: VecDeque::with_capacity(cells),
            path: Vec::with_capacity(cells),
        })
    }

    pub const fn width(&self) -> usize {
        self.width
    }

    pub const fn height(&self) -> usize {
        self.height
    }

    pub const fn contains(&self, point: GridPoint) -> bool {
        point.0 < self.width && point.1 < self.height
    }

    /// Finds a shortest four-neighbor path including both `start` and `goal`.
    ///
    /// The returned slice borrows the pathfinder's reusable result buffer and
    /// remains valid until the next mutable call. `start` is always considered
    /// traversable so an actor may path away from an occupied cell; every other
    /// candidate, including `goal`, is checked with `is_blocked` at most once.
    pub fn find_path(
        &mut self,
        start: GridPoint,
        goal: GridPoint,
        mut is_blocked: impl FnMut(GridPoint) -> bool,
    ) -> Option<&[GridPoint]> {
        self.queue.clear();
        self.path.clear();
        if !self.contains(start) || !self.contains(goal) {
            return None;
        }

        let generation = self.next_generation();
        let start_index = self.index(start);
        let goal_index = self.index(goal);
        self.visited[start_index] = generation;
        self.parents[start_index] = start_index;
        self.queue.push_back(start_index);

        while let Some(current) = self.queue.pop_front() {
            if current == goal_index {
                self.reconstruct_path(start_index, goal_index);
                return Some(&self.path);
            }
            let (x, y) = self.point(current);
            let neighbors = [
                (x + 1 < self.width).then_some((x + 1, y)),
                x.checked_sub(1).map(|next_x| (next_x, y)),
                (y + 1 < self.height).then_some((x, y + 1)),
                y.checked_sub(1).map(|next_y| (x, next_y)),
            ];
            for neighbor in neighbors.into_iter().flatten() {
                let neighbor_index = self.index(neighbor);
                if self.visited[neighbor_index] == generation {
                    continue;
                }
                self.visited[neighbor_index] = generation;
                if is_blocked(neighbor) {
                    continue;
                }
                self.parents[neighbor_index] = current;
                self.queue.push_back(neighbor_index);
            }
        }
        None
    }

    /// Returns the first cell after `start` on a shortest path.
    ///
    /// When `start == goal`, this returns `Some(start)`. Out-of-bounds,
    /// obstructed, and unreachable goals return `None`.
    pub fn next_step(
        &mut self,
        start: GridPoint,
        goal: GridPoint,
        is_blocked: impl FnMut(GridPoint) -> bool,
    ) -> Option<GridPoint> {
        let path = self.find_path(start, goal, is_blocked)?;
        path.get(1).or_else(|| path.first()).copied()
    }

    fn next_generation(&mut self) -> u32 {
        if self.generation == u32::MAX {
            self.visited.fill(0);
            self.generation = 1;
        } else {
            self.generation += 1;
        }
        self.generation
    }

    fn index(&self, point: GridPoint) -> usize {
        point.1 * self.width + point.0
    }

    fn point(&self, index: usize) -> GridPoint {
        (index % self.width, index / self.width)
    }

    fn reconstruct_path(&mut self, start: usize, goal: usize) {
        let mut current = goal;
        self.path.push(self.point(current));
        while current != start {
            current = self.parents[current];
            debug_assert_ne!(current, usize::MAX);
            self.path.push(self.point(current));
        }
        self.path.reverse();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridPathError {
    EmptyGrid { width: usize, height: usize },
    CellCountOverflow { width: usize, height: usize },
}

impl fmt::Display for GridPathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyGrid { width, height } => {
                write!(
                    formatter,
                    "pathfinding grid must be non-empty, got {width}x{height}"
                )
            }
            Self::CellCountOverflow { width, height } => {
                write!(formatter, "pathfinding grid {width}x{height} is too large")
            }
        }
    }
}

impl Error for GridPathError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_shortest_route_around_obstacles() {
        let mut finder = GridPathfinder::new(5, 5).unwrap();
        let wall = [(1, 0), (1, 1), (1, 2), (1, 3)];
        let path = finder
            .find_path((0, 0), (4, 0), |point| wall.contains(&point))
            .unwrap();

        assert_eq!(path.first(), Some(&(0, 0)));
        assert_eq!(path.last(), Some(&(4, 0)));
        assert_eq!(path.len(), 13);
        assert!(
            path.windows(2)
                .all(|pair| { pair[0].0.abs_diff(pair[1].0) + pair[0].1.abs_diff(pair[1].1) == 1 })
        );
        assert!(path.iter().all(|point| !wall.contains(point)));
    }

    #[test]
    fn next_step_handles_arrival_blockage_and_bounds() {
        let mut finder = GridPathfinder::new(3, 3).unwrap();

        assert_eq!(finder.next_step((1, 1), (1, 1), |_| true), Some((1, 1)));
        assert_eq!(
            finder.next_step((0, 0), (2, 0), |point| point == (2, 0)),
            None
        );
        assert_eq!(finder.next_step((3, 0), (2, 0), |_| false), None);
    }

    #[test]
    fn equal_length_routes_have_stable_cardinal_tie_breaking() {
        let mut finder = GridPathfinder::new(5, 5).unwrap();

        assert_eq!(finder.next_step((2, 2), (3, 3), |_| false), Some((3, 2)));
        assert_eq!(finder.next_step((2, 2), (1, 1), |_| false), Some((1, 2)));
    }

    #[test]
    fn repeated_searches_reuse_preallocated_scratch_capacity() {
        let mut finder = GridPathfinder::new(16, 16).unwrap();
        let queue_capacity = finder.queue.capacity();
        let path_capacity = finder.path.capacity();
        let visited_capacity = finder.visited.capacity();
        let parents_capacity = finder.parents.capacity();

        for goal in [(15, 15), (0, 15), (15, 0), (8, 9), (0, 0)] {
            assert!(finder.find_path((0, 0), goal, |_| false).is_some());
        }

        assert_eq!(finder.queue.capacity(), queue_capacity);
        assert_eq!(finder.path.capacity(), path_capacity);
        assert_eq!(finder.visited.capacity(), visited_capacity);
        assert_eq!(finder.parents.capacity(), parents_capacity);
    }

    #[test]
    fn construction_rejects_empty_and_overflowing_grids() {
        assert!(matches!(
            GridPathfinder::new(0, 4),
            Err(GridPathError::EmptyGrid { .. })
        ));
        assert!(matches!(
            GridPathfinder::new(usize::MAX, 2),
            Err(GridPathError::CellCountOverflow { .. })
        ));
    }
}
