use std::fs::read_to_string;
use std::path::{Path, PathBuf};

use crate::{Color, Fog, Frame, Mesh, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct SceneAtmosphere {
    pub sky_top: Color,
    pub sky_horizon: Color,
    pub ground_horizon: Color,
    pub ground_near: Color,
    pub fog: Fog,
}

impl SceneAtmosphere {
    pub fn draw_background(self, frame: &mut Frame) {
        let height = frame.height().max(1) as i32;
        for y in 0..height {
            let t = y as f32 / height as f32;
            let color = if t < 0.5 {
                self.sky_top.mix(self.sky_horizon, t * 2.0)
            } else {
                self.ground_horizon.mix(self.ground_near, (t - 0.5) * 2.0)
            };
            frame.rect(0, y, frame.width() as i32, 1, color);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisualMaterialEntry {
    pub id: String,
    pub mesh: String,
    pub texture: Option<String>,
    pub albedo: Color,
    pub scale: Vec3,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualManifest {
    entries: Vec<VisualMaterialEntry>,
}

impl VisualManifest {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path).map_err(|err| err.to_string())?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            if parts.len() != 9 && parts.len() != 10 {
                return Err(format!(
                    "visual manifest line {} has wrong field count",
                    line_number + 1
                ));
            }
            let texture = if parts[2] == "-" {
                None
            } else {
                Some(parts[2].to_string())
            };
            entries.push(VisualMaterialEntry {
                id: parts[0].to_string(),
                mesh: parts[1].to_string(),
                texture,
                albedo: Color::rgb(
                    parse_u8(parts[3], line_number)?,
                    parse_u8(parts[4], line_number)?,
                    parse_u8(parts[5], line_number)?,
                ),
                scale: Vec3::new(
                    parse_f32(parts[6], line_number)?,
                    parse_f32(parts[7], line_number)?,
                    parse_f32(parts[8], line_number)?,
                ),
            });
        }
        Ok(Self { entries })
    }

    pub fn entries(&self) -> &[VisualMaterialEntry] {
        &self.entries
    }

    pub fn find(&self, id: &str) -> Option<&VisualMaterialEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }
}

#[derive(Clone, Debug)]
pub struct VisualAsset {
    pub id: String,
    pub mesh: Mesh,
    pub texture: Option<String>,
    pub albedo: Color,
    pub scale: Vec3,
}

impl VisualAsset {
    pub fn from_entry(
        entry: &VisualMaterialEntry,
        base_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        Ok(Self {
            id: entry.id.clone(),
            mesh: load_visual_mesh(&entry.mesh, entry.albedo, base_dir)?,
            texture: entry.texture.clone(),
            albedo: entry.albedo,
            scale: entry.scale,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct VisualAssetCatalog {
    assets: Vec<VisualAsset>,
}

impl VisualAssetCatalog {
    pub fn load(path: &str) -> Result<Self, String> {
        let manifest = VisualManifest::load(path)?;
        let base_dir = Path::new(path).parent().unwrap_or_else(|| Path::new(""));
        Self::from_manifest(&manifest, base_dir)
    }

    pub fn from_manifest(
        manifest: &VisualManifest,
        base_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let base_dir = base_dir.as_ref();
        let mut assets = Vec::with_capacity(manifest.entries().len());
        for entry in manifest.entries() {
            assets.push(VisualAsset::from_entry(entry, base_dir)?);
        }
        Ok(Self { assets })
    }

    pub fn assets(&self) -> &[VisualAsset] {
        &self.assets
    }

    pub fn find(&self, id: &str) -> Option<&VisualAsset> {
        self.assets.iter().find(|asset| asset.id == id)
    }
}

fn load_visual_mesh(mesh: &str, color: Color, base_dir: impl AsRef<Path>) -> Result<Mesh, String> {
    match mesh {
        "cube" => Ok(Mesh::cube(1.0, color)),
        "plane" => Ok(Mesh::plane(1.0, color)),
        "upright_quad" | "billboard" => Ok(Mesh::upright_quad(1.0, 1.0, color)),
        path => {
            let path = resolve_mesh_path(path, base_dir);
            Mesh::load_obj(
                path.to_str()
                    .ok_or_else(|| format!("mesh path '{}' is not valid utf-8", path.display()))?,
                color,
            )
        }
    }
}

fn resolve_mesh_path(path: &str, base_dir: impl AsRef<Path>) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.as_ref().join(path)
    }
}

fn parse_u8(value: &str, line_number: usize) -> Result<u8, String> {
    value
        .parse()
        .map_err(|_| format!("visual manifest line {} has invalid color", line_number + 1))
}

fn parse_f32(value: &str, line_number: usize) -> Result<f32, String> {
    value
        .parse()
        .map_err(|_| format!("visual manifest line {} has invalid scale", line_number + 1))
}

#[cfg(test)]
mod tests {
    use super::{VisualAssetCatalog, VisualManifest};
    use crate::Color;

    #[test]
    fn visual_manifest_parses_entries() {
        let manifest = VisualManifest::parse("wall cube old_stone 80 82 76 1 1.5 1\n").unwrap();
        let entry = manifest.find("wall").unwrap();

        assert_eq!(entry.mesh, "cube");
        assert_eq!(entry.texture.as_deref(), Some("old_stone"));
        assert_eq!(entry.albedo, Color::rgb(80, 82, 76));
        assert_eq!(entry.scale.y, 1.5);
    }

    #[test]
    fn visual_catalog_resolves_builtin_meshes() {
        let manifest =
            VisualManifest::parse("marker upright_quad trail_sign 146 116 71 0.58 0.5 1\n")
                .unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let marker = catalog.find("marker").unwrap();

        assert_eq!(marker.mesh.indices().len(), 6);
        assert_eq!(marker.texture.as_deref(), Some("trail_sign"));
        assert_eq!(marker.scale.x, 0.58);
    }
}
