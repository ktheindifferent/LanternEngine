use super::*;
use crate::{Aabb, Ray3, Vec3};

impl From<Ray3> for rv_Ray {
    fn from(ray: Ray3) -> Self {
        Self {
            p_origin: ray.origin.into(),
            p_dir: ray.dir.into(),
        }
    }
}

impl From<rv_Ray> for Ray3 {
    fn from(ray: rv_Ray) -> Self {
        // The direction has already been normalized by RustV.
        Self {
            origin: ray.p_origin.into(),
            dir: ray.p_dir.into(),
        }
    }
}

impl From<Aabb> for rv_Bounds {
    fn from(bounds: Aabb) -> Self {
        Self {
            p_min: bounds.min.into(),
            p_max: bounds.max.into(),
        }
    }
}

impl From<rv_Bounds> for Aabb {
    fn from(bounds: rv_Bounds) -> Self {
        Self::new(bounds.p_min.into(), bounds.p_max.into())
    }
}

impl Ray3 {
    pub fn new(origin: Vec3, dir: Vec3) -> Self {
        rv_ray(origin.into(), dir.into()).into()
    }
    pub fn point_at(self, t: f32) -> Vec3 {
        rv_point_at(self.into(), t).into()
    }
}

impl Aabb {
    pub fn from_center_size(center: Vec3, size: Vec3) -> Self {
        rv_from_center_size(center.into(), size.into()).into()
    }
    pub fn translated(self, offset: Vec3) -> Self {
        rv_translated(self.into(), offset.into()).into()
    }
    pub fn union(self, other: Self) -> Self {
        rv_bounds_union(self.into(), other.into()).into()
    }
    pub fn center(self) -> Vec3 {
        rv_center(self.into()).into()
    }
    pub fn size(self) -> Vec3 {
        rv_size(self.into()).into()
    }
    pub fn corners(self) -> [Vec3; 8] {
        std::array::from_fn(|i| rv_corner(self.into(), i as u64).into())
    }
    pub fn contains(self, point: Vec3) -> bool {
        rv_contains(self.into(), point.into())
    }
    pub fn intersects(self, other: Self) -> bool {
        rv_intersects(self.into(), other.into())
    }
    pub fn ray_intersection(self, ray: Ray3, max_dist: f32) -> Option<f32> {
        let hit = rv_ray_intersection(self.into(), ray.into(), max_dist);
        hit.p_found.then_some(hit.p_distance)
    }
}
