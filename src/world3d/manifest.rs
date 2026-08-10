use std::fs::read_to_string;

use super::*;
use crate::{Color, FileWatcher, PointLight, VisualAssetCatalog};

impl World3D {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path).map_err(|err| err.to_string())?;
        Self::parse(&text)
    }

    pub fn load_validated(path: &str, visuals: &VisualAssetCatalog) -> Result<Self, String> {
        let world = Self::load(path)?;
        world.validate(visuals).require_ok()?;
        Ok(world)
    }

    pub fn reload_if_changed(
        path: &str,
        watcher: &mut FileWatcher,
        visuals: &VisualAssetCatalog,
    ) -> Result<Option<Self>, String> {
        if watcher.check_changed()? {
            Self::load_validated(path, visuals).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut world = Self::default();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["entity", id, visual, px, py, pz, rx, ry, rz, sx, sy, sz] => {
                    world.add_entity(WorldEntity {
                        id: (*id).to_string(),
                        visual: (*visual).to_string(),
                        transform: Transform3D {
                            position: Vec3::new(
                                parse_f32(px, line_number)?,
                                parse_f32(py, line_number)?,
                                parse_f32(pz, line_number)?,
                            ),
                            rotation: Vec3::new(
                                parse_f32(rx, line_number)?,
                                parse_f32(ry, line_number)?,
                                parse_f32(rz, line_number)?,
                            ),
                            scale: Vec3::new(
                                parse_f32(sx, line_number)?,
                                parse_f32(sy, line_number)?,
                                parse_f32(sz, line_number)?,
                            ),
                        },
                    });
                }
                ["spawn", id, x, y, z, yaw] => {
                    world.add_spawn(WorldSpawn {
                        id: (*id).to_string(),
                        position: Vec3::new(
                            parse_f32(x, line_number)?,
                            parse_f32(y, line_number)?,
                            parse_f32(z, line_number)?,
                        ),
                        yaw: parse_f32(yaw, line_number)?,
                    });
                }
                ["light", id, x, y, z, r, g, b, intensity, radius] => {
                    world.add_light(WorldLight {
                        id: (*id).to_string(),
                        light: PointLight {
                            position: Vec3::new(
                                parse_f32(x, line_number)?,
                                parse_f32(y, line_number)?,
                                parse_f32(z, line_number)?,
                            ),
                            color: Color::rgb(
                                parse_u8(r, line_number)?,
                                parse_u8(g, line_number)?,
                                parse_u8(b, line_number)?,
                            ),
                            intensity: parse_f32(intensity, line_number)?,
                            radius: parse_f32(radius, line_number)?,
                        },
                    });
                }
                ["collider", id, min_x, min_y, min_z, max_x, max_y, max_z] => {
                    world.add_collider(WorldCollider {
                        id: (*id).to_string(),
                        bounds: Aabb::new(
                            Vec3::new(
                                parse_f32(min_x, line_number)?,
                                parse_f32(min_y, line_number)?,
                                parse_f32(min_z, line_number)?,
                            ),
                            Vec3::new(
                                parse_f32(max_x, line_number)?,
                                parse_f32(max_y, line_number)?,
                                parse_f32(max_z, line_number)?,
                            ),
                        ),
                    });
                }
                ["interactable", id, target, max_distance, command @ ..] if !command.is_empty() => {
                    world.add_interactable(WorldInteractable {
                        id: (*id).to_string(),
                        target: (*target).to_string(),
                        max_distance: parse_f32(max_distance, line_number)?,
                        commands: vec![parse_world_command(command, line_number)?],
                    });
                }
                [
                    "trigger",
                    id,
                    min_x,
                    min_y,
                    min_z,
                    max_x,
                    max_y,
                    max_z,
                    mode,
                    command @ ..,
                ] if !command.is_empty() => {
                    world.add_trigger(WorldTrigger {
                        id: (*id).to_string(),
                        bounds: Aabb::new(
                            Vec3::new(
                                parse_f32(min_x, line_number)?,
                                parse_f32(min_y, line_number)?,
                                parse_f32(min_z, line_number)?,
                            ),
                            Vec3::new(
                                parse_f32(max_x, line_number)?,
                                parse_f32(max_y, line_number)?,
                                parse_f32(max_z, line_number)?,
                            ),
                        ),
                        once: parse_trigger_once(mode, line_number)?,
                        commands: vec![parse_world_command(command, line_number)?],
                    });
                }
                _ => {
                    return Err(format!(
                        "world line {} has unknown record or wrong field count",
                        line_number + 1
                    ));
                }
            }
        }
        Ok(world)
    }

    pub fn validate(&self, visuals: &VisualAssetCatalog) -> WorldDiagnostics {
        let mut diagnostics = WorldDiagnostics::default();
        for entity in &self.entities {
            if visuals.find(&entity.visual).is_none() {
                diagnostics.errors.push(format!(
                    "entity '{}' references missing visual '{}'",
                    entity.id, entity.visual
                ));
            }
            if entity.transform.scale.x <= 0.0
                || entity.transform.scale.y <= 0.0
                || entity.transform.scale.z <= 0.0
            {
                diagnostics
                    .errors
                    .push(format!("entity '{}' has non-positive scale", entity.id));
            }
        }
        for light in &self.lights {
            if light.light.intensity < 0.0 {
                diagnostics
                    .errors
                    .push(format!("light '{}' has negative intensity", light.id));
            }
            if light.light.radius <= 0.0 {
                diagnostics
                    .errors
                    .push(format!("light '{}' has non-positive radius", light.id));
            }
        }
        for collider in &self.colliders {
            if collider.bounds.max.x < collider.bounds.min.x
                || collider.bounds.max.y < collider.bounds.min.y
                || collider.bounds.max.z < collider.bounds.min.z
            {
                diagnostics
                    .errors
                    .push(format!("collider '{}' has inverted bounds", collider.id));
            }
        }
        for interactable in &self.interactables {
            if self.entity(&interactable.target).is_none() {
                diagnostics.errors.push(format!(
                    "interactable '{}' targets missing entity '{}'",
                    interactable.id, interactable.target
                ));
            }
            if interactable.max_distance <= 0.0 {
                diagnostics.errors.push(format!(
                    "interactable '{}' has non-positive max distance",
                    interactable.id
                ));
            }
            validate_world_commands(
                &interactable.commands,
                self,
                &mut diagnostics,
                &format!("interactable '{}'", interactable.id),
            );
        }
        for trigger in &self.triggers {
            if trigger.bounds.max.x < trigger.bounds.min.x
                || trigger.bounds.max.y < trigger.bounds.min.y
                || trigger.bounds.max.z < trigger.bounds.min.z
            {
                diagnostics
                    .errors
                    .push(format!("trigger '{}' has inverted bounds", trigger.id));
            }
            validate_world_commands(
                &trigger.commands,
                self,
                &mut diagnostics,
                &format!("trigger '{}'", trigger.id),
            );
        }
        diagnostics
    }
}

fn parse_f32(value: &str, line_number: usize) -> Result<f32, String> {
    value
        .parse()
        .map_err(|_| format!("world line {} has invalid number", line_number + 1))
}

fn parse_u8(value: &str, line_number: usize) -> Result<u8, String> {
    value
        .parse()
        .map_err(|_| format!("world line {} has invalid color", line_number + 1))
}

fn parse_bool(value: &str, line_number: usize) -> Result<bool, String> {
    match value {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!(
            "world line {} has invalid boolean",
            line_number + 1
        )),
    }
}

fn parse_trigger_once(value: &str, line_number: usize) -> Result<bool, String> {
    match value {
        "once" => Ok(true),
        "repeat" | "repeating" => Ok(false),
        _ => Err(format!(
            "world line {} has invalid trigger mode",
            line_number + 1
        )),
    }
}

fn parse_world_command(parts: &[&str], line_number: usize) -> Result<WorldCommand, String> {
    match parts {
        ["set_visible", id, visible] => Ok(WorldCommand::SetEntityVisible {
            id: (*id).to_string(),
            visible: parse_bool(visible, line_number)?,
        }),
        ["toggle_visible", id] => Ok(WorldCommand::ToggleEntityVisible {
            id: (*id).to_string(),
        }),
        ["set_enabled", id, enabled] => Ok(WorldCommand::SetEntityEnabled {
            id: (*id).to_string(),
            enabled: parse_bool(enabled, line_number)?,
        }),
        ["toggle_enabled", id] => Ok(WorldCommand::ToggleEntityEnabled {
            id: (*id).to_string(),
        }),
        ["set_transform", id, px, py, pz, rx, ry, rz, sx, sy, sz] => {
            Ok(WorldCommand::SetEntityTransform {
                id: (*id).to_string(),
                transform: Transform3D {
                    position: Vec3::new(
                        parse_f32(px, line_number)?,
                        parse_f32(py, line_number)?,
                        parse_f32(pz, line_number)?,
                    ),
                    rotation: Vec3::new(
                        parse_f32(rx, line_number)?,
                        parse_f32(ry, line_number)?,
                        parse_f32(rz, line_number)?,
                    ),
                    scale: Vec3::new(
                        parse_f32(sx, line_number)?,
                        parse_f32(sy, line_number)?,
                        parse_f32(sz, line_number)?,
                    ),
                },
            })
        }
        ["translate", id, x, y, z] => Ok(WorldCommand::TranslateEntity {
            id: (*id).to_string(),
            delta: Vec3::new(
                parse_f32(x, line_number)?,
                parse_f32(y, line_number)?,
                parse_f32(z, line_number)?,
            ),
        }),
        ["move_to_spawn", id, spawn] => Ok(WorldCommand::MoveEntityToSpawn {
            id: (*id).to_string(),
            spawn: (*spawn).to_string(),
        }),
        ["set_light_intensity", id, intensity] => Ok(WorldCommand::SetLightIntensity {
            id: (*id).to_string(),
            intensity: parse_f32(intensity, line_number)?,
        }),
        ["set_spawn", id, x, y, z, yaw] => Ok(WorldCommand::SetSpawn {
            id: (*id).to_string(),
            position: Vec3::new(
                parse_f32(x, line_number)?,
                parse_f32(y, line_number)?,
                parse_f32(z, line_number)?,
            ),
            yaw: parse_f32(yaw, line_number)?,
        }),
        ["emit_signal", signal] => Ok(WorldCommand::EmitSignal {
            signal: (*signal).to_string(),
        }),
        ["play_sound", id] => Ok(WorldCommand::PlaySound {
            id: (*id).to_string(),
        }),
        _ => Err(format!(
            "world line {} has unknown command or wrong field count",
            line_number + 1
        )),
    }
}

fn validate_world_commands(
    commands: &[WorldCommand],
    world: &World3D,
    diagnostics: &mut WorldDiagnostics,
    source: &str,
) {
    for command in commands {
        match command {
            WorldCommand::SetEntityVisible { id, .. }
            | WorldCommand::ToggleEntityVisible { id }
            | WorldCommand::SetEntityEnabled { id, .. }
            | WorldCommand::ToggleEntityEnabled { id }
            | WorldCommand::SetEntityTransform { id, .. }
            | WorldCommand::TranslateEntity { id, .. } => {
                if world.entity(id).is_none() {
                    diagnostics
                        .errors
                        .push(format!("{source} command references missing entity '{id}'"));
                }
            }
            WorldCommand::MoveEntityToSpawn { id, spawn } => {
                if world.entity(id).is_none() {
                    diagnostics
                        .errors
                        .push(format!("{source} command references missing entity '{id}'"));
                }
                if world.spawn(spawn).is_none() {
                    diagnostics.errors.push(format!(
                        "{source} command references missing spawn '{spawn}'"
                    ));
                }
            }
            WorldCommand::SetLightIntensity { id, .. } => {
                if world.light(id).is_none() {
                    diagnostics
                        .errors
                        .push(format!("{source} command references missing light '{id}'"));
                }
            }
            WorldCommand::SetSpawn { id, .. } => {
                if world.spawn(id).is_none() {
                    diagnostics
                        .errors
                        .push(format!("{source} command references missing spawn '{id}'"));
                }
            }
            WorldCommand::EmitSignal { .. } | WorldCommand::PlaySound { .. } => {}
        }
    }
}
