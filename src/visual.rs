use std::fs::read_to_string;

use crate::{Color, Fog, Frame, Vec3};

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
    use super::VisualManifest;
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
}
