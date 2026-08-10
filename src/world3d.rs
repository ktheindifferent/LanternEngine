use std::collections::{HashMap, HashSet};
use std::fs::read_to_string;

use crate::{
    Aabb, AssetRegistry, Camera3D, Color, FirstPersonController, Fog, Input, MeshInstance,
    PointLight, Ray3, Scene3D, Transform3D, Vec3, VisualAsset, VisualAssetCatalog,
    VisualMaterialCatalog, VisualRenderConfig, build_visual_instance,
};

#[derive(Clone, Debug, PartialEq)]
pub struct WorldEntity {
    pub id: String,
    pub visual: String,
    pub transform: Transform3D,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSpawn {
    pub id: String,
    pub position: Vec3,
    pub yaw: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldLight {
    pub id: String,
    pub light: PointLight,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldCollider {
    pub id: String,
    pub bounds: Aabb,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorldCommand {
    SetEntityVisible {
        id: String,
        visible: bool,
    },
    ToggleEntityVisible {
        id: String,
    },
    SetEntityEnabled {
        id: String,
        enabled: bool,
    },
    ToggleEntityEnabled {
        id: String,
    },
    SetEntityTransform {
        id: String,
        transform: Transform3D,
    },
    TranslateEntity {
        id: String,
        delta: Vec3,
    },
    MoveEntityToSpawn {
        id: String,
        spawn: String,
    },
    SetLightIntensity {
        id: String,
        intensity: f32,
    },
    SetSpawn {
        id: String,
        position: Vec3,
        yaw: f32,
    },
    EmitSignal {
        signal: String,
    },
    PlaySound {
        id: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldInteractable {
    pub id: String,
    pub target: String,
    pub max_distance: f32,
    pub commands: Vec<WorldCommand>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldTrigger {
    pub id: String,
    pub bounds: Aabb,
    pub once: bool,
    pub commands: Vec<WorldCommand>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorldEventKind {
    CommandApplied,
    InteractionFired,
    TriggerFired,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldEvent {
    pub kind: WorldEventKind,
    pub source: String,
    pub command: WorldCommand,
}

impl WorldInteractable {
    pub fn new(
        id: impl Into<String>,
        target: impl Into<String>,
        commands: impl Into<Vec<WorldCommand>>,
    ) -> Self {
        Self {
            id: id.into(),
            target: target.into(),
            max_distance: 3.0,
            commands: commands.into(),
        }
    }
}

impl WorldTrigger {
    pub fn new(
        id: impl Into<String>,
        bounds: Aabb,
        commands: impl Into<Vec<WorldCommand>>,
    ) -> Self {
        Self {
            id: id.into(),
            bounds,
            once: false,
            commands: commands.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World3D {
    entities: Vec<WorldEntity>,
    spawns: Vec<WorldSpawn>,
    lights: Vec<WorldLight>,
    colliders: Vec<WorldCollider>,
    interactables: Vec<WorldInteractable>,
    triggers: Vec<WorldTrigger>,
    index_by_entity_id: HashMap<String, usize>,
    index_by_spawn_id: HashMap<String, usize>,
    index_by_light_id: HashMap<String, usize>,
    index_by_collider_id: HashMap<String, usize>,
    index_by_interactable_id: HashMap<String, usize>,
    index_by_trigger_id: HashMap<String, usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldBuilder {
    world: World3D,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldDiagnostics {
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldRuntime {
    world: World3D,
    hidden_entities: HashSet<String>,
    disabled_entities: HashSet<String>,
    fired_triggers: HashSet<String>,
    entity_colliders: HashMap<String, Aabb>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldControllerConfig {
    pub body_size: Vec3,
    pub ground_fallback: f32,
    pub ground_clearance: f32,
}

impl Default for WorldControllerConfig {
    fn default() -> Self {
        Self {
            body_size: Vec3::new(0.6, 1.65, 0.6),
            ground_fallback: 0.0,
            ground_clearance: 0.05,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldRayHitKind {
    Entity,
    Collider,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldRayHit {
    pub id: String,
    pub kind: WorldRayHitKind,
    pub distance: f32,
    pub point: Vec3,
    pub bounds: Aabb,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterArea {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
}

impl ScatterArea {
    pub const fn new(min_x: f32, max_x: f32, min_z: f32, max_z: f32) -> Self {
        Self {
            min_x,
            max_x,
            min_z,
            max_z,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterConfig {
    pub count: usize,
    pub area: ScatterArea,
    pub min_scale: f32,
    pub max_scale: f32,
    pub seed: u32,
    pub align_to_ground: bool,
}

impl ScatterConfig {
    pub const fn new(count: usize, area: ScatterArea, seed: u32) -> Self {
        Self {
            count,
            area,
            min_scale: 1.0,
            max_scale: 1.0,
            seed,
            align_to_ground: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BobAnimation {
    pub amplitude: f32,
    pub frequency: f32,
    pub phase: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpinAnimation {
    pub axis: Vec3,
    pub radians_per_second: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlickerAnimation {
    pub base_intensity: f32,
    pub amplitude: f32,
    pub frequency: f32,
    pub phase: f32,
}

impl WorldDiagnostics {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn require_ok(self) -> Result<(), String> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.join("\n"))
        }
    }
}

impl WorldBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entity(
        mut self,
        id: impl Into<String>,
        visual: impl Into<String>,
        transform: Transform3D,
    ) -> Self {
        self.world.add_entity(WorldEntity {
            id: id.into(),
            visual: visual.into(),
            transform,
        });
        self
    }

    pub fn spawn(mut self, id: impl Into<String>, position: Vec3, yaw: f32) -> Self {
        self.world.add_spawn(WorldSpawn {
            id: id.into(),
            position,
            yaw,
        });
        self
    }

    pub fn light(mut self, id: impl Into<String>, light: PointLight) -> Self {
        self.world.add_light(WorldLight {
            id: id.into(),
            light,
        });
        self
    }

    pub fn collider(mut self, id: impl Into<String>, bounds: Aabb) -> Self {
        self.world.add_collider(WorldCollider {
            id: id.into(),
            bounds,
        });
        self
    }

    pub fn interactable(mut self, interactable: WorldInteractable) -> Self {
        self.world.add_interactable(interactable);
        self
    }

    pub fn trigger(mut self, trigger: WorldTrigger) -> Self {
        self.world.add_trigger(trigger);
        self
    }

    pub fn build(self) -> World3D {
        self.world
    }
}

impl World3D {
    pub fn builder() -> WorldBuilder {
        WorldBuilder::new()
    }

    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path).map_err(|err| err.to_string())?;
        Self::parse(&text)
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

    pub fn add_entity(&mut self, entity: WorldEntity) {
        if let Some(&index) = self.index_by_entity_id.get(&entity.id) {
            self.entities[index] = entity;
        } else {
            self.index_by_entity_id
                .insert(entity.id.clone(), self.entities.len());
            self.entities.push(entity);
        }
    }

    pub fn add_spawn(&mut self, spawn: WorldSpawn) {
        if let Some(&index) = self.index_by_spawn_id.get(&spawn.id) {
            self.spawns[index] = spawn;
        } else {
            self.index_by_spawn_id
                .insert(spawn.id.clone(), self.spawns.len());
            self.spawns.push(spawn);
        }
    }

    pub fn add_light(&mut self, light: WorldLight) {
        if let Some(&index) = self.index_by_light_id.get(&light.id) {
            self.lights[index] = light;
        } else {
            self.index_by_light_id
                .insert(light.id.clone(), self.lights.len());
            self.lights.push(light);
        }
    }

    pub fn add_collider(&mut self, collider: WorldCollider) {
        if let Some(&index) = self.index_by_collider_id.get(&collider.id) {
            self.colliders[index] = collider;
        } else {
            self.index_by_collider_id
                .insert(collider.id.clone(), self.colliders.len());
            self.colliders.push(collider);
        }
    }

    pub fn add_interactable(&mut self, interactable: WorldInteractable) {
        if let Some(&index) = self.index_by_interactable_id.get(&interactable.id) {
            self.interactables[index].target = interactable.target;
            self.interactables[index].max_distance = interactable.max_distance;
            self.interactables[index]
                .commands
                .extend(interactable.commands);
        } else {
            self.index_by_interactable_id
                .insert(interactable.id.clone(), self.interactables.len());
            self.interactables.push(interactable);
        }
    }

    pub fn add_trigger(&mut self, trigger: WorldTrigger) {
        if let Some(&index) = self.index_by_trigger_id.get(&trigger.id) {
            self.triggers[index].bounds = trigger.bounds;
            self.triggers[index].once = trigger.once;
            self.triggers[index].commands.extend(trigger.commands);
        } else {
            self.index_by_trigger_id
                .insert(trigger.id.clone(), self.triggers.len());
            self.triggers.push(trigger);
        }
    }

    pub fn entities(&self) -> &[WorldEntity] {
        &self.entities
    }

    pub fn spawns(&self) -> &[WorldSpawn] {
        &self.spawns
    }

    pub fn lights(&self) -> &[WorldLight] {
        &self.lights
    }

    pub fn colliders(&self) -> &[WorldCollider] {
        &self.colliders
    }

    pub fn interactables(&self) -> &[WorldInteractable] {
        &self.interactables
    }

    pub fn triggers(&self) -> &[WorldTrigger] {
        &self.triggers
    }

    pub fn entity(&self, id: &str) -> Option<&WorldEntity> {
        self.index_by_entity_id
            .get(id)
            .and_then(|&index| self.entities.get(index))
    }

    pub fn entity_mut(&mut self, id: &str) -> Option<&mut WorldEntity> {
        self.index_by_entity_id
            .get(id)
            .and_then(|&index| self.entities.get_mut(index))
    }

    pub fn spawn(&self, id: &str) -> Option<&WorldSpawn> {
        self.index_by_spawn_id
            .get(id)
            .and_then(|&index| self.spawns.get(index))
    }

    pub fn spawn_mut(&mut self, id: &str) -> Option<&mut WorldSpawn> {
        self.index_by_spawn_id
            .get(id)
            .and_then(|&index| self.spawns.get_mut(index))
    }

    pub fn light(&self, id: &str) -> Option<&WorldLight> {
        self.index_by_light_id
            .get(id)
            .and_then(|&index| self.lights.get(index))
    }

    pub fn light_mut(&mut self, id: &str) -> Option<&mut WorldLight> {
        self.index_by_light_id
            .get(id)
            .and_then(|&index| self.lights.get_mut(index))
    }

    pub fn collider(&self, id: &str) -> Option<&WorldCollider> {
        self.index_by_collider_id
            .get(id)
            .and_then(|&index| self.colliders.get(index))
    }

    pub fn interactable(&self, id: &str) -> Option<&WorldInteractable> {
        self.index_by_interactable_id
            .get(id)
            .and_then(|&index| self.interactables.get(index))
    }

    pub fn trigger(&self, id: &str) -> Option<&WorldTrigger> {
        self.index_by_trigger_id
            .get(id)
            .and_then(|&index| self.triggers.get(index))
    }

    pub fn interactable_for_target(&self, target: &str) -> Option<&WorldInteractable> {
        self.interactables
            .iter()
            .find(|interactable| interactable.target == target)
    }

    pub fn point_lights(&self) -> Vec<PointLight> {
        self.lights.iter().map(|light| light.light).collect()
    }

    pub fn collider_bounds(&self) -> impl Iterator<Item = Aabb> + '_ {
        self.colliders.iter().map(|collider| collider.bounds)
    }

    pub fn collides(&self, bounds: Aabb) -> bool {
        self.colliders
            .iter()
            .any(|collider| collider.bounds.intersects(bounds))
    }

    pub fn ground_height_at(&self, x: f32, z: f32, fallback: f32) -> f32 {
        self.colliders
            .iter()
            .filter(|collider| {
                x >= collider.bounds.min.x
                    && x <= collider.bounds.max.x
                    && z >= collider.bounds.min.z
                    && z <= collider.bounds.max.z
            })
            .map(|collider| collider.bounds.max.y)
            .fold(fallback, f32::max)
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

    pub fn build_scene<'a>(
        &'a self,
        visuals: &'a VisualAssetCatalog,
        materials: &VisualMaterialCatalog,
        textures: &'a AssetRegistry,
        config: VisualRenderConfig<'a>,
    ) -> Result<Scene3D<'a>, String> {
        let mut scene = Scene3D::new();
        for entity in &self.entities {
            scene.add(self.build_entity_instance(entity, visuals, materials, textures, config)?);
        }
        Ok(scene)
    }

    pub fn build_entity_instance<'a>(
        &'a self,
        entity: &WorldEntity,
        visuals: &'a VisualAssetCatalog,
        materials: &VisualMaterialCatalog,
        textures: &'a AssetRegistry,
        config: VisualRenderConfig<'a>,
    ) -> Result<MeshInstance<'a>, String> {
        let asset = visuals.find(&entity.visual).ok_or_else(|| {
            format!(
                "entity '{}' references missing visual '{}'",
                entity.id, entity.visual
            )
        })?;
        build_visual_instance(asset, entity.transform, materials, textures, config)
    }
}

impl WorldRuntime {
    pub fn new(world: World3D) -> Self {
        Self {
            world,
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

    pub fn apply_command(&mut self, command: &WorldCommand) -> Result<WorldEvent, String> {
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
            WorldCommand::EmitSignal { .. } | WorldCommand::PlaySound { .. } => {}
        }

        Ok(WorldEvent {
            kind: WorldEventKind::CommandApplied,
            source: String::new(),
            command: command.clone(),
        })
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

    pub fn collider_bounds(&self) -> Vec<Aabb> {
        let mut bounds: Vec<Aabb> = self.world.collider_bounds().collect();
        bounds.extend(self.entity_colliders.iter().filter_map(|(id, bounds)| {
            if self.entity_active(id) {
                Some(*bounds)
            } else {
                None
            }
        }));
        bounds
    }

    pub fn collides(&self, bounds: Aabb) -> bool {
        self.collider_bounds()
            .into_iter()
            .any(|collider| collider.intersects(bounds))
    }

    pub fn ground_height_at(&self, x: f32, z: f32, fallback: f32) -> f32 {
        self.collider_bounds()
            .into_iter()
            .filter(|bounds| {
                x >= bounds.min.x && x <= bounds.max.x && z >= bounds.min.z && z <= bounds.max.z
            })
            .map(|bounds| bounds.max.y)
            .fold(fallback, f32::max)
    }

    pub fn update_first_person(
        &self,
        controller: &mut FirstPersonController,
        input: &Input,
        camera: &mut Camera3D,
        dt: f32,
        config: WorldControllerConfig,
    ) {
        controller.update(
            input,
            camera,
            dt,
            |position| self.ground_height_at(position.x, position.z, config.ground_fallback),
            |position| self.collides(player_world_bounds(position, config)),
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
            let mut event = self.apply_command(command)?;
            event.kind = kind.clone();
            event.source = source.to_string();
            events.push(event);
        }
        Ok(events)
    }
}

pub fn player_world_bounds(position: Vec3, config: WorldControllerConfig) -> Aabb {
    let half_width = config.body_size.x.max(0.0) * 0.5;
    let half_depth = config.body_size.z.max(0.0) * 0.5;
    Aabb::new(
        Vec3::new(
            position.x - half_width,
            position.y - config.body_size.y.max(0.0) + config.ground_clearance.max(0.0),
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
    controller.update(
        input,
        camera,
        dt,
        |position| world.ground_height_at(position.x, position.z, config.ground_fallback),
        |position| world_position_blocked(world, position, config),
    );
}

pub fn camera_center_ray(camera: Camera3D) -> Ray3 {
    Ray3::new(camera.pos, camera.forward())
}

pub fn raycast_world_colliders(world: &World3D, ray: Ray3, max_dist: f32) -> Option<WorldRayHit> {
    let mut best = None;
    for collider in world.colliders() {
        if let Some(distance) = collider.bounds.ray_intersection(ray, max_dist) {
            best = nearest_hit(
                best,
                Some(WorldRayHit {
                    id: collider.id.clone(),
                    kind: WorldRayHitKind::Collider,
                    distance,
                    point: ray.point_at(distance),
                    bounds: collider.bounds,
                }),
            );
        }
    }
    best
}

pub fn raycast_world_entities(
    world: &World3D,
    visuals: &VisualAssetCatalog,
    ray: Ray3,
    max_dist: f32,
) -> Result<Option<WorldRayHit>, String> {
    raycast_entities(world.entities(), visuals, ray, max_dist)
}

pub fn raycast_world(
    world: &World3D,
    visuals: &VisualAssetCatalog,
    ray: Ray3,
    max_dist: f32,
) -> Result<Option<WorldRayHit>, String> {
    let collider_hit = raycast_world_colliders(world, ray, max_dist);
    let entity_hit = raycast_world_entities(world, visuals, ray, max_dist)?;
    Ok(nearest_hit(collider_hit, entity_hit))
}

pub fn selection_marker_transform(hit: &WorldRayHit, size: f32) -> Transform3D {
    let size = size.max(0.001);
    Transform3D {
        position: hit.point,
        rotation: Vec3::ZERO,
        scale: Vec3::new(size, size, size),
    }
}

pub fn build_world_selection_marker<'a>(
    hit: &WorldRayHit,
    marker_visual: &str,
    visuals: &'a VisualAssetCatalog,
    materials: &VisualMaterialCatalog,
    textures: &'a AssetRegistry,
    config: VisualRenderConfig<'a>,
    size: f32,
) -> Result<MeshInstance<'a>, String> {
    let asset = visuals
        .find(marker_visual)
        .ok_or_else(|| format!("selection marker references missing visual '{marker_visual}'"))?;
    build_visual_instance(
        asset,
        selection_marker_transform(hit, size),
        materials,
        textures,
        config,
    )
}

pub fn scatter_world_entities(
    prefix: &str,
    visual: &str,
    config: ScatterConfig,
    mut ground_height_at: impl FnMut(f32, f32) -> f32,
) -> Vec<WorldEntity> {
    let mut seed = config.seed;
    let mut entities = Vec::with_capacity(config.count);
    for index in 0..config.count {
        let x = lerp(config.area.min_x, config.area.max_x, next_unit(&mut seed));
        let z = lerp(config.area.min_z, config.area.max_z, next_unit(&mut seed));
        let scale = lerp(config.min_scale, config.max_scale, next_unit(&mut seed));
        let yaw = next_unit(&mut seed) * std::f32::consts::TAU;
        let y = if config.align_to_ground {
            ground_height_at(x, z)
        } else {
            0.0
        };
        entities.push(WorldEntity {
            id: format!("{prefix}_{index}"),
            visual: visual.to_string(),
            transform: Transform3D {
                position: Vec3::new(x, y, z),
                rotation: Vec3::new(0.0, yaw, 0.0),
                scale: Vec3::new(scale, scale, scale),
            },
        });
    }
    entities
}

pub fn collider_for_entity(entity: &WorldEntity, asset: &VisualAsset) -> WorldCollider {
    let mut transform = entity.transform;
    transform.scale = Vec3::new(
        transform.scale.x * asset.scale.x,
        transform.scale.y * asset.scale.y,
        transform.scale.z * asset.scale.z,
    );
    WorldCollider {
        id: entity.id.clone(),
        bounds: transform.transform_bounds(asset.bounds),
    }
}

pub fn bob_transform(
    mut transform: Transform3D,
    time: f32,
    animation: BobAnimation,
) -> Transform3D {
    let wave = ((time * animation.frequency + animation.phase) * std::f32::consts::TAU).sin();
    transform.position.y += wave * animation.amplitude;
    transform
}

pub fn spin_transform(
    mut transform: Transform3D,
    time: f32,
    animation: SpinAnimation,
) -> Transform3D {
    let delta = animation.axis * (time * animation.radians_per_second);
    transform.rotation += delta;
    transform
}

pub fn flicker_light(mut light: PointLight, time: f32, animation: FlickerAnimation) -> PointLight {
    let wave = ((time * animation.frequency + animation.phase) * std::f32::consts::TAU).sin();
    light.intensity = (animation.base_intensity + wave * animation.amplitude).max(0.0);
    light
}

pub fn default_world_render_config<'a>(
    point_lights: &'a [PointLight],
    fog: Option<Fog>,
) -> VisualRenderConfig<'a> {
    VisualRenderConfig {
        point_lights,
        fog,
        ..VisualRenderConfig::default()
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

fn next_unit(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed as f32) / (u32::MAX as f32)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn raycast_entities<'a>(
    entities: impl IntoIterator<Item = &'a WorldEntity>,
    visuals: &VisualAssetCatalog,
    ray: Ray3,
    max_dist: f32,
) -> Result<Option<WorldRayHit>, String> {
    let mut best = None;
    for entity in entities {
        let asset = visuals.find(&entity.visual).ok_or_else(|| {
            format!(
                "entity '{}' references missing visual '{}'",
                entity.id, entity.visual
            )
        })?;
        let bounds = collider_for_entity(entity, asset).bounds;
        if let Some(distance) = bounds.ray_intersection(ray, max_dist) {
            best = nearest_hit(
                best,
                Some(WorldRayHit {
                    id: entity.id.clone(),
                    kind: WorldRayHitKind::Entity,
                    distance,
                    point: ray.point_at(distance),
                    bounds,
                }),
            );
        }
    }
    Ok(best)
}

fn nearest_hit(a: Option<WorldRayHit>, b: Option<WorldRayHit>) -> Option<WorldRayHit> {
    match (a, b) {
        (Some(a), Some(b)) if a.distance <= b.distance => Some(a),
        (Some(_), Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BobAnimation, FlickerAnimation, ScatterArea, ScatterConfig, SpinAnimation, World3D,
        WorldBuilder, WorldCollider, WorldCommand, WorldControllerConfig, WorldEntity,
        WorldEventKind, WorldInteractable, WorldRayHitKind, WorldRuntime, WorldTrigger,
        bob_transform, build_world_selection_marker, camera_center_ray, collider_for_entity,
        flicker_light, raycast_world, raycast_world_colliders, scatter_world_entities,
        selection_marker_transform, spin_transform, update_first_person_in_world,
    };
    use crate::{
        Aabb, AssetRegistry, Camera3D, Color, FirstPersonController, Input, Key, PointLight, Ray3,
        TextureAsset, Transform3D, Vec3, VisualAssetCatalog, VisualManifest, VisualMaterialCatalog,
        VisualRenderConfig,
    };

    #[test]
    fn world_manifest_parses_records() {
        let world = World3D::parse(
            "\
entity crate crate_visual 0 1 2 0 0.5 0 1 2 1
spawn player 0 1.65 5 0.25
light warm 0 3 2 255 190 120 1.4 6
collider wall -4 0 -6 4 3 -5.5
interactable switch_use switch 3 toggle_visible crate
trigger entry -1 0 -1 1 2 1 once set_light_intensity warm 2
",
        )
        .unwrap();

        assert_eq!(world.entities().len(), 1);
        assert_eq!(world.spawns().len(), 1);
        assert_eq!(world.lights().len(), 1);
        assert_eq!(world.colliders().len(), 1);
        assert_eq!(world.interactables().len(), 1);
        assert_eq!(world.triggers().len(), 1);
        assert_eq!(world.spawn("player").unwrap().position.y, 1.65);
    }

    #[test]
    fn world_manifest_merges_interaction_commands() {
        let world = World3D::parse(
            "\
entity switch crate 0 0 0 0 0 0 1 1 1
entity crate crate 0 0 0 0 0 0 1 1 1
spawn home 1 2 3 0.5
light warm 0 3 2 255 190 120 1.4 6
interactable switch_use switch 3 toggle_visible crate
interactable switch_use switch 3 move_to_spawn crate home
trigger entry -1 0 -1 1 2 1 once emit_signal entered
trigger entry -1 0 -1 1 2 1 once play_sound wake
",
        )
        .unwrap();

        assert_eq!(world.interactable("switch_use").unwrap().commands.len(), 2);
        assert_eq!(world.trigger("entry").unwrap().commands.len(), 2);
        assert!(matches!(
            world.interactable("switch_use").unwrap().commands[1],
            WorldCommand::MoveEntityToSpawn { .. }
        ));
    }

    #[test]
    fn world_records_replace_matching_ids() {
        let mut world = World3D::parse("entity crate crate 0 0 0 0 0 0 1 1 1\n").unwrap();
        world.add_entity(WorldEntity {
            id: "crate".to_string(),
            visual: "crate".to_string(),
            transform: Transform3D::from_position(Vec3::new(2.0, 0.0, 0.0)),
        });

        assert_eq!(world.entities().len(), 1);
        assert_eq!(world.entity("crate").unwrap().transform.position.x, 2.0);
    }

    #[test]
    fn world_builder_creates_records() {
        let world = WorldBuilder::new()
            .entity(
                "crate",
                "crate_visual",
                Transform3D::from_position(Vec3::new(1.0, 2.0, 3.0)),
            )
            .spawn("player", Vec3::new(0.0, 1.65, 4.0), 0.25)
            .light(
                "lamp",
                PointLight {
                    position: Vec3::new(2.0, 3.0, 4.0),
                    color: Color::WHITE,
                    intensity: 2.0,
                    radius: 8.0,
                },
            )
            .collider(
                "floor",
                Aabb::new(Vec3::new(-2.0, -0.1, -2.0), Vec3::new(2.0, 0.0, 2.0)),
            )
            .build();

        assert_eq!(world.entities().len(), 1);
        assert_eq!(world.spawns().len(), 1);
        assert_eq!(world.lights().len(), 1);
        assert_eq!(world.colliders().len(), 1);
        assert_eq!(World3D::builder().build().entities().len(), 0);
    }

    #[test]
    fn world_builder_creates_interactions() {
        let world = WorldBuilder::new()
            .entity("switch", "crate", Transform3D::default())
            .entity("crate", "crate", Transform3D::default())
            .interactable(WorldInteractable::new(
                "switch_use",
                "switch",
                [WorldCommand::ToggleEntityVisible {
                    id: "crate".to_string(),
                }],
            ))
            .trigger(WorldTrigger {
                once: true,
                ..WorldTrigger::new(
                    "entry",
                    Aabb::new(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
                    [WorldCommand::SetEntityEnabled {
                        id: "crate".to_string(),
                        enabled: false,
                    }],
                )
            })
            .build();

        assert_eq!(world.interactables().len(), 1);
        assert_eq!(world.triggers().len(), 1);
        assert_eq!(
            world.interactable_for_target("switch").unwrap().id,
            "switch_use"
        );
    }

    #[test]
    fn world_builds_scene_from_visual_catalogs() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("crate cube crate_tex 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let materials =
            VisualMaterialCatalog::parse("crate crate_tex 255 255 255 0.24 0 0 0 0 0\n").unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("crate_tex", TextureAsset::solid(2, 2, Color::WHITE));
        let world = World3D::parse("entity box crate 0 1 0 0 0 0 1 1 1\n").unwrap();

        let scene = world
            .build_scene(
                &visuals,
                &materials,
                &textures,
                VisualRenderConfig::default(),
            )
            .unwrap();

        assert_eq!(scene.instances().len(), 1);
    }

    #[test]
    fn runtime_filters_and_updates_entities() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("crate cube crate_tex 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let materials =
            VisualMaterialCatalog::parse("crate crate_tex 255 255 255 0.24 0 0 0 0 0\n").unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("crate_tex", TextureAsset::solid(2, 2, Color::WHITE));
        let world = WorldBuilder::new()
            .entity("near", "crate", Transform3D::from_position(Vec3::ZERO))
            .entity(
                "far",
                "crate",
                Transform3D::from_position(Vec3::new(10.0, 0.0, 0.0)),
            )
            .build();
        let mut runtime = WorldRuntime::new(world);

        runtime
            .update_entity_transform("far", Transform3D::from_position(Vec3::new(2.0, 0.0, 0.0)))
            .unwrap();
        assert_eq!(runtime.nearby_entities(Vec3::ZERO, 3.0).len(), 2);

        assert!(runtime.set_entity_visible("near", false));
        assert!(!runtime.entity_active("near"));
        let scene = runtime
            .build_scene(
                &visuals,
                &materials,
                &textures,
                VisualRenderConfig::default(),
            )
            .unwrap();
        assert_eq!(scene.instances().len(), 1);

        assert!(runtime.set_entity_enabled("far", false));
        assert_eq!(runtime.active_entities().count(), 0);
        assert!(!runtime.set_entity_enabled("missing", false));
    }

    #[test]
    fn runtime_applies_interactions_and_triggers() {
        let world = WorldBuilder::new()
            .entity("switch", "crate", Transform3D::default())
            .entity("crate", "crate", Transform3D::default())
            .spawn("home", Vec3::new(3.0, 0.0, 0.0), 0.25)
            .light(
                "warm",
                PointLight {
                    position: Vec3::ZERO,
                    color: Color::WHITE,
                    intensity: 1.0,
                    radius: 4.0,
                },
            )
            .interactable(WorldInteractable::new(
                "switch_use",
                "switch",
                [
                    WorldCommand::ToggleEntityVisible {
                        id: "crate".to_string(),
                    },
                    WorldCommand::TranslateEntity {
                        id: "switch".to_string(),
                        delta: Vec3::new(1.0, 0.0, 0.0),
                    },
                    WorldCommand::MoveEntityToSpawn {
                        id: "crate".to_string(),
                        spawn: "home".to_string(),
                    },
                    WorldCommand::SetLightIntensity {
                        id: "warm".to_string(),
                        intensity: 2.0,
                    },
                    WorldCommand::EmitSignal {
                        signal: "used".to_string(),
                    },
                ],
            ))
            .trigger(WorldTrigger {
                once: true,
                ..WorldTrigger::new(
                    "entry",
                    Aabb::new(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
                    [WorldCommand::SetEntityEnabled {
                        id: "crate".to_string(),
                        enabled: false,
                    }],
                )
            })
            .build();
        let mut runtime = WorldRuntime::new(world);

        let events = runtime
            .interact_with_target("switch", Vec3::new(0.0, 0.0, 0.5))
            .unwrap();
        assert_eq!(events.len(), 5);
        assert_eq!(events[0].kind, WorldEventKind::InteractionFired);
        assert!(!runtime.entity_visible("crate"));
        assert_eq!(
            runtime.entity("switch").unwrap().transform.position,
            Vec3::new(1.0, 0.0, 0.0)
        );
        assert_eq!(
            runtime.entity("crate").unwrap().transform.position,
            Vec3::new(3.0, 0.0, 0.0)
        );
        assert_eq!(runtime.world().light("warm").unwrap().light.intensity, 2.0);

        let events = runtime.triggers_at(Vec3::ZERO).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, WorldEventKind::TriggerFired);
        assert!(!runtime.entity_enabled("crate"));
        assert!(runtime.triggers_at(Vec3::ZERO).unwrap().is_empty());
    }

    #[test]
    fn runtime_entity_colliders_follow_active_entities() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let world = WorldBuilder::new()
            .entity("crate", "crate", Transform3D::from_position(Vec3::ZERO))
            .build();
        let mut runtime = WorldRuntime::new(world);

        runtime.sync_entity_colliders(&visuals).unwrap();
        let bounds = Aabb::from_center_size(Vec3::ZERO, Vec3::new(0.5, 0.5, 0.5));
        assert!(runtime.collides(bounds));
        assert!(runtime.entity_collider_bounds("crate").is_some());

        runtime.set_entity_visible("crate", false);
        assert!(!runtime.collides(bounds));
    }

    #[test]
    fn world_reports_missing_visuals() {
        let visuals = VisualAssetCatalog::default();
        let world = World3D::parse("entity box missing 0 0 0 0 0 0 1 1 1\n").unwrap();

        let diagnostics = world.validate(&visuals);

        assert!(!diagnostics.is_ok());
        assert!(diagnostics.errors[0].contains("missing visual"));
    }

    #[test]
    fn world_reports_bad_interaction_references() {
        let visuals = VisualAssetCatalog::default();
        let world = World3D::parse(
            "\
interactable use_missing missing 3 toggle_visible also_missing
trigger entry -1 0 -1 1 1 1 once set_light_intensity missing_light 1
",
        )
        .unwrap();

        let diagnostics = world.validate(&visuals);

        assert!(!diagnostics.is_ok());
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("targets missing entity"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("missing light"))
        );
    }

    #[test]
    fn world_ground_height_uses_topmost_collider() {
        let world = World3D::parse(
            "\
collider floor -5 -1 -5 5 0 5
collider platform -1 0 -1 1 2 1
",
        )
        .unwrap();

        assert_eq!(world.ground_height_at(0.0, 0.0, -10.0), 2.0);
        assert_eq!(world.ground_height_at(4.0, 4.0, -10.0), 0.0);
    }

    #[test]
    fn world_controller_uses_floor_and_wall_colliders() {
        let mut world = World3D::default();
        world.add_collider(WorldCollider {
            id: "floor".to_string(),
            bounds: Aabb::new(Vec3::new(-4.0, -0.2, -4.0), Vec3::new(4.0, 0.0, 4.0)),
        });
        world.add_collider(WorldCollider {
            id: "wall".to_string(),
            bounds: Aabb::new(Vec3::new(-1.0, 0.0, -0.8), Vec3::new(1.0, 2.0, -0.2)),
        });
        let mut input = Input::default();
        input.set_key_down(Key::W, true);
        let mut camera = Camera3D {
            pos: Vec3::new(0.0, 1.65, 0.0),
            ..Camera3D::default()
        };
        let mut controller = FirstPersonController::default();

        update_first_person_in_world(
            &mut controller,
            &input,
            &mut camera,
            &world,
            0.1,
            WorldControllerConfig::default(),
        );

        assert_eq!(camera.pos.z, 0.0);
        assert_eq!(camera.pos.y, controller.eye_height);
    }

    #[test]
    fn raycast_picks_nearest_world_target() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let mut world = WorldBuilder::new()
            .entity(
                "crate",
                "crate",
                Transform3D::from_position(Vec3::new(0.0, 0.0, -3.0)),
            )
            .collider(
                "wall",
                Aabb::new(Vec3::new(-1.0, -1.0, -6.0), Vec3::new(1.0, 1.0, -5.0)),
            )
            .build();
        let ray = Ray3::new(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0));

        let hit = raycast_world(&world, &visuals, ray, 10.0).unwrap().unwrap();
        assert_eq!(hit.kind, WorldRayHitKind::Entity);
        assert_eq!(hit.id, "crate");
        assert!((hit.distance - 2.5).abs() < 0.01);

        world.add_collider(WorldCollider {
            id: "near_wall".to_string(),
            bounds: Aabb::new(Vec3::new(-1.0, -1.0, -2.0), Vec3::new(1.0, 1.0, -1.0)),
        });
        let hit = raycast_world_colliders(&world, ray, 10.0).unwrap();
        assert_eq!(hit.kind, WorldRayHitKind::Collider);
        assert_eq!(hit.id, "near_wall");
        assert!((hit.point.z + 1.0).abs() < 0.01);
    }

    #[test]
    fn selection_marker_uses_hit_point() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("marker cube marker_tex 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let materials =
            VisualMaterialCatalog::parse("marker marker_tex 255 245 120 0.4 255 220 80 0.5 0\n")
                .unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("marker_tex", TextureAsset::solid(2, 2, Color::WHITE));
        let hit = super::WorldRayHit {
            id: "crate".to_string(),
            kind: WorldRayHitKind::Entity,
            distance: 2.0,
            point: Vec3::new(1.0, 2.0, 3.0),
            bounds: Aabb::from_center_size(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)),
        };

        let transform = selection_marker_transform(&hit, 0.25);
        let marker = build_world_selection_marker(
            &hit,
            "marker",
            &visuals,
            &materials,
            &textures,
            VisualRenderConfig::default(),
            0.25,
        )
        .unwrap();

        assert_eq!(transform.position, hit.point);
        assert_eq!(marker.transform.position, hit.point);
        assert_eq!(marker.transform.scale, Vec3::new(0.25, 0.25, 0.25));
    }

    #[test]
    fn camera_center_ray_uses_camera_forward() {
        let camera = Camera3D {
            pos: Vec3::new(1.0, 2.0, 3.0),
            yaw: std::f32::consts::FRAC_PI_2,
            ..Camera3D::default()
        };

        let ray = camera_center_ray(camera);

        assert_eq!(ray.origin, camera.pos);
        assert!(ray.dir.x > 0.99);
    }

    #[test]
    fn scatter_entities_are_deterministic_and_grounded() {
        let config = ScatterConfig {
            min_scale: 0.5,
            max_scale: 1.5,
            ..ScatterConfig::new(3, ScatterArea::new(-2.0, 2.0, -2.0, 2.0), 42)
        };
        let a = scatter_world_entities("tree", "pine", config, |x, z| x + z);
        let b = scatter_world_entities("tree", "pine", config, |x, z| x + z);

        assert_eq!(a, b);
        assert_eq!(a.len(), 3);
        assert!(
            (a[0].transform.position.y - (a[0].transform.position.x + a[0].transform.position.z))
                .abs()
                < 0.001
        );
    }

    #[test]
    fn collider_for_entity_uses_visual_bounds() {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("crate cube - 255 255 255 2 3 4\n").unwrap(),
            "",
        )
        .unwrap();
        let entity = WorldEntity {
            id: "box".to_string(),
            visual: "crate".to_string(),
            transform: Transform3D::from_position(Vec3::new(1.0, 2.0, 3.0)),
        };

        let collider = collider_for_entity(&entity, visuals.find("crate").unwrap());

        assert!(collider.bounds.contains(Vec3::new(0.0, 0.5, 1.0)));
        assert!(collider.bounds.contains(Vec3::new(2.0, 3.5, 5.0)));
    }

    #[test]
    fn animation_helpers_adjust_transforms_and_lights() {
        let transform = Transform3D::default();
        let bobbed = bob_transform(
            transform,
            0.25,
            BobAnimation {
                amplitude: 2.0,
                frequency: 1.0,
                phase: 0.0,
            },
        );
        let spun = spin_transform(
            transform,
            2.0,
            SpinAnimation {
                axis: Vec3::Y,
                radians_per_second: 0.5,
            },
        );
        let light = flicker_light(
            PointLight {
                position: Vec3::ZERO,
                color: Color::WHITE,
                intensity: 1.0,
                radius: 5.0,
            },
            0.25,
            FlickerAnimation {
                base_intensity: 1.0,
                amplitude: 0.5,
                frequency: 1.0,
                phase: 0.0,
            },
        );

        assert!(bobbed.position.y > 1.9);
        assert_eq!(spun.rotation.y, 1.0);
        assert!(light.intensity > 1.4);
    }
}
