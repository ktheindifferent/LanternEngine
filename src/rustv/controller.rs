use super::*;
use crate::{Camera3D, FirstPersonController, GamepadButton, Input, Key, Vec2, Vec3};

impl From<FirstPersonController> for rv_Motion {
    fn from(c: FirstPersonController) -> Self {
        Self {
            p_velocity: c.velocity.into(),
            p_grounded: c.grounded,
            p_crouched: c.crouched,
            p_speed: rv_Speeds {
                p_walk: c.walk_speed,
                p_sprint: c.sprint_speed,
                p_jump: c.jump_speed,
                p_crouch_scale: c.crouch_speed_scale,
            },
            p_accel: rv_Acceleration {
                p_gravity: c.gravity,
                p_ground: c.ground_acceleration,
                p_air: c.air_acceleration,
            },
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
        let (x, y) = input.gamepad_right_stick(self.gamepad_stick_dead_zone);
        let look = rv_Look {
            p_mouse: Vec2::new(input.mouse_dx, input.mouse_dy).into(),
            p_sensitivity: self.mouse_sensitivity,
            p_stick: Vec2::new(x, y).into(),
            p_speed: self.gamepad_look_speed,
            p_inverted: self.gamepad_invert_y,
        };
        let angle = rv_turn((*camera).into(), look, dt);
        camera.yaw = angle.p_x;
        camera.pitch = angle.p_y;

        let posture = rv_Posture {
            p_height: self.eye_height,
            p_standing: self.standing_eye_height,
            p_low: self.crouch_eye_height,
            p_speed: self.crouch_transition_speed,
            p_held: input.down(Key::LeftCtrl)
                || input.down(Key::RightCtrl)
                || input.down(Key::C)
                || input.gamepad_down(GamepadButton::East),
        };
        let full = rv_standing(camera.pos.into(), posture);
        let obstructed = full.p_check && blocked(full.p_pos.into(), full.p_height);
        let next = rv_posture(camera.pos.into(), posture, dt, obstructed);
        if !next.p_check || !blocked(next.p_pos.into(), next.p_height) {
            self.eye_height = next.p_height;
            camera.pos.y = next.p_pos.p_y;
        }
        self.crouched = rv_crouched(posture, obstructed, self.eye_height);

        let (x, y) = input.gamepad_left_stick(self.gamepad_stick_dead_zone);
        let movement = rv_movement(
            input.down(Key::A),
            input.down(Key::D),
            input.down(Key::W),
            input.down(Key::S),
            Vec2::new(x, y).into(),
        );
        let sprint = !self.crouched
            && (input.down(Key::LeftShift)
                || input.down(Key::RightShift)
                || input.gamepad_down(GamepadButton::LeftStick));
        let jump = !self.crouched
            && (input.pressed(Key::Space) || input.gamepad_pressed(GamepadButton::South));
        self.update_locomotion(
            camera,
            dt,
            movement.into(),
            sprint,
            jump,
            ground_height,
            blocked,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update_locomotion(
        &mut self,
        camera: &mut Camera3D,
        dt: f32,
        movement: Vec2,
        sprint: bool,
        jump_pressed: bool,
        ground_height: impl Fn(Vec3, f32) -> f32,
        blocked: impl Fn(Vec3, f32) -> bool,
    ) {
        let x = rv_begin_move(
            (*camera).into(),
            (*self).into(),
            dt,
            movement.into(),
            sprint,
            jump_pressed,
        );
        let z = rv_after_x(x, blocked(x.p_candidate.into(), self.eye_height));
        let y = rv_after_z(z, blocked(z.p_candidate.into(), self.eye_height));
        let ceiling =
            y.p_body.p_velocity.p_y > 0.0 && blocked(y.p_candidate.into(), self.eye_height);
        let state = rv_after_y(y, ceiling);
        let height = ground_height(state.p_pos.into(), self.eye_height);
        let next = rv_land(state, height, self.eye_height);
        self.velocity = next.p_velocity.into();
        self.grounded = next.p_grounded;
        camera.pos = next.p_pos.into();
    }
}
