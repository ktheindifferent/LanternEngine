use std::sync::Arc;

use crate::{Aabb, Color, Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub pos: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub color: Color,
}

impl Vertex {
    pub const fn new(pos: Vec3, color: Color) -> Self {
        Self {
            pos,
            normal: Vec3::Y,
            uv: Vec2::new(0.0, 0.0),
            color,
        }
    }

    pub const fn with_normal_uv(pos: Vec3, normal: Vec3, uv: Vec2, color: Color) -> Self {
        Self {
            pos,
            normal,
            uv,
            color,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    // Imported mesh payloads are immutable during normal rendering. Sharing
    // them makes catalog/resource clones cheap while `Arc::make_mut` below
    // preserves value semantics for the authoring helpers that do mutate.
    vertices: Arc<Vec<Vertex>>,
    indices: Arc<Vec<usize>>,
    // Positions are immutable after construction, so retain their bounds with
    // the mesh instead of rescanning large authored vertex arrays for every
    // culled instance on every frame.
    bounds: Aabb,
}

impl Mesh {
    pub fn new(vertices: impl Into<Vec<Vertex>>, indices: impl Into<Vec<usize>>) -> Self {
        let vertices = vertices.into();
        let bounds = vertex_bounds(&vertices);
        Self {
            vertices: Arc::new(vertices),
            indices: Arc::new(indices.into()),
            bounds,
        }
    }

    pub fn vertices(&self) -> &[Vertex] {
        self.vertices.as_slice()
    }

    pub fn indices(&self) -> &[usize] {
        self.indices.as_slice()
    }

    pub fn bounds(&self) -> Aabb {
        self.bounds
    }

    pub fn load_obj(path: &str, color: Color) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
        Self::from_obj_str(&text, color)
    }

    pub fn from_obj_str(text: &str, color: Color) -> Result<Self, String> {
        let mut positions = Vec::new();
        let mut texcoords = Vec::new();
        let mut normals = Vec::new();
        let mut vertices = Vec::new();
        let mut indices = Vec::new();

        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // The production catalog contains hundreds of megabytes of OBJ
            // text. Iterate fields in place instead of allocating a Vec for
            // every source line during startup.
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("v") => {
                    let (Some(x), Some(y), Some(z)) = (parts.next(), parts.next(), parts.next())
                    else {
                        continue;
                    };
                    positions.push(Vec3::new(
                        parse_f32(x, line_number)?,
                        parse_f32(y, line_number)?,
                        parse_f32(z, line_number)?,
                    ));
                }
                Some("vt") => {
                    let (Some(u), Some(v)) = (parts.next(), parts.next()) else {
                        continue;
                    };
                    texcoords.push(Vec2::new(
                        parse_f32(u, line_number)?,
                        1.0 - parse_f32(v, line_number)?,
                    ));
                }
                Some("vn") => {
                    let (Some(x), Some(y), Some(z)) = (parts.next(), parts.next(), parts.next())
                    else {
                        continue;
                    };
                    normals.push(
                        Vec3::new(
                            parse_f32(x, line_number)?,
                            parse_f32(y, line_number)?,
                            parse_f32(z, line_number)?,
                        )
                        .normalized(),
                    );
                }
                Some("f") => {
                    let (Some(first), Some(second), Some(third)) =
                        (parts.next(), parts.next(), parts.next())
                    else {
                        return Err(format!(
                            "obj line {} has too few face vertices",
                            line_number + 1
                        ));
                    };
                    let start = vertices.len();
                    for token in [first, second, third] {
                        vertices.push(parse_obj_vertex(
                            token,
                            &positions,
                            &texcoords,
                            &normals,
                            color,
                            line_number,
                        )?);
                    }
                    indices.extend_from_slice(&[start, start + 1, start + 2]);
                    let mut previous = start + 2;
                    for token in parts {
                        let current = vertices.len();
                        vertices.push(parse_obj_vertex(
                            token,
                            &positions,
                            &texcoords,
                            &normals,
                            color,
                            line_number,
                        )?);
                        indices.extend_from_slice(&[start, previous, current]);
                        previous = current;
                    }
                }
                Some(_) | None => {}
            }
        }

        let mut mesh = Self::new(vertices, indices);
        if mesh
            .vertices
            .iter()
            .any(|vertex| vertex.normal.len() < 0.001)
        {
            mesh.recalculate_normals();
        }
        Ok(mesh)
    }

    /// Builds a hard-edged cube with one independent vertex quad per face.
    ///
    /// The duplicated corner positions are intentional: a cube corner belongs
    /// to three faces with different normals and UVs. Sharing only eight
    /// vertices would force those faces to share surface attributes, producing
    /// incorrect lighting and texture mapping on four of the six sides.
    pub fn cube(size: f32, color: Color) -> Self {
        let half = size.abs() * 0.5;
        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);

        let mut push_face = |normal: Vec3, u_axis: Vec3, v_axis: Vec3| {
            debug_assert!(u_axis.cross(v_axis).dot(normal) > 0.999);

            let center = normal * half;
            let start = vertices.len();
            let corners = [
                (-1.0, -1.0, Vec2::new(0.0, 1.0)),
                (1.0, -1.0, Vec2::new(1.0, 1.0)),
                (1.0, 1.0, Vec2::new(1.0, 0.0)),
                (-1.0, 1.0, Vec2::new(0.0, 0.0)),
            ];
            for (u, v, uv) in corners {
                vertices.push(Vertex::with_normal_uv(
                    center + u_axis * (u * half) + v_axis * (v * half),
                    normal,
                    uv,
                    color,
                ));
            }
            indices.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        };

        // Each pair of texture axes is oriented as viewed from outside the
        // corresponding face. Their cross product points along the face normal,
        // so all triangles have consistent outward counter-clockwise winding.
        push_face(Vec3::X, Vec3::Z * -1.0, Vec3::Y);
        push_face(Vec3::X * -1.0, Vec3::Z, Vec3::Y);
        push_face(Vec3::Y, Vec3::X, Vec3::Z * -1.0);
        push_face(Vec3::Y * -1.0, Vec3::X, Vec3::Z);
        push_face(Vec3::Z, Vec3::X, Vec3::Y);
        push_face(Vec3::Z * -1.0, Vec3::X * -1.0, Vec3::Y);

        Self::new(vertices, indices)
    }

    /// Builds a box with rounded bevels that catch light along edges and
    /// corners. `bevel` is measured in local mesh units and is clamped to half
    /// the box size.
    pub fn beveled_cube(size: f32, bevel: f32, color: Color) -> Self {
        let half = size.abs() * 0.5;
        let bevel = bevel.abs().min(half);
        if half <= 0.0001 || bevel <= 0.0001 {
            return Self::cube(size, color);
        }
        let inner = half - bevel;
        let steps = [-half, -inner, inner, half];
        let faces = [
            (Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::X * -1.0, Vec3::Z * -1.0, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::Z),
            (Vec3::Y * -1.0, Vec3::X, Vec3::Z * -1.0),
            (Vec3::Z, Vec3::X * -1.0, Vec3::Y),
            (Vec3::Z * -1.0, Vec3::X, Vec3::Y),
        ];
        let mut vertices = Vec::with_capacity(faces.len() * 16);
        let mut indices = Vec::with_capacity(faces.len() * 54);

        for (face_normal, u_axis, v_axis) in faces {
            let start = vertices.len();
            for (v_index, &v) in steps.iter().enumerate() {
                for (u_index, &u) in steps.iter().enumerate() {
                    let cube_point = face_normal * half + u_axis * u + v_axis * v;
                    let closest = Vec3::new(
                        cube_point.x.clamp(-inner, inner),
                        cube_point.y.clamp(-inner, inner),
                        cube_point.z.clamp(-inner, inner),
                    );
                    let offset = cube_point - closest;
                    let normal = if offset.len() > 0.0001 {
                        offset.normalized()
                    } else {
                        face_normal
                    };
                    vertices.push(Vertex::with_normal_uv(
                        closest + normal * bevel,
                        normal,
                        Vec2::new(u_index as f32 / 3.0, 1.0 - v_index as f32 / 3.0),
                        color,
                    ));
                }
            }
            for v in 0..3 {
                for u in 0..3 {
                    let a = start + v * 4 + u;
                    let b = a + 1;
                    let c = a + 4;
                    let d = c + 1;
                    indices.extend_from_slice(&[a, c, b, b, c, d]);
                }
            }
        }
        Self::new(vertices, indices)
    }

    pub fn plane(size: f32, color: Color) -> Self {
        let h = size * 0.5;
        Self::new(
            vec![
                Vertex::with_normal_uv(Vec3::new(-h, 0.0, -h), Vec3::Y, Vec2::new(0.0, 0.0), color),
                Vertex::with_normal_uv(Vec3::new(h, 0.0, -h), Vec3::Y, Vec2::new(1.0, 0.0), color),
                Vertex::with_normal_uv(Vec3::new(h, 0.0, h), Vec3::Y, Vec2::new(1.0, 1.0), color),
                Vertex::with_normal_uv(Vec3::new(-h, 0.0, h), Vec3::Y, Vec2::new(0.0, 1.0), color),
            ],
            // Viewed from above, +X crossed with -Z points toward +Y. Keep
            // triangle winding consistent with the authored +Y normals so a
            // two-sided GPU material does not mistake the floor for a
            // backface and flip its lighting normal downward.
            vec![0, 2, 1, 0, 3, 2],
        )
    }

    /// Builds a horizontal triangle-fan disc suitable for decals, selection
    /// markers, and planar character shadows.
    pub fn disc(segments: usize, radius: f32, color: Color) -> Self {
        let segments = segments.max(3);
        let radius = radius.abs();
        let mut vertices = Vec::with_capacity(segments + 1);
        let mut indices = Vec::with_capacity(segments * 3);
        vertices.push(Vertex::with_normal_uv(
            Vec3::ZERO,
            Vec3::Y,
            Vec2::new(0.5, 0.5),
            color,
        ));
        for index in 0..segments {
            let angle = index as f32 / segments as f32 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            vertices.push(Vertex::with_normal_uv(
                Vec3::new(cos * radius, 0.0, sin * radius),
                Vec3::Y,
                Vec2::new(cos * 0.5 + 0.5, sin * 0.5 + 0.5),
                color,
            ));
        }
        for index in 0..segments {
            let current = index + 1;
            let next = (index + 1) % segments + 1;
            indices.extend_from_slice(&[0, next, current]);
        }
        Self::new(vertices, indices)
    }

    pub fn upright_quad(width: f32, height: f32, color: Color) -> Self {
        let w = width * 0.5;
        Self::new(
            vec![
                Vertex::with_normal_uv(
                    Vec3::new(-w, 0.0, 0.0),
                    Vec3::new(0.0, 0.0, -1.0),
                    Vec2::new(0.0, 1.0),
                    color,
                ),
                Vertex::with_normal_uv(
                    Vec3::new(w, 0.0, 0.0),
                    Vec3::new(0.0, 0.0, -1.0),
                    Vec2::new(1.0, 1.0),
                    color,
                ),
                Vertex::with_normal_uv(
                    Vec3::new(w, height, 0.0),
                    Vec3::new(0.0, 0.0, -1.0),
                    Vec2::new(1.0, 0.0),
                    color,
                ),
                Vertex::with_normal_uv(
                    Vec3::new(-w, height, 0.0),
                    Vec3::new(0.0, 0.0, -1.0),
                    Vec2::new(0.0, 0.0),
                    color,
                ),
            ],
            // These vertices are authored with a -Z normal. Reverse the
            // default XY quad winding so front-face classification and the
            // stored normal agree in native renderers.
            vec![0, 2, 1, 0, 3, 2],
        )
    }

    pub fn crossed_upright_quads(width: f32, height: f32, color: Color) -> Self {
        let w = width * 0.5;
        let vertices = vec![
            Vertex::with_normal_uv(
                Vec3::new(-w, 0.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec2::new(0.0, 1.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(w, 0.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec2::new(1.0, 1.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(w, height, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec2::new(1.0, 0.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(-w, height, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec2::new(0.0, 0.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(0.0, 0.0, -w),
                Vec3::new(-1.0, 0.0, 0.0),
                Vec2::new(0.0, 1.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(0.0, 0.0, w),
                Vec3::new(-1.0, 0.0, 0.0),
                Vec2::new(1.0, 1.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(0.0, height, w),
                Vec3::new(-1.0, 0.0, 0.0),
                Vec2::new(1.0, 0.0),
                color,
            ),
            Vertex::with_normal_uv(
                Vec3::new(0.0, height, -w),
                Vec3::new(-1.0, 0.0, 0.0),
                Vec2::new(0.0, 0.0),
                color,
            ),
        ];
        Self::new(vertices, vec![0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7])
    }

    pub fn tapered_cylinder(
        sides: usize,
        bottom_radius: f32,
        top_radius: f32,
        height: f32,
        color: Color,
    ) -> Self {
        let sides = sides.max(3);
        let ring_vertices = sides + 1;
        let mut vertices = Vec::with_capacity(ring_vertices * 4 + 2);
        let mut indices = Vec::with_capacity(sides * 12);

        // A frustum's side normal is not purely radial unless both radii are
        // equal. Include the surface slope so cones and tapered trunks catch
        // light along their actual silhouette instead of shading as straight
        // cylinders. Near-zero height cannot define a meaningful slope, so
        // retain a finite radial fallback for that degenerate input.
        let side_slope = if height.abs() > 0.000_001 {
            (bottom_radius - top_radius) / height
        } else {
            0.0
        };

        // Duplicate the final side pair at U=1.0. Sharing the U=0 vertices at
        // the wrap would interpolate almost the entire texture across the
        // seam and destabilize derivative-based normal mapping.
        for i in 0..=sides {
            let t = i as f32 / sides as f32;
            let angle = t * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let normal = Vec3::new(cos, side_slope, sin).normalized();
            vertices.push(Vertex::with_normal_uv(
                Vec3::new(cos * bottom_radius, 0.0, sin * bottom_radius),
                normal,
                Vec2::new(t, 1.0),
                color,
            ));
            vertices.push(Vertex::with_normal_uv(
                Vec3::new(cos * top_radius, height, sin * top_radius),
                normal,
                Vec2::new(t, 0.0),
                color,
            ));
        }

        for i in 0..sides {
            let a = i * 2;
            let b = (i + 1) * 2;
            // Counter-clockwise when viewed from outside the frustum. This
            // must agree with the authored radial/slope normals because the
            // native renderer uses front-face classification for two-sided
            // normal orientation.
            indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }

        // Caps need independent rim vertices: sharing the sloped side normals
        // would round a nominally hard edge and can even point a cap vertex
        // against its triangle winding on steep cones.
        let bottom_center = vertices.len();
        vertices.push(Vertex::with_normal_uv(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec2::new(0.5, 0.5),
            color,
        ));
        let top_center = vertices.len();
        vertices.push(Vertex::with_normal_uv(
            Vec3::new(0.0, height, 0.0),
            Vec3::Y,
            Vec2::new(0.5, 0.5),
            color,
        ));

        let bottom_ring = vertices.len();
        for i in 0..=sides {
            let angle = i as f32 / sides as f32 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            vertices.push(Vertex::with_normal_uv(
                Vec3::new(cos * bottom_radius, 0.0, sin * bottom_radius),
                Vec3::Y * -1.0,
                Vec2::new(cos * 0.5 + 0.5, sin * 0.5 + 0.5),
                color,
            ));
        }
        let top_ring = vertices.len();
        for i in 0..=sides {
            let angle = i as f32 / sides as f32 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            vertices.push(Vertex::with_normal_uv(
                Vec3::new(cos * top_radius, height, sin * top_radius),
                Vec3::Y,
                Vec2::new(cos * 0.5 + 0.5, sin * 0.5 + 0.5),
                color,
            ));
        }

        for i in 0..sides {
            indices.extend_from_slice(&[bottom_center, bottom_ring + i, bottom_ring + i + 1]);
            indices.extend_from_slice(&[top_center, top_ring + i + 1, top_ring + i]);
        }

        Self::new(vertices, indices)
    }

    pub fn cone(sides: usize, radius: f32, height: f32, color: Color) -> Self {
        Self::tapered_cylinder(sides, radius, 0.0, height, color)
    }

    pub fn grid(
        width: usize,
        depth: usize,
        cell_size: f32,
        mut height_at: impl FnMut(usize, usize) -> f32,
        color: Color,
    ) -> Self {
        let mut vertices = Vec::with_capacity((width + 1) * (depth + 1));
        let origin_x = width as f32 * cell_size * -0.5;
        let origin_z = depth as f32 * cell_size * -0.5;
        for z in 0..=depth {
            for x in 0..=width {
                let y = height_at(x, z);
                vertices.push(Vertex::with_normal_uv(
                    Vec3::new(
                        origin_x + x as f32 * cell_size,
                        y,
                        origin_z + z as f32 * cell_size,
                    ),
                    Vec3::Y,
                    Vec2::new(
                        x as f32 / width.max(1) as f32,
                        z as f32 / depth.max(1) as f32,
                    ),
                    color,
                ));
            }
        }
        let stride = width + 1;
        let mut indices = Vec::with_capacity(width * depth * 6);
        for z in 0..depth {
            for x in 0..width {
                let a = z * stride + x;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let mut mesh = Self::new(vertices, indices);
        mesh.recalculate_normals();
        mesh
    }

    pub fn recalculate_normals(&mut self) {
        let vertices = Arc::make_mut(&mut self.vertices);
        for vertex in vertices.iter_mut() {
            vertex.normal = Vec3::ZERO;
        }
        for tri in self.indices.as_chunks::<3>().0 {
            let a = vertices[tri[0]].pos;
            let b = vertices[tri[1]].pos;
            let c = vertices[tri[2]].pos;
            let normal = (b - a).cross(c - a).normalized();
            vertices[tri[0]].normal += normal;
            vertices[tri[1]].normal += normal;
            vertices[tri[2]].normal += normal;
        }
        for vertex in vertices.iter_mut() {
            vertex.normal = vertex.normal.normalized();
        }
    }
}

fn vertex_bounds(vertices: &[Vertex]) -> Aabb {
    let Some(first) = vertices.first() else {
        return Aabb::default();
    };
    let mut min = first.pos;
    let mut max = first.pos;
    for vertex in &vertices[1..] {
        min = Vec3::new(
            min.x.min(vertex.pos.x),
            min.y.min(vertex.pos.y),
            min.z.min(vertex.pos.z),
        );
        max = Vec3::new(
            max.x.max(vertex.pos.x),
            max.y.max(vertex.pos.y),
            max.z.max(vertex.pos.z),
        );
    }
    Aabb::new(min, max)
}

fn parse_f32(value: &str, line_number: usize) -> Result<f32, String> {
    value
        .parse()
        .map_err(|_| format!("obj line {} has invalid number", line_number + 1))
}

fn parse_obj_vertex(
    token: &str,
    positions: &[Vec3],
    texcoords: &[Vec2],
    normals: &[Vec3],
    color: Color,
    line_number: usize,
) -> Result<Vertex, String> {
    let mut fields = token.split('/');
    let position = parse_obj_index(
        fields.next().unwrap_or_default(),
        positions.len(),
        line_number,
    )?;
    let texcoord = fields
        .next()
        .filter(|field| !field.is_empty())
        .map(|field| parse_obj_index(field, texcoords.len(), line_number))
        .transpose()?;
    let normal = fields
        .next()
        .filter(|field| !field.is_empty())
        .map(|field| parse_obj_index(field, normals.len(), line_number))
        .transpose()?;

    Ok(Vertex::with_normal_uv(
        positions[position],
        normal.map(|index| normals[index]).unwrap_or(Vec3::ZERO),
        texcoord
            .map(|index| texcoords[index])
            .unwrap_or(Vec2::new(0.0, 0.0)),
        color,
    ))
}

fn parse_obj_index(value: &str, len: usize, line_number: usize) -> Result<usize, String> {
    let raw: isize = value
        .parse()
        .map_err(|_| format!("obj line {} has invalid index", line_number + 1))?;
    if raw == 0 {
        return Err(format!("obj line {} uses zero index", line_number + 1));
    }
    let index = if raw < 0 { len as isize + raw } else { raw - 1 };
    if index < 0 || index >= len as isize {
        return Err(format!("obj line {} index out of range", line_number + 1));
    }
    Ok(index as usize)
}

#[cfg(test)]
mod tests {
    use super::Mesh;
    use crate::{Color, Vec2, Vec3};

    #[test]
    fn obj_loader_triangulates_quad_faces() {
        let mesh = Mesh::from_obj_str(
            "\
v -1 0 -1
v 1 0 -1
v 1 0 1
v -1 0 1
vt 0 0
vt 1 0
vt 1 1
vt 0 1
f 1/1 2/2 3/3 4/4
",
            Color::WHITE,
        )
        .unwrap();

        assert_eq!(mesh.vertices().len(), 4);
        assert_eq!(mesh.indices().len(), 6);
    }

    #[test]
    fn mesh_bounds_cover_vertices() {
        let mesh = Mesh::cube(2.0, Color::WHITE);
        let bounds = mesh.bounds();

        assert!(bounds.contains(crate::Vec3::new(-1.0, -1.0, -1.0)));
        assert!(bounds.contains(crate::Vec3::new(1.0, 1.0, 1.0)));
    }

    #[test]
    fn cube_uses_an_independent_vertex_quad_for_every_face() {
        let color = Color::rgb(37, 91, 143);
        let mesh = Mesh::cube(2.0, color);
        let expected_normals = [
            Vec3::X,
            Vec3::X * -1.0,
            Vec3::Y,
            Vec3::Y * -1.0,
            Vec3::Z,
            Vec3::Z * -1.0,
        ];

        assert_eq!(mesh.vertices().len(), 24);
        assert_eq!(mesh.indices().len(), 36);
        for (face, expected_normal) in mesh
            .vertices()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected_normals)
        {
            assert!(face.iter().all(|vertex| vertex.normal == expected_normal));
            assert!(face.iter().all(|vertex| vertex.color == color));
        }
    }

    #[test]
    fn every_cube_face_covers_the_full_uv_square() {
        let mesh = Mesh::cube(1.0, Color::WHITE);
        let expected = [
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 0.0),
        ];

        for face in mesh.vertices().as_chunks::<4>().0 {
            for uv in expected {
                assert!(
                    face.iter().any(|vertex| vertex.uv == uv),
                    "face is missing UV corner {uv:?}"
                );
            }
        }
    }

    #[test]
    fn cube_indices_are_valid_face_local_and_wound_outward() {
        let mesh = Mesh::cube(2.0, Color::WHITE);

        for triangle in mesh.indices().as_chunks::<3>().0 {
            assert!(triangle.iter().all(|&index| index < mesh.vertices().len()));
            assert_eq!(triangle[0] / 4, triangle[1] / 4);
            assert_eq!(triangle[0] / 4, triangle[2] / 4);

            let a = mesh.vertices()[triangle[0]];
            let b = mesh.vertices()[triangle[1]];
            let c = mesh.vertices()[triangle[2]];
            let geometric_normal = (b.pos - a.pos).cross(c.pos - a.pos).normalized();
            assert!(geometric_normal.dot(a.normal) > 0.999);
            assert_eq!(a.normal, b.normal);
            assert_eq!(a.normal, c.normal);
        }
    }

    #[test]
    fn cube_bounds_use_the_absolute_size() {
        let positive = Mesh::cube(3.0, Color::WHITE).bounds();
        let negative = Mesh::cube(-3.0, Color::WHITE).bounds();
        let expected_min = Vec3::new(-1.5, -1.5, -1.5);
        let expected_max = Vec3::new(1.5, 1.5, 1.5);

        assert_eq!(positive.min, expected_min);
        assert_eq!(positive.max, expected_max);
        assert_eq!(negative.min, expected_min);
        assert_eq!(negative.max, expected_max);
    }

    #[test]
    fn beveled_cube_preserves_bounds_and_adds_edge_geometry() {
        let mesh = Mesh::beveled_cube(2.0, 0.15, Color::WHITE);
        let bounds = mesh.bounds();

        assert_eq!(mesh.vertices().len(), 96);
        assert_eq!(mesh.indices().len(), 324);
        assert!(bounds.contains(crate::Vec3::new(-1.0, 0.0, 0.0)));
        assert!(bounds.contains(crate::Vec3::new(1.0, 0.0, 0.0)));
        assert!(mesh.vertices().iter().any(|vertex| {
            vertex.normal.x.abs() > 0.1
                && vertex.normal.y.abs() > 0.1
                && vertex.normal.z.abs() > 0.1
        }));
    }

    #[test]
    fn tapered_cylinder_builds_closed_silhouette() {
        let mesh = Mesh::tapered_cylinder(8, 0.5, 0.2, 1.5, Color::WHITE);
        let bounds = mesh.bounds();

        assert_eq!(mesh.vertices().len(), 38);
        assert_eq!(mesh.indices().len(), 96);
        assert!(bounds.contains(crate::Vec3::new(-0.5, 0.0, 0.0)));
        assert!(bounds.contains(crate::Vec3::new(0.5, 1.5, 0.0)));
        assert!(mesh.vertices()[0].normal.y > 0.0);
        assert_eq!(mesh.vertices()[0].normal, mesh.vertices()[1].normal);
        assert!((mesh.vertices()[0].uv.x - 0.0).abs() < f32::EPSILON);
        assert!((mesh.vertices()[16].uv.x - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn cone_builds_pointed_top() {
        let mesh = Mesh::cone(6, 0.75, 1.25, Color::WHITE);
        let bounds = mesh.bounds();

        assert_eq!(mesh.vertices().len(), 30);
        assert_eq!(mesh.indices().len(), 72);
        assert!(bounds.contains(crate::Vec3::new(0.75, 0.0, 0.0)));
        assert!(bounds.contains(crate::Vec3::new(0.0, 1.25, 0.0)));
    }

    #[test]
    fn disc_builds_planar_triangle_fan() {
        let mesh = Mesh::disc(12, 0.75, Color::WHITE);
        let bounds = mesh.bounds();

        assert_eq!(mesh.vertices().len(), 13);
        assert_eq!(mesh.indices().len(), 36);
        assert!(bounds.contains(crate::Vec3::new(0.75, 0.0, 0.0)));
        assert_eq!(bounds.min.y, 0.0);
        assert_eq!(bounds.max.y, 0.0);
    }

    #[test]
    fn planar_primitive_winding_matches_every_authored_vertex_normal() {
        for (name, mesh) in [
            ("plane", Mesh::plane(2.0, Color::WHITE)),
            ("upright_quad", Mesh::upright_quad(2.0, 1.5, Color::WHITE)),
            (
                "crossed_upright_quads",
                Mesh::crossed_upright_quads(2.0, 1.5, Color::WHITE),
            ),
        ] {
            for triangle in mesh.indices().as_chunks::<3>().0 {
                let a = mesh.vertices()[triangle[0]];
                let b = mesh.vertices()[triangle[1]];
                let c = mesh.vertices()[triangle[2]];
                let geometric = (b.pos - a.pos).cross(c.pos - a.pos);
                let authored = a.normal + b.normal + c.normal;
                assert!(
                    geometric.dot(authored) > 0.0,
                    "{name} triangle {triangle:?} is wound against its authored normals"
                );
            }
        }
    }

    #[test]
    fn generated_primitive_winding_matches_authored_normals() {
        let meshes = [
            ("cube", Mesh::cube(2.0, Color::WHITE)),
            ("beveled_cube", Mesh::beveled_cube(2.0, 0.15, Color::WHITE)),
            ("plane", Mesh::plane(2.0, Color::WHITE)),
            ("disc", Mesh::disc(12, 0.75, Color::WHITE)),
            ("upright_quad", Mesh::upright_quad(2.0, 1.5, Color::WHITE)),
            (
                "crossed_upright_quads",
                Mesh::crossed_upright_quads(2.0, 1.5, Color::WHITE),
            ),
            (
                "tapered_cylinder",
                Mesh::tapered_cylinder(12, 0.7, 0.25, 1.8, Color::WHITE),
            ),
            (
                "grid",
                Mesh::grid(3, 4, 0.5, |x, z| (x + z) as f32 * 0.03, Color::WHITE),
            ),
        ];

        for (name, mesh) in meshes {
            for triangle in mesh.indices().as_chunks::<3>().0 {
                let a = mesh.vertices()[triangle[0]];
                let b = mesh.vertices()[triangle[1]];
                let c = mesh.vertices()[triangle[2]];
                let geometric = (b.pos - a.pos).cross(c.pos - a.pos);
                if geometric.len() <= 0.000_001 {
                    continue;
                }
                let authored = a.normal + b.normal + c.normal;
                assert!(
                    geometric.dot(authored) > 0.0,
                    "{name} triangle {triangle:?} is wound against its authored normals"
                );
            }
        }
    }

    #[test]
    fn crossed_upright_quads_build_vegetation_billboard() {
        let mesh = Mesh::crossed_upright_quads(1.0, 1.25, Color::WHITE);
        let bounds = mesh.bounds();

        assert_eq!(mesh.vertices().len(), 8);
        assert_eq!(mesh.indices().len(), 12);
        assert!(bounds.contains(crate::Vec3::new(-0.5, 0.0, 0.0)));
        assert!(bounds.contains(crate::Vec3::new(0.0, 1.25, 0.5)));
    }
}
