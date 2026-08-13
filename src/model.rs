use crate::model_animation::AnimationClip;
use crate::{Aabb, Mat4, Quat, Vec2, Vec3};

pub const MODEL_VERTEX_INFLUENCES: usize = 4;

/// Maximum number of semantic diagnostics returned from one model validation.
/// Validation stops after this budget so malformed offline assets cannot
/// allocate an error string for every vertex, index, or animation channel.
pub const MODEL_VALIDATION_ERROR_LIMIT: usize = 256;

/// Renderer-neutral vertex layout for authored PBR models.
///
/// Tangent xyz is the surface tangent and tangent w is the bitangent sign.
/// Joint indices address entries in the skin attached to a model node, not
/// global model node indices. A static vertex may leave all weights at zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelVertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub tangent: [f32; 4],
    pub tex_coord_0: Vec2,
    pub tex_coord_1: Vec2,
    pub color: [f32; 4],
    pub joints: [u16; MODEL_VERTEX_INFLUENCES],
    pub weights: [f32; MODEL_VERTEX_INFLUENCES],
}

impl ModelVertex {
    pub const fn new(position: Vec3, normal: Vec3, tex_coord: Vec2) -> Self {
        Self {
            position,
            normal,
            tangent: [1.0, 0.0, 0.0, 1.0],
            tex_coord_0: tex_coord,
            tex_coord_1: Vec2::new(0.0, 0.0),
            color: [1.0; 4],
            joints: [0; MODEL_VERTEX_INFLUENCES],
            weights: [0.0; MODEL_VERTEX_INFLUENCES],
        }
    }

    pub fn is_skinned(self) -> bool {
        self.weights.iter().any(|weight| *weight > 0.0)
    }
}

impl Default for ModelVertex {
    fn default() -> Self {
        Self::new(Vec3::ZERO, Vec3::Y, Vec2::new(0.0, 0.0))
    }
}

/// A texture asset reference plus the UV channel used to sample it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PbrTextureRef {
    pub asset_id: String,
    pub tex_coord: u8,
}

impl PbrTextureRef {
    pub fn new(asset_id: impl Into<String>) -> Self {
        Self {
            asset_id: asset_id.into(),
            tex_coord: 0,
        }
    }

    pub fn with_tex_coord(mut self, tex_coord: u8) -> Self {
        self.tex_coord = tex_coord;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PbrAlphaMode {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
}

impl Default for PbrAlphaMode {
    fn default() -> Self {
        Self::Opaque
    }
}

/// Metallic-roughness material data in linear color space.
///
/// Texture references are engine asset IDs rather than decoded pixels or GPU
/// handles. This lets importers, software rendering and hardware backends share
/// one model representation.
#[derive(Clone, Debug, PartialEq)]
pub struct PbrMaterialAsset {
    pub name: String,
    pub base_color_factor: [f32; 4],
    pub base_color_texture: Option<PbrTextureRef>,
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub metallic_roughness_texture: Option<PbrTextureRef>,
    pub normal_texture: Option<PbrTextureRef>,
    pub normal_scale: f32,
    pub occlusion_texture: Option<PbrTextureRef>,
    pub occlusion_strength: f32,
    pub emissive_factor: Vec3,
    pub emissive_texture: Option<PbrTextureRef>,
    pub emissive_strength: f32,
    pub alpha_mode: PbrAlphaMode,
    /// Draws both authored face orientations when true.
    ///
    /// The native model backend disables face culling and flips shading
    /// normals for back faces. False uses back-face culling; mirrored instance
    /// transforms automatically reverse the native front-face convention.
    pub double_sided: bool,
}

impl Default for PbrMaterialAsset {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color_factor: [1.0; 4],
            base_color_texture: None,
            metallic_factor: 1.0,
            roughness_factor: 1.0,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive_factor: Vec3::ZERO,
            emissive_texture: None,
            emissive_strength: 1.0,
            alpha_mode: PbrAlphaMode::Opaque,
            double_sided: false,
        }
    }
}

/// Quaternion local transform used by imported nodes and animation poses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransformTrs {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl TransformTrs {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(1.0, 1.0, 1.0),
    };

    pub fn matrix(self) -> Mat4 {
        Mat4::from_trs(self.translation, self.rotation, self.scale)
    }

    pub fn interpolated(self, target: Self, amount: f32) -> Self {
        let amount = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            translation: self.translation + (target.translation - self.translation) * amount,
            rotation: self.rotation.slerp(target.rotation, amount),
            scale: self.scale + (target.scale - self.scale) * amount,
        }
    }

    pub fn is_finite(self) -> bool {
        self.translation.is_finite()
            && self.rotation.is_finite()
            && self.rotation.len_squared() > 0.000_000_000_001
            && self.scale.is_finite()
    }
}

impl Default for TransformTrs {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Per-vertex deltas for one blend shape. Empty normal or tangent arrays mean
/// that channel is not authored; populated arrays must match the vertex count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MorphTargetAsset {
    pub name: String,
    pub position_deltas: Vec<Vec3>,
    pub normal_deltas: Vec<Vec3>,
    pub tangent_deltas: Vec<Vec3>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelPrimitiveAsset {
    pub vertices: Vec<ModelVertex>,
    /// Triangle-list indices. Empty means a non-indexed triangle list.
    pub indices: Vec<u32>,
    pub material: Option<usize>,
    pub morph_targets: Vec<MorphTargetAsset>,
}

impl ModelPrimitiveAsset {
    pub fn bounds(&self) -> Option<Aabb> {
        let first = self.vertices.first()?.position;
        let mut bounds = Aabb::new(first, first);
        for vertex in self.vertices.iter().skip(1) {
            bounds.min.x = bounds.min.x.min(vertex.position.x);
            bounds.min.y = bounds.min.y.min(vertex.position.y);
            bounds.min.z = bounds.min.z.min(vertex.position.z);
            bounds.max.x = bounds.max.x.max(vertex.position.x);
            bounds.max.y = bounds.max.y.max(vertex.position.y);
            bounds.max.z = bounds.max.z.max(vertex.position.z);
        }
        Some(bounds)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelMeshAsset {
    pub name: String,
    pub primitives: Vec<ModelPrimitiveAsset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelNodeAsset {
    pub name: String,
    pub parent: Option<usize>,
    pub local_transform: TransformTrs,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    /// Bind-pose weights shared by every primitive on this node's mesh.
    pub morph_weights: Vec<f32>,
}

impl Default for ModelNodeAsset {
    fn default() -> Self {
        Self {
            name: String::new(),
            parent: None,
            local_transform: TransformTrs::IDENTITY,
            mesh: None,
            skin: None,
            morph_weights: Vec::new(),
        }
    }
}

/// Skin joints are model node indices. Inverse bind matrices transform model
/// space into each joint's bind space and must be one-to-one with `joints`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinAsset {
    pub name: String,
    pub skeleton_root: Option<usize>,
    pub joints: Vec<usize>,
    pub inverse_bind_matrices: Vec<Mat4>,
}

/// Complete backend-neutral model payload suitable for a future glTF importer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelAsset {
    pub name: String,
    pub nodes: Vec<ModelNodeAsset>,
    pub meshes: Vec<ModelMeshAsset>,
    pub materials: Vec<PbrMaterialAsset>,
    pub skins: Vec<SkinAsset>,
    pub animations: Vec<AnimationClip>,
}

/// Bounded semantic diagnostics. At most
/// [`MODEL_VALIDATION_ERROR_LIMIT`] messages are retained.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelValidationDiagnostics {
    pub errors: Vec<String>,
}

impl ModelValidationDiagnostics {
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

impl ModelAsset {
    pub fn validate(&self) -> ModelValidationDiagnostics {
        let mut diagnostics = ModelValidationDiagnostics::default();
        if self.nodes.is_empty() {
            diagnostics.errors.push("model has no nodes".to_string());
        }
        if self.meshes.is_empty() {
            diagnostics.errors.push("model has no meshes".to_string());
        }

        for (material_index, material) in self.materials.iter().enumerate() {
            if diagnostics.errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                break;
            }
            validate_material(material_index, material, &mut diagnostics.errors);
        }
        for (mesh_index, mesh) in self.meshes.iter().enumerate() {
            if diagnostics.errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                break;
            }
            validate_mesh(self, mesh_index, mesh, &mut diagnostics.errors);
        }
        if diagnostics.errors.len() < MODEL_VALIDATION_ERROR_LIMIT {
            validate_nodes(self, &mut diagnostics.errors);
        }
        for (skin_index, skin) in self.skins.iter().enumerate() {
            if diagnostics.errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                break;
            }
            validate_skin(self, skin_index, skin, &mut diagnostics.errors);
        }
        if diagnostics.errors.len() < MODEL_VALIDATION_ERROR_LIMIT {
            validate_skinned_nodes(self, &mut diagnostics.errors);
        }

        for (clip_index, clip) in self.animations.iter().enumerate() {
            let remaining = MODEL_VALIDATION_ERROR_LIMIT.saturating_sub(diagnostics.errors.len());
            if remaining == 0 {
                break;
            }
            let animation_diagnostics = clip.validate_for_model(self);
            diagnostics.errors.extend(
                animation_diagnostics
                    .errors
                    .into_iter()
                    .take(remaining)
                    .map(|error| format!("animation {clip_index}: {error}")),
            );
        }
        cap_validation_errors(&mut diagnostics.errors);
        diagnostics
    }

    pub fn require_valid(&self) -> Result<(), String> {
        self.validate().require_ok()
    }
}

fn validate_material(index: usize, material: &PbrMaterialAsset, errors: &mut Vec<String>) {
    if material
        .base_color_factor
        .iter()
        .any(|component| !is_unit(*component))
    {
        errors.push(format!(
            "material {index} base color factor must be finite and within 0..1"
        ));
    }
    if !is_unit(material.metallic_factor) {
        errors.push(format!(
            "material {index} metallic factor must be within 0..1"
        ));
    }
    if !is_unit(material.roughness_factor) {
        errors.push(format!(
            "material {index} roughness factor must be within 0..1"
        ));
    }
    if !material.normal_scale.is_finite() {
        errors.push(format!("material {index} normal scale must be finite"));
    }
    if !is_unit(material.occlusion_strength) {
        errors.push(format!(
            "material {index} occlusion strength must be within 0..1"
        ));
    }
    if !material.emissive_factor.is_finite()
        || material.emissive_factor.x < 0.0
        || material.emissive_factor.y < 0.0
        || material.emissive_factor.z < 0.0
    {
        errors.push(format!(
            "material {index} emissive factor must be finite and non-negative"
        ));
    }
    if !material.emissive_strength.is_finite() || material.emissive_strength < 0.0 {
        errors.push(format!(
            "material {index} emissive strength must be finite and non-negative"
        ));
    }
    if let PbrAlphaMode::Mask { cutoff } = material.alpha_mode
        && !is_unit(cutoff)
    {
        errors.push(format!("material {index} alpha cutoff must be within 0..1"));
    }
    for (channel, texture) in [
        ("base color", material.base_color_texture.as_ref()),
        (
            "metallic roughness",
            material.metallic_roughness_texture.as_ref(),
        ),
        ("normal", material.normal_texture.as_ref()),
        ("occlusion", material.occlusion_texture.as_ref()),
        ("emissive", material.emissive_texture.as_ref()),
    ] {
        if texture.is_some_and(|texture| texture.asset_id.trim().is_empty()) {
            errors.push(format!(
                "material {index} {channel} texture has an empty asset id"
            ));
        }
        if let Some(texture) = texture
            && texture.tex_coord > 1
        {
            errors.push(format!(
                "material {index} {channel} texture references unsupported UV channel {}",
                texture.tex_coord
            ));
        }
    }
}

fn validate_mesh(
    model: &ModelAsset,
    mesh_index: usize,
    mesh: &ModelMeshAsset,
    errors: &mut Vec<String>,
) {
    if mesh.primitives.is_empty() {
        errors.push(format!("mesh {mesh_index} has no primitives"));
    }
    if let Some(expected) = mesh
        .primitives
        .first()
        .map(|primitive| primitive.morph_targets.len())
        && mesh
            .primitives
            .iter()
            .any(|primitive| primitive.morph_targets.len() != expected)
    {
        errors.push(format!(
            "mesh {mesh_index} primitives do not share a morph target count"
        ));
    }
    for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
        if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
            return;
        }
        let label = format!("mesh {mesh_index} primitive {primitive_index}");
        if primitive.vertices.is_empty() {
            errors.push(format!("{label} has no vertices"));
            continue;
        }
        let element_count = if primitive.indices.is_empty() {
            primitive.vertices.len()
        } else {
            primitive.indices.len()
        };
        if element_count % 3 != 0 {
            errors.push(format!("{label} is not a complete triangle list"));
        }
        if let Some(index) = primitive
            .indices
            .iter()
            .copied()
            .find(|index| *index as usize >= primitive.vertices.len())
        {
            errors.push(format!(
                "{label} index {index} exceeds {} vertices",
                primitive.vertices.len()
            ));
        }
        if primitive
            .material
            .is_some_and(|material| material >= model.materials.len())
        {
            errors.push(format!("{label} references a missing material"));
        }
        for (vertex_index, vertex) in primitive.vertices.iter().copied().enumerate() {
            if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                return;
            }
            validate_vertex(&label, vertex_index, vertex, errors);
        }
        for (target_index, target) in primitive.morph_targets.iter().enumerate() {
            if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                return;
            }
            validate_morph_target(
                &label,
                target_index,
                target,
                primitive.vertices.len(),
                errors,
            );
        }
    }
}

fn validate_vertex(label: &str, index: usize, vertex: ModelVertex, errors: &mut Vec<String>) {
    if !vertex.position.is_finite() {
        errors.push(format!("{label} vertex {index} has a non-finite position"));
    }
    if !vertex.normal.is_finite() || vertex.normal.len() <= 0.000_001 {
        errors.push(format!("{label} vertex {index} has an invalid normal"));
    }
    let tangent = Vec3::new(vertex.tangent[0], vertex.tangent[1], vertex.tangent[2]);
    if !tangent.is_finite()
        || tangent.len() <= 0.000_001
        || !vertex.tangent[3].is_finite()
        || vertex.tangent[3].abs() <= 0.000_001
    {
        errors.push(format!("{label} vertex {index} has an invalid tangent"));
    }
    if !vertex.tex_coord_0.is_finite() || !vertex.tex_coord_1.is_finite() {
        errors.push(format!(
            "{label} vertex {index} has non-finite texture coordinates"
        ));
    }
    if vertex.color.iter().any(|component| !is_unit(*component)) {
        errors.push(format!(
            "{label} vertex {index} color must be finite and within 0..1"
        ));
    }
    if vertex
        .weights
        .iter()
        .any(|weight| !weight.is_finite() || *weight < 0.0)
    {
        errors.push(format!(
            "{label} vertex {index} skin weights must be finite and non-negative"
        ));
    } else {
        let sum: f32 = vertex.weights.iter().sum();
        if sum > 0.0 && (sum - 1.0).abs() > 0.01 {
            errors.push(format!(
                "{label} vertex {index} skin weights sum to {sum}, expected 1"
            ));
        }
    }
}

fn validate_morph_target(
    label: &str,
    index: usize,
    target: &MorphTargetAsset,
    vertex_count: usize,
    errors: &mut Vec<String>,
) {
    for (channel, deltas) in [
        ("position", &target.position_deltas),
        ("normal", &target.normal_deltas),
        ("tangent", &target.tangent_deltas),
    ] {
        if !deltas.is_empty() && deltas.len() != vertex_count {
            errors.push(format!(
                "{label} morph target {index} {channel} deltas have length {}, expected {vertex_count}",
                deltas.len()
            ));
        }
        if deltas.iter().any(|delta| !delta.is_finite()) {
            errors.push(format!(
                "{label} morph target {index} has non-finite {channel} deltas"
            ));
        }
    }
    if target.position_deltas.is_empty()
        && target.normal_deltas.is_empty()
        && target.tangent_deltas.is_empty()
    {
        errors.push(format!("{label} morph target {index} has no deltas"));
    }
}

fn validate_nodes(model: &ModelAsset, errors: &mut Vec<String>) {
    for (index, node) in model.nodes.iter().enumerate() {
        if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
            return;
        }
        if !node.local_transform.is_finite() {
            errors.push(format!("node {index} has an invalid local transform"));
        }
        if node
            .parent
            .is_some_and(|parent| parent >= model.nodes.len())
        {
            errors.push(format!("node {index} references a missing parent"));
        }
        if node.mesh.is_some_and(|mesh| mesh >= model.meshes.len()) {
            errors.push(format!("node {index} references a missing mesh"));
        }
        if node.skin.is_some_and(|skin| skin >= model.skins.len()) {
            errors.push(format!("node {index} references a missing skin"));
        }
        if node.skin.is_some() && node.mesh.is_none() {
            errors.push(format!("node {index} has a skin but no mesh"));
        }
        if node.morph_weights.iter().any(|weight| !weight.is_finite()) {
            errors.push(format!("node {index} has non-finite morph weights"));
        }
        if let Some(mesh) = node.mesh.and_then(|mesh| model.meshes.get(mesh)) {
            let expected = mesh
                .primitives
                .iter()
                .map(|primitive| primitive.morph_targets.len())
                .max()
                .unwrap_or(0);
            if !node.morph_weights.is_empty() && node.morph_weights.len() != expected {
                errors.push(format!(
                    "node {index} has {} morph weights, expected {expected}",
                    node.morph_weights.len()
                ));
            }
        }
    }

    // Walk parent chains iteratively. Imported/offline packs may contain very
    // deep but valid skeletons; validation must not consume one call-stack
    // frame per node or allow hostile hierarchy depth to overflow the stack.
    let mut states = Vec::new();
    if states.try_reserve_exact(model.nodes.len()).is_err() {
        errors.push("model hierarchy validation could not allocate scratch state".to_string());
        return;
    }
    states.resize(model.nodes.len(), 0_u8);
    let mut path = Vec::new();
    if path.try_reserve_exact(model.nodes.len()).is_err() {
        errors.push("model hierarchy validation could not allocate its traversal path".to_string());
        return;
    }
    for start in 0..model.nodes.len() {
        if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
            return;
        }
        if states[start] == 2 {
            continue;
        }
        path.clear();
        let mut node = start;
        loop {
            match states[node] {
                0 => {
                    states[node] = 1;
                    path.push(node);
                    let Some(parent) = model.nodes[node].parent else {
                        break;
                    };
                    if parent >= model.nodes.len() {
                        break;
                    }
                    node = parent;
                }
                1 => {
                    errors.push(format!(
                        "model node hierarchy contains a cycle at node {node}"
                    ));
                    break;
                }
                2 => break,
                _ => unreachable!("model hierarchy state is internal"),
            }
        }
        for node in path.drain(..) {
            states[node] = 2;
        }
    }
}

fn validate_skin(model: &ModelAsset, index: usize, skin: &SkinAsset, errors: &mut Vec<String>) {
    if skin.joints.is_empty() {
        errors.push(format!("skin {index} has no joints"));
    }
    if skin.inverse_bind_matrices.len() != skin.joints.len() {
        errors.push(format!(
            "skin {index} has {} inverse bind matrices for {} joints",
            skin.inverse_bind_matrices.len(),
            skin.joints.len()
        ));
    }
    let mut unique = std::collections::HashSet::new();
    if unique.try_reserve(skin.joints.len()).is_err() {
        errors.push(format!(
            "skin {index} validation could not allocate duplicate-joint scratch state"
        ));
        return;
    }
    for joint in skin.joints.iter().copied() {
        if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
            return;
        }
        if joint >= model.nodes.len() {
            errors.push(format!(
                "skin {index} references missing joint node {joint}"
            ));
        }
        if !unique.insert(joint) {
            errors.push(format!("skin {index} repeats joint node {joint}"));
        }
    }
    if skin
        .skeleton_root
        .is_some_and(|root| root >= model.nodes.len())
    {
        errors.push(format!("skin {index} references a missing skeleton root"));
    }
    if skin
        .inverse_bind_matrices
        .iter()
        .any(|matrix| !matrix.is_finite())
    {
        errors.push(format!("skin {index} has a non-finite inverse bind matrix"));
    }
}

fn validate_skinned_nodes(model: &ModelAsset, errors: &mut Vec<String>) {
    for (node_index, node) in model.nodes.iter().enumerate() {
        if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
            return;
        }
        let Some(mesh_index) = node.mesh else {
            continue;
        };
        let Some(mesh) = model.meshes.get(mesh_index) else {
            continue;
        };
        let has_skin_weights = mesh
            .primitives
            .iter()
            .any(|primitive| primitive.vertices.iter().any(|vertex| vertex.is_skinned()));
        let Some(skin_index) = node.skin else {
            if has_skin_weights {
                errors.push(format!(
                    "node {node_index} uses skinned vertices but has no skin"
                ));
            }
            continue;
        };
        let Some(skin) = model.skins.get(skin_index) else {
            continue;
        };
        for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
            for (vertex_index, vertex) in primitive.vertices.iter().enumerate() {
                for influence in 0..MODEL_VERTEX_INFLUENCES {
                    if vertex.weights[influence] > 0.0
                        && vertex.joints[influence] as usize >= skin.joints.len()
                    {
                        errors.push(format!(
                            "node {node_index} mesh primitive {primitive_index} vertex {vertex_index} references missing skin joint {}",
                            vertex.joints[influence]
                        ));
                        if errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn cap_validation_errors(errors: &mut Vec<String>) {
    if errors.len() > MODEL_VALIDATION_ERROR_LIMIT {
        errors.truncate(MODEL_VALIDATION_ERROR_LIMIT - 1);
        errors.push(format!(
            "additional model validation errors omitted after {} diagnostics",
            MODEL_VALIDATION_ERROR_LIMIT - 1
        ));
    }
}

fn is_unit(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

#[cfg(test)]
mod tests {
    use super::{
        MODEL_VERTEX_INFLUENCES, ModelAsset, ModelMeshAsset, ModelNodeAsset, ModelPrimitiveAsset,
        ModelVertex, MorphTargetAsset, PbrMaterialAsset, SkinAsset,
    };
    use crate::{
        AnimationChannel, AnimationClip, Mat4, MorphWeightAnimationTrack, Quat, QuatAnimationTrack,
        Vec2, Vec3,
    };

    fn triangle() -> ModelPrimitiveAsset {
        ModelPrimitiveAsset {
            vertices: vec![
                ModelVertex::new(Vec3::ZERO, Vec3::Z, Vec2::new(0.0, 0.0)),
                ModelVertex::new(Vec3::X, Vec3::Z, Vec2::new(1.0, 0.0)),
                ModelVertex::new(Vec3::Y, Vec3::Z, Vec2::new(0.0, 1.0)),
            ],
            indices: vec![0, 1, 2],
            material: Some(0),
            morph_targets: Vec::new(),
        }
    }

    fn minimal_model() -> ModelAsset {
        ModelAsset {
            nodes: vec![ModelNodeAsset {
                mesh: Some(0),
                ..ModelNodeAsset::default()
            }],
            meshes: vec![ModelMeshAsset {
                name: "triangle".to_string(),
                primitives: vec![triangle()],
            }],
            materials: vec![PbrMaterialAsset::default()],
            ..ModelAsset::default()
        }
    }

    #[test]
    fn valid_static_model_passes_and_computes_bounds() {
        let model = minimal_model();

        assert!(model.validate().is_ok(), "{:?}", model.validate().errors);
        let bounds = model.meshes[0].primitives[0].bounds().unwrap();
        assert_eq!(bounds.min, Vec3::ZERO);
        assert_eq!(bounds.max, Vec3::new(1.0, 1.0, 0.0));
    }

    #[test]
    fn valid_skin_morph_and_animation_cross_references_pass() {
        let mut model = minimal_model();
        model.nodes.push(ModelNodeAsset {
            name: "joint".to_string(),
            ..ModelNodeAsset::default()
        });
        model.nodes[0].skin = Some(0);
        model.nodes[0].morph_weights = vec![0.0];
        model.skins.push(SkinAsset {
            skeleton_root: Some(1),
            joints: vec![1],
            inverse_bind_matrices: vec![Mat4::IDENTITY],
            ..SkinAsset::default()
        });
        let primitive = &mut model.meshes[0].primitives[0];
        for vertex in &mut primitive.vertices {
            vertex.joints = [0; MODEL_VERTEX_INFLUENCES];
            vertex.weights = [1.0, 0.0, 0.0, 0.0];
        }
        primitive.morph_targets.push(MorphTargetAsset {
            name: "snarl".to_string(),
            position_deltas: vec![Vec3::ZERO; 3],
            ..MorphTargetAsset::default()
        });
        model.animations.push(AnimationClip {
            name: "stalk".to_string(),
            duration: 1.0,
            channels: vec![
                AnimationChannel::Rotation {
                    node: 1,
                    track: QuatAnimationTrack::linear(
                        vec![0.0, 1.0],
                        vec![Quat::IDENTITY, Quat::IDENTITY],
                    ),
                },
                AnimationChannel::MorphWeights {
                    node: 0,
                    track: MorphWeightAnimationTrack::linear(
                        vec![0.0, 1.0],
                        vec![vec![0.0], vec![1.0]],
                    ),
                },
            ],
        });

        assert!(model.validate().is_ok(), "{:?}", model.validate().errors);
    }

    #[test]
    fn validation_accepts_small_quantized_skin_weight_error() {
        let mut model = minimal_model();
        model.nodes.push(ModelNodeAsset {
            name: "joint".to_string(),
            ..ModelNodeAsset::default()
        });
        model.nodes[0].skin = Some(0);
        model.skins.push(SkinAsset {
            joints: vec![1],
            inverse_bind_matrices: vec![Mat4::IDENTITY],
            ..SkinAsset::default()
        });
        for vertex in &mut model.meshes[0].primitives[0].vertices {
            vertex.weights = [0.995, 0.0, 0.0, 0.0];
        }

        assert!(model.validate().is_ok(), "{:?}", model.validate().errors);

        model.meshes[0].primitives[0].vertices[0].weights[0] = 0.98;
        assert!(
            model
                .validate()
                .errors
                .iter()
                .any(|error| error.contains("weights sum"))
        );
    }

    #[test]
    fn validation_reports_geometry_material_and_morph_failures_together() {
        let mut model = minimal_model();
        let primitive = &mut model.meshes[0].primitives[0];
        primitive.indices = vec![0, 1, 99, 0];
        primitive.material = Some(8);
        primitive.vertices[0].weights = [0.7, 0.7, 0.0, 0.0];
        primitive.morph_targets.push(MorphTargetAsset {
            position_deltas: vec![Vec3::ZERO],
            ..MorphTargetAsset::default()
        });
        model.nodes[0].morph_weights = vec![0.0];

        let diagnostics = model.validate();

        assert!(diagnostics.errors.len() >= 4, "{:?}", diagnostics.errors);
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("complete triangle"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("exceeds 3 vertices"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("missing material"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("weights sum"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("deltas have length"))
        );
    }

    #[test]
    fn validation_rejects_node_cycles_and_bad_skin_data() {
        let mut model = minimal_model();
        model.nodes.push(ModelNodeAsset {
            parent: Some(0),
            ..ModelNodeAsset::default()
        });
        model.nodes[0].parent = Some(1);
        model.nodes[0].skin = Some(0);
        model.skins.push(SkinAsset {
            joints: vec![1, 1],
            inverse_bind_matrices: vec![Mat4::IDENTITY],
            ..SkinAsset::default()
        });

        let diagnostics = model.validate();

        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("hierarchy contains a cycle"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("inverse bind matrices"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("repeats joint"))
        );
    }

    #[test]
    fn validation_handles_deep_authored_hierarchies_without_recursion() {
        let mut model = minimal_model();
        model.nodes = (0_usize..20_000)
            .map(|index| ModelNodeAsset {
                parent: index.checked_sub(1),
                mesh: (index == 0).then_some(0),
                ..ModelNodeAsset::default()
            })
            .collect();

        let diagnostics = model.validate();

        assert!(diagnostics.is_ok(), "{:?}", diagnostics.errors);
    }
}
