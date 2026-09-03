use std::collections::{HashMap, HashSet};

use crate::{
    Aabb, AssetRegistry, Camera3D, FirstPersonController, MeshInstance, PointLight, Scene3D,
    Transform3D, Vec3, VisualAssetCatalog, VisualMaterialCatalog, VisualRenderConfig,
    build_visual_instance,
};

mod animation;
mod authoring;
mod bundle;
mod clock;
mod environment;
mod flow;
mod level;
mod manifest;
mod overlay;
mod particles;
mod picking;
mod prefab;
mod runtime;
mod save;
mod session;
mod snapshot;
mod state;
#[cfg(test)]
mod tests;

pub use crate::storage::StoragePaths;
pub use animation::{bob_transform, flicker_light, spin_transform};
pub use authoring::{collider_for_entity, default_world_render_config, scatter_world_entities};
pub use bundle::{WorldAssetBundle, WorldAssetBundlePaths, WorldAssetDependencyReport};
pub use clock::{DayCycleSample, DayPhase, WorldClock, WorldClockConfig};
pub use environment::WorldEnvironment;
pub use flow::{WorldFlow, WorldFlowEvent, WorldTransitionState};
pub use level::{
    WorldLevel, WorldStaticGeometry, WorldStaticGeometryKind, WorldStaticMesh, WorldStaticVisual,
    WorldTerrain, WorldTerrainHeight,
};
pub use overlay::{WorldDebugOverlayConfig, WorldDebugOverlayStats, draw_world_debug_overlay};
pub use particles::{Particle3D, ParticleEmitter3D, ParticleSystem3D, WindField3D};
pub use picking::{
    build_world_selection_marker, camera_center_ray, raycast_world, raycast_world_colliders,
    raycast_world_entities, selection_marker_transform,
};
pub use prefab::{WorldPrefab, WorldPrefabCatalog, WorldPrefabCollider, WorldPrefabInteractable};
pub use runtime::{
    player_world_bounds, player_world_bounds_for_eye_height, update_first_person_in_world,
    world_position_blocked,
};
pub use save::{SaveSlot, WorldSaveStore};
pub use session::{
    LevelCatalog, LevelDescriptor, LevelId, LevelIdError, LevelLoadCommand, LevelSession,
    LevelSessionCommand, LevelSessionError, LevelSwapCommand, LevelTransitionFade,
    LevelTransitionFailure, LevelTransitionPhase, LevelTransitionState, LevelTransitionTicket,
    LevelValidationIssue, PortalTransition, SpawnHandoff,
};
pub use snapshot::{
    WORLD_RUNTIME_SNAPSHOT_VERSION, WorldRuntimeSnapshot, WorldSnapshotEntity, WorldSnapshotLight,
    WorldSnapshotMigrationReport, WorldSnapshotMigrationStep, WorldSnapshotMigrator,
    WorldSnapshotRestoreReport, WorldSnapshotSpawn,
};
pub use state::{WorldState, WorldStateValue};

#[derive(Clone, Debug, PartialEq)]
pub struct WorldEntity {
    pub id: String,
    pub visual: String,
    pub transform: Transform3D,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSpawn {
    pub id: String,
    pub position: Vec3,
    pub yaw: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldCameraProfile {
    pub id: String,
    pub spawn: String,
    pub pitch: f32,
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldControllerProfile {
    pub id: String,
    pub config: WorldControllerConfig,
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub mouse_sensitivity: f32,
    pub eye_height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldTransition {
    pub id: String,
    pub kind: WorldTransitionKind,
    pub duration: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldTransitionKind {
    Fade,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSequence {
    pub id: String,
    pub steps: Vec<WorldSequenceStep>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSequenceStep {
    pub time: f32,
    pub command: WorldCommand,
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
    SetCameraProfile {
        id: String,
    },
    SetControllerProfile {
        id: String,
    },
    StartTransition {
        id: String,
    },
    RunSequence {
        id: String,
    },
    MovePlayerToSpawn {
        spawn: String,
    },
    SetFlag {
        key: String,
        value: bool,
    },
    ToggleFlag {
        key: String,
    },
    SetCounter {
        key: String,
        value: i32,
    },
    AddCounter {
        key: String,
        delta: i32,
    },
    IfFlag {
        key: String,
        value: bool,
        command: Box<WorldCommand>,
    },
    IfCounterAtLeast {
        key: String,
        value: i32,
        command: Box<WorldCommand>,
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
    SequenceFired,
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

impl WorldCameraProfile {
    pub fn camera_for_spawn(&self, spawn: &WorldSpawn) -> Camera3D {
        Camera3D {
            pos: spawn.position,
            yaw: spawn.yaw,
            pitch: self.pitch,
            fov_y: self.fov_y,
            near: self.near,
            far: self.far,
        }
    }
}

impl WorldControllerProfile {
    pub fn first_person_controller(&self) -> FirstPersonController {
        FirstPersonController {
            walk_speed: self.walk_speed,
            sprint_speed: self.sprint_speed,
            jump_speed: self.jump_speed,
            gravity: self.gravity,
            mouse_sensitivity: self.mouse_sensitivity,
            eye_height: self.eye_height,
            standing_eye_height: self.eye_height,
            crouch_eye_height: (self.eye_height - 0.60).max(self.eye_height * 0.62),
            ..FirstPersonController::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World3D {
    entities: Vec<WorldEntity>,
    spawns: Vec<WorldSpawn>,
    camera_profiles: Vec<WorldCameraProfile>,
    controller_profiles: Vec<WorldControllerProfile>,
    transitions: Vec<WorldTransition>,
    sequences: Vec<WorldSequence>,
    lights: Vec<WorldLight>,
    colliders: Vec<WorldCollider>,
    interactables: Vec<WorldInteractable>,
    triggers: Vec<WorldTrigger>,
    index_by_entity_id: HashMap<String, usize>,
    index_by_spawn_id: HashMap<String, usize>,
    index_by_camera_profile_id: HashMap<String, usize>,
    index_by_controller_profile_id: HashMap<String, usize>,
    index_by_transition_id: HashMap<String, usize>,
    index_by_sequence_id: HashMap<String, usize>,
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
    state: WorldState,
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

impl World3D {
    pub fn builder() -> WorldBuilder {
        WorldBuilder::new()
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

    pub fn add_camera_profile(&mut self, profile: WorldCameraProfile) {
        if let Some(&index) = self.index_by_camera_profile_id.get(&profile.id) {
            self.camera_profiles[index] = profile;
        } else {
            self.index_by_camera_profile_id
                .insert(profile.id.clone(), self.camera_profiles.len());
            self.camera_profiles.push(profile);
        }
    }

    pub fn add_controller_profile(&mut self, profile: WorldControllerProfile) {
        if let Some(&index) = self.index_by_controller_profile_id.get(&profile.id) {
            self.controller_profiles[index] = profile;
        } else {
            self.index_by_controller_profile_id
                .insert(profile.id.clone(), self.controller_profiles.len());
            self.controller_profiles.push(profile);
        }
    }

    pub fn add_transition(&mut self, transition: WorldTransition) {
        if let Some(&index) = self.index_by_transition_id.get(&transition.id) {
            self.transitions[index] = transition;
        } else {
            self.index_by_transition_id
                .insert(transition.id.clone(), self.transitions.len());
            self.transitions.push(transition);
        }
    }

    pub fn add_sequence(&mut self, mut sequence: WorldSequence) {
        sequence.steps.sort_by(|a, b| a.time.total_cmp(&b.time));
        if let Some(&index) = self.index_by_sequence_id.get(&sequence.id) {
            self.sequences[index] = sequence;
        } else {
            self.index_by_sequence_id
                .insert(sequence.id.clone(), self.sequences.len());
            self.sequences.push(sequence);
        }
    }

    pub fn add_sequence_step(&mut self, id: impl Into<String>, step: WorldSequenceStep) {
        let id = id.into();
        if let Some(&index) = self.index_by_sequence_id.get(&id) {
            self.sequences[index].steps.push(step);
            self.sequences[index]
                .steps
                .sort_by(|a, b| a.time.total_cmp(&b.time));
        } else {
            self.index_by_sequence_id
                .insert(id.clone(), self.sequences.len());
            self.sequences.push(WorldSequence {
                id,
                steps: vec![step],
            });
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

    pub fn merge(&mut self, other: World3D) {
        for entity in other.entities {
            self.add_entity(entity);
        }
        for spawn in other.spawns {
            self.add_spawn(spawn);
        }
        for profile in other.camera_profiles {
            self.add_camera_profile(profile);
        }
        for profile in other.controller_profiles {
            self.add_controller_profile(profile);
        }
        for transition in other.transitions {
            self.add_transition(transition);
        }
        for sequence in other.sequences {
            self.add_sequence(sequence);
        }
        for light in other.lights {
            self.add_light(light);
        }
        for collider in other.colliders {
            self.add_collider(collider);
        }
        for interactable in other.interactables {
            self.add_interactable(interactable);
        }
        for trigger in other.triggers {
            self.add_trigger(trigger);
        }
    }

    pub fn entities(&self) -> &[WorldEntity] {
        &self.entities
    }

    pub fn spawns(&self) -> &[WorldSpawn] {
        &self.spawns
    }

    pub fn camera_profiles(&self) -> &[WorldCameraProfile] {
        &self.camera_profiles
    }

    pub fn controller_profiles(&self) -> &[WorldControllerProfile] {
        &self.controller_profiles
    }

    pub fn transitions(&self) -> &[WorldTransition] {
        &self.transitions
    }

    pub fn sequences(&self) -> &[WorldSequence] {
        &self.sequences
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

    pub fn set_entity_tags(&mut self, id: &str, tags: impl Into<Vec<String>>) -> bool {
        let Some(entity) = self.entity_mut(id) else {
            return false;
        };
        entity.tags = tags.into();
        true
    }

    pub fn entity_has_tag(&self, id: &str, tag: &str) -> bool {
        self.entity(id)
            .is_some_and(|entity| entity.tags.iter().any(|entity_tag| entity_tag == tag))
    }

    pub fn entities_with_tag<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a WorldEntity> {
        self.entities
            .iter()
            .filter(move |entity| entity.tags.iter().any(|entity_tag| entity_tag == tag))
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

    pub fn camera_profile(&self, id: &str) -> Option<&WorldCameraProfile> {
        self.index_by_camera_profile_id
            .get(id)
            .and_then(|&index| self.camera_profiles.get(index))
    }

    pub fn controller_profile(&self, id: &str) -> Option<&WorldControllerProfile> {
        self.index_by_controller_profile_id
            .get(id)
            .and_then(|&index| self.controller_profiles.get(index))
    }

    pub fn transition(&self, id: &str) -> Option<&WorldTransition> {
        self.index_by_transition_id
            .get(id)
            .and_then(|&index| self.transitions.get(index))
    }

    pub fn sequence(&self, id: &str) -> Option<&WorldSequence> {
        self.index_by_sequence_id
            .get(id)
            .and_then(|&index| self.sequences.get(index))
    }

    pub fn camera_for_profile(&self, id: &str) -> Result<Camera3D, String> {
        let profile = self
            .camera_profile(id)
            .ok_or_else(|| format!("missing camera profile '{id}'"))?;
        let spawn = self.spawn(&profile.spawn).ok_or_else(|| {
            format!(
                "camera profile '{}' references missing spawn '{}'",
                profile.id, profile.spawn
            )
        })?;
        Ok(profile.camera_for_spawn(spawn))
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

    /// Returns the highest support that the player can actually step onto.
    ///
    /// The unrestricted ground query is useful for authoring and ray tests,
    /// but a first-person controller must not reinterpret a wall or door jamb
    /// as a floor merely because its X/Z footprint contains the next sample.
    pub fn reachable_ground_height_at(
        &self,
        x: f32,
        z: f32,
        current_feet_y: f32,
        max_step_height: f32,
        fallback: f32,
    ) -> f32 {
        runtime::reachable_ground_height(
            self.collider_bounds(),
            x,
            z,
            current_feet_y,
            max_step_height,
            fallback,
        )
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
