pub const KEY_COUNT: usize = 512;
pub const MOUSE_BUTTON_COUNT: usize = 8;
pub const GAMEPAD_AXIS_COUNT: usize = 6;
pub const GAMEPAD_BUTTON_COUNT: usize = 26;

/// Standard SDL3 gamepad axes exposed with a backend-neutral layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum GamepadAxis {
    LeftX = 0,
    LeftY = 1,
    RightX = 2,
    RightY = 3,
    LeftTrigger = 4,
    RightTrigger = 5,
}

impl GamepadAxis {
    pub const ALL: [Self; GAMEPAD_AXIS_COUNT] = [
        Self::LeftX,
        Self::LeftY,
        Self::RightX,
        Self::RightY,
        Self::LeftTrigger,
        Self::RightTrigger,
    ];
}

/// Standard SDL3 gamepad buttons. Face-button names describe their physical
/// position so mappings remain correct across common controller layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum GamepadButton {
    South = 0,
    East = 1,
    West = 2,
    North = 3,
    Back = 4,
    Guide = 5,
    Start = 6,
    LeftStick = 7,
    RightStick = 8,
    LeftShoulder = 9,
    RightShoulder = 10,
    DpadUp = 11,
    DpadDown = 12,
    DpadLeft = 13,
    DpadRight = 14,
    Misc1 = 15,
    RightPaddle1 = 16,
    LeftPaddle1 = 17,
    RightPaddle2 = 18,
    LeftPaddle2 = 19,
    Touchpad = 20,
    Misc2 = 21,
    Misc3 = 22,
    Misc4 = 23,
    Misc5 = 24,
    Misc6 = 25,
}

impl GamepadButton {
    pub const ALL: [Self; GAMEPAD_BUTTON_COUNT] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::Back,
        Self::Guide,
        Self::Start,
        Self::LeftStick,
        Self::RightStick,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::DpadUp,
        Self::DpadDown,
        Self::DpadLeft,
        Self::DpadRight,
        Self::Misc1,
        Self::RightPaddle1,
        Self::LeftPaddle1,
        Self::RightPaddle2,
        Self::LeftPaddle2,
        Self::Touchpad,
        Self::Misc2,
        Self::Misc3,
        Self::Misc4,
        Self::Misc5,
        Self::Misc6,
    ];
}

#[derive(Clone, Copy)]
pub enum Key {
    W = 26,
    A = 4,
    B = 5,
    C = 6,
    Q = 20,
    R = 21,
    S = 22,
    D = 7,
    G = 10,
    H = 11,
    E = 8,
    F = 9,
    I = 12,
    J = 13,
    K = 14,
    L = 15,
    M = 16,
    N = 17,
    O = 18,
    P = 19,
    T = 23,
    U = 24,
    V = 25,
    X = 27,
    Y = 28,
    Z = 29,
    F6 = 63,
    F11 = 68,
    Home = 74,
    PageUp = 75,
    End = 77,
    PageDown = 78,
    Delete = 76,
    Space = 44,
    Return = 40,
    Backspace = 42,
    Tab = 43,
    LeftCtrl = 224,
    LeftShift = 225,
    LeftAlt = 226,
    LeftGui = 227,
    RightCtrl = 228,
    RightShift = 229,
    RightAlt = 230,
    RightGui = 231,
    Right = 79,
    Left = 80,
    Down = 81,
    Up = 82,
    Escape = 41,
    Num1 = 30,
    Num2 = 31,
    Num3 = 32,
    Num4 = 33,
    Num5 = 34,
    Num6 = 35,
    Num7 = 36,
    Num8 = 37,
    Num9 = 38,
    Num0 = 39,
    Minus = 45,
    Equals = 46,
    Period = 55,
    Slash = 56,
    LeftBracket = 47,
    RightBracket = 48,
    Backslash = 49,
    Semicolon = 51,
    Apostrophe = 52,
    Comma = 54,
}

impl Key {
    pub fn to_printable_ascii(self) -> Option<char> {
        Some(match self {
            Key::A => 'A',
            Key::B => 'B',
            Key::C => 'C',
            Key::D => 'D',
            Key::E => 'E',
            Key::F => 'F',
            Key::G => 'G',
            Key::H => 'H',
            Key::I => 'I',
            Key::J => 'J',
            Key::K => 'K',
            Key::L => 'L',
            Key::M => 'M',
            Key::N => 'N',
            Key::O => 'O',
            Key::P => 'P',
            Key::Q => 'Q',
            Key::R => 'R',
            Key::S => 'S',
            Key::T => 'T',
            Key::U => 'U',
            Key::V => 'V',
            Key::W => 'W',
            Key::X => 'X',
            Key::Y => 'Y',
            Key::Z => 'Z',
            Key::Num1 => '1',
            Key::Num2 => '2',
            Key::Num3 => '3',
            Key::Num4 => '4',
            Key::Num5 => '5',
            Key::Num6 => '6',
            Key::Num7 => '7',
            Key::Num8 => '8',
            Key::Num9 => '9',
            Key::Num0 => '0',
            Key::Space => ' ',
            Key::Period => '.',
            Key::Comma => ',',
            Key::Slash => '/',
            Key::Minus => '-',
            Key::Equals => '=',
            Key::LeftBracket => '[',
            Key::RightBracket => ']',
            Key::Backslash => '\\',
            Key::Semicolon => ';',
            Key::Apostrophe => '\'',
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub enum MouseButton {
    Left = 1,
    Middle = 2,
    Right = 3,
    X1 = 4,
    X2 = 5,
}

/// Input sampled during one engine-loop iteration for the next presentation.
///
/// Fixed-step games can render more often than they simulate. Relative mouse
/// motion lives here as well as in the simulation [`Input`] accumulator so a
/// game can update its camera after every event poll instead of freezing until
/// the next fixed tick and applying several samples of motion at once. Native
/// rendering can skip an iteration when no swapchain image is ready; the
/// updated camera state then appears in the next available image.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PresentationInput {
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    /// Wall-clock seconds since the prior presentation, clamped by Lantern's
    /// run clock. Held camera controls can therefore remain frame-rate neutral.
    pub frame_seconds: f32,
}

/// A file dropped onto the application during the current input frame.
///
/// The position uses the same logical window coordinates as [`Input::mouse_x`]
/// and [`Input::mouse_y`]. Editors can use it to route native file drops to a
/// canvas, asset browser, or other spatial target instead of relying on the
/// cursor position from a different event.
#[derive(Clone, Debug, PartialEq)]
pub struct DroppedFile {
    pub path: String,
    pub x: f32,
    pub y: f32,
}

impl PresentationInput {
    pub(crate) fn add_mouse_motion(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() {
            self.mouse_dx += dx;
        }
        if dy.is_finite() {
            self.mouse_dy += dy;
        }
    }
}

pub struct Input {
    pub(crate) keys: [bool; KEY_COUNT],
    pub(crate) pressed: [bool; KEY_COUNT],
    pub(crate) repeated: [bool; KEY_COUNT],
    pub(crate) mouse_buttons: [bool; MOUSE_BUTTON_COUNT],
    pub(crate) mouse_pressed: [bool; MOUSE_BUTTON_COUNT],
    pub(crate) mouse_released: [bool; MOUSE_BUTTON_COUNT],
    pub(crate) mouse_dragged: [bool; MOUSE_BUTTON_COUNT],
    gamepad_connected: bool,
    gamepad_axes: [f32; GAMEPAD_AXIS_COUNT],
    gamepad_buttons: [bool; GAMEPAD_BUTTON_COUNT],
    gamepad_pressed: [bool; GAMEPAD_BUTTON_COUNT],
    gamepad_released: [bool; GAMEPAD_BUTTON_COUNT],
    mouse_pressed_pos: [Option<(i32, i32)>; MOUSE_BUTTON_COUNT],
    mouse_released_pos: [Option<(i32, i32)>; MOUSE_BUTTON_COUNT],
    /// Relative horizontal mouse motion pending for the next simulation update.
    ///
    /// SDL3 reports relative motion as floating point values, particularly on
    /// Wayland and high-resolution pointing devices. Keeping the fractional
    /// component prevents slow motion from being truncated. In fixed-step
    /// games this value can aggregate across presentation frames; use
    /// [`PresentationInput`] for once-per-presented-frame camera look.
    pub mouse_dx: f32,
    /// Relative vertical mouse motion pending for the next simulation update.
    pub mouse_dy: f32,
    pub mouse_wheel_x: i32,
    pub mouse_wheel_y: i32,
    /// Fractional horizontal wheel/trackpad motion accumulated this frame.
    pub mouse_wheel_precise_x: f32,
    /// Fractional vertical wheel/trackpad motion accumulated this frame.
    pub mouse_wheel_precise_y: f32,
    pub mouse_x: i32,
    pub mouse_y: i32,
    pub quit: bool,
    text_input: String,
    text_input_fallback: String,
    dropped_files: Vec<String>,
    dropped_file_events: Vec<DroppedFile>,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            keys: [false; KEY_COUNT],
            pressed: [false; KEY_COUNT],
            repeated: [false; KEY_COUNT],
            mouse_buttons: [false; MOUSE_BUTTON_COUNT],
            mouse_pressed: [false; MOUSE_BUTTON_COUNT],
            mouse_released: [false; MOUSE_BUTTON_COUNT],
            mouse_dragged: [false; MOUSE_BUTTON_COUNT],
            gamepad_connected: false,
            gamepad_axes: [0.0; GAMEPAD_AXIS_COUNT],
            gamepad_buttons: [false; GAMEPAD_BUTTON_COUNT],
            gamepad_pressed: [false; GAMEPAD_BUTTON_COUNT],
            gamepad_released: [false; GAMEPAD_BUTTON_COUNT],
            mouse_pressed_pos: [None; MOUSE_BUTTON_COUNT],
            mouse_released_pos: [None; MOUSE_BUTTON_COUNT],
            mouse_dx: 0.0,
            mouse_dy: 0.0,
            mouse_wheel_x: 0,
            mouse_wheel_y: 0,
            mouse_wheel_precise_x: 0.0,
            mouse_wheel_precise_y: 0.0,
            mouse_x: 0,
            mouse_y: 0,
            quit: false,
            text_input: String::new(),
            text_input_fallback: String::new(),
            dropped_files: Vec::new(),
            dropped_file_events: Vec::new(),
        }
    }
}

impl Input {
    pub fn down(&self, key: Key) -> bool {
        self.keys[key as usize]
    }

    pub fn pressed(&self, key: Key) -> bool {
        self.pressed[key as usize]
    }

    /// Returns whether the platform emitted a key-repeat event this frame.
    ///
    /// Editors can combine this with [`Self::pressed`] for native-feeling
    /// caret navigation and deletion without changing one-shot game input.
    pub fn repeated(&self, key: Key) -> bool {
        self.repeated[key as usize]
    }

    pub fn pressed_or_repeated(&self, key: Key) -> bool {
        self.pressed(key) || self.repeated(key)
    }

    pub fn set_key_down(&mut self, key: Key, down: bool) {
        self.keys[key as usize] = down;
    }

    /// Returns UTF-8 text entered during the current input frame.
    ///
    /// Unlike physical key state, this respects the active keyboard layout,
    /// modifiers, compose sequences, and input methods. The value is cleared
    /// before the next frame.
    pub fn text_input(&self) -> &str {
        &self.text_input
    }

    /// Best-effort ASCII text from physical key events received before the
    /// platform text-input stream became active.
    ///
    /// Text fields may use this only when [`Self::text_input`] is empty to
    /// bridge the single focus-transition frame. Committed text remains the
    /// authority for layouts, composition, paste, and on-screen keyboards.
    pub fn text_input_fallback(&self) -> &str {
        &self.text_input_fallback
    }

    /// Returns file paths dropped onto the application during this frame.
    ///
    /// Paths are copied from SDL while the event is valid and cleared before
    /// the next frame.
    pub fn dropped_files(&self) -> &[String] {
        &self.dropped_files
    }

    /// Returns paths and logical window positions for files dropped this frame.
    ///
    /// [`Self::dropped_files`] remains available for callers that do not need
    /// spatial routing.
    pub fn dropped_file_events(&self) -> &[DroppedFile] {
        &self.dropped_file_events
    }

    pub fn mouse_down(&self, button: MouseButton) -> bool {
        self.mouse_buttons[button as usize]
    }

    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        self.mouse_pressed[button as usize]
    }

    pub fn mouse_released(&self, button: MouseButton) -> bool {
        self.mouse_released[button as usize]
    }

    pub fn mouse_dragged(&self, button: MouseButton) -> bool {
        self.mouse_dragged[button as usize]
    }

    pub fn mouse_clicked(&self, button: MouseButton) -> bool {
        self.mouse_released(button) && !self.mouse_dragged(button)
    }

    pub fn mouse_click_position(&self, button: MouseButton) -> Option<(i32, i32)> {
        if self.mouse_clicked(button) {
            self.mouse_released_pos[button as usize]
        } else {
            None
        }
    }

    pub fn mouse_context_click(&self) -> bool {
        self.mouse_clicked(MouseButton::Right)
    }

    pub fn mouse_context_click_position(&self) -> Option<(i32, i32)> {
        self.mouse_click_position(MouseButton::Right)
    }

    /// Returns whether a standard gamepad is currently connected.
    pub fn gamepad_connected(&self) -> bool {
        self.gamepad_connected
    }

    /// Returns a normalized gamepad axis. Stick axes use `-1.0..=1.0` and
    /// triggers use `0.0..=1.0`; games apply their own dead zones and curves.
    pub fn gamepad_axis(&self, axis: GamepadAxis) -> f32 {
        self.gamepad_axes[axis as usize]
    }

    pub fn gamepad_down(&self, button: GamepadButton) -> bool {
        self.gamepad_buttons[button as usize]
    }

    pub fn gamepad_pressed(&self, button: GamepadButton) -> bool {
        self.gamepad_pressed[button as usize]
    }

    pub fn gamepad_released(&self, button: GamepadButton) -> bool {
        self.gamepad_released[button as usize]
    }

    pub(crate) fn set_gamepad_connected(&mut self, connected: bool) {
        self.gamepad_connected = connected;
        if !connected {
            self.gamepad_axes = [0.0; GAMEPAD_AXIS_COUNT];
            for index in 0..GAMEPAD_BUTTON_COUNT {
                self.set_gamepad_button_index(index, false);
            }
        }
    }

    pub(crate) fn set_gamepad_axis(&mut self, axis: GamepadAxis, value: f32) {
        self.gamepad_axes[axis as usize] = if value.is_finite() {
            value.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }

    pub(crate) fn set_gamepad_button(&mut self, button: GamepadButton, down: bool) {
        self.set_gamepad_button_index(button as usize, down);
    }

    fn set_gamepad_button_index(&mut self, index: usize, down: bool) {
        if index >= GAMEPAD_BUTTON_COUNT {
            return;
        }
        self.gamepad_pressed[index] |= down && !self.gamepad_buttons[index];
        self.gamepad_released[index] |= !down && self.gamepad_buttons[index];
        self.gamepad_buttons[index] = down;
    }

    pub fn mouse_pressed_position(&self, button: MouseButton) -> Option<(i32, i32)> {
        if self.mouse_pressed(button) {
            self.mouse_pressed_pos[button as usize]
        } else {
            None
        }
    }

    pub fn mouse_released_position(&self, button: MouseButton) -> Option<(i32, i32)> {
        if self.mouse_released(button) {
            self.mouse_released_pos[button as usize]
        } else {
            None
        }
    }

    /// Returns whether this frame contains input that can change an
    /// event-driven application's presentation.
    ///
    /// Held keys and buttons remain activity so continuous keyboard movement
    /// and pointer drags keep rendering without each application duplicating
    /// Lantern's private input-state bookkeeping.
    pub fn has_frame_activity(&self) -> bool {
        self.keys.iter().any(|down| *down)
            || self.pressed.iter().any(|pressed| *pressed)
            || self.repeated.iter().any(|repeated| *repeated)
            || self.mouse_buttons.iter().any(|down| *down)
            || self.mouse_pressed.iter().any(|pressed| *pressed)
            || self.mouse_released.iter().any(|released| *released)
            || self.mouse_dragged.iter().any(|dragged| *dragged)
            || self.mouse_dx != 0.0
            || self.mouse_dy != 0.0
            || self.mouse_wheel_x != 0
            || self.mouse_wheel_y != 0
            || self.mouse_wheel_precise_x != 0.0
            || self.mouse_wheel_precise_y != 0.0
            || self.quit
            || !self.text_input.is_empty()
            || !self.text_input_fallback.is_empty()
            || !self.dropped_file_events.is_empty()
    }

    pub(crate) fn set_mouse_button(&mut self, button: u8, down: bool, x: i32, y: i32) {
        let index = button as usize;
        if index < MOUSE_BUTTON_COUNT {
            self.mouse_pressed[index] |= down && !self.mouse_buttons[index];
            self.mouse_released[index] |= !down && self.mouse_buttons[index];
            if down && !self.mouse_buttons[index] {
                self.mouse_dragged[index] = false;
            }
            self.update_drag_state(x, y);
            if down && !self.mouse_buttons[index] {
                self.mouse_pressed_pos[index] = Some((x, y));
            }
            if !down && self.mouse_buttons[index] {
                self.mouse_released_pos[index] = Some((x, y));
            }
            self.mouse_buttons[index] = down;
        }
    }

    pub(crate) fn update_drag_state(&mut self, x: i32, y: i32) {
        for i in 0..MOUSE_BUTTON_COUNT {
            if self.mouse_buttons[i]
                && !self.mouse_dragged[i]
                && let Some((px, py)) = self.mouse_pressed_pos[i]
            {
                self.mouse_dragged[i] = (x - px).abs() > 4 || (y - py).abs() > 4;
            }
        }
    }

    pub(crate) fn push_text_input(&mut self, text: &str) {
        self.text_input.push_str(text);
    }

    pub(crate) fn push_text_input_fallback(&mut self, text: &str) {
        self.text_input_fallback.push_str(text);
    }

    pub(crate) fn push_dropped_file(&mut self, path: &str, x: f32, y: f32) {
        let dropped = DroppedFile {
            path: path.to_string(),
            x,
            y,
        };
        // Emit each file immediately. Some SDL3/Wayland combinations send a
        // DROP_BEGIN event without a matching DROP_COMPLETE, so gating file
        // delivery on that boundary can swallow both single- and multi-file
        // drops forever. Applications that want one logical batch can debounce
        // these frame-scoped events without risking data loss.
        self.dropped_files.push(dropped.path.clone());
        self.dropped_file_events.push(dropped);
    }

    pub(crate) fn begin_drop_batch(&mut self) {}

    pub(crate) fn complete_drop_batch(&mut self) {}

    pub(crate) fn begin_frame(&mut self) {
        self.consume_transient();
    }

    /// Clears input that may be observed only once while preserving held keys,
    /// held mouse buttons, the cursor position, and the quit request.
    ///
    /// The fixed-step engine loop uses this between catch-up updates so a key
    /// press, click, wheel notch, or mouse delta cannot fire repeatedly merely
    /// because rendering stalled for a frame.
    pub(crate) fn consume_transient(&mut self) {
        self.pressed = [false; KEY_COUNT];
        self.repeated = [false; KEY_COUNT];
        self.mouse_pressed = [false; MOUSE_BUTTON_COUNT];
        self.mouse_released = [false; MOUSE_BUTTON_COUNT];
        self.gamepad_pressed = [false; GAMEPAD_BUTTON_COUNT];
        self.gamepad_released = [false; GAMEPAD_BUTTON_COUNT];
        // A pointer drag commonly spans many presentation frames, especially
        // for touch-generated mouse events on Android. Keep the press origin
        // and dragged state for held buttons so releasing a swipe cannot be
        // misreported as a click. Released buttons are cleared after callers
        // have observed this frame's release edge.
        for index in 0..MOUSE_BUTTON_COUNT {
            if !self.mouse_buttons[index] {
                self.mouse_dragged[index] = false;
                self.mouse_pressed_pos[index] = None;
            }
        }
        self.mouse_released_pos = [None; MOUSE_BUTTON_COUNT];
        self.consume_mouse_motion();
        self.mouse_wheel_x = 0;
        self.mouse_wheel_y = 0;
        self.mouse_wheel_precise_x = 0.0;
        self.mouse_wheel_precise_y = 0.0;
        self.text_input.clear();
        self.text_input_fallback.clear();
        self.dropped_files.clear();
        self.dropped_file_events.clear();
    }

    pub(crate) fn consume_mouse_motion(&mut self) {
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DroppedFile, GAMEPAD_AXIS_COUNT, GAMEPAD_BUTTON_COUNT, GamepadAxis, GamepadButton, Input,
        KEY_COUNT, Key, MOUSE_BUTTON_COUNT, MouseButton,
    };

    #[test]
    fn exposed_key_scancodes_fit_input_storage() {
        let keys = [
            Key::W,
            Key::A,
            Key::C,
            Key::Q,
            Key::R,
            Key::S,
            Key::D,
            Key::E,
            Key::F,
            Key::I,
            Key::J,
            Key::K,
            Key::L,
            Key::M,
            Key::N,
            Key::O,
            Key::P,
            Key::X,
            Key::Z,
            Key::F11,
            Key::Home,
            Key::PageUp,
            Key::End,
            Key::PageDown,
            Key::Space,
            Key::Return,
            Key::Tab,
            Key::LeftCtrl,
            Key::LeftShift,
            Key::LeftAlt,
            Key::LeftGui,
            Key::RightCtrl,
            Key::RightShift,
            Key::RightAlt,
            Key::RightGui,
            Key::Right,
            Key::Left,
            Key::Down,
            Key::Up,
            Key::Escape,
            Key::Num1,
            Key::Num2,
            Key::Num3,
        ];
        for key in keys {
            assert!((key as usize) < KEY_COUNT);
        }
    }

    #[test]
    fn exposed_mouse_buttons_fit_input_storage() {
        let buttons = [
            MouseButton::Left,
            MouseButton::Middle,
            MouseButton::Right,
            MouseButton::X1,
            MouseButton::X2,
        ];
        for button in buttons {
            assert!((button as usize) < MOUSE_BUTTON_COUNT);
        }
    }

    #[test]
    fn exposed_gamepad_controls_fit_input_storage() {
        assert_eq!(GamepadAxis::ALL.len(), GAMEPAD_AXIS_COUNT);
        assert_eq!(GamepadButton::ALL.len(), GAMEPAD_BUTTON_COUNT);
        for axis in GamepadAxis::ALL {
            assert!((axis as usize) < GAMEPAD_AXIS_COUNT);
        }
        for button in GamepadButton::ALL {
            assert!((button as usize) < GAMEPAD_BUTTON_COUNT);
        }
    }

    #[test]
    fn gamepad_edges_are_transient_while_held_state_survives() {
        let mut input = Input::default();
        input.set_gamepad_connected(true);
        input.set_gamepad_axis(GamepadAxis::LeftX, 0.75);
        input.set_gamepad_button(GamepadButton::South, true);
        assert!(input.gamepad_connected());
        assert_eq!(input.gamepad_axis(GamepadAxis::LeftX), 0.75);
        assert!(input.gamepad_pressed(GamepadButton::South));

        input.consume_transient();
        assert!(input.gamepad_down(GamepadButton::South));
        assert!(!input.gamepad_pressed(GamepadButton::South));
        assert_eq!(input.gamepad_axis(GamepadAxis::LeftX), 0.75);

        input.set_gamepad_button(GamepadButton::South, false);
        assert!(input.gamepad_released(GamepadButton::South));
        input.set_gamepad_connected(false);
        assert!(!input.gamepad_connected());
        assert_eq!(input.gamepad_axis(GamepadAxis::LeftX), 0.0);
    }

    #[test]
    fn committed_text_is_utf8_and_frame_transient() {
        let mut input = Input::default();
        input.push_text_input("hé");
        input.push_text_input("llo 🌙");
        input.push_text_input_fallback("fallback");
        assert_eq!(input.text_input(), "héllo 🌙");
        assert_eq!(input.text_input_fallback(), "fallback");

        input.consume_transient();
        assert!(input.text_input().is_empty());
        assert!(input.text_input_fallback().is_empty());
    }

    #[test]
    fn consuming_transient_input_preserves_held_state_and_pointer() {
        let mut input = Input::default();
        input.keys[Key::E as usize] = true;
        input.pressed[Key::E as usize] = true;
        input.repeated[Key::E as usize] = true;
        input.mouse_buttons[MouseButton::Left as usize] = true;
        input.mouse_pressed[MouseButton::Left as usize] = true;
        input.mouse_dx = 9.0;
        input.mouse_dy = -4.0;
        input.mouse_wheel_y = 1;
        input.mouse_wheel_precise_x = 0.25;
        input.mouse_wheel_precise_y = -1.75;
        input.mouse_x = 42;
        input.mouse_y = 17;
        input.quit = true;

        assert!(input.pressed_or_repeated(Key::E));

        input.consume_transient();

        assert!(input.down(Key::E));
        assert!(!input.pressed(Key::E));
        assert!(!input.repeated(Key::E));
        assert!(input.mouse_down(MouseButton::Left));
        assert!(!input.mouse_pressed(MouseButton::Left));
        assert_eq!(
            (input.mouse_dx, input.mouse_dy, input.mouse_wheel_y),
            (0.0, 0.0, 0)
        );
        assert_eq!(
            (input.mouse_wheel_precise_x, input.mouse_wheel_precise_y),
            (0.0, 0.0)
        );
        assert_eq!((input.mouse_x, input.mouse_y), (42, 17));
        assert!(input.quit);
    }

    #[test]
    fn frame_activity_covers_transient_and_held_editor_input() {
        let mut input = Input::default();
        assert!(!input.has_frame_activity());

        input.mouse_dx = 0.5;
        assert!(input.has_frame_activity());
        input.consume_transient();
        assert!(!input.has_frame_activity());

        input.set_key_down(Key::E, true);
        assert!(input.has_frame_activity());
        input.set_key_down(Key::E, false);
        assert!(!input.has_frame_activity());

        input.push_text_input("x");
        assert!(input.has_frame_activity());
        input.consume_transient();
        assert!(!input.has_frame_activity());
    }

    #[test]
    fn drag_state_survives_frames_until_pointer_release_is_consumed() {
        let mut input = Input::default();
        input.set_mouse_button(MouseButton::Left as u8, true, 10, 10);
        input.consume_transient();

        input.update_drag_state(10, 40);
        assert!(input.mouse_dragged(MouseButton::Left));
        input.consume_transient();
        assert!(input.mouse_dragged(MouseButton::Left));

        input.set_mouse_button(MouseButton::Left as u8, false, 10, 40);
        assert!(input.mouse_released(MouseButton::Left));
        assert!(!input.mouse_clicked(MouseButton::Left));

        input.consume_transient();
        assert!(!input.mouse_dragged(MouseButton::Left));
    }

    #[test]
    fn text_and_file_drop_input_are_frame_scoped() {
        let mut input = Input::default();
        input.push_text_input("cafe\u{301}");
        input.push_dropped_file("/tmp/data.parquet", 42.5, 17.25);

        assert_eq!(input.text_input(), "cafe\u{301}");
        assert_eq!(input.dropped_files(), &["/tmp/data.parquet"]);
        assert_eq!(
            input.dropped_file_events(),
            &[DroppedFile {
                path: "/tmp/data.parquet".to_string(),
                x: 42.5,
                y: 17.25,
            }]
        );

        input.consume_transient();

        assert!(input.text_input().is_empty());
        assert!(input.dropped_files().is_empty());
        assert!(input.dropped_file_events().is_empty());
    }

    #[test]
    fn multi_file_drop_is_delivered_immediately_even_without_batch_completion() {
        let mut input = Input::default();
        input.begin_drop_batch();
        input.push_dropped_file("/tmp/one.csv", 10.0, 20.0);
        assert_eq!(input.dropped_files(), &["/tmp/one.csv"]);

        input.consume_transient();
        assert!(input.dropped_files().is_empty());

        input.push_dropped_file("/tmp/two.csv", 11.0, 21.0);
        assert_eq!(input.dropped_files(), &["/tmp/two.csv"]);
        input.complete_drop_batch();
        assert_eq!(input.dropped_files(), &["/tmp/two.csv"]);
        assert_eq!(input.dropped_file_events().len(), 1);

        input.consume_transient();
        assert!(input.dropped_files().is_empty());
    }
}
