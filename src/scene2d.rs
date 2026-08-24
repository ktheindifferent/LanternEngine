//! Source-owned 2D scenes, runtime state, collision, animation, and software rendering.
//!
//! The line-oriented format intentionally mirrors Lantern's 3D world assets:
//! source control remains useful, Studio can patch one declaration at a time,
//! and games consume the exact same asset that the editor validates.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use crate::{Color, Frame, TextureAsset, TextureLoadLimits, Vec2};

pub const SCENE2D_ASSET_VERSION: u32 = 1;
pub const SCENE2D_V1_HEADER: &str = "lantern_scene2d 1";

const MAX_SCENE2D_RECORDS: usize = 100_000;
const MAX_SCENE2D_TILES: usize = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub position: Vec2,
    pub rotation: f32,
    pub scale: Vec2,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: Vec2::default(),
            rotation: 0.0,
            scale: Vec2::new(1.0, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb2D {
    pub min: Vec2,
    pub max: Vec2,
}

impl Aabb2D {
    pub fn new(min: Vec2, max: Vec2) -> Result<Self, String> {
        if !min.is_finite() || !max.is_finite() {
            return Err("2D bounds must be finite".to_string());
        }
        if max.x < min.x || max.y < min.y {
            return Err("2D bounds cannot be inverted".to_string());
        }
        Ok(Self { min, max })
    }

    pub fn translated(self, offset: Vec2) -> Self {
        Self {
            min: self.min + offset,
            max: self.max + offset,
        }
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
    }

    pub fn center(self) -> Vec2 {
        (self.min + self.max) * 0.5
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneCamera2D {
    pub id: String,
    pub position: Vec2,
    pub zoom: f32,
    pub clear_color: Color,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneTexture2D {
    pub id: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScenePrefab2D {
    pub id: String,
    pub texture: String,
    pub size: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneSprite2D {
    pub id: String,
    pub texture: String,
    pub transform: Transform2D,
    pub size: Vec2,
    pub z_order: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScenePrefabInstance2D {
    pub id: String,
    pub prefab: String,
    pub transform: Transform2D,
    pub z_order: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneTilemap2D {
    pub id: String,
    pub texture: String,
    /// Top-left world-space origin.
    pub origin: Vec2,
    pub z_order: i32,
    pub tile_size: Vec2,
    pub atlas_columns: usize,
    pub columns: usize,
    pub rows: usize,
    /// Row-major atlas indices. `None` is an empty cell.
    pub tiles: Vec<Option<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneCollider2D {
    pub id: String,
    pub bounds: Aabb2D,
    pub layer: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneTrigger2D {
    pub id: String,
    pub bounds: Aabb2D,
    pub signal: String,
    pub once: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneAnimation2D {
    pub id: String,
    pub target: String,
    pub frame_seconds: f32,
    pub looping: bool,
    pub atlas_columns: usize,
    pub frames: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene2D {
    asset_base: PathBuf,
    cameras: Vec<SceneCamera2D>,
    textures: Vec<SceneTexture2D>,
    prefabs: Vec<ScenePrefab2D>,
    sprites: Vec<SceneSprite2D>,
    prefab_instances: Vec<ScenePrefabInstance2D>,
    tilemaps: Vec<SceneTilemap2D>,
    colliders: Vec<SceneCollider2D>,
    triggers: Vec<SceneTrigger2D>,
    animations: Vec<SceneAnimation2D>,
}

impl Scene2D {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read 2D scene '{}': {error}", path.display()))?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        Self::parse_with_asset_base(&source, base)
            .map_err(|error| format!("2D scene '{}': {error}", path.display()))
    }

    pub fn parse(source: &str) -> Result<Self, String> {
        Self::parse_with_asset_base(source, Path::new("."))
    }

    pub fn parse_with_asset_base(source: &str, asset_base: &Path) -> Result<Self, String> {
        let mut scene = Self {
            asset_base: asset_base.to_path_buf(),
            ..Self::default()
        };
        let mut header = false;
        let mut records = 0_usize;
        let mut object_ids = BTreeSet::new();
        let mut ids_by_kind: BTreeMap<&'static str, BTreeSet<String>> = BTreeMap::new();

        for (line_index, line) in source.lines().enumerate() {
            let line_number = line_index + 1;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if !header {
                if trimmed != SCENE2D_V1_HEADER {
                    return Err(format!(
                        "line {line_number}: expected '{SCENE2D_V1_HEADER}'"
                    ));
                }
                header = true;
                continue;
            }
            records += 1;
            if records > MAX_SCENE2D_RECORDS {
                return Err(format!(
                    "line {line_number}: scene exceeds {MAX_SCENE2D_RECORDS} records"
                ));
            }
            let tokens = trimmed.split_whitespace().collect::<Vec<_>>();
            let record = tokens[0];
            match record {
                "camera" => {
                    require_fields(record, &tokens, 8, line_number)?;
                    register_id(&mut ids_by_kind, "camera", tokens[1], line_number)?;
                    let zoom = parse_positive_f32(record, tokens[4], line_number)?;
                    scene.cameras.push(SceneCamera2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        position: Vec2::new(
                            parse_f32(record, tokens[2], line_number)?,
                            parse_f32(record, tokens[3], line_number)?,
                        ),
                        zoom,
                        clear_color: parse_color(record, &tokens[5..8], line_number)?,
                    });
                }
                "texture" => {
                    require_fields(record, &tokens, 3, line_number)?;
                    register_id(&mut ids_by_kind, "texture", tokens[1], line_number)?;
                    scene.textures.push(SceneTexture2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        path: parse_asset_path(tokens[2], line_number)?,
                    });
                }
                "prefab" => {
                    require_fields(record, &tokens, 5, line_number)?;
                    register_id(&mut ids_by_kind, "prefab", tokens[1], line_number)?;
                    scene.prefabs.push(ScenePrefab2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        texture: parse_id(tokens[2], record, line_number)?,
                        size: parse_positive_vec2(record, tokens[3], tokens[4], line_number)?,
                    });
                }
                "sprite" => {
                    require_fields(record, &tokens, 11, line_number)?;
                    register_object_id(&mut object_ids, tokens[1], line_number)?;
                    scene.sprites.push(SceneSprite2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        texture: parse_id(tokens[2], record, line_number)?,
                        transform: parse_transform(&tokens, 3, 8, 9, line_number, record)?,
                        z_order: parse_i32(record, tokens[5], line_number)?,
                        size: parse_positive_vec2(record, tokens[6], tokens[7], line_number)?,
                    });
                }
                "use_prefab" => {
                    require_fields(record, &tokens, 9, line_number)?;
                    register_object_id(&mut object_ids, tokens[2], line_number)?;
                    scene.prefab_instances.push(ScenePrefabInstance2D {
                        prefab: parse_id(tokens[1], record, line_number)?,
                        id: parse_id(tokens[2], record, line_number)?,
                        transform: Transform2D {
                            position: Vec2::new(
                                parse_f32(record, tokens[3], line_number)?,
                                parse_f32(record, tokens[4], line_number)?,
                            ),
                            rotation: parse_f32(record, tokens[6], line_number)?.to_radians(),
                            scale: parse_positive_vec2(record, tokens[7], tokens[8], line_number)?,
                        },
                        z_order: parse_i32(record, tokens[5], line_number)?,
                    });
                }
                "tilemap" => {
                    require_fields(record, &tokens, 12, line_number)?;
                    register_object_id(&mut object_ids, tokens[1], line_number)?;
                    let columns = parse_positive_usize(record, tokens[9], line_number)?;
                    let rows = parse_positive_usize(record, tokens[10], line_number)?;
                    let tile_count = columns.checked_mul(rows).ok_or_else(|| {
                        format!("line {line_number}: tilemap dimensions overflow")
                    })?;
                    if tile_count > MAX_SCENE2D_TILES {
                        return Err(format!(
                            "line {line_number}: tilemap exceeds {MAX_SCENE2D_TILES} cells"
                        ));
                    }
                    let tiles = parse_tiles(tokens[11], tile_count, line_number)?;
                    scene.tilemaps.push(SceneTilemap2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        texture: parse_id(tokens[2], record, line_number)?,
                        origin: Vec2::new(
                            parse_f32(record, tokens[3], line_number)?,
                            parse_f32(record, tokens[4], line_number)?,
                        ),
                        z_order: parse_i32(record, tokens[5], line_number)?,
                        tile_size: parse_positive_vec2(record, tokens[6], tokens[7], line_number)?,
                        atlas_columns: parse_positive_usize(record, tokens[8], line_number)?,
                        columns,
                        rows,
                        tiles,
                    });
                }
                "collider" => {
                    require_fields(record, &tokens, 7, line_number)?;
                    register_id(&mut ids_by_kind, "collider", tokens[1], line_number)?;
                    scene.colliders.push(SceneCollider2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        bounds: parse_bounds(record, &tokens[2..6], line_number)?,
                        layer: parse_id(tokens[6], record, line_number)?,
                    });
                }
                "trigger" => {
                    require_fields(record, &tokens, 8, line_number)?;
                    register_id(&mut ids_by_kind, "trigger", tokens[1], line_number)?;
                    scene.triggers.push(SceneTrigger2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        bounds: parse_bounds(record, &tokens[2..6], line_number)?,
                        signal: parse_id(tokens[6], record, line_number)?,
                        once: parse_bool(record, tokens[7], line_number)?,
                    });
                }
                "animation" => {
                    require_fields(record, &tokens, 7, line_number)?;
                    register_id(&mut ids_by_kind, "animation", tokens[1], line_number)?;
                    let frames = parse_animation_frames(tokens[6], line_number)?;
                    scene.animations.push(SceneAnimation2D {
                        id: parse_id(tokens[1], record, line_number)?,
                        target: parse_id(tokens[2], record, line_number)?,
                        frame_seconds: parse_positive_f32(record, tokens[3], line_number)?,
                        looping: parse_bool(record, tokens[4], line_number)?,
                        atlas_columns: parse_positive_usize(record, tokens[5], line_number)?,
                        frames,
                    });
                }
                _ => {
                    return Err(format!(
                        "line {line_number}: unknown 2D scene record '{record}'"
                    ));
                }
            }
        }
        if !header {
            return Err(format!("expected '{SCENE2D_V1_HEADER}'"));
        }
        scene.validate()?;
        Ok(scene)
    }

    pub fn asset_base(&self) -> &Path {
        &self.asset_base
    }

    pub fn cameras(&self) -> &[SceneCamera2D] {
        &self.cameras
    }

    pub fn textures(&self) -> &[SceneTexture2D] {
        &self.textures
    }

    pub fn prefabs(&self) -> &[ScenePrefab2D] {
        &self.prefabs
    }

    pub fn sprites(&self) -> &[SceneSprite2D] {
        &self.sprites
    }

    pub fn prefab_instances(&self) -> &[ScenePrefabInstance2D] {
        &self.prefab_instances
    }

    pub fn tilemaps(&self) -> &[SceneTilemap2D] {
        &self.tilemaps
    }

    pub fn colliders(&self) -> &[SceneCollider2D] {
        &self.colliders
    }

    pub fn triggers(&self) -> &[SceneTrigger2D] {
        &self.triggers
    }

    pub fn animations(&self) -> &[SceneAnimation2D] {
        &self.animations
    }

    pub fn camera(&self, id: &str) -> Option<&SceneCamera2D> {
        self.cameras.iter().find(|camera| camera.id == id)
    }

    pub fn default_camera(&self) -> Option<&SceneCamera2D> {
        self.cameras.first()
    }

    pub fn prefab(&self, id: &str) -> Option<&ScenePrefab2D> {
        self.prefabs.iter().find(|prefab| prefab.id == id)
    }

    pub fn object_transform(&self, id: &str) -> Option<Transform2D> {
        self.sprites
            .iter()
            .find(|sprite| sprite.id == id)
            .map(|sprite| sprite.transform)
            .or_else(|| {
                self.prefab_instances
                    .iter()
                    .find(|instance| instance.id == id)
                    .map(|instance| instance.transform)
            })
    }

    pub fn object_size(&self, id: &str) -> Option<Vec2> {
        self.sprites
            .iter()
            .find(|sprite| sprite.id == id)
            .map(|sprite| sprite.size)
            .or_else(|| {
                let instance = self
                    .prefab_instances
                    .iter()
                    .find(|instance| instance.id == id)?;
                self.prefab(&instance.prefab).map(|prefab| prefab.size)
            })
    }

    fn validate(&self) -> Result<(), String> {
        if self.cameras.is_empty() {
            return Err("scene requires at least one camera record".to_string());
        }
        let textures = self
            .textures
            .iter()
            .map(|texture| texture.id.as_str())
            .collect::<BTreeSet<_>>();
        for prefab in &self.prefabs {
            if !textures.contains(prefab.texture.as_str()) {
                return Err(format!(
                    "prefab '{}' references missing texture '{}'",
                    prefab.id, prefab.texture
                ));
            }
        }
        for sprite in &self.sprites {
            if !textures.contains(sprite.texture.as_str()) {
                return Err(format!(
                    "sprite '{}' references missing texture '{}'",
                    sprite.id, sprite.texture
                ));
            }
        }
        let prefabs = self
            .prefabs
            .iter()
            .map(|prefab| prefab.id.as_str())
            .collect::<BTreeSet<_>>();
        for instance in &self.prefab_instances {
            if !prefabs.contains(instance.prefab.as_str()) {
                return Err(format!(
                    "prefab instance '{}' references missing prefab '{}'",
                    instance.id, instance.prefab
                ));
            }
        }
        for tilemap in &self.tilemaps {
            if !textures.contains(tilemap.texture.as_str()) {
                return Err(format!(
                    "tilemap '{}' references missing texture '{}'",
                    tilemap.id, tilemap.texture
                ));
            }
        }
        let objects = self
            .sprites
            .iter()
            .map(|sprite| sprite.id.as_str())
            .chain(
                self.prefab_instances
                    .iter()
                    .map(|instance| instance.id.as_str()),
            )
            .collect::<BTreeSet<_>>();
        let mut animated = BTreeSet::new();
        for animation in &self.animations {
            if !objects.contains(animation.target.as_str()) {
                return Err(format!(
                    "animation '{}' targets missing sprite or prefab instance '{}'",
                    animation.id, animation.target
                ));
            }
            if !animated.insert(animation.target.as_str()) {
                return Err(format!(
                    "object '{}' has more than one animation",
                    animation.target
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Scene2DAssets {
    textures: BTreeMap<String, Arc<TextureAsset>>,
}

impl std::fmt::Debug for Scene2DAssets {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Scene2DAssets")
            .field("texture_ids", &self.textures.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Scene2DAssets {
    pub fn load(scene: &Scene2D) -> Result<Self, String> {
        Self::load_with_limits(scene, TextureLoadLimits::default())
    }

    pub fn load_with_limits(scene: &Scene2D, limits: TextureLoadLimits) -> Result<Self, String> {
        let mut assets = Self::default();
        for texture in scene.textures() {
            let path = scene.asset_base().join(&texture.path);
            let loaded = TextureAsset::load_with_limits(&path.to_string_lossy(), limits).map_err(
                |error| {
                    format!(
                        "could not load 2D texture '{}' from '{}': {error}",
                        texture.id,
                        path.display()
                    )
                },
            )?;
            assets.textures.insert(texture.id.clone(), Arc::new(loaded));
        }
        Ok(assets)
    }

    pub fn insert(&mut self, id: impl Into<String>, texture: TextureAsset) {
        self.textures.insert(id.into(), Arc::new(texture));
    }

    /// Inserts an already prepared texture without copying its pixel storage.
    /// This lets editors decode on a worker and share the immutable result with
    /// Undo/Redo history and the live preview.
    pub fn insert_shared(&mut self, id: impl Into<String>, texture: Arc<TextureAsset>) {
        self.textures.insert(id.into(), texture);
    }

    pub fn texture(&self, id: &str) -> Option<&TextureAsset> {
        self.textures.get(id).map(Arc::as_ref)
    }

    pub fn len(&self) -> usize {
        self.textures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.textures.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scene2DTriggerEvent {
    pub trigger_id: String,
    pub signal: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene2DMoveReport {
    pub requested: Vec2,
    pub applied: Vec2,
    pub blocked_x: bool,
    pub blocked_y: bool,
    pub triggers: Vec<Scene2DTriggerEvent>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene2DRuntime {
    scene: Scene2D,
    transforms: BTreeMap<String, Transform2D>,
    animation_elapsed: BTreeMap<String, f32>,
    fired_triggers: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scene2DRenderLayers {
    pub sprites: bool,
    pub prefab_instances: bool,
    pub tilemaps: bool,
}

impl Default for Scene2DRenderLayers {
    fn default() -> Self {
        Self {
            sprites: true,
            prefab_instances: true,
            tilemaps: true,
        }
    }
}

impl Scene2DRuntime {
    pub fn new(scene: Scene2D) -> Self {
        Self {
            scene,
            transforms: BTreeMap::new(),
            animation_elapsed: BTreeMap::new(),
            fired_triggers: BTreeSet::new(),
        }
    }

    pub fn scene(&self) -> &Scene2D {
        &self.scene
    }

    pub fn transform(&self, id: &str) -> Option<Transform2D> {
        self.transforms
            .get(id)
            .copied()
            .or_else(|| self.scene.object_transform(id))
    }

    pub fn set_transform(&mut self, id: &str, transform: Transform2D) -> Result<(), String> {
        if !transform.position.is_finite()
            || !transform.rotation.is_finite()
            || !transform.scale.is_finite()
            || transform.scale.x <= 0.0
            || transform.scale.y <= 0.0
        {
            return Err("2D transform must be finite with positive scale".to_string());
        }
        if self.scene.object_transform(id).is_none() {
            return Err(format!("2D object '{id}' does not exist"));
        }
        self.transforms.insert(id.to_string(), transform);
        Ok(())
    }

    pub fn update(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for animation in self.scene.animations() {
            let duration = animation.frame_seconds * animation.frames.len() as f32;
            let elapsed = self
                .animation_elapsed
                .entry(animation.id.clone())
                .or_default();
            *elapsed += dt;
            if animation.looping && duration > 0.0 {
                *elapsed %= duration;
            } else {
                *elapsed = (*elapsed).min((duration - f32::EPSILON).max(0.0));
            }
        }
    }

    pub fn active_animation_frame(&self, target: &str) -> Option<(usize, usize)> {
        let animation = self
            .scene
            .animations()
            .iter()
            .find(|animation| animation.target == target)?;
        let elapsed = self
            .animation_elapsed
            .get(&animation.id)
            .copied()
            .unwrap_or(0.0);
        let index = (elapsed / animation.frame_seconds).floor() as usize;
        let index = index.min(animation.frames.len().saturating_sub(1));
        Some((animation.frames[index], animation.atlas_columns))
    }

    pub fn object_bounds(&self, id: &str) -> Option<Aabb2D> {
        let transform = self.transform(id)?;
        let size = self.scene.object_size(id)?;
        let half = Vec2::new(
            size.x * transform.scale.x * 0.5,
            size.y * transform.scale.y * 0.5,
        );
        Aabb2D::new(transform.position - half, transform.position + half).ok()
    }

    pub fn move_object(
        &mut self,
        id: &str,
        requested: Vec2,
        collision_layer: &str,
    ) -> Result<Scene2DMoveReport, String> {
        if !requested.is_finite() {
            return Err("2D movement must be finite".to_string());
        }
        let mut transform = self
            .transform(id)
            .ok_or_else(|| format!("2D object '{id}' does not exist"))?;
        let original = transform.position;
        let size = self
            .scene
            .object_size(id)
            .ok_or_else(|| format!("2D object '{id}' has no render bounds"))?;
        let half = Vec2::new(
            size.x * transform.scale.x * 0.5,
            size.y * transform.scale.y * 0.5,
        );
        let mut blocked_x = false;
        let mut blocked_y = false;
        let mut next_x = transform.position.x + requested.x;
        for collider in self
            .scene
            .colliders()
            .iter()
            .filter(|collider| collision_layer == "*" || collider.layer == collision_layer)
        {
            let vertical_overlap = transform.position.y + half.y > collider.bounds.min.y
                && transform.position.y - half.y < collider.bounds.max.y;
            if !vertical_overlap {
                continue;
            }
            if requested.x > 0.0
                && transform.position.x + half.x <= collider.bounds.min.x
                && next_x + half.x > collider.bounds.min.x
            {
                next_x = next_x.min(collider.bounds.min.x - half.x);
                blocked_x = true;
            } else if requested.x < 0.0
                && transform.position.x - half.x >= collider.bounds.max.x
                && next_x - half.x < collider.bounds.max.x
            {
                next_x = next_x.max(collider.bounds.max.x + half.x);
                blocked_x = true;
            }
        }
        transform.position.x = next_x;
        let mut next_y = transform.position.y + requested.y;
        for collider in self
            .scene
            .colliders()
            .iter()
            .filter(|collider| collision_layer == "*" || collider.layer == collision_layer)
        {
            let horizontal_overlap = transform.position.x + half.x > collider.bounds.min.x
                && transform.position.x - half.x < collider.bounds.max.x;
            if !horizontal_overlap {
                continue;
            }
            if requested.y > 0.0
                && transform.position.y + half.y <= collider.bounds.min.y
                && next_y + half.y > collider.bounds.min.y
            {
                next_y = next_y.min(collider.bounds.min.y - half.y);
                blocked_y = true;
            } else if requested.y < 0.0
                && transform.position.y - half.y >= collider.bounds.max.y
                && next_y - half.y < collider.bounds.max.y
            {
                next_y = next_y.max(collider.bounds.max.y + half.y);
                blocked_y = true;
            }
        }
        transform.position.y = next_y;
        self.transforms.insert(id.to_string(), transform);
        let triggers = self.trigger_events_for_bounds(Aabb2D {
            min: transform.position - half,
            max: transform.position + half,
        });
        Ok(Scene2DMoveReport {
            requested,
            applied: transform.position - original,
            blocked_x,
            blocked_y,
            triggers,
        })
    }

    pub fn trigger_events_for_object(
        &mut self,
        id: &str,
    ) -> Result<Vec<Scene2DTriggerEvent>, String> {
        let bounds = self
            .object_bounds(id)
            .ok_or_else(|| format!("2D object '{id}' does not exist"))?;
        Ok(self.trigger_events_for_bounds(bounds))
    }

    fn trigger_events_for_bounds(&mut self, bounds: Aabb2D) -> Vec<Scene2DTriggerEvent> {
        let mut events = Vec::new();
        for trigger in self.scene.triggers() {
            if !bounds.intersects(trigger.bounds)
                || (trigger.once && self.fired_triggers.contains(&trigger.id))
            {
                continue;
            }
            if trigger.once {
                self.fired_triggers.insert(trigger.id.clone());
            }
            events.push(Scene2DTriggerEvent {
                trigger_id: trigger.id.clone(),
                signal: trigger.signal.clone(),
            });
        }
        events
    }
}

pub fn draw_scene2d(
    frame: &mut Frame,
    runtime: &Scene2DRuntime,
    assets: &Scene2DAssets,
    camera_id: &str,
) -> Result<(), String> {
    draw_scene2d_with_layers(
        frame,
        runtime,
        assets,
        camera_id,
        Scene2DRenderLayers::default(),
    )
}

pub fn draw_scene2d_with_layers(
    frame: &mut Frame,
    runtime: &Scene2DRuntime,
    assets: &Scene2DAssets,
    camera_id: &str,
    layers: Scene2DRenderLayers,
) -> Result<(), String> {
    let scene = runtime.scene();
    let camera = scene
        .camera(camera_id)
        .or_else(|| scene.default_camera())
        .ok_or_else(|| "2D scene has no camera".to_string())?;
    draw_scene2d_with_camera_and_layers(frame, runtime, assets, camera, layers)
}

/// Renders through a caller-owned camera without mutating source/runtime
/// state. Editors use this for framing and navigation while games continue to
/// render the authored camera by identity.
pub fn draw_scene2d_with_camera_and_layers(
    frame: &mut Frame,
    runtime: &Scene2DRuntime,
    assets: &Scene2DAssets,
    camera: &SceneCamera2D,
    layers: Scene2DRenderLayers,
) -> Result<(), String> {
    let scene = runtime.scene();
    frame.clear(camera.clear_color);

    let mut draws = Vec::new();
    if layers.sprites {
        for sprite in scene.sprites() {
            draws.push(Scene2DDraw::Sprite {
                id: &sprite.id,
                texture: &sprite.texture,
                transform: runtime.transform(&sprite.id).unwrap_or(sprite.transform),
                size: sprite.size,
                z_order: sprite.z_order,
            });
        }
    }
    if layers.prefab_instances {
        for instance in scene.prefab_instances() {
            let prefab = scene.prefab(&instance.prefab).ok_or_else(|| {
                format!(
                    "prefab instance '{}' references missing prefab '{}'",
                    instance.id, instance.prefab
                )
            })?;
            draws.push(Scene2DDraw::Sprite {
                id: &instance.id,
                texture: &prefab.texture,
                transform: runtime
                    .transform(&instance.id)
                    .unwrap_or(instance.transform),
                size: prefab.size,
                z_order: instance.z_order,
            });
        }
    }
    if layers.tilemaps {
        for tilemap in scene.tilemaps() {
            draws.push(Scene2DDraw::Tilemap(tilemap));
        }
    }
    draws.sort_by_key(Scene2DDraw::z_order);
    for draw in draws {
        match draw {
            Scene2DDraw::Sprite {
                id,
                texture,
                transform,
                size,
                ..
            } => {
                let texture = assets
                    .texture(texture)
                    .ok_or_else(|| format!("2D object '{id}' uses unloaded texture '{texture}'"))?;
                let atlas = runtime.active_animation_frame(id);
                draw_texture_quad(frame, texture, camera, transform, size, atlas);
            }
            Scene2DDraw::Tilemap(tilemap) => {
                let texture = assets.texture(&tilemap.texture).ok_or_else(|| {
                    format!(
                        "2D tilemap '{}' uses unloaded texture '{}'",
                        tilemap.id, tilemap.texture
                    )
                })?;
                for (index, tile) in tilemap.tiles.iter().enumerate() {
                    let Some(tile) = tile else { continue };
                    let column = index % tilemap.columns;
                    let row = index / tilemap.columns;
                    let transform = Transform2D {
                        position: tilemap.origin
                            + Vec2::new(
                                (column as f32 + 0.5) * tilemap.tile_size.x,
                                (row as f32 + 0.5) * tilemap.tile_size.y,
                            ),
                        ..Transform2D::default()
                    };
                    draw_texture_quad(
                        frame,
                        texture,
                        camera,
                        transform,
                        tilemap.tile_size,
                        Some((*tile, tilemap.atlas_columns)),
                    );
                }
            }
        }
    }
    Ok(())
}

pub fn draw_scene2d_debug(frame: &mut Frame, scene: &Scene2D, camera_id: &str) {
    draw_scene2d_debug_layers(frame, scene, camera_id, true, true);
}

/// Draws independently switchable physics overlays for editor layer controls.
pub fn draw_scene2d_debug_layers(
    frame: &mut Frame,
    scene: &Scene2D,
    camera_id: &str,
    colliders: bool,
    triggers: bool,
) {
    let Some(camera) = scene.camera(camera_id).or_else(|| scene.default_camera()) else {
        return;
    };
    draw_scene2d_debug_layers_with_camera(frame, scene, camera, colliders, triggers);
}

pub fn draw_scene2d_debug_layers_with_camera(
    frame: &mut Frame,
    scene: &Scene2D,
    camera: &SceneCamera2D,
    colliders: bool,
    triggers: bool,
) {
    if colliders {
        for collider in scene.colliders() {
            draw_debug_bounds(frame, camera, collider.bounds, Color::rgb(93, 216, 240));
        }
    }
    if triggers {
        for trigger in scene.triggers() {
            draw_debug_bounds(frame, camera, trigger.bounds, Color::rgb(231, 166, 74));
        }
    }
}

enum Scene2DDraw<'a> {
    Sprite {
        id: &'a str,
        texture: &'a str,
        transform: Transform2D,
        size: Vec2,
        z_order: i32,
    },
    Tilemap(&'a SceneTilemap2D),
}

impl Scene2DDraw<'_> {
    fn z_order(&self) -> i32 {
        match self {
            Self::Sprite { z_order, .. } => *z_order,
            Self::Tilemap(tilemap) => tilemap.z_order,
        }
    }
}

fn draw_texture_quad(
    frame: &mut Frame,
    texture: &TextureAsset,
    camera: &SceneCamera2D,
    transform: Transform2D,
    size: Vec2,
    atlas: Option<(usize, usize)>,
) {
    if texture.width == 0 || texture.height == 0 || camera.zoom <= 0.0 {
        return;
    }
    let width = size.x * transform.scale.x * camera.zoom;
    let height = size.y * transform.scale.y * camera.zoom;
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return;
    }
    let (logical_width, logical_height) = frame.logical_extent();
    let center = Vec2::new(logical_width as f32 * 0.5, logical_height as f32 * 0.5)
        + (transform.position - camera.position) * camera.zoom;
    let (sin, cos) = transform.rotation.sin_cos();
    let half_width = width * 0.5;
    let half_height = height * 0.5;
    let bound_x = (half_width * cos.abs() + half_height * sin.abs()).ceil() as i32;
    let bound_y = (half_width * sin.abs() + half_height * cos.abs()).ceil() as i32;
    let minimum_x = (center.x.floor() as i32 - bound_x).max(0);
    let maximum_x = (center.x.ceil() as i32 + bound_x).min(logical_width as i32 - 1);
    let minimum_y = (center.y.floor() as i32 - bound_y).max(0);
    let maximum_y = (center.y.ceil() as i32 + bound_y).min(logical_height as i32 - 1);
    let (frame_index, atlas_columns) = atlas.unwrap_or((0, 1));
    let atlas_columns = atlas_columns.max(1);
    let source_width = (texture.width / atlas_columns).max(1);
    let atlas_rows = (texture.height / source_width).max(1);
    let source_height = (texture.height / atlas_rows).max(1);
    let source_x = (frame_index % atlas_columns) * source_width;
    let source_y = (frame_index / atlas_columns) * source_height;

    for y in minimum_y..=maximum_y {
        for x in minimum_x..=maximum_x {
            let offset = Vec2::new(x as f32 + 0.5 - center.x, y as f32 + 0.5 - center.y);
            let local_x = offset.x * cos + offset.y * sin;
            let local_y = -offset.x * sin + offset.y * cos;
            let u = local_x / width + 0.5;
            let v = local_y / height + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let sx = source_x + (u * source_width as f32) as usize;
            let sy = source_y + (v * source_height as f32) as usize;
            let source_index =
                sy.min(texture.height - 1) * texture.width + sx.min(texture.width - 1);
            let color = texture.pixels[source_index];
            let alpha = if texture.has_alpha() {
                texture.alpha[source_index]
            } else {
                255
            };
            if alpha == 255 {
                frame.set(x, y, color);
            } else if alpha > 0 {
                frame.blend(x, y, color, alpha);
            }
        }
    }
}

fn draw_debug_bounds(frame: &mut Frame, camera: &SceneCamera2D, bounds: Aabb2D, color: Color) {
    let (logical_width, logical_height) = frame.logical_extent();
    let center = Vec2::new(logical_width as f32 * 0.5, logical_height as f32 * 0.5);
    let minimum = center + (bounds.min - camera.position) * camera.zoom;
    let maximum = center + (bounds.max - camera.position) * camera.zoom;
    frame.rect_outline(
        minimum.x.round() as i32,
        minimum.y.round() as i32,
        (maximum.x - minimum.x).round().max(1.0) as i32,
        (maximum.y - minimum.y).round().max(1.0) as i32,
        color,
    );
}

fn require_fields(
    record: &str,
    tokens: &[&str],
    expected: usize,
    line: usize,
) -> Result<(), String> {
    if tokens.len() == expected {
        Ok(())
    } else {
        Err(format!(
            "line {line}: {record} expects {} field(s), found {}",
            expected - 1,
            tokens.len().saturating_sub(1)
        ))
    }
}

fn register_id(
    ids: &mut BTreeMap<&'static str, BTreeSet<String>>,
    kind: &'static str,
    value: &str,
    line: usize,
) -> Result<(), String> {
    let value = parse_id(value, kind, line)?;
    if ids.entry(kind).or_default().insert(value.clone()) {
        Ok(())
    } else {
        Err(format!("line {line}: duplicate {kind} id '{value}'"))
    }
}

fn register_object_id(ids: &mut BTreeSet<String>, value: &str, line: usize) -> Result<(), String> {
    let value = parse_id(value, "object", line)?;
    if ids.insert(value.clone()) {
        Ok(())
    } else {
        Err(format!("line {line}: duplicate 2D object id '{value}'"))
    }
}

fn parse_id(value: &str, record: &str, line: usize) -> Result<String, String> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        Err(format!(
            "line {line}: {record} identity '{value}' contains unsupported characters"
        ))
    } else {
        Ok(value.to_string())
    }
}

fn parse_asset_path(value: &str, line: usize) -> Result<PathBuf, String> {
    let path = PathBuf::from(value);
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(format!("line {line}: texture path must be relative"));
    }
    if path.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(format!("line {line}: texture path cannot escape the scene"));
    }
    Ok(path)
}

fn parse_f32(record: &str, value: &str, line: usize) -> Result<f32, String> {
    let parsed = value
        .parse::<f32>()
        .map_err(|_| format!("line {line}: {record} has invalid number '{value}'"))?;
    if parsed.is_finite() {
        Ok(parsed)
    } else {
        Err(format!("line {line}: {record} numbers must be finite"))
    }
}

fn parse_positive_f32(record: &str, value: &str, line: usize) -> Result<f32, String> {
    let parsed = parse_f32(record, value, line)?;
    if parsed > 0.0 {
        Ok(parsed)
    } else {
        Err(format!("line {line}: {record} value must be positive"))
    }
}

fn parse_i32(record: &str, value: &str, line: usize) -> Result<i32, String> {
    value
        .parse()
        .map_err(|_| format!("line {line}: {record} has invalid integer '{value}'"))
}

fn parse_positive_usize(record: &str, value: &str, line: usize) -> Result<usize, String> {
    let value = value
        .parse::<usize>()
        .map_err(|_| format!("line {line}: {record} has invalid count '{value}'"))?;
    if value > 0 {
        Ok(value)
    } else {
        Err(format!("line {line}: {record} count must be positive"))
    }
}

fn parse_bool(record: &str, value: &str, line: usize) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!(
            "line {line}: {record} boolean must be true or false"
        )),
    }
}

fn parse_positive_vec2(record: &str, x: &str, y: &str, line: usize) -> Result<Vec2, String> {
    Ok(Vec2::new(
        parse_positive_f32(record, x, line)?,
        parse_positive_f32(record, y, line)?,
    ))
}

fn parse_transform(
    tokens: &[&str],
    position: usize,
    rotation: usize,
    scale: usize,
    line: usize,
    record: &str,
) -> Result<Transform2D, String> {
    Ok(Transform2D {
        position: Vec2::new(
            parse_f32(record, tokens[position], line)?,
            parse_f32(record, tokens[position + 1], line)?,
        ),
        rotation: parse_f32(record, tokens[rotation], line)?.to_radians(),
        scale: parse_positive_vec2(record, tokens[scale], tokens[scale + 1], line)?,
    })
}

fn parse_bounds(record: &str, values: &[&str], line: usize) -> Result<Aabb2D, String> {
    Aabb2D::new(
        Vec2::new(
            parse_f32(record, values[0], line)?,
            parse_f32(record, values[1], line)?,
        ),
        Vec2::new(
            parse_f32(record, values[2], line)?,
            parse_f32(record, values[3], line)?,
        ),
    )
    .map_err(|error| format!("line {line}: {error}"))
}

fn parse_color(record: &str, values: &[&str], line: usize) -> Result<Color, String> {
    let channel = |value: &str| {
        value
            .parse::<u8>()
            .map_err(|_| format!("line {line}: {record} color channel '{value}' is invalid"))
    };
    Ok(Color::rgb(
        channel(values[0])?,
        channel(values[1])?,
        channel(values[2])?,
    ))
}

fn parse_tiles(value: &str, expected: usize, line: usize) -> Result<Vec<Option<usize>>, String> {
    let tiles = value
        .split(',')
        .map(|tile| {
            if tile == "-1" || tile == "." {
                Ok(None)
            } else {
                tile.parse::<usize>()
                    .map(Some)
                    .map_err(|_| format!("line {line}: tile index '{tile}' is invalid"))
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    if tiles.len() == expected {
        Ok(tiles)
    } else {
        Err(format!(
            "line {line}: tilemap declares {expected} cells but contains {}",
            tiles.len()
        ))
    }
}

fn parse_animation_frames(value: &str, line: usize) -> Result<Vec<usize>, String> {
    let frames = value
        .split(',')
        .map(|frame| {
            frame
                .parse::<usize>()
                .map_err(|_| format!("line {line}: animation frame '{frame}' is invalid"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if frames.is_empty() {
        Err(format!(
            "line {line}: animation requires at least one frame"
        ))
    } else {
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> &'static str {
        "lantern_scene2d 1\n\
camera main 0 0 2 8 12 20\n\
texture atlas sprites.ppm\n\
prefab hero atlas 8 8\n\
use_prefab hero player 0 0 10 0 1 1\n\
sprite sign atlas 12 0 5 8 8 0 1 1\n\
tilemap floor atlas -8 8 0 8 8 2 2 1 0,1\n\
collider wall 10 -5 11 5 solid\n\
trigger exit 4 -4 8 4 leave_room true\n\
animation idle player 0.1 true 2 0,1\n"
    }

    #[test]
    fn parses_every_v1_record_and_resolves_prefabs() {
        let scene = Scene2D::parse(source()).expect("scene");
        assert_eq!(scene.cameras().len(), 1);
        assert_eq!(scene.textures().len(), 1);
        assert_eq!(scene.prefabs().len(), 1);
        assert_eq!(scene.prefab_instances().len(), 1);
        assert_eq!(scene.sprites().len(), 1);
        assert_eq!(scene.tilemaps()[0].tiles, vec![Some(0), Some(1)]);
        assert_eq!(scene.object_size("player"), Some(Vec2::new(8.0, 8.0)));
        assert_eq!(scene.animations()[0].target, "player");
    }

    #[test]
    fn rejects_unknown_references_and_unsafe_paths() {
        let missing = source().replace("texture atlas", "texture other");
        assert!(
            Scene2D::parse(&missing)
                .unwrap_err()
                .contains("missing texture")
        );
        let unsafe_path = source().replace("sprites.ppm", "../sprites.ppm");
        assert!(
            Scene2D::parse(&unsafe_path)
                .unwrap_err()
                .contains("cannot escape")
        );
    }

    #[test]
    fn runtime_moves_per_axis_and_emits_one_shot_triggers() {
        let scene = Scene2D::parse(source()).unwrap();
        let mut runtime = Scene2DRuntime::new(scene);
        let entered = runtime
            .move_object("player", Vec2::new(5.0, 0.0), "solid")
            .unwrap();
        assert_eq!(entered.applied, Vec2::new(5.0, 0.0));
        assert_eq!(entered.triggers[0].signal, "leave_room");
        let blocked = runtime
            .move_object("player", Vec2::new(20.0, 0.0), "solid")
            .unwrap();
        assert!(blocked.blocked_x);
        assert_eq!(blocked.applied, Vec2::new(1.0, 0.0));
        assert!(
            runtime
                .trigger_events_for_object("player")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn animation_and_z_order_are_runtime_visible() {
        let scene = Scene2D::parse(source()).unwrap();
        let mut runtime = Scene2DRuntime::new(scene);
        runtime.update(0.11);
        assert_eq!(runtime.active_animation_frame("player"), Some((1, 2)));
        let mut assets = Scene2DAssets::default();
        assets.insert(
            "atlas",
            TextureAsset::with_alpha(4, 2, vec![Color::rgb(255, 0, 0); 8], vec![255; 8]).unwrap(),
        );
        let mut frame = Frame::new(64, 64);
        draw_scene2d(&mut frame, &runtime, &assets, "main").expect("draw");
        assert!(frame.pixels().iter().any(|pixel| *pixel == 0xffff_0000));

        let mut hidden = Frame::new(64, 64);
        draw_scene2d_with_layers(
            &mut hidden,
            &runtime,
            &assets,
            "main",
            Scene2DRenderLayers {
                sprites: false,
                prefab_instances: false,
                tilemaps: false,
            },
        )
        .expect("draw hidden layers");
        assert!(
            hidden
                .pixels()
                .iter()
                .all(|pixel| *pixel == Color::rgb(8, 12, 20).argb())
        );
    }

    #[test]
    fn malformed_tile_counts_never_enter_the_asset() {
        let invalid = source().replace("0,1\ncollider", "0\ncollider");
        assert!(
            Scene2D::parse(&invalid)
                .unwrap_err()
                .contains("declares 2 cells")
        );
    }
}
