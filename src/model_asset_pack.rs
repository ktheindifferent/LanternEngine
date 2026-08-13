//! Versioned, deterministic storage for offline-authored [`ModelAsset`] data.
//!
//! A pack contains the complete renderer-neutral model graph. Texture fields
//! retain their asset IDs and UV channels; decoded image bytes remain owned by
//! Lantern's texture asset pipeline rather than being duplicated in the model.

use std::error::Error;
use std::fmt::{Display, Formatter};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::model::{
    ModelAsset, ModelMeshAsset, ModelNodeAsset, ModelPrimitiveAsset, ModelVertex, MorphTargetAsset,
    PbrAlphaMode, PbrMaterialAsset, PbrTextureRef, SkinAsset, TransformTrs,
};
use crate::model_animation::{
    AnimationChannel, AnimationClip, AnimationInterpolation, MorphWeightAnimationTrack,
    QuatAnimationTrack, Vec3AnimationTrack,
};
use crate::{Mat4, Quat, Vec2, Vec3};

/// Current on-disk revision of Lantern's model asset pack.
pub const MODEL_ASSET_PACK_VERSION: u32 = 1;

/// Conventional filename extension for Lantern model asset packs.
pub const MODEL_ASSET_PACK_EXTENSION: &str = "lmodel";

const MAGIC: [u8; 8] = *b"LANTMODL";
const HEADER_SIZE: usize = 32;
const FLAGS: u32 = 0;
const NONE_INDEX: u32 = u32::MAX;
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Defensive budgets applied before allocations while loading untrusted packs.
///
/// The defaults accommodate production character assets while bounding both
/// encoded bytes and cumulative nested collection sizes. Applications may use
/// a smaller value for known asset classes or a deliberately larger value for
/// trusted offline conversion tools.
///
/// `max_string_bytes` is per string. `max_total_string_bytes` and every field
/// named for nested data (primitives, vertices, indices, morph targets/deltas,
/// skin joints, animation channels/keys, and morph weights) are cumulative
/// across the whole model. Nodes, meshes, materials, skins, and animations are
/// top-level collection limits. `max_pack_bytes` includes the 32-byte header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelAssetPackLimits {
    pub max_pack_bytes: usize,
    pub max_string_bytes: usize,
    pub max_total_string_bytes: usize,
    pub max_nodes: usize,
    pub max_meshes: usize,
    pub max_primitives: usize,
    pub max_materials: usize,
    pub max_skins: usize,
    pub max_vertices: usize,
    pub max_indices: usize,
    pub max_morph_targets: usize,
    pub max_morph_deltas: usize,
    pub max_skin_joints: usize,
    pub max_animations: usize,
    pub max_animation_channels: usize,
    pub max_animation_keys: usize,
    pub max_morph_weight_values: usize,
}

impl Default for ModelAssetPackLimits {
    fn default() -> Self {
        Self {
            max_pack_bytes: 512 * 1024 * 1024,
            max_string_bytes: 1024 * 1024,
            max_total_string_bytes: 16 * 1024 * 1024,
            max_nodes: 131_072,
            max_meshes: 131_072,
            max_primitives: 1_048_576,
            max_materials: 65_536,
            max_skins: 65_536,
            max_vertices: 4_194_304,
            max_indices: 16_777_216,
            max_morph_targets: 1_048_576,
            max_morph_deltas: 16_777_216,
            max_skin_joints: 1_048_576,
            max_animations: 65_536,
            max_animation_channels: 1_048_576,
            max_animation_keys: 16_777_216,
            max_morph_weight_values: 67_108_864,
        }
    }
}

/// Failure produced while encoding, decoding, reading, or writing a model pack.
#[derive(Debug)]
pub enum ModelAssetPackError {
    Io {
        operation: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    InvalidMagic,
    UnsupportedVersion {
        found: u32,
        supported: u32,
    },
    UnsupportedFlags {
        flags: u32,
    },
    TruncatedHeader {
        actual: usize,
        required: usize,
    },
    PayloadLengthMismatch {
        declared: u64,
        actual: usize,
    },
    ChecksumMismatch {
        expected: u64,
        actual: u64,
    },
    UnexpectedEnd {
        context: String,
        offset: usize,
        needed: usize,
        remaining: usize,
    },
    TrailingPayload {
        offset: usize,
        remaining: usize,
    },
    InvalidUtf8 {
        context: String,
        offset: usize,
    },
    InvalidTag {
        context: String,
        offset: usize,
        value: u8,
    },
    IndexEncodingOverflow {
        context: String,
        value: usize,
    },
    LengthEncodingOverflow {
        context: String,
        value: usize,
    },
    LimitExceeded {
        resource: &'static str,
        actual: usize,
        limit: usize,
    },
    ArithmeticOverflow {
        context: &'static str,
    },
    AllocationFailed {
        resource: String,
        count: usize,
    },
    InvalidModel {
        errors: Vec<String>,
    },
}

impl ModelAssetPackError {
    /// Returns model-validation diagnostics when a structurally decoded pack
    /// contains invalid finite values, topology, hierarchy, or references.
    pub fn validation_errors(&self) -> Option<&[String]> {
        match self {
            Self::InvalidModel { errors } => Some(errors),
            _ => None,
        }
    }
}

impl Display for ModelAssetPackError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io {
                operation,
                path,
                source,
            } => write!(
                formatter,
                "could not {operation} model pack '{}': {source}",
                path.display()
            ),
            Self::InvalidMagic => write!(formatter, "model pack has an invalid magic header"),
            Self::UnsupportedVersion { found, supported } => write!(
                formatter,
                "model pack version {found} is unsupported; this Lantern build supports {supported}"
            ),
            Self::UnsupportedFlags { flags } => {
                write!(formatter, "model pack uses unsupported flags 0x{flags:08x}")
            }
            Self::TruncatedHeader { actual, required } => write!(
                formatter,
                "model pack header is truncated: found {actual} bytes, need {required}"
            ),
            Self::PayloadLengthMismatch { declared, actual } => write!(
                formatter,
                "model pack declares {declared} payload bytes but contains {actual}"
            ),
            Self::ChecksumMismatch { expected, actual } => write!(
                formatter,
                "model pack payload checksum mismatch: expected {expected:016x}, computed {actual:016x}"
            ),
            Self::UnexpectedEnd {
                context,
                offset,
                needed,
                remaining,
            } => write!(
                formatter,
                "model pack ended while reading {context} at payload byte {offset}: need {needed} bytes, have {remaining}"
            ),
            Self::TrailingPayload { offset, remaining } => write!(
                formatter,
                "model pack has {remaining} trailing payload bytes after byte {offset}"
            ),
            Self::InvalidUtf8 { context, offset } => write!(
                formatter,
                "model pack {context} at payload byte {offset} is not valid UTF-8"
            ),
            Self::InvalidTag {
                context,
                offset,
                value,
            } => write!(
                formatter,
                "model pack {context} at payload byte {offset} has unknown tag {value}"
            ),
            Self::IndexEncodingOverflow { context, value } => write!(
                formatter,
                "model pack {context} index {value} cannot be represented by the version-1 format"
            ),
            Self::LengthEncodingOverflow { context, value } => write!(
                formatter,
                "model pack {context} length {value} cannot be represented by the version-1 format"
            ),
            Self::LimitExceeded {
                resource,
                actual,
                limit,
            } => write!(
                formatter,
                "model pack {resource} count/size {actual} exceeds configured limit {limit}"
            ),
            Self::ArithmeticOverflow { context } => {
                write!(
                    formatter,
                    "model pack {context} overflowed host size limits"
                )
            }
            Self::AllocationFailed { resource, count } => write!(
                formatter,
                "model pack could not reserve storage for {count} {resource}"
            ),
            Self::InvalidModel { errors } => write!(
                formatter,
                "model pack contains an invalid model:\n{}",
                errors.join("\n")
            ),
        }
    }
}

impl Error for ModelAssetPackError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Encodes a validated model using [`ModelAssetPackLimits::default`].
pub fn encode_model_asset_pack(model: &ModelAsset) -> Result<Vec<u8>, ModelAssetPackError> {
    encode_model_asset_pack_with_limits(model, ModelAssetPackLimits::default())
}

/// Encodes a validated model using deterministic little-endian version-1 data.
pub fn encode_model_asset_pack_with_limits(
    model: &ModelAsset,
    limits: ModelAssetPackLimits,
) -> Result<Vec<u8>, ModelAssetPackError> {
    enforce_model_limits(model, limits)?;
    require_valid_model(model)?;
    let payload = encode_payload(model, limits)?;
    finish_pack(payload, limits)
}

/// Decodes and validates a model using [`ModelAssetPackLimits::default`].
pub fn decode_model_asset_pack(bytes: &[u8]) -> Result<ModelAsset, ModelAssetPackError> {
    decode_model_asset_pack_with_limits(bytes, ModelAssetPackLimits::default())
}

/// Decodes a model pack while applying allocation budgets before every nested
/// collection is allocated. The returned model has passed [`ModelAsset::validate`].
pub fn decode_model_asset_pack_with_limits(
    bytes: &[u8],
    limits: ModelAssetPackLimits,
) -> Result<ModelAsset, ModelAssetPackError> {
    check_limit("pack bytes", bytes.len(), limits.max_pack_bytes)?;
    if bytes.len() < HEADER_SIZE {
        return Err(ModelAssetPackError::TruncatedHeader {
            actual: bytes.len(),
            required: HEADER_SIZE,
        });
    }
    if bytes[..MAGIC.len()] != MAGIC {
        return Err(ModelAssetPackError::InvalidMagic);
    }
    let version = header_u32(bytes, 8);
    if version != MODEL_ASSET_PACK_VERSION {
        return Err(ModelAssetPackError::UnsupportedVersion {
            found: version,
            supported: MODEL_ASSET_PACK_VERSION,
        });
    }
    let flags = header_u32(bytes, 12);
    if flags != FLAGS {
        return Err(ModelAssetPackError::UnsupportedFlags { flags });
    }
    let declared = header_u64(bytes, 16);
    let payload = &bytes[HEADER_SIZE..];
    if declared != payload.len() as u64 {
        return Err(ModelAssetPackError::PayloadLengthMismatch {
            declared,
            actual: payload.len(),
        });
    }
    let expected_checksum = header_u64(bytes, 24);
    let actual_checksum = checksum(payload);
    if expected_checksum != actual_checksum {
        return Err(ModelAssetPackError::ChecksumMismatch {
            expected: expected_checksum,
            actual: actual_checksum,
        });
    }

    let mut reader = PayloadReader::new(payload, limits);
    let model = reader.model()?;
    if reader.remaining() != 0 {
        return Err(ModelAssetPackError::TrailingPayload {
            offset: reader.offset,
            remaining: reader.remaining(),
        });
    }
    require_valid_model(&model)?;
    Ok(model)
}

/// Writes a deterministic pack to disk using default defensive limits.
///
/// This creates/truncates `path` directly. Offline tools that require atomic
/// replacement should write a staging file and rename it after this succeeds.
pub fn write_model_asset_pack(
    path: impl AsRef<Path>,
    model: &ModelAsset,
) -> Result<(), ModelAssetPackError> {
    write_model_asset_pack_with_limits(path, model, ModelAssetPackLimits::default())
}

/// Writes a deterministic pack to disk using caller-supplied limits.
pub fn write_model_asset_pack_with_limits(
    path: impl AsRef<Path>,
    model: &ModelAsset,
    limits: ModelAssetPackLimits,
) -> Result<(), ModelAssetPackError> {
    let bytes = encode_model_asset_pack_with_limits(model, limits)?;
    let path = path.as_ref();
    let mut file = File::create(path).map_err(|source| ModelAssetPackError::Io {
        operation: "create",
        path: path.to_path_buf(),
        source,
    })?;
    file.write_all(&bytes)
        .map_err(|source| ModelAssetPackError::Io {
            operation: "write",
            path: path.to_path_buf(),
            source,
        })
}

/// Loads and validates a pack from disk using default defensive limits.
///
/// Browser/wasm asset transports should use [`decode_model_asset_pack`] on
/// their fetched bytes instead of relying on a native filesystem.
pub fn load_model_asset_pack(path: impl AsRef<Path>) -> Result<ModelAsset, ModelAssetPackError> {
    load_model_asset_pack_with_limits(path, ModelAssetPackLimits::default())
}

/// Loads a pack without ever reading more than `max_pack_bytes + 1` bytes.
pub fn load_model_asset_pack_with_limits(
    path: impl AsRef<Path>,
    limits: ModelAssetPackLimits,
) -> Result<ModelAsset, ModelAssetPackError> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|source| ModelAssetPackError::Io {
        operation: "open",
        path: path.to_path_buf(),
        source,
    })?;
    let hinted_length = file
        .metadata()
        .map_err(|source| ModelAssetPackError::Io {
            operation: "inspect",
            path: path.to_path_buf(),
            source,
        })?
        .len();
    if hinted_length > limits.max_pack_bytes as u64 {
        return Err(ModelAssetPackError::LimitExceeded {
            resource: "pack bytes",
            actual: usize::try_from(hinted_length).unwrap_or(usize::MAX),
            limit: limits.max_pack_bytes,
        });
    }

    let read_limit = limits.max_pack_bytes.saturating_add(1) as u64;
    let mut bytes = reserved_vec("pack bytes", hinted_length as usize)?;
    file.take(read_limit)
        .read_to_end(&mut bytes)
        .map_err(|source| ModelAssetPackError::Io {
            operation: "read",
            path: path.to_path_buf(),
            source,
        })?;
    check_limit("pack bytes", bytes.len(), limits.max_pack_bytes)?;
    decode_model_asset_pack_with_limits(&bytes, limits)
}

fn require_valid_model(model: &ModelAsset) -> Result<(), ModelAssetPackError> {
    let diagnostics = model.validate();
    if diagnostics.is_ok() {
        Ok(())
    } else {
        Err(ModelAssetPackError::InvalidModel {
            errors: diagnostics.errors,
        })
    }
}

fn check_limit(
    resource: &'static str,
    actual: usize,
    limit: usize,
) -> Result<(), ModelAssetPackError> {
    if actual > limit {
        Err(ModelAssetPackError::LimitExceeded {
            resource,
            actual,
            limit,
        })
    } else {
        Ok(())
    }
}

fn checked_charge(
    resource: &'static str,
    total: &mut usize,
    amount: usize,
    limit: usize,
) -> Result<(), ModelAssetPackError> {
    let actual = total
        .checked_add(amount)
        .ok_or(ModelAssetPackError::ArithmeticOverflow { context: resource })?;
    check_limit(resource, actual, limit)?;
    *total = actual;
    Ok(())
}

fn header_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("checked header"),
    )
}

fn header_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .expect("checked header"),
    )
}

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

fn finish_pack(
    payload: Vec<u8>,
    limits: ModelAssetPackLimits,
) -> Result<Vec<u8>, ModelAssetPackError> {
    let total =
        HEADER_SIZE
            .checked_add(payload.len())
            .ok_or(ModelAssetPackError::ArithmeticOverflow {
                context: "encoded byte count",
            })?;
    check_limit("pack bytes", total, limits.max_pack_bytes)?;
    let payload_len =
        u64::try_from(payload.len()).map_err(|_| ModelAssetPackError::ArithmeticOverflow {
            context: "payload byte count",
        })?;
    let mut bytes = reserved_vec("encoded pack bytes", total)?;
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&MODEL_ASSET_PACK_VERSION.to_le_bytes());
    bytes.extend_from_slice(&FLAGS.to_le_bytes());
    bytes.extend_from_slice(&payload_len.to_le_bytes());
    bytes.extend_from_slice(&checksum(&payload).to_le_bytes());
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}

#[derive(Default)]
struct PackTotals {
    string_bytes: usize,
    primitives: usize,
    vertices: usize,
    indices: usize,
    morph_targets: usize,
    morph_deltas: usize,
    skin_joints: usize,
    inverse_bind_matrices: usize,
    animation_channels: usize,
    animation_keys: usize,
    morph_weight_values: usize,
}

fn reserved_vec<T>(resource: &str, count: usize) -> Result<Vec<T>, ModelAssetPackError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| ModelAssetPackError::AllocationFailed {
            resource: resource.to_string(),
            count,
        })?;
    Ok(values)
}

fn enforce_model_limits(
    model: &ModelAsset,
    limits: ModelAssetPackLimits,
) -> Result<(), ModelAssetPackError> {
    if limits.max_pack_bytes < HEADER_SIZE {
        return Err(ModelAssetPackError::LimitExceeded {
            resource: "pack bytes",
            actual: HEADER_SIZE,
            limit: limits.max_pack_bytes,
        });
    }
    check_limit("nodes", model.nodes.len(), limits.max_nodes)?;
    check_limit("meshes", model.meshes.len(), limits.max_meshes)?;
    check_limit("materials", model.materials.len(), limits.max_materials)?;
    check_limit("skins", model.skins.len(), limits.max_skins)?;
    check_limit("animations", model.animations.len(), limits.max_animations)?;

    let mut totals = PackTotals::default();
    charge_string(&mut totals, &model.name, limits)?;
    for node in &model.nodes {
        charge_string(&mut totals, &node.name, limits)?;
        checked_charge(
            "morph weight values",
            &mut totals.morph_weight_values,
            node.morph_weights.len(),
            limits.max_morph_weight_values,
        )?;
    }
    for mesh in &model.meshes {
        charge_string(&mut totals, &mesh.name, limits)?;
        checked_charge(
            "primitives",
            &mut totals.primitives,
            mesh.primitives.len(),
            limits.max_primitives,
        )?;
        for primitive in &mesh.primitives {
            checked_charge(
                "vertices",
                &mut totals.vertices,
                primitive.vertices.len(),
                limits.max_vertices,
            )?;
            checked_charge(
                "indices",
                &mut totals.indices,
                primitive.indices.len(),
                limits.max_indices,
            )?;
            checked_charge(
                "morph targets",
                &mut totals.morph_targets,
                primitive.morph_targets.len(),
                limits.max_morph_targets,
            )?;
            for target in &primitive.morph_targets {
                charge_string(&mut totals, &target.name, limits)?;
                for deltas in [
                    &target.position_deltas,
                    &target.normal_deltas,
                    &target.tangent_deltas,
                ] {
                    checked_charge(
                        "morph deltas",
                        &mut totals.morph_deltas,
                        deltas.len(),
                        limits.max_morph_deltas,
                    )?;
                }
            }
        }
    }
    for material in &model.materials {
        charge_string(&mut totals, &material.name, limits)?;
        for texture in material_textures(material).into_iter().flatten() {
            charge_string(&mut totals, &texture.asset_id, limits)?;
        }
    }
    for skin in &model.skins {
        charge_string(&mut totals, &skin.name, limits)?;
        checked_charge(
            "skin joints",
            &mut totals.skin_joints,
            skin.joints.len(),
            limits.max_skin_joints,
        )?;
        check_limit(
            "inverse bind matrices",
            skin.inverse_bind_matrices.len(),
            limits.max_skin_joints,
        )?;
        checked_charge(
            "inverse bind matrices",
            &mut totals.inverse_bind_matrices,
            skin.inverse_bind_matrices.len(),
            limits.max_skin_joints,
        )?;
    }
    for animation in &model.animations {
        charge_string(&mut totals, &animation.name, limits)?;
        checked_charge(
            "animation channels",
            &mut totals.animation_channels,
            animation.channels.len(),
            limits.max_animation_channels,
        )?;
        for channel in &animation.channels {
            match channel {
                AnimationChannel::Translation { track, .. }
                | AnimationChannel::Scale { track, .. } => charge_animation_keys(
                    &mut totals,
                    track.times.len(),
                    track.values.len(),
                    limits,
                )?,
                AnimationChannel::Rotation { track, .. } => charge_animation_keys(
                    &mut totals,
                    track.times.len(),
                    track.values.len(),
                    limits,
                )?,
                AnimationChannel::MorphWeights { track, .. } => {
                    charge_animation_keys(
                        &mut totals,
                        track.times.len(),
                        track.values.len(),
                        limits,
                    )?;
                    for weights in &track.values {
                        checked_charge(
                            "morph weight values",
                            &mut totals.morph_weight_values,
                            weights.len(),
                            limits.max_morph_weight_values,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn charge_string(
    totals: &mut PackTotals,
    value: &str,
    limits: ModelAssetPackLimits,
) -> Result<(), ModelAssetPackError> {
    check_limit("single string bytes", value.len(), limits.max_string_bytes)?;
    checked_charge(
        "total string bytes",
        &mut totals.string_bytes,
        value.len(),
        limits.max_total_string_bytes,
    )
}

fn charge_animation_keys(
    totals: &mut PackTotals,
    time_count: usize,
    value_count: usize,
    limits: ModelAssetPackLimits,
) -> Result<(), ModelAssetPackError> {
    check_limit("animation key times", time_count, limits.max_animation_keys)?;
    check_limit(
        "animation key values",
        value_count,
        limits.max_animation_keys,
    )?;
    checked_charge(
        "animation keys",
        &mut totals.animation_keys,
        time_count.max(value_count),
        limits.max_animation_keys,
    )
}

fn material_textures(material: &PbrMaterialAsset) -> [Option<&PbrTextureRef>; 5] {
    [
        material.base_color_texture.as_ref(),
        material.metallic_roughness_texture.as_ref(),
        material.normal_texture.as_ref(),
        material.occlusion_texture.as_ref(),
        material.emissive_texture.as_ref(),
    ]
}

fn encode_payload(
    model: &ModelAsset,
    limits: ModelAssetPackLimits,
) -> Result<Vec<u8>, ModelAssetPackError> {
    let mut writer = PayloadWriter::new(limits)?;
    writer.model(model)?;
    Ok(writer.bytes)
}

struct PayloadWriter {
    bytes: Vec<u8>,
    max_payload_bytes: usize,
}

struct PayloadReader<'a> {
    bytes: &'a [u8],
    offset: usize,
    limits: ModelAssetPackLimits,
    totals: PackTotals,
}

impl<'a> PayloadReader<'a> {
    fn new(bytes: &'a [u8], limits: ModelAssetPackLimits) -> Self {
        Self {
            bytes,
            offset: 0,
            limits,
            totals: PackTotals::default(),
        }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn raw(&mut self, context: &str, length: usize) -> Result<&'a [u8], ModelAssetPackError> {
        let remaining = self.remaining();
        if length > remaining {
            return Err(ModelAssetPackError::UnexpectedEnd {
                context: context.to_string(),
                offset: self.offset,
                needed: length,
                remaining,
            });
        }
        let start = self.offset;
        self.offset += length;
        Ok(&self.bytes[start..self.offset])
    }

    fn u8(&mut self, context: &str) -> Result<u8, ModelAssetPackError> {
        Ok(self.raw(context, 1)?[0])
    }

    fn boolean(&mut self, context: &str) -> Result<bool, ModelAssetPackError> {
        let offset = self.offset;
        match self.u8(context)? {
            0 => Ok(false),
            1 => Ok(true),
            value => Err(ModelAssetPackError::InvalidTag {
                context: context.to_string(),
                offset,
                value,
            }),
        }
    }

    fn u16(&mut self, context: &str) -> Result<u16, ModelAssetPackError> {
        Ok(u16::from_le_bytes(
            self.raw(context, 2)?.try_into().expect("checked payload"),
        ))
    }

    fn u32(&mut self, context: &str) -> Result<u32, ModelAssetPackError> {
        Ok(u32::from_le_bytes(
            self.raw(context, 4)?.try_into().expect("checked payload"),
        ))
    }

    fn f32(&mut self, context: &str) -> Result<f32, ModelAssetPackError> {
        Ok(f32::from_bits(self.u32(context)?))
    }

    fn count(
        &mut self,
        context: &str,
        resource: &'static str,
        limit: usize,
    ) -> Result<usize, ModelAssetPackError> {
        let count = self.u32(context)? as usize;
        check_limit(resource, count, limit)?;
        Ok(count)
    }

    fn ensure_minimum_bytes(
        &self,
        context: &str,
        count: usize,
        bytes_per_item: usize,
    ) -> Result<(), ModelAssetPackError> {
        let needed =
            count
                .checked_mul(bytes_per_item)
                .ok_or(ModelAssetPackError::ArithmeticOverflow {
                    context: "declared collection byte count",
                })?;
        let remaining = self.remaining();
        if needed > remaining {
            Err(ModelAssetPackError::UnexpectedEnd {
                context: format!("{context} minimum encoded data"),
                offset: self.offset,
                needed,
                remaining,
            })
        } else {
            Ok(())
        }
    }

    fn cumulative_count(
        &mut self,
        context: &str,
        resource: &'static str,
        total: fn(&mut PackTotals) -> &mut usize,
        limit: usize,
    ) -> Result<usize, ModelAssetPackError> {
        let count = self.u32(context)? as usize;
        checked_charge(resource, total(&mut self.totals), count, limit)?;
        Ok(count)
    }

    fn index(&mut self, context: &str) -> Result<usize, ModelAssetPackError> {
        Ok(self.u32(context)? as usize)
    }

    fn optional_index(&mut self, context: &str) -> Result<Option<usize>, ModelAssetPackError> {
        let value = self.u32(context)?;
        Ok((value != NONE_INDEX).then_some(value as usize))
    }

    fn string(&mut self, context: &str) -> Result<String, ModelAssetPackError> {
        let length = self.count(
            &format!("{context} length"),
            "single string bytes",
            self.limits.max_string_bytes,
        )?;
        checked_charge(
            "total string bytes",
            &mut self.totals.string_bytes,
            length,
            self.limits.max_total_string_bytes,
        )?;
        let offset = self.offset;
        let bytes = self.raw(context, length)?;
        let text = std::str::from_utf8(bytes).map_err(|_| ModelAssetPackError::InvalidUtf8 {
            context: context.to_string(),
            offset,
        })?;
        let mut owned = String::new();
        owned
            .try_reserve_exact(length)
            .map_err(|_| ModelAssetPackError::AllocationFailed {
                resource: context.to_string(),
                count: length,
            })?;
        owned.push_str(text);
        Ok(owned)
    }

    fn vec2(&mut self, context: &str) -> Result<Vec2, ModelAssetPackError> {
        Ok(Vec2::new(self.f32(context)?, self.f32(context)?))
    }

    fn vec3(&mut self, context: &str) -> Result<Vec3, ModelAssetPackError> {
        Ok(Vec3::new(
            self.f32(context)?,
            self.f32(context)?,
            self.f32(context)?,
        ))
    }

    fn quat(&mut self, context: &str) -> Result<Quat, ModelAssetPackError> {
        Ok(Quat::new(
            self.f32(context)?,
            self.f32(context)?,
            self.f32(context)?,
            self.f32(context)?,
        ))
    }

    fn mat4(&mut self, context: &str) -> Result<Mat4, ModelAssetPackError> {
        let mut matrix = [[0.0; 4]; 4];
        for row in &mut matrix {
            for value in row {
                *value = self.f32(context)?;
            }
        }
        Ok(Mat4 { m: matrix })
    }

    fn trs(&mut self, context: &str) -> Result<TransformTrs, ModelAssetPackError> {
        Ok(TransformTrs {
            translation: self.vec3(context)?,
            rotation: self.quat(context)?,
            scale: self.vec3(context)?,
        })
    }

    fn interpolation(
        &mut self,
        context: &str,
    ) -> Result<AnimationInterpolation, ModelAssetPackError> {
        let offset = self.offset;
        match self.u8(context)? {
            0 => Ok(AnimationInterpolation::Step),
            1 => Ok(AnimationInterpolation::Linear),
            value => Err(ModelAssetPackError::InvalidTag {
                context: context.to_string(),
                offset,
                value,
            }),
        }
    }

    fn animation_times(&mut self, context: &str) -> Result<Vec<f32>, ModelAssetPackError> {
        let count = self.cumulative_count(
            &format!("{context} count"),
            "animation keys",
            |totals| &mut totals.animation_keys,
            self.limits.max_animation_keys,
        )?;
        self.ensure_minimum_bytes(context, count, 4)?;
        let mut values = reserved_vec("animation key times", count)?;
        for _ in 0..count {
            values.push(self.f32(context)?);
        }
        Ok(values)
    }

    fn vec3_values(
        &mut self,
        context: &str,
        count: usize,
    ) -> Result<Vec<Vec3>, ModelAssetPackError> {
        self.ensure_minimum_bytes(context, count, 12)?;
        let mut values = reserved_vec(context, count)?;
        for _ in 0..count {
            values.push(self.vec3(context)?);
        }
        Ok(values)
    }

    fn morph_deltas(&mut self, context: &str) -> Result<Vec<Vec3>, ModelAssetPackError> {
        let count = self.cumulative_count(
            &format!("{context} count"),
            "morph deltas",
            |totals| &mut totals.morph_deltas,
            self.limits.max_morph_deltas,
        )?;
        self.vec3_values(context, count)
    }

    fn texture(&mut self, context: &str) -> Result<Option<PbrTextureRef>, ModelAssetPackError> {
        let offset = self.offset;
        match self.u8(&format!("{context} presence"))? {
            0 => Ok(None),
            1 => Ok(Some(PbrTextureRef {
                asset_id: self.string(&format!("{context} asset id"))?,
                tex_coord: self.u8(&format!("{context} UV channel"))?,
            })),
            value => Err(ModelAssetPackError::InvalidTag {
                context: format!("{context} presence"),
                offset,
                value,
            }),
        }
    }

    fn model(&mut self) -> Result<ModelAsset, ModelAssetPackError> {
        let name = self.string("model name")?;
        let node_count = self.count("node count", "nodes", self.limits.max_nodes)?;
        self.ensure_minimum_bytes("nodes", node_count, 60)?;
        let mut nodes = reserved_vec("nodes", node_count)?;
        for index in 0..node_count {
            nodes.push(self.node(index)?);
        }
        let mesh_count = self.count("mesh count", "meshes", self.limits.max_meshes)?;
        self.ensure_minimum_bytes("meshes", mesh_count, 8)?;
        let mut meshes = reserved_vec("meshes", mesh_count)?;
        for index in 0..mesh_count {
            meshes.push(self.mesh(index)?);
        }
        let material_count =
            self.count("material count", "materials", self.limits.max_materials)?;
        self.ensure_minimum_bytes("materials", material_count, 59)?;
        let mut materials = reserved_vec("materials", material_count)?;
        for index in 0..material_count {
            materials.push(self.material(index)?);
        }
        let skin_count = self.count("skin count", "skins", self.limits.max_skins)?;
        self.ensure_minimum_bytes("skins", skin_count, 16)?;
        let mut skins = reserved_vec("skins", skin_count)?;
        for index in 0..skin_count {
            skins.push(self.skin(index)?);
        }
        let animation_count =
            self.count("animation count", "animations", self.limits.max_animations)?;
        self.ensure_minimum_bytes("animations", animation_count, 12)?;
        let mut animations = reserved_vec("animations", animation_count)?;
        for index in 0..animation_count {
            animations.push(self.animation(index)?);
        }
        Ok(ModelAsset {
            name,
            nodes,
            meshes,
            materials,
            skins,
            animations,
        })
    }

    fn node(&mut self, index: usize) -> Result<ModelNodeAsset, ModelAssetPackError> {
        let label = format!("node {index}");
        Ok(ModelNodeAsset {
            name: self.string(&format!("{label} name"))?,
            parent: self.optional_index(&format!("{label} parent"))?,
            local_transform: self.trs(&format!("{label} local transform"))?,
            mesh: self.optional_index(&format!("{label} mesh"))?,
            skin: self.optional_index(&format!("{label} skin"))?,
            morph_weights: {
                let count = self.cumulative_count(
                    &format!("{label} morph weight count"),
                    "morph weight values",
                    |totals| &mut totals.morph_weight_values,
                    self.limits.max_morph_weight_values,
                )?;
                self.ensure_minimum_bytes("node morph weights", count, 4)?;
                let mut weights = reserved_vec("node morph weights", count)?;
                for _ in 0..count {
                    weights.push(self.f32(&label)?);
                }
                weights
            },
        })
    }

    fn mesh(&mut self, index: usize) -> Result<ModelMeshAsset, ModelAssetPackError> {
        let label = format!("mesh {index}");
        let name = self.string(&format!("{label} name"))?;
        let count = self.cumulative_count(
            &format!("{label} primitive count"),
            "primitives",
            |totals| &mut totals.primitives,
            self.limits.max_primitives,
        )?;
        self.ensure_minimum_bytes("mesh primitives", count, 16)?;
        let mut primitives = reserved_vec("mesh primitives", count)?;
        for primitive in 0..count {
            primitives.push(self.primitive(index, primitive)?);
        }
        Ok(ModelMeshAsset { name, primitives })
    }

    fn primitive(
        &mut self,
        mesh: usize,
        primitive: usize,
    ) -> Result<ModelPrimitiveAsset, ModelAssetPackError> {
        let label = format!("mesh {mesh} primitive {primitive}");
        let vertex_count = self.cumulative_count(
            &format!("{label} vertex count"),
            "vertices",
            |totals| &mut totals.vertices,
            self.limits.max_vertices,
        )?;
        self.ensure_minimum_bytes("vertices", vertex_count, 96)?;
        let mut vertices = reserved_vec("vertices", vertex_count)?;
        for _ in 0..vertex_count {
            vertices.push(self.vertex(&label)?);
        }
        let index_count = self.cumulative_count(
            &format!("{label} index count"),
            "indices",
            |totals| &mut totals.indices,
            self.limits.max_indices,
        )?;
        self.ensure_minimum_bytes("indices", index_count, 4)?;
        let mut indices = reserved_vec("indices", index_count)?;
        for _ in 0..index_count {
            indices.push(self.u32(&label)?);
        }
        let material = self.optional_index(&format!("{label} material"))?;
        let target_count = self.cumulative_count(
            &format!("{label} morph target count"),
            "morph targets",
            |totals| &mut totals.morph_targets,
            self.limits.max_morph_targets,
        )?;
        self.ensure_minimum_bytes("morph targets", target_count, 16)?;
        let mut morph_targets = reserved_vec("morph targets", target_count)?;
        for _ in 0..target_count {
            morph_targets.push(self.morph_target(&label)?);
        }
        Ok(ModelPrimitiveAsset {
            vertices,
            indices,
            material,
            morph_targets,
        })
    }

    fn vertex(&mut self, label: &str) -> Result<ModelVertex, ModelAssetPackError> {
        let position = self.vec3(label)?;
        let normal = self.vec3(label)?;
        let mut tangent = [0.0; 4];
        for value in &mut tangent {
            *value = self.f32(label)?;
        }
        let tex_coord_0 = self.vec2(label)?;
        let tex_coord_1 = self.vec2(label)?;
        let mut color = [0.0; 4];
        for value in &mut color {
            *value = self.f32(label)?;
        }
        let mut joints = [0; 4];
        for value in &mut joints {
            *value = self.u16(label)?;
        }
        let mut weights = [0.0; 4];
        for value in &mut weights {
            *value = self.f32(label)?;
        }
        Ok(ModelVertex {
            position,
            normal,
            tangent,
            tex_coord_0,
            tex_coord_1,
            color,
            joints,
            weights,
        })
    }

    fn morph_target(&mut self, label: &str) -> Result<MorphTargetAsset, ModelAssetPackError> {
        Ok(MorphTargetAsset {
            name: self.string(&format!("{label} name"))?,
            position_deltas: self.morph_deltas(&format!("{label} position deltas"))?,
            normal_deltas: self.morph_deltas(&format!("{label} normal deltas"))?,
            tangent_deltas: self.morph_deltas(&format!("{label} tangent deltas"))?,
        })
    }

    fn material(&mut self, index: usize) -> Result<PbrMaterialAsset, ModelAssetPackError> {
        let label = format!("material {index}");
        let name = self.string(&format!("{label} name"))?;
        let mut base_color_factor = [0.0; 4];
        for (index, value) in base_color_factor.iter_mut().enumerate() {
            *value = self.f32(&format!("{label} base color factor {index}"))?;
        }
        let base_color_texture = self.texture(&format!("{label} base color texture"))?;
        let metallic_factor = self.f32(&format!("{label} metallic factor"))?;
        let roughness_factor = self.f32(&format!("{label} roughness factor"))?;
        let metallic_roughness_texture =
            self.texture(&format!("{label} metallic roughness texture"))?;
        let normal_texture = self.texture(&format!("{label} normal texture"))?;
        let normal_scale = self.f32(&format!("{label} normal scale"))?;
        let occlusion_texture = self.texture(&format!("{label} occlusion texture"))?;
        let occlusion_strength = self.f32(&format!("{label} occlusion strength"))?;
        let emissive_factor = self.vec3(&format!("{label} emissive factor"))?;
        let emissive_texture = self.texture(&format!("{label} emissive texture"))?;
        let emissive_strength = self.f32(&format!("{label} emissive strength"))?;
        let alpha_offset = self.offset;
        let alpha_mode = match self.u8(&format!("{label} alpha mode"))? {
            0 => PbrAlphaMode::Opaque,
            1 => PbrAlphaMode::Mask {
                cutoff: self.f32(&format!("{label} alpha cutoff"))?,
            },
            2 => PbrAlphaMode::Blend,
            value => {
                return Err(ModelAssetPackError::InvalidTag {
                    context: format!("{label} alpha mode"),
                    offset: alpha_offset,
                    value,
                });
            }
        };
        let double_sided = self.boolean(&format!("{label} double sided"))?;
        Ok(PbrMaterialAsset {
            name,
            base_color_factor,
            base_color_texture,
            metallic_factor,
            roughness_factor,
            metallic_roughness_texture,
            normal_texture,
            normal_scale,
            occlusion_texture,
            occlusion_strength,
            emissive_factor,
            emissive_texture,
            emissive_strength,
            alpha_mode,
            double_sided,
        })
    }

    fn skin(&mut self, index: usize) -> Result<SkinAsset, ModelAssetPackError> {
        let label = format!("skin {index}");
        let name = self.string(&format!("{label} name"))?;
        let skeleton_root = self.optional_index(&format!("{label} skeleton root"))?;
        let joint_count = self.cumulative_count(
            &format!("{label} joint count"),
            "skin joints",
            |totals| &mut totals.skin_joints,
            self.limits.max_skin_joints,
        )?;
        self.ensure_minimum_bytes("skin joints", joint_count, 4)?;
        let mut joints = reserved_vec("skin joints", joint_count)?;
        for _ in 0..joint_count {
            joints.push(self.index(&label)?);
        }
        let matrix_count = self.cumulative_count(
            &format!("{label} inverse bind matrix count"),
            "inverse bind matrices",
            |totals| &mut totals.inverse_bind_matrices,
            self.limits.max_skin_joints,
        )?;
        self.ensure_minimum_bytes("inverse bind matrices", matrix_count, 64)?;
        let mut inverse_bind_matrices = reserved_vec("inverse bind matrices", matrix_count)?;
        for _ in 0..matrix_count {
            inverse_bind_matrices.push(self.mat4(&label)?);
        }
        Ok(SkinAsset {
            name,
            skeleton_root,
            joints,
            inverse_bind_matrices,
        })
    }

    fn animation(&mut self, index: usize) -> Result<AnimationClip, ModelAssetPackError> {
        let label = format!("animation {index}");
        let name = self.string(&format!("{label} name"))?;
        let duration = self.f32(&format!("{label} duration"))?;
        let count = self.cumulative_count(
            &format!("{label} channel count"),
            "animation channels",
            |totals| &mut totals.animation_channels,
            self.limits.max_animation_channels,
        )?;
        self.ensure_minimum_bytes("animation channels", count, 14)?;
        let mut channels = reserved_vec("animation channels", count)?;
        for _ in 0..count {
            channels.push(self.animation_channel(&label)?);
        }
        Ok(AnimationClip {
            name,
            duration,
            channels,
        })
    }

    fn animation_channel(&mut self, label: &str) -> Result<AnimationChannel, ModelAssetPackError> {
        let offset = self.offset;
        let tag = self.u8(&format!("{label} type"))?;
        if tag > 3 {
            return Err(ModelAssetPackError::InvalidTag {
                context: format!("{label} type"),
                offset,
                value: tag,
            });
        }
        let node = self.index(&format!("{label} node"))?;
        match tag {
            0 => Ok(AnimationChannel::Translation {
                node,
                track: self.vec3_track(&format!("{label} translation"))?,
            }),
            1 => Ok(AnimationChannel::Rotation {
                node,
                track: self.quat_track(&format!("{label} rotation"))?,
            }),
            2 => Ok(AnimationChannel::Scale {
                node,
                track: self.vec3_track(&format!("{label} scale"))?,
            }),
            3 => Ok(AnimationChannel::MorphWeights {
                node,
                track: self.morph_track(&format!("{label} morph weights"))?,
            }),
            _ => unreachable!("animation channel tag was range checked"),
        }
    }

    fn vec3_track(&mut self, label: &str) -> Result<Vec3AnimationTrack, ModelAssetPackError> {
        let times = self.animation_times(&format!("{label} key times"))?;
        let value_count = self.count(
            &format!("{label} key value count"),
            "animation key values",
            self.limits.max_animation_keys,
        )?;
        checked_charge(
            "animation keys",
            &mut self.totals.animation_keys,
            value_count.saturating_sub(times.len()),
            self.limits.max_animation_keys,
        )?;
        self.ensure_minimum_bytes("animation vec3 values", value_count, 12)?;
        let values = self.vec3_values(&format!("{label} key value"), value_count)?;
        let interpolation = self.interpolation(&format!("{label} interpolation"))?;
        Ok(Vec3AnimationTrack {
            times,
            values,
            interpolation,
        })
    }

    fn quat_track(&mut self, label: &str) -> Result<QuatAnimationTrack, ModelAssetPackError> {
        let times = self.animation_times(&format!("{label} key times"))?;
        let count = self.count(
            &format!("{label} key value count"),
            "animation key values",
            self.limits.max_animation_keys,
        )?;
        checked_charge(
            "animation keys",
            &mut self.totals.animation_keys,
            count.saturating_sub(times.len()),
            self.limits.max_animation_keys,
        )?;
        self.ensure_minimum_bytes("animation quaternion values", count, 16)?;
        let mut values = reserved_vec("rotation key values", count)?;
        for _ in 0..count {
            values.push(self.quat(label)?);
        }
        let interpolation = self.interpolation(&format!("{label} interpolation"))?;
        Ok(QuatAnimationTrack {
            times,
            values,
            interpolation,
        })
    }

    fn morph_track(
        &mut self,
        label: &str,
    ) -> Result<MorphWeightAnimationTrack, ModelAssetPackError> {
        let times = self.animation_times(&format!("{label} key times"))?;
        let row_count = self.count(
            &format!("{label} key row count"),
            "morph key rows",
            self.limits.max_animation_keys,
        )?;
        checked_charge(
            "animation keys",
            &mut self.totals.animation_keys,
            row_count.saturating_sub(times.len()),
            self.limits.max_animation_keys,
        )?;
        self.ensure_minimum_bytes("morph key rows", row_count, 4)?;
        let mut values = reserved_vec("morph key rows", row_count)?;
        for _ in 0..row_count {
            let count = self.cumulative_count(
                label,
                "morph weight values",
                |totals| &mut totals.morph_weight_values,
                self.limits.max_morph_weight_values,
            )?;
            self.ensure_minimum_bytes("morph key weights", count, 4)?;
            let mut weights = reserved_vec("morph key weights", count)?;
            for _ in 0..count {
                weights.push(self.f32(label)?);
            }
            values.push(weights);
        }
        let interpolation = self.interpolation(&format!("{label} interpolation"))?;
        Ok(MorphWeightAnimationTrack {
            times,
            values,
            interpolation,
        })
    }
}

impl PayloadWriter {
    fn new(limits: ModelAssetPackLimits) -> Result<Self, ModelAssetPackError> {
        let max_payload_bytes = limits.max_pack_bytes.checked_sub(HEADER_SIZE).ok_or(
            ModelAssetPackError::LimitExceeded {
                resource: "pack bytes",
                actual: HEADER_SIZE,
                limit: limits.max_pack_bytes,
            },
        )?;
        Ok(Self {
            bytes: Vec::new(),
            max_payload_bytes,
        })
    }

    fn reserve(&mut self, additional: usize) -> Result<(), ModelAssetPackError> {
        let actual = self.bytes.len().checked_add(additional).ok_or(
            ModelAssetPackError::ArithmeticOverflow {
                context: "payload byte count",
            },
        )?;
        check_limit("pack payload bytes", actual, self.max_payload_bytes)?;
        self.bytes
            .try_reserve(additional)
            .map_err(|_| ModelAssetPackError::AllocationFailed {
                resource: "encoded payload bytes".to_string(),
                count: actual,
            })
    }

    fn raw(&mut self, bytes: &[u8]) -> Result<(), ModelAssetPackError> {
        self.reserve(bytes.len())?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn u8(&mut self, value: u8) -> Result<(), ModelAssetPackError> {
        self.raw(&[value])
    }

    fn u16(&mut self, value: u16) -> Result<(), ModelAssetPackError> {
        self.raw(&value.to_le_bytes())
    }

    fn u32(&mut self, value: u32) -> Result<(), ModelAssetPackError> {
        self.raw(&value.to_le_bytes())
    }

    fn f32(&mut self, value: f32) -> Result<(), ModelAssetPackError> {
        self.u32(value.to_bits())
    }

    fn count(&mut self, context: &str, value: usize) -> Result<(), ModelAssetPackError> {
        let value =
            u32::try_from(value).map_err(|_| ModelAssetPackError::LengthEncodingOverflow {
                context: context.to_string(),
                value,
            })?;
        self.u32(value)
    }

    fn index(&mut self, context: &str, value: usize) -> Result<(), ModelAssetPackError> {
        let value =
            u32::try_from(value).map_err(|_| ModelAssetPackError::IndexEncodingOverflow {
                context: context.to_string(),
                value,
            })?;
        if value == NONE_INDEX {
            return Err(ModelAssetPackError::IndexEncodingOverflow {
                context: context.to_string(),
                value: value as usize,
            });
        }
        self.u32(value)
    }

    fn optional_index(
        &mut self,
        context: &str,
        value: Option<usize>,
    ) -> Result<(), ModelAssetPackError> {
        match value {
            Some(value) => self.index(context, value),
            None => self.u32(NONE_INDEX),
        }
    }

    fn string(&mut self, context: &str, value: &str) -> Result<(), ModelAssetPackError> {
        self.count(context, value.len())?;
        self.raw(value.as_bytes())
    }

    fn vec2(&mut self, value: Vec2) -> Result<(), ModelAssetPackError> {
        self.f32(value.x)?;
        self.f32(value.y)
    }

    fn vec3(&mut self, value: Vec3) -> Result<(), ModelAssetPackError> {
        self.f32(value.x)?;
        self.f32(value.y)?;
        self.f32(value.z)
    }

    fn quat(&mut self, value: Quat) -> Result<(), ModelAssetPackError> {
        self.f32(value.x)?;
        self.f32(value.y)?;
        self.f32(value.z)?;
        self.f32(value.w)
    }

    fn mat4(&mut self, value: Mat4) -> Result<(), ModelAssetPackError> {
        for component in value.m.into_iter().flatten() {
            self.f32(component)?;
        }
        Ok(())
    }

    fn trs(&mut self, value: TransformTrs) -> Result<(), ModelAssetPackError> {
        self.vec3(value.translation)?;
        self.quat(value.rotation)?;
        self.vec3(value.scale)
    }

    fn interpolation(&mut self, value: AnimationInterpolation) -> Result<(), ModelAssetPackError> {
        self.u8(match value {
            AnimationInterpolation::Step => 0,
            AnimationInterpolation::Linear => 1,
        })
    }

    fn f32_slice(&mut self, context: &str, values: &[f32]) -> Result<(), ModelAssetPackError> {
        self.count(context, values.len())?;
        for value in values {
            self.f32(*value)?;
        }
        Ok(())
    }

    fn vec3_slice(&mut self, context: &str, values: &[Vec3]) -> Result<(), ModelAssetPackError> {
        self.count(context, values.len())?;
        for value in values {
            self.vec3(*value)?;
        }
        Ok(())
    }

    fn texture(
        &mut self,
        context: &str,
        texture: Option<&PbrTextureRef>,
    ) -> Result<(), ModelAssetPackError> {
        match texture {
            None => self.u8(0),
            Some(texture) => {
                self.u8(1)?;
                self.string(&format!("{context} asset id"), &texture.asset_id)?;
                self.u8(texture.tex_coord)
            }
        }
    }

    fn model(&mut self, model: &ModelAsset) -> Result<(), ModelAssetPackError> {
        self.string("model name", &model.name)?;
        self.count("nodes", model.nodes.len())?;
        for node in &model.nodes {
            self.node(node)?;
        }
        self.count("meshes", model.meshes.len())?;
        for mesh in &model.meshes {
            self.mesh(mesh)?;
        }
        self.count("materials", model.materials.len())?;
        for material in &model.materials {
            self.material(material)?;
        }
        self.count("skins", model.skins.len())?;
        for skin in &model.skins {
            self.skin(skin)?;
        }
        self.count("animations", model.animations.len())?;
        for animation in &model.animations {
            self.animation(animation)?;
        }
        Ok(())
    }

    fn node(&mut self, node: &ModelNodeAsset) -> Result<(), ModelAssetPackError> {
        self.string("node name", &node.name)?;
        self.optional_index("node parent", node.parent)?;
        self.trs(node.local_transform)?;
        self.optional_index("node mesh", node.mesh)?;
        self.optional_index("node skin", node.skin)?;
        self.f32_slice("node morph weights", &node.morph_weights)
    }

    fn mesh(&mut self, mesh: &ModelMeshAsset) -> Result<(), ModelAssetPackError> {
        self.string("mesh name", &mesh.name)?;
        self.count("mesh primitives", mesh.primitives.len())?;
        for primitive in &mesh.primitives {
            self.primitive(primitive)?;
        }
        Ok(())
    }

    fn primitive(&mut self, primitive: &ModelPrimitiveAsset) -> Result<(), ModelAssetPackError> {
        self.count("primitive vertices", primitive.vertices.len())?;
        for vertex in &primitive.vertices {
            self.vertex(*vertex)?;
        }
        self.count("primitive indices", primitive.indices.len())?;
        for index in &primitive.indices {
            self.u32(*index)?;
        }
        self.optional_index("primitive material", primitive.material)?;
        self.count("primitive morph targets", primitive.morph_targets.len())?;
        for target in &primitive.morph_targets {
            self.morph_target(target)?;
        }
        Ok(())
    }

    fn vertex(&mut self, vertex: ModelVertex) -> Result<(), ModelAssetPackError> {
        self.vec3(vertex.position)?;
        self.vec3(vertex.normal)?;
        for value in vertex.tangent {
            self.f32(value)?;
        }
        self.vec2(vertex.tex_coord_0)?;
        self.vec2(vertex.tex_coord_1)?;
        for value in vertex.color {
            self.f32(value)?;
        }
        for joint in vertex.joints {
            self.u16(joint)?;
        }
        for weight in vertex.weights {
            self.f32(weight)?;
        }
        Ok(())
    }

    fn morph_target(&mut self, target: &MorphTargetAsset) -> Result<(), ModelAssetPackError> {
        self.string("morph target name", &target.name)?;
        self.vec3_slice("morph position deltas", &target.position_deltas)?;
        self.vec3_slice("morph normal deltas", &target.normal_deltas)?;
        self.vec3_slice("morph tangent deltas", &target.tangent_deltas)
    }

    fn material(&mut self, material: &PbrMaterialAsset) -> Result<(), ModelAssetPackError> {
        self.string("material name", &material.name)?;
        for value in material.base_color_factor {
            self.f32(value)?;
        }
        self.texture("base color texture", material.base_color_texture.as_ref())?;
        self.f32(material.metallic_factor)?;
        self.f32(material.roughness_factor)?;
        self.texture(
            "metallic roughness texture",
            material.metallic_roughness_texture.as_ref(),
        )?;
        self.texture("normal texture", material.normal_texture.as_ref())?;
        self.f32(material.normal_scale)?;
        self.texture("occlusion texture", material.occlusion_texture.as_ref())?;
        self.f32(material.occlusion_strength)?;
        self.vec3(material.emissive_factor)?;
        self.texture("emissive texture", material.emissive_texture.as_ref())?;
        self.f32(material.emissive_strength)?;
        match material.alpha_mode {
            PbrAlphaMode::Opaque => self.u8(0)?,
            PbrAlphaMode::Mask { cutoff } => {
                self.u8(1)?;
                self.f32(cutoff)?;
            }
            PbrAlphaMode::Blend => self.u8(2)?,
        }
        self.u8(u8::from(material.double_sided))
    }

    fn skin(&mut self, skin: &SkinAsset) -> Result<(), ModelAssetPackError> {
        self.string("skin name", &skin.name)?;
        self.optional_index("skin skeleton root", skin.skeleton_root)?;
        self.count("skin joints", skin.joints.len())?;
        for joint in &skin.joints {
            self.index("skin joint", *joint)?;
        }
        self.count(
            "skin inverse bind matrices",
            skin.inverse_bind_matrices.len(),
        )?;
        for matrix in &skin.inverse_bind_matrices {
            self.mat4(*matrix)?;
        }
        Ok(())
    }

    fn animation(&mut self, animation: &AnimationClip) -> Result<(), ModelAssetPackError> {
        self.string("animation name", &animation.name)?;
        self.f32(animation.duration)?;
        self.count("animation channels", animation.channels.len())?;
        for channel in &animation.channels {
            self.animation_channel(channel)?;
        }
        Ok(())
    }

    fn animation_channel(&mut self, channel: &AnimationChannel) -> Result<(), ModelAssetPackError> {
        match channel {
            AnimationChannel::Translation { node, track } => {
                self.u8(0)?;
                self.index("translation channel node", *node)?;
                self.vec3_track("translation", track)
            }
            AnimationChannel::Rotation { node, track } => {
                self.u8(1)?;
                self.index("rotation channel node", *node)?;
                self.quat_track(track)
            }
            AnimationChannel::Scale { node, track } => {
                self.u8(2)?;
                self.index("scale channel node", *node)?;
                self.vec3_track("scale", track)
            }
            AnimationChannel::MorphWeights { node, track } => {
                self.u8(3)?;
                self.index("morph channel node", *node)?;
                self.morph_track(track)
            }
        }
    }

    fn vec3_track(
        &mut self,
        context: &str,
        track: &Vec3AnimationTrack,
    ) -> Result<(), ModelAssetPackError> {
        self.f32_slice(&format!("{context} key times"), &track.times)?;
        self.vec3_slice(&format!("{context} key values"), &track.values)?;
        self.interpolation(track.interpolation)
    }

    fn quat_track(&mut self, track: &QuatAnimationTrack) -> Result<(), ModelAssetPackError> {
        self.f32_slice("rotation key times", &track.times)?;
        self.count("rotation key values", track.values.len())?;
        for value in &track.values {
            self.quat(*value)?;
        }
        self.interpolation(track.interpolation)
    }

    fn morph_track(
        &mut self,
        track: &MorphWeightAnimationTrack,
    ) -> Result<(), ModelAssetPackError> {
        self.f32_slice("morph key times", &track.times)?;
        self.count("morph key rows", track.values.len())?;
        for weights in &track.values {
            self.f32_slice("morph key weights", weights)?;
        }
        self.interpolation(track.interpolation)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEST_FILE_ID: AtomicU64 = AtomicU64::new(0);

    fn texture(asset_id: &str, tex_coord: u8) -> PbrTextureRef {
        PbrTextureRef::new(asset_id).with_tex_coord(tex_coord)
    }

    fn material(name: &str, alpha_mode: PbrAlphaMode) -> PbrMaterialAsset {
        PbrMaterialAsset {
            name: name.to_string(),
            base_color_factor: [0.72, 0.54, 0.41, 0.88],
            base_color_texture: Some(texture(&format!("textures/{name}_base"), 0)),
            metallic_factor: 0.21,
            roughness_factor: 0.63,
            metallic_roughness_texture: Some(texture(&format!("textures/{name}_orm"), 1)),
            normal_texture: Some(texture(&format!("textures/{name}_normal"), 0)),
            normal_scale: 0.74,
            occlusion_texture: Some(texture(&format!("textures/{name}_ao"), 1)),
            occlusion_strength: 0.81,
            emissive_factor: Vec3::new(0.03, 0.07, 0.11),
            emissive_texture: Some(texture(&format!("textures/{name}_emissive"), 1)),
            emissive_strength: 1.75,
            alpha_mode,
            double_sided: true,
        }
    }

    fn vertex(position: Vec3, uv0: Vec2, uv1: Vec2) -> ModelVertex {
        ModelVertex {
            position,
            normal: Vec3::Z,
            tangent: [1.0, 0.0, 0.0, 1.0],
            tex_coord_0: uv0,
            tex_coord_1: uv1,
            color: [0.9, 0.8, 0.7, 1.0],
            joints: [0, 1, 0, 0],
            weights: [0.75, 0.25, 0.0, 0.0],
        }
    }

    fn primitive(material: usize) -> ModelPrimitiveAsset {
        let mut seam = vertex(Vec3::ZERO, Vec2::new(1.0, 0.5), Vec2::new(0.8, 0.7));
        seam.tangent = [-1.0, 0.0, 0.0, -1.0];
        ModelPrimitiveAsset {
            // Vertices zero and three intentionally share a position but have
            // different UVs/tangent handedness: this is an authored UV seam.
            vertices: vec![
                vertex(Vec3::ZERO, Vec2::new(0.0, 0.5), Vec2::new(0.1, 0.2)),
                vertex(Vec3::X, Vec2::new(0.5, 0.0), Vec2::new(0.4, 0.2)),
                vertex(Vec3::Y, Vec2::new(0.5, 1.0), Vec2::new(0.4, 0.9)),
                seam,
            ],
            indices: vec![0, 1, 2, 3, 2, 1],
            material: Some(material),
            morph_targets: vec![
                MorphTargetAsset {
                    name: "concealed".to_string(),
                    position_deltas: vec![Vec3::new(0.01, -0.02, 0.03); 4],
                    normal_deltas: vec![Vec3::new(0.02, 0.01, -0.01); 4],
                    tangent_deltas: vec![Vec3::new(-0.01, 0.03, 0.02); 4],
                },
                MorphTargetAsset {
                    name: "true_form".to_string(),
                    position_deltas: vec![Vec3::new(-0.04, 0.02, 0.01); 4],
                    normal_deltas: Vec::new(),
                    tangent_deltas: Vec::new(),
                },
            ],
        }
    }

    fn rich_model() -> ModelAsset {
        let times = vec![0.0, 1.0, 2.0];
        ModelAsset {
            name: "offline skinwalker hero".to_string(),
            nodes: vec![
                ModelNodeAsset {
                    name: "body".to_string(),
                    parent: None,
                    local_transform: TransformTrs {
                        translation: Vec3::new(1.0, 2.0, -3.0),
                        rotation: Quat::from_axis_angle(Vec3::Y, 0.37),
                        scale: Vec3::new(1.1, 0.9, 1.2),
                    },
                    mesh: Some(0),
                    skin: Some(0),
                    morph_weights: vec![0.25, 0.75],
                },
                ModelNodeAsset {
                    name: "spine".to_string(),
                    parent: Some(0),
                    local_transform: TransformTrs {
                        translation: Vec3::new(0.0, 0.8, 0.0),
                        rotation: Quat::from_axis_angle(Vec3::X, -0.14),
                        scale: Vec3::new(1.0, 1.0, 1.0),
                    },
                    ..ModelNodeAsset::default()
                },
                ModelNodeAsset {
                    name: "neck".to_string(),
                    parent: Some(1),
                    local_transform: TransformTrs {
                        translation: Vec3::new(0.0, 0.55, 0.02),
                        rotation: Quat::from_axis_angle(Vec3::Z, 0.09),
                        scale: Vec3::new(0.95, 1.05, 0.95),
                    },
                    ..ModelNodeAsset::default()
                },
            ],
            meshes: vec![ModelMeshAsset {
                name: "seam_split_body".to_string(),
                primitives: vec![primitive(0), primitive(1), primitive(2)],
            }],
            materials: vec![
                material("skin_opaque", PbrAlphaMode::Opaque),
                material("skin_masked", PbrAlphaMode::Mask { cutoff: 0.43 }),
                material("skin_blended", PbrAlphaMode::Blend),
            ],
            skins: vec![SkinAsset {
                name: "hero_rig".to_string(),
                skeleton_root: Some(1),
                joints: vec![1, 2],
                inverse_bind_matrices: vec![
                    Mat4::translation(Vec3::new(0.0, -0.8, 0.0)),
                    Mat4::translation(Vec3::new(0.0, -1.35, -0.02)),
                ],
            }],
            animations: vec![
                AnimationClip {
                    name: "reveal".to_string(),
                    duration: 2.0,
                    channels: vec![
                        AnimationChannel::Translation {
                            node: 0,
                            track: Vec3AnimationTrack {
                                times: times.clone(),
                                values: vec![
                                    Vec3::new(1.0, 2.0, -3.0),
                                    Vec3::new(1.0, 2.1, -2.9),
                                    Vec3::new(1.0, 2.25, -2.7),
                                ],
                                interpolation: AnimationInterpolation::Step,
                            },
                        },
                        AnimationChannel::Rotation {
                            node: 1,
                            track: QuatAnimationTrack {
                                times: times.clone(),
                                values: vec![
                                    Quat::IDENTITY,
                                    Quat::from_axis_angle(Vec3::X, 0.2),
                                    Quat::from_axis_angle(Vec3::X, 0.4),
                                ],
                                interpolation: AnimationInterpolation::Linear,
                            },
                        },
                        AnimationChannel::Scale {
                            node: 2,
                            track: Vec3AnimationTrack {
                                times: times.clone(),
                                values: vec![
                                    Vec3::new(0.95, 1.05, 0.95),
                                    Vec3::new(0.98, 1.1, 0.98),
                                    Vec3::new(1.0, 1.14, 1.0),
                                ],
                                interpolation: AnimationInterpolation::Step,
                            },
                        },
                        AnimationChannel::MorphWeights {
                            node: 0,
                            track: MorphWeightAnimationTrack {
                                times: times.clone(),
                                values: vec![vec![1.0, 0.0], vec![0.5, 0.5], vec![0.0, 1.0]],
                                interpolation: AnimationInterpolation::Linear,
                            },
                        },
                    ],
                },
                AnimationClip {
                    name: "listen".to_string(),
                    duration: 2.0,
                    channels: vec![AnimationChannel::Translation {
                        node: 1,
                        track: Vec3AnimationTrack {
                            times,
                            values: vec![Vec3::ZERO, Vec3::new(0.01, 0.02, 0.0), Vec3::ZERO],
                            interpolation: AnimationInterpolation::Linear,
                        },
                    }],
                },
            ],
        }
    }

    fn repack(payload: Vec<u8>) -> Vec<u8> {
        finish_pack(payload, ModelAssetPackLimits::default()).unwrap()
    }

    fn payload(pack: &[u8]) -> Vec<u8> {
        pack[HEADER_SIZE..].to_vec()
    }

    fn sparse_optional_model() -> ModelAsset {
        let mut first = ModelVertex::new(
            Vec3::new(-0.0, 0.0, f32::from_bits(1)),
            Vec3::Z,
            Vec2::new(f32::from_bits(1), -0.0),
        );
        first.tex_coord_1 = Vec2::new(-0.0, f32::from_bits(2));
        ModelAsset {
            name: "sparse".to_string(),
            nodes: vec![
                ModelNodeAsset {
                    mesh: Some(0),
                    ..ModelNodeAsset::default()
                },
                ModelNodeAsset {
                    name: "unused joint".to_string(),
                    ..ModelNodeAsset::default()
                },
            ],
            meshes: vec![ModelMeshAsset {
                primitives: vec![ModelPrimitiveAsset {
                    vertices: vec![
                        first,
                        ModelVertex::new(Vec3::X, Vec3::Z, Vec2::new(1.0, 0.0)),
                        ModelVertex::new(Vec3::Y, Vec3::Z, Vec2::new(0.0, 1.0)),
                    ],
                    indices: Vec::new(),
                    material: None,
                    morph_targets: Vec::new(),
                }],
                ..ModelMeshAsset::default()
            }],
            materials: vec![PbrMaterialAsset::default()],
            skins: vec![SkinAsset {
                skeleton_root: None,
                joints: vec![1],
                inverse_bind_matrices: vec![Mat4::IDENTITY],
                ..SkinAsset::default()
            }],
            animations: Vec::new(),
        }
    }

    #[test]
    fn complete_model_round_trips_bit_exactly_and_deterministically() {
        let model = rich_model();
        assert!(model.validate().is_ok(), "{:?}", model.validate().errors);

        let first = encode_model_asset_pack(&model).unwrap();
        let second = encode_model_asset_pack(&model).unwrap();
        assert_eq!(first, second);
        assert_eq!(&first[..8], &MAGIC);
        assert_eq!(header_u32(&first, 8), MODEL_ASSET_PACK_VERSION);

        let decoded = decode_model_asset_pack(&first).unwrap();
        assert_eq!(decoded, model);
        assert_eq!(encode_model_asset_pack(&decoded).unwrap(), first);

        let primitive = &decoded.meshes[0].primitives[0];
        assert_eq!(
            primitive.vertices[0].position,
            primitive.vertices[3].position
        );
        assert_ne!(
            primitive.vertices[0].tex_coord_0,
            primitive.vertices[3].tex_coord_0
        );
        assert_ne!(primitive.vertices[0].tangent, primitive.vertices[3].tangent);
        assert!(!primitive.morph_targets[0].tangent_deltas.is_empty());
    }

    #[test]
    fn absent_optional_fields_non_indexed_geometry_and_float_bits_round_trip() {
        let model = sparse_optional_model();
        assert!(model.validate().is_ok(), "{:?}", model.validate().errors);

        let decoded = decode_model_asset_pack(&encode_model_asset_pack(&model).unwrap()).unwrap();

        assert_eq!(decoded, model);
        let primitive = &decoded.meshes[0].primitives[0];
        assert!(primitive.indices.is_empty());
        assert_eq!(primitive.material, None);
        assert_eq!(decoded.skins[0].skeleton_root, None);
        assert!(!decoded.materials[0].double_sided);
        assert!(
            material_textures(&decoded.materials[0])
                .iter()
                .all(Option::is_none)
        );
        assert_eq!(
            primitive.vertices[0].position.x.to_bits(),
            (-0.0_f32).to_bits()
        );
        assert_eq!(primitive.vertices[0].position.z.to_bits(), 1);
        assert_eq!(primitive.vertices[0].tex_coord_0.x.to_bits(), 1);
        assert_eq!(
            primitive.vertices[0].tex_coord_1.x.to_bits(),
            (-0.0_f32).to_bits()
        );
    }

    #[test]
    fn filesystem_api_uses_the_same_pack_and_loads_a_valid_model() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("model_asset_pack_tests");
        fs::create_dir_all(&directory).unwrap();
        let id = TEST_FILE_ID.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!("model-pack-{}-{id}.lmodel", std::process::id()));
        let model = rich_model();

        write_model_asset_pack(&path, &model).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            encode_model_asset_pack(&model).unwrap()
        );
        assert_eq!(load_model_asset_pack(&path).unwrap(), model);

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn header_and_checksum_corruption_are_reported_before_payload_allocation() {
        let encoded = encode_model_asset_pack(&rich_model()).unwrap();

        assert!(matches!(
            decode_model_asset_pack(&encoded[..12]),
            Err(ModelAssetPackError::TruncatedHeader { .. })
        ));

        let mut invalid_magic = encoded.clone();
        invalid_magic[0] ^= 0xff;
        assert!(matches!(
            decode_model_asset_pack(&invalid_magic),
            Err(ModelAssetPackError::InvalidMagic)
        ));

        let mut invalid_version = encoded.clone();
        invalid_version[8..12].copy_from_slice(&(MODEL_ASSET_PACK_VERSION + 1).to_le_bytes());
        assert!(matches!(
            decode_model_asset_pack(&invalid_version),
            Err(ModelAssetPackError::UnsupportedVersion { .. })
        ));

        let mut invalid_flags = encoded.clone();
        invalid_flags[12..16].copy_from_slice(&1_u32.to_le_bytes());
        assert!(matches!(
            decode_model_asset_pack(&invalid_flags),
            Err(ModelAssetPackError::UnsupportedFlags { flags: 1 })
        ));

        let mut invalid_length = encoded.clone();
        invalid_length[16..24].copy_from_slice(&1_u64.to_le_bytes());
        assert!(matches!(
            decode_model_asset_pack(&invalid_length),
            Err(ModelAssetPackError::PayloadLengthMismatch { .. })
        ));

        let mut invalid_checksum = encoded;
        *invalid_checksum.last_mut().unwrap() ^= 1;
        assert!(matches!(
            decode_model_asset_pack(&invalid_checksum),
            Err(ModelAssetPackError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn payload_corruption_reports_utf8_tags_truncation_and_trailing_bytes() {
        let encoded = encode_model_asset_pack(&rich_model()).unwrap();

        let mut invalid_utf8 = payload(&encoded);
        invalid_utf8[4] = 0xff;
        assert!(matches!(
            decode_model_asset_pack(&repack(invalid_utf8)),
            Err(ModelAssetPackError::InvalidUtf8 { .. })
        ));

        // The final byte is the interpolation tag of the final animation.
        let mut invalid_tag = payload(&encoded);
        *invalid_tag.last_mut().unwrap() = 17;
        assert!(matches!(
            decode_model_asset_pack(&repack(invalid_tag)),
            Err(ModelAssetPackError::InvalidTag { .. })
        ));

        let mut truncated = payload(&encoded);
        truncated.pop();
        assert!(matches!(
            decode_model_asset_pack(&repack(truncated)),
            Err(ModelAssetPackError::UnexpectedEnd { .. })
        ));

        let mut trailing = payload(&encoded);
        trailing.push(0);
        assert!(matches!(
            decode_model_asset_pack(&repack(trailing)),
            Err(ModelAssetPackError::TrailingPayload { remaining: 1, .. })
        ));
    }

    #[test]
    fn encoder_and_decoder_reject_invalid_finite_values_and_cross_references() {
        let mut invalid = rich_model();
        invalid.nodes[0].mesh = Some(99);
        invalid.materials[0].normal_scale = f32::NAN;

        let encode_error = encode_model_asset_pack(&invalid).unwrap_err();
        let errors = encode_error.validation_errors().unwrap();
        assert!(errors.iter().any(|error| error.contains("missing mesh")));
        assert!(errors.iter().any(|error| error.contains("normal scale")));

        // Build an internally checksummed payload to exercise post-decode
        // semantic validation independently of the public writer.
        let encoded_invalid =
            repack(encode_payload(&invalid, ModelAssetPackLimits::default()).unwrap());
        let decode_error = decode_model_asset_pack(&encoded_invalid).unwrap_err();
        let errors = decode_error.validation_errors().unwrap();
        assert!(errors.iter().any(|error| error.contains("missing mesh")));
        assert!(errors.iter().any(|error| error.contains("normal scale")));
    }

    #[test]
    fn configurable_limits_apply_to_encoding_and_before_decode_allocations() {
        let model = rich_model();
        let encoded = encode_model_asset_pack(&model).unwrap();
        let limits = ModelAssetPackLimits {
            max_vertices: 11,
            ..ModelAssetPackLimits::default()
        };

        assert!(matches!(
            encode_model_asset_pack_with_limits(&model, limits),
            Err(ModelAssetPackError::LimitExceeded {
                resource: "vertices",
                actual: 12,
                limit: 11
            })
        ));
        assert!(matches!(
            decode_model_asset_pack_with_limits(&encoded, limits),
            Err(ModelAssetPackError::LimitExceeded {
                resource: "vertices",
                actual: 12,
                limit: 11
            })
        ));

        let mut oversized_count = payload(&encoded);
        let model_name_length = u32::from_le_bytes(oversized_count[..4].try_into().unwrap());
        let node_count_offset = 4 + model_name_length as usize;
        oversized_count[node_count_offset..node_count_offset + 4]
            .copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            decode_model_asset_pack(&repack(oversized_count)),
            Err(ModelAssetPackError::LimitExceeded {
                resource: "nodes",
                ..
            })
        ));

        let byte_limits = ModelAssetPackLimits {
            max_pack_bytes: encoded.len() - 1,
            ..ModelAssetPackLimits::default()
        };
        assert!(matches!(
            decode_model_asset_pack_with_limits(&encoded, byte_limits),
            Err(ModelAssetPackError::LimitExceeded {
                resource: "pack bytes",
                ..
            })
        ));
    }

    #[test]
    fn malformed_cumulative_nested_counts_cannot_bypass_budgets() {
        let model = rich_model();
        let encoded = encode_model_asset_pack(&model).unwrap();
        let limits = ModelAssetPackLimits {
            max_total_string_bytes: model.name.len(),
            ..ModelAssetPackLimits::default()
        };

        assert!(matches!(
            decode_model_asset_pack_with_limits(&encoded, limits),
            Err(ModelAssetPackError::LimitExceeded {
                resource: "total string bytes",
                ..
            })
        ));
    }

    #[test]
    fn plausible_huge_counts_are_rejected_before_collection_reservation() {
        let mut malicious = Vec::new();
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // model name
        malicious
            .extend_from_slice(&(ModelAssetPackLimits::default().max_nodes as u32).to_le_bytes());

        assert!(matches!(
            decode_model_asset_pack(&repack(malicious)),
            Err(ModelAssetPackError::UnexpectedEnd { context, .. })
                if context.contains("nodes minimum encoded data")
        ));
    }

    #[test]
    fn unknown_animation_channel_tag_wins_before_its_node_is_read() {
        let mut malicious = Vec::new();
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // model name
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // nodes
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // meshes
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // materials
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // skins
        malicious.extend_from_slice(&1_u32.to_le_bytes()); // animations
        malicious.extend_from_slice(&0_u32.to_le_bytes()); // animation name
        malicious.extend_from_slice(&1.0_f32.to_le_bytes());
        malicious.extend_from_slice(&1_u32.to_le_bytes()); // channels
        malicious.push(99); // invalid channel type
        malicious.extend_from_slice(&[0; 13]); // satisfies outer minimum preflight

        assert!(matches!(
            decode_model_asset_pack(&repack(malicious)),
            Err(ModelAssetPackError::InvalidTag { value: 99, .. })
        ));
    }

    #[test]
    fn invalid_model_diagnostics_are_bounded() {
        let mut model = sparse_optional_model();
        model.meshes[0].primitives[0].vertices = vec![
            ModelVertex {
                position: Vec3::new(f32::NAN, 0.0, 0.0),
                normal: Vec3::ZERO,
                tangent: [0.0; 4],
                tex_coord_0: Vec2::new(f32::NAN, 0.0),
                color: [2.0; 4],
                weights: [f32::NAN; 4],
                ..ModelVertex::default()
            };
            10_000
        ];
        // Keep the non-indexed element count a triangle list.
        model.meshes[0].primitives[0].vertices.truncate(9_999);
        let encoded = repack(encode_payload(&model, ModelAssetPackLimits::default()).unwrap());

        let error = decode_model_asset_pack(&encoded).unwrap_err();
        let errors = error.validation_errors().unwrap();
        assert!(!errors.is_empty());
        assert!(errors.len() <= crate::MODEL_VALIDATION_ERROR_LIMIT);
    }
}
