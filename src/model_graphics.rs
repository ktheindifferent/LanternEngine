use std::collections::HashMap;
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::sync::Arc;

use crate::{
    GraphicsResources, Mat4, ModelAnimationError, ModelAsset, ModelHandle, ModelPose,
    PbrMaterialAsset, PbrTextureRef, ResourceRevision, TextureHandle,
};

/// Stable texture positions used by a metallic-roughness model shader.
///
/// The numeric order is intentionally fixed so a native backend can translate
/// these slots to its own shader resource layout without inspecting names.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum PbrTextureSlot {
    BaseColor = 0,
    MetallicRoughness = 1,
    Normal = 2,
    Occlusion = 3,
    Emissive = 4,
}

impl PbrTextureSlot {
    pub const ALL: [Self; 5] = [
        Self::BaseColor,
        Self::MetallicRoughness,
        Self::Normal,
        Self::Occlusion,
        Self::Emissive,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::BaseColor => "base color",
            Self::MetallicRoughness => "metallic roughness",
            Self::Normal => "normal",
            Self::Occlusion => "occlusion",
            Self::Emissive => "emissive",
        }
    }
}

/// One resolved PBR texture dependency captured at a resource revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PbrTextureBinding {
    pub texture: TextureHandle,
    pub tex_coord: u8,
    pub revision: ResourceRevision,
}

/// Resolved texture inputs for one [`crate::PbrMaterialAsset`]. Material
/// factors remain in the model asset; this structure only replaces authored
/// texture IDs with validated runtime handles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PbrMaterialBinding {
    pub base_color: Option<PbrTextureBinding>,
    pub metallic_roughness: Option<PbrTextureBinding>,
    pub normal: Option<PbrTextureBinding>,
    pub occlusion: Option<PbrTextureBinding>,
    pub emissive: Option<PbrTextureBinding>,
}

impl PbrMaterialBinding {
    pub const fn texture(self, slot: PbrTextureSlot) -> Option<PbrTextureBinding> {
        match slot {
            PbrTextureSlot::BaseColor => self.base_color,
            PbrTextureSlot::MetallicRoughness => self.metallic_roughness,
            PbrTextureSlot::Normal => self.normal,
            PbrTextureSlot::Occlusion => self.occlusion,
            PbrTextureSlot::Emissive => self.emissive,
        }
    }

    pub fn textures(self) -> impl Iterator<Item = (PbrTextureSlot, PbrTextureBinding)> {
        PbrTextureSlot::ALL
            .into_iter()
            .filter_map(move |slot| self.texture(slot).map(|binding| (slot, binding)))
    }
}

/// Runtime texture bindings corresponding one-to-one with model materials.
///
/// Bindings are created once when a model enters a graphics resource catalog,
/// then cheaply revalidated before packet encoding if textures may have been
/// hot-reloaded or removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelGraphicsBindings {
    materials: Vec<PbrMaterialBinding>,
    authored_textures: Vec<[Option<PbrTextureRef>; 5]>,
}

impl ModelGraphicsBindings {
    /// Resolves every authored texture ID to an existing graphics texture.
    pub fn resolve(
        model: &ModelAsset,
        resources: &GraphicsResources,
        mut resolve_texture: impl FnMut(&str) -> Option<TextureHandle>,
    ) -> Result<Self, ModelGraphicsError> {
        model
            .require_valid()
            .map_err(ModelGraphicsError::InvalidModel)?;
        let mut materials = Vec::with_capacity(model.materials.len());
        let mut authored_textures = Vec::with_capacity(model.materials.len());
        for (material_index, material) in model.materials.iter().enumerate() {
            authored_textures.push(material_texture_signature(material));
            materials.push(PbrMaterialBinding {
                base_color: resolve_slot(
                    resources,
                    &mut resolve_texture,
                    material_index,
                    PbrTextureSlot::BaseColor,
                    material.base_color_texture.as_ref(),
                )?,
                metallic_roughness: resolve_slot(
                    resources,
                    &mut resolve_texture,
                    material_index,
                    PbrTextureSlot::MetallicRoughness,
                    material.metallic_roughness_texture.as_ref(),
                )?,
                normal: resolve_slot(
                    resources,
                    &mut resolve_texture,
                    material_index,
                    PbrTextureSlot::Normal,
                    material.normal_texture.as_ref(),
                )?,
                occlusion: resolve_slot(
                    resources,
                    &mut resolve_texture,
                    material_index,
                    PbrTextureSlot::Occlusion,
                    material.occlusion_texture.as_ref(),
                )?,
                emissive: resolve_slot(
                    resources,
                    &mut resolve_texture,
                    material_index,
                    PbrTextureSlot::Emissive,
                    material.emissive_texture.as_ref(),
                )?,
            });
        }
        Ok(Self {
            materials,
            authored_textures,
        })
    }

    pub fn materials(&self) -> &[PbrMaterialBinding] {
        &self.materials
    }

    pub fn material(&self, index: usize) -> Option<PbrMaterialBinding> {
        self.materials.get(index).copied()
    }

    /// Detects removed or replaced texture resources after binding creation.
    pub fn validate(&self, resources: &GraphicsResources) -> Result<(), ModelGraphicsError> {
        for (material_index, material) in self.materials.iter().copied().enumerate() {
            for (slot, binding) in material.textures() {
                let Some(current) = resources.texture_revision(binding.texture) else {
                    return Err(ModelGraphicsError::MissingTexture {
                        material: material_index,
                        slot,
                        texture: binding.texture,
                    });
                };
                if current != binding.revision {
                    return Err(ModelGraphicsError::StaleTexture {
                        material: material_index,
                        slot,
                        texture: binding.texture,
                        encoded: binding.revision,
                        current,
                    });
                }
            }
        }
        Ok(())
    }

    /// Revalidates both the material-to-binding shape and texture revisions.
    pub fn validate_for_model(
        &self,
        model: &ModelAsset,
        resources: &GraphicsResources,
    ) -> Result<(), ModelGraphicsError> {
        if self.materials.len() != model.materials.len() {
            return Err(ModelGraphicsError::MaterialBindingCountMismatch {
                expected: model.materials.len(),
                actual: self.materials.len(),
            });
        }
        if self.authored_textures.len() != model.materials.len() {
            return Err(ModelGraphicsError::MaterialBindingCountMismatch {
                expected: model.materials.len(),
                actual: self.authored_textures.len(),
            });
        }
        for (material_index, (material, encoded)) in model
            .materials
            .iter()
            .zip(&self.authored_textures)
            .enumerate()
        {
            let current = material_texture_refs(material);
            for (slot_index, slot) in PbrTextureSlot::ALL.into_iter().enumerate() {
                if encoded[slot_index].as_ref() != current[slot_index] {
                    return Err(ModelGraphicsError::AuthoredTextureMismatch {
                        material: material_index,
                        slot,
                        encoded: encoded[slot_index].clone(),
                        current: current[slot_index].cloned(),
                    });
                }
            }
        }
        self.validate(resources)
    }
}

/// One backend-ready model primitive submission.
///
/// Morphs are applied first, then optional skinning, then `transform`:
///
/// - for rigid nodes, `transform` is world * animated node-global;
/// - for skinned nodes, the palette is already model-space and `transform` is
///   the instance world matrix.
///
/// Palette and morph arrays are packet-owned through [`Arc`], so sibling
/// primitive draws share them without borrowing a transient [`ModelPose`].
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedModelDraw {
    pub model_draw_index: u64,
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
    pub material: Option<usize>,
    pub transform: Mat4,
    pub skin_palette: Option<Arc<[Mat4]>>,
    pub morph_weights: Arc<[f32]>,
}

impl PreparedModelDraw {
    pub fn is_skinned(&self) -> bool {
        self.skin_palette.is_some()
    }
}

/// Converts one animated model instance into deterministic primitive draws.
///
/// Geometry and material factors remain immutable in `model`. The returned
/// records own only the per-instance deformation state a queued render packet
/// needs. Model validation is intentionally performed here; callers that cache
/// validated assets may use [`prepare_validated_model_draws`] to avoid it every
/// frame.
pub fn prepare_model_draws(
    model: &ModelAsset,
    pose: &ModelPose,
    world_transform: Mat4,
) -> Result<Vec<PreparedModelDraw>, ModelGraphicsError> {
    model
        .require_valid()
        .map_err(ModelGraphicsError::InvalidModel)?;
    prepare_validated_model_draws(model, pose, world_transform)
}

/// Pose-to-draw conversion for a model already accepted by
/// [`ModelAsset::require_valid`].
pub fn prepare_validated_model_draws(
    model: &ModelAsset,
    pose: &ModelPose,
    world_transform: Mat4,
) -> Result<Vec<PreparedModelDraw>, ModelGraphicsError> {
    if !world_transform.is_finite() {
        return Err(ModelGraphicsError::NonFiniteWorldTransform);
    }
    let global_matrices = pose.global_matrices(model)?;
    let draw_capacity = model
        .nodes
        .iter()
        .filter_map(|node| node.mesh.and_then(|mesh| model.meshes.get(mesh)))
        .map(|mesh| mesh.primitives.len())
        .sum();
    let mut draws = Vec::with_capacity(draw_capacity);
    let mut skin_palettes: HashMap<usize, Arc<[Mat4]>> = HashMap::new();

    for (node_index, node) in model.nodes.iter().enumerate() {
        let Some(mesh_index) = node.mesh else {
            continue;
        };
        let mesh = model.meshes.get(mesh_index).ok_or_else(|| {
            ModelGraphicsError::InvalidModel(format!(
                "node {node_index} references missing mesh {mesh_index}"
            ))
        })?;
        let skin_palette = if let Some(skin_index) = node.skin {
            if let Some(palette) = skin_palettes.get(&skin_index) {
                Some(Arc::clone(palette))
            } else {
                let palette: Arc<[Mat4]> = pose.skin_palette(model, skin_index)?.matrices.into();
                skin_palettes.insert(skin_index, Arc::clone(&palette));
                Some(palette)
            }
        } else {
            None
        };
        let morph_weights: Arc<[f32]> = pose
            .morph_weights(node_index)
            .ok_or(ModelAnimationError::NodeOutOfRange { node: node_index })?
            .to_vec()
            .into();
        let transform = if skin_palette.is_some() {
            world_transform
        } else {
            world_transform * global_matrices[node_index]
        };

        for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
            draws.push(PreparedModelDraw {
                model_draw_index: draws.len() as u64,
                node: node_index,
                mesh: mesh_index,
                primitive: primitive_index,
                material: primitive.material,
                transform,
                skin_palette: skin_palette.as_ref().map(Arc::clone),
                morph_weights: Arc::clone(&morph_weights),
            });
        }
    }
    Ok(draws)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelGraphicsError {
    InvalidModel(String),
    InvalidModelHandle(ModelHandle),
    MaterialBindingCountMismatch {
        expected: usize,
        actual: usize,
    },
    AuthoredTextureMismatch {
        material: usize,
        slot: PbrTextureSlot,
        encoded: Option<PbrTextureRef>,
        current: Option<PbrTextureRef>,
    },
    MissingTextureBinding {
        material: usize,
        slot: PbrTextureSlot,
        asset_id: String,
    },
    InvalidTextureBinding {
        material: usize,
        slot: PbrTextureSlot,
        asset_id: String,
        texture: TextureHandle,
    },
    MissingTexture {
        material: usize,
        slot: PbrTextureSlot,
        texture: TextureHandle,
    },
    StaleTexture {
        material: usize,
        slot: PbrTextureSlot,
        texture: TextureHandle,
        encoded: ResourceRevision,
        current: ResourceRevision,
    },
    NonFiniteWorldTransform,
    Animation(ModelAnimationError),
}

impl Display for ModelGraphicsError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidModel(reason) => write!(formatter, "invalid model: {reason}"),
            Self::InvalidModelHandle(handle) => write!(formatter, "invalid {handle}"),
            Self::MaterialBindingCountMismatch { expected, actual } => write!(
                formatter,
                "model has {expected} materials but graphics bindings contain {actual}"
            ),
            Self::AuthoredTextureMismatch {
                material,
                slot,
                encoded,
                current,
            } => write!(
                formatter,
                "model material {material} {} binding was resolved for {} but the model now authors {}",
                slot.label(),
                texture_ref_label(encoded.as_ref()),
                texture_ref_label(current.as_ref())
            ),
            Self::MissingTextureBinding {
                material,
                slot,
                asset_id,
            } => write!(
                formatter,
                "model material {material} {} texture '{asset_id}' has no graphics binding",
                slot.label()
            ),
            Self::InvalidTextureBinding {
                material,
                slot,
                asset_id,
                texture,
            } => write!(
                formatter,
                "model material {material} {} texture '{asset_id}' resolved to invalid {texture}",
                slot.label()
            ),
            Self::MissingTexture {
                material,
                slot,
                texture,
            } => write!(
                formatter,
                "model material {material} {} texture dependency {texture} no longer exists",
                slot.label()
            ),
            Self::StaleTexture {
                material,
                slot,
                texture,
                encoded,
                current,
            } => write!(
                formatter,
                "model material {material} {} {texture} changed from revision {} to {}",
                slot.label(),
                encoded.get(),
                current.get()
            ),
            Self::NonFiniteWorldTransform => {
                formatter.write_str("model world transform is not finite")
            }
            Self::Animation(error) => error.fmt(formatter),
        }
    }
}

impl Error for ModelGraphicsError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Animation(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ModelAnimationError> for ModelGraphicsError {
    fn from(value: ModelAnimationError) -> Self {
        Self::Animation(value)
    }
}

fn resolve_slot(
    resources: &GraphicsResources,
    resolve_texture: &mut impl FnMut(&str) -> Option<TextureHandle>,
    material: usize,
    slot: PbrTextureSlot,
    authored: Option<&PbrTextureRef>,
) -> Result<Option<PbrTextureBinding>, ModelGraphicsError> {
    let Some(authored) = authored else {
        return Ok(None);
    };
    let Some(texture) = resolve_texture(&authored.asset_id) else {
        return Err(ModelGraphicsError::MissingTextureBinding {
            material,
            slot,
            asset_id: authored.asset_id.clone(),
        });
    };
    let Some(revision) = resources.texture_revision(texture) else {
        return Err(ModelGraphicsError::InvalidTextureBinding {
            material,
            slot,
            asset_id: authored.asset_id.clone(),
            texture,
        });
    };
    Ok(Some(PbrTextureBinding {
        texture,
        tex_coord: authored.tex_coord,
        revision,
    }))
}

fn material_texture_signature(material: &PbrMaterialAsset) -> [Option<PbrTextureRef>; 5] {
    [
        material.base_color_texture.clone(),
        material.metallic_roughness_texture.clone(),
        material.normal_texture.clone(),
        material.occlusion_texture.clone(),
        material.emissive_texture.clone(),
    ]
}

fn material_texture_refs(material: &PbrMaterialAsset) -> [Option<&PbrTextureRef>; 5] {
    [
        material.base_color_texture.as_ref(),
        material.metallic_roughness_texture.as_ref(),
        material.normal_texture.as_ref(),
        material.occlusion_texture.as_ref(),
        material.emissive_texture.as_ref(),
    ]
}

fn texture_ref_label(reference: Option<&PbrTextureRef>) -> String {
    reference.map_or_else(
        || "no texture".to_string(),
        |reference| format!("'{}' on UV{}", reference.asset_id, reference.tex_coord),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{
        ModelGraphicsBindings, ModelGraphicsError, PbrTextureSlot, PreparedModelDraw,
        prepare_model_draws,
    };
    use crate::{
        Color, GraphicsResources, Mat4, ModelAsset, ModelMeshAsset, ModelNodeAsset, ModelPose,
        ModelPrimitiveAsset, ModelVertex, MorphTargetAsset, PbrMaterialAsset, PbrTextureRef,
        SkinAsset, TextureAsset, TransformTrs, Vec2, Vec3,
    };

    fn triangle(material: Option<usize>, skinned: bool) -> ModelPrimitiveAsset {
        let mut vertices = vec![
            ModelVertex::new(Vec3::ZERO, Vec3::Z, Vec2::new(0.0, 0.0)),
            ModelVertex::new(Vec3::X, Vec3::Z, Vec2::new(1.0, 0.0)),
            ModelVertex::new(Vec3::Y, Vec3::Z, Vec2::new(0.0, 1.0)),
        ];
        if skinned {
            for vertex in &mut vertices {
                vertex.weights = [1.0, 0.0, 0.0, 0.0];
            }
        }
        ModelPrimitiveAsset {
            vertices,
            indices: vec![0, 1, 2],
            material,
            ..ModelPrimitiveAsset::default()
        }
    }

    fn static_model(material: PbrMaterialAsset) -> ModelAsset {
        ModelAsset {
            nodes: vec![ModelNodeAsset {
                mesh: Some(0),
                local_transform: TransformTrs {
                    translation: Vec3::Y,
                    ..TransformTrs::default()
                },
                ..ModelNodeAsset::default()
            }],
            meshes: vec![ModelMeshAsset {
                primitives: vec![triangle(Some(0), false)],
                ..ModelMeshAsset::default()
            }],
            materials: vec![material],
            ..ModelAsset::default()
        }
    }

    #[test]
    fn pbr_bindings_resolve_fixed_slots_uv_sets_and_revisions() {
        let mut resources = GraphicsResources::new();
        let base = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let normal = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::rgb(128, 128, 255)))
            .unwrap();
        let model = static_model(PbrMaterialAsset {
            base_color_texture: Some(PbrTextureRef::new("skin").with_tex_coord(0)),
            normal_texture: Some(PbrTextureRef::new("pores").with_tex_coord(1)),
            ..PbrMaterialAsset::default()
        });

        let bindings = ModelGraphicsBindings::resolve(&model, &resources, |id| match id {
            "skin" => Some(base),
            "pores" => Some(normal),
            _ => None,
        })
        .unwrap();

        let material = bindings.material(0).unwrap();
        assert_eq!(
            material.texture(PbrTextureSlot::BaseColor).unwrap().texture,
            base
        );
        assert_eq!(
            material.texture(PbrTextureSlot::Normal).unwrap().tex_coord,
            1
        );
        assert_eq!(
            material
                .textures()
                .map(|(slot, _)| slot)
                .collect::<Vec<_>>(),
            vec![PbrTextureSlot::BaseColor, PbrTextureSlot::Normal]
        );
        assert!(bindings.validate(&resources).is_ok());
    }

    #[test]
    fn bindings_detect_replaced_textures() {
        let mut resources = GraphicsResources::new();
        let texture = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let model = static_model(PbrMaterialAsset {
            emissive_texture: Some(PbrTextureRef::new("eyes")),
            ..PbrMaterialAsset::default()
        });
        let bindings =
            ModelGraphicsBindings::resolve(&model, &resources, |_| Some(texture)).unwrap();
        resources
            .replace_texture(texture, TextureAsset::solid(1, 1, Color::BLACK))
            .unwrap();

        assert!(matches!(
            bindings.validate(&resources),
            Err(ModelGraphicsError::StaleTexture {
                slot: PbrTextureSlot::Emissive,
                ..
            })
        ));
    }

    #[test]
    fn bindings_reject_a_different_models_same_shaped_materials() {
        let mut resources = GraphicsResources::new();
        let texture = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let original = static_model(PbrMaterialAsset {
            base_color_texture: Some(PbrTextureRef::new("borrowed_skin")),
            ..PbrMaterialAsset::default()
        });
        let replacement = static_model(PbrMaterialAsset {
            base_color_texture: Some(PbrTextureRef::new("true_skin")),
            ..PbrMaterialAsset::default()
        });
        let bindings =
            ModelGraphicsBindings::resolve(&original, &resources, |_| Some(texture)).unwrap();

        assert!(matches!(
            bindings.validate_for_model(&replacement, &resources),
            Err(ModelGraphicsError::AuthoredTextureMismatch {
                material: 0,
                slot: PbrTextureSlot::BaseColor,
                ..
            })
        ));
    }

    #[test]
    fn bindings_reject_changed_texture_uv_channels() {
        let mut resources = GraphicsResources::new();
        let texture = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let original = static_model(PbrMaterialAsset {
            normal_texture: Some(PbrTextureRef::new("pores").with_tex_coord(0)),
            ..PbrMaterialAsset::default()
        });
        let replacement = static_model(PbrMaterialAsset {
            normal_texture: Some(PbrTextureRef::new("pores").with_tex_coord(1)),
            ..PbrMaterialAsset::default()
        });
        let bindings =
            ModelGraphicsBindings::resolve(&original, &resources, |_| Some(texture)).unwrap();

        assert!(matches!(
            bindings.validate_for_model(&replacement, &resources),
            Err(ModelGraphicsError::AuthoredTextureMismatch {
                material: 0,
                slot: PbrTextureSlot::Normal,
                ..
            })
        ));
    }

    #[test]
    fn binding_reports_unresolved_authored_texture() {
        let resources = GraphicsResources::new();
        let model = static_model(PbrMaterialAsset {
            normal_texture: Some(PbrTextureRef::new("missing")),
            ..PbrMaterialAsset::default()
        });

        assert!(matches!(
            ModelGraphicsBindings::resolve(&model, &resources, |_| None),
            Err(ModelGraphicsError::MissingTextureBinding {
                slot: PbrTextureSlot::Normal,
                ..
            })
        ));
    }

    #[test]
    fn prepared_rigid_draw_includes_animated_node_transform() {
        let model = static_model(PbrMaterialAsset::default());
        let pose = ModelPose::from_bind_pose(&model);
        let draws = prepare_model_draws(&model, &pose, Mat4::translation(Vec3::new(2.0, 0.0, 0.0)))
            .unwrap();

        let origin = draws[0].transform.transform_point(Vec3::ZERO);
        assert_eq!(
            Vec3::new(origin[0], origin[1], origin[2]),
            Vec3::new(2.0, 1.0, 0.0)
        );
        assert!(!draws[0].is_skinned());
    }

    #[test]
    fn sibling_skinned_primitives_share_owned_palette_and_morph_weights() {
        let mut first = triangle(None, true);
        first.morph_targets.push(MorphTargetAsset {
            position_deltas: vec![Vec3::ZERO; 3],
            ..MorphTargetAsset::default()
        });
        let second = first.clone();
        let model = ModelAsset {
            nodes: vec![
                ModelNodeAsset {
                    mesh: Some(0),
                    skin: Some(0),
                    morph_weights: vec![0.35],
                    ..ModelNodeAsset::default()
                },
                ModelNodeAsset::default(),
            ],
            meshes: vec![ModelMeshAsset {
                primitives: vec![first, second],
                ..ModelMeshAsset::default()
            }],
            skins: vec![SkinAsset {
                joints: vec![1],
                inverse_bind_matrices: vec![Mat4::IDENTITY],
                ..SkinAsset::default()
            }],
            ..ModelAsset::default()
        };
        let pose = ModelPose::from_bind_pose(&model);

        let draws = prepare_model_draws(&model, &pose, Mat4::IDENTITY).unwrap();

        assert_eq!(draws.len(), 2);
        assert_eq!(draws[0].morph_weights.as_ref(), &[0.35]);
        assert!(Arc::ptr_eq(
            draws[0].skin_palette.as_ref().unwrap(),
            draws[1].skin_palette.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            &draws[0].morph_weights,
            &draws[1].morph_weights
        ));
    }

    #[test]
    fn prepared_model_draw_is_owned_send_sync_data() {
        fn assert_owned<T: Send + Sync + 'static>() {}
        assert_owned::<PreparedModelDraw>();
    }
}
