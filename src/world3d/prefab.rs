use std::collections::HashMap;
use std::fs::read_to_string;

use super::manifest::parse_world_command;
use super::*;
use crate::VisualAssetCatalog;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldPrefabCatalog {
    prefabs: Vec<WorldPrefab>,
    index_by_id: HashMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldPrefab {
    pub id: String,
    pub visual: String,
    pub scale: Vec3,
    pub tags: Vec<String>,
    pub collider: WorldPrefabCollider,
    pub interactables: Vec<WorldPrefabInteractable>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldPrefabCollider {
    #[default]
    None,
    Visual,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldPrefabInteractable {
    pub suffix: String,
    pub max_distance: f32,
    pub commands: Vec<WorldCommand>,
}

impl WorldPrefabCatalog {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path)
            .map_err(|err| format!("failed to read prefab file '{path}': {err}"))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut catalog = Self::default();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["prefab", id, visual, sx, sy, sz] => {
                    catalog.add(WorldPrefab {
                        id: (*id).to_string(),
                        visual: (*visual).to_string(),
                        scale: Vec3::new(
                            parse_prefab_f32("prefab", sx, line_number)?,
                            parse_prefab_f32("prefab", sy, line_number)?,
                            parse_prefab_f32("prefab", sz, line_number)?,
                        ),
                        tags: Vec::new(),
                        collider: WorldPrefabCollider::None,
                        interactables: Vec::new(),
                    });
                }
                ["prefab_tags", id, tags @ ..] if !tags.is_empty() => {
                    let Some(prefab) = catalog.prefab_mut(id) else {
                        return Err(format!(
                            "prefab line {} has tags for missing prefab '{}'",
                            line_number + 1,
                            id
                        ));
                    };
                    prefab.tags = tags.iter().map(|tag| (*tag).to_string()).collect();
                }
                ["prefab_collider", id, mode] => {
                    let Some(prefab) = catalog.prefab_mut(id) else {
                        return Err(format!(
                            "prefab line {} has collider for missing prefab '{}'",
                            line_number + 1,
                            id
                        ));
                    };
                    prefab.collider = match *mode {
                        "none" => WorldPrefabCollider::None,
                        "visual" => WorldPrefabCollider::Visual,
                        _ => {
                            return Err(format!(
                                "prefab line {} 'prefab_collider' record has invalid mode",
                                line_number + 1
                            ));
                        }
                    };
                }
                [
                    "prefab_interactable",
                    id,
                    suffix,
                    max_distance,
                    command @ ..,
                ] if !command.is_empty() => {
                    let interactable = WorldPrefabInteractable {
                        suffix: (*suffix).to_string(),
                        max_distance: parse_prefab_f32(
                            "prefab_interactable",
                            max_distance,
                            line_number,
                        )?,
                        commands: vec![parse_world_command(command, line_number)?],
                    };
                    let Some(prefab) = catalog.prefab_mut(id) else {
                        return Err(format!(
                            "prefab line {} has interactable for missing prefab '{}'",
                            line_number + 1,
                            id
                        ));
                    };
                    prefab.interactables.push(interactable);
                }
                _ => {
                    let record = parts.first().copied().unwrap_or("empty");
                    return Err(format!(
                        "prefab line {} has unknown or malformed '{}' record",
                        line_number + 1,
                        record
                    ));
                }
            }
        }
        Ok(catalog)
    }

    pub fn prefabs(&self) -> &[WorldPrefab] {
        &self.prefabs
    }

    pub fn find(&self, id: &str) -> Option<&WorldPrefab> {
        self.index_by_id
            .get(id)
            .and_then(|&index| self.prefabs.get(index))
    }

    pub fn instantiate(
        &self,
        prefab_id: &str,
        instance_id: &str,
        mut transform: Transform3D,
        visuals: &VisualAssetCatalog,
    ) -> Result<World3D, String> {
        let prefab = self
            .find(prefab_id)
            .ok_or_else(|| format!("missing prefab '{prefab_id}'"))?;
        transform.scale = Vec3::new(
            transform.scale.x * prefab.scale.x,
            transform.scale.y * prefab.scale.y,
            transform.scale.z * prefab.scale.z,
        );
        let entity = WorldEntity {
            id: instance_id.to_string(),
            visual: prefab.visual.clone(),
            transform,
            tags: prefab.tags.clone(),
        };
        let mut world = World3D::default();
        world.add_entity(entity.clone());
        if prefab.collider == WorldPrefabCollider::Visual {
            let asset = visuals.find(&prefab.visual).ok_or_else(|| {
                format!(
                    "prefab '{}' references missing visual '{}'",
                    prefab.id, prefab.visual
                )
            })?;
            world.add_collider(collider_for_entity(&entity, asset));
        }
        for interactable in &prefab.interactables {
            world.add_interactable(WorldInteractable {
                id: format!("{instance_id}_{}", interactable.suffix),
                target: instance_id.to_string(),
                max_distance: interactable.max_distance,
                commands: interactable
                    .commands
                    .iter()
                    .map(|command| instantiate_command(command, instance_id))
                    .collect(),
            });
        }
        Ok(world)
    }

    pub fn validate(&self, visuals: &VisualAssetCatalog) -> WorldDiagnostics {
        let mut diagnostics = WorldDiagnostics::default();
        for prefab in &self.prefabs {
            if visuals.find(&prefab.visual).is_none() {
                diagnostics.errors.push(format!(
                    "prefab '{}' references missing visual '{}'",
                    prefab.id, prefab.visual
                ));
            }
            if prefab.scale.x <= 0.0 || prefab.scale.y <= 0.0 || prefab.scale.z <= 0.0 {
                diagnostics
                    .errors
                    .push(format!("prefab '{}' has non-positive scale", prefab.id));
            }
            for interactable in &prefab.interactables {
                if interactable.max_distance <= 0.0 {
                    diagnostics.errors.push(format!(
                        "prefab '{}' interactable '{}' has non-positive max distance",
                        prefab.id, interactable.suffix
                    ));
                }
            }
        }
        diagnostics
    }

    fn add(&mut self, prefab: WorldPrefab) {
        if let Some(&index) = self.index_by_id.get(&prefab.id) {
            self.prefabs[index] = prefab;
        } else {
            self.index_by_id
                .insert(prefab.id.clone(), self.prefabs.len());
            self.prefabs.push(prefab);
        }
    }

    fn prefab_mut(&mut self, id: &str) -> Option<&mut WorldPrefab> {
        self.index_by_id
            .get(id)
            .and_then(|&index| self.prefabs.get_mut(index))
    }
}

fn instantiate_command(command: &WorldCommand, instance_id: &str) -> WorldCommand {
    match command {
        WorldCommand::SetEntityVisible { id, visible } => WorldCommand::SetEntityVisible {
            id: instance_token(id, instance_id),
            visible: *visible,
        },
        WorldCommand::ToggleEntityVisible { id } => WorldCommand::ToggleEntityVisible {
            id: instance_token(id, instance_id),
        },
        WorldCommand::SetEntityEnabled { id, enabled } => WorldCommand::SetEntityEnabled {
            id: instance_token(id, instance_id),
            enabled: *enabled,
        },
        WorldCommand::ToggleEntityEnabled { id } => WorldCommand::ToggleEntityEnabled {
            id: instance_token(id, instance_id),
        },
        WorldCommand::SetEntityTransform { id, transform } => WorldCommand::SetEntityTransform {
            id: instance_token(id, instance_id),
            transform: *transform,
        },
        WorldCommand::TranslateEntity { id, delta } => WorldCommand::TranslateEntity {
            id: instance_token(id, instance_id),
            delta: *delta,
        },
        WorldCommand::MoveEntityToSpawn { id, spawn } => WorldCommand::MoveEntityToSpawn {
            id: instance_token(id, instance_id),
            spawn: instance_token(spawn, instance_id),
        },
        WorldCommand::SetLightIntensity { id, intensity } => WorldCommand::SetLightIntensity {
            id: instance_token(id, instance_id),
            intensity: *intensity,
        },
        WorldCommand::SetSpawn { id, position, yaw } => WorldCommand::SetSpawn {
            id: instance_token(id, instance_id),
            position: *position,
            yaw: *yaw,
        },
        WorldCommand::SetCameraProfile { id } => WorldCommand::SetCameraProfile { id: id.clone() },
        WorldCommand::SetControllerProfile { id } => {
            WorldCommand::SetControllerProfile { id: id.clone() }
        }
        WorldCommand::StartTransition { id } => WorldCommand::StartTransition { id: id.clone() },
        WorldCommand::RunSequence { id } => WorldCommand::RunSequence { id: id.clone() },
        WorldCommand::MovePlayerToSpawn { spawn } => WorldCommand::MovePlayerToSpawn {
            spawn: spawn.clone(),
        },
        WorldCommand::SetFlag { key, value } => WorldCommand::SetFlag {
            key: instance_token(key, instance_id),
            value: *value,
        },
        WorldCommand::ToggleFlag { key } => WorldCommand::ToggleFlag {
            key: instance_token(key, instance_id),
        },
        WorldCommand::SetCounter { key, value } => WorldCommand::SetCounter {
            key: instance_token(key, instance_id),
            value: *value,
        },
        WorldCommand::AddCounter { key, delta } => WorldCommand::AddCounter {
            key: instance_token(key, instance_id),
            delta: *delta,
        },
        WorldCommand::IfFlag {
            key,
            value,
            command,
        } => WorldCommand::IfFlag {
            key: instance_token(key, instance_id),
            value: *value,
            command: Box::new(instantiate_command(command, instance_id)),
        },
        WorldCommand::IfCounterAtLeast {
            key,
            value,
            command,
        } => WorldCommand::IfCounterAtLeast {
            key: instance_token(key, instance_id),
            value: *value,
            command: Box::new(instantiate_command(command, instance_id)),
        },
        WorldCommand::EmitSignal { signal } => WorldCommand::EmitSignal {
            signal: instance_token(signal, instance_id),
        },
        WorldCommand::PlaySound { id } => WorldCommand::PlaySound {
            id: instance_token(id, instance_id),
        },
    }
}

fn instance_token(value: &str, instance_id: &str) -> String {
    value.replace("{id}", instance_id)
}

fn parse_prefab_f32(record: &str, value: &str, line_number: usize) -> Result<f32, String> {
    value.parse().map_err(|_| {
        format!(
            "prefab line {} '{record}' record has invalid number",
            line_number + 1
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{WorldPrefabCatalog, WorldPrefabCollider};
    use crate::{Transform3D, Vec3, VisualAssetCatalog, VisualManifest, WorldCommand};

    #[test]
    fn prefab_catalog_parses_records() {
        let catalog = WorldPrefabCatalog::parse(
            "\
prefab crate_box crate 1 2 3
prefab_tags crate_box prop pickup
prefab_collider crate_box visual
prefab_interactable crate_box use 2.5 emit_signal {id}_used
",
        )
        .unwrap();

        let prefab = catalog.find("crate_box").unwrap();
        assert_eq!(prefab.visual, "crate");
        assert_eq!(prefab.scale, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(prefab.tags, ["prop", "pickup"]);
        assert_eq!(prefab.collider, WorldPrefabCollider::Visual);
        assert_eq!(prefab.interactables.len(), 1);
    }

    #[test]
    fn prefab_instantiates_world_records() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let catalog = WorldPrefabCatalog::parse(
            "\
prefab crate_box crate 1 1 1
prefab_tags crate_box prop pickup
prefab_collider crate_box visual
prefab_interactable crate_box use 2.5 emit_signal {id}_used
",
        )
        .unwrap();

        let world = catalog
            .instantiate(
                "crate_box",
                "crate_a",
                Transform3D::from_position(Vec3::new(2.0, 0.5, 1.0)),
                &visuals,
            )
            .unwrap();

        assert!(world.entity_has_tag("crate_a", "pickup"));
        assert!(world.collider("crate_a").is_some());
        let interactable = world.interactable("crate_a_use").unwrap();
        assert_eq!(interactable.target, "crate_a");
        assert_eq!(
            interactable.commands[0],
            WorldCommand::EmitSignal {
                signal: "crate_a_used".to_string()
            }
        );
    }

    #[test]
    fn prefab_validation_reports_missing_visuals() {
        let visuals = VisualAssetCatalog::default();
        let catalog = WorldPrefabCatalog::parse("prefab crate_box crate 1 1 1\n").unwrap();

        let diagnostics = catalog.validate(&visuals);

        assert!(!diagnostics.is_ok());
        assert!(diagnostics.errors[0].contains("missing visual"));
    }
}
