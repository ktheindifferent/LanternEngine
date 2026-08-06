use crate::{Camera3D, Input, Key, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct FirstPersonController {
    pub velocity: Vec3,
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub mouse_sensitivity: f32,
    pub eye_height: f32,
    pub grounded: bool,
}

impl Default for FirstPersonController {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            walk_speed: 4.0,
            sprint_speed: 6.5,
            jump_speed: 5.0,
            gravity: 14.0,
            mouse_sensitivity: 0.003,
            eye_height: 1.65,
            grounded: true,
        }
    }
}

impl FirstPersonController {
    pub fn update(
        &mut self,
        input: &Input,
        camera: &mut Camera3D,
        dt: f32,
        ground_height: impl Fn(Vec3) -> f32,
        blocked: impl Fn(Vec3) -> bool,
    ) {
        camera.add_mouse_look(input.mouse_dx, input.mouse_dy, self.mouse_sensitivity);

        let mut wish = Vec3::ZERO;
        let forward = Vec3::new(camera.forward().x, 0.0, camera.forward().z).normalized();
        let right = Vec3::new(camera.right().x, 0.0, camera.right().z).normalized();
        if input.down(Key::W) {
            wish += forward;
        }
        if input.down(Key::S) {
            wish += forward * -1.0;
        }
        if input.down(Key::D) {
            wish += right;
        }
        if input.down(Key::A) {
            wish += right * -1.0;
        }
        if wish.len() > 0.001 {
            wish = wish.normalized();
        }

        let speed = if input.down(Key::LeftShift) {
            self.sprint_speed
        } else {
            self.walk_speed
        };
        self.velocity.x = wish.x * speed;
        self.velocity.z = wish.z * speed;

        if self.grounded && input.pressed(Key::Space) {
            self.velocity.y = self.jump_speed;
            self.grounded = false;
        }
        self.velocity.y -= self.gravity * dt;

        let mut next = camera.pos + self.velocity * dt;
        if blocked(Vec3::new(next.x, camera.pos.y, camera.pos.z)) {
            next.x = camera.pos.x;
            self.velocity.x = 0.0;
        }
        if blocked(Vec3::new(next.x, camera.pos.y, next.z)) {
            next.z = camera.pos.z;
            self.velocity.z = 0.0;
        }

        let floor = ground_height(next) + self.eye_height;
        if next.y <= floor {
            next.y = floor;
            self.velocity.y = 0.0;
            self.grounded = true;
        }

        camera.pos = next;
    }
}

#[cfg(test)]
mod tests {
    use super::FirstPersonController;
    use crate::{Camera3D, Input, Key, Vec3};

    #[test]
    fn controller_moves_camera_forward() {
        let mut input = Input::default();
        input.keys[Key::W as usize] = true;
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        controller.update(&input, &mut camera, 1.0, |_| 0.0, |_| false);

        assert!(camera.pos.z < -3.0);
    }
}
