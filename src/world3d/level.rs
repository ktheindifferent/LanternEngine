use std::fs::read_to_string;

use super::*;
use crate::{
    AssetRegistry, Color, Mesh, Scene3D, TerrainPatchConfig, Vertex, VisualAssetCatalog,
    VisualMaterialCatalog, VisualRenderConfig, build_terrain_patch, build_visual_instance,
};

#[derive(Clone, Debug, PartialEq)]
pub struct WorldLevel {
    pub terrain: Option<WorldTerrain>,
    pub static_geometry: Vec<WorldStaticGeometry>,
    pub static_visuals: Vec<WorldStaticVisual>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldTerrain {
    pub config: TerrainPatchConfig,
    pub height: WorldTerrainHeight,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorldTerrainHeight {
    Flat(f32),
    Wave {
        amplitude: f32,
        frequency_x: f32,
        frequency_z: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldStaticGeometry {
    pub id: String,
    pub kind: WorldStaticGeometryKind,
    pub transform: Transform3D,
    pub color: Color,
    pub collider: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldStaticVisual {
    pub id: String,
    pub visual: String,
    pub transform: Transform3D,
    pub collider: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldStaticGeometryKind {
    SolidBox,
}

impl Default for WorldLevel {
    fn default() -> Self {
        Self {
            terrain: Some(WorldTerrain {
                config: TerrainPatchConfig::square(-8, -8, 16, 0.5),
                height: WorldTerrainHeight::Wave {
                    amplitude: 0.12,
                    frequency_x: 0.45,
                    frequency_z: 0.35,
                },
                color: Color::rgb(80, 110, 72),
            }),
            static_geometry: Vec::new(),
            static_visuals: Vec::new(),
        }
    }
}

impl WorldLevel {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path)
            .map_err(|err| format!("failed to read level file '{path}': {err}"))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut level = Self {
            terrain: None,
            static_geometry: Vec::new(),
            static_visuals: Vec::new(),
        };
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            match parts.as_slice() {
                [
                    "terrain",
                    origin_x,
                    origin_z,
                    steps_x,
                    steps_z,
                    cell_size,
                    uv_scale,
                    "flat",
                    height,
                ] => {
                    level.terrain = Some(WorldTerrain {
                        config: terrain_config(
                            origin_x,
                            origin_z,
                            steps_x,
                            steps_z,
                            cell_size,
                            uv_scale,
                            line_number,
                        )?,
                        height: WorldTerrainHeight::Flat(parse_level_f32(
                            "terrain",
                            height,
                            line_number,
                        )?),
                        color: Color::rgb(80, 110, 72),
                    });
                }
                [
                    "terrain",
                    origin_x,
                    origin_z,
                    steps_x,
                    steps_z,
                    cell_size,
                    uv_scale,
                    "wave",
                    amplitude,
                    frequency_x,
                    frequency_z,
                ] => {
                    level.terrain = Some(WorldTerrain {
                        config: terrain_config(
                            origin_x,
                            origin_z,
                            steps_x,
                            steps_z,
                            cell_size,
                            uv_scale,
                            line_number,
                        )?,
                        height: WorldTerrainHeight::Wave {
                            amplitude: parse_level_f32("terrain", amplitude, line_number)?,
                            frequency_x: parse_level_f32("terrain", frequency_x, line_number)?,
                            frequency_z: parse_level_f32("terrain", frequency_z, line_number)?,
                        },
                        color: Color::rgb(80, 110, 72),
                    });
                }
                ["terrain_color", r, g, b] => {
                    let color = parse_level_color("terrain_color", r, g, b, line_number)?;
                    let terrain = level.terrain.get_or_insert(WorldTerrain {
                        color,
                        ..WorldLevel::default().terrain.unwrap()
                    });
                    terrain.color = color;
                }
                ["solid_box", id, px, py, pz, sx, sy, sz, r, g, b, collider] => {
                    level.static_geometry.push(WorldStaticGeometry {
                        id: (*id).to_string(),
                        kind: WorldStaticGeometryKind::SolidBox,
                        transform: Transform3D {
                            position: Vec3::new(
                                parse_level_f32("solid_box", px, line_number)?,
                                parse_level_f32("solid_box", py, line_number)?,
                                parse_level_f32("solid_box", pz, line_number)?,
                            ),
                            rotation: Vec3::ZERO,
                            scale: Vec3::new(
                                parse_level_f32("solid_box", sx, line_number)?,
                                parse_level_f32("solid_box", sy, line_number)?,
                                parse_level_f32("solid_box", sz, line_number)?,
                            ),
                        },
                        color: parse_level_color("solid_box", r, g, b, line_number)?,
                        collider: parse_level_bool("solid_box", collider, line_number)?,
                    });
                }
                [
                    "static_visual",
                    id,
                    visual,
                    px,
                    py,
                    pz,
                    rx,
                    ry,
                    rz,
                    sx,
                    sy,
                    sz,
                    collider,
                ] => {
                    level.static_visuals.push(WorldStaticVisual {
                        id: (*id).to_string(),
                        visual: (*visual).to_string(),
                        transform: Transform3D {
                            position: Vec3::new(
                                parse_level_f32("static_visual", px, line_number)?,
                                parse_level_f32("static_visual", py, line_number)?,
                                parse_level_f32("static_visual", pz, line_number)?,
                            ),
                            rotation: Vec3::new(
                                parse_level_f32("static_visual", rx, line_number)?,
                                parse_level_f32("static_visual", ry, line_number)?,
                                parse_level_f32("static_visual", rz, line_number)?,
                            ),
                            scale: Vec3::new(
                                parse_level_f32("static_visual", sx, line_number)?,
                                parse_level_f32("static_visual", sy, line_number)?,
                                parse_level_f32("static_visual", sz, line_number)?,
                            ),
                        },
                        collider: parse_level_bool("static_visual", collider, line_number)?,
                    });
                }
                _ => {
                    let record = parts.first().copied().unwrap_or("empty");
                    return Err(format!(
                        "level line {} has unknown or malformed '{}' record",
                        line_number + 1,
                        record
                    ));
                }
            }
        }
        level.validate()?;
        Ok(level)
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(terrain) = &self.terrain {
            if terrain.config.steps_x == 0 || terrain.config.steps_z == 0 {
                return Err("level terrain steps must be positive".to_string());
            }
            if terrain.config.cell_size <= 0.0 {
                return Err("level terrain cell size must be positive".to_string());
            }
        }
        for geometry in &self.static_geometry {
            if geometry.transform.scale.x <= 0.0
                || geometry.transform.scale.y <= 0.0
                || geometry.transform.scale.z <= 0.0
            {
                return Err(format!(
                    "level static geometry '{}' has non-positive scale",
                    geometry.id
                ));
            }
        }
        for visual in &self.static_visuals {
            if visual.transform.scale.x <= 0.0
                || visual.transform.scale.y <= 0.0
                || visual.transform.scale.z <= 0.0
            {
                return Err(format!(
                    "level static visual '{}' has non-positive scale",
                    visual.id
                ));
            }
        }
        Ok(())
    }

    pub fn validate_assets(
        &self,
        visuals: &VisualAssetCatalog,
        materials: &VisualMaterialCatalog,
        textures: &AssetRegistry,
    ) -> WorldDiagnostics {
        let mut diagnostics = WorldDiagnostics::default();
        for visual in &self.static_visuals {
            let Some(asset) = visuals.find(&visual.visual) else {
                diagnostics.errors.push(format!(
                    "level static visual '{}' references missing visual '{}'",
                    visual.id, visual.visual
                ));
                continue;
            };
            let material = materials.find(&asset.id);
            if material.is_none() {
                diagnostics.errors.push(format!(
                    "level static visual '{}' references visual '{}' without a material",
                    visual.id, asset.id
                ));
            }
            let texture_id = material
                .and_then(|material| material.texture.as_deref())
                .or(asset.texture.as_deref());
            if let Some(texture_id) = texture_id {
                if textures.texture(texture_id).is_none() {
                    diagnostics.errors.push(format!(
                        "level static visual '{}' references missing texture '{}'",
                        visual.id, texture_id
                    ));
                }
            }
            if let Some(material) = material {
                for (texture_role, texture_id) in [
                    ("normal map", material.normal_texture.as_deref()),
                    ("ORM map", material.orm_texture.as_deref()),
                    ("emissive map", material.emissive_texture.as_deref()),
                ] {
                    let Some(texture_id) = texture_id else {
                        continue;
                    };
                    if textures.texture(texture_id).is_none() {
                        diagnostics.errors.push(format!(
                            "level static visual '{}' references missing texture '{}' for {}",
                            visual.id, texture_id, texture_role
                        ));
                    }
                }
            }
        }
        diagnostics
    }

    pub fn build_terrain_mesh(&self) -> Option<Mesh> {
        self.terrain.as_ref().map(|terrain| terrain.build_mesh())
    }

    pub fn static_meshes(&self) -> Vec<WorldStaticMesh> {
        self.static_geometry
            .iter()
            .map(WorldStaticGeometry::build_mesh)
            .collect()
    }

    pub fn build_static_visual_scene<'a>(
        &'a self,
        visuals: &'a VisualAssetCatalog,
        materials: &VisualMaterialCatalog,
        textures: &'a AssetRegistry,
        config: VisualRenderConfig<'a>,
    ) -> Result<Scene3D<'a>, String> {
        let mut scene = Scene3D::new();
        for visual in &self.static_visuals {
            scene.add(visual.build_instance(visuals, materials, textures, config)?);
        }
        Ok(scene)
    }

    pub fn colliders(&self) -> Vec<WorldCollider> {
        self.static_geometry
            .iter()
            .filter(|geometry| geometry.collider)
            .map(WorldStaticGeometry::collider)
            .collect()
    }

    pub fn add_colliders_to_world(&self, world: &mut World3D) {
        for collider in self.colliders() {
            world.add_collider(collider);
        }
    }

    pub fn add_colliders_to_world_with_visuals(
        &self,
        world: &mut World3D,
        visuals: &VisualAssetCatalog,
    ) -> Result<(), String> {
        self.add_colliders_to_world(world);
        for collider in self.static_visual_colliders(visuals)? {
            world.add_collider(collider);
        }
        Ok(())
    }

    pub fn static_visual_colliders(
        &self,
        visuals: &VisualAssetCatalog,
    ) -> Result<Vec<WorldCollider>, String> {
        self.static_visuals
            .iter()
            .filter(|visual| visual.collider)
            .map(|visual| visual.collider(visuals))
            .collect()
    }
}

impl WorldTerrain {
    pub fn height_at(self, x: i32, z: i32) -> f32 {
        match self.height {
            WorldTerrainHeight::Flat(height) => height,
            WorldTerrainHeight::Wave {
                amplitude,
                frequency_x,
                frequency_z,
            } => ((x as f32 * frequency_x).sin() + (z as f32 * frequency_z).cos()) * amplitude,
        }
    }

    pub fn build_mesh(self) -> Mesh {
        build_terrain_patch(self.config, |x, z| self.height_at(x, z), |_, _| self.color)
    }
}

#[derive(Clone, Debug)]
pub struct WorldStaticMesh {
    pub id: String,
    pub mesh: Mesh,
    pub transform: Transform3D,
    pub color: Color,
}

impl WorldStaticGeometry {
    pub fn build_mesh(&self) -> WorldStaticMesh {
        let mesh = match self.kind {
            WorldStaticGeometryKind::SolidBox => unit_cube_mesh(self.color),
        };
        WorldStaticMesh {
            id: self.id.clone(),
            mesh,
            transform: self.transform,
            color: self.color,
        }
    }

    pub fn collider(&self) -> WorldCollider {
        WorldCollider {
            id: self.id.clone(),
            bounds: Aabb::new(
                self.transform.position - self.transform.scale * 0.5,
                self.transform.position + self.transform.scale * 0.5,
            ),
        }
    }
}

impl WorldStaticVisual {
    pub fn build_instance<'a>(
        &'a self,
        visuals: &'a VisualAssetCatalog,
        materials: &VisualMaterialCatalog,
        textures: &'a AssetRegistry,
        config: VisualRenderConfig<'a>,
    ) -> Result<MeshInstance<'a>, String> {
        let asset = visuals.find(&self.visual).ok_or_else(|| {
            format!(
                "level static visual '{}' references missing visual '{}'",
                self.id, self.visual
            )
        })?;
        build_visual_instance(asset, self.transform, materials, textures, config)
    }

    pub fn collider(&self, visuals: &VisualAssetCatalog) -> Result<WorldCollider, String> {
        let asset = visuals.find(&self.visual).ok_or_else(|| {
            format!(
                "level static visual '{}' references missing visual '{}'",
                self.id, self.visual
            )
        })?;
        Ok(collider_for_entity(
            &WorldEntity {
                id: self.id.clone(),
                visual: self.visual.clone(),
                transform: self.transform,
                tags: Vec::new(),
            },
            asset,
        ))
    }
}

fn unit_cube_mesh(color: Color) -> Mesh {
    let mut mesh = Mesh::cube(1.0, color);
    let vertices = mesh
        .vertices()
        .iter()
        .map(|vertex| Vertex::with_normal_uv(vertex.pos, vertex.normal, vertex.uv, color))
        .collect::<Vec<_>>();
    mesh = Mesh::new(vertices, mesh.indices().to_vec());
    mesh
}

fn terrain_config(
    origin_x: &str,
    origin_z: &str,
    steps_x: &str,
    steps_z: &str,
    cell_size: &str,
    uv_scale: &str,
    line_number: usize,
) -> Result<TerrainPatchConfig, String> {
    Ok(TerrainPatchConfig {
        origin_x: parse_level_i32("terrain", origin_x, line_number)?,
        origin_z: parse_level_i32("terrain", origin_z, line_number)?,
        steps_x: parse_level_usize("terrain", steps_x, line_number)?,
        steps_z: parse_level_usize("terrain", steps_z, line_number)?,
        cell_size: parse_level_f32("terrain", cell_size, line_number)?,
        uv_scale: parse_level_f32("terrain", uv_scale, line_number)?,
    })
}

fn parse_level_color(
    record: &str,
    r: &str,
    g: &str,
    b: &str,
    line_number: usize,
) -> Result<Color, String> {
    Ok(Color::rgb(
        parse_level_u8(record, r, line_number)?,
        parse_level_u8(record, g, line_number)?,
        parse_level_u8(record, b, line_number)?,
    ))
}

fn parse_level_i32(record: &str, value: &str, line_number: usize) -> Result<i32, String> {
    value.parse().map_err(|_| {
        format!(
            "level line {} '{record}' record has invalid integer",
            line_number + 1
        )
    })
}

fn parse_level_usize(record: &str, value: &str, line_number: usize) -> Result<usize, String> {
    value.parse().map_err(|_| {
        format!(
            "level line {} '{record}' record has invalid count",
            line_number + 1
        )
    })
}

fn parse_level_u8(record: &str, value: &str, line_number: usize) -> Result<u8, String> {
    value.parse().map_err(|_| {
        format!(
            "level line {} '{record}' record has invalid color",
            line_number + 1
        )
    })
}

fn parse_level_f32(record: &str, value: &str, line_number: usize) -> Result<f32, String> {
    value.parse().map_err(|_| {
        format!(
            "level line {} '{record}' record has invalid number",
            line_number + 1
        )
    })
}

fn parse_level_bool(record: &str, value: &str, line_number: usize) -> Result<bool, String> {
    match value {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!(
            "level line {} '{record}' record has invalid boolean",
            line_number + 1
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{WorldLevel, WorldTerrainHeight};
    use crate::{
        AssetRegistry, Color, Vec3, VisualAssetCatalog, VisualManifest, VisualMaterialCatalog,
        VisualRenderConfig,
    };

    #[test]
    fn level_manifest_parses_terrain_and_static_geometry() {
        let level = WorldLevel::parse(
            "\
terrain -8 -8 16 16 0.5 0.08 wave 0.12 0.45 0.35
terrain_color 80 110 72
solid_box back_wall 0 1.2 -4.1 8 2.4 0.2 85 95 100 true
static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true
",
        )
        .unwrap();

        let terrain = level.terrain.unwrap();
        assert_eq!(terrain.config.origin_x, -8);
        assert_eq!(terrain.config.steps_z, 16);
        assert_eq!(terrain.color, Color::rgb(80, 110, 72));
        assert_eq!(
            terrain.height,
            WorldTerrainHeight::Wave {
                amplitude: 0.12,
                frequency_x: 0.45,
                frequency_z: 0.35,
            }
        );
        assert_eq!(level.static_geometry.len(), 1);
        assert_eq!(level.static_visuals.len(), 1);
    }

    #[test]
    fn level_builds_meshes_and_colliders() {
        let level = WorldLevel::parse(
            "\
terrain 0 0 2 2 1 0.1 flat 0
solid_box wall 0 1 -2 4 2 0.25 90 100 110 true
",
        )
        .unwrap();

        assert!(level.build_terrain_mesh().is_some());
        assert_eq!(level.static_meshes().len(), 1);
        let collider = level.colliders().pop().unwrap();
        assert_eq!(collider.id, "wall");
        assert_eq!(collider.bounds.min, Vec3::new(-2.0, 0.0, -2.125));
        assert_eq!(collider.bounds.max, Vec3::new(2.0, 2.0, -1.875));
    }

    #[test]
    fn level_manifest_validates_static_scale() {
        let err = WorldLevel::parse("solid_box wall 0 0 0 0 1 1 1 2 3 true\n").unwrap_err();
        assert!(err.contains("non-positive scale"));
    }

    #[test]
    fn level_builds_static_visual_scene_and_colliders() {
        let level =
            WorldLevel::parse("static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true\n").unwrap();
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("floor_tile cube floor_tex 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("floor_tex", crate::TextureAsset::solid(1, 1, Color::WHITE));
        let materials =
            VisualMaterialCatalog::parse("floor_tile floor_tex 255 255 255 0.24 0 0 0 0 0\n")
                .unwrap();

        let scene = level
            .build_static_visual_scene(
                &visuals,
                &materials,
                &textures,
                VisualRenderConfig::default(),
            )
            .unwrap();
        let collider = level
            .static_visual_colliders(&visuals)
            .unwrap()
            .pop()
            .unwrap();

        assert_eq!(scene.instances().len(), 1);
        assert_eq!(collider.id, "floor");
        assert_eq!(collider.bounds.min, Vec3::new(-2.0, -0.1, -2.0));
        assert_eq!(collider.bounds.max, Vec3::new(2.0, 0.1, 2.0));
    }

    #[test]
    fn level_validates_static_visual_assets() {
        let level =
            WorldLevel::parse("static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true\n").unwrap();
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("floor_tile cube floor_tex 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let materials =
            VisualMaterialCatalog::parse("floor_tile missing_tex 255 255 255 0.24 0 0 0 0 0\n")
                .unwrap();
        let textures = AssetRegistry::default();

        let diagnostics = level.validate_assets(&visuals, &materials, &textures);

        assert!(!diagnostics.is_ok());
        assert!(diagnostics.errors[0].contains("missing texture"));
    }

    #[test]
    fn level_validates_static_visual_pbr_texture_dependencies() {
        let level =
            WorldLevel::parse("static_visual floor floor_tile 0 0 0 0 0 0 4 0.2 4 true\n").unwrap();
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse("floor_tile cube floor_tex 255 255 255 1 1 1\n").unwrap(),
            "",
        )
        .unwrap();
        let materials = VisualMaterialCatalog::parse(
            "floor_tile floor_tex 255 255 255 0.24 0 0 0 0 0 1 0.7 1 normal_tex orm_tex emissive_tex 0 1 1\n",
        )
        .unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("floor_tex", crate::TextureAsset::solid(1, 1, Color::WHITE));

        let diagnostics = level.validate_assets(&visuals, &materials, &textures);

        assert_eq!(diagnostics.errors.len(), 3);
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("normal map"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("ORM map"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("emissive map"))
        );
    }

    #[test]
    fn level_static_visual_reports_missing_visual() {
        let level =
            WorldLevel::parse("static_visual floor missing 0 0 0 0 0 0 4 0.2 4 true\n").unwrap();
        let err = level
            .static_visual_colliders(&VisualAssetCatalog::default())
            .unwrap_err();

        assert!(err.contains("missing visual"));
    }
}
