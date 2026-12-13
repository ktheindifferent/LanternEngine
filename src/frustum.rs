use crate::{Aabb, Mat4, Vec3};

#[cfg(feature = "rustv")]
#[path = "rustv/frustum.rs"]
mod port;
#[cfg(feature = "rustv")]
pub use port::transform_aabb;

#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
}

#[cfg(not(feature = "rustv"))]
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

#[cfg(not(feature = "rustv"))]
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

    /// Tests local-space bounds after applying an arbitrary model transform.
    ///
    /// This is useful for visibility gating before a draw or auxiliary camera
    /// is built. It deliberately accepts the same [`Mat4`] used by scene
    /// submission so gameplay and renderer culling cannot disagree about a
    /// rotated, scaled, or mirrored object's world bounds.
    pub fn intersects_transformed_aabb(self, bounds: Aabb, transform: Mat4) -> bool {
        self.intersects_aabb(transform_aabb(bounds, transform))
    }
}

#[cfg(not(feature = "rustv"))]
/// Returns the world-axis-aligned enclosure of `bounds` after `transform`.
///
/// Perspective matrices are supported by dividing transformed corners by w,
/// though the common use is an affine model transform.
pub fn transform_aabb(bounds: Aabb, transform: Mat4) -> Aabb {
    // Model transforms are affine. Transforming their center once and the
    // half-extents by the absolute linear matrix produces the exact same
    // enclosure as visiting all eight corners, with substantially less work
    // in scene submission's per-instance culling path. Retain the corner path
    // for the documented perspective-matrix case.
    if transform.m[3][0] == 0.0
        && transform.m[3][1] == 0.0
        && transform.m[3][2] == 0.0
        && transform.m[3][3] == 1.0
    {
        let center = transformed_point(transform, bounds.center());
        let half = (bounds.max - bounds.min) * 0.5;
        let extent = Vec3::new(
            transform.m[0][0].abs() * half.x
                + transform.m[0][1].abs() * half.y
                + transform.m[0][2].abs() * half.z,
            transform.m[1][0].abs() * half.x
                + transform.m[1][1].abs() * half.y
                + transform.m[1][2].abs() * half.z,
            transform.m[2][0].abs() * half.x
                + transform.m[2][1].abs() * half.y
                + transform.m[2][2].abs() * half.z,
        );
        return Aabb::new(center - extent, center + extent);
    }

    let mut corners = bounds.corners().into_iter();
    let first = transformed_point(transform, corners.next().unwrap_or(Vec3::ZERO));
    let mut min = first;
    let mut max = first;
    for corner in corners {
        let point = transformed_point(transform, corner);
        min = Vec3::new(min.x.min(point.x), min.y.min(point.y), min.z.min(point.z));
        max = Vec3::new(max.x.max(point.x), max.y.max(point.y), max.z.max(point.z));
    }
    Aabb::new(min, max)
}

#[cfg(not(feature = "rustv"))]
fn transformed_point(transform: Mat4, point: Vec3) -> Vec3 {
    let point = transform.transform_point(point);
    if point[3].abs() > 0.0001 {
        Vec3::new(
            point[0] / point[3],
            point[1] / point[3],
            point[2] / point[3],
        )
    } else {
        Vec3::new(point[0], point[1], point[2])
    }
}

#[cfg(test)]
mod tests {
    use super::{Frustum, transform_aabb};
    use crate::{Aabb, Camera3D, Mat4, Vec3};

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

    #[test]
    fn transformed_bounds_enclose_rotated_scaled_and_mirrored_corners() {
        let bounds = Aabb::from_center_size(Vec3::ZERO, Vec3::new(2.0, 4.0, 6.0));
        let transform = Mat4::translation(Vec3::new(5.0, 1.0, -2.0))
            * Mat4::rotation_y(std::f32::consts::FRAC_PI_2)
            * Mat4::scale(Vec3::new(-2.0, 0.5, 1.5));
        let transformed = transform_aabb(bounds, transform);

        for corner in bounds.corners() {
            let point = transform.transform_point(corner);
            let point = Vec3::new(point[0], point[1], point[2]);
            assert!(transformed.contains(point));
        }
        assert!((transformed.center().x - 5.0).abs() < 0.0001);
        assert!((transformed.center().y - 1.0).abs() < 0.0001);
        assert!((transformed.center().z + 2.0).abs() < 0.0001);
    }

    #[test]
    fn transformed_frustum_test_matches_explicit_world_bounds() {
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let frustum = Frustum::from_matrix(camera.view_projection(1.0));
        let local = Aabb::from_center_size(Vec3::ZERO, Vec3::new(2.0, 1.0, 0.2));
        let transform = Mat4::translation(Vec3::new(0.0, 0.0, -2.0))
            * Mat4::rotation_y(std::f32::consts::FRAC_PI_4);

        assert_eq!(
            frustum.intersects_transformed_aabb(local, transform),
            frustum.intersects_aabb(transform_aabb(local, transform))
        );
    }
}
