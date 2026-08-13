use std::collections::HashSet;
use std::error::Error;
use std::fmt::{Display, Formatter};

use crate::model::{MODEL_VALIDATION_ERROR_LIMIT, ModelAsset, TransformTrs};
use crate::{Mat4, Quat, Vec3};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationInterpolation {
    Step,
    #[default]
    Linear,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vec3AnimationTrack {
    pub times: Vec<f32>,
    pub values: Vec<Vec3>,
    pub interpolation: AnimationInterpolation,
}

impl Vec3AnimationTrack {
    pub fn linear(times: impl Into<Vec<f32>>, values: impl Into<Vec<Vec3>>) -> Self {
        Self {
            times: times.into(),
            values: values.into(),
            interpolation: AnimationInterpolation::Linear,
        }
    }

    pub fn sample(&self, time: f32) -> Option<Vec3> {
        let span = sample_span(&self.times, time)?;
        let from = *self.values.get(span.from)?;
        if span.from == span.to || self.interpolation == AnimationInterpolation::Step {
            return Some(from);
        }
        let to = *self.values.get(span.to)?;
        Some(from + (to - from) * span.amount)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuatAnimationTrack {
    pub times: Vec<f32>,
    pub values: Vec<Quat>,
    pub interpolation: AnimationInterpolation,
}

impl QuatAnimationTrack {
    pub fn linear(times: impl Into<Vec<f32>>, values: impl Into<Vec<Quat>>) -> Self {
        Self {
            times: times.into(),
            values: values.into(),
            interpolation: AnimationInterpolation::Linear,
        }
    }

    pub fn sample(&self, time: f32) -> Option<Quat> {
        let span = sample_span(&self.times, time)?;
        let from = *self.values.get(span.from)?;
        if span.from == span.to || self.interpolation == AnimationInterpolation::Step {
            return Some(from.normalized());
        }
        Some(from.slerp(*self.values.get(span.to)?, span.amount))
    }
}

/// Frame-major blend-shape weights. Every value row must contain the same
/// number of weights as the target node's mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MorphWeightAnimationTrack {
    pub times: Vec<f32>,
    pub values: Vec<Vec<f32>>,
    pub interpolation: AnimationInterpolation,
}

impl MorphWeightAnimationTrack {
    pub fn linear(times: impl Into<Vec<f32>>, values: impl Into<Vec<Vec<f32>>>) -> Self {
        Self {
            times: times.into(),
            values: values.into(),
            interpolation: AnimationInterpolation::Linear,
        }
    }

    pub fn sample(&self, time: f32) -> Option<Vec<f32>> {
        let span = sample_span(&self.times, time)?;
        let from = self.values.get(span.from)?;
        if span.from == span.to || self.interpolation == AnimationInterpolation::Step {
            return Some(from.clone());
        }
        let to = self.values.get(span.to)?;
        if from.len() != to.len() {
            return None;
        }
        Some(
            from.iter()
                .copied()
                .zip(to.iter().copied())
                .map(|(from, to)| from + (to - from) * span.amount)
                .collect(),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AnimationChannel {
    Translation {
        node: usize,
        track: Vec3AnimationTrack,
    },
    Rotation {
        node: usize,
        track: QuatAnimationTrack,
    },
    Scale {
        node: usize,
        track: Vec3AnimationTrack,
    },
    MorphWeights {
        node: usize,
        track: MorphWeightAnimationTrack,
    },
}

impl AnimationChannel {
    pub fn node(&self) -> usize {
        match self {
            Self::Translation { node, .. }
            | Self::Rotation { node, .. }
            | Self::Scale { node, .. }
            | Self::MorphWeights { node, .. } => *node,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Translation { .. } => "translation",
            Self::Rotation { .. } => "rotation",
            Self::Scale { .. } => "scale",
            Self::MorphWeights { .. } => "morph weights",
        }
    }

    fn kind_id(&self) -> u8 {
        match self {
            Self::Translation { .. } => 0,
            Self::Rotation { .. } => 1,
            Self::Scale { .. } => 2,
            Self::MorphWeights { .. } => 3,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<AnimationChannel>,
}

impl AnimationClip {
    pub fn validate(&self, node_count: usize) -> AnimationValidationDiagnostics {
        let mut diagnostics = AnimationValidationDiagnostics::default();
        if !self.duration.is_finite() || self.duration < 0.0 {
            diagnostics
                .errors
                .push("duration must be finite and non-negative".to_string());
        }
        if self.channels.is_empty() {
            diagnostics.errors.push("clip has no channels".to_string());
        }
        let mut targets = HashSet::new();
        if targets.try_reserve(self.channels.len()).is_err() {
            diagnostics
                .errors
                .push("animation validation could not allocate channel target state".to_string());
            return diagnostics;
        }
        for (channel_index, channel) in self.channels.iter().enumerate() {
            if diagnostics.errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                diagnostics.errors.truncate(MODEL_VALIDATION_ERROR_LIMIT);
                break;
            }
            let node = channel.node();
            let label = format!("channel {channel_index} {}", channel.kind());
            if node >= node_count {
                diagnostics
                    .errors
                    .push(format!("{label} references missing node {node}"));
            }
            if !targets.insert((node, channel.kind_id())) {
                diagnostics.errors.push(format!(
                    "{label} duplicates the {kind} channel for node {node}",
                    kind = channel.kind()
                ));
            }
            match channel {
                AnimationChannel::Translation { track, .. }
                | AnimationChannel::Scale { track, .. } => {
                    validate_vec3_track(&label, track, self.duration, &mut diagnostics.errors)
                }
                AnimationChannel::Rotation { track, .. } => {
                    validate_quat_track(&label, track, self.duration, &mut diagnostics.errors)
                }
                AnimationChannel::MorphWeights { track, .. } => {
                    validate_morph_track(&label, track, self.duration, &mut diagnostics.errors)
                }
            }
            diagnostics.errors.truncate(MODEL_VALIDATION_ERROR_LIMIT);
        }
        diagnostics
    }

    pub fn validate_for_model(&self, model: &ModelAsset) -> AnimationValidationDiagnostics {
        let mut diagnostics = self.validate(model.nodes.len());
        for (channel_index, channel) in self.channels.iter().enumerate() {
            if diagnostics.errors.len() >= MODEL_VALIDATION_ERROR_LIMIT {
                diagnostics.errors.truncate(MODEL_VALIDATION_ERROR_LIMIT);
                break;
            }
            let AnimationChannel::MorphWeights { node, track } = channel else {
                continue;
            };
            let Some(node_asset) = model.nodes.get(*node) else {
                continue;
            };
            let expected = node_asset
                .mesh
                .and_then(|mesh| model.meshes.get(mesh))
                .and_then(|mesh| {
                    mesh.primitives
                        .iter()
                        .map(|primitive| primitive.morph_targets.len())
                        .max()
                })
                .unwrap_or(0);
            if track.values.iter().any(|weights| weights.len() != expected) {
                diagnostics.errors.push(format!(
                    "channel {channel_index} morph weights for node {node} must contain {expected} values per key"
                ));
            }
            diagnostics.errors.truncate(MODEL_VALIDATION_ERROR_LIMIT);
        }
        diagnostics
    }

    /// Samples this clip into an existing pose. Channels not present in the
    /// clip retain their current values, allowing callers to begin from the
    /// bind pose or layer clips deliberately.
    pub fn sample(&self, time: f32, pose: &mut ModelPose) -> Result<(), ModelAnimationError> {
        let time = if time.is_finite() {
            time.clamp(0.0, self.duration.max(0.0))
        } else {
            0.0
        };
        for (channel_index, channel) in self.channels.iter().enumerate() {
            let node = channel.node();
            let local = pose
                .local_transforms
                .get_mut(node)
                .ok_or(ModelAnimationError::NodeOutOfRange { node })?;
            match channel {
                AnimationChannel::Translation { track, .. } => {
                    local.translation =
                        track
                            .sample(time)
                            .ok_or_else(|| ModelAnimationError::InvalidTrack {
                                channel: channel_index,
                                reason: "translation keys are missing or mismatched".to_string(),
                            })?;
                }
                AnimationChannel::Rotation { track, .. } => {
                    local.rotation =
                        track
                            .sample(time)
                            .ok_or_else(|| ModelAnimationError::InvalidTrack {
                                channel: channel_index,
                                reason: "rotation keys are missing or mismatched".to_string(),
                            })?;
                }
                AnimationChannel::Scale { track, .. } => {
                    local.scale =
                        track
                            .sample(time)
                            .ok_or_else(|| ModelAnimationError::InvalidTrack {
                                channel: channel_index,
                                reason: "scale keys are missing or mismatched".to_string(),
                            })?;
                }
                AnimationChannel::MorphWeights { track, .. } => {
                    let weights =
                        track
                            .sample(time)
                            .ok_or_else(|| ModelAnimationError::InvalidTrack {
                                channel: channel_index,
                                reason: "morph keys are missing or mismatched".to_string(),
                            })?;
                    let target = pose
                        .morph_weights
                        .get_mut(node)
                        .ok_or(ModelAnimationError::NodeOutOfRange { node })?;
                    if target.len() != weights.len() {
                        return Err(ModelAnimationError::MorphWeightCountMismatch {
                            node,
                            expected: target.len(),
                            actual: weights.len(),
                        });
                    }
                    *target = weights;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnimationValidationDiagnostics {
    pub errors: Vec<String>,
}

impl AnimationValidationDiagnostics {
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
pub struct ModelPose {
    local_transforms: Vec<TransformTrs>,
    morph_weights: Vec<Vec<f32>>,
}

impl ModelPose {
    pub fn from_bind_pose(model: &ModelAsset) -> Self {
        let local_transforms = model
            .nodes
            .iter()
            .map(|node| node.local_transform)
            .collect();
        let morph_weights = model
            .nodes
            .iter()
            .map(|node| {
                if !node.morph_weights.is_empty() {
                    return node.morph_weights.clone();
                }
                vec![0.0; morph_target_count(model, node.mesh)]
            })
            .collect();
        Self {
            local_transforms,
            morph_weights,
        }
    }

    pub fn len(&self) -> usize {
        self.local_transforms.len()
    }

    pub fn is_empty(&self) -> bool {
        self.local_transforms.is_empty()
    }

    pub fn local_transforms(&self) -> &[TransformTrs] {
        &self.local_transforms
    }

    pub fn local(&self, node: usize) -> Option<TransformTrs> {
        self.local_transforms.get(node).copied()
    }

    pub fn local_mut(&mut self, node: usize) -> Option<&mut TransformTrs> {
        self.local_transforms.get_mut(node)
    }

    pub fn morph_weights(&self, node: usize) -> Option<&[f32]> {
        self.morph_weights.get(node).map(Vec::as_slice)
    }

    pub fn morph_weights_mut(&mut self, node: usize) -> Option<&mut [f32]> {
        self.morph_weights.get_mut(node).map(Vec::as_mut_slice)
    }

    pub fn blended(&self, target: &Self, amount: f32) -> Result<Self, ModelAnimationError> {
        if self.local_transforms.len() != target.local_transforms.len() {
            return Err(ModelAnimationError::PoseNodeCountMismatch {
                expected: self.local_transforms.len(),
                actual: target.local_transforms.len(),
            });
        }
        if self.morph_weights.len() != target.morph_weights.len() {
            return Err(ModelAnimationError::PoseNodeCountMismatch {
                expected: self.morph_weights.len(),
                actual: target.morph_weights.len(),
            });
        }
        let amount = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let local_transforms = self
            .local_transforms
            .iter()
            .copied()
            .zip(target.local_transforms.iter().copied())
            .map(|(from, to)| from.interpolated(to, amount))
            .collect();
        let mut morph_weights = Vec::with_capacity(self.morph_weights.len());
        for (node, (from, to)) in self
            .morph_weights
            .iter()
            .zip(target.morph_weights.iter())
            .enumerate()
        {
            if from.len() != to.len() {
                return Err(ModelAnimationError::MorphWeightCountMismatch {
                    node,
                    expected: from.len(),
                    actual: to.len(),
                });
            }
            morph_weights.push(
                from.iter()
                    .copied()
                    .zip(to.iter().copied())
                    .map(|(from, to)| from + (to - from) * amount)
                    .collect(),
            );
        }
        Ok(Self {
            local_transforms,
            morph_weights,
        })
    }

    pub fn global_matrices(&self, model: &ModelAsset) -> Result<Vec<Mat4>, ModelAnimationError> {
        if self.local_transforms.len() != model.nodes.len() {
            return Err(ModelAnimationError::PoseNodeCountMismatch {
                expected: model.nodes.len(),
                actual: self.local_transforms.len(),
            });
        }
        let mut matrices = vec![Mat4::IDENTITY; model.nodes.len()];
        let mut states = vec![0_u8; model.nodes.len()];
        for node in 0..model.nodes.len() {
            resolve_global_matrix(node, model, self, &mut matrices, &mut states)?;
        }
        Ok(matrices)
    }

    pub fn skin_palette(
        &self,
        model: &ModelAsset,
        skin_index: usize,
    ) -> Result<SkinPalette, ModelAnimationError> {
        let skin = model
            .skins
            .get(skin_index)
            .ok_or(ModelAnimationError::SkinOutOfRange { skin: skin_index })?;
        if skin.joints.len() != skin.inverse_bind_matrices.len() {
            return Err(ModelAnimationError::InvalidSkin {
                skin: skin_index,
                reason: format!(
                    "{} joints have {} inverse bind matrices",
                    skin.joints.len(),
                    skin.inverse_bind_matrices.len()
                ),
            });
        }
        let global = self.global_matrices(model)?;
        let mut matrices = Vec::with_capacity(skin.joints.len());
        for (joint, inverse_bind) in skin
            .joints
            .iter()
            .copied()
            .zip(skin.inverse_bind_matrices.iter().copied())
        {
            let joint_matrix = global
                .get(joint)
                .ok_or(ModelAnimationError::NodeOutOfRange { node: joint })?;
            matrices.push(*joint_matrix * inverse_bind);
        }
        Ok(SkinPalette { matrices })
    }
}

/// Model-space joint matrices ready for CPU skinning or renderer upload.
/// Instance/world transforms are intentionally applied after this palette.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinPalette {
    pub matrices: Vec<Mat4>,
}

impl SkinPalette {
    pub fn len(&self) -> usize {
        self.matrices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.matrices.is_empty()
    }

    pub fn as_slice(&self) -> &[Mat4] {
        &self.matrices
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackMode {
    Once,
    #[default]
    Loop,
}

/// Lightweight playback clock. Clips and poses remain caller-owned so one clip
/// can drive many model instances without cloning animation data.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationPlayer {
    time: f32,
    speed: f32,
    mode: PlaybackMode,
    playing: bool,
}

impl AnimationPlayer {
    pub fn new(mode: PlaybackMode) -> Self {
        Self {
            time: 0.0,
            speed: 1.0,
            mode,
            playing: true,
        }
    }

    pub fn time(&self) -> f32 {
        self.time
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed;
        }
    }

    pub fn mode(&self) -> PlaybackMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PlaybackMode) {
        self.mode = mode;
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn restart(&mut self) {
        self.time = 0.0;
        self.playing = true;
    }

    pub fn seek(&mut self, time: f32, duration: f32) {
        if time.is_finite() && duration.is_finite() {
            self.time = time.clamp(0.0, duration.max(0.0));
        }
    }

    pub fn advance(&mut self, dt: f32, duration: f32) {
        if !self.playing || !dt.is_finite() || !duration.is_finite() || duration <= 0.0 {
            return;
        }
        let next = self.time + dt * self.speed;
        match self.mode {
            PlaybackMode::Loop => self.time = next.rem_euclid(duration),
            PlaybackMode::Once => {
                self.time = next.clamp(0.0, duration);
                if next <= 0.0 || next >= duration {
                    self.playing = false;
                }
            }
        }
    }

    pub fn sample(
        &self,
        clip: &AnimationClip,
        pose: &mut ModelPose,
    ) -> Result<(), ModelAnimationError> {
        clip.sample(self.time, pose)
    }

    pub fn advance_and_sample(
        &mut self,
        dt: f32,
        clip: &AnimationClip,
        pose: &mut ModelPose,
    ) -> Result<(), ModelAnimationError> {
        self.advance(dt, clip.duration);
        self.sample(clip, pose)
    }
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        Self::new(PlaybackMode::Loop)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelAnimationError {
    NodeOutOfRange {
        node: usize,
    },
    SkinOutOfRange {
        skin: usize,
    },
    PoseNodeCountMismatch {
        expected: usize,
        actual: usize,
    },
    MorphWeightCountMismatch {
        node: usize,
        expected: usize,
        actual: usize,
    },
    InvalidTrack {
        channel: usize,
        reason: String,
    },
    InvalidHierarchy {
        node: usize,
        reason: String,
    },
    InvalidSkin {
        skin: usize,
        reason: String,
    },
}

impl Display for ModelAnimationError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NodeOutOfRange { node } => write!(formatter, "model node {node} is out of range"),
            Self::SkinOutOfRange { skin } => write!(formatter, "model skin {skin} is out of range"),
            Self::PoseNodeCountMismatch { expected, actual } => {
                write!(formatter, "pose has {actual} nodes, expected {expected}")
            }
            Self::MorphWeightCountMismatch {
                node,
                expected,
                actual,
            } => write!(
                formatter,
                "pose node {node} has {actual} morph weights, expected {expected}"
            ),
            Self::InvalidTrack { channel, reason } => {
                write!(
                    formatter,
                    "animation channel {channel} is invalid: {reason}"
                )
            }
            Self::InvalidHierarchy { node, reason } => {
                write!(
                    formatter,
                    "model hierarchy is invalid at node {node}: {reason}"
                )
            }
            Self::InvalidSkin { skin, reason } => {
                write!(formatter, "model skin {skin} is invalid: {reason}")
            }
        }
    }
}

impl Error for ModelAnimationError {}

#[derive(Clone, Copy)]
struct SampleSpan {
    from: usize,
    to: usize,
    amount: f32,
}

fn sample_span(times: &[f32], time: f32) -> Option<SampleSpan> {
    let first = *times.first()?;
    if times.len() == 1 || !time.is_finite() || time <= first {
        return Some(SampleSpan {
            from: 0,
            to: 0,
            amount: 0.0,
        });
    }
    let last_index = times.len() - 1;
    if time >= times[last_index] {
        return Some(SampleSpan {
            from: last_index,
            to: last_index,
            amount: 0.0,
        });
    }
    let to = times.partition_point(|key| *key <= time);
    let from = to - 1;
    let duration = times[to] - times[from];
    let amount = if duration > 0.0 {
        ((time - times[from]) / duration).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some(SampleSpan { from, to, amount })
}

fn validate_times(
    label: &str,
    times: &[f32],
    value_count: usize,
    duration: f32,
    errors: &mut Vec<String>,
) {
    if times.is_empty() {
        errors.push(format!("{label} has no keys"));
    }
    if times.len() != value_count {
        errors.push(format!(
            "{label} has {} key times and {value_count} values",
            times.len()
        ));
    }
    if times.iter().any(|time| !time.is_finite() || *time < 0.0) {
        errors.push(format!("{label} key times must be finite and non-negative"));
    }
    if times.windows(2).any(|window| window[0] >= window[1]) {
        errors.push(format!("{label} key times must be strictly increasing"));
    }
    if duration.is_finite()
        && let Some(last) = times.last()
        && *last > duration + 0.000_001
    {
        errors.push(format!(
            "{label} final key at {last} exceeds clip duration {duration}"
        ));
    }
}

fn validate_vec3_track(
    label: &str,
    track: &Vec3AnimationTrack,
    duration: f32,
    errors: &mut Vec<String>,
) {
    validate_times(label, &track.times, track.values.len(), duration, errors);
    if track.values.iter().any(|value| !value.is_finite()) {
        errors.push(format!("{label} contains non-finite values"));
    }
}

fn validate_quat_track(
    label: &str,
    track: &QuatAnimationTrack,
    duration: f32,
    errors: &mut Vec<String>,
) {
    validate_times(label, &track.times, track.values.len(), duration, errors);
    if track
        .values
        .iter()
        .any(|value| !value.is_finite() || value.len_squared() <= 0.000_000_000_001)
    {
        errors.push(format!("{label} contains invalid rotations"));
    }
}

fn validate_morph_track(
    label: &str,
    track: &MorphWeightAnimationTrack,
    duration: f32,
    errors: &mut Vec<String>,
) {
    validate_times(label, &track.times, track.values.len(), duration, errors);
    let expected = track.values.first().map_or(0, Vec::len);
    if expected == 0 {
        errors.push(format!("{label} has no target weights"));
    }
    if track.values.iter().any(|values| values.len() != expected) {
        errors.push(format!("{label} keys do not share a morph target count"));
    }
    if track
        .values
        .iter()
        .flatten()
        .any(|value| !value.is_finite())
    {
        errors.push(format!("{label} contains non-finite weights"));
    }
}

fn morph_target_count(model: &ModelAsset, mesh: Option<usize>) -> usize {
    mesh.and_then(|mesh| model.meshes.get(mesh))
        .and_then(|mesh| {
            mesh.primitives
                .iter()
                .map(|primitive| primitive.morph_targets.len())
                .max()
        })
        .unwrap_or(0)
}

fn resolve_global_matrix(
    node: usize,
    model: &ModelAsset,
    pose: &ModelPose,
    matrices: &mut [Mat4],
    states: &mut [u8],
) -> Result<Mat4, ModelAnimationError> {
    match states[node] {
        1 => {
            return Err(ModelAnimationError::InvalidHierarchy {
                node,
                reason: "parent cycle".to_string(),
            });
        }
        2 => return Ok(matrices[node]),
        _ => {}
    }
    states[node] = 1;
    let local = pose.local_transforms[node].matrix();
    let global = if let Some(parent) = model.nodes[node].parent {
        if parent >= model.nodes.len() {
            return Err(ModelAnimationError::InvalidHierarchy {
                node,
                reason: format!("parent {parent} is out of range"),
            });
        }
        resolve_global_matrix(parent, model, pose, matrices, states)? * local
    } else {
        local
    };
    matrices[node] = global;
    states[node] = 2;
    Ok(global)
}

#[cfg(test)]
mod tests {
    use super::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationPlayer, ModelPose,
        MorphWeightAnimationTrack, PlaybackMode, QuatAnimationTrack, Vec3AnimationTrack,
    };
    use crate::model::{
        ModelAsset, ModelMeshAsset, ModelNodeAsset, ModelPrimitiveAsset, MorphTargetAsset,
        SkinAsset, TransformTrs,
    };
    use crate::{Mat4, Quat, Vec3};

    fn model_with_child_first() -> ModelAsset {
        ModelAsset {
            nodes: vec![
                ModelNodeAsset {
                    name: "child".to_string(),
                    parent: Some(1),
                    local_transform: TransformTrs {
                        translation: Vec3::Y,
                        ..TransformTrs::default()
                    },
                    ..ModelNodeAsset::default()
                },
                ModelNodeAsset {
                    name: "root".to_string(),
                    local_transform: TransformTrs {
                        translation: Vec3::X,
                        ..TransformTrs::default()
                    },
                    ..ModelNodeAsset::default()
                },
            ],
            meshes: vec![ModelMeshAsset {
                primitives: vec![ModelPrimitiveAsset {
                    morph_targets: vec![MorphTargetAsset {
                        position_deltas: vec![Vec3::ZERO],
                        ..MorphTargetAsset::default()
                    }],
                    ..ModelPrimitiveAsset::default()
                }],
                ..ModelMeshAsset::default()
            }],
            ..ModelAsset::default()
        }
    }

    #[test]
    fn clip_samples_linear_translation_quaternion_rotation_and_morphs() {
        let mut model = model_with_child_first();
        model.nodes[0].mesh = Some(0);
        let clip = AnimationClip {
            name: "reach".to_string(),
            duration: 1.0,
            channels: vec![
                AnimationChannel::Translation {
                    node: 0,
                    track: Vec3AnimationTrack::linear(
                        vec![0.0, 1.0],
                        vec![Vec3::Y, Vec3::new(0.0, 3.0, 0.0)],
                    ),
                },
                AnimationChannel::Rotation {
                    node: 0,
                    track: QuatAnimationTrack::linear(
                        vec![0.0, 1.0],
                        vec![
                            Quat::IDENTITY,
                            Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2),
                        ],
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
        };
        let mut pose = ModelPose::from_bind_pose(&model);

        clip.sample(0.5, &mut pose).unwrap();

        assert!((pose.local(0).unwrap().translation.y - 2.0).abs() < 0.0001);
        let rotated = pose.local(0).unwrap().rotation.rotate_vector(Vec3::Z);
        assert!(
            (rotated
                - Vec3::new(
                    std::f32::consts::FRAC_1_SQRT_2,
                    0.0,
                    std::f32::consts::FRAC_1_SQRT_2,
                ))
            .len()
                < 0.0001
        );
        assert_eq!(pose.morph_weights(0), Some([0.5].as_slice()));
        assert!(clip.validate_for_model(&model).is_ok());
    }

    #[test]
    fn step_tracks_hold_previous_value() {
        let track = Vec3AnimationTrack {
            times: vec![0.0, 1.0],
            values: vec![Vec3::ZERO, Vec3::X],
            interpolation: AnimationInterpolation::Step,
        };

        assert_eq!(track.sample(0.999), Some(Vec3::ZERO));
        assert_eq!(track.sample(1.0), Some(Vec3::X));
    }

    #[test]
    fn global_pose_handles_nodes_not_stored_parent_first() {
        let model = model_with_child_first();
        let pose = ModelPose::from_bind_pose(&model);

        let matrices = pose.global_matrices(&model).unwrap();
        let child = matrices[0].transform_point(Vec3::ZERO);

        assert_eq!(
            Vec3::new(child[0], child[1], child[2]),
            Vec3::new(1.0, 1.0, 0.0)
        );
    }

    #[test]
    fn skin_palette_combines_global_pose_with_inverse_bind() {
        let mut model = model_with_child_first();
        model.skins.push(SkinAsset {
            joints: vec![0],
            inverse_bind_matrices: vec![Mat4::translation(Vec3::new(0.0, -1.0, 0.0))],
            ..SkinAsset::default()
        });
        let pose = ModelPose::from_bind_pose(&model);

        let palette = pose.skin_palette(&model, 0).unwrap();
        let joint_origin = palette.matrices[0].transform_point(Vec3::ZERO);

        assert_eq!(
            Vec3::new(joint_origin[0], joint_origin[1], joint_origin[2]),
            Vec3::X
        );
    }

    #[test]
    fn player_loops_and_once_mode_stops_at_end() {
        let mut looping = AnimationPlayer::new(PlaybackMode::Loop);
        looping.advance(1.25, 1.0);
        assert!((looping.time() - 0.25).abs() < 0.0001);

        let mut once = AnimationPlayer::new(PlaybackMode::Once);
        once.advance(1.25, 1.0);
        assert_eq!(once.time(), 1.0);
        assert!(!once.is_playing());
    }

    #[test]
    fn validation_reports_duplicate_channels_and_mismatched_morph_counts() {
        let model = model_with_child_first();
        let clip = AnimationClip {
            duration: 1.0,
            channels: vec![
                AnimationChannel::Translation {
                    node: 0,
                    track: Vec3AnimationTrack::linear(vec![0.0], vec![Vec3::ZERO]),
                },
                AnimationChannel::Translation {
                    node: 0,
                    track: Vec3AnimationTrack::linear(vec![0.0], vec![Vec3::ZERO]),
                },
                AnimationChannel::MorphWeights {
                    node: 0,
                    track: MorphWeightAnimationTrack::linear(
                        vec![0.0, 1.0],
                        vec![vec![0.0, 0.0], vec![1.0, 1.0]],
                    ),
                },
            ],
            ..AnimationClip::default()
        };

        let diagnostics = clip.validate_for_model(&model);

        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("duplicates"))
        );
        assert!(
            diagnostics
                .errors
                .iter()
                .any(|error| error.contains("must contain 0 values"))
        );
    }
}
