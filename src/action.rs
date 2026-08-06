use crate::{Input, Key, MouseButton};

#[derive(Clone, Copy)]
pub enum ActionInput {
    Key(Key),
    Mouse(MouseButton),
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
}

#[cfg(test)]
mod tests {
    use super::{ActionBinding, ActionMap, ButtonBinding};
    use crate::{Key, MouseButton};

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
        assert_eq!(map.down(&Default::default(), TestAction::Use), false);
    }

    #[test]
    fn action_map_accepts_mouse_bindings() {
        let map = ActionMap::new_buttons(vec![ButtonBinding::mouse(
            TestAction::Use,
            MouseButton::Left,
        )]);
        assert_eq!(map.pressed(&Default::default(), TestAction::Use), false);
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
                }
        })
    }

    pub fn pressed(&self, input: &Input, action: A) -> bool {
        self.bindings.iter().any(|binding| {
            binding.action == action
                && match binding.input {
                    ActionInput::Key(key) => input.pressed(key),
                    ActionInput::Mouse(button) => input.mouse_pressed(button),
                }
        })
    }
}
