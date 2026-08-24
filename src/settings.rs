use std::fs::{read_to_string, write};

#[derive(Default)]
pub struct Settings {
    entries: Vec<(String, String)>,
}

impl Settings {
    pub fn load(path: &str) -> Self {
        read_to_string(path)
            .ok()
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            settings.set(key.trim(), value.trim());
        }
        settings
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(entry, _)| entry == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn parse_value<T: std::str::FromStr>(&self, key: &str, fallback: T) -> T {
        self.get(key)
            .and_then(|value| value.parse().ok())
            .unwrap_or(fallback)
    }

    pub fn set(&mut self, key: &str, value: impl ToString) {
        if let Some((_, slot)) = self.entries.iter_mut().find(|(entry, _)| entry == key) {
            *slot = value.to_string();
        } else {
            self.entries.push((key.to_string(), value.to_string()));
        }
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        write(path, self.to_text()).map_err(|err| err.to_string())
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (key, value) in &self.entries {
            text.push_str(key);
            text.push('=');
            text.push_str(value);
            text.push('\n');
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn settings_parse_and_update_values() {
        let mut settings = Settings::parse("fullscreen=true\nscale=4\n");
        assert_eq!(settings.get("fullscreen"), Some("true"));
        assert_eq!(settings.parse_value("scale", 1), 4);
        settings.set("scale", 5);
        assert_eq!(settings.parse_value("scale", 1), 5);
        assert_eq!(settings.to_text(), "fullscreen=true\nscale=5\n");
    }
}
