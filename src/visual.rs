use std::collections::{HashMap, HashSet};
use std::fs::read_to_string;
use std::path::{Path, PathBuf};

use crate::{
    Aabb, AssetRegistry, Color, DirectionalLight, Fog, Frame, HemisphereLight, Material, Mesh,
    MeshBatch, MeshInstance, PointLight, TextureFilter, Transform3D, Vec2, Vec3, Vertex,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneAtmosphere {
    pub sky_top: Color,
    pub sky_horizon: Color,
    pub ground_horizon: Color,
    pub ground_near: Color,
    pub fog: Fog,
}

impl Default for SceneAtmosphere {
    fn default() -> Self {
        Self {
            sky_top: Color::rgb(60, 85, 135),
            sky_horizon: Color::rgb(150, 175, 195),
            ground_horizon: Color::rgb(82, 105, 84),
            ground_near: Color::rgb(42, 58, 46),
            fog: Fog {
                color: Color::rgb(125, 145, 150),
                start: 5.0,
                end: 18.0,
            },
        }
    }
}

impl SceneAtmosphere {
    pub fn draw_background(self, frame: &mut Frame) {
        let height = frame.height().max(1) as i32;
        for y in 0..height {
            let t = y as f32 / height as f32;
            let color = if t < 0.5 {
                self.sky_top.mix(self.sky_horizon, t * 2.0)
            } else {
                self.ground_horizon.mix(self.ground_near, (t - 0.5) * 2.0)
            };
            frame.rect(0, y, frame.width() as i32, 1, color);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisualMaterialEntry {
    pub id: String,
    pub mesh: String,
    pub texture: Option<String>,
    pub albedo: Color,
    pub scale: Vec3,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualManifest {
    entries: Vec<VisualMaterialEntry>,
}

impl VisualManifest {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path).map_err(|err| err.to_string())?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            if parts.len() != 9 && parts.len() != 10 {
                return Err(format!(
                    "visual manifest line {} has wrong field count",
                    line_number + 1
                ));
            }
            let texture = if parts[2] == "-" {
                None
            } else {
                Some(parts[2].to_string())
            };
            entries.push(VisualMaterialEntry {
                id: parts[0].to_string(),
                mesh: parts[1].to_string(),
                texture,
                albedo: Color::rgb(
                    parse_u8(parts[3], line_number)?,
                    parse_u8(parts[4], line_number)?,
                    parse_u8(parts[5], line_number)?,
                ),
                scale: Vec3::new(
                    parse_f32(parts[6], line_number)?,
                    parse_f32(parts[7], line_number)?,
                    parse_f32(parts[8], line_number)?,
                ),
            });
        }
        Ok(Self { entries })
    }

    pub fn entries(&self) -> &[VisualMaterialEntry] {
        &self.entries
    }

    pub fn find(&self, id: &str) -> Option<&VisualMaterialEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }
}

#[derive(Clone, Debug)]
pub struct VisualAsset {
    pub id: String,
    pub mesh: Mesh,
    pub bounds: Aabb,
    pub texture: Option<String>,
    pub albedo: Color,
    pub scale: Vec3,
}

impl VisualAsset {
    pub fn from_entry(
        entry: &VisualMaterialEntry,
        base_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let mesh = load_visual_mesh(&entry.mesh, entry.albedo, base_dir)?;
        let bounds = mesh.bounds();
        Ok(Self {
            id: entry.id.clone(),
            mesh,
            bounds,
            texture: entry.texture.clone(),
            albedo: entry.albedo,
            scale: entry.scale,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct VisualAssetCatalog {
    assets: Vec<VisualAsset>,
    index_by_id: HashMap<String, usize>,
}

impl VisualAssetCatalog {
    pub fn load(path: &str) -> Result<Self, String> {
        let manifest = VisualManifest::load(path)?;
        let base_dir = Path::new(path).parent().unwrap_or_else(|| Path::new(""));
        Self::from_manifest(&manifest, base_dir)
    }

    pub fn from_manifest(
        manifest: &VisualManifest,
        base_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let base_dir = base_dir.as_ref();
        let mut assets = Vec::with_capacity(manifest.entries().len());
        let mut index_by_id = HashMap::with_capacity(manifest.entries().len());
        for entry in manifest.entries() {
            let asset = VisualAsset::from_entry(entry, base_dir)?;
            index_by_id.insert(asset.id.clone(), assets.len());
            assets.push(asset);
        }
        Ok(Self {
            assets,
            index_by_id,
        })
    }

    pub fn assets(&self) -> &[VisualAsset] {
        &self.assets
    }

    pub fn find(&self, id: &str) -> Option<&VisualAsset> {
        self.index_by_id
            .get(id)
            .and_then(|&index| self.assets.get(index))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisualCatalogDiagnostics {
    pub errors: Vec<String>,
}

impl VisualCatalogDiagnostics {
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

#[derive(Clone, Debug, PartialEq)]
pub struct VisualMaterialDef {
    pub id: String,
    pub texture: Option<String>,
    pub albedo: Color,
    pub ambient: f32,
    pub emissive: Color,
    pub emissive_intensity: f32,
    pub alpha_cutoff: f32,
    pub opacity: f32,
    pub specular: f32,
    pub roughness: f32,
}

impl Default for VisualMaterialDef {
    fn default() -> Self {
        Self {
            id: String::new(),
            texture: None,
            albedo: Color::WHITE,
            ambient: 0.24,
            emissive: Color::BLACK,
            emissive_intensity: 0.0,
            alpha_cutoff: 0.0,
            opacity: 1.0,
            specular: 0.0,
            roughness: 0.75,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualMaterialCatalog {
    materials: Vec<VisualMaterialDef>,
    index_by_id: HashMap<String, usize>,
}

impl VisualMaterialCatalog {
    pub fn load(path: &str) -> Result<Self, String> {
        let text = read_to_string(path).map_err(|err| err.to_string())?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut materials = Vec::new();
        let mut index_by_id = HashMap::new();
        for (line_number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split_whitespace().collect();
            if parts.len() != 11 && parts.len() != 13 && parts.len() != 14 {
                return Err(format!(
                    "material manifest line {} has wrong field count (expected 11, 13, or 14)",
                    line_number + 1
                ));
            }
            let material = VisualMaterialDef {
                id: parts[0].to_string(),
                texture: (parts[1] != "-").then(|| parts[1].to_string()),
                albedo: Color::rgb(
                    parse_u8(parts[2], line_number)?,
                    parse_u8(parts[3], line_number)?,
                    parse_u8(parts[4], line_number)?,
                ),
                ambient: parse_f32(parts[5], line_number)?,
                emissive: Color::rgb(
                    parse_u8(parts[6], line_number)?,
                    parse_u8(parts[7], line_number)?,
                    parse_u8(parts[8], line_number)?,
                ),
                emissive_intensity: parse_f32(parts[9], line_number)?,
                alpha_cutoff: parse_f32(parts[10], line_number)?,
                specular: if parts.len() >= 13 {
                    parse_f32(parts[11], line_number)?
                } else {
                    0.0
                },
                roughness: if parts.len() >= 13 {
                    parse_f32(parts[12], line_number)?
                } else {
                    0.75
                },
                opacity: if parts.len() == 14 {
                    parse_f32(parts[13], line_number)?
                } else {
                    1.0
                },
            };
            index_by_id.insert(material.id.clone(), materials.len());
            materials.push(material);
        }
        Ok(Self {
            materials,
            index_by_id,
        })
    }

    pub fn materials(&self) -> &[VisualMaterialDef] {
        &self.materials
    }

    pub fn find(&self, id: &str) -> Option<&VisualMaterialDef> {
        self.index_by_id
            .get(id)
            .and_then(|&index| self.materials.get(index))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VisualRenderConfig<'a> {
    pub texture_filter: TextureFilter,
    pub light: DirectionalLight,
    pub point_light: Option<PointLight>,
    pub point_lights: &'a [PointLight],
    pub fog: Option<Fog>,
    pub ambient_light: Option<HemisphereLight>,
}

impl Default for VisualRenderConfig<'_> {
    fn default() -> Self {
        Self {
            texture_filter: TextureFilter::Nearest,
            light: DirectionalLight::default(),
            point_light: None,
            point_lights: &[],
            fog: None,
            ambient_light: None,
        }
    }
}

pub fn build_visual_material<'a>(
    asset: &VisualAsset,
    materials: &VisualMaterialCatalog,
    textures: &'a AssetRegistry,
    config: VisualRenderConfig<'a>,
) -> Result<Material<'a>, String> {
    let material = materials.find(&asset.id);
    let texture_id = material
        .and_then(|material| material.texture.as_deref())
        .or(asset.texture.as_deref());
    let texture = texture_id
        .map(|id| {
            textures
                .texture(id)
                .ok_or_else(|| format!("visual '{}' references missing texture '{}'", asset.id, id))
        })
        .transpose()?;

    Ok(Material {
        albedo: material.map_or(asset.albedo, |material| material.albedo),
        texture,
        texture_filter: config.texture_filter,
        ambient: material.map_or(Material::default().ambient, |material| material.ambient),
        emissive: material.map_or(Material::default().emissive, |material| material.emissive),
        emissive_intensity: material.map_or(Material::default().emissive_intensity, |material| {
            material.emissive_intensity
        }),
        alpha_cutoff: material.map_or(Material::default().alpha_cutoff, |material| {
            material.alpha_cutoff
        }),
        opacity: material.map_or(Material::default().opacity, |material| material.opacity),
        specular: material.map_or(Material::default().specular, |material| material.specular),
        roughness: material.map_or(Material::default().roughness, |material| material.roughness),
        ambient_light: config.ambient_light,
        light: config.light,
        point_light: config.point_light,
        point_lights: config.point_lights,
        fog: config.fog,
    })
}

pub fn build_visual_instance<'a>(
    asset: &'a VisualAsset,
    transform: Transform3D,
    materials: &VisualMaterialCatalog,
    textures: &'a AssetRegistry,
    config: VisualRenderConfig<'a>,
) -> Result<MeshInstance<'a>, String> {
    let material = build_visual_material(asset, materials, textures, config)?;
    Ok(MeshInstance::new(
        &asset.mesh,
        scaled_visual_transform(asset, transform),
        material,
    ))
}

pub fn build_visual_batch<'a>(
    asset: &'a VisualAsset,
    transforms: impl IntoIterator<Item = Transform3D>,
    materials: &VisualMaterialCatalog,
    textures: &'a AssetRegistry,
    config: VisualRenderConfig<'a>,
) -> Result<MeshBatch<'a>, String> {
    let material = build_visual_material(asset, materials, textures, config)?;
    let mut batch = MeshBatch::new(&asset.mesh, material);
    for transform in transforms {
        batch.push(scaled_visual_transform(asset, transform).matrix());
    }
    Ok(batch)
}

pub fn validate_visual_catalogs(
    visuals: &VisualManifest,
    materials: &VisualMaterialCatalog,
    texture_ids: &[&str],
) -> VisualCatalogDiagnostics {
    let mut diagnostics = VisualCatalogDiagnostics::default();
    let mut visual_ids = HashSet::new();
    let mut material_ids = HashSet::new();
    let texture_ids: HashSet<_> = texture_ids.iter().copied().collect();

    for visual in visuals.entries() {
        if !visual_ids.insert(visual.id.as_str()) {
            diagnostics
                .errors
                .push(format!("duplicate visual id '{}'", visual.id));
        }
        if visual.scale.x <= 0.0 || visual.scale.y <= 0.0 || visual.scale.z <= 0.0 {
            diagnostics
                .errors
                .push(format!("visual '{}' has non-positive scale", visual.id));
        }
        if let Some(texture) = visual.texture.as_deref() {
            if !texture_ids.contains(texture) {
                diagnostics.errors.push(format!(
                    "visual '{}' references missing texture '{}'",
                    visual.id, texture
                ));
            }
        }
        if materials.find(&visual.id).is_none() {
            diagnostics
                .errors
                .push(format!("visual '{}' has no material definition", visual.id));
        }
    }

    for material in materials.materials() {
        if !material_ids.insert(material.id.as_str()) {
            diagnostics
                .errors
                .push(format!("duplicate material id '{}'", material.id));
        }
        if let Some(texture) = material.texture.as_deref() {
            if !texture_ids.contains(texture) {
                diagnostics.errors.push(format!(
                    "material '{}' references missing texture '{}'",
                    material.id, texture
                ));
            }
        }
        if material.ambient < 0.0 {
            diagnostics
                .errors
                .push(format!("material '{}' has negative ambient", material.id));
        }
        if material.emissive_intensity < 0.0 {
            diagnostics.errors.push(format!(
                "material '{}' has negative emissive intensity",
                material.id
            ));
        }
        if !(0.0..=1.0).contains(&material.alpha_cutoff) {
            diagnostics.errors.push(format!(
                "material '{}' has alpha cutoff outside 0..1",
                material.id
            ));
        }
        if !(0.0..=1.0).contains(&material.opacity) {
            diagnostics.errors.push(format!(
                "material '{}' has opacity outside 0..1",
                material.id
            ));
        }
        if !(0.0..=1.0).contains(&material.specular) {
            diagnostics.errors.push(format!(
                "material '{}' has specular outside 0..1",
                material.id
            ));
        }
        if !(0.0..=1.0).contains(&material.roughness) {
            diagnostics.errors.push(format!(
                "material '{}' has roughness outside 0..1",
                material.id
            ));
        }
    }

    diagnostics
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainPatchConfig {
    pub origin_x: i32,
    pub origin_z: i32,
    pub steps_x: usize,
    pub steps_z: usize,
    pub cell_size: f32,
    pub uv_scale: f32,
}

impl TerrainPatchConfig {
    pub fn square(origin_x: i32, origin_z: i32, steps: usize, cell_size: f32) -> Self {
        Self {
            origin_x,
            origin_z,
            steps_x: steps,
            steps_z: steps,
            cell_size,
            uv_scale: 0.08,
        }
    }
}

pub fn build_terrain_patch(
    config: TerrainPatchConfig,
    mut height_at: impl FnMut(i32, i32) -> f32,
    mut color_at: impl FnMut(i32, i32) -> Color,
) -> Mesh {
    let width = config.steps_x.max(1);
    let depth = config.steps_z.max(1);
    let mut vertices = Vec::with_capacity((width + 1) * (depth + 1));
    for z in 0..=depth {
        for x in 0..=width {
            let world_x = config.origin_x + x as i32;
            let world_z = config.origin_z + z as i32;
            let px = world_x as f32 * config.cell_size;
            let pz = world_z as f32 * config.cell_size;
            vertices.push(Vertex::with_normal_uv(
                Vec3::new(px, height_at(world_x, world_z), pz),
                Vec3::Y,
                Vec2::new(px * config.uv_scale, pz * config.uv_scale),
                color_at(world_x, world_z),
            ));
        }
    }

    let mut indices = Vec::with_capacity(width * depth * 6);
    for z in 0..depth {
        for x in 0..width {
            let a = z * (width + 1) + x;
            let b = a + 1;
            let c = a + width + 1;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let mut mesh = Mesh::new(vertices, indices);
    mesh.recalculate_normals();
    mesh
}

fn scaled_visual_transform(asset: &VisualAsset, mut transform: Transform3D) -> Transform3D {
    transform.scale = Vec3::new(
        transform.scale.x * asset.scale.x,
        transform.scale.y * asset.scale.y,
        transform.scale.z * asset.scale.z,
    );
    transform
}

fn load_visual_mesh(mesh: &str, color: Color, base_dir: impl AsRef<Path>) -> Result<Mesh, String> {
    match mesh {
        "cube" => Ok(Mesh::cube(1.0, color)),
        "beveled_cube" | "beveled_box" => Ok(Mesh::beveled_cube(1.0, 0.08, color)),
        "plane" => Ok(Mesh::plane(1.0, color)),
        "cone" => Ok(Mesh::cone(8, 0.5, 1.0, color)),
        "tapered_cylinder" | "trunk" | "post" => {
            Ok(Mesh::tapered_cylinder(8, 0.5, 0.32, 1.0, color))
        }
        "upright_quad" | "billboard" => Ok(Mesh::upright_quad(1.0, 1.0, color)),
        "crossed_quad" | "crossed_billboard" => Ok(Mesh::crossed_upright_quads(1.0, 1.0, color)),
        path => {
            let path = resolve_mesh_path(path, base_dir);
            Mesh::load_obj(
                path.to_str()
                    .ok_or_else(|| format!("mesh path '{}' is not valid utf-8", path.display()))?,
                color,
            )
        }
    }
}

fn resolve_mesh_path(path: &str, base_dir: impl AsRef<Path>) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.as_ref().join(path)
    }
}

fn parse_u8(value: &str, line_number: usize) -> Result<u8, String> {
    value
        .parse()
        .map_err(|_| format!("visual manifest line {} has invalid color", line_number + 1))
}

fn parse_f32(value: &str, line_number: usize) -> Result<f32, String> {
    value
        .parse()
        .map_err(|_| format!("visual manifest line {} has invalid scale", line_number + 1))
}

#[cfg(test)]
mod tests {
    use super::{
        TerrainPatchConfig, VisualAssetCatalog, VisualManifest, VisualMaterialCatalog,
        VisualRenderConfig, build_terrain_patch, build_visual_batch, build_visual_instance,
        build_visual_material, validate_visual_catalogs,
    };
    use crate::{AssetRegistry, Color, Mesh, TextureAsset, TextureFilter, Transform3D, Vec3};

    #[test]
    fn visual_manifest_parses_entries() {
        let manifest = VisualManifest::parse("wall cube old_stone 80 82 76 1 1.5 1\n").unwrap();
        let entry = manifest.find("wall").unwrap();

        assert_eq!(entry.mesh, "cube");
        assert_eq!(entry.texture.as_deref(), Some("old_stone"));
        assert_eq!(entry.albedo, Color::rgb(80, 82, 76));
        assert_eq!(entry.scale.y, 1.5);
    }

    #[test]
    fn visual_catalog_resolves_builtin_meshes() {
        let manifest =
            VisualManifest::parse("marker upright_quad trail_sign 146 116 71 0.58 0.5 1\n")
                .unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let marker = catalog.find("marker").unwrap();

        assert_eq!(marker.mesh.indices().len(), 6);
        assert_eq!(marker.texture.as_deref(), Some("trail_sign"));
        assert_eq!(marker.scale.x, 0.58);
    }

    #[test]
    fn visual_catalog_resolves_beveled_box_primitive() {
        let manifest = VisualManifest::parse("crate beveled_box - 80 82 76 1 1 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("crate").unwrap();

        assert!(asset.mesh.vertices().len() > Mesh::cube(1.0, Color::WHITE).vertices().len());
        assert_eq!(asset.bounds.min, Vec3::new(-0.5, -0.5, -0.5));
        assert_eq!(asset.bounds.max, Vec3::new(0.5, 0.5, 0.5));
    }

    #[test]
    fn visual_catalog_resolves_tapered_primitives() {
        let manifest =
            VisualManifest::parse("post tapered_cylinder cedar_bark 80 60 40 0.2 1.4 0.2\n")
                .unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let post = catalog.find("post").unwrap();

        assert!(post.mesh.indices().len() > 36);
        assert_eq!(post.scale.y, 1.4);
    }

    #[test]
    fn visual_catalog_resolves_cone_primitives() {
        let manifest =
            VisualManifest::parse("crown cone cedar_bark 42 88 45 1.2 1.6 1.2\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let crown = catalog.find("crown").unwrap();

        assert!(crown.mesh.bounds().max.y > 0.9);
        assert_eq!(crown.scale.x, 1.2);
    }

    #[test]
    fn visual_catalog_resolves_crossed_quad_primitives() {
        let manifest =
            VisualManifest::parse("grass crossed_quad cedar_bark 44 83 39 0.34 0.34 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let grass = catalog.find("grass").unwrap();

        assert_eq!(grass.mesh.vertices().len(), 8);
        assert_eq!(grass.mesh.indices().len(), 12);
    }

    #[test]
    fn material_catalog_parses_lighting_fields() {
        let catalog = VisualMaterialCatalog::parse(
            "lamp trail_sign 220 160 80 0.5 255 180 90 0.8 0.1 0.65 0.2 0.72\n",
        )
        .unwrap();
        let lamp = catalog.find("lamp").unwrap();

        assert_eq!(lamp.texture.as_deref(), Some("trail_sign"));
        assert_eq!(lamp.emissive, Color::rgb(255, 180, 90));
        assert_eq!(lamp.emissive_intensity, 0.8);
        assert_eq!(lamp.alpha_cutoff, 0.1);
        assert_eq!(lamp.specular, 0.65);
        assert_eq!(lamp.roughness, 0.2);
        assert_eq!(lamp.opacity, 0.72);
    }

    #[test]
    fn material_catalog_keeps_legacy_surface_defaults() {
        let catalog = VisualMaterialCatalog::parse("stone - 100 100 100 0.4 0 0 0 0 0\n").unwrap();
        let stone = catalog.find("stone").unwrap();

        assert_eq!(stone.specular, 0.0);
        assert_eq!(stone.roughness, 0.75);
        assert_eq!(stone.opacity, 1.0);
    }

    #[test]
    fn terrain_patch_builds_expected_grid() {
        let mesh = build_terrain_patch(
            TerrainPatchConfig::square(10, 20, 2, 1.0),
            |x, z| (x + z) as f32 * 0.01,
            |_, _| Color::rgb(50, 80, 50),
        );

        assert_eq!(mesh.vertices().len(), 9);
        assert_eq!(mesh.indices().len(), 24);
        assert!(mesh.bounds().max.y > mesh.bounds().min.y);
    }

    #[test]
    fn terrain_patch_recalculates_slope_normals() {
        let mesh = build_terrain_patch(
            TerrainPatchConfig::square(0, 0, 2, 1.0),
            |x, z| (x + z) as f32 * 0.2,
            |_, _| Color::rgb(50, 80, 50),
        );

        assert!(
            mesh.vertices()
                .iter()
                .any(|vertex| vertex.normal.dot(Vec3::Y) < 0.999)
        );
    }

    #[test]
    fn visual_material_builder_resolves_catalog_texture_and_lighting() {
        let manifest = VisualManifest::parse("lamp cube fallback_tex 80 82 76 1 1.5 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("lamp").unwrap();
        let materials =
            VisualMaterialCatalog::parse("lamp glow_tex 220 160 80 0.5 255 180 90 0.8 0.1\n")
                .unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("glow_tex", TextureAsset::solid(2, 2, Color::WHITE));

        let material = build_visual_material(
            asset,
            &materials,
            &textures,
            VisualRenderConfig {
                texture_filter: TextureFilter::Linear,
                ..VisualRenderConfig::default()
            },
        )
        .unwrap();

        assert_eq!(material.albedo, Color::rgb(220, 160, 80));
        assert_eq!(material.texture.unwrap().width, 2);
        assert_eq!(material.texture_filter, TextureFilter::Linear);
        assert_eq!(material.emissive, Color::rgb(255, 180, 90));
        assert_eq!(material.emissive_intensity, 0.8);
        assert_eq!(material.alpha_cutoff, 0.1);
        assert_eq!(material.opacity, 1.0);
        assert_eq!(material.specular, 0.0);
        assert_eq!(material.roughness, 0.75);
    }

    #[test]
    fn visual_material_builder_reports_missing_textures() {
        let manifest =
            VisualManifest::parse("grass crossed_quad grass_tex 44 83 39 1 1 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("grass").unwrap();
        let materials = VisualMaterialCatalog::parse("").unwrap();

        let err = match build_visual_material(
            asset,
            &materials,
            &AssetRegistry::default(),
            VisualRenderConfig::default(),
        ) {
            Ok(_) => panic!("missing texture should fail"),
            Err(err) => err,
        };

        assert!(err.contains("missing texture"));
    }

    #[test]
    fn visual_instance_and_batch_apply_asset_scale() {
        let manifest = VisualManifest::parse("post cube - 80 60 40 0.25 2 0.25\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("post").unwrap();
        let materials = VisualMaterialCatalog::parse("").unwrap();
        let textures = AssetRegistry::default();
        let transform = Transform3D {
            scale: Vec3::new(2.0, 3.0, 4.0),
            ..Transform3D::default()
        };

        let instance = build_visual_instance(
            asset,
            transform,
            &materials,
            &textures,
            VisualRenderConfig::default(),
        )
        .unwrap();
        let batch = build_visual_batch(
            asset,
            [transform],
            &materials,
            &textures,
            VisualRenderConfig::default(),
        )
        .unwrap();

        assert_eq!(instance.transform.scale, Vec3::new(0.5, 6.0, 1.0));
        assert_eq!(batch.transforms().len(), 1);
    }

    #[test]
    fn diagnostics_report_missing_materials_and_textures() {
        let visuals = VisualManifest::parse("marker cube missing_tex 80 80 80 1 1 1\n").unwrap();
        let materials = VisualMaterialCatalog::parse("").unwrap();
        let diagnostics = validate_visual_catalogs(&visuals, &materials, &["known_tex"]);

        assert!(!diagnostics.is_ok());
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("missing texture"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("no material"))
        );
    }
}
