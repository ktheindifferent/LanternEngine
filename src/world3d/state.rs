use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum WorldStateValue {
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldState {
    values: HashMap<String, WorldStateValue>,
}

impl WorldState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn values(&self) -> &HashMap<String, WorldStateValue> {
        &self.values
    }

    pub fn get(&self, key: &str) -> Option<&WorldStateValue> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: impl Into<String>, value: WorldStateValue) {
        self.values.insert(key.into(), value);
    }

    pub fn remove(&mut self, key: &str) -> Option<WorldStateValue> {
        self.values.remove(key)
    }

    pub fn rename(&mut self, old: &str, new: impl Into<String>) -> bool {
        let Some(value) = self.values.remove(old) else {
            return false;
        };
        self.values.insert(new.into(), value);
        true
    }

    pub fn flag(&self, key: &str) -> bool {
        matches!(self.values.get(key), Some(WorldStateValue::Bool(true)))
    }

    pub fn set_flag(&mut self, key: impl Into<String>, value: bool) {
        self.set(key, WorldStateValue::Bool(value));
    }

    pub fn toggle_flag(&mut self, key: impl Into<String>) -> bool {
        let key = key.into();
        let value = !self.flag(&key);
        self.set_flag(key, value);
        value
    }

    pub fn counter(&self, key: &str) -> i32 {
        match self.values.get(key) {
            Some(WorldStateValue::Int(value)) => *value,
            _ => 0,
        }
    }

    pub fn set_counter(&mut self, key: impl Into<String>, value: i32) {
        self.set(key, WorldStateValue::Int(value));
    }

    pub fn add_counter(&mut self, key: impl Into<String>, delta: i32) -> i32 {
        let key = key.into();
        let value = self.counter(&key).saturating_add(delta);
        self.set_counter(key, value);
        value
    }

    pub fn float(&self, key: &str) -> Option<f32> {
        match self.values.get(key) {
            Some(WorldStateValue::Float(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn set_float(&mut self, key: impl Into<String>, value: f32) {
        self.set(key, WorldStateValue::Float(value));
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.values.get(key) {
            Some(WorldStateValue::Text(value)) => Some(value),
            _ => None,
        }
    }

    pub fn set_text(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.set(key, WorldStateValue::Text(value.into()));
    }
}
