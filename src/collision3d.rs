use crate::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray3 {
    pub origin: Vec3,
    pub dir: Vec3,
}

#[cfg(not(feature = "rustv"))]
impl Ray3 {
    pub fn new(origin: Vec3, dir: Vec3) -> Self {
        Self {
            origin,
            dir: dir.normalized(),
        }
    }

    pub fn point_at(self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }
}

#[cfg(not(feature = "rustv"))]
impl Aabb {
    pub fn from_center_size(center: Vec3, size: Vec3) -> Self {
        let half = size * 0.5;
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn translated(self, offset: Vec3) -> Self {
        Self {
            min: self.min + offset,
            max: self.max + offset,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: Vec3::new(
                self.min.x.min(other.min.x),
                self.min.y.min(other.min.y),
                self.min.z.min(other.min.z),
            ),
            max: Vec3::new(
                self.max.x.max(other.max.x),
                self.max.y.max(other.max.y),
                self.max.z.max(other.max.z),
            ),
        }
    }

    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn size(self) -> Vec3 {
        self.max - self.min
    }

    pub fn corners(self) -> [Vec3; 8] {
        [
            Vec3::new(self.min.x, self.min.y, self.min.z),
            Vec3::new(self.max.x, self.min.y, self.min.z),
            Vec3::new(self.min.x, self.max.y, self.min.z),
            Vec3::new(self.max.x, self.max.y, self.min.z),
            Vec3::new(self.min.x, self.min.y, self.max.z),
            Vec3::new(self.max.x, self.min.y, self.max.z),
            Vec3::new(self.min.x, self.max.y, self.max.z),
            Vec3::new(self.max.x, self.max.y, self.max.z),
        ]
    }

    pub fn contains(self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.y >= self.min.y
            && point.z >= self.min.z
            && point.x <= self.max.x
            && point.y <= self.max.y
            && point.z <= self.max.z
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    pub fn ray_intersection(self, ray: Ray3, max_dist: f32) -> Option<f32> {
        let mut t_min: f32 = 0.0;
        let mut t_max = max_dist;
        for axis in 0..3 {
            let origin = component(ray.origin, axis);
            let dir = component(ray.dir, axis);
            let min = component(self.min, axis);
            let max = component(self.max, axis);
            if dir.abs() < 0.00001 {
                if origin < min || origin > max {
                    return None;
                }
                continue;
            }
            let inv = 1.0 / dir;
            let mut t1 = (min - origin) * inv;
            let mut t2 = (max - origin) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
        Some(t_min)
    }
}

impl Default for Aabb {
    fn default() -> Self {
        Self {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        }
    }
}

pub fn resolve_aabb_move(
    bounds: Aabb,
    delta: Vec3,
    colliders: impl IntoIterator<Item = Aabb>,
) -> Vec3 {
    let colliders: Vec<Aabb> = colliders.into_iter().collect();
    let mut resolved = Vec3::ZERO;
    for axis in 0..3 {
        let step = set_component(Vec3::ZERO, axis, component(delta, axis));
        let moved = bounds.translated(resolved + step);
        if colliders.iter().any(|collider| moved.intersects(*collider)) {
            continue;
        }
        resolved += step;
    }
    resolved
}

fn component(v: Vec3, axis: usize) -> f32 {
    match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn set_component(mut v: Vec3, axis: usize, value: f32) -> Vec3 {
    match axis {
        0 => v.x = value,
        1 => v.y = value,
        _ => v.z = value,
    }
    v
}

#[cfg(test)]
mod tests {
    use super::{Aabb, Ray3, resolve_aabb_move};
    use crate::Vec3;

    #[test]
    fn ray_hits_aabb() {
        let aabb = Aabb::from_center_size(Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0));
        let ray = Ray3::new(Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, -1.0));

        assert!((aabb.ray_intersection(ray, 10.0).unwrap() - 4.0).abs() < 0.01);
    }

    #[test]
    fn resolver_blocks_colliding_axis() {
        let player = Aabb::from_center_size(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0));
        let wall = Aabb::from_center_size(Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 2.0));
        let resolved = resolve_aabb_move(player, Vec3::new(2.0, 0.0, 1.0), [wall]);

        assert_eq!(resolved.x, 0.0);
        assert_eq!(resolved.z, 1.0);
    }

    #[test]
    fn aabb_union_contains_both_boxes() {
        let a = Aabb::new(Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0));
        let b = Aabb::new(Vec3::new(0.0, -2.0, 0.5), Vec3::new(3.0, 0.0, 2.0));
        let union = a.union(b);

        assert!(union.contains(a.min));
        assert!(union.contains(a.max));
        assert!(union.contains(b.min));
        assert!(union.contains(b.max));
    }
}
