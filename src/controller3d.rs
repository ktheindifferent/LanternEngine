use crate::{Camera3D, DEFAULT_GAMEPAD_STICK_DEAD_ZONE, GamepadButton, Input, Key, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct FirstPersonController {
    pub velocity: Vec3,
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub mouse_sensitivity: f32,
    pub gamepad_look_speed: f32,
    pub gamepad_stick_dead_zone: f32,
    pub gamepad_invert_y: bool,
    /// Current eye height. This eases between the authored standing height and
    /// `crouch_eye_height` while preserving the player's foot position.
    pub eye_height: f32,
    pub standing_eye_height: f32,
    pub crouch_eye_height: f32,
    pub crouch_speed_scale: f32,
    pub crouch_transition_speed: f32,
    pub crouched: bool,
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
            gamepad_look_speed: 2.4,
            gamepad_stick_dead_zone: DEFAULT_GAMEPAD_STICK_DEAD_ZONE,
            gamepad_invert_y: false,
            eye_height: 1.65,
            standing_eye_height: 1.65,
            crouch_eye_height: 1.05,
            crouch_speed_scale: 0.52,
            crouch_transition_speed: 3.8,
            crouched: false,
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
        ground_height: impl Fn(Vec3, f32) -> f32,
        blocked: impl Fn(Vec3, f32) -> bool,
    ) {
        let dt = dt.max(0.0);
        camera.add_mouse_look(input.mouse_dx, input.mouse_dy, self.mouse_sensitivity);
        let (look_x, look_y) = input.gamepad_right_stick(self.gamepad_stick_dead_zone);
        camera.yaw += look_x * self.gamepad_look_speed.max(0.0) * dt;
        let gamepad_pitch_direction = if self.gamepad_invert_y { 1.0 } else { -1.0 };
        camera.pitch = (camera.pitch
            + look_y * gamepad_pitch_direction * self.gamepad_look_speed.max(0.0) * dt)
            .clamp(-1.5, 1.5);

        let standing_eye_height = self.standing_eye_height.max(0.1);
        let crouch_eye_height = self.crouch_eye_height.clamp(0.1, standing_eye_height);
        let feet_y = camera.pos.y - self.eye_height;
        let crouch_held = input.down(Key::LeftCtrl)
            || input.down(Key::RightCtrl)
            || input.down(Key::C)
            || input.gamepad_down(GamepadButton::East);
        let standing_position = Vec3::new(camera.pos.x, feet_y + standing_eye_height, camera.pos.z);
        // Only query stand-up clearance after the body has actually begun to
        // crouch. A restored standing camera can legitimately touch a door or
        // wall collider; treating that horizontal contact as a low ceiling
        // silently lowered the eye even though no crouch key was held.
        let needs_stand_check = self.eye_height < standing_eye_height - 0.01;
        let standing_clear =
            !needs_stand_check || crouch_held || !blocked(standing_position, standing_eye_height);
        let target_eye_height = if crouch_held || !standing_clear {
            crouch_eye_height
        } else {
            standing_eye_height
        };
        let next_eye_height = approach(
            self.eye_height,
            target_eye_height,
            self.crouch_transition_speed.max(0.0) * dt,
        );
        let posture_position = Vec3::new(camera.pos.x, feet_y + next_eye_height, camera.pos.z);
        if next_eye_height <= self.eye_height || !blocked(posture_position, next_eye_height) {
            self.eye_height = next_eye_height;
            camera.pos.y = posture_position.y;
        }
        self.crouched =
            crouch_held || !standing_clear || self.eye_height < standing_eye_height - 0.01;

        let (move_x, move_y) = input.gamepad_left_stick(self.gamepad_stick_dead_zone);
        let mut wish = Vec3::ZERO;
        let forward = Vec3::new(camera.forward().x, 0.0, camera.forward().z).normalized();
        let right = Vec3::new(camera.right().x, 0.0, camera.right().z).normalized();
        wish += forward * -move_y;
        wish += right * move_x;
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
        if wish.len() > 1.0 {
            wish = wish.normalized();
        }

        let speed = if self.crouched {
            self.walk_speed * self.crouch_speed_scale.clamp(0.05, 1.0)
        } else if input.down(Key::LeftShift) || input.gamepad_down(GamepadButton::LeftStick) {
            self.sprint_speed
        } else {
            self.walk_speed
        };
        self.velocity.x = wish.x * speed;
        self.velocity.z = wish.z * speed;

        if self.grounded
            && !self.crouched
            && (input.pressed(Key::Space) || input.gamepad_pressed(GamepadButton::South))
        {
            self.velocity.y = self.jump_speed;
            self.grounded = false;
        }
        self.velocity.y -= self.gravity * dt;

        let mut next = camera.pos;
        let next_x = Vec3::new(
            camera.pos.x + self.velocity.x * dt,
            camera.pos.y,
            camera.pos.z,
        );
        if blocked(next_x, self.eye_height) {
            self.velocity.x = 0.0;
        } else {
            next.x = next_x.x;
        }
        let next_z = Vec3::new(next.x, camera.pos.y, camera.pos.z + self.velocity.z * dt);
        if blocked(next_z, self.eye_height) {
            self.velocity.z = 0.0;
        } else {
            next.z = next_z.z;
        }

        let vertical = Vec3::new(next.x, camera.pos.y + self.velocity.y * dt, next.z);
        if self.velocity.y > 0.0 && blocked(vertical, self.eye_height) {
            self.velocity.y = 0.0;
        } else {
            next.y = vertical.y;
        }

        let floor = ground_height(next, self.eye_height) + self.eye_height;
        if next.y <= floor {
            next.y = floor;
            self.velocity.y = 0.0;
            self.grounded = true;
        }

        camera.pos = next;
    }

    pub const fn is_crouched(&self) -> bool {
        self.crouched
    }
}

fn approach(current: f32, target: f32, max_delta: f32) -> f32 {
    if (target - current).abs() <= max_delta {
        target
    } else {
        current + (target - current).signum() * max_delta
    }
}

#[cfg(test)]
mod tests {
    use super::FirstPersonController;
    use crate::{Camera3D, GamepadAxis, GamepadButton, Input, Key, Vec3};

    #[test]
    fn controller_moves_camera_forward() {
        let mut input = Input::default();
        input.set_key_down(Key::W, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        controller.update(&input, &mut camera, 1.0, |_, _| 0.0, |_, _| false);

        assert!(camera.pos.z < -3.0);
    }

    #[test]
    fn controller_preserves_analog_gamepad_movement_and_look() {
        let mut input = Input::default();
        input.set_gamepad_axis(GamepadAxis::LeftY, -0.6);
        input.set_gamepad_axis(GamepadAxis::RightX, 0.8);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        controller.update(&input, &mut camera, 0.25, |_, _| 0.0, |_, _| false);

        assert!(camera.pos.z < -0.3);
        assert!(camera.pos.z > -1.0);
        assert!(camera.yaw > 0.3);
    }

    #[test]
    fn xbox_face_buttons_jump_and_crouch() {
        let mut jump = Input::default();
        jump.set_gamepad_button_down(GamepadButton::South, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();
        controller.update(&jump, &mut camera, 0.05, |_, _| 0.0, |_, _| false);
        assert!(!controller.grounded);

        let mut crouch = Input::default();
        crouch.set_gamepad_button_down(GamepadButton::East, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();
        controller.update(&crouch, &mut camera, 0.2, |_, _| 0.0, |_, _| false);
        assert!(controller.is_crouched());
    }

    #[test]
    fn controller_jumps_and_lands_on_the_authored_floor() {
        let mut input = Input::default();
        input.set_key_down(Key::Space, true);
        input.set_key_pressed(Key::Space, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        controller.update(&input, &mut camera, 0.1, |_, _| 0.0, |_, _| false);
        assert!(camera.pos.y > controller.eye_height);
        assert!(!controller.grounded);

        input.set_key_down(Key::Space, false);
        input.set_key_pressed(Key::Space, false);
        for _ in 0..120 {
            controller.update(&input, &mut camera, 1.0 / 60.0, |_, _| 0.0, |_, _| false);
        }
        assert!(controller.grounded);
        assert!((camera.pos.y - controller.eye_height).abs() < 0.001);
    }

    #[test]
    fn held_crouch_lowers_the_body_and_reduces_walk_speed() {
        let mut input = Input::default();
        input.set_key_down(Key::W, true);
        input.set_key_down(Key::LeftCtrl, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        controller.update(&input, &mut camera, 0.2, |_, _| 0.0, |_, _| false);

        assert!(controller.is_crouched());
        assert!((controller.eye_height - controller.crouch_eye_height).abs() < 0.001);
        assert!(camera.pos.z < -0.3);
        assert!(camera.pos.z > -0.6);
        assert!((camera.pos.y - controller.crouch_eye_height).abs() < 0.001);
    }

    #[test]
    fn controller_refuses_to_stand_into_a_low_ceiling() {
        let mut input = Input::default();
        input.set_key_down(Key::LeftCtrl, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();
        controller.update(&input, &mut camera, 0.2, |_, _| 0.0, |_, _| false);
        input.set_key_down(Key::LeftCtrl, false);

        controller.update(
            &input,
            &mut camera,
            0.2,
            |_, _| 0.0,
            |_, eye_height| eye_height > 1.10,
        );

        assert!(controller.is_crouched());
        assert!((controller.eye_height - controller.crouch_eye_height).abs() < 0.001);
    }

    #[test]
    fn standing_horizontal_contact_never_forces_an_unrequested_crouch() {
        let input = Input::default();
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        controller.update(&input, &mut camera, 0.2, |_, _| 0.0, |_, _| true);

        assert!(!controller.is_crouched());
        assert!((controller.eye_height - controller.standing_eye_height).abs() < 0.001);
        assert!((camera.pos.y - controller.standing_eye_height).abs() < 0.001);
    }
}
