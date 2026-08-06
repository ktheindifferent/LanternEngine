use std::fs::read_to_string;

#[derive(Clone)]
pub struct AssetEntry {
    pub id: String,
    pub path: String,
}

#[derive(Default, Clone)]
pub struct AssetManifest {
    entries: Vec<AssetEntry>,
}

impl AssetManifest {
    pub fn load(path: &str) -> Result<Self, String> {
        Self::parse(&read_to_string(path).map_err(|err| err.to_string())?)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut manifest = Self::default();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((id, path)) = line.split_once('=') else {
                return Err(format!("manifest line {} is missing '='", line_number + 1));
            };
            manifest.entries.push(AssetEntry {
                id: id.trim().to_string(),
                path: path.trim().to_string(),
            });
        }
        Ok(manifest)
    }

    pub fn get(&self, id: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.path.as_str())
    }

    pub fn entries(&self) -> &[AssetEntry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::AssetManifest;

    #[test]
    fn manifest_parses_comments_and_entries() {
        let manifest = AssetManifest::parse("# generated\nwall=assets/wall.ppm\n").unwrap();
        assert_eq!(manifest.get("wall"), Some("assets/wall.ppm"));
        assert_eq!(manifest.get("missing"), None);
    }
}
