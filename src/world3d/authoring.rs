use super::*;
use crate::{Fog, VisualAsset};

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
            tags: Vec::new(),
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

    pub fn camera_profile(mut self, profile: WorldCameraProfile) -> Self {
        self.world.add_camera_profile(profile);
        self
    }

    pub fn controller_profile(mut self, profile: WorldControllerProfile) -> Self {
        self.world.add_controller_profile(profile);
        self
    }

    pub fn transition(mut self, transition: WorldTransition) -> Self {
        self.world.add_transition(transition);
        self
    }

    pub fn sequence(mut self, sequence: WorldSequence) -> Self {
        self.world.add_sequence(sequence);
        self
    }

    pub fn sequence_step(mut self, id: impl Into<String>, step: WorldSequenceStep) -> Self {
        self.world.add_sequence_step(id, step);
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
            tags: Vec::new(),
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

fn next_unit(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed as f32) / (u32::MAX as f32)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}
