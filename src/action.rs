use crate::{GamepadButton, Input, Key, MouseButton};

#[derive(Clone, Copy)]
pub enum ActionInput {
    Key(Key),
    Mouse(MouseButton),
    Gamepad(GamepadButton),
}

#[derive(Clone, Copy)]
pub struct ActionBinding<A> {
    pub action: A,
    pub key: Key,
}

#[derive(Clone, Copy)]
pub struct ButtonBinding<A> {
    pub action: A,
    pub input: ActionInput,
}

impl<A> ButtonBinding<A> {
    pub const fn key(action: A, key: Key) -> Self {
        Self {
            action,
            input: ActionInput::Key(key),
        }
    }

    pub const fn mouse(action: A, button: MouseButton) -> Self {
        Self {
            action,
            input: ActionInput::Mouse(button),
        }
    }

    pub const fn gamepad(action: A, button: GamepadButton) -> Self {
        Self {
            action,
            input: ActionInput::Gamepad(button),
        }
    }
}

pub struct ActionMap<A> {
    bindings: Vec<ButtonBinding<A>>,
}

impl<A: Copy + PartialEq> ActionMap<A> {
    pub fn new(bindings: impl Into<Vec<ActionBinding<A>>>) -> Self {
        Self {
            bindings: bindings
                .into()
                .into_iter()
                .map(|binding| ButtonBinding::key(binding.action, binding.key))
                .collect(),
        }
    }

    pub fn new_buttons(bindings: impl Into<Vec<ButtonBinding<A>>>) -> Self {
        Self {
            bindings: bindings.into(),
        }
    }

    pub fn down(&self, input: &Input, action: A) -> bool {
        self.bindings.iter().any(|binding| {
            binding.action == action
                && match binding.input {
                    ActionInput::Key(key) => input.down(key),
                    ActionInput::Mouse(button) => input.mouse_down(button),
                    ActionInput::Gamepad(button) => input.gamepad_down(button),
                }
        })
    }

    pub fn pressed(&self, input: &Input, action: A) -> bool {
        self.bindings.iter().any(|binding| {
            binding.action == action
                && match binding.input {
                    ActionInput::Key(key) => input.pressed(key),
                    ActionInput::Mouse(button) => input.mouse_pressed(button),
                    ActionInput::Gamepad(button) => input.gamepad_pressed(button),
                }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ActionBinding, ActionMap, ButtonBinding};
    use crate::{GamepadButton, Input, Key, MouseButton};

    #[derive(Clone, Copy, PartialEq)]
    enum TestAction {
        Use,
    }

    #[test]
    fn action_map_can_be_created() {
        let map = ActionMap::new(vec![ActionBinding {
            action: TestAction::Use,
            key: Key::E,
        }]);
        assert!(!map.down(&Default::default(), TestAction::Use));
    }

    #[test]
    fn action_map_accepts_mouse_bindings() {
        let map = ActionMap::new_buttons(vec![ButtonBinding::mouse(
            TestAction::Use,
            MouseButton::Left,
        )]);
        assert!(!map.pressed(&Default::default(), TestAction::Use));
    }

    #[test]
    fn action_map_accepts_gamepad_bindings() {
        let map = ActionMap::new_buttons(vec![ButtonBinding::gamepad(
            TestAction::Use,
            GamepadButton::West,
        )]);
        let mut input = Input::default();
        input.set_gamepad_button_down(GamepadButton::West, true);

        assert!(map.down(&input, TestAction::Use));
        assert!(map.pressed(&input, TestAction::Use));
    }
}
