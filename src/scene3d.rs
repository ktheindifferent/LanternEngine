use crate::{Aabb, Mat4, Material, Mesh, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform3D {
    pub position: Vec3,
    pub rotation: Vec3,
    pub scale: Vec3,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Vec3::ZERO,
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
    }
}

impl Transform3D {
    pub fn from_position(position: Vec3) -> Self {
        Self {
            position,
            ..Self::default()
        }
    }

    pub fn matrix(self) -> Mat4 {
        Mat4::translation(self.position)
            * Mat4::rotation_y(self.rotation.y)
            * Mat4::rotation_x(self.rotation.x)
            * Mat4::rotation_z(self.rotation.z)
            * Mat4::scale(self.scale)
    }

    pub fn transform_bounds(self, bounds: Aabb) -> Aabb {
        let matrix = self.matrix();
        let mut corners = bounds.corners().into_iter();
        let first = corners.next().unwrap_or(Vec3::ZERO);
        let first = to_vec3(matrix.transform_point(first));
        let mut min = first;
        let mut max = first;
        for corner in corners {
            let point = to_vec3(matrix.transform_point(corner));
            min = Vec3::new(min.x.min(point.x), min.y.min(point.y), min.z.min(point.z));
            max = Vec3::new(max.x.max(point.x), max.y.max(point.y), max.z.max(point.z));
        }
        Aabb::new(min, max)
    }
}

pub struct MeshInstance<'a> {
    pub mesh: &'a Mesh,
    pub transform: Transform3D,
    pub material: Material<'a>,
}

impl<'a> MeshInstance<'a> {
    pub fn new(mesh: &'a Mesh, transform: Transform3D, material: Material<'a>) -> Self {
        Self {
            mesh,
            transform,
            material,
        }
    }

    pub fn world_bounds(&self) -> Aabb {
        self.transform.transform_bounds(self.mesh.bounds())
    }
}

fn to_vec3(v: [f32; 4]) -> Vec3 {
    if v[3].abs() > 0.0001 {
        Vec3::new(v[0] / v[3], v[1] / v[3], v[2] / v[3])
    } else {
        Vec3::new(v[0], v[1], v[2])
    }
}

#[derive(Default)]
pub struct Scene3D<'a> {
    instances: Vec<MeshInstance<'a>>,
}

impl<'a> Scene3D<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, instance: MeshInstance<'a>) {
        self.instances.push(instance);
    }

    pub fn clear(&mut self) {
        self.instances.clear();
    }

    pub fn instances(&self) -> &[MeshInstance<'a>] {
        &self.instances
    }
}

#[cfg(test)]
mod tests {
    use super::Transform3D;
    use crate::{Aabb, Vec3};

    #[test]
    fn transform_matrix_moves_points() {
        let transform = Transform3D::from_position(Vec3::new(2.0, 3.0, 4.0));
        let point = transform.matrix().transform_point(Vec3::ZERO);

        assert_eq!(point[0], 2.0);
        assert_eq!(point[1], 3.0);
        assert_eq!(point[2], 4.0);
    }

    #[test]
    fn transform_bounds_moves_box() {
        let transform = Transform3D::from_position(Vec3::new(2.0, 0.0, 0.0));
        let bounds = transform
            .transform_bounds(Aabb::from_center_size(Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0)));

        assert!(bounds.contains(Vec3::new(1.0, 0.0, 0.0)));
        assert!(bounds.contains(Vec3::new(3.0, 0.0, 0.0)));
    }
}
