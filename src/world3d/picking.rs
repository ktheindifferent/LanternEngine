use super::*;
use crate::{Camera3D, Ray3};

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

pub(super) fn raycast_entities<'a>(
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

pub(super) fn nearest_hit(a: Option<WorldRayHit>, b: Option<WorldRayHit>) -> Option<WorldRayHit> {
    match (a, b) {
        (Some(a), Some(b)) if a.distance <= b.distance => Some(a),
        (Some(_), Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}
