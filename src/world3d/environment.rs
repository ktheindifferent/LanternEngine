use std::fs::read_to_string;

use crate::{Color, DirectionalLight, Fog, SceneAtmosphere, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldEnvironment {
    pub atmosphere: SceneAtmosphere,
    pub light: DirectionalLight,
    pub terrain_albedo: Color,
}

impl Default for WorldEnvironment {
    fn default() -> Self {
        Self {
            atmosphere: SceneAtmosphere::default(),
            light: DirectionalLight::default(),
            terrain_albedo: Color::rgb(125, 150, 105),
        }
    }
}

impl WorldEnvironment {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path)
            .map_err(|err| format!("failed to read environment file '{path}': {err}"))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut environment = Self::default();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["sky_top", r, g, b] => {
                    environment.atmosphere.sky_top =
                        parse_environment_color("sky_top", r, g, b, line_number)?;
                }
                ["sky_horizon", r, g, b] => {
                    environment.atmosphere.sky_horizon =
                        parse_environment_color("sky_horizon", r, g, b, line_number)?;
                }
                ["ground_horizon", r, g, b] => {
                    environment.atmosphere.ground_horizon =
                        parse_environment_color("ground_horizon", r, g, b, line_number)?;
                }
                ["ground_near", r, g, b] => {
                    environment.atmosphere.ground_near =
                        parse_environment_color("ground_near", r, g, b, line_number)?;
                }
                ["fog", r, g, b, start, end] => {
                    environment.atmosphere.fog = Fog {
                        color: parse_environment_color("fog", r, g, b, line_number)?,
                        start: parse_environment_f32("fog", start, line_number)?,
                        end: parse_environment_f32("fog", end, line_number)?,
                    };
                }
                ["light", x, y, z, r, g, b, intensity] => {
                    environment.light = DirectionalLight {
                        direction: Vec3::new(
                            parse_environment_f32("light", x, line_number)?,
                            parse_environment_f32("light", y, line_number)?,
                            parse_environment_f32("light", z, line_number)?,
                        )
                        .normalized(),
                        color: parse_environment_color("light", r, g, b, line_number)?,
                        intensity: parse_environment_f32("light", intensity, line_number)?,
                    };
                }
                ["terrain_albedo", r, g, b] => {
                    environment.terrain_albedo =
                        parse_environment_color("terrain_albedo", r, g, b, line_number)?;
                }
                _ => {
                    let record = parts.first().copied().unwrap_or("empty");
                    return Err(format!(
                        "environment line {} has unknown or malformed '{}' record",
                        line_number + 1,
                        record
                    ));
                }
            }
        }
        environment.validate()?;
        Ok(environment)
    }

    pub fn validate(self) -> Result<(), String> {
        if self.atmosphere.fog.end <= self.atmosphere.fog.start {
            return Err("environment fog end must be greater than start".to_string());
        }
        if self.light.intensity < 0.0 {
            return Err("environment light intensity must be non-negative".to_string());
        }
        if self.light.direction.len() <= 0.0001 {
            return Err("environment light direction must be non-zero".to_string());
        }
        Ok(())
    }
}

fn parse_environment_color(
    record: &str,
    r: &str,
    g: &str,
    b: &str,
    line_number: usize,
) -> Result<Color, String> {
    Ok(Color::rgb(
        parse_environment_u8(record, r, line_number)?,
        parse_environment_u8(record, g, line_number)?,
        parse_environment_u8(record, b, line_number)?,
    ))
}

fn parse_environment_u8(record: &str, value: &str, line_number: usize) -> Result<u8, String> {
    value.parse().map_err(|_| {
        format!(
            "environment line {} '{record}' record has invalid color",
            line_number + 1
        )
    })
}

fn parse_environment_f32(record: &str, value: &str, line_number: usize) -> Result<f32, String> {
    value.parse().map_err(|_| {
        format!(
            "environment line {} '{record}' record has invalid number",
            line_number + 1
        )
    })
}

#[cfg(test)]
mod tests {
    use super::WorldEnvironment;
    use crate::{Color, Vec3};

    #[test]
    fn environment_manifest_parses_render_settings() {
        let environment = WorldEnvironment::parse(
            "\
sky_top 1 2 3
sky_horizon 4 5 6
ground_horizon 7 8 9
ground_near 10 11 12
fog 20 30 40 2 9
light -1 -2 -3 200 210 220 0.75
terrain_albedo 70 90 110
",
        )
        .unwrap();

        assert_eq!(environment.atmosphere.sky_top, Color::rgb(1, 2, 3));
        assert_eq!(environment.atmosphere.fog.color, Color::rgb(20, 30, 40));
        assert_eq!(
            environment.light.direction,
            Vec3::new(-1.0, -2.0, -3.0).normalized()
        );
        assert_eq!(environment.light.intensity, 0.75);
        assert_eq!(environment.terrain_albedo, Color::rgb(70, 90, 110));
    }

    #[test]
    fn environment_manifest_validates_fog_range() {
        let err = WorldEnvironment::parse("fog 1 2 3 9 2\n").unwrap_err();
        assert!(err.contains("fog end"));
    }

    #[test]
    fn environment_manifest_validates_light_direction() {
        let err = WorldEnvironment::parse("light 0 0 0 255 255 255 1\n").unwrap_err();
        assert!(err.contains("direction"));
    }
}
