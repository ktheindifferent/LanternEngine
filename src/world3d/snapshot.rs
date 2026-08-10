use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldRuntimeSnapshot {
    pub state: WorldState,
    pub hidden_entities: Vec<String>,
    pub disabled_entities: Vec<String>,
    pub fired_triggers: Vec<String>,
    pub entities: Vec<WorldSnapshotEntity>,
    pub spawns: Vec<WorldSnapshotSpawn>,
    pub lights: Vec<WorldSnapshotLight>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldSnapshotRestoreReport {
    pub restored_state_values: usize,
    pub restored_hidden_entities: usize,
    pub restored_disabled_entities: usize,
    pub restored_fired_triggers: usize,
    pub restored_entity_transforms: usize,
    pub restored_spawns: usize,
    pub restored_lights: usize,
    pub missing_hidden_entities: Vec<String>,
    pub missing_disabled_entities: Vec<String>,
    pub missing_fired_triggers: Vec<String>,
    pub missing_entity_transforms: Vec<String>,
    pub missing_spawns: Vec<String>,
    pub missing_lights: Vec<String>,
    pub invalid_records: Vec<String>,
}

impl WorldSnapshotRestoreReport {
    pub fn is_ok(&self) -> bool {
        self.missing_hidden_entities.is_empty()
            && self.missing_disabled_entities.is_empty()
            && self.missing_fired_triggers.is_empty()
            && self.missing_entity_transforms.is_empty()
            && self.missing_spawns.is_empty()
            && self.missing_lights.is_empty()
            && self.invalid_records.is_empty()
    }

    pub fn restored_records(&self) -> usize {
        self.restored_state_values
            + self.restored_hidden_entities
            + self.restored_disabled_entities
            + self.restored_fired_triggers
            + self.restored_entity_transforms
            + self.restored_spawns
            + self.restored_lights
    }

    pub fn warning_count(&self) -> usize {
        self.missing_hidden_entities.len()
            + self.missing_disabled_entities.len()
            + self.missing_fired_triggers.len()
            + self.missing_entity_transforms.len()
            + self.missing_spawns.len()
            + self.missing_lights.len()
            + self.invalid_records.len()
    }

    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        append_missing_warnings(
            &mut warnings,
            "missing hidden entity",
            &self.missing_hidden_entities,
        );
        append_missing_warnings(
            &mut warnings,
            "missing disabled entity",
            &self.missing_disabled_entities,
        );
        append_missing_warnings(
            &mut warnings,
            "missing fired trigger",
            &self.missing_fired_triggers,
        );
        append_missing_warnings(
            &mut warnings,
            "missing entity transform",
            &self.missing_entity_transforms,
        );
        append_missing_warnings(&mut warnings, "missing spawn", &self.missing_spawns);
        append_missing_warnings(&mut warnings, "missing light", &self.missing_lights);
        warnings.extend(self.invalid_records.iter().cloned());
        warnings
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSnapshotEntity {
    pub id: String,
    pub transform: Transform3D,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSnapshotSpawn {
    pub id: String,
    pub position: Vec3,
    pub yaw: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSnapshotLight {
    pub id: String,
    pub intensity: f32,
}

impl WorldRuntimeSnapshot {
    pub fn to_text(&self) -> String {
        let mut lines = Vec::new();
        let mut state: Vec<_> = self.state.values().iter().collect();
        state.sort_by(|(a, _), (b, _)| a.cmp(b));
        for (key, value) in state {
            match value {
                WorldStateValue::Bool(value) => lines.push(format!("flag {key} {value}")),
                WorldStateValue::Int(value) => lines.push(format!("counter {key} {value}")),
                WorldStateValue::Float(value) => lines.push(format!("float {key} {value}")),
                WorldStateValue::Text(value) => lines.push(format!("text {key} {value}")),
            }
        }

        append_ids(&mut lines, "hidden", &self.hidden_entities);
        append_ids(&mut lines, "disabled", &self.disabled_entities);
        append_ids(&mut lines, "fired_trigger", &self.fired_triggers);

        let mut entities = self.entities.clone();
        entities.sort_by(|a, b| a.id.cmp(&b.id));
        for entity in entities {
            lines.push(format!(
                "entity_transform {} {} {} {} {} {} {} {} {} {}",
                entity.id,
                entity.transform.position.x,
                entity.transform.position.y,
                entity.transform.position.z,
                entity.transform.rotation.x,
                entity.transform.rotation.y,
                entity.transform.rotation.z,
                entity.transform.scale.x,
                entity.transform.scale.y,
                entity.transform.scale.z
            ));
        }

        let mut spawns = self.spawns.clone();
        spawns.sort_by(|a, b| a.id.cmp(&b.id));
        for spawn in spawns {
            lines.push(format!(
                "spawn {} {} {} {} {}",
                spawn.id, spawn.position.x, spawn.position.y, spawn.position.z, spawn.yaw
            ));
        }

        let mut lights = self.lights.clone();
        lights.sort_by(|a, b| a.id.cmp(&b.id));
        for light in lights {
            lines.push(format!("light {} {}", light.id, light.intensity));
        }

        if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        }
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut snapshot = Self::default();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["flag", key, value] => snapshot
                    .state
                    .set_flag(*key, parse_snapshot_bool("flag", value, line_number)?),
                ["counter", key, value] => snapshot
                    .state
                    .set_counter(*key, parse_snapshot_i32("counter", value, line_number)?),
                ["float", key, value] => snapshot
                    .state
                    .set_float(*key, parse_snapshot_f32("float", value, line_number)?),
                ["text", key, value] => snapshot.state.set_text(*key, *value),
                ["hidden", id] => snapshot.hidden_entities.push((*id).to_string()),
                ["disabled", id] => snapshot.disabled_entities.push((*id).to_string()),
                ["fired_trigger", id] => snapshot.fired_triggers.push((*id).to_string()),
                ["entity_transform", id, px, py, pz, rx, ry, rz, sx, sy, sz] => {
                    snapshot.entities.push(WorldSnapshotEntity {
                        id: (*id).to_string(),
                        transform: Transform3D {
                            position: Vec3::new(
                                parse_snapshot_f32("entity_transform", px, line_number)?,
                                parse_snapshot_f32("entity_transform", py, line_number)?,
                                parse_snapshot_f32("entity_transform", pz, line_number)?,
                            ),
                            rotation: Vec3::new(
                                parse_snapshot_f32("entity_transform", rx, line_number)?,
                                parse_snapshot_f32("entity_transform", ry, line_number)?,
                                parse_snapshot_f32("entity_transform", rz, line_number)?,
                            ),
                            scale: Vec3::new(
                                parse_snapshot_f32("entity_transform", sx, line_number)?,
                                parse_snapshot_f32("entity_transform", sy, line_number)?,
                                parse_snapshot_f32("entity_transform", sz, line_number)?,
                            ),
                        },
                    });
                }
                ["spawn", id, x, y, z, yaw] => snapshot.spawns.push(WorldSnapshotSpawn {
                    id: (*id).to_string(),
                    position: Vec3::new(
                        parse_snapshot_f32("spawn", x, line_number)?,
                        parse_snapshot_f32("spawn", y, line_number)?,
                        parse_snapshot_f32("spawn", z, line_number)?,
                    ),
                    yaw: parse_snapshot_f32("spawn", yaw, line_number)?,
                }),
                ["light", id, intensity] => snapshot.lights.push(WorldSnapshotLight {
                    id: (*id).to_string(),
                    intensity: parse_snapshot_f32("light", intensity, line_number)?,
                }),
                _ => {
                    let record = parts.first().copied().unwrap_or("empty");
                    return Err(format!(
                        "snapshot line {} has unknown or malformed '{}' record",
                        line_number + 1,
                        record
                    ));
                }
            }
        }
        Ok(snapshot)
    }
}

fn append_ids(lines: &mut Vec<String>, record: &str, ids: &[String]) {
    let mut ids = ids.to_vec();
    ids.sort();
    ids.dedup();
    for id in ids {
        lines.push(format!("{record} {id}"));
    }
}

fn append_missing_warnings(warnings: &mut Vec<String>, label: &str, ids: &[String]) {
    for id in ids {
        warnings.push(format!("{label} '{id}'"));
    }
}

fn parse_snapshot_f32(record: &str, value: &str, line_number: usize) -> Result<f32, String> {
    value.parse().map_err(|_| {
        format!(
            "snapshot line {} '{record}' record has invalid number",
            line_number + 1
        )
    })
}

fn parse_snapshot_i32(record: &str, value: &str, line_number: usize) -> Result<i32, String> {
    value.parse().map_err(|_| {
        format!(
            "snapshot line {} '{record}' record has invalid integer",
            line_number + 1
        )
    })
}

fn parse_snapshot_bool(record: &str, value: &str, line_number: usize) -> Result<bool, String> {
    match value {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!(
            "snapshot line {} '{record}' record has invalid boolean",
            line_number + 1
        )),
    }
}
