use std::collections::{HashMap, HashSet};
use std::fs::read_to_string;
use std::path::{Path, PathBuf};

use crate::{
    Aabb, AssetRegistry, Color, DirectionalLight, Fog, Frame, GraphicsMaterial, GraphicsResources,
    HemisphereLight, Material, Mesh, MeshBatch, MeshInstance, PointLight, TextureFilter,
    TextureHandle, Transform3D, Vec2, Vec3, Vertex,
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
        // Keep authored albedo in the material channel. Baking the same tint
        // into every vertex makes the graphics path multiply it twice
        // (`material * vertex`), which is especially destructive once sRGB
        // colors are decoded for linear PBR lighting. Vertex colors remain
        // white here so callers can still supply deliberate per-vertex color
        // on meshes built outside the visual catalog.
        let mesh = load_visual_mesh(&entry.mesh, Color::WHITE, base_dir)?;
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

    /// Moves every mesh payload out while retaining catalog identity,
    /// calibration, and precomputed bounds.
    ///
    /// Native render registries commonly transfer geometry into their own
    /// revisioned resource store but still need the lightweight catalog for
    /// transform and window-surface metadata. Taking rather than cloning the
    /// meshes prevents those large CPU vertex/index arrays from remaining
    /// resident twice. The returned vector has the same order as
    /// [`Self::assets`]; each retained asset's `mesh` becomes empty.
    pub fn take_meshes(&mut self) -> Vec<Mesh> {
        self.assets
            .iter_mut()
            .map(|asset| std::mem::take(&mut asset.mesh))
            .collect()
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
    /// Optional sRGB base-color texture ID.
    pub texture: Option<String>,
    /// Optional linear tangent-space normal texture ID.
    pub normal_texture: Option<String>,
    /// Optional linear occlusion/roughness/metallic texture ID (R/G/B).
    pub orm_texture: Option<String>,
    /// Optional sRGB emissive texture ID.
    pub emissive_texture: Option<String>,
    pub albedo: Color,
    pub ambient: f32,
    pub emissive: Color,
    pub emissive_intensity: f32,
    pub alpha_cutoff: f32,
    pub opacity: f32,
    pub specular: f32,
    pub roughness: f32,
    pub metallic: f32,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
}

impl Default for VisualMaterialDef {
    fn default() -> Self {
        Self {
            id: String::new(),
            texture: None,
            normal_texture: None,
            orm_texture: None,
            emissive_texture: None,
            albedo: Color::WHITE,
            ambient: 0.24,
            emissive: Color::BLACK,
            emissive_intensity: 0.0,
            alpha_cutoff: 0.0,
            opacity: 1.0,
            specular: 0.0,
            roughness: 0.75,
            metallic: 0.0,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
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
            if parts.len() != 11 && !(13..=20).contains(&parts.len()) {
                return Err(format!(
                    "material manifest line {} has wrong field count (expected 11 or 13 through 20)",
                    line_number + 1
                ));
            }
            let material = VisualMaterialDef {
                id: parts[0].to_string(),
                texture: (parts[1] != "-").then(|| parts[1].to_string()),
                normal_texture: parts
                    .get(14)
                    .filter(|value| **value != "-")
                    .map(|value| (*value).to_string()),
                orm_texture: parts
                    .get(15)
                    .filter(|value| **value != "-")
                    .map(|value| (*value).to_string()),
                emissive_texture: parts
                    .get(16)
                    .filter(|value| **value != "-")
                    .map(|value| (*value).to_string()),
                albedo: Color::rgb(
                    parse_material_u8(parts[2], line_number)?,
                    parse_material_u8(parts[3], line_number)?,
                    parse_material_u8(parts[4], line_number)?,
                ),
                ambient: parse_material_f32(parts[5], line_number)?,
                emissive: Color::rgb(
                    parse_material_u8(parts[6], line_number)?,
                    parse_material_u8(parts[7], line_number)?,
                    parse_material_u8(parts[8], line_number)?,
                ),
                emissive_intensity: parse_material_f32(parts[9], line_number)?,
                alpha_cutoff: parse_material_f32(parts[10], line_number)?,
                specular: if parts.len() >= 13 {
                    parse_material_f32(parts[11], line_number)?
                } else {
                    0.0
                },
                roughness: if parts.len() >= 13 {
                    parse_material_f32(parts[12], line_number)?
                } else {
                    0.75
                },
                opacity: if parts.len() >= 14 {
                    parse_material_f32(parts[13], line_number)?
                } else {
                    1.0
                },
                metallic: if parts.len() >= 18 {
                    parse_material_f32(parts[17], line_number)?
                } else {
                    0.0
                },
                normal_scale: if parts.len() >= 19 {
                    parse_material_f32(parts[18], line_number)?
                } else {
                    1.0
                },
                occlusion_strength: if parts.len() >= 20 {
                    parse_material_f32(parts[19], line_number)?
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

/// Builds an owned, backend-neutral graphics material from visual catalogs.
///
/// Authored texture IDs are resolved by the caller so games can keep their own
/// stable name-to-handle index. Every returned handle is checked against
/// `resources`; an unresolved ID, stale handle, or handle from another
/// [`GraphicsResources`] registry is rejected before the material can enter a
/// scene packet. A material base-color texture overrides the visual asset's
/// fallback texture, matching [`build_visual_material`]. `texture_filter` is
/// applied to every populated graphics texture slot.
pub fn build_visual_graphics_material(
    asset: &VisualAsset,
    materials: &VisualMaterialCatalog,
    resources: &GraphicsResources,
    texture_filter: TextureFilter,
    mut resolve_texture: impl FnMut(&str) -> Option<TextureHandle>,
) -> Result<GraphicsMaterial, String> {
    let material = materials.find(&asset.id);
    if let Some(material) = material {
        validate_material_fields(material)?;
    }
    let base_texture = material
        .and_then(|material| material.texture.as_deref())
        .or(asset.texture.as_deref());
    let normal_texture = material.and_then(|material| material.normal_texture.as_deref());
    let orm_texture = material.and_then(|material| material.orm_texture.as_deref());
    let emissive_texture = material.and_then(|material| material.emissive_texture.as_deref());

    let texture = resolve_graphics_texture(
        &asset.id,
        "base-color",
        base_texture,
        resources,
        &mut resolve_texture,
    )?;
    let normal_texture = resolve_graphics_texture(
        &asset.id,
        "normal",
        normal_texture,
        resources,
        &mut resolve_texture,
    )?;
    let orm_texture = resolve_graphics_texture(
        &asset.id,
        "ORM",
        orm_texture,
        resources,
        &mut resolve_texture,
    )?;
    let emissive_texture = resolve_graphics_texture(
        &asset.id,
        "emissive",
        emissive_texture,
        resources,
        &mut resolve_texture,
    )?;
    let defaults = GraphicsMaterial::default();

    Ok(GraphicsMaterial {
        albedo: material.map_or(asset.albedo, |material| material.albedo),
        texture,
        normal_texture,
        orm_texture,
        emissive_texture,
        texture_filter,
        uv_scale: Vec2::new(1.0, 1.0),
        ambient: material.map_or(defaults.ambient, |material| material.ambient),
        emissive: material.map_or(defaults.emissive, |material| material.emissive),
        emissive_intensity: material.map_or(defaults.emissive_intensity, |material| {
            material.emissive_intensity
        }),
        alpha_cutoff: material.map_or(defaults.alpha_cutoff, |material| material.alpha_cutoff),
        opacity: material.map_or(defaults.opacity, |material| material.opacity),
        specular: material.map_or(defaults.specular, |material| material.specular),
        roughness: material.map_or(defaults.roughness, |material| material.roughness),
        metallic: material.map_or(defaults.metallic, |material| material.metallic),
        normal_scale: material.map_or(defaults.normal_scale, |material| material.normal_scale),
        occlusion_strength: material.map_or(defaults.occlusion_strength, |material| {
            material.occlusion_strength
        }),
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
        if !visual.scale.x.is_finite() || !visual.scale.y.is_finite() || !visual.scale.z.is_finite()
        {
            diagnostics
                .errors
                .push(format!("visual '{}' has non-finite scale", visual.id));
        } else if visual.scale.x <= 0.0 || visual.scale.y <= 0.0 || visual.scale.z <= 0.0 {
            diagnostics
                .errors
                .push(format!("visual '{}' has non-positive scale", visual.id));
        }
        if let Some(texture) = visual.texture.as_deref()
            && !texture_ids.contains(texture)
        {
            diagnostics.errors.push(format!(
                "visual '{}' references missing texture '{}'",
                visual.id, texture
            ));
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
        for (texture_role, texture) in material_texture_dependencies(material) {
            if !texture_ids.contains(texture) {
                diagnostics.errors.push(format!(
                    "material '{}' references missing texture '{}' for {}",
                    material.id, texture, texture_role
                ));
            }
        }
        diagnostics.errors.extend(material_field_errors(material));
    }

    diagnostics
}

fn resolve_graphics_texture(
    visual_id: &str,
    texture_role: &str,
    texture_id: Option<&str>,
    resources: &GraphicsResources,
    resolve_texture: &mut impl FnMut(&str) -> Option<TextureHandle>,
) -> Result<Option<TextureHandle>, String> {
    let Some(texture_id) = texture_id else {
        return Ok(None);
    };
    let texture = resolve_texture(texture_id).ok_or_else(|| {
        format!(
            "visual '{visual_id}' {texture_role} texture '{texture_id}' has no graphics binding"
        )
    })?;
    if resources.texture(texture).is_none() {
        return Err(format!(
            "visual '{visual_id}' {texture_role} texture '{texture_id}' resolved to invalid {texture}"
        ));
    }
    Ok(Some(texture))
}

fn material_texture_dependencies(
    material: &VisualMaterialDef,
) -> impl Iterator<Item = (&'static str, &str)> {
    [
        ("base-color map", material.texture.as_deref()),
        ("normal map", material.normal_texture.as_deref()),
        ("ORM map", material.orm_texture.as_deref()),
        ("emissive map", material.emissive_texture.as_deref()),
    ]
    .into_iter()
    .filter_map(|(role, texture)| texture.map(|texture| (role, texture)))
}

fn validate_material_fields(material: &VisualMaterialDef) -> Result<(), String> {
    let errors = material_field_errors(material);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn material_field_errors(material: &VisualMaterialDef) -> Vec<String> {
    let mut errors = Vec::new();
    for (field, value, maximum) in [
        ("ambient", material.ambient, None),
        ("emissive intensity", material.emissive_intensity, None),
        ("alpha cutoff", material.alpha_cutoff, Some(1.0)),
        ("opacity", material.opacity, Some(1.0)),
        ("specular", material.specular, Some(1.0)),
        ("roughness", material.roughness, Some(1.0)),
        ("metallic", material.metallic, Some(1.0)),
        ("normal scale", material.normal_scale, None),
        ("occlusion strength", material.occlusion_strength, Some(1.0)),
    ] {
        if !value.is_finite() {
            errors.push(format!("material '{}' has non-finite {field}", material.id));
        } else if let Some(maximum) = maximum.filter(|maximum| !(0.0..=*maximum).contains(&value)) {
            errors.push(format!(
                "material '{}' has {field} outside 0..{}",
                material.id, maximum
            ));
        } else if maximum.is_none() && value < 0.0 {
            errors.push(format!("material '{}' has negative {field}", material.id));
        }
    }
    errors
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
            .map_err(|error| format!("failed to load visual mesh '{}': {error}", path.display()))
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

fn parse_material_u8(value: &str, line_number: usize) -> Result<u8, String> {
    value.parse().map_err(|_| {
        format!(
            "material manifest line {} has invalid color",
            line_number + 1
        )
    })
}

fn parse_material_f32(value: &str, line_number: usize) -> Result<f32, String> {
    value.parse().map_err(|_| {
        format!(
            "material manifest line {} has invalid number",
            line_number + 1
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{
        TerrainPatchConfig, VisualAssetCatalog, VisualManifest, VisualMaterialCatalog,
        VisualRenderConfig, build_terrain_patch, build_visual_batch,
        build_visual_graphics_material, build_visual_instance, build_visual_material,
        validate_visual_catalogs,
    };
    use crate::{
        AssetRegistry, Color, GraphicsResources, Mesh, TextureAsset, TextureFilter, Transform3D,
        Vec3,
    };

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
        assert_eq!(marker.albedo, Color::rgb(146, 116, 71));
        assert!(
            marker
                .mesh
                .vertices()
                .iter()
                .all(|vertex| vertex.color == Color::WHITE),
            "catalog albedo must not be baked into vertices and multiplied twice"
        );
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
        assert_eq!(lamp.normal_texture, None);
        assert_eq!(lamp.orm_texture, None);
        assert_eq!(lamp.emissive_texture, None);
        assert_eq!(lamp.metallic, 0.0);
        assert_eq!(lamp.normal_scale, 1.0);
        assert_eq!(lamp.occlusion_strength, 1.0);
    }

    #[test]
    fn material_catalog_parses_complete_pbr_surface() {
        let catalog = VisualMaterialCatalog::parse(
            "clinic_wall wall_color 214 220 205 0.18 24 18 12 0.04 0.2 1 0.84 1 wall_normal wall_orm wall_emissive 0.08 1.35 0.72\n",
        )
        .unwrap();
        let wall = catalog.find("clinic_wall").unwrap();

        assert_eq!(wall.normal_texture.as_deref(), Some("wall_normal"));
        assert_eq!(wall.orm_texture.as_deref(), Some("wall_orm"));
        assert_eq!(wall.emissive_texture.as_deref(), Some("wall_emissive"));
        assert_eq!(wall.metallic, 0.08);
        assert_eq!(wall.normal_scale, 1.35);
        assert_eq!(wall.occlusion_strength, 0.72);
    }

    #[test]
    fn material_catalog_accepts_each_backward_compatible_record_length() {
        let complete = "surface base 255 255 255 0.2 0 0 0 0 0 1 0.7 1 normal orm emit 0.1 1.2 0.8";
        let fields: Vec<_> = complete.split_whitespace().collect();

        for field_count in [11, 13, 14, 15, 16, 17, 18, 19, 20] {
            let record = fields[..field_count].join(" ");
            assert!(
                VisualMaterialCatalog::parse(&record).is_ok(),
                "{field_count}-field material record should parse"
            );
        }

        assert!(VisualMaterialCatalog::parse(&fields[..12].join(" ")).is_err());
        assert!(VisualMaterialCatalog::parse(&format!("{} extra", fields.join(" "))).is_err());
    }

    #[test]
    fn material_catalog_keeps_legacy_surface_defaults() {
        let catalog = VisualMaterialCatalog::parse("stone - 100 100 100 0.4 0 0 0 0 0\n").unwrap();
        let stone = catalog.find("stone").unwrap();

        assert_eq!(stone.specular, 0.0);
        assert_eq!(stone.roughness, 0.75);
        assert_eq!(stone.opacity, 1.0);
        assert_eq!(stone.metallic, 0.0);
        assert_eq!(stone.normal_scale, 1.0);
        assert_eq!(stone.occlusion_strength, 1.0);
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
    fn software_visual_material_builder_ignores_native_only_pbr_maps() {
        let manifest = VisualManifest::parse("wall cube fallback 80 82 76 1 1 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("wall").unwrap();
        let materials = VisualMaterialCatalog::parse(
            "wall base 220 210 190 0.18 40 25 16 0.12 0.3 1 0.64 0.92 missing_normal missing_orm missing_emit 0.06 1.4 0.75\n",
        )
        .unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture("base", TextureAsset::solid(1, 1, Color::WHITE));

        let material =
            build_visual_material(asset, &materials, &textures, VisualRenderConfig::default())
                .unwrap();

        assert_eq!(material.texture.unwrap().width, 1);
        assert_eq!(material.albedo, Color::rgb(220, 210, 190));
        assert_eq!(material.specular, 1.0);
        assert_eq!(material.roughness, 0.64);
        assert_eq!(material.opacity, 0.92);
    }

    #[test]
    fn visual_graphics_material_builder_resolves_all_pbr_textures() {
        let manifest = VisualManifest::parse("wall cube fallback 80 82 76 1 1 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("wall").unwrap();
        let materials = VisualMaterialCatalog::parse(
            "wall base 220 210 190 0.18 40 25 16 0.12 0.3 1 0.64 0.92 normal orm emit 0.06 1.4 0.75\n",
        )
        .unwrap();
        let mut resources = GraphicsResources::new();
        let base = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let normal = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::rgb(128, 128, 255)))
            .unwrap();
        let orm = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::rgb(255, 180, 12)))
            .unwrap();
        let emit = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::rgb(200, 120, 80)))
            .unwrap();

        let material = build_visual_graphics_material(
            asset,
            &materials,
            &resources,
            TextureFilter::Nearest,
            |id| match id {
                "base" => Some(base),
                "normal" => Some(normal),
                "orm" => Some(orm),
                "emit" => Some(emit),
                _ => None,
            },
        )
        .unwrap();

        assert_eq!(material.texture, Some(base));
        assert_eq!(material.normal_texture, Some(normal));
        assert_eq!(material.orm_texture, Some(orm));
        assert_eq!(material.emissive_texture, Some(emit));
        assert_eq!(material.texture_filter, TextureFilter::Nearest);
        assert_eq!(material.albedo, Color::rgb(220, 210, 190));
        assert_eq!(material.roughness, 0.64);
        assert_eq!(material.metallic, 0.06);
        assert_eq!(material.normal_scale, 1.4);
        assert_eq!(material.occlusion_strength, 0.75);
        assert!(resources.insert_material(material).is_ok());
    }

    #[test]
    fn visual_graphics_material_builder_rejects_unresolved_and_foreign_handles() {
        let manifest = VisualManifest::parse("wall cube base 80 82 76 1 1 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("wall").unwrap();
        let materials = VisualMaterialCatalog::parse("").unwrap();
        let mut resources = GraphicsResources::new();

        let unresolved = build_visual_graphics_material(
            asset,
            &materials,
            &resources,
            TextureFilter::Linear,
            |_| None,
        )
        .unwrap_err();
        assert!(unresolved.contains("has no graphics binding"));

        let stale = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        resources.remove_texture(stale).unwrap();
        let invalid = build_visual_graphics_material(
            asset,
            &materials,
            &resources,
            TextureFilter::Linear,
            |_| Some(stale),
        )
        .unwrap_err();
        assert!(invalid.contains("resolved to invalid texture"));

        let mut foreign_resources = GraphicsResources::new();
        let foreign = foreign_resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let invalid = build_visual_graphics_material(
            asset,
            &materials,
            &resources,
            TextureFilter::Linear,
            |_| Some(foreign),
        )
        .unwrap_err();
        assert!(invalid.contains("resolved to invalid texture"));
    }

    #[test]
    fn visual_graphics_material_builder_rejects_invalid_authored_scalars() {
        let manifest = VisualManifest::parse("wall cube - 80 82 76 1 1 1\n").unwrap();
        let catalog = VisualAssetCatalog::from_manifest(&manifest, "").unwrap();
        let asset = catalog.find("wall").unwrap();
        let materials = VisualMaterialCatalog::parse(
            "wall - 255 255 255 0.2 0 0 0 0 0 1 0.7 1 - - - 1.2 1 1\n",
        )
        .unwrap();

        let error = build_visual_graphics_material(
            asset,
            &materials,
            &GraphicsResources::new(),
            TextureFilter::Linear,
            |_| None,
        )
        .unwrap_err();

        assert!(error.contains("metallic outside 0..1"));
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

    #[test]
    fn diagnostics_cover_pbr_dependencies_and_non_finite_fields() {
        let visuals = VisualManifest::parse("wall cube base 80 80 80 1 1 1\n").unwrap();
        let materials = VisualMaterialCatalog::parse(
            "wall base 255 255 255 NaN 0 0 0 0 0 1 0.7 1 normal orm emit 0.2 inf -0.1\n",
        )
        .unwrap();
        let diagnostics = validate_visual_catalogs(&visuals, &materials, &["base"]);

        assert_eq!(
            diagnostics
                .errors
                .iter()
                .filter(|error| error.contains("missing texture"))
                .count(),
            3
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("non-finite ambient"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("non-finite normal scale"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("occlusion strength outside 0..1"))
        );
    }

    #[test]
    fn diagnostics_reject_non_finite_visual_scale() {
        let visuals = VisualManifest::parse("wall cube - 80 80 80 NaN 1 1\n").unwrap();
        let materials = VisualMaterialCatalog::parse("wall - 255 255 255 0.2 0 0 0 0 0\n").unwrap();
        let diagnostics = validate_visual_catalogs(&visuals, &materials, &[]);

        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("non-finite scale"))
        );
    }
}
