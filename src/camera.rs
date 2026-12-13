#[cfg(feature = "rustv")]
pub use crate::rustv::camera::cast_grid_ray;
#[cfg(not(feature = "rustv"))]
use crate::{Mat4, Ray3};
use crate::{Vec2, Vec3};

#[derive(Clone, Copy)]
pub struct Camera2D {
    pub pos: Vec2,
    pub angle: f32,
    pub fov: f32,
}

#[cfg(not(feature = "rustv"))]
impl Camera2D {
    pub fn forward(self) -> Vec2 {
        Vec2::new(self.angle.cos(), self.angle.sin())
    }

    pub fn right(self) -> Vec2 {
        Vec2::new(-self.angle.sin(), self.angle.cos())
    }

    pub fn ray_dir(self, column: usize, width: usize) -> Vec2 {
        let camera = (column as f32 / width.max(1) as f32 - 0.5) * self.fov;
        let angle = self.angle + camera;
        Vec2::new(angle.cos(), angle.sin())
    }

    pub fn project_x(self, pos: Vec2, width: usize) -> Option<(i32, f32, f32)> {
        let rel = pos - self.pos;
        let depth = rel.dot(self.forward());
        if depth <= 0.05 {
            return None;
        }
        let lateral = rel.dot(self.right());
        let x = (width as f32 * 0.5 + (lateral / depth) * width as f32 / self.fov) as i32;
        Some((x, depth, lateral))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Camera3D {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 70.0_f32.to_radians(),
            near: 0.05,
            far: 500.0,
        }
    }
}

#[cfg(not(feature = "rustv"))]
impl Camera3D {
    pub fn forward(self) -> Vec3 {
        let pitch = self.pitch.clamp(-1.5, 1.5);
        Vec3::new(
            self.yaw.sin() * pitch.cos(),
            pitch.sin(),
            -self.yaw.cos() * pitch.cos(),
        )
        .normalized()
    }

    pub fn right(self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalized()
    }

    pub fn up(self) -> Vec3 {
        self.right().cross(self.forward()).normalized()
    }

    pub fn view_matrix(self) -> Mat4 {
        Mat4::look_at(self.pos, self.pos + self.forward(), Vec3::Y)
    }

    pub fn projection_matrix(self, aspect: f32) -> Mat4 {
        Mat4::perspective(self.fov_y, aspect, self.near, self.far)
    }

    pub fn view_projection(self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Builds a world-space ray through a logical viewport position.
    ///
    /// The position origin is the viewport's top-left corner, matching native
    /// mouse and file-drop coordinates after the caller subtracts the
    /// viewport origin. Invalid or zero-sized viewports return None.
    pub fn screen_ray(self, position: Vec2, viewport_size: Vec2) -> Option<Ray3> {
        if !position.is_finite()
            || !viewport_size.is_finite()
            || viewport_size.x <= 0.0
            || viewport_size.y <= 0.0
            || !self.fov_y.is_finite()
            || self.fov_y <= 0.0
        {
            return None;
        }
        let normalized_x = position.x / viewport_size.x * 2.0 - 1.0;
        let normalized_y = 1.0 - position.y / viewport_size.y * 2.0;
        let half_height = (self.fov_y * 0.5).tan();
        if !half_height.is_finite() {
            return None;
        }
        let half_width = half_height * viewport_size.x / viewport_size.y;
        let direction = self.forward()
            + self.right() * (normalized_x * half_width)
            + self.up() * (normalized_y * half_height);
        direction
            .is_finite()
            .then(|| Ray3::new(self.pos, direction))
    }

    pub fn add_mouse_look(&mut self, dx: f32, dy: f32, sensitivity: f32) {
        self.yaw += dx * sensitivity;
        self.pitch = (self.pitch - dy * sensitivity).clamp(-1.5, 1.5);
    }
}

#[derive(Clone, Copy)]
pub struct RayHit {
    pub dist: f32,
    pub wall_u: f32,
    pub cell: u8,
    pub side: bool,
}

#[cfg(not(feature = "rustv"))]
pub fn cast_grid_ray(
    origin: Vec2,
    dir: Vec2,
    max_steps: usize,
    mut cell_at: impl FnMut(i32, i32) -> u8,
) -> RayHit {
    let mut map_x = origin.x.floor() as i32;
    let mut map_y = origin.y.floor() as i32;
    let delta_x = if dir.x == 0.0 {
        1e30
    } else {
        (1.0 / dir.x).abs()
    };
    let delta_y = if dir.y == 0.0 {
        1e30
    } else {
        (1.0 / dir.y).abs()
    };
    let (step_x, mut side_x) = if dir.x < 0.0 {
        (-1, (origin.x - map_x as f32) * delta_x)
    } else {
        (1, (map_x as f32 + 1.0 - origin.x) * delta_x)
    };
    let (step_y, mut side_y) = if dir.y < 0.0 {
        (-1, (origin.y - map_y as f32) * delta_y)
    } else {
        (1, (map_y as f32 + 1.0 - origin.y) * delta_y)
    };

    let mut side = false;
    let mut cell = 0;
    for _ in 0..max_steps {
        if side_x < side_y {
            side_x += delta_x;
            map_x += step_x;
            side = false;
        } else {
            side_y += delta_y;
            map_y += step_y;
            side = true;
        }
        cell = cell_at(map_x, map_y);
        if cell != 0 {
            break;
        }
    }

    let dist = if !side {
        (map_x as f32 - origin.x + (1 - step_x) as f32 / 2.0) / dir.x
    } else {
        (map_y as f32 - origin.y + (1 - step_y) as f32 / 2.0) / dir.y
    }
    .abs()
    .max(0.001);
    let wall = if !side {
        origin.y + dist * dir.y
    } else {
        origin.x + dist * dir.x
    };
    RayHit {
        dist,
        wall_u: wall.fract(),
        cell,
        side,
    }
}

#[cfg(test)]
mod tests {
    use super::Camera3D;
    use crate::{Vec2, Vec3};

    #[test]
    fn center_screen_ray_matches_camera_forward() {
        let camera = Camera3D {
            pos: Vec3::new(4.0, 2.0, -3.0),
            yaw: 0.7,
            pitch: -0.2,
            ..Camera3D::default()
        };
        let ray = camera
            .screen_ray(Vec2::new(640.0, 360.0), Vec2::new(1280.0, 720.0))
            .expect("valid viewport ray");

        assert_eq!(ray.origin, camera.pos);
        assert!((ray.dir - camera.forward()).len() < 0.000_01);
    }

    #[test]
    fn screen_ray_tracks_viewport_corners_and_rejects_invalid_sizes() {
        let camera = Camera3D::default();
        let top_left = camera
            .screen_ray(Vec2::new(0.0, 0.0), Vec2::new(800.0, 600.0))
            .expect("top-left ray");
        let bottom_right = camera
            .screen_ray(Vec2::new(800.0, 600.0), Vec2::new(800.0, 600.0))
            .expect("bottom-right ray");

        assert!(top_left.dir.x < 0.0);
        assert!(top_left.dir.y > 0.0);
        assert!(bottom_right.dir.x > 0.0);
        assert!(bottom_right.dir.y < 0.0);
        assert!(
            camera
                .screen_ray(Vec2::new(0.0, 0.0), Vec2::new(0.0, 600.0))
                .is_none()
        );
    }
}
