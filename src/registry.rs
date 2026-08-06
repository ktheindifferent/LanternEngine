use std::collections::BTreeMap;

use crate::{AssetManifest, TextureAsset};

#[derive(Default)]
pub struct AssetRegistry {
    textures: BTreeMap<String, TextureAsset>,
}

impl AssetRegistry {
    pub fn load_textures(manifest: &AssetManifest) -> Self {
        let mut registry = Self::default();
        for entry in manifest.entries() {
            if let Ok(texture) = TextureAsset::load_ppm(&entry.path) {
                registry.textures.insert(entry.id.clone(), texture);
            }
        }
        registry
    }

    pub fn insert_texture(&mut self, id: impl Into<String>, texture: TextureAsset) {
        self.textures.insert(id.into(), texture);
    }

    pub fn texture(&self, id: &str) -> Option<&TextureAsset> {
        self.textures.get(id)
    }

    pub fn len(&self) -> usize {
        self.textures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.textures.is_empty()
    }
}
