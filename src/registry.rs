use std::collections::BTreeMap;

use crate::{AssetManifest, TextureAsset};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetLoadDiagnostics {
    pub errors: Vec<String>,
}

impl AssetLoadDiagnostics {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn require_ok(self) -> Result<(), String> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.join("\n"))
        }
    }
}

#[derive(Default)]
pub struct AssetRegistry {
    textures: BTreeMap<String, TextureAsset>,
}

impl AssetRegistry {
    pub fn load_textures(manifest: &AssetManifest) -> Self {
        Self::load_textures_with_diagnostics(manifest).0
    }

    pub fn load_textures_with_diagnostics(
        manifest: &AssetManifest,
    ) -> (Self, AssetLoadDiagnostics) {
        let mut registry = Self::default();
        let mut diagnostics = AssetLoadDiagnostics::default();
        for entry in manifest.entries() {
            match TextureAsset::load_ppm(&entry.path) {
                Ok(texture) => {
                    registry.textures.insert(entry.id.clone(), texture);
                }
                Err(err) => diagnostics.errors.push(format!(
                    "texture '{}' failed to load from '{}': {}",
                    entry.id, entry.path, err
                )),
            }
        }
        (registry, diagnostics)
    }

    pub fn insert_texture(&mut self, id: impl Into<String>, texture: TextureAsset) {
        self.textures.insert(id.into(), texture);
    }

    pub fn texture(&self, id: &str) -> Option<&TextureAsset> {
        self.textures.get(id)
    }

    pub fn texture_ids(&self) -> impl Iterator<Item = &str> {
        self.textures.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.textures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.textures.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::AssetRegistry;
    use crate::AssetManifest;

    #[test]
    fn texture_loading_reports_failures() {
        let manifest = AssetManifest::parse("missing=/tmp/lantern_missing_texture.ppm\n").unwrap();

        let (registry, diagnostics) = AssetRegistry::load_textures_with_diagnostics(&manifest);

        assert!(registry.is_empty());
        assert!(!diagnostics.is_ok());
        assert!(diagnostics.errors[0].contains("missing"));
    }
}
