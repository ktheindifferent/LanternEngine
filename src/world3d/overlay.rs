use super::*;
use crate::{Color, Frame, Mat4};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldDebugOverlayConfig {
    pub show_colliders: bool,
    pub show_entity_colliders: bool,
    pub show_triggers: bool,
    pub show_picked: bool,
    pub collider_color: Color,
    pub entity_collider_color: Color,
    pub trigger_color: Color,
    pub picked_color: Color,
}

impl Default for WorldDebugOverlayConfig {
    fn default() -> Self {
        Self {
            show_colliders: true,
            show_entity_colliders: true,
            show_triggers: true,
            show_picked: true,
            collider_color: Color::rgb(90, 190, 255),
            entity_collider_color: Color::rgb(255, 190, 80),
            trigger_color: Color::rgb(120, 255, 140),
            picked_color: Color::rgb(255, 245, 90),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldDebugOverlayStats {
    pub boxes: usize,
    pub lines: usize,
}

pub fn draw_world_debug_overlay(
    frame: &mut Frame,
    runtime: &WorldRuntime,
    view_projection: Mat4,
    picked: Option<&WorldRayHit>,
    config: WorldDebugOverlayConfig,
) -> WorldDebugOverlayStats {
    let mut stats = WorldDebugOverlayStats::default();
    if config.show_colliders {
        for collider in runtime.world().colliders() {
            stats += draw_projected_aabb(
                frame,
                collider.bounds,
                view_projection,
                config.collider_color,
            );
        }
    }
    if config.show_entity_colliders {
        for entity in runtime.active_entities() {
            if let Some(bounds) = runtime.entity_collider_bounds(&entity.id) {
                stats += draw_projected_aabb(
                    frame,
                    bounds,
                    view_projection,
                    config.entity_collider_color,
                );
            }
        }
    }
    if config.show_triggers {
        for trigger in runtime.world().triggers() {
            stats +=
                draw_projected_aabb(frame, trigger.bounds, view_projection, config.trigger_color);
        }
    }
    if config.show_picked {
        if let Some(hit) = picked {
            stats += draw_projected_aabb(frame, hit.bounds, view_projection, config.picked_color);
        }
    }
    stats
}

fn draw_projected_aabb(
    frame: &mut Frame,
    bounds: Aabb,
    view_projection: Mat4,
    color: Color,
) -> WorldDebugOverlayStats {
    let corners = bounds.corners();
    let projected = corners.map(|corner| project_point(corner, view_projection, frame));
    let mut lines = 0;
    for (a, b) in AABB_EDGES {
        if let (Some(a), Some(b)) = (projected[a], projected[b]) {
            frame.line(a.0, a.1, b.0, b.1, color);
            lines += 1;
        }
    }
    WorldDebugOverlayStats {
        boxes: usize::from(lines > 0),
        lines,
    }
}

fn project_point(point: Vec3, view_projection: Mat4, frame: &Frame) -> Option<(i32, i32)> {
    let clip = view_projection.transform_point(point);
    if clip[3] <= 0.001 {
        return None;
    }
    let ndc_x = clip[0] / clip[3];
    let ndc_y = clip[1] / clip[3];
    let ndc_z = clip[2] / clip[3];
    if !(-1.2..=1.2).contains(&ndc_x)
        || !(-1.2..=1.2).contains(&ndc_y)
        || !(-1.0..=1.0).contains(&ndc_z)
    {
        return None;
    }
    let x = ((ndc_x * 0.5 + 0.5) * frame.width() as f32).round() as i32;
    let y = ((0.5 - ndc_y * 0.5) * frame.height() as f32).round() as i32;
    Some((x, y))
}

const AABB_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 3),
    (3, 2),
    (2, 0),
    (4, 5),
    (5, 7),
    (7, 6),
    (6, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

impl std::ops::AddAssign for WorldDebugOverlayStats {
    fn add_assign(&mut self, rhs: Self) {
        self.boxes += rhs.boxes;
        self.lines += rhs.lines;
    }
}
