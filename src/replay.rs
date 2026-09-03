use std::fs::read_to_string;

use crate::{GAMEPAD_AXIS_COUNT, GAMEPAD_BUTTON_COUNT, Input, KEY_COUNT, Key};

#[derive(Clone, Copy, Default)]
pub struct InputFrame {
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub mouse_wheel_x: i32,
    pub mouse_wheel_y: i32,
    pub mouse_wheel_precise_x: f32,
    pub mouse_wheel_precise_y: f32,
    pub mouse_x: i32,
    pub mouse_y: i32,
    pub quit: bool,
    pub keys: u64,
    pub pressed: u64,
    pub mouse_buttons: u16,
    pub mouse_pressed: u16,
    pub gamepad_connected: bool,
    pub gamepad_axes: [f32; GAMEPAD_AXIS_COUNT],
    pub gamepad_buttons: u32,
    pub gamepad_pressed: u32,
}

impl InputFrame {
    pub fn capture(input: &Input, keys: &[Key]) -> Self {
        let mut frame = Self {
            mouse_dx: input.mouse_dx,
            mouse_dy: input.mouse_dy,
            mouse_wheel_x: input.mouse_wheel_x,
            mouse_wheel_y: input.mouse_wheel_y,
            mouse_wheel_precise_x: input.mouse_wheel_precise_x,
            mouse_wheel_precise_y: input.mouse_wheel_precise_y,
            mouse_x: input.mouse_x,
            mouse_y: input.mouse_y,
            quit: input.quit,
            keys: 0,
            pressed: 0,
            mouse_buttons: 0,
            mouse_pressed: 0,
            gamepad_connected: input.gamepad_connected(),
            gamepad_axes: input.gamepad_axes,
            gamepad_buttons: 0,
            gamepad_pressed: 0,
        };
        for (i, key) in keys.iter().take(64).enumerate() {
            if input.down(*key) {
                frame.keys |= 1 << i;
            }
            if input.pressed(*key) {
                frame.pressed |= 1 << i;
            }
        }
        for i in 0..crate::MOUSE_BUTTON_COUNT.min(16) {
            if input.mouse_buttons[i] {
                frame.mouse_buttons |= 1 << i;
            }
            if input.mouse_pressed[i] {
                frame.mouse_pressed |= 1 << i;
            }
        }
        for i in 0..GAMEPAD_BUTTON_COUNT.min(32) {
            if input.gamepad_buttons[i] {
                frame.gamepad_buttons |= 1 << i;
            }
            if input.gamepad_pressed[i] {
                frame.gamepad_pressed |= 1 << i;
            }
        }
        frame
    }

    pub fn apply(self, input: &mut Input, keys: &[Key]) {
        input.begin_frame();
        input.mouse_dx = self.mouse_dx;
        input.mouse_dy = self.mouse_dy;
        input.mouse_wheel_x = self.mouse_wheel_x;
        input.mouse_wheel_y = self.mouse_wheel_y;
        input.mouse_wheel_precise_x = self.mouse_wheel_precise_x;
        input.mouse_wheel_precise_y = self.mouse_wheel_precise_y;
        input.mouse_x = self.mouse_x;
        input.mouse_y = self.mouse_y;
        input.quit = self.quit;
        for (i, key) in keys.iter().take(64).enumerate() {
            let index = *key as usize;
            if index < KEY_COUNT {
                input.keys[index] = (self.keys & (1 << i)) != 0;
                input.pressed[index] = (self.pressed & (1 << i)) != 0;
            }
        }
        for i in 0..crate::MOUSE_BUTTON_COUNT.min(16) {
            input.mouse_buttons[i] = (self.mouse_buttons & (1 << i)) != 0;
            input.mouse_pressed[i] = (self.mouse_pressed & (1 << i)) != 0;
        }
        let mut gamepad_buttons = [false; GAMEPAD_BUTTON_COUNT];
        let mut gamepad_pressed = [false; GAMEPAD_BUTTON_COUNT];
        for i in 0..GAMEPAD_BUTTON_COUNT.min(32) {
            gamepad_buttons[i] = (self.gamepad_buttons & (1 << i)) != 0;
            gamepad_pressed[i] = (self.gamepad_pressed & (1 << i)) != 0;
        }
        input.sync_gamepad_state(
            self.gamepad_connected,
            self.gamepad_connected.then_some("REPLAY GAMEPAD"),
            self.gamepad_axes,
            gamepad_buttons,
            gamepad_pressed,
            [false; GAMEPAD_BUTTON_COUNT],
        );
    }
}

#[derive(Default)]
pub struct InputReplay {
    frames: Vec<InputFrame>,
    cursor: usize,
}

impl InputReplay {
    pub fn record(&mut self, frame: InputFrame) {
        self.frames.push(frame);
    }

    pub fn next_frame(&mut self) -> Option<InputFrame> {
        let frame = self.frames.get(self.cursor).copied();
        if frame.is_some() {
            self.cursor += 1;
        }
        frame
    }

    pub fn rewind(&mut self) {
        self.cursor = 0;
    }

    pub fn frames(&self) -> &[InputFrame] {
        &self.frames
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        let mut text = String::new();
        for frame in &self.frames {
            text.push_str(&format!(
                "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
                frame.mouse_dx,
                frame.mouse_dy,
                frame.mouse_wheel_x,
                frame.mouse_wheel_y,
                frame.mouse_wheel_precise_x,
                frame.mouse_wheel_precise_y,
                frame.mouse_x,
                frame.mouse_y,
                if frame.quit { 1 } else { 0 },
                frame.keys,
                frame.pressed,
                frame.mouse_buttons,
                frame.mouse_pressed,
                if frame.gamepad_connected { 1 } else { 0 },
                frame.gamepad_axes[0],
                frame.gamepad_axes[1],
                frame.gamepad_axes[2],
                frame.gamepad_axes[3],
                frame.gamepad_axes[4],
                frame.gamepad_axes[5],
                frame.gamepad_buttons,
                frame.gamepad_pressed
            ));
        }
        std::fs::write(path, text).map_err(|err| err.to_string())
    }

    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path).map_err(|err| err.to_string())?;
        let mut replay = Self::default();
        for (line_number, line) in text.lines().enumerate() {
            let parts: Vec<_> = line.split_whitespace().collect();
            if parts.len() != 5
                && parts.len() != 9
                && parts.len() != 11
                && parts.len() != 13
                && parts.len() != 22
            {
                return Err(format!(
                    "replay line {} has wrong field count",
                    line_number + 1
                ));
            }
            let frame = if parts.len() == 5 {
                InputFrame {
                    mouse_dx: parts[0].parse().map_err(|_| "invalid replay mouse_dx")?,
                    mouse_dy: parts[1].parse().map_err(|_| "invalid replay mouse_dy")?,
                    quit: parts[2] == "1",
                    keys: parts[3].parse().map_err(|_| "invalid replay keys")?,
                    pressed: parts[4].parse().map_err(|_| "invalid replay pressed")?,
                    ..InputFrame::default()
                }
            } else if parts.len() == 9 {
                InputFrame {
                    mouse_dx: parts[0].parse().map_err(|_| "invalid replay mouse_dx")?,
                    mouse_dy: parts[1].parse().map_err(|_| "invalid replay mouse_dy")?,
                    mouse_x: parts[2].parse().map_err(|_| "invalid replay mouse_x")?,
                    mouse_y: parts[3].parse().map_err(|_| "invalid replay mouse_y")?,
                    quit: parts[4] == "1",
                    keys: parts[5].parse().map_err(|_| "invalid replay keys")?,
                    pressed: parts[6].parse().map_err(|_| "invalid replay pressed")?,
                    mouse_buttons: parts[7]
                        .parse()
                        .map_err(|_| "invalid replay mouse_buttons")?,
                    mouse_pressed: parts[8]
                        .parse()
                        .map_err(|_| "invalid replay mouse_pressed")?,
                    ..InputFrame::default()
                }
            } else if parts.len() == 11 {
                InputFrame {
                    mouse_dx: parts[0].parse().map_err(|_| "invalid replay mouse_dx")?,
                    mouse_dy: parts[1].parse().map_err(|_| "invalid replay mouse_dy")?,
                    mouse_wheel_x: parts[2]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_x")?,
                    mouse_wheel_y: parts[3]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_y")?,
                    mouse_x: parts[4].parse().map_err(|_| "invalid replay mouse_x")?,
                    mouse_y: parts[5].parse().map_err(|_| "invalid replay mouse_y")?,
                    quit: parts[6] == "1",
                    keys: parts[7].parse().map_err(|_| "invalid replay keys")?,
                    pressed: parts[8].parse().map_err(|_| "invalid replay pressed")?,
                    mouse_buttons: parts[9]
                        .parse()
                        .map_err(|_| "invalid replay mouse_buttons")?,
                    mouse_pressed: parts[10]
                        .parse()
                        .map_err(|_| "invalid replay mouse_pressed")?,
                    ..InputFrame::default()
                }
            } else if parts.len() == 13 {
                InputFrame {
                    mouse_dx: parts[0].parse().map_err(|_| "invalid replay mouse_dx")?,
                    mouse_dy: parts[1].parse().map_err(|_| "invalid replay mouse_dy")?,
                    mouse_wheel_x: parts[2]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_x")?,
                    mouse_wheel_y: parts[3]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_y")?,
                    mouse_wheel_precise_x: parts[4]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_precise_x")?,
                    mouse_wheel_precise_y: parts[5]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_precise_y")?,
                    mouse_x: parts[6].parse().map_err(|_| "invalid replay mouse_x")?,
                    mouse_y: parts[7].parse().map_err(|_| "invalid replay mouse_y")?,
                    quit: parts[8] == "1",
                    keys: parts[9].parse().map_err(|_| "invalid replay keys")?,
                    pressed: parts[10].parse().map_err(|_| "invalid replay pressed")?,
                    mouse_buttons: parts[11]
                        .parse()
                        .map_err(|_| "invalid replay mouse_buttons")?,
                    mouse_pressed: parts[12]
                        .parse()
                        .map_err(|_| "invalid replay mouse_pressed")?,
                    ..InputFrame::default()
                }
            } else {
                InputFrame {
                    mouse_dx: parts[0].parse().map_err(|_| "invalid replay mouse_dx")?,
                    mouse_dy: parts[1].parse().map_err(|_| "invalid replay mouse_dy")?,
                    mouse_wheel_x: parts[2]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_x")?,
                    mouse_wheel_y: parts[3]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_y")?,
                    mouse_wheel_precise_x: parts[4]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_precise_x")?,
                    mouse_wheel_precise_y: parts[5]
                        .parse()
                        .map_err(|_| "invalid replay mouse_wheel_precise_y")?,
                    mouse_x: parts[6].parse().map_err(|_| "invalid replay mouse_x")?,
                    mouse_y: parts[7].parse().map_err(|_| "invalid replay mouse_y")?,
                    quit: parts[8] == "1",
                    keys: parts[9].parse().map_err(|_| "invalid replay keys")?,
                    pressed: parts[10].parse().map_err(|_| "invalid replay pressed")?,
                    mouse_buttons: parts[11]
                        .parse()
                        .map_err(|_| "invalid replay mouse_buttons")?,
                    mouse_pressed: parts[12]
                        .parse()
                        .map_err(|_| "invalid replay mouse_pressed")?,
                    gamepad_connected: parts[13] == "1",
                    gamepad_axes: [
                        parts[14]
                            .parse()
                            .map_err(|_| "invalid replay gamepad_left_x")?,
                        parts[15]
                            .parse()
                            .map_err(|_| "invalid replay gamepad_left_y")?,
                        parts[16]
                            .parse()
                            .map_err(|_| "invalid replay gamepad_right_x")?,
                        parts[17]
                            .parse()
                            .map_err(|_| "invalid replay gamepad_right_y")?,
                        parts[18]
                            .parse()
                            .map_err(|_| "invalid replay gamepad_left_trigger")?,
                        parts[19]
                            .parse()
                            .map_err(|_| "invalid replay gamepad_right_trigger")?,
                    ],
                    gamepad_buttons: parts[20]
                        .parse()
                        .map_err(|_| "invalid replay gamepad_buttons")?,
                    gamepad_pressed: parts[21]
                        .parse()
                        .map_err(|_| "invalid replay gamepad_pressed")?,
                }
            };
            replay.record(frame);
        }
        Ok(replay)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{InputFrame, InputReplay};
    use crate::{GamepadAxis, GamepadButton, Input};

    fn test_path(name: &str) -> PathBuf {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("replay");
        std::fs::create_dir_all(&directory).unwrap();
        directory.join(format!("{name}-{}.txt", std::process::id()))
    }

    #[test]
    fn replay_advances_and_rewinds() {
        let mut replay = InputReplay::default();
        replay.record(InputFrame {
            mouse_dx: 3.0,
            ..InputFrame::default()
        });
        assert_eq!(replay.next_frame().unwrap().mouse_dx, 3.0);
        assert!(replay.next_frame().is_none());
        replay.rewind();
        assert_eq!(replay.next_frame().unwrap().mouse_dx, 3.0);
    }

    #[test]
    fn replay_saves_and_loads_text_format() {
        let path = test_path("lantern-replay");
        let mut replay = InputReplay::default();
        replay.record(InputFrame {
            mouse_dx: 4.0,
            mouse_dy: -2.0,
            mouse_wheel_x: 1,
            mouse_wheel_y: -3,
            mouse_wheel_precise_x: 0.25,
            mouse_wheel_precise_y: -1.75,
            mouse_x: 30,
            mouse_y: 22,
            keys: 7,
            pressed: 2,
            mouse_buttons: 2,
            mouse_pressed: 2,
            gamepad_connected: true,
            gamepad_axes: [0.5, -0.75, 0.25, -0.125, 0.4, 0.9],
            gamepad_buttons: 5,
            gamepad_pressed: 4,
            quit: true,
        });

        replay.save(&path.to_string_lossy()).unwrap();
        let loaded = InputReplay::load(&path.to_string_lossy()).unwrap();

        assert_eq!(loaded.frames()[0].mouse_dx, 4.0);
        assert_eq!(loaded.frames()[0].mouse_dy, -2.0);
        assert_eq!(loaded.frames()[0].mouse_wheel_x, 1);
        assert_eq!(loaded.frames()[0].mouse_wheel_y, -3);
        assert_eq!(loaded.frames()[0].mouse_wheel_precise_x, 0.25);
        assert_eq!(loaded.frames()[0].mouse_wheel_precise_y, -1.75);
        assert_eq!(loaded.frames()[0].mouse_x, 30);
        assert_eq!(loaded.frames()[0].mouse_y, 22);
        assert_eq!(loaded.frames()[0].keys, 7);
        assert_eq!(loaded.frames()[0].pressed, 2);
        assert_eq!(loaded.frames()[0].mouse_buttons, 2);
        assert_eq!(loaded.frames()[0].mouse_pressed, 2);
        assert!(loaded.frames()[0].gamepad_connected);
        assert_eq!(
            loaded.frames()[0].gamepad_axes,
            [0.5, -0.75, 0.25, -0.125, 0.4, 0.9]
        );
        assert_eq!(loaded.frames()[0].gamepad_buttons, 5);
        assert_eq!(loaded.frames()[0].gamepad_pressed, 4);
        assert!(loaded.frames()[0].quit);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn replay_applies_sanitized_gamepad_axes_buttons_and_edges() {
        let mut input = Input::default();
        InputFrame {
            gamepad_connected: true,
            gamepad_axes: [2.0, -2.0, f32::NAN, 0.25, -1.0, 0.75],
            gamepad_buttons: 1 << GamepadButton::South as usize,
            gamepad_pressed: 1 << GamepadButton::South as usize,
            ..InputFrame::default()
        }
        .apply(&mut input, &[]);

        assert_eq!(input.gamepad_name(), Some("REPLAY GAMEPAD"));
        assert_eq!(input.gamepad_axis(GamepadAxis::LeftX), 1.0);
        assert_eq!(input.gamepad_axis(GamepadAxis::LeftY), -1.0);
        assert_eq!(input.gamepad_axis(GamepadAxis::RightX), 0.0);
        assert_eq!(input.gamepad_axis(GamepadAxis::LeftTrigger), 0.0);
        assert_eq!(input.gamepad_axis(GamepadAxis::RightTrigger), 0.75);
        assert!(input.gamepad_down(GamepadButton::South));
        assert!(input.gamepad_pressed(GamepadButton::South));
        assert!(input.gamepad_down(GamepadButton::RightTrigger));
    }

    #[test]
    fn replay_loads_legacy_text_format() {
        let path = test_path("lantern-replay-legacy");
        std::fs::write(&path, "4 -2 1 7 2\n").unwrap();

        let loaded = InputReplay::load(&path.to_string_lossy()).unwrap();

        assert_eq!(loaded.frames()[0].mouse_dx, 4.0);
        assert_eq!(loaded.frames()[0].mouse_dy, -2.0);
        assert!(loaded.frames()[0].quit);
        assert_eq!(loaded.frames()[0].keys, 7);
        assert_eq!(loaded.frames()[0].pressed, 2);
        assert_eq!(loaded.frames()[0].mouse_buttons, 0);
        std::fs::remove_file(path).unwrap();
    }
}
