use super::*;
use crate::camera::RayHit;
use crate::{Camera2D, Camera3D, Mat4, Ray3, Vec2, Vec3};

impl From<Camera3D> for rv_View {
    fn from(c: Camera3D) -> Self {
        Self {
            p_pos: c.pos.into(),
            p_yaw: c.yaw,
            p_pitch: c.pitch,
            p_fov_y: c.fov_y,
            p_near: c.near,
            p_far: c.far,
        }
    }
}

impl Camera2D {
    pub fn forward(self) -> Vec2 {
        rv_forward2(self.angle).into()
    }
    pub fn right(self) -> Vec2 {
        rv_right2(self.angle).into()
    }
    pub fn ray_dir(self, column: usize, width: usize) -> Vec2 {
        rv_ray_dir(self.angle, self.fov, column as u64, width as u64).into()
    }
    pub fn project_x(self, pos: Vec2, width: usize) -> Option<(i32, f32, f32)> {
        let p = rv_project_x(
            self.pos.into(),
            self.angle,
            self.fov,
            pos.into(),
            width as u64,
        );
        p.p_visible
            .then_some((p.p_x as i32, p.p_depth, p.p_lateral))
    }
}

impl Camera3D {
    pub fn forward(self) -> Vec3 {
        rv_forward3(self.into()).into()
    }
    pub fn right(self) -> Vec3 {
        rv_right3(self.into()).into()
    }
    pub fn up(self) -> Vec3 {
        rv_up3(self.into()).into()
    }
    pub fn view_matrix(self) -> Mat4 {
        rv_view_matrix(self.into()).into()
    }
    pub fn projection_matrix(self, aspect: f32) -> Mat4 {
        rv_projection_matrix(self.into(), aspect).into()
    }
    pub fn view_projection(self, aspect: f32) -> Mat4 {
        rv_view_projection(self.into(), aspect).into()
    }
    /// Builds a world-space ray from a top-left-relative logical viewport position.
    /// Invalid or zero-sized viewports return None.
    pub fn screen_ray(self, position: Vec2, viewport_size: Vec2) -> Option<Ray3> {
        let r = rv_screen_ray(self.into(), position.into(), viewport_size.into());
        r.p_valid.then(|| r.p_value.into())
    }
    pub fn add_mouse_look(&mut self, dx: f32, dy: f32, sensitivity: f32) {
        let v = rv_mouse_look((*self).into(), dx, dy, sensitivity);
        self.yaw = v.p_x;
        self.pitch = v.p_y;
    }
}

pub fn cast_grid_ray(
    origin: Vec2,
    dir: Vec2,
    max_steps: usize,
    mut cell_at: impl FnMut(i32, i32) -> u8,
) -> RayHit {
    let origin = origin.into();
    let dir = dir.into();
    let mut trace = rv_grid_start(origin, dir);
    let mut cell = 0;
    for _ in 0..max_steps {
        trace = rv_grid_step(trace);
        cell = cell_at(trace.p_x.p_cell as i32, trace.p_y.p_cell as i32);
        if cell != 0 {
            break;
        }
    }
    let result = rv_grid_hit(trace, origin, dir);
    RayHit {
        dist: result.p_x,
        wall_u: result.p_y,
        cell,
        side: trace.p_side,
    }
}
