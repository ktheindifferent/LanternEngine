use std::collections::HashMap;
use std::fs::read_to_string;

use crate::{
    Aabb, AssetRegistry, Color, Fog, MeshInstance, PointLight, Scene3D, Transform3D, Vec3,
    VisualAsset, VisualAssetCatalog, VisualMaterialCatalog, VisualRenderConfig,
    build_visual_instance,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World3D {
    entities: Vec<WorldEntity>,
    spawns: Vec<WorldSpawn>,
    lights: Vec<WorldLight>,
    colliders: Vec<WorldCollider>,
    index_by_entity_id: HashMap<String, usize>,
    index_by_spawn_id: HashMap<String, usize>,
    index_by_light_id: HashMap<String, usize>,
    index_by_collider_id: HashMap<String, usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldDiagnostics {
    pub errors: Vec<String>,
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

    pub fn entity(&self, id: &str) -> Option<&WorldEntity> {
        self.index_by_entity_id
            .get(id)
            .and_then(|&index| self.entities.get(index))
    }

    pub fn spawn(&self, id: &str) -> Option<&WorldSpawn> {
        self.index_by_spawn_id
            .get(id)
            .and_then(|&index| self.spawns.get(index))
    }

    pub fn light(&self, id: &str) -> Option<&WorldLight> {
        self.index_by_light_id
            .get(id)
            .and_then(|&index| self.lights.get(index))
    }

    pub fn collider(&self, id: &str) -> Option<&WorldCollider> {
        self.index_by_collider_id
            .get(id)
            .and_then(|&index| self.colliders.get(index))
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

fn next_unit(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed as f32) / (u32::MAX as f32)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::{
        BobAnimation, FlickerAnimation, ScatterArea, ScatterConfig, SpinAnimation, World3D,
        WorldEntity, bob_transform, collider_for_entity, flicker_light, scatter_world_entities,
        spin_transform,
    };
    use crate::{
        AssetRegistry, Color, PointLight, TextureAsset, Transform3D, Vec3, VisualAssetCatalog,
        VisualManifest, VisualMaterialCatalog, VisualRenderConfig,
    };

    #[test]
    fn world_manifest_parses_records() {
        let world = World3D::parse(
            "\
entity crate crate_visual 0 1 2 0 0.5 0 1 2 1
spawn player 0 1.65 5 0.25
light warm 0 3 2 255 190 120 1.4 6
collider wall -4 0 -6 4 3 -5.5
",
        )
        .unwrap();

        assert_eq!(world.entities().len(), 1);
        assert_eq!(world.spawns().len(), 1);
        assert_eq!(world.lights().len(), 1);
        assert_eq!(world.colliders().len(), 1);
        assert_eq!(world.spawn("player").unwrap().position.y, 1.65);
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
    fn world_reports_missing_visuals() {
        let visuals = VisualAssetCatalog::default();
        let world = World3D::parse("entity box missing 0 0 0 0 0 0 1 1 1\n").unwrap();

        let diagnostics = world.validate(&visuals);

        assert!(!diagnostics.is_ok());
        assert!(diagnostics.errors[0].contains("missing visual"));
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
