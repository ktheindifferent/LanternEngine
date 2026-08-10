use super::*;

pub const WORLD_RUNTIME_SNAPSHOT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct WorldRuntimeSnapshot {
    pub version: u32,
    pub state: WorldState,
    pub hidden_entities: Vec<String>,
    pub disabled_entities: Vec<String>,
    pub fired_triggers: Vec<String>,
    pub entities: Vec<WorldSnapshotEntity>,
    pub spawns: Vec<WorldSnapshotSpawn>,
    pub lights: Vec<WorldSnapshotLight>,
}

impl Default for WorldRuntimeSnapshot {
    fn default() -> Self {
        Self {
            version: WORLD_RUNTIME_SNAPSHOT_VERSION,
            state: WorldState::default(),
            hidden_entities: Vec::new(),
            disabled_entities: Vec::new(),
            fired_triggers: Vec::new(),
            entities: Vec::new(),
            spawns: Vec::new(),
            lights: Vec::new(),
        }
    }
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
pub enum WorldSnapshotMigrationStep {
    RenameEntityId {
        old: String,
        new: String,
    },
    RenameSpawnId {
        old: String,
        new: String,
    },
    RenameLightId {
        old: String,
        new: String,
    },
    RenameTriggerId {
        old: String,
        new: String,
    },
    RenameStateKey {
        old: String,
        new: String,
    },
    DeleteStateKey {
        key: String,
    },
    ClampCounterState {
        key: String,
        min: i32,
        max: i32,
    },
    ClampFloatState {
        key: String,
        min: f32,
        max: f32,
        fallback: f32,
    },
    ClampLightIntensity {
        id: Option<String>,
        min: f32,
        max: f32,
        fallback: f32,
    },
    SanitizeNumbers,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSnapshotMigrator {
    target_version: u32,
    steps: Vec<WorldSnapshotMigrationStep>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldSnapshotMigrationReport {
    pub source_version: u32,
    pub target_version: u32,
    pub applied_steps: Vec<String>,
    pub notes: Vec<String>,
}

impl WorldSnapshotMigrationReport {
    pub fn is_empty(&self) -> bool {
        self.applied_steps.is_empty() && self.notes.is_empty()
    }
}

impl Default for WorldSnapshotMigrator {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldSnapshotMigrator {
    pub fn new() -> Self {
        Self {
            target_version: WORLD_RUNTIME_SNAPSHOT_VERSION,
            steps: Vec::new(),
        }
    }

    pub fn target_version(&self) -> u32 {
        self.target_version
    }

    pub fn with_target_version(mut self, version: u32) -> Self {
        self.target_version = version;
        self
    }

    pub fn steps(&self) -> &[WorldSnapshotMigrationStep] {
        &self.steps
    }

    pub fn add_step(&mut self, step: WorldSnapshotMigrationStep) {
        self.steps.push(step);
    }

    pub fn rename_entity_id(mut self, old: impl Into<String>, new: impl Into<String>) -> Self {
        self.add_step(WorldSnapshotMigrationStep::RenameEntityId {
            old: old.into(),
            new: new.into(),
        });
        self
    }

    pub fn rename_spawn_id(mut self, old: impl Into<String>, new: impl Into<String>) -> Self {
        self.add_step(WorldSnapshotMigrationStep::RenameSpawnId {
            old: old.into(),
            new: new.into(),
        });
        self
    }

    pub fn rename_light_id(mut self, old: impl Into<String>, new: impl Into<String>) -> Self {
        self.add_step(WorldSnapshotMigrationStep::RenameLightId {
            old: old.into(),
            new: new.into(),
        });
        self
    }

    pub fn rename_trigger_id(mut self, old: impl Into<String>, new: impl Into<String>) -> Self {
        self.add_step(WorldSnapshotMigrationStep::RenameTriggerId {
            old: old.into(),
            new: new.into(),
        });
        self
    }

    pub fn rename_state_key(mut self, old: impl Into<String>, new: impl Into<String>) -> Self {
        self.add_step(WorldSnapshotMigrationStep::RenameStateKey {
            old: old.into(),
            new: new.into(),
        });
        self
    }

    pub fn delete_state_key(mut self, key: impl Into<String>) -> Self {
        self.add_step(WorldSnapshotMigrationStep::DeleteStateKey { key: key.into() });
        self
    }

    pub fn clamp_counter_state(mut self, key: impl Into<String>, min: i32, max: i32) -> Self {
        self.add_step(WorldSnapshotMigrationStep::ClampCounterState {
            key: key.into(),
            min,
            max,
        });
        self
    }

    pub fn clamp_float_state(
        mut self,
        key: impl Into<String>,
        min: f32,
        max: f32,
        fallback: f32,
    ) -> Self {
        self.add_step(WorldSnapshotMigrationStep::ClampFloatState {
            key: key.into(),
            min,
            max,
            fallback,
        });
        self
    }

    pub fn clamp_light_intensity(
        mut self,
        id: impl Into<String>,
        min: f32,
        max: f32,
        fallback: f32,
    ) -> Self {
        self.add_step(WorldSnapshotMigrationStep::ClampLightIntensity {
            id: Some(id.into()),
            min,
            max,
            fallback,
        });
        self
    }

    pub fn clamp_all_light_intensities(mut self, min: f32, max: f32, fallback: f32) -> Self {
        self.add_step(WorldSnapshotMigrationStep::ClampLightIntensity {
            id: None,
            min,
            max,
            fallback,
        });
        self
    }

    pub fn sanitize_numbers(mut self) -> Self {
        self.add_step(WorldSnapshotMigrationStep::SanitizeNumbers);
        self
    }

    pub fn migrate(
        &self,
        mut snapshot: WorldRuntimeSnapshot,
    ) -> (WorldRuntimeSnapshot, WorldSnapshotMigrationReport) {
        let mut report = WorldSnapshotMigrationReport {
            source_version: snapshot.version,
            target_version: self.target_version,
            ..WorldSnapshotMigrationReport::default()
        };
        if snapshot.version != self.target_version {
            report.notes.push(format!(
                "snapshot version {} migrated to {}",
                snapshot.version, self.target_version
            ));
            snapshot.version = self.target_version;
        }
        for step in &self.steps {
            apply_migration_step(&mut snapshot, step, &mut report);
        }
        dedup_snapshot_ids(&mut snapshot);
        (snapshot, report)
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
        lines.push(format!("snapshot_version {}", self.version));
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

        format!("{}\n", lines.join("\n"))
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut snapshot = Self {
            version: 0,
            ..Self::default()
        };
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["snapshot_version", version] => {
                    snapshot.version = parse_snapshot_u32("snapshot_version", version, line_number)?
                }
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

fn apply_migration_step(
    snapshot: &mut WorldRuntimeSnapshot,
    step: &WorldSnapshotMigrationStep,
    report: &mut WorldSnapshotMigrationReport,
) {
    match step {
        WorldSnapshotMigrationStep::RenameEntityId { old, new } => {
            let mut count = rename_ids(&mut snapshot.hidden_entities, old, new);
            count += rename_ids(&mut snapshot.disabled_entities, old, new);
            for entity in &mut snapshot.entities {
                if rename_string(&mut entity.id, old, new) {
                    count += 1;
                }
            }
            if count > 0 {
                report
                    .applied_steps
                    .push(format!("renamed entity id '{old}' to '{new}' ({count})"));
            }
        }
        WorldSnapshotMigrationStep::RenameSpawnId { old, new } => {
            let mut count = 0;
            for spawn in &mut snapshot.spawns {
                if rename_string(&mut spawn.id, old, new) {
                    count += 1;
                }
            }
            if count > 0 {
                report
                    .applied_steps
                    .push(format!("renamed spawn id '{old}' to '{new}' ({count})"));
            }
        }
        WorldSnapshotMigrationStep::RenameLightId { old, new } => {
            let mut count = 0;
            for light in &mut snapshot.lights {
                if rename_string(&mut light.id, old, new) {
                    count += 1;
                }
            }
            if count > 0 {
                report
                    .applied_steps
                    .push(format!("renamed light id '{old}' to '{new}' ({count})"));
            }
        }
        WorldSnapshotMigrationStep::RenameTriggerId { old, new } => {
            let count = rename_ids(&mut snapshot.fired_triggers, old, new);
            if count > 0 {
                report
                    .applied_steps
                    .push(format!("renamed trigger id '{old}' to '{new}' ({count})"));
            }
        }
        WorldSnapshotMigrationStep::RenameStateKey { old, new } => {
            if snapshot.state.rename(old, new.clone()) {
                report
                    .applied_steps
                    .push(format!("renamed state key '{old}' to '{new}'"));
            }
        }
        WorldSnapshotMigrationStep::DeleteStateKey { key } => {
            if snapshot.state.remove(key).is_some() {
                report
                    .applied_steps
                    .push(format!("deleted state key '{key}'"));
            }
        }
        WorldSnapshotMigrationStep::ClampCounterState { key, min, max } => {
            let Some(WorldStateValue::Int(value)) = snapshot.state.get(key).cloned() else {
                return;
            };
            let (min, max) = ordered_i32(*min, *max);
            let clamped = value.clamp(min, max);
            if clamped != value {
                snapshot.state.set_counter(key, clamped);
                report.applied_steps.push(format!(
                    "clamped counter state '{key}' from {value} to {clamped}"
                ));
            }
        }
        WorldSnapshotMigrationStep::ClampFloatState {
            key,
            min,
            max,
            fallback,
        } => {
            let Some(WorldStateValue::Float(value)) = snapshot.state.get(key).cloned() else {
                return;
            };
            let clamped = sanitize_f32(value, *fallback, *min, *max);
            if clamped != value {
                snapshot.state.set_float(key, clamped);
                report.applied_steps.push(format!(
                    "clamped float state '{key}' from {value} to {clamped}"
                ));
            }
        }
        WorldSnapshotMigrationStep::ClampLightIntensity {
            id,
            min,
            max,
            fallback,
        } => {
            let mut count = 0;
            for light in &mut snapshot.lights {
                if id.as_ref().is_none_or(|id| id == &light.id) {
                    let clamped = sanitize_f32(light.intensity, *fallback, *min, *max);
                    if clamped != light.intensity {
                        light.intensity = clamped;
                        count += 1;
                    }
                }
            }
            if count > 0 {
                let target = id.as_deref().unwrap_or("*");
                report
                    .applied_steps
                    .push(format!("clamped light intensity '{target}' ({count})"));
            }
        }
        WorldSnapshotMigrationStep::SanitizeNumbers => {
            let count = sanitize_snapshot_numbers(snapshot);
            if count > 0 {
                report
                    .applied_steps
                    .push(format!("sanitized non-finite numeric values ({count})"));
            }
        }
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

fn rename_ids(ids: &mut [String], old: &str, new: &str) -> usize {
    let mut count = 0;
    for id in ids {
        if rename_string(id, old, new) {
            count += 1;
        }
    }
    count
}

fn rename_string(value: &mut String, old: &str, new: &str) -> bool {
    if value != old {
        return false;
    }
    *value = new.to_string();
    true
}

fn dedup_snapshot_ids(snapshot: &mut WorldRuntimeSnapshot) {
    snapshot.hidden_entities.sort();
    snapshot.hidden_entities.dedup();
    snapshot.disabled_entities.sort();
    snapshot.disabled_entities.dedup();
    snapshot.fired_triggers.sort();
    snapshot.fired_triggers.dedup();
}

fn sanitize_snapshot_numbers(snapshot: &mut WorldRuntimeSnapshot) -> usize {
    let mut count = 0;
    for entity in &mut snapshot.entities {
        count += sanitize_vec3(&mut entity.transform.position, 0.0);
        count += sanitize_vec3(&mut entity.transform.rotation, 0.0);
        count += sanitize_vec3(&mut entity.transform.scale, 1.0);
    }
    for spawn in &mut snapshot.spawns {
        count += sanitize_vec3(&mut spawn.position, 0.0);
        count += sanitize_f32_in_place(&mut spawn.yaw, 0.0, f32::NEG_INFINITY, f32::INFINITY);
    }
    for light in &mut snapshot.lights {
        count += sanitize_f32_in_place(&mut light.intensity, 0.0, 0.0, f32::INFINITY);
    }
    count
}

fn sanitize_vec3(value: &mut Vec3, fallback: f32) -> usize {
    sanitize_f32_in_place(&mut value.x, fallback, f32::NEG_INFINITY, f32::INFINITY)
        + sanitize_f32_in_place(&mut value.y, fallback, f32::NEG_INFINITY, f32::INFINITY)
        + sanitize_f32_in_place(&mut value.z, fallback, f32::NEG_INFINITY, f32::INFINITY)
}

fn sanitize_f32_in_place(value: &mut f32, fallback: f32, min: f32, max: f32) -> usize {
    let sanitized = sanitize_f32(*value, fallback, min, max);
    if sanitized == *value {
        0
    } else {
        *value = sanitized;
        1
    }
}

fn sanitize_f32(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    let (min, max) = ordered_f32(min, max);
    let fallback = if fallback.is_finite() { fallback } else { 0.0 };
    let value = if value.is_finite() { value } else { fallback };
    value.clamp(min, max)
}

fn ordered_i32(a: i32, b: i32) -> (i32, i32) {
    if a <= b { (a, b) } else { (b, a) }
}

fn ordered_f32(a: f32, b: f32) -> (f32, f32) {
    let a = if a.is_finite() { a } else { f32::NEG_INFINITY };
    let b = if b.is_finite() { b } else { f32::INFINITY };
    if a <= b { (a, b) } else { (b, a) }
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

fn parse_snapshot_u32(record: &str, value: &str, line_number: usize) -> Result<u32, String> {
    value.parse().map_err(|_| {
        format!(
            "snapshot line {} '{record}' record has invalid unsigned integer",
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
