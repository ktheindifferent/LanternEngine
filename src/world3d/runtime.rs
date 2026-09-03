use std::collections::{HashMap, HashSet};

use super::picking::{nearest_hit, raycast_entities};
use super::*;
use crate::{Camera3D, FirstPersonController, Input, Ray3, VisualAssetCatalog};

impl WorldRuntime {
    pub fn new(world: World3D) -> Self {
        Self {
            world,
            state: WorldState::default(),
            hidden_entities: HashSet::new(),
            disabled_entities: HashSet::new(),
            fired_triggers: HashSet::new(),
            entity_colliders: HashMap::new(),
        }
    }

    pub fn world(&self) -> &World3D {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World3D {
        &mut self.world
    }

    pub fn state(&self) -> &WorldState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut WorldState {
        &mut self.state
    }

    pub fn snapshot(&self) -> WorldRuntimeSnapshot {
        let mut hidden_entities: Vec<_> = self.hidden_entities.iter().cloned().collect();
        hidden_entities.sort();
        let mut disabled_entities: Vec<_> = self.disabled_entities.iter().cloned().collect();
        disabled_entities.sort();
        let mut fired_triggers: Vec<_> = self.fired_triggers.iter().cloned().collect();
        fired_triggers.sort();
        WorldRuntimeSnapshot {
            version: WORLD_RUNTIME_SNAPSHOT_VERSION,
            state: self.state.clone(),
            hidden_entities,
            disabled_entities,
            fired_triggers,
            entities: self
                .world
                .entities()
                .iter()
                .map(|entity| WorldSnapshotEntity {
                    id: entity.id.clone(),
                    transform: entity.transform,
                })
                .collect(),
            spawns: self
                .world
                .spawns()
                .iter()
                .map(|spawn| WorldSnapshotSpawn {
                    id: spawn.id.clone(),
                    position: spawn.position,
                    yaw: spawn.yaw,
                })
                .collect(),
            lights: self
                .world
                .lights()
                .iter()
                .map(|light| WorldSnapshotLight {
                    id: light.id.clone(),
                    intensity: light.light.intensity,
                })
                .collect(),
        }
    }

    pub fn restore_snapshot(&mut self, snapshot: WorldRuntimeSnapshot) -> Result<(), String> {
        for id in &snapshot.hidden_entities {
            if self.world.entity(id).is_none() {
                return Err(format!("snapshot references missing hidden entity '{id}'"));
            }
        }
        for id in &snapshot.disabled_entities {
            if self.world.entity(id).is_none() {
                return Err(format!(
                    "snapshot references missing disabled entity '{id}'"
                ));
            }
        }
        for id in &snapshot.fired_triggers {
            if self.world.trigger(id).is_none() {
                return Err(format!("snapshot references missing fired trigger '{id}'"));
            }
        }
        for entity in &snapshot.entities {
            if self.world.entity(&entity.id).is_none() {
                return Err(format!(
                    "snapshot references missing entity transform '{}'",
                    entity.id
                ));
            }
        }
        for spawn in &snapshot.spawns {
            if self.world.spawn(&spawn.id).is_none() {
                return Err(format!("snapshot references missing spawn '{}'", spawn.id));
            }
        }
        for light in &snapshot.lights {
            if self.world.light(&light.id).is_none() {
                return Err(format!("snapshot references missing light '{}'", light.id));
            }
        }

        self.state = snapshot.state;
        self.hidden_entities = snapshot.hidden_entities.into_iter().collect();
        self.disabled_entities = snapshot.disabled_entities.into_iter().collect();
        self.fired_triggers = snapshot.fired_triggers.into_iter().collect();
        for entity in snapshot.entities {
            self.update_entity_transform(&entity.id, entity.transform)?;
        }
        for spawn in snapshot.spawns {
            let target = self
                .world
                .spawn_mut(&spawn.id)
                .ok_or_else(|| format!("snapshot references missing spawn '{}'", spawn.id))?;
            target.position = spawn.position;
            target.yaw = spawn.yaw;
        }
        for light in snapshot.lights {
            let target = self
                .world
                .light_mut(&light.id)
                .ok_or_else(|| format!("snapshot references missing light '{}'", light.id))?;
            target.light.intensity = light.intensity.max(0.0);
        }
        Ok(())
    }

    pub fn restore_snapshot_tolerant(
        &mut self,
        snapshot: WorldRuntimeSnapshot,
    ) -> WorldSnapshotRestoreReport {
        let mut report = WorldSnapshotRestoreReport {
            restored_state_values: snapshot.state.values().len(),
            ..WorldSnapshotRestoreReport::default()
        };
        self.state = snapshot.state;
        self.hidden_entities.clear();
        self.disabled_entities.clear();
        self.fired_triggers.clear();

        for id in snapshot.hidden_entities {
            if self.world.entity(&id).is_some() {
                self.hidden_entities.insert(id);
                report.restored_hidden_entities += 1;
            } else {
                report.missing_hidden_entities.push(id);
            }
        }
        for id in snapshot.disabled_entities {
            if self.world.entity(&id).is_some() {
                self.disabled_entities.insert(id);
                report.restored_disabled_entities += 1;
            } else {
                report.missing_disabled_entities.push(id);
            }
        }
        for id in snapshot.fired_triggers {
            if self.world.trigger(&id).is_some() {
                self.fired_triggers.insert(id);
                report.restored_fired_triggers += 1;
            } else {
                report.missing_fired_triggers.push(id);
            }
        }
        for entity in snapshot.entities {
            if self.world.entity(&entity.id).is_none() {
                report.missing_entity_transforms.push(entity.id);
            } else if !transform_finite(entity.transform) {
                report.invalid_records.push(format!(
                    "entity transform '{}' contains non-finite values",
                    entity.id
                ));
            } else if self
                .update_entity_transform(&entity.id, entity.transform)
                .is_ok()
            {
                report.restored_entity_transforms += 1;
            }
        }
        for spawn in snapshot.spawns {
            if self.world.spawn(&spawn.id).is_none() {
                report.missing_spawns.push(spawn.id);
            } else if !vec3_finite(spawn.position) || !spawn.yaw.is_finite() {
                report
                    .invalid_records
                    .push(format!("spawn '{}' contains non-finite values", spawn.id));
            } else if let Some(target) = self.world.spawn_mut(&spawn.id) {
                target.position = spawn.position;
                target.yaw = spawn.yaw;
                report.restored_spawns += 1;
            }
        }
        for light in snapshot.lights {
            if self.world.light(&light.id).is_none() {
                report.missing_lights.push(light.id);
            } else if !light.intensity.is_finite() {
                report.invalid_records.push(format!(
                    "light '{}' contains non-finite intensity",
                    light.id
                ));
            } else if let Some(target) = self.world.light_mut(&light.id) {
                target.light.intensity = light.intensity.max(0.0);
                report.restored_lights += 1;
            }
        }
        report
    }

    pub fn reload_world_preserving_snapshot(
        &mut self,
        new_world: World3D,
    ) -> WorldSnapshotRestoreReport {
        let snapshot = self.snapshot();
        self.world = new_world;
        self.entity_colliders.clear();
        self.restore_snapshot_tolerant(snapshot)
    }

    pub fn from_snapshot(world: World3D, snapshot: WorldRuntimeSnapshot) -> Result<Self, String> {
        let mut runtime = Self::new(world);
        runtime.restore_snapshot(snapshot)?;
        Ok(runtime)
    }

    pub fn entity(&self, id: &str) -> Option<&WorldEntity> {
        self.world.entity(id)
    }

    pub fn entity_mut(&mut self, id: &str) -> Option<&mut WorldEntity> {
        self.world.entity_mut(id)
    }

    pub fn update_entity_transform(
        &mut self,
        id: &str,
        transform: Transform3D,
    ) -> Result<(), String> {
        let entity = self
            .world
            .entity_mut(id)
            .ok_or_else(|| format!("world entity '{id}' does not exist"))?;
        entity.transform = transform;
        Ok(())
    }

    pub fn set_entity_visible(&mut self, id: &str, visible: bool) -> bool {
        if self.world.entity(id).is_none() {
            return false;
        }
        if visible {
            self.hidden_entities.remove(id);
        } else {
            self.hidden_entities.insert(id.to_string());
        }
        true
    }

    pub fn entity_visible(&self, id: &str) -> bool {
        self.world.entity(id).is_some() && !self.hidden_entities.contains(id)
    }

    pub fn set_entity_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if self.world.entity(id).is_none() {
            return false;
        }
        if enabled {
            self.disabled_entities.remove(id);
        } else {
            self.disabled_entities.insert(id.to_string());
        }
        true
    }

    pub fn entity_enabled(&self, id: &str) -> bool {
        self.world.entity(id).is_some() && !self.disabled_entities.contains(id)
    }

    pub fn entity_active(&self, id: &str) -> bool {
        self.entity_visible(id) && self.entity_enabled(id)
    }

    pub fn apply_command(&mut self, command: &WorldCommand) -> Result<Option<WorldEvent>, String> {
        match command {
            WorldCommand::SetEntityVisible { id, visible } => {
                if !self.set_entity_visible(id, *visible) {
                    return Err(format!("world entity '{id}' does not exist"));
                }
            }
            WorldCommand::ToggleEntityVisible { id } => {
                let visible = self.entity_visible(id);
                if !self.set_entity_visible(id, !visible) {
                    return Err(format!("world entity '{id}' does not exist"));
                }
            }
            WorldCommand::SetEntityEnabled { id, enabled } => {
                if !self.set_entity_enabled(id, *enabled) {
                    return Err(format!("world entity '{id}' does not exist"));
                }
            }
            WorldCommand::ToggleEntityEnabled { id } => {
                let enabled = self.entity_enabled(id);
                if !self.set_entity_enabled(id, !enabled) {
                    return Err(format!("world entity '{id}' does not exist"));
                }
            }
            WorldCommand::SetEntityTransform { id, transform } => {
                self.update_entity_transform(id, *transform)?;
            }
            WorldCommand::TranslateEntity { id, delta } => {
                let entity = self
                    .world
                    .entity_mut(id)
                    .ok_or_else(|| format!("world entity '{id}' does not exist"))?;
                entity.transform.position += *delta;
            }
            WorldCommand::MoveEntityToSpawn { id, spawn } => {
                let spawn_position = self
                    .world
                    .spawn(spawn)
                    .ok_or_else(|| format!("world spawn '{spawn}' does not exist"))?
                    .position;
                let entity = self
                    .world
                    .entity_mut(id)
                    .ok_or_else(|| format!("world entity '{id}' does not exist"))?;
                entity.transform.position = spawn_position;
            }
            WorldCommand::SetLightIntensity { id, intensity } => {
                let light = self
                    .world
                    .light_mut(id)
                    .ok_or_else(|| format!("world light '{id}' does not exist"))?;
                light.light.intensity = intensity.max(0.0);
            }
            WorldCommand::SetSpawn { id, position, yaw } => {
                let spawn = self
                    .world
                    .spawn_mut(id)
                    .ok_or_else(|| format!("world spawn '{id}' does not exist"))?;
                spawn.position = *position;
                spawn.yaw = *yaw;
            }
            WorldCommand::SetFlag { key, value } => {
                self.state.set_flag(key, *value);
            }
            WorldCommand::ToggleFlag { key } => {
                self.state.toggle_flag(key);
            }
            WorldCommand::SetCounter { key, value } => {
                self.state.set_counter(key, *value);
            }
            WorldCommand::AddCounter { key, delta } => {
                self.state.add_counter(key, *delta);
            }
            WorldCommand::IfFlag {
                key,
                value,
                command,
            } => {
                return if self.state.flag(key) == *value {
                    self.apply_command(command)
                } else {
                    Ok(None)
                };
            }
            WorldCommand::IfCounterAtLeast {
                key,
                value,
                command,
            } => {
                return if self.state.counter(key) >= *value {
                    self.apply_command(command)
                } else {
                    Ok(None)
                };
            }
            WorldCommand::SetCameraProfile { .. }
            | WorldCommand::SetControllerProfile { .. }
            | WorldCommand::StartTransition { .. }
            | WorldCommand::RunSequence { .. }
            | WorldCommand::MovePlayerToSpawn { .. }
            | WorldCommand::EmitSignal { .. }
            | WorldCommand::PlaySound { .. } => {}
        }

        Ok(Some(WorldEvent {
            kind: WorldEventKind::CommandApplied,
            source: String::new(),
            command: command.clone(),
        }))
    }

    pub fn interact(&mut self, interactable_id: &str) -> Result<Vec<WorldEvent>, String> {
        let interactable = self
            .world
            .interactable(interactable_id)
            .ok_or_else(|| format!("world interactable '{interactable_id}' does not exist"))?
            .clone();
        self.apply_commands(
            WorldEventKind::InteractionFired,
            &interactable.id,
            &interactable.commands,
        )
    }

    pub fn interact_with_target(
        &mut self,
        target: &str,
        origin: Vec3,
    ) -> Result<Vec<WorldEvent>, String> {
        let interactable = self
            .world
            .interactable_for_target(target)
            .ok_or_else(|| format!("world target '{target}' has no interactable"))?
            .clone();
        let target_position = self
            .world
            .entity(target)
            .ok_or_else(|| format!("world entity '{target}' does not exist"))?
            .transform
            .position;
        if (target_position - origin).len() > interactable.max_distance {
            return Ok(Vec::new());
        }
        self.apply_commands(
            WorldEventKind::InteractionFired,
            &interactable.id,
            &interactable.commands,
        )
    }

    pub fn triggers_at(&mut self, position: Vec3) -> Result<Vec<WorldEvent>, String> {
        let triggers: Vec<WorldTrigger> = self
            .world
            .triggers()
            .iter()
            .filter(|trigger| trigger.bounds.contains(position))
            .filter(|trigger| !trigger.once || !self.fired_triggers.contains(&trigger.id))
            .cloned()
            .collect();
        let mut events = Vec::new();
        for trigger in triggers {
            if trigger.once {
                self.fired_triggers.insert(trigger.id.clone());
            }
            events.extend(self.apply_commands(
                WorldEventKind::TriggerFired,
                &trigger.id,
                &trigger.commands,
            )?);
        }
        Ok(events)
    }

    pub fn active_entities(&self) -> impl Iterator<Item = &WorldEntity> {
        self.world
            .entities
            .iter()
            .filter(|entity| self.entity_active(&entity.id))
    }

    pub fn sync_entity_colliders(&mut self, visuals: &VisualAssetCatalog) -> Result<(), String> {
        self.entity_colliders.clear();
        for entity in self.world.entities() {
            let asset = visuals.find(&entity.visual).ok_or_else(|| {
                format!(
                    "entity '{}' references missing visual '{}'",
                    entity.id, entity.visual
                )
            })?;
            self.entity_colliders
                .insert(entity.id.clone(), collider_for_entity(entity, asset).bounds);
        }
        Ok(())
    }

    pub fn entity_collider_bounds(&self, id: &str) -> Option<Aabb> {
        self.entity_colliders.get(id).copied()
    }

    /// Iterates static and currently active entity colliders without allocating.
    pub fn collider_bounds_iter(&self) -> impl Iterator<Item = Aabb> + '_ {
        self.world.collider_bounds().chain(
            self.entity_colliders
                .iter()
                .filter_map(|(id, bounds)| self.entity_active(id).then_some(*bounds)),
        )
    }

    /// Collects every active collider for callers that need owned storage.
    /// Query methods use [`Self::collider_bounds_iter`] directly to avoid one
    /// temporary allocation per movement/grounding probe.
    pub fn collider_bounds(&self) -> Vec<Aabb> {
        self.collider_bounds_iter().collect()
    }

    pub fn collides(&self, bounds: Aabb) -> bool {
        self.collider_bounds_iter()
            .any(|collider| collider.intersects(bounds))
    }

    pub fn ground_height_at(&self, x: f32, z: f32, fallback: f32) -> f32 {
        self.collider_bounds_iter()
            .filter(|bounds| {
                x >= bounds.min.x && x <= bounds.max.x && z >= bounds.min.z && z <= bounds.max.z
            })
            .map(|bounds| bounds.max.y)
            .fold(fallback, f32::max)
    }

    pub fn reachable_ground_height_at(
        &self,
        x: f32,
        z: f32,
        current_feet_y: f32,
        max_step_height: f32,
        fallback: f32,
    ) -> f32 {
        reachable_ground_height(
            self.collider_bounds_iter(),
            x,
            z,
            current_feet_y,
            max_step_height,
            fallback,
        )
    }

    /// True when a thin, floor-like authored collider supports this point.
    /// This deliberately excludes walls, furniture, and door frames and lets
    /// games reject movement through an open visual portal into unbuilt void.
    pub fn has_floor_support_at(&self, x: f32, z: f32, feet_y: f32) -> bool {
        self.collider_bounds_iter().any(|bounds| {
            let height = bounds.max.y - bounds.min.y;
            x >= bounds.min.x
                && x <= bounds.max.x
                && z >= bounds.min.z
                && z <= bounds.max.z
                && height <= 0.5
                && bounds.max.y <= feet_y + 0.36
                && bounds.max.y >= feet_y - 0.65
        })
    }

    /// True when a thin authored floor exists anywhere below this foot
    /// sample. Games can use this while the controller is airborne to reject
    /// horizontal movement through an interaction-only aperture without
    /// mistaking ordinary jump height for a loss of support.
    pub fn has_floor_column_below_at(&self, x: f32, z: f32, feet_y: f32) -> bool {
        self.collider_bounds_iter().any(|bounds| {
            let height = bounds.max.y - bounds.min.y;
            x >= bounds.min.x
                && x <= bounds.max.x
                && z >= bounds.min.z
                && z <= bounds.max.z
                && height <= 0.5
                && bounds.max.y <= feet_y + 0.36
        })
    }

    /// True when the controller's feet are resting on the top of any active
    /// collider. Unlike [`Self::has_floor_support_at`], this deliberately
    /// accepts furniture and other jump-reachable solids: a controller that
    /// lands on a table must be able to jump or walk off it instead of being
    /// rolled back forever by a game's void guard.
    pub fn has_standing_support_at(&self, x: f32, z: f32, feet_y: f32) -> bool {
        const SUPPORT_EPSILON: f32 = 0.06;
        self.collider_bounds_iter().any(|bounds| {
            x >= bounds.min.x
                && x <= bounds.max.x
                && z >= bounds.min.z
                && z <= bounds.max.z
                && (bounds.max.y - feet_y).abs() <= SUPPORT_EPSILON
        })
    }

    pub fn update_first_person(
        &self,
        controller: &mut FirstPersonController,
        input: &Input,
        camera: &mut Camera3D,
        dt: f32,
        config: WorldControllerConfig,
    ) {
        let standing_eye_height = controller.standing_eye_height;
        controller.update(
            input,
            camera,
            dt,
            |position, eye_height| {
                let feet_y = position.y - eye_height;
                self.reachable_ground_height_at(
                    position.x,
                    position.z,
                    feet_y,
                    0.36,
                    config.ground_fallback,
                )
            },
            |position, eye_height| {
                self.collides(player_world_bounds_for_eye_height(
                    position,
                    config,
                    standing_eye_height,
                    eye_height,
                ))
            },
        );
    }

    pub fn nearby_entities(&self, position: Vec3, radius: f32) -> Vec<&WorldEntity> {
        let radius_sq = radius.max(0.0) * radius.max(0.0);
        self.active_entities()
            .filter(|entity| {
                let delta = entity.transform.position - position;
                delta.dot(delta) <= radius_sq
            })
            .collect()
    }

    pub fn build_scene<'a>(
        &'a self,
        visuals: &'a VisualAssetCatalog,
        materials: &VisualMaterialCatalog,
        textures: &'a AssetRegistry,
        config: VisualRenderConfig<'a>,
    ) -> Result<Scene3D<'a>, String> {
        let mut scene = Scene3D::new();
        for entity in self.active_entities() {
            scene.add(
                self.world
                    .build_entity_instance(entity, visuals, materials, textures, config)?,
            );
        }
        Ok(scene)
    }

    pub fn raycast_entities(
        &self,
        visuals: &VisualAssetCatalog,
        ray: Ray3,
        max_dist: f32,
    ) -> Result<Option<WorldRayHit>, String> {
        raycast_entities(self.active_entities(), visuals, ray, max_dist)
    }

    pub fn raycast(
        &self,
        visuals: &VisualAssetCatalog,
        ray: Ray3,
        max_dist: f32,
    ) -> Result<Option<WorldRayHit>, String> {
        let collider_hit = raycast_world_colliders(&self.world, ray, max_dist);
        let entity_hit = self.raycast_entities(visuals, ray, max_dist)?;
        Ok(nearest_hit(collider_hit, entity_hit))
    }

    fn apply_commands(
        &mut self,
        kind: WorldEventKind,
        source: &str,
        commands: &[WorldCommand],
    ) -> Result<Vec<WorldEvent>, String> {
        let mut events = Vec::with_capacity(commands.len());
        for command in commands {
            if let Some(mut event) = self.apply_command(command)? {
                event.kind = kind.clone();
                event.source = source.to_string();
                events.push(event);
            }
        }
        Ok(events)
    }
}

fn vec3_finite(value: Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

fn transform_finite(transform: Transform3D) -> bool {
    vec3_finite(transform.position)
        && vec3_finite(transform.rotation)
        && vec3_finite(transform.scale)
}

pub fn player_world_bounds(position: Vec3, config: WorldControllerConfig) -> Aabb {
    player_world_bounds_for_eye_height(position, config, config.body_size.y, config.body_size.y)
}

/// Builds a standing or crouched player body around the same foot position.
/// The authored profile remains the standing body; lowering the eye removes
/// the same amount from the body's top without changing its width or depth.
pub fn player_world_bounds_for_eye_height(
    position: Vec3,
    config: WorldControllerConfig,
    standing_eye_height: f32,
    eye_height: f32,
) -> Aabb {
    let half_width = config.body_size.x.max(0.0) * 0.5;
    let half_depth = config.body_size.z.max(0.0) * 0.5;
    let posture_reduction = (standing_eye_height - eye_height).max(0.0);
    let body_height = (config.body_size.y.max(0.0) - posture_reduction)
        .max(config.ground_clearance.max(0.0) + 0.05);
    Aabb::new(
        Vec3::new(
            position.x - half_width,
            position.y - body_height + config.ground_clearance.max(0.0),
            position.z - half_depth,
        ),
        Vec3::new(position.x + half_width, position.y, position.z + half_depth),
    )
}

pub fn world_position_blocked(
    world: &World3D,
    position: Vec3,
    config: WorldControllerConfig,
) -> bool {
    world.collides(player_world_bounds(position, config))
}

pub fn update_first_person_in_world(
    controller: &mut FirstPersonController,
    input: &Input,
    camera: &mut Camera3D,
    world: &World3D,
    dt: f32,
    config: WorldControllerConfig,
) {
    let standing_eye_height = controller.standing_eye_height;
    controller.update(
        input,
        camera,
        dt,
        |position, eye_height| {
            let feet_y = position.y - eye_height;
            world.reachable_ground_height_at(
                position.x,
                position.z,
                feet_y,
                0.36,
                config.ground_fallback,
            )
        },
        |position, eye_height| {
            world.collides(player_world_bounds_for_eye_height(
                position,
                config,
                standing_eye_height,
                eye_height,
            ))
        },
    );
}

pub(super) fn reachable_ground_height(
    colliders: impl Iterator<Item = Aabb>,
    x: f32,
    z: f32,
    current_feet_y: f32,
    max_step_height: f32,
    fallback: f32,
) -> f32 {
    let ceiling = current_feet_y + max_step_height.max(0.0);
    colliders
        .filter(|bounds| {
            x >= bounds.min.x
                && x <= bounds.max.x
                && z >= bounds.min.z
                && z <= bounds.max.z
                && bounds.max.y <= ceiling
        })
        .map(|bounds| bounds.max.y)
        .fold(fallback, f32::max)
}
