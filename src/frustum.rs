use crate::{Aabb, Mat4, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
}

impl Plane {
    pub fn new(a: f32, b: f32, c: f32, d: f32) -> Self {
        let normal = Vec3::new(a, b, c);
        let len = normal.len();
        if len > 0.0001 {
            Self {
                normal: normal / len,
                d: d / len,
            }
        } else {
            Self { normal, d }
        }
    }

    pub fn distance(self, point: Vec3) -> f32 {
        self.normal.dot(point) + self.d
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    planes: [Plane; 6],
}

impl Frustum {
    pub fn from_matrix(matrix: Mat4) -> Self {
        let m = matrix.m;
        Self {
            planes: [
                Plane::new(
                    m[3][0] + m[0][0],
                    m[3][1] + m[0][1],
                    m[3][2] + m[0][2],
                    m[3][3] + m[0][3],
                ),
                Plane::new(
                    m[3][0] - m[0][0],
                    m[3][1] - m[0][1],
                    m[3][2] - m[0][2],
                    m[3][3] - m[0][3],
                ),
                Plane::new(
                    m[3][0] + m[1][0],
                    m[3][1] + m[1][1],
                    m[3][2] + m[1][2],
                    m[3][3] + m[1][3],
                ),
                Plane::new(
                    m[3][0] - m[1][0],
                    m[3][1] - m[1][1],
                    m[3][2] - m[1][2],
                    m[3][3] - m[1][3],
                ),
                Plane::new(
                    m[3][0] + m[2][0],
                    m[3][1] + m[2][1],
                    m[3][2] + m[2][2],
                    m[3][3] + m[2][3],
                ),
                Plane::new(
                    m[3][0] - m[2][0],
                    m[3][1] - m[2][1],
                    m[3][2] - m[2][2],
                    m[3][3] - m[2][3],
                ),
            ],
        }
    }

    pub fn intersects_aabb(self, bounds: Aabb) -> bool {
        for plane in self.planes {
            let p = Vec3::new(
                if plane.normal.x >= 0.0 {
                    bounds.max.x
                } else {
                    bounds.min.x
                },
                if plane.normal.y >= 0.0 {
                    bounds.max.y
                } else {
                    bounds.min.y
                },
                if plane.normal.z >= 0.0 {
                    bounds.max.z
                } else {
                    bounds.min.z
                },
            );
            if plane.distance(p) < 0.0 {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Frustum;
    use crate::{Aabb, Camera3D, Vec3};

    #[test]
    fn frustum_accepts_forward_box_and_rejects_far_side_box() {
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let frustum = Frustum::from_matrix(camera.view_projection(1.0));

        assert!(
            frustum.intersects_aabb(Aabb::from_center_size(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)))
        );
        assert!(!frustum.intersects_aabb(Aabb::from_center_size(
            Vec3::new(500.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0)
        )));
    }
}
