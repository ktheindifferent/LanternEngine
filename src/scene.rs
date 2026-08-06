use crate::{Audio, EngineControl, Frame, Input};

pub enum SceneSignal<S> {
    None,
    Push(S),
    Replace(S),
    Pop,
    Clear,
}

pub trait Scene {
    fn update(
        &mut self,
        input: &Input,
        audio: &mut Audio,
        control: &mut EngineControl,
        dt: f32,
    ) -> SceneSignal<Self>
    where
        Self: Sized;

    fn render(&mut self, frame: &mut Frame);
}

pub struct SceneStack<S> {
    scenes: Vec<S>,
}

impl<S> SceneStack<S> {
    pub fn new(root: S) -> Self {
        Self { scenes: vec![root] }
    }

    pub fn current(&self) -> Option<&S> {
        self.scenes.last()
    }

    pub fn current_mut(&mut self) -> Option<&mut S> {
        self.scenes.last_mut()
    }

    pub fn len(&self) -> usize {
        self.scenes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.scenes.is_empty()
    }

    pub fn apply(&mut self, signal: SceneSignal<S>) {
        match signal {
            SceneSignal::None => {}
            SceneSignal::Push(scene) => self.scenes.push(scene),
            SceneSignal::Replace(scene) => {
                if let Some(slot) = self.scenes.last_mut() {
                    *slot = scene;
                } else {
                    self.scenes.push(scene);
                }
            }
            SceneSignal::Pop => {
                self.scenes.pop();
            }
            SceneSignal::Clear => self.scenes.clear(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SceneSignal, SceneStack};

    #[test]
    fn scene_stack_applies_basic_transitions() {
        let mut stack = SceneStack::new(1);
        stack.apply(SceneSignal::Push(2));
        assert_eq!(stack.current(), Some(&2));
        stack.apply(SceneSignal::Replace(3));
        assert_eq!(stack.current(), Some(&3));
        stack.apply(SceneSignal::Pop);
        assert_eq!(stack.current(), Some(&1));
        stack.apply(SceneSignal::<i32>::Clear);
        assert!(stack.is_empty());
    }
}
