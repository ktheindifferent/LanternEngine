use crate::{Camera3D, Input, Key, Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct FirstPersonController {
    pub velocity: Vec3,
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub mouse_sensitivity: f32,
    pub eye_height: f32,
    pub ground_acceleration: f32,
    pub air_acceleration: f32,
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
            ground_acceleration: 34.0,
            air_acceleration: 12.0,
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

        let movement = Vec2::new(
            f32::from(input.down(Key::D)) - f32::from(input.down(Key::A)),
            f32::from(input.down(Key::W)) - f32::from(input.down(Key::S)),
        );
        self.update_with_movement(
            camera,
            dt,
            movement,
            input.down(Key::LeftShift) || input.down(Key::RightShift),
            input.pressed(Key::Space),
            ground_height,
            blocked,
        );
    }

    /// Updates first-person locomotion from normalized movement controls.
    /// `movement.x` strafes right and `movement.y` moves forward, making this
    /// suitable for keyboards, gamepads, touch sticks, or replayed input.
    #[allow(clippy::too_many_arguments)]
    pub fn update_with_movement(
        &mut self,
        camera: &mut Camera3D,
        dt: f32,
        movement: Vec2,
        sprint: bool,
        jump_pressed: bool,
        ground_height: impl Fn(Vec3) -> f32,
        blocked: impl Fn(Vec3) -> bool,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let forward = Vec3::new(camera.forward().x, 0.0, camera.forward().z).normalized();
        let right = Vec3::new(camera.right().x, 0.0, camera.right().z).normalized();
        let movement = if movement.len() > 1.0 {
            movement.normalized()
        } else {
            movement
        };
        let mut wish = right * movement.x + forward * movement.y;
        if wish.len() > 0.001 {
            wish = wish.normalized();
        }

        let speed = if sprint {
            self.sprint_speed
        } else {
            self.walk_speed
        };
        let desired = wish * speed;
        let acceleration = if self.grounded {
            self.ground_acceleration
        } else {
            self.air_acceleration
        };
        self.velocity.x = approach(self.velocity.x, desired.x, acceleration * dt);
        self.velocity.z = approach(self.velocity.z, desired.z, acceleration * dt);

        if self.grounded && jump_pressed {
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

fn approach(current: f32, target: f32, max_delta: f32) -> f32 {
    current + (target - current).clamp(-max_delta, max_delta)
}

#[cfg(test)]
mod tests {
    use super::FirstPersonController;
    use crate::{Camera3D, Input, Key, Vec2, Vec3};

    #[test]
    fn controller_moves_camera_forward() {
        let mut input = Input::default();
        input.set_key_down(Key::W, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        for _ in 0..60 {
            controller.update(&input, &mut camera, 1.0 / 60.0, |_| 0.0, |_| false);
        }

        assert!(camera.pos.z < -3.0);
    }

    #[test]
    fn analog_movement_accelerates_instead_of_snapping() {
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController {
            ground_acceleration: 10.0,
            ..FirstPersonController::default()
        };

        controller.update_with_movement(
            &mut camera,
            0.1,
            Vec2::new(1.0, 0.0),
            false,
            false,
            |_| 0.0,
            |_| false,
        );

        assert!((controller.velocity.x - 1.0).abs() < 0.001);
        assert!(camera.pos.x > 0.09 && camera.pos.x < 0.11);
    }
}
