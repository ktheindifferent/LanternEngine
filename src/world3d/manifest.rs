use std::fs::read_to_string;
use std::path::{Path, PathBuf};

use super::*;
use crate::{Color, FileWatcher, FirstPersonController, PointLight, VisualAssetCatalog};

impl World3D {
    pub fn load(path: &str) -> Result<Self, String> {
        Self::load_with_depth(Path::new(path), 0)
    }

    pub fn load_validated(path: &str, visuals: &VisualAssetCatalog) -> Result<Self, String> {
        let world = Self::load(path)?;
        world.validate(visuals).require_ok()?;
        Ok(world)
    }

    pub fn load_with_prefabs(
        path: &str,
        prefabs: &WorldPrefabCatalog,
        visuals: &VisualAssetCatalog,
    ) -> Result<Self, String> {
        Self::load_with_depth_and_prefabs(Path::new(path), 0, Some((prefabs, visuals)))
    }

    pub fn load_with_prefabs_validated(
        path: &str,
        prefabs: &WorldPrefabCatalog,
        visuals: &VisualAssetCatalog,
    ) -> Result<Self, String> {
        let world = Self::load_with_prefabs(path, prefabs, visuals)?;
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
        Self::parse_with_base(text, None, 0)
    }

    /// Parses an in-memory root document, resolving its relative `include`
    /// records against `base_dir`. Nested includes retain their own parent
    /// directories and the same depth limit and diagnostics as [`Self::load`].
    ///
    /// This never writes a staging file. Includes still read from disk, so
    /// interactive editors should call it on a background worker.
    pub fn parse_with_base_directory(text: &str, base_dir: &Path) -> Result<Self, String> {
        Self::parse_with_base(text, Some(base_dir), 0)
    }

    pub fn parse_with_prefabs(
        text: &str,
        prefabs: &WorldPrefabCatalog,
        visuals: &VisualAssetCatalog,
    ) -> Result<Self, String> {
        Self::parse_with_base_and_prefabs(text, None, 0, Some((prefabs, visuals)))
    }

    /// Like [`Self::parse_with_base_directory`], with prefab expansion available
    /// to both the in-memory root and its included documents. As with
    /// [`Self::load_with_prefabs`], call [`Self::validate`] separately when full
    /// visual/reference validation is required.
    pub fn parse_with_base_directory_and_prefabs(
        text: &str,
        base_dir: &Path,
        prefabs: &WorldPrefabCatalog,
        visuals: &VisualAssetCatalog,
    ) -> Result<Self, String> {
        Self::parse_with_base_and_prefabs(text, Some(base_dir), 0, Some((prefabs, visuals)))
    }

    fn load_with_depth(path: &Path, depth: usize) -> Result<Self, String> {
        Self::load_with_depth_and_prefabs(path, depth, None)
    }

    fn load_with_depth_and_prefabs(
        path: &Path,
        depth: usize,
        prefabs: Option<(&WorldPrefabCatalog, &VisualAssetCatalog)>,
    ) -> Result<Self, String> {
        if depth > 16 {
            return Err(format!(
                "world include depth exceeded while loading '{}'",
                path.display()
            ));
        }
        let text = read_to_string(path)
            .map_err(|err| format!("failed to read world file '{}': {}", path.display(), err))?;
        let base_dir = path.parent().map(Path::to_path_buf);
        Self::parse_with_base_and_prefabs(&text, base_dir.as_deref(), depth, prefabs)
    }

    fn parse_with_base(text: &str, base_dir: Option<&Path>, depth: usize) -> Result<Self, String> {
        Self::parse_with_base_and_prefabs(text, base_dir, depth, None)
    }

    fn parse_with_base_and_prefabs(
        text: &str,
        base_dir: Option<&Path>,
        depth: usize,
        prefabs: Option<(&WorldPrefabCatalog, &VisualAssetCatalog)>,
    ) -> Result<Self, String> {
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
                                parse_f32("entity", px, line_number)?,
                                parse_f32("entity", py, line_number)?,
                                parse_f32("entity", pz, line_number)?,
                            ),
                            rotation: Vec3::new(
                                parse_f32("entity", rx, line_number)?,
                                parse_f32("entity", ry, line_number)?,
                                parse_f32("entity", rz, line_number)?,
                            ),
                            scale: Vec3::new(
                                parse_f32("entity", sx, line_number)?,
                                parse_f32("entity", sy, line_number)?,
                                parse_f32("entity", sz, line_number)?,
                            ),
                        },
                        tags: Vec::new(),
                    });
                }
                ["use_prefab", prefab, id, px, py, pz, rx, ry, rz, sx, sy, sz] => {
                    let Some((prefabs, visuals)) = prefabs else {
                        return Err(format!(
                            "world line {} has 'use_prefab' record without prefab catalog",
                            line_number + 1
                        ));
                    };
                    let prefab_world = prefabs
                        .instantiate(
                            prefab,
                            id,
                            Transform3D {
                                position: Vec3::new(
                                    parse_f32("use_prefab", px, line_number)?,
                                    parse_f32("use_prefab", py, line_number)?,
                                    parse_f32("use_prefab", pz, line_number)?,
                                ),
                                rotation: Vec3::new(
                                    parse_f32("use_prefab", rx, line_number)?,
                                    parse_f32("use_prefab", ry, line_number)?,
                                    parse_f32("use_prefab", rz, line_number)?,
                                ),
                                scale: Vec3::new(
                                    parse_f32("use_prefab", sx, line_number)?,
                                    parse_f32("use_prefab", sy, line_number)?,
                                    parse_f32("use_prefab", sz, line_number)?,
                                ),
                            },
                            visuals,
                        )
                        .map_err(|err| {
                            format!("world line {} use_prefab: {}", line_number + 1, err)
                        })?;
                    world.merge(prefab_world);
                }
                ["spawn", id, x, y, z, yaw] => {
                    world.add_spawn(WorldSpawn {
                        id: (*id).to_string(),
                        position: Vec3::new(
                            parse_f32("spawn", x, line_number)?,
                            parse_f32("spawn", y, line_number)?,
                            parse_f32("spawn", z, line_number)?,
                        ),
                        yaw: parse_f32("spawn", yaw, line_number)?,
                    });
                }
                ["camera", id, spawn, pitch, fov_y_degrees, near, far] => {
                    world.add_camera_profile(WorldCameraProfile {
                        id: (*id).to_string(),
                        spawn: (*spawn).to_string(),
                        pitch: parse_f32("camera", pitch, line_number)?,
                        fov_y: parse_f32("camera", fov_y_degrees, line_number)?.to_radians(),
                        near: parse_f32("camera", near, line_number)?,
                        far: parse_f32("camera", far, line_number)?,
                    });
                }
                [
                    "controller",
                    id,
                    body_x,
                    body_y,
                    body_z,
                    ground_fallback,
                    ground_clearance,
                ] => {
                    let controller = FirstPersonController::default();
                    world.add_controller_profile(WorldControllerProfile {
                        id: (*id).to_string(),
                        config: WorldControllerConfig {
                            body_size: Vec3::new(
                                parse_f32("controller", body_x, line_number)?,
                                parse_f32("controller", body_y, line_number)?,
                                parse_f32("controller", body_z, line_number)?,
                            ),
                            ground_fallback: parse_f32("controller", ground_fallback, line_number)?,
                            ground_clearance: parse_f32(
                                "controller",
                                ground_clearance,
                                line_number,
                            )?,
                        },
                        walk_speed: controller.walk_speed,
                        sprint_speed: controller.sprint_speed,
                        jump_speed: controller.jump_speed,
                        gravity: controller.gravity,
                        mouse_sensitivity: controller.mouse_sensitivity,
                        eye_height: controller.eye_height,
                    });
                }
                [
                    "controller",
                    id,
                    body_x,
                    body_y,
                    body_z,
                    ground_fallback,
                    ground_clearance,
                    walk_speed,
                    sprint_speed,
                    jump_speed,
                    gravity,
                    mouse_sensitivity,
                    eye_height,
                ] => {
                    world.add_controller_profile(WorldControllerProfile {
                        id: (*id).to_string(),
                        config: WorldControllerConfig {
                            body_size: Vec3::new(
                                parse_f32("controller", body_x, line_number)?,
                                parse_f32("controller", body_y, line_number)?,
                                parse_f32("controller", body_z, line_number)?,
                            ),
                            ground_fallback: parse_f32("controller", ground_fallback, line_number)?,
                            ground_clearance: parse_f32(
                                "controller",
                                ground_clearance,
                                line_number,
                            )?,
                        },
                        walk_speed: parse_f32("controller", walk_speed, line_number)?,
                        sprint_speed: parse_f32("controller", sprint_speed, line_number)?,
                        jump_speed: parse_f32("controller", jump_speed, line_number)?,
                        gravity: parse_f32("controller", gravity, line_number)?,
                        mouse_sensitivity: parse_f32("controller", mouse_sensitivity, line_number)?,
                        eye_height: parse_f32("controller", eye_height, line_number)?,
                    });
                }
                ["transition", id, kind, duration] => {
                    world.add_transition(WorldTransition {
                        id: (*id).to_string(),
                        kind: parse_transition_kind(kind, line_number)?,
                        duration: parse_f32("transition", duration, line_number)?,
                    });
                }
                ["sequence", id, time, command @ ..] if !command.is_empty() => {
                    world.add_sequence_step(
                        *id,
                        WorldSequenceStep {
                            time: parse_f32("sequence", time, line_number)?,
                            command: parse_world_command(command, line_number)?,
                        },
                    );
                }
                ["light", id, x, y, z, r, g, b, intensity, radius] => {
                    world.add_light(WorldLight {
                        id: (*id).to_string(),
                        light: PointLight {
                            position: Vec3::new(
                                parse_f32("light", x, line_number)?,
                                parse_f32("light", y, line_number)?,
                                parse_f32("light", z, line_number)?,
                            ),
                            color: Color::rgb(
                                parse_u8("light", r, line_number)?,
                                parse_u8("light", g, line_number)?,
                                parse_u8("light", b, line_number)?,
                            ),
                            intensity: parse_f32("light", intensity, line_number)?,
                            radius: parse_f32("light", radius, line_number)?,
                        },
                    });
                }
                ["collider", id, min_x, min_y, min_z, max_x, max_y, max_z] => {
                    world.add_collider(WorldCollider {
                        id: (*id).to_string(),
                        bounds: Aabb::new(
                            Vec3::new(
                                parse_f32("collider", min_x, line_number)?,
                                parse_f32("collider", min_y, line_number)?,
                                parse_f32("collider", min_z, line_number)?,
                            ),
                            Vec3::new(
                                parse_f32("collider", max_x, line_number)?,
                                parse_f32("collider", max_y, line_number)?,
                                parse_f32("collider", max_z, line_number)?,
                            ),
                        ),
                    });
                }
                ["tags", id, tags @ ..] if !tags.is_empty() => {
                    if !world.set_entity_tags(
                        id,
                        tags.iter()
                            .map(|tag| (*tag).to_string())
                            .collect::<Vec<_>>(),
                    ) {
                        return Err(format!(
                            "world line {} has tags for missing entity '{}'",
                            line_number + 1,
                            id
                        ));
                    }
                }
                ["include", include_path] => {
                    let include_path = resolve_include_path(base_dir, include_path);
                    let included =
                        Self::load_with_depth_and_prefabs(&include_path, depth + 1, prefabs)
                            .map_err(|err| {
                                format!("world line {} include: {}", line_number + 1, err)
                            })?;
                    world.merge(included);
                }
                ["interactable", id, target, max_distance, command @ ..] if !command.is_empty() => {
                    world.add_interactable(WorldInteractable {
                        id: (*id).to_string(),
                        target: (*target).to_string(),
                        max_distance: parse_f32("interactable", max_distance, line_number)?,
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
                                parse_f32("trigger", min_x, line_number)?,
                                parse_f32("trigger", min_y, line_number)?,
                                parse_f32("trigger", min_z, line_number)?,
                            ),
                            Vec3::new(
                                parse_f32("trigger", max_x, line_number)?,
                                parse_f32("trigger", max_y, line_number)?,
                                parse_f32("trigger", max_z, line_number)?,
                            ),
                        ),
                        once: parse_trigger_once(mode, line_number)?,
                        commands: vec![parse_world_command(command, line_number)?],
                    });
                }
                _ => {
                    let record = parts.first().copied().unwrap_or("empty");
                    return Err(format!(
                        "world line {} has unknown or malformed '{}' record",
                        line_number + 1,
                        record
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
        for profile in &self.camera_profiles {
            if self.spawn(&profile.spawn).is_none() {
                diagnostics.errors.push(format!(
                    "camera profile '{}' references missing spawn '{}'",
                    profile.id, profile.spawn
                ));
            }
            if profile.fov_y <= 0.0 || profile.fov_y >= std::f32::consts::PI {
                diagnostics
                    .errors
                    .push(format!("camera profile '{}' has invalid fov", profile.id));
            }
            if profile.near <= 0.0 || profile.far <= profile.near {
                diagnostics.errors.push(format!(
                    "camera profile '{}' has invalid clipping range",
                    profile.id
                ));
            }
        }
        for profile in &self.controller_profiles {
            if profile.config.body_size.x <= 0.0
                || profile.config.body_size.y <= 0.0
                || profile.config.body_size.z <= 0.0
            {
                diagnostics.errors.push(format!(
                    "controller profile '{}' has non-positive body size",
                    profile.id
                ));
            }
            if profile.config.ground_clearance < 0.0 {
                diagnostics.errors.push(format!(
                    "controller profile '{}' has negative ground clearance",
                    profile.id
                ));
            }
            if profile.walk_speed <= 0.0
                || profile.sprint_speed <= 0.0
                || profile.jump_speed < 0.0
                || profile.gravity < 0.0
                || profile.mouse_sensitivity < 0.0
                || profile.eye_height <= 0.0
            {
                diagnostics.errors.push(format!(
                    "controller profile '{}' has invalid movement settings",
                    profile.id
                ));
            }
        }
        for transition in &self.transitions {
            if transition.duration < 0.0 {
                diagnostics.errors.push(format!(
                    "transition '{}' has negative duration",
                    transition.id
                ));
            }
        }
        for sequence in &self.sequences {
            for step in &sequence.steps {
                if step.time < 0.0 {
                    diagnostics
                        .errors
                        .push(format!("sequence '{}' has negative step time", sequence.id));
                }
            }
            validate_world_commands(
                &sequence
                    .steps
                    .iter()
                    .map(|step| step.command.clone())
                    .collect::<Vec<_>>(),
                self,
                &mut diagnostics,
                &format!("sequence '{}'", sequence.id),
            );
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

fn resolve_include_path(base_dir: Option<&Path>, include_path: &str) -> PathBuf {
    let include_path = Path::new(include_path);
    if include_path.is_absolute() {
        include_path.to_path_buf()
    } else {
        base_dir.unwrap_or_else(|| Path::new("")).join(include_path)
    }
}

fn parse_f32(record: &str, value: &str, line_number: usize) -> Result<f32, String> {
    value.parse().map_err(|_| {
        format!(
            "world line {} '{record}' record has invalid number",
            line_number + 1
        )
    })
}

fn parse_u8(record: &str, value: &str, line_number: usize) -> Result<u8, String> {
    value.parse().map_err(|_| {
        format!(
            "world line {} '{record}' record has invalid color",
            line_number + 1
        )
    })
}

fn parse_i32(record: &str, value: &str, line_number: usize) -> Result<i32, String> {
    value.parse().map_err(|_| {
        format!(
            "world line {} '{record}' record has invalid integer",
            line_number + 1
        )
    })
}

fn parse_bool(record: &str, value: &str, line_number: usize) -> Result<bool, String> {
    match value {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!(
            "world line {} '{record}' record has invalid boolean",
            line_number + 1,
        )),
    }
}

fn parse_trigger_once(value: &str, line_number: usize) -> Result<bool, String> {
    match value {
        "once" => Ok(true),
        "repeat" | "repeating" => Ok(false),
        _ => Err(format!(
            "world line {} 'trigger' record has invalid trigger mode",
            line_number + 1
        )),
    }
}

fn parse_transition_kind(value: &str, line_number: usize) -> Result<WorldTransitionKind, String> {
    match value {
        "fade" => Ok(WorldTransitionKind::Fade),
        _ => Err(format!(
            "world line {} 'transition' record has invalid transition kind",
            line_number + 1
        )),
    }
}

pub(super) fn parse_world_command(
    parts: &[&str],
    line_number: usize,
) -> Result<WorldCommand, String> {
    match parts {
        ["set_visible", id, visible] => Ok(WorldCommand::SetEntityVisible {
            id: (*id).to_string(),
            visible: parse_bool("set_visible", visible, line_number)?,
        }),
        ["toggle_visible", id] => Ok(WorldCommand::ToggleEntityVisible {
            id: (*id).to_string(),
        }),
        ["set_enabled", id, enabled] => Ok(WorldCommand::SetEntityEnabled {
            id: (*id).to_string(),
            enabled: parse_bool("set_enabled", enabled, line_number)?,
        }),
        ["toggle_enabled", id] => Ok(WorldCommand::ToggleEntityEnabled {
            id: (*id).to_string(),
        }),
        ["set_transform", id, px, py, pz, rx, ry, rz, sx, sy, sz] => {
            Ok(WorldCommand::SetEntityTransform {
                id: (*id).to_string(),
                transform: Transform3D {
                    position: Vec3::new(
                        parse_f32("set_transform", px, line_number)?,
                        parse_f32("set_transform", py, line_number)?,
                        parse_f32("set_transform", pz, line_number)?,
                    ),
                    rotation: Vec3::new(
                        parse_f32("set_transform", rx, line_number)?,
                        parse_f32("set_transform", ry, line_number)?,
                        parse_f32("set_transform", rz, line_number)?,
                    ),
                    scale: Vec3::new(
                        parse_f32("set_transform", sx, line_number)?,
                        parse_f32("set_transform", sy, line_number)?,
                        parse_f32("set_transform", sz, line_number)?,
                    ),
                },
            })
        }
        ["translate", id, x, y, z] => Ok(WorldCommand::TranslateEntity {
            id: (*id).to_string(),
            delta: Vec3::new(
                parse_f32("translate", x, line_number)?,
                parse_f32("translate", y, line_number)?,
                parse_f32("translate", z, line_number)?,
            ),
        }),
        ["move_to_spawn", id, spawn] => Ok(WorldCommand::MoveEntityToSpawn {
            id: (*id).to_string(),
            spawn: (*spawn).to_string(),
        }),
        ["set_light_intensity", id, intensity] => Ok(WorldCommand::SetLightIntensity {
            id: (*id).to_string(),
            intensity: parse_f32("set_light_intensity", intensity, line_number)?,
        }),
        ["set_spawn", id, x, y, z, yaw] => Ok(WorldCommand::SetSpawn {
            id: (*id).to_string(),
            position: Vec3::new(
                parse_f32("set_spawn", x, line_number)?,
                parse_f32("set_spawn", y, line_number)?,
                parse_f32("set_spawn", z, line_number)?,
            ),
            yaw: parse_f32("set_spawn", yaw, line_number)?,
        }),
        ["set_camera_profile", id] => Ok(WorldCommand::SetCameraProfile {
            id: (*id).to_string(),
        }),
        ["set_controller_profile", id] => Ok(WorldCommand::SetControllerProfile {
            id: (*id).to_string(),
        }),
        ["start_transition", id] => Ok(WorldCommand::StartTransition {
            id: (*id).to_string(),
        }),
        ["run_sequence", id] => Ok(WorldCommand::RunSequence {
            id: (*id).to_string(),
        }),
        ["move_player_to_spawn", spawn] => Ok(WorldCommand::MovePlayerToSpawn {
            spawn: (*spawn).to_string(),
        }),
        ["set_flag", key, value] => Ok(WorldCommand::SetFlag {
            key: (*key).to_string(),
            value: parse_bool("set_flag", value, line_number)?,
        }),
        ["toggle_flag", key] => Ok(WorldCommand::ToggleFlag {
            key: (*key).to_string(),
        }),
        ["set_counter", key, value] => Ok(WorldCommand::SetCounter {
            key: (*key).to_string(),
            value: parse_i32("set_counter", value, line_number)?,
        }),
        ["add_counter", key, delta] => Ok(WorldCommand::AddCounter {
            key: (*key).to_string(),
            delta: parse_i32("add_counter", delta, line_number)?,
        }),
        ["if_flag", key, value, command @ ..] if !command.is_empty() => Ok(WorldCommand::IfFlag {
            key: (*key).to_string(),
            value: parse_bool("if_flag", value, line_number)?,
            command: Box::new(parse_world_command(command, line_number)?),
        }),
        ["if_counter_at_least", key, value, command @ ..] if !command.is_empty() => {
            Ok(WorldCommand::IfCounterAtLeast {
                key: (*key).to_string(),
                value: parse_i32("if_counter_at_least", value, line_number)?,
                command: Box::new(parse_world_command(command, line_number)?),
            })
        }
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
            WorldCommand::SetCameraProfile { id } => {
                if world.camera_profile(id).is_none() {
                    diagnostics.errors.push(format!(
                        "{source} command references missing camera profile '{id}'"
                    ));
                }
            }
            WorldCommand::SetControllerProfile { id } => {
                if world.controller_profile(id).is_none() {
                    diagnostics.errors.push(format!(
                        "{source} command references missing controller profile '{id}'"
                    ));
                }
            }
            WorldCommand::StartTransition { id } => {
                if world.transition(id).is_none() {
                    diagnostics.errors.push(format!(
                        "{source} command references missing transition '{id}'"
                    ));
                }
            }
            WorldCommand::RunSequence { id } => {
                if world.sequence(id).is_none() {
                    diagnostics.errors.push(format!(
                        "{source} command references missing sequence '{id}'"
                    ));
                }
            }
            WorldCommand::MovePlayerToSpawn { spawn } => {
                if world.spawn(spawn).is_none() {
                    diagnostics.errors.push(format!(
                        "{source} command references missing spawn '{spawn}'"
                    ));
                }
            }
            WorldCommand::IfFlag { command, .. }
            | WorldCommand::IfCounterAtLeast { command, .. } => {
                validate_world_commands(
                    std::slice::from_ref(command.as_ref()),
                    world,
                    diagnostics,
                    source,
                );
            }
            WorldCommand::SetFlag { .. }
            | WorldCommand::ToggleFlag { .. }
            | WorldCommand::SetCounter { .. }
            | WorldCommand::AddCounter { .. } => {}
            WorldCommand::EmitSignal { .. } | WorldCommand::PlaySound { .. } => {}
        }
    }
}
