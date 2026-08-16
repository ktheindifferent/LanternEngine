//! Reusable sampled terrain surfaces and spatially bounded render chunks.
//!
//! [`HeightField2D`] evaluates an authored height function once and then serves
//! constant-time nearest-cell/bilinear queries.  The same immutable samples
//! also build terrain meshes, keeping gameplay grounding and rendered vertices
//! on one source of truth.

use std::{error::Error, fmt};

use crate::{Aabb, Color, Mesh, Vec2, Vec3, Vertex};

/// A finite, regularly spaced grid of world-space terrain heights.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightField2D {
    origin: Vec2,
    samples_x: usize,
    samples_z: usize,
    cell_size: f32,
    heights: Box<[f32]>,
}

impl HeightField2D {
    /// Samples `height_at` once for each grid vertex.
    ///
    /// `samples_x` and `samples_z` count vertices rather than cells, so a
    /// 192-by-192-cell map uses 193-by-193 samples. `origin` is the world-space
    /// x/z position of sample `(0, 0)`.
    pub fn from_fn(
        origin: Vec2,
        samples_x: usize,
        samples_z: usize,
        cell_size: f32,
        mut height_at: impl FnMut(f32, f32) -> f32,
    ) -> Result<Self, HeightFieldError> {
        validate_layout(origin, samples_x, samples_z, cell_size)?;
        let sample_count = samples_x
            .checked_mul(samples_z)
            .ok_or(HeightFieldError::SampleCountOverflow)?;
        let mut heights = Vec::with_capacity(sample_count);
        for z in 0..samples_z {
            let world_z = origin.y + z as f32 * cell_size;
            for x in 0..samples_x {
                let world_x = origin.x + x as f32 * cell_size;
                let height = height_at(world_x, world_z);
                if !height.is_finite() {
                    return Err(HeightFieldError::NonFiniteHeight { x, z });
                }
                heights.push(height);
            }
        }
        Ok(Self {
            origin,
            samples_x,
            samples_z,
            cell_size,
            heights: heights.into_boxed_slice(),
        })
    }

    /// Builds a field from row-major samples, ordered by z then x.
    pub fn from_samples(
        origin: Vec2,
        samples_x: usize,
        samples_z: usize,
        cell_size: f32,
        heights: impl Into<Box<[f32]>>,
    ) -> Result<Self, HeightFieldError> {
        validate_layout(origin, samples_x, samples_z, cell_size)?;
        let expected = samples_x
            .checked_mul(samples_z)
            .ok_or(HeightFieldError::SampleCountOverflow)?;
        let heights = heights.into();
        if heights.len() != expected {
            return Err(HeightFieldError::HeightCount {
                expected,
                actual: heights.len(),
            });
        }
        if let Some(index) = heights.iter().position(|height| !height.is_finite()) {
            return Err(HeightFieldError::NonFiniteHeight {
                x: index % samples_x,
                z: index / samples_x,
            });
        }
        Ok(Self {
            origin,
            samples_x,
            samples_z,
            cell_size,
            heights,
        })
    }

    pub const fn origin(&self) -> Vec2 {
        self.origin
    }

    pub const fn samples_x(&self) -> usize {
        self.samples_x
    }

    pub const fn samples_z(&self) -> usize {
        self.samples_z
    }

    pub const fn cells_x(&self) -> usize {
        self.samples_x - 1
    }

    pub const fn cells_z(&self) -> usize {
        self.samples_z - 1
    }

    pub const fn cell_size(&self) -> f32 {
        self.cell_size
    }

    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub fn min_x(&self) -> f32 {
        self.origin.x
    }

    pub fn max_x(&self) -> f32 {
        self.origin.x + self.cells_x() as f32 * self.cell_size
    }

    pub fn min_z(&self) -> f32 {
        self.origin.y
    }

    pub fn max_z(&self) -> f32 {
        self.origin.y + self.cells_z() as f32 * self.cell_size
    }

    pub fn contains(&self, world_x: f32, world_z: f32) -> bool {
        world_x.is_finite()
            && world_z.is_finite()
            && (self.min_x()..=self.max_x()).contains(&world_x)
            && (self.min_z()..=self.max_z()).contains(&world_z)
    }

    /// Returns one exact stored grid height.
    pub fn grid_height(&self, x: usize, z: usize) -> Option<f32> {
        (x < self.samples_x && z < self.samples_z).then(|| self.height_unchecked(x, z))
    }

    /// Bilinearly samples inside the field and returns `None` outside it.
    pub fn sample(&self, world_x: f32, world_z: f32) -> Option<f32> {
        self.contains(world_x, world_z)
            .then(|| self.sample_local(world_x, world_z))
    }

    /// Bilinearly samples the nearest field cell in constant time.
    ///
    /// Finite coordinates outside the authored rectangle clamp to its edge.
    /// Non-finite coordinates return `NaN` rather than selecting an arbitrary
    /// terrain location.
    pub fn sample_clamped(&self, world_x: f32, world_z: f32) -> f32 {
        if !world_x.is_finite() || !world_z.is_finite() {
            return f32::NAN;
        }
        self.sample_local(
            world_x.clamp(self.min_x(), self.max_x()),
            world_z.clamp(self.min_z(), self.max_z()),
        )
    }

    /// Computes a smooth world-space normal from neighboring stored samples.
    pub fn normal_at_grid(&self, x: usize, z: usize) -> Option<Vec3> {
        if x >= self.samples_x || z >= self.samples_z {
            return None;
        }
        Some(self.normal_unchecked(x, z))
    }

    /// Builds spatially bounded meshes that share exact edge positions and
    /// normals. Rendering can frustum-cull these independently without changing
    /// the height field used by gameplay.
    pub fn build_chunks(
        &self,
        config: TerrainChunkConfig,
        mut color_at: impl FnMut(f32, f32, f32) -> Color,
    ) -> Result<Vec<TerrainChunk>, HeightFieldError> {
        config.validate()?;
        let chunks_x = self.cells_x().div_ceil(config.cells_x);
        let chunks_z = self.cells_z().div_ceil(config.cells_z);
        let mut chunks = Vec::with_capacity(chunks_x.saturating_mul(chunks_z));

        for cell_z in (0..self.cells_z()).step_by(config.cells_z) {
            let cells_z = config.cells_z.min(self.cells_z() - cell_z);
            for cell_x in (0..self.cells_x()).step_by(config.cells_x) {
                let cells_x = config.cells_x.min(self.cells_x() - cell_x);
                chunks.push(self.build_chunk(
                    cell_x,
                    cell_z,
                    cells_x,
                    cells_z,
                    config.uv_scale,
                    &mut color_at,
                ));
            }
        }
        Ok(chunks)
    }

    fn sample_local(&self, world_x: f32, world_z: f32) -> f32 {
        let grid_x = (world_x - self.origin.x) / self.cell_size;
        let grid_z = (world_z - self.origin.y) / self.cell_size;
        let x0 = (grid_x.floor() as usize).min(self.cells_x());
        let z0 = (grid_z.floor() as usize).min(self.cells_z());
        let x1 = (x0 + 1).min(self.cells_x());
        let z1 = (z0 + 1).min(self.cells_z());
        let tx = (grid_x - x0 as f32).clamp(0.0, 1.0);
        let tz = (grid_z - z0 as f32).clamp(0.0, 1.0);
        let h00 = self.height_unchecked(x0, z0);
        let h10 = self.height_unchecked(x1, z0);
        let h01 = self.height_unchecked(x0, z1);
        let h11 = self.height_unchecked(x1, z1);
        let near = h00 + (h10 - h00) * tx;
        let far = h01 + (h11 - h01) * tx;
        near + (far - near) * tz
    }

    fn height_unchecked(&self, x: usize, z: usize) -> f32 {
        self.heights[z * self.samples_x + x]
    }

    fn normal_unchecked(&self, x: usize, z: usize) -> Vec3 {
        let x0 = x.saturating_sub(1);
        let x1 = (x + 1).min(self.cells_x());
        let z0 = z.saturating_sub(1);
        let z1 = (z + 1).min(self.cells_z());
        let run_x = (x1 - x0) as f32 * self.cell_size;
        let run_z = (z1 - z0) as f32 * self.cell_size;
        let slope_x = (self.height_unchecked(x1, z) - self.height_unchecked(x0, z)) / run_x;
        let slope_z = (self.height_unchecked(x, z1) - self.height_unchecked(x, z0)) / run_z;
        Vec3::new(-slope_x, 1.0, -slope_z).normalized()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_chunk(
        &self,
        cell_x: usize,
        cell_z: usize,
        cells_x: usize,
        cells_z: usize,
        uv_scale: f32,
        color_at: &mut impl FnMut(f32, f32, f32) -> Color,
    ) -> TerrainChunk {
        let row = cells_x + 1;
        let mut vertices = Vec::with_capacity(row * (cells_z + 1));
        for local_z in 0..=cells_z {
            let sample_z = cell_z + local_z;
            let world_z = self.origin.y + sample_z as f32 * self.cell_size;
            for local_x in 0..=cells_x {
                let sample_x = cell_x + local_x;
                let world_x = self.origin.x + sample_x as f32 * self.cell_size;
                let height = self.height_unchecked(sample_x, sample_z);
                vertices.push(Vertex::with_normal_uv(
                    Vec3::new(world_x, height, world_z),
                    self.normal_unchecked(sample_x, sample_z),
                    Vec2::new(world_x * uv_scale, world_z * uv_scale),
                    color_at(world_x, world_z, height),
                ));
            }
        }

        let mut indices = Vec::with_capacity(cells_x * cells_z * 6);
        for local_z in 0..cells_z {
            for local_x in 0..cells_x {
                let a = local_z * row + local_x;
                let b = a + 1;
                let c = a + row;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let mesh = Mesh::new(vertices, indices);
        let bounds = mesh.bounds();
        TerrainChunk {
            cell_x,
            cell_z,
            cells_x,
            cells_z,
            bounds,
            mesh,
        }
    }
}

/// Controls the maximum cell dimensions of each generated terrain mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainChunkConfig {
    pub cells_x: usize,
    pub cells_z: usize,
    pub uv_scale: f32,
}

impl TerrainChunkConfig {
    pub const fn square(cells: usize, uv_scale: f32) -> Self {
        Self {
            cells_x: cells,
            cells_z: cells,
            uv_scale,
        }
    }

    fn validate(self) -> Result<(), HeightFieldError> {
        if self.cells_x == 0 || self.cells_z == 0 {
            return Err(HeightFieldError::EmptyChunk);
        }
        if !self.uv_scale.is_finite() || self.uv_scale <= 0.0 {
            return Err(HeightFieldError::InvalidUvScale(self.uv_scale));
        }
        Ok(())
    }
}

/// One terrain mesh plus the field-cell rectangle it represents.
#[derive(Clone, Debug)]
pub struct TerrainChunk {
    cell_x: usize,
    cell_z: usize,
    cells_x: usize,
    cells_z: usize,
    bounds: Aabb,
    mesh: Mesh,
}

impl TerrainChunk {
    pub const fn cell_origin(&self) -> (usize, usize) {
        (self.cell_x, self.cell_z)
    }

    pub const fn cell_extent(&self) -> (usize, usize) {
        (self.cells_x, self.cells_z)
    }

    pub const fn bounds(&self) -> Aabb {
        self.bounds
    }

    pub const fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    pub fn into_mesh(self) -> Mesh {
        self.mesh
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HeightFieldError {
    TooFewSamples { samples_x: usize, samples_z: usize },
    NonFiniteOrigin,
    InvalidCellSize(f32),
    SampleCountOverflow,
    HeightCount { expected: usize, actual: usize },
    NonFiniteHeight { x: usize, z: usize },
    EmptyChunk,
    InvalidUvScale(f32),
}

impl fmt::Display for HeightFieldError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewSamples {
                samples_x,
                samples_z,
            } => write!(
                formatter,
                "height field needs at least 2x2 samples, got {samples_x}x{samples_z}"
            ),
            Self::NonFiniteOrigin => write!(formatter, "height field origin must be finite"),
            Self::InvalidCellSize(size) => {
                write!(
                    formatter,
                    "height field cell size must be finite and positive, got {size}"
                )
            }
            Self::SampleCountOverflow => write!(formatter, "height field sample count overflowed"),
            Self::HeightCount { expected, actual } => write!(
                formatter,
                "height field expected {expected} samples, got {actual}"
            ),
            Self::NonFiniteHeight { x, z } => {
                write!(formatter, "height field sample ({x}, {z}) is non-finite")
            }
            Self::EmptyChunk => write!(formatter, "terrain chunks must contain at least one cell"),
            Self::InvalidUvScale(scale) => write!(
                formatter,
                "terrain chunk UV scale must be finite and positive, got {scale}"
            ),
        }
    }
}

impl Error for HeightFieldError {}

fn validate_layout(
    origin: Vec2,
    samples_x: usize,
    samples_z: usize,
    cell_size: f32,
) -> Result<(), HeightFieldError> {
    if samples_x < 2 || samples_z < 2 {
        return Err(HeightFieldError::TooFewSamples {
            samples_x,
            samples_z,
        });
    }
    if !origin.is_finite() {
        return Err(HeightFieldError::NonFiniteOrigin);
    }
    if !cell_size.is_finite() || cell_size <= 0.0 {
        return Err(HeightFieldError::InvalidCellSize(cell_size));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sloped_field() -> HeightField2D {
        HeightField2D::from_fn(Vec2::new(-2.0, 4.0), 5, 4, 2.0, |x, z| x * 0.5 + z * 0.25).unwrap()
    }

    #[test]
    fn bilinear_sampling_is_constant_time_cell_interpolation() {
        let field = HeightField2D::from_samples(
            Vec2::new(10.0, 20.0),
            2,
            2,
            2.0,
            vec![0.0, 2.0, 4.0, 6.0].into_boxed_slice(),
        )
        .unwrap();

        assert_eq!(field.sample(11.0, 21.0), Some(3.0));
        assert_eq!(field.sample(10.5, 20.5), Some(1.5));
        assert_eq!(field.sample(9.0, 20.0), None);
        assert_eq!(field.sample_clamped(8.0, 30.0), 4.0);
    }

    #[test]
    fn chunk_meshes_cover_every_cell_and_share_seam_vertices() {
        let field = sloped_field();
        let chunks = field
            .build_chunks(TerrainChunkConfig::square(2, 0.1), |_, _, _| Color::WHITE)
            .unwrap();

        assert_eq!(chunks.len(), 4);
        let total_cells: usize = chunks
            .iter()
            .map(|chunk| {
                let (x, z) = chunk.cell_extent();
                assert_eq!(chunk.mesh().indices().len(), x * z * 6);
                x * z
            })
            .sum();
        assert_eq!(total_cells, field.cells_x() * field.cells_z());

        let left = chunks
            .iter()
            .find(|chunk| chunk.cell_origin() == (0, 0))
            .unwrap();
        let right = chunks
            .iter()
            .find(|chunk| chunk.cell_origin() == (2, 0))
            .unwrap();
        let left_edge: Vec<_> = left
            .mesh()
            .vertices()
            .iter()
            .filter(|vertex| vertex.pos.x == 2.0)
            .map(|vertex| (vertex.pos, vertex.normal))
            .collect();
        let right_edge: Vec<_> = right
            .mesh()
            .vertices()
            .iter()
            .filter(|vertex| vertex.pos.x == 2.0)
            .map(|vertex| (vertex.pos, vertex.normal))
            .collect();
        assert_eq!(left_edge, right_edge);
    }

    #[test]
    fn generated_chunk_bounds_are_independently_cullable() {
        let field = sloped_field();
        let chunks = field
            .build_chunks(TerrainChunkConfig::square(2, 0.1), |_, _, _| Color::WHITE)
            .unwrap();

        assert!(chunks.iter().all(|chunk| chunk.bounds().size().x <= 4.0));
        assert!(chunks.iter().all(|chunk| chunk.bounds().size().z <= 4.0));
    }

    #[test]
    fn constructor_rejects_malformed_fields_and_chunks() {
        assert!(matches!(
            HeightField2D::from_samples(Vec2::new(0.0, 0.0), 2, 2, 1.0, vec![0.0, 1.0]),
            Err(HeightFieldError::HeightCount { .. })
        ));
        let field = sloped_field();
        assert!(matches!(
            field.build_chunks(TerrainChunkConfig::square(0, 0.1), |_, _, _| Color::WHITE),
            Err(HeightFieldError::EmptyChunk)
        ));
    }
}
