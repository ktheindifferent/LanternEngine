use super::{Aabb, Frustum, Mat4, Plane, Vec3};
use crate::rustv::*;

impl From<rv_Plane> for Plane {
    fn from(p: rv_Plane) -> Self {
        Self {
            normal: p.p_normal.into(),
            d: p.p_d,
        }
    }
}

impl From<Plane> for rv_Plane {
    fn from(p: Plane) -> Self {
        Self {
            p_normal: p.normal.into(),
            p_d: p.d,
        }
    }
}

impl Plane {
    pub fn new(a: f32, b: f32, c: f32, d: f32) -> Self {
        rv_plane(a, b, c, d).into()
    }
    pub fn distance(self, point: Vec3) -> f32 {
        rv_plane_distance(self.into(), point.into())
    }
}

impl From<Frustum> for rv_Planes {
    #[inline]
    fn from(f: Frustum) -> Self {
        let [p_left, p_right, p_bottom, p_top, p_near, p_far] = f.planes.map(Into::into);
        Self {
            p_left,
            p_right,
            p_bottom,
            p_top,
            p_near,
            p_far,
        }
    }
}

impl Frustum {
    pub fn from_matrix(matrix: Mat4) -> Self {
        let p = rv_frustum(matrix.into());
        Self {
            planes: [p.p_left, p.p_right, p.p_bottom, p.p_top, p.p_near, p.p_far].map(Into::into),
        }
    }
    pub fn intersects_aabb(self, bounds: Aabb) -> bool {
        rv_visible(self.into(), bounds.into())
    }
    /// Tests local-space bounds with the model transform used for drawing.
    pub fn intersects_transformed_aabb(self, bounds: Aabb, transform: Mat4) -> bool {
        rv_visible_transformed(self.into(), bounds.into(), transform.into())
    }
}

/// Returns the axis-aligned enclosure after affine or perspective transformation.
pub fn transform_aabb(bounds: Aabb, transform: Mat4) -> Aabb {
    rv_transform_bounds(bounds.into(), transform.into()).into()
}
