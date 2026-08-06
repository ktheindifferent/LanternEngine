use crate::{Mat4, Vec2, Vec3};

#[derive(Clone, Copy)]
pub struct Camera2D {
    pub pos: Vec2,
    pub angle: f32,
    pub fov: f32,
}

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

    pub fn add_mouse_look(&mut self, dx: i32, dy: i32, sensitivity: f32) {
        self.yaw += dx as f32 * sensitivity;
        self.pitch = (self.pitch - dy as f32 * sensitivity).clamp(-1.5, 1.5);
    }
}

#[derive(Clone, Copy)]
pub struct RayHit {
    pub dist: f32,
    pub wall_u: f32,
    pub cell: u8,
    pub side: bool,
}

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
