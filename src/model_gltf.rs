//! Offline glTF/GLB ingestion for Lantern's renderer-neutral [`ModelAsset`].
//!
//! This feature is deliberately opt-in. Games ship deterministic `.lmodel`
//! packs; authoring tools use this module to inspect and convert a DCC or
//! photogrammetry GLB before that pack is checked in.

use std::error::Error;
use std::fmt::{Display, Formatter};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use gltf::animation::util::ReadOutputs;
use gltf::mesh::Mode;

use crate::{
    AnimationChannel, AnimationClip, AnimationInterpolation, Mat4, ModelAsset, ModelMeshAsset,
    ModelNodeAsset, ModelPrimitiveAsset, ModelVertex, MorphTargetAsset, MorphWeightAnimationTrack,
    PbrAlphaMode, PbrMaterialAsset, PbrTextureRef, Quat, QuatAnimationTrack, SkinAsset,
    TransformTrs, Vec2, Vec3, Vec3AnimationTrack,
};

const MAX_DATA_URI_DECODED_BYTES: usize = 512 * 1024 * 1024;
const MAX_DECODED_IMAGE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GltfImportOptions {
    /// Stable asset prefix used by every texture reference and extracted image.
    pub texture_id_prefix: String,
    /// Optional runtime name. The source filename stem is used when omitted.
    pub model_name: Option<String>,
}

impl Default for GltfImportOptions {
    fn default() -> Self {
        Self {
            texture_id_prefix: "imported_model".to_string(),
            model_name: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GltfImageAsset {
    pub asset_id: String,
    pub mime_type: String,
    pub suggested_extension: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GltfImportReport {
    pub node_count: usize,
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub material_count: usize,
    pub image_count: usize,
    pub skin_count: usize,
    pub joint_count: usize,
    pub animation_count: usize,
    pub morph_target_count: usize,
    pub generated_normal_primitive_count: usize,
    pub generated_tangent_primitive_count: usize,
    pub repaired_normal_vertex_count: usize,
    pub repaired_tangent_vertex_count: usize,
    pub warnings: Vec<String>,
}

impl GltfImportReport {
    pub fn is_rigged(&self) -> bool {
        self.skin_count > 0 && self.joint_count > 0
    }

    pub fn is_animated(&self) -> bool {
        self.animation_count > 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedGltfModel {
    pub model: ModelAsset,
    pub images: Vec<GltfImageAsset>,
    pub report: GltfImportReport,
}

#[derive(Debug)]
pub enum GltfImportError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    GitLfsPointer {
        path: PathBuf,
        size: Option<u64>,
    },
    Parse(String),
    MissingBinaryBlob,
    UnsupportedDataUri(String),
    ExternalResourceEscapesSource(PathBuf),
    BufferOutOfBounds {
        index: usize,
        expected: usize,
        actual: usize,
    },
    ImageOutOfBounds {
        index: usize,
    },
    UnsupportedImageMime {
        index: usize,
        mime_type: String,
    },
    ImageDecode {
        index: usize,
        message: String,
    },
    UnsupportedPrimitiveMode {
        mesh: usize,
        primitive: usize,
        mode: Mode,
    },
    MissingPositions {
        mesh: usize,
        primitive: usize,
    },
    AttributeCountMismatch {
        mesh: usize,
        primitive: usize,
        attribute: &'static str,
        expected: usize,
        actual: usize,
    },
    UnsupportedCubicSpline {
        animation: usize,
        channel: usize,
    },
    InvalidMorphWeightTrack {
        animation: usize,
        channel: usize,
    },
    InvalidModel(String),
}

impl Display for GltfImportError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, source } => write!(formatter, "'{}': {source}", path.display()),
            Self::GitLfsPointer { path, size } => {
                if let Some(size) = size {
                    write!(
                        formatter,
                        "'{}' is a Git LFS pointer, not the downloaded GLB (the asset is {size} bytes); run 'git lfs pull' or provide the hydrated file",
                        path.display()
                    )
                } else {
                    write!(
                        formatter,
                        "'{}' is a Git LFS pointer, not the downloaded GLB; run 'git lfs pull' or provide the hydrated file",
                        path.display()
                    )
                }
            }
            Self::Parse(message) => write!(formatter, "could not parse glTF: {message}"),
            Self::MissingBinaryBlob => formatter.write_str("GLB has no embedded binary blob"),
            Self::UnsupportedDataUri(message) => {
                write!(formatter, "could not decode embedded data URI: {message}")
            }
            Self::ExternalResourceEscapesSource(path) => write!(
                formatter,
                "external glTF resource escapes its source directory: '{}'",
                path.display()
            ),
            Self::BufferOutOfBounds {
                index,
                expected,
                actual,
            } => write!(
                formatter,
                "buffer {index} declares {expected} bytes but only {actual} were loaded"
            ),
            Self::ImageOutOfBounds { index } => {
                write!(
                    formatter,
                    "image {index} references bytes outside its buffer"
                )
            }
            Self::UnsupportedImageMime { index, mime_type } => write!(
                formatter,
                "image {index} uses unsupported '{mime_type}'; authoring GLBs must provide PNG, WebP, or JPEG textures"
            ),
            Self::ImageDecode { index, message } => {
                write!(formatter, "could not decode image {index}: {message}")
            }
            Self::UnsupportedPrimitiveMode {
                mesh,
                primitive,
                mode,
            } => write!(
                formatter,
                "mesh {mesh} primitive {primitive} uses unsupported mode {mode:?}; triangulate it before export"
            ),
            Self::MissingPositions { mesh, primitive } => {
                write!(
                    formatter,
                    "mesh {mesh} primitive {primitive} has no POSITION data"
                )
            }
            Self::AttributeCountMismatch {
                mesh,
                primitive,
                attribute,
                expected,
                actual,
            } => write!(
                formatter,
                "mesh {mesh} primitive {primitive} {attribute} has {actual} values, expected {expected}"
            ),
            Self::UnsupportedCubicSpline { animation, channel } => write!(
                formatter,
                "animation {animation} channel {channel} uses cubic spline interpolation; bake it to linear keys"
            ),
            Self::InvalidMorphWeightTrack { animation, channel } => write!(
                formatter,
                "animation {animation} channel {channel} morph weights do not match its mesh targets"
            ),
            Self::InvalidModel(message) => {
                write!(
                    formatter,
                    "imported model failed Lantern validation: {message}"
                )
            }
        }
    }
}

impl Error for GltfImportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Imports a binary glTF file without changing its topology, UVs, PBR material
/// identity, node hierarchy, skin or animation tracks.
///
/// Image payloads are returned as PNG so the caller can write them to its asset
/// tree and register the stable IDs embedded in the model materials. Embedded
/// WebP/JPEG textures and bounded base64 data URIs are decoded and normalized
/// during import.
pub fn import_glb(
    path: impl AsRef<Path>,
    options: &GltfImportOptions,
) -> Result<ImportedGltfModel, GltfImportError> {
    let path = path.as_ref();
    let source_bytes = fs::read(path).map_err(|source| GltfImportError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if let Some(size) = git_lfs_pointer_size(&source_bytes) {
        return Err(GltfImportError::GitLfsPointer {
            path: path.to_path_buf(),
            size: Some(size),
        });
    }
    let gltf = parse_gltf(&source_bytes)?;
    let source_directory = path.parent().unwrap_or_else(|| Path::new("."));
    let buffers = load_buffers(&gltf, source_directory)?;
    let images = load_images(&gltf, &buffers, source_directory, options)?;
    let mut report = GltfImportReport {
        image_count: images.len(),
        ..GltfImportReport::default()
    };
    let materials = import_materials(&gltf, options);
    let meshes = import_meshes(&gltf, &buffers, &mut report)?;
    let nodes = import_nodes(&gltf);
    let skins = import_skins(&gltf, &buffers);
    let animations = import_animations(&gltf, &buffers, &meshes)?;

    let name = options.model_name.clone().unwrap_or_else(|| {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or("imported_glb")
            .to_string()
    });
    let model = ModelAsset {
        name,
        nodes,
        meshes,
        materials,
        skins,
        animations,
    };
    model
        .require_valid()
        .map_err(GltfImportError::InvalidModel)?;

    report.node_count = model.nodes.len();
    report.mesh_count = model.meshes.len();
    report.material_count = model.materials.len();
    report.skin_count = model.skins.len();
    report.joint_count = model.skins.iter().map(|skin| skin.joints.len()).sum();
    report.animation_count = model.animations.len();
    if report.skin_count == 0 {
        report.warnings.push(
            "source is static: production character locomotion still requires a rig and skin weights"
                .to_string(),
        );
    }
    if report.animation_count == 0 {
        report.warnings.push(
            "source has no animation clips: bind-pose rendering is valid, but gameplay motion is not production-ready"
                .to_string(),
        );
    }

    Ok(ImportedGltfModel {
        model,
        images,
        report,
    })
}

fn parse_gltf(source_bytes: &[u8]) -> Result<gltf::Gltf, GltfImportError> {
    let (json_bytes, blob) = if source_bytes.starts_with(b"glTF") {
        let mut glb = gltf::binary::Glb::from_slice(source_bytes)
            .map_err(|error| GltfImportError::Parse(error.to_string()))?;
        (
            glb.json.into_owned(),
            glb.bin.take().map(std::borrow::Cow::into_owned),
        )
    } else {
        (source_bytes.to_vec(), None)
    };

    let mut json: serde_json::Value = serde_json::from_slice(&json_bytes)
        .map_err(|error| GltfImportError::Parse(error.to_string()))?;
    normalize_ext_texture_webp(&mut json)?;
    let normalized_json =
        serde_json::to_vec(&json).map_err(|error| GltfImportError::Parse(error.to_string()))?;
    let root = gltf::json::deserialize::from_slice(&normalized_json)
        .map_err(|error| GltfImportError::Parse(error.to_string()))?;
    let document = gltf::Document::from_json(root)
        .map_err(|error| GltfImportError::Parse(error.to_string()))?;
    Ok(gltf::Gltf { document, blob })
}

fn normalize_ext_texture_webp(json: &mut serde_json::Value) -> Result<(), GltfImportError> {
    let Some(root) = json.as_object_mut() else {
        return Err(GltfImportError::Parse(
            "the glTF JSON root must be an object".to_string(),
        ));
    };

    if let Some(textures) = root
        .get_mut("textures")
        .and_then(|value| value.as_array_mut())
    {
        for (index, texture) in textures.iter_mut().enumerate() {
            let Some(texture) = texture.as_object_mut() else {
                continue;
            };
            let webp_source = texture
                .get("extensions")
                .and_then(|value| value.as_object())
                .and_then(|extensions| extensions.get("EXT_texture_webp"));
            let Some(webp_extension) = webp_source else {
                continue;
            };
            let source = webp_extension
                .as_object()
                .and_then(|extension| extension.get("source"))
                .cloned()
                .ok_or_else(|| {
                    GltfImportError::Parse(format!(
                        "textures[{index}].extensions.EXT_texture_webp.source is missing"
                    ))
                })?;
            texture.insert("source".to_string(), source);

            let remove_extensions = texture
                .get_mut("extensions")
                .and_then(|value| value.as_object_mut())
                .is_some_and(|extensions| {
                    extensions.remove("EXT_texture_webp");
                    extensions.is_empty()
                });
            if remove_extensions {
                texture.remove("extensions");
            }
        }
    }

    for declaration in ["extensionsRequired", "extensionsUsed"] {
        let remove_declaration = root
            .get_mut(declaration)
            .and_then(|value| value.as_array_mut())
            .is_some_and(|extensions| {
                extensions.retain(|extension| extension != "EXT_texture_webp");
                extensions.is_empty()
            });
        if remove_declaration {
            root.remove(declaration);
        }
    }

    Ok(())
}

fn git_lfs_pointer_size(bytes: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    if lines.next()? != "version https://git-lfs.github.com/spec/v1" {
        return None;
    }
    lines.find_map(|line| line.strip_prefix("size ")?.parse::<u64>().ok())
}

fn load_buffers(
    gltf: &gltf::Gltf,
    source_directory: &Path,
) -> Result<Vec<Vec<u8>>, GltfImportError> {
    let mut buffers = Vec::with_capacity(gltf.document.buffers().len());
    for buffer in gltf.document.buffers() {
        let bytes = match buffer.source() {
            gltf::buffer::Source::Bin => gltf
                .blob
                .as_ref()
                .ok_or(GltfImportError::MissingBinaryBlob)?
                .clone(),
            gltf::buffer::Source::Uri(uri) => read_external_resource(source_directory, uri)?,
        };
        if bytes.len() < buffer.length() {
            return Err(GltfImportError::BufferOutOfBounds {
                index: buffer.index(),
                expected: buffer.length(),
                actual: bytes.len(),
            });
        }
        buffers.push(bytes);
    }
    Ok(buffers)
}

fn read_external_resource(source_directory: &Path, uri: &str) -> Result<Vec<u8>, GltfImportError> {
    if uri.starts_with("data:") {
        return decode_data_uri(uri);
    }
    let candidate = source_directory.join(uri);
    let source_root = fs::canonicalize(source_directory).map_err(|source| GltfImportError::Io {
        path: source_directory.to_path_buf(),
        source,
    })?;
    let canonical = fs::canonicalize(&candidate).map_err(|source| GltfImportError::Io {
        path: candidate.clone(),
        source,
    })?;
    if !canonical.starts_with(&source_root) {
        return Err(GltfImportError::ExternalResourceEscapesSource(canonical));
    }
    fs::read(&canonical).map_err(|source| GltfImportError::Io {
        path: canonical,
        source,
    })
}

fn decode_data_uri(uri: &str) -> Result<Vec<u8>, GltfImportError> {
    let encoded = uri
        .strip_prefix("data:")
        .ok_or_else(|| GltfImportError::UnsupportedDataUri("missing data: prefix".to_string()))?;
    let (metadata, payload) = encoded.split_once(',').ok_or_else(|| {
        GltfImportError::UnsupportedDataUri("missing comma separator".to_string())
    })?;
    if !metadata
        .split(';')
        .skip(1)
        .any(|parameter| parameter.eq_ignore_ascii_case("base64"))
    {
        return Err(GltfImportError::UnsupportedDataUri(
            "only base64 payloads are supported".to_string(),
        ));
    }

    let mut significant = 0_usize;
    let mut padding = 0_usize;
    let mut saw_padding = false;
    for byte in payload.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        significant = significant.checked_add(1).ok_or_else(|| {
            GltfImportError::UnsupportedDataUri("encoded length overflowed".to_string())
        })?;
        if byte == b'=' {
            saw_padding = true;
            padding += 1;
            if padding > 2 {
                return Err(GltfImportError::UnsupportedDataUri(
                    "base64 payload has too much padding".to_string(),
                ));
            }
        } else {
            if saw_padding {
                return Err(GltfImportError::UnsupportedDataUri(
                    "base64 padding must end the payload".to_string(),
                ));
            }
            if base64_value(byte).is_none() {
                return Err(GltfImportError::UnsupportedDataUri(format!(
                    "invalid base64 byte 0x{byte:02x}"
                )));
            }
        }
    }
    if !significant.is_multiple_of(4) {
        return Err(GltfImportError::UnsupportedDataUri(
            "base64 payload length is not divisible by four".to_string(),
        ));
    }
    if padding > 0 && significant < 4 {
        return Err(GltfImportError::UnsupportedDataUri(
            "base64 payload is only padding".to_string(),
        ));
    }

    let decoded_length = significant
        .checked_div(4)
        .and_then(|groups| groups.checked_mul(3))
        .and_then(|length| length.checked_sub(padding))
        .ok_or_else(|| {
            GltfImportError::UnsupportedDataUri("decoded length overflowed".to_string())
        })?;
    if decoded_length > MAX_DATA_URI_DECODED_BYTES {
        return Err(GltfImportError::UnsupportedDataUri(format!(
            "decoded payload requires {decoded_length} bytes; the importer limit is {MAX_DATA_URI_DECODED_BYTES} bytes"
        )));
    }

    let mut decoded = Vec::with_capacity(decoded_length);
    let mut quartet = [0_u8; 4];
    let mut quartet_length = 0_usize;
    for byte in payload.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        quartet[quartet_length] = if byte == b'=' {
            64
        } else {
            base64_value(byte).expect("base64 bytes were validated")
        };
        quartet_length += 1;
        if quartet_length == 4 {
            decoded.push((quartet[0] << 2) | (quartet[1] >> 4));
            if quartet[2] != 64 {
                decoded.push((quartet[1] << 4) | (quartet[2] >> 2));
            }
            if quartet[3] != 64 {
                decoded.push((quartet[2] << 6) | quartet[3]);
            }
            quartet_length = 0;
        }
    }
    if decoded.len() != decoded_length {
        return Err(GltfImportError::UnsupportedDataUri(
            "decoded payload length did not match its padding".to_string(),
        ));
    }
    Ok(decoded)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn load_images(
    gltf: &gltf::Gltf,
    buffers: &[Vec<u8>],
    source_directory: &Path,
    options: &GltfImportOptions,
) -> Result<Vec<GltfImageAsset>, GltfImportError> {
    let mut images = Vec::with_capacity(gltf.document.images().len());
    for image in gltf.document.images() {
        let (bytes, mime_type) = match image.source() {
            gltf::image::Source::View { view, mime_type } => {
                let buffer = buffers.get(view.buffer().index()).ok_or(
                    GltfImportError::ImageOutOfBounds {
                        index: image.index(),
                    },
                )?;
                let end = view.offset().checked_add(view.length()).ok_or(
                    GltfImportError::ImageOutOfBounds {
                        index: image.index(),
                    },
                )?;
                let bytes =
                    buffer
                        .get(view.offset()..end)
                        .ok_or(GltfImportError::ImageOutOfBounds {
                            index: image.index(),
                        })?;
                (bytes.to_vec(), mime_type.to_string())
            }
            gltf::image::Source::Uri { uri, mime_type } => {
                let mime_type = mime_type
                    .map(str::to_string)
                    .or_else(|| mime_from_uri(uri))
                    .unwrap_or_else(|| "application/octet-stream".to_string());
                (read_external_resource(source_directory, uri)?, mime_type)
            }
        };
        let bytes = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            bytes
        } else if is_webp(&bytes) {
            webp_to_png(image.index(), &bytes)?
        } else if is_jpeg(&bytes) {
            jpeg_to_png(image.index(), &bytes)?
        } else {
            return Err(GltfImportError::UnsupportedImageMime {
                index: image.index(),
                mime_type,
            });
        };
        images.push(GltfImageAsset {
            asset_id: texture_asset_id(&options.texture_id_prefix, image.index()),
            mime_type: "image/png".to_string(),
            suggested_extension: "png".to_string(),
            bytes,
        });
    }
    Ok(images)
}

fn mime_from_uri(uri: &str) -> Option<String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let metadata = data.split_once(',')?.0;
        let mime_type = metadata.split(';').next()?.trim();
        return (!mime_type.is_empty()).then(|| mime_type.to_ascii_lowercase());
    }

    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    let lowercase = path.to_ascii_lowercase();
    if lowercase.ends_with(".png") {
        Some("image/png".to_string())
    } else if lowercase.ends_with(".webp") {
        Some("image/webp".to_string())
    } else if lowercase.ends_with(".jpg") || lowercase.ends_with(".jpeg") {
        Some("image/jpeg".to_string())
    } else {
        None
    }
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff])
}

fn webp_to_png(index: usize, bytes: &[u8]) -> Result<Vec<u8>, GltfImportError> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|error| {
        GltfImportError::ImageDecode {
            index,
            message: error.to_string(),
        }
    })?;
    if decoder.is_animated() {
        return Err(GltfImportError::ImageDecode {
            index,
            message: "animated WebP textures are unsupported".to_string(),
        });
    }
    let (width, height) = decoder.dimensions();
    let decoded_length =
        decoder
            .output_buffer_size()
            .ok_or_else(|| GltfImportError::ImageDecode {
                index,
                message: "decoded texture size overflowed".to_string(),
            })?;
    if decoded_length > MAX_DECODED_IMAGE_BYTES {
        return Err(GltfImportError::ImageDecode {
            index,
            message: format!(
                "decoded texture requires {decoded_length} bytes; the authoring limit is {MAX_DECODED_IMAGE_BYTES} bytes"
            ),
        });
    }
    let has_alpha = decoder.has_alpha();
    let mut decoded = vec![0; decoded_length];
    decoder
        .read_image(&mut decoded)
        .map_err(|error| GltfImportError::ImageDecode {
            index,
            message: error.to_string(),
        })?;

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(if has_alpha {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| GltfImportError::ImageDecode {
                index,
                message: error.to_string(),
            })?;
        writer
            .write_image_data(&decoded)
            .map_err(|error| GltfImportError::ImageDecode {
                index,
                message: error.to_string(),
            })?;
    }
    Ok(png_bytes)
}

fn jpeg_to_png(index: usize, bytes: &[u8]) -> Result<Vec<u8>, GltfImportError> {
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    decoder.set_max_decoding_buffer_size(MAX_DECODED_IMAGE_BYTES);
    decoder
        .read_info()
        .map_err(|error| GltfImportError::ImageDecode {
            index,
            message: error.to_string(),
        })?;
    let info = decoder.info().ok_or_else(|| GltfImportError::ImageDecode {
        index,
        message: "JPEG metadata is missing".to_string(),
    })?;
    if info.pixel_format == jpeg_decoder::PixelFormat::L16 {
        return Err(GltfImportError::ImageDecode {
            index,
            message: "16-bit grayscale JPEG textures are unsupported".to_string(),
        });
    }
    let expected_length = usize::from(info.width)
        .checked_mul(usize::from(info.height))
        .and_then(|pixels| pixels.checked_mul(info.pixel_format.pixel_bytes()))
        .ok_or_else(|| GltfImportError::ImageDecode {
            index,
            message: "decoded JPEG size overflowed".to_string(),
        })?;
    if expected_length > MAX_DECODED_IMAGE_BYTES {
        return Err(GltfImportError::ImageDecode {
            index,
            message: format!(
                "decoded texture requires {expected_length} bytes; the authoring limit is {MAX_DECODED_IMAGE_BYTES} bytes"
            ),
        });
    }
    let decoded = decoder
        .decode()
        .map_err(|error| GltfImportError::ImageDecode {
            index,
            message: error.to_string(),
        })?;
    if decoded.len() != expected_length {
        return Err(GltfImportError::ImageDecode {
            index,
            message: format!(
                "decoded JPEG returned {} bytes, expected {expected_length}",
                decoded.len()
            ),
        });
    }

    let mut converted = Vec::new();
    let (color_type, image_data): (png::ColorType, &[u8]) = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => (png::ColorType::Grayscale, &decoded),
        jpeg_decoder::PixelFormat::RGB24 => (png::ColorType::Rgb, &decoded),
        jpeg_decoder::PixelFormat::CMYK32 => {
            converted.reserve(decoded.len() / 4 * 3);
            for pixel in decoded.chunks_exact(4) {
                let key = u16::from(pixel[3]);
                for component in &pixel[..3] {
                    let value = ((255 - u16::from(*component)) * (255 - key) + 127) / 255;
                    converted.push(value as u8);
                }
            }
            (png::ColorType::Rgb, &converted)
        }
        jpeg_decoder::PixelFormat::L16 => unreachable!("L16 was rejected above"),
    };

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(
            &mut png_bytes,
            u32::from(info.width),
            u32::from(info.height),
        );
        encoder.set_color(color_type);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| GltfImportError::ImageDecode {
                index,
                message: error.to_string(),
            })?;
        writer
            .write_image_data(image_data)
            .map_err(|error| GltfImportError::ImageDecode {
                index,
                message: error.to_string(),
            })?;
    }
    Ok(png_bytes)
}

fn texture_asset_id(prefix: &str, image_index: usize) -> String {
    format!("{prefix}_image_{image_index}")
}

fn import_materials(gltf: &gltf::Gltf, options: &GltfImportOptions) -> Vec<PbrMaterialAsset> {
    gltf.document
        .materials()
        .map(|material| {
            let pbr = material.pbr_metallic_roughness();
            let base_color_texture = pbr.base_color_texture().map(|texture| {
                texture_ref(
                    &options.texture_id_prefix,
                    texture.texture().source().index(),
                    texture.tex_coord(),
                )
            });
            let metallic_roughness_texture = pbr.metallic_roughness_texture().map(|texture| {
                texture_ref(
                    &options.texture_id_prefix,
                    texture.texture().source().index(),
                    texture.tex_coord(),
                )
            });
            let normal_texture = material.normal_texture();
            let occlusion_texture = material.occlusion_texture();
            let emissive_texture = material.emissive_texture();
            PbrMaterialAsset {
                name: material
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("material_{}", material.index().unwrap_or(0))),
                base_color_factor: pbr.base_color_factor(),
                base_color_texture,
                metallic_factor: pbr.metallic_factor(),
                roughness_factor: pbr.roughness_factor(),
                metallic_roughness_texture,
                normal_texture: normal_texture.as_ref().map(|texture| {
                    texture_ref(
                        &options.texture_id_prefix,
                        texture.texture().source().index(),
                        texture.tex_coord(),
                    )
                }),
                normal_scale: normal_texture.map_or(1.0, |texture| texture.scale()),
                occlusion_texture: occlusion_texture.as_ref().map(|texture| {
                    texture_ref(
                        &options.texture_id_prefix,
                        texture.texture().source().index(),
                        texture.tex_coord(),
                    )
                }),
                occlusion_strength: occlusion_texture.map_or(1.0, |texture| texture.strength()),
                emissive_factor: Vec3::from(material.emissive_factor()),
                emissive_texture: emissive_texture.map(|texture| {
                    texture_ref(
                        &options.texture_id_prefix,
                        texture.texture().source().index(),
                        texture.tex_coord(),
                    )
                }),
                emissive_strength: material.emissive_strength().unwrap_or(1.0),
                alpha_mode: match material.alpha_mode() {
                    gltf::material::AlphaMode::Opaque => PbrAlphaMode::Opaque,
                    gltf::material::AlphaMode::Mask => PbrAlphaMode::Mask {
                        cutoff: material.alpha_cutoff().unwrap_or(0.5),
                    },
                    gltf::material::AlphaMode::Blend => PbrAlphaMode::Blend,
                },
                double_sided: material.double_sided(),
            }
        })
        .collect()
}

fn texture_ref(prefix: &str, image_index: usize, tex_coord: u32) -> PbrTextureRef {
    PbrTextureRef::new(texture_asset_id(prefix, image_index))
        .with_tex_coord(tex_coord.try_into().unwrap_or(u8::MAX))
}

fn import_meshes(
    gltf: &gltf::Gltf,
    buffers: &[Vec<u8>],
    report: &mut GltfImportReport,
) -> Result<Vec<ModelMeshAsset>, GltfImportError> {
    let mut meshes = Vec::with_capacity(gltf.document.meshes().len());
    for mesh in gltf.document.meshes() {
        let morph_target_names =
            parse_morph_target_names(mesh.extras().as_ref().map(|extras| extras.get()));
        let mut primitives = Vec::with_capacity(mesh.primitives().len());
        for primitive in mesh.primitives() {
            let mesh_index = mesh.index();
            let primitive_index = primitive.index();
            if primitive.mode() != Mode::Triangles {
                return Err(GltfImportError::UnsupportedPrimitiveMode {
                    mesh: mesh_index,
                    primitive: primitive_index,
                    mode: primitive.mode(),
                });
            }
            let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let positions = reader
                .read_positions()
                .ok_or(GltfImportError::MissingPositions {
                    mesh: mesh_index,
                    primitive: primitive_index,
                })?
                .map(Vec3::from)
                .collect::<Vec<_>>();
            let vertex_count = positions.len();
            let indices = reader
                .read_indices()
                .map(|indices| indices.into_u32().collect::<Vec<_>>())
                .unwrap_or_else(|| (0..vertex_count as u32).collect());
            let mut normals = reader
                .read_normals()
                .map(|values| values.map(Vec3::from).collect::<Vec<_>>())
                .unwrap_or_default();
            if normals.is_empty() {
                normals = generated_normals(&positions, &indices);
                report.generated_normal_primitive_count += 1;
            }
            require_count(
                mesh_index,
                primitive_index,
                "NORMAL",
                vertex_count,
                normals.len(),
            )?;
            report.repaired_normal_vertex_count +=
                repair_invalid_normals(&positions, &indices, &mut normals);
            let uv0 = reader
                .read_tex_coords(0)
                .map(|values| values.into_f32().map(Vec2::from).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![Vec2::new(0.0, 0.0); vertex_count]);
            require_count(
                mesh_index,
                primitive_index,
                "TEXCOORD_0",
                vertex_count,
                uv0.len(),
            )?;
            let uv1 = reader
                .read_tex_coords(1)
                .map(|values| values.into_f32().map(Vec2::from).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![Vec2::new(0.0, 0.0); vertex_count]);
            require_count(
                mesh_index,
                primitive_index,
                "TEXCOORD_1",
                vertex_count,
                uv1.len(),
            )?;
            let colors = reader
                .read_colors(0)
                .map(|values| values.into_rgba_f32().collect::<Vec<_>>())
                .unwrap_or_else(|| vec![[1.0; 4]; vertex_count]);
            require_count(
                mesh_index,
                primitive_index,
                "COLOR_0",
                vertex_count,
                colors.len(),
            )?;
            let joints = reader
                .read_joints(0)
                .map(|values| values.into_u16().collect::<Vec<_>>())
                .unwrap_or_else(|| vec![[0; 4]; vertex_count]);
            require_count(
                mesh_index,
                primitive_index,
                "JOINTS_0",
                vertex_count,
                joints.len(),
            )?;
            let mut weights = reader
                .read_weights(0)
                .map(|values| values.into_f32().collect::<Vec<_>>())
                .unwrap_or_else(|| vec![[0.0; 4]; vertex_count]);
            require_count(
                mesh_index,
                primitive_index,
                "WEIGHTS_0",
                vertex_count,
                weights.len(),
            )?;
            for weights in &mut weights {
                normalize_weights(weights);
            }
            let mut tangents = reader
                .read_tangents()
                .map(|values| values.collect::<Vec<_>>());
            if tangents.is_none() {
                tangents = Some(generated_tangents(&positions, &normals, &uv0, &indices));
                report.generated_tangent_primitive_count += 1;
            }
            let mut tangents = tangents.unwrap_or_default();
            require_count(
                mesh_index,
                primitive_index,
                "TANGENT",
                vertex_count,
                tangents.len(),
            )?;
            if tangents.iter().any(|tangent| !valid_tangent(*tangent)) {
                let generated = generated_tangents(&positions, &normals, &uv0, &indices);
                for (authored, fallback) in tangents.iter_mut().zip(generated) {
                    if !valid_tangent(*authored) {
                        *authored = fallback;
                        report.repaired_tangent_vertex_count += 1;
                    }
                }
            }

            let vertices = (0..vertex_count)
                .map(|index| ModelVertex {
                    position: positions[index],
                    normal: normals[index].normalized(),
                    tangent: tangents[index],
                    tex_coord_0: uv0[index],
                    tex_coord_1: uv1[index],
                    color: colors[index],
                    joints: joints[index],
                    weights: weights[index],
                })
                .collect::<Vec<_>>();
            let mut morph_targets = Vec::new();
            for (target_index, (position, normal, tangent)) in
                reader.read_morph_targets().enumerate()
            {
                let position_deltas = position
                    .map(|values| values.map(Vec3::from).collect::<Vec<_>>())
                    .unwrap_or_else(|| vec![Vec3::ZERO; vertex_count]);
                let normal_deltas = normal
                    .map(|values| values.map(Vec3::from).collect::<Vec<_>>())
                    .unwrap_or_default();
                let tangent_deltas = tangent
                    .map(|values| values.map(Vec3::from).collect::<Vec<_>>())
                    .unwrap_or_default();
                require_count(
                    mesh_index,
                    primitive_index,
                    "morph POSITION",
                    vertex_count,
                    position_deltas.len(),
                )?;
                if !normal_deltas.is_empty() {
                    require_count(
                        mesh_index,
                        primitive_index,
                        "morph NORMAL",
                        vertex_count,
                        normal_deltas.len(),
                    )?;
                }
                if !tangent_deltas.is_empty() {
                    require_count(
                        mesh_index,
                        primitive_index,
                        "morph TANGENT",
                        vertex_count,
                        tangent_deltas.len(),
                    )?;
                }
                morph_targets.push(MorphTargetAsset {
                    name: morph_target_names
                        .get(target_index)
                        .cloned()
                        .unwrap_or_else(|| format!("morph_{target_index}")),
                    position_deltas,
                    normal_deltas,
                    tangent_deltas,
                });
            }
            report.primitive_count += 1;
            report.vertex_count += vertex_count;
            report.triangle_count += indices.len() / 3;
            report.morph_target_count += morph_targets.len();
            primitives.push(ModelPrimitiveAsset {
                vertices,
                indices,
                material: primitive.material().index(),
                morph_targets,
            });
        }
        meshes.push(ModelMeshAsset {
            name: mesh
                .name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("mesh_{}", mesh.index())),
            primitives,
        });
    }
    Ok(meshes)
}

/// Blender and most DCC exporters store blendshape names in the de-facto
/// standard `mesh.extras.targetNames` array. glTF core keeps target payloads
/// ordered but otherwise anonymous, so retaining this metadata is necessary
/// for gameplay channels such as blink and mouth-open to survive conversion.
fn parse_morph_target_names(extras: Option<&str>) -> Vec<String> {
    let Some(extras) = extras else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(extras) else {
        return Vec::new();
    };
    value
        .get("targetNames")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

fn require_count(
    mesh: usize,
    primitive: usize,
    attribute: &'static str,
    expected: usize,
    actual: usize,
) -> Result<(), GltfImportError> {
    if expected == actual {
        Ok(())
    } else {
        Err(GltfImportError::AttributeCountMismatch {
            mesh,
            primitive,
            attribute,
            expected,
            actual,
        })
    }
}

fn generated_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for triangle in indices.chunks_exact(3) {
        let Some((&a, &b, &c)) = triangle
            .first()
            .zip(triangle.get(1))
            .zip(triangle.get(2))
            .map(|((a, b), c)| (a, b, c))
        else {
            continue;
        };
        let Some((a, b, c)) = positions
            .get(a as usize)
            .zip(positions.get(b as usize))
            .zip(positions.get(c as usize))
            .map(|((a, b), c)| (*a, *b, *c))
        else {
            continue;
        };
        let normal = (b - a).cross(c - a);
        for index in triangle {
            if let Some(target) = normals.get_mut(*index as usize) {
                *target += normal;
            }
        }
    }
    normals
        .into_iter()
        .map(|normal| {
            if valid_normal(normal) {
                normal.normalized()
            } else {
                Vec3::Y
            }
        })
        .collect()
}

fn repair_invalid_normals(positions: &[Vec3], indices: &[u32], normals: &mut [Vec3]) -> usize {
    if normals.iter().all(|normal| valid_normal(*normal)) {
        return 0;
    }
    let generated = generated_normals(positions, indices);
    let mut repaired = 0;
    for (authored, fallback) in normals.iter_mut().zip(generated) {
        if !valid_normal(*authored) {
            *authored = fallback;
            repaired += 1;
        }
    }
    repaired
}

fn valid_normal(normal: Vec3) -> bool {
    let length = normal.len();
    normal.is_finite() && length.is_finite() && length > 0.000_001
}

fn generated_tangents(
    positions: &[Vec3],
    normals: &[Vec3],
    uv: &[Vec2],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let mut tangent = vec![Vec3::ZERO; positions.len()];
    let mut bitangent = vec![Vec3::ZERO; positions.len()];
    for triangle in indices.chunks_exact(3) {
        let [a, b, c] = [
            triangle[0] as usize,
            triangle[1] as usize,
            triangle[2] as usize,
        ];
        let (Some(&p0), Some(&p1), Some(&p2)) =
            (positions.get(a), positions.get(b), positions.get(c))
        else {
            continue;
        };
        let (Some(&uv0), Some(&uv1), Some(&uv2)) = (uv.get(a), uv.get(b), uv.get(c)) else {
            continue;
        };
        let edge1 = p1 - p0;
        let edge2 = p2 - p0;
        let delta1 = uv1 - uv0;
        let delta2 = uv2 - uv0;
        let denominator = delta1.x * delta2.y - delta1.y * delta2.x;
        if !denominator.is_finite() || denominator.abs() <= 0.000_000_1 {
            continue;
        }
        let reciprocal = denominator.recip();
        let s = (edge1 * delta2.y - edge2 * delta1.y) * reciprocal;
        let t = (edge2 * delta1.x - edge1 * delta2.x) * reciprocal;
        for index in [a, b, c] {
            tangent[index] += s;
            bitangent[index] += t;
        }
    }
    (0..positions.len())
        .map(|index| {
            let normal = normals.get(index).copied().unwrap_or(Vec3::Y).normalized();
            let authored = tangent[index] - normal * normal.dot(tangent[index]);
            let tangent = if valid_normal(authored) {
                authored.normalized()
            } else {
                fallback_tangent(normal)
            };
            let sign = if normal.cross(tangent).dot(bitangent[index]) < 0.0 {
                -1.0
            } else {
                1.0
            };
            [tangent.x, tangent.y, tangent.z, sign]
        })
        .collect()
}

fn valid_tangent(tangent: [f32; 4]) -> bool {
    let direction = Vec3::new(tangent[0], tangent[1], tangent[2]);
    direction.is_finite()
        && direction.len() > 0.000_001
        && tangent[3].is_finite()
        && tangent[3].abs() > 0.000_001
}

fn fallback_tangent(normal: Vec3) -> Vec3 {
    let axis = if normal.y.abs() < 0.95 {
        Vec3::Y
    } else {
        Vec3::X
    };
    axis.cross(normal).normalized()
}

fn normalize_weights(weights: &mut [f32; 4]) {
    let sum = weights.iter().sum::<f32>();
    if sum.is_finite() && sum > 0.000_001 {
        for weight in weights {
            *weight /= sum;
        }
    } else {
        *weights = [0.0; 4];
    }
}

fn import_nodes(gltf: &gltf::Gltf) -> Vec<ModelNodeAsset> {
    let mut parents = vec![None; gltf.document.nodes().len()];
    for node in gltf.document.nodes() {
        for child in node.children() {
            parents[child.index()] = Some(node.index());
        }
    }
    gltf.document
        .nodes()
        .map(|node| {
            let (translation, rotation, scale) = node.transform().decomposed();
            ModelNodeAsset {
                name: node
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("node_{}", node.index())),
                parent: parents[node.index()],
                local_transform: TransformTrs {
                    translation: Vec3::from(translation),
                    rotation: Quat::from(rotation).normalized(),
                    scale: Vec3::from(scale),
                },
                mesh: node.mesh().map(|mesh| mesh.index()),
                skin: node.skin().map(|skin| skin.index()),
                morph_weights: node
                    .weights()
                    .map(|weights| weights.to_vec())
                    .unwrap_or_default(),
            }
        })
        .collect()
}

fn import_skins(gltf: &gltf::Gltf, buffers: &[Vec<u8>]) -> Vec<SkinAsset> {
    gltf.document
        .skins()
        .map(|skin| {
            let joints = skin.joints().map(|joint| joint.index()).collect::<Vec<_>>();
            let reader = skin.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let inverse_bind_matrices = reader
                .read_inverse_bind_matrices()
                .map(|matrices| matrices.map(mat4_from_gltf).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![Mat4::IDENTITY; joints.len()]);
            SkinAsset {
                name: skin
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("skin_{}", skin.index())),
                skeleton_root: skin.skeleton().map(|node| node.index()),
                joints,
                inverse_bind_matrices,
            }
        })
        .collect()
}

fn mat4_from_gltf(columns: [[f32; 4]; 4]) -> Mat4 {
    let mut rows = [[0.0; 4]; 4];
    for (column_index, column) in columns.into_iter().enumerate() {
        for (row_index, value) in column.into_iter().enumerate() {
            rows[row_index][column_index] = value;
        }
    }
    Mat4 { m: rows }
}

fn import_animations(
    gltf: &gltf::Gltf,
    buffers: &[Vec<u8>],
    meshes: &[ModelMeshAsset],
) -> Result<Vec<AnimationClip>, GltfImportError> {
    let mut animations = Vec::with_capacity(gltf.document.animations().len());
    for animation in gltf.document.animations() {
        let mut channels = Vec::with_capacity(animation.channels().size_hint().0);
        let mut duration = 0.0_f32;
        for channel in animation.channels() {
            let interpolation = match channel.sampler().interpolation() {
                gltf::animation::Interpolation::Step => AnimationInterpolation::Step,
                gltf::animation::Interpolation::Linear => AnimationInterpolation::Linear,
                gltf::animation::Interpolation::CubicSpline => {
                    return Err(GltfImportError::UnsupportedCubicSpline {
                        animation: animation.index(),
                        channel: channel.index(),
                    });
                }
            };
            let reader = channel.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let Some(times) = reader
                .read_inputs()
                .map(|values| values.collect::<Vec<_>>())
            else {
                continue;
            };
            duration = duration.max(times.last().copied().unwrap_or(0.0));
            let node = channel.target().node();
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let imported = match outputs {
                ReadOutputs::Translations(values) => AnimationChannel::Translation {
                    node: node.index(),
                    track: Vec3AnimationTrack {
                        times,
                        values: values.map(Vec3::from).collect(),
                        interpolation,
                    },
                },
                ReadOutputs::Rotations(values) => AnimationChannel::Rotation {
                    node: node.index(),
                    track: QuatAnimationTrack {
                        times,
                        values: values
                            .into_f32()
                            .map(|value| Quat::from(value).normalized())
                            .collect(),
                        interpolation,
                    },
                },
                ReadOutputs::Scales(values) => AnimationChannel::Scale {
                    node: node.index(),
                    track: Vec3AnimationTrack {
                        times,
                        values: values.map(Vec3::from).collect(),
                        interpolation,
                    },
                },
                ReadOutputs::MorphTargetWeights(values) => {
                    let target_count = node
                        .mesh()
                        .and_then(|mesh| meshes.get(mesh.index()))
                        .and_then(|mesh| mesh.primitives.first())
                        .map(|primitive| primitive.morph_targets.len())
                        .unwrap_or(0);
                    let flat = values.into_f32().collect::<Vec<_>>();
                    if target_count == 0 || flat.len() != times.len() * target_count {
                        return Err(GltfImportError::InvalidMorphWeightTrack {
                            animation: animation.index(),
                            channel: channel.index(),
                        });
                    }
                    AnimationChannel::MorphWeights {
                        node: node.index(),
                        track: MorphWeightAnimationTrack {
                            times,
                            values: flat
                                .chunks_exact(target_count)
                                .map(<[f32]>::to_vec)
                                .collect(),
                            interpolation,
                        },
                    }
                }
            };
            channels.push(imported);
        }
        if !channels.is_empty() {
            animations.push(AnimationClip {
                name: animation
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("animation_{}", animation.index())),
                duration,
                channels,
            });
        }
    }
    Ok(animations)
}

impl From<[f32; 2]> for Vec2 {
    fn from(value: [f32; 2]) -> Self {
        Self::new(value[0], value[1])
    }
}

impl From<[f32; 3]> for Vec3 {
    fn from(value: [f32; 3]) -> Self {
        Self::new(value[0], value[1], value[2])
    }
}

impl From<[f32; 4]> for Quat {
    fn from(value: [f32; 4]) -> Self {
        Self::new(value[0], value[1], value[2], value[3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn reports_hydration_instead_of_parsing_a_git_lfs_pointer() {
        let path = std::env::temp_dir().join(format!(
            "lantern_model_gltf_lfs_{}_{}.glb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(
            &path,
            b"version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 15430576\n",
        )
        .unwrap();

        let error = import_glb(&path, &GltfImportOptions::default()).unwrap_err();
        let _ = fs::remove_file(&path);

        assert!(matches!(
            error,
            GltfImportError::GitLfsPointer {
                size: Some(15430576),
                ..
            }
        ));
        assert!(error.to_string().contains("git lfs pull"));
    }

    #[test]
    fn generated_normals_and_tangents_are_finite() {
        let positions = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let uv = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ];
        let normals = generated_normals(&positions, &[0, 1, 2]);
        let tangents = generated_tangents(&positions, &normals, &uv, &[0, 1, 2]);
        assert_eq!(normals, vec![Vec3::Z; 3]);
        assert!(tangents.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn repairs_only_invalid_authored_normals() {
        let positions = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let authored = Vec3::new(0.0, 1.0, 0.0);
        let mut normals = [authored, Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 0.0)];

        assert_eq!(
            repair_invalid_normals(&positions, &[0, 1, 2], &mut normals),
            2
        );
        assert_eq!(normals[0], authored);
        assert_eq!(normals[1], Vec3::Z);
        assert_eq!(normals[2], Vec3::Z);
    }

    #[test]
    fn generated_weights_are_normalized_or_static() {
        let mut authored = [0.2, 0.3, 0.0, 0.0];
        normalize_weights(&mut authored);
        assert!((authored.iter().sum::<f32>() - 1.0).abs() < 0.000_01);
        let mut invalid = [f32::NAN, 0.0, 0.0, 0.0];
        normalize_weights(&mut invalid);
        assert_eq!(invalid, [0.0; 4]);
    }

    #[test]
    fn dcc_morph_target_names_survive_mesh_extras() {
        assert_eq!(
            parse_morph_target_names(Some(
                r#"{"targetNames":["blink","mouth open","  alert brow  "]}"#,
            )),
            ["blink", "mouth open", "alert brow"]
        );
        assert!(parse_morph_target_names(Some(r#"{"unrelated":true}"#)).is_empty());
    }

    #[test]
    fn imports_a_minimal_embedded_triangle_glb() {
        let path = std::env::temp_dir().join(format!(
            "lantern_model_gltf_{}_{}.glb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(&path, minimal_triangle_glb()).unwrap();
        let imported = import_glb(
            &path,
            &GltfImportOptions {
                texture_id_prefix: "test_character".to_string(),
                model_name: Some("test_character".to_string()),
            },
        )
        .unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(imported.model.name, "test_character");
        assert_eq!(imported.report.mesh_count, 1);
        assert_eq!(imported.report.primitive_count, 1);
        assert_eq!(imported.report.vertex_count, 3);
        assert_eq!(imported.report.triangle_count, 1);
        assert_eq!(imported.report.generated_normal_primitive_count, 1);
        assert_eq!(imported.report.generated_tangent_primitive_count, 1);
        assert!(!imported.report.is_rigged());
        assert!(imported.images.is_empty());
        imported.model.require_valid().unwrap();
    }

    #[test]
    fn preserves_embedded_png_and_pbr_texture_identity() {
        let path = std::env::temp_dir().join(format!(
            "lantern_model_gltf_pbr_{}_{}.glb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let (glb, expected_png) = minimal_textured_triangle_glb();
        fs::write(&path, glb).unwrap();
        let imported = import_glb(
            &path,
            &GltfImportOptions {
                texture_id_prefix: "mae_candidate".to_string(),
                model_name: None,
            },
        )
        .unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(imported.images.len(), 1);
        assert_eq!(imported.images[0].asset_id, "mae_candidate_image_0");
        assert_eq!(imported.images[0].bytes, expected_png);
        let material = &imported.model.materials[0];
        assert_eq!(material.name, "paint");
        assert_eq!(material.base_color_factor, [0.8, 0.7, 0.6, 1.0]);
        assert_eq!(material.metallic_factor, 0.1);
        assert_eq!(material.roughness_factor, 0.8);
        for texture in [
            material.base_color_texture.as_ref(),
            material.metallic_roughness_texture.as_ref(),
            material.normal_texture.as_ref(),
            material.occlusion_texture.as_ref(),
        ] {
            assert_eq!(texture.unwrap().asset_id, "mae_candidate_image_0");
        }
        assert_eq!(material.normal_scale, 0.7);
        assert_eq!(material.occlusion_strength, 0.6);
        assert_eq!(material.emissive_strength, 1.0);
        assert!(material.double_sided);
    }

    #[test]
    fn imports_ext_texture_webp_and_normalizes_it_to_png() {
        let path = std::env::temp_dir().join(format!(
            "lantern_model_gltf_webp_{}_{}.glb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut webp_bytes = Vec::new();
        image_webp::WebPEncoder::new(&mut webp_bytes)
            .encode(&[24, 96, 192, 255], 1, 1, image_webp::ColorType::Rgba8)
            .unwrap();
        fs::write(
            &path,
            textured_triangle_glb(&webp_bytes, "image/webp", true),
        )
        .unwrap();

        let imported = import_glb(
            &path,
            &GltfImportOptions {
                texture_id_prefix: "pixal3d".to_string(),
                model_name: None,
            },
        )
        .unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(imported.images.len(), 1);
        assert_eq!(imported.images[0].mime_type, "image/png");
        assert_eq!(imported.images[0].suggested_extension, "png");
        assert!(imported.images[0].bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(
            imported.model.materials[0]
                .base_color_texture
                .as_ref()
                .unwrap()
                .asset_id,
            "pixal3d_image_0"
        );
    }

    #[test]
    fn decodes_strict_bounded_base64_data_uris() {
        assert_eq!(
            decode_data_uri("data:application/octet-stream;base64,AAEC A/8=\n").unwrap(),
            [0, 1, 2, 3, 255]
        );
        assert!(
            decode_data_uri("data:application/octet-stream,plain-text")
                .unwrap_err()
                .to_string()
                .contains("only base64 payloads")
        );
        assert!(
            decode_data_uri("data:application/octet-stream;base64,AA=A")
                .unwrap_err()
                .to_string()
                .contains("padding must end")
        );
        assert!(
            decode_data_uri("data:application/octet-stream;base64,AA*A")
                .unwrap_err()
                .to_string()
                .contains("invalid base64 byte")
        );
    }

    #[test]
    fn imports_hunyuan_style_data_uri_jpeg_mislabeled_as_png() {
        const TINY_JPEG_BASE64: &str = concat!(
            "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoH",
            "BwYIDAoMDAsKCwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQME",
            "BAUEBQkFBQkUDQsNFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQU",
            "FBQUFBQUFBQUFBQUFBT/wAARCAABAAEDAREAAhEBAxEB/8QAFAABAAAAAAAAAAAA",
            "AAAAAAAAB//EABQQAQAAAAAAAAAAAAAAAAAAAAD/xAAUAQEAAAAAAAAAAAAAAAAAAA",
            "AH/8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAwDAQACEQMRAD8AWxIUH//Z"
        );
        let path = std::env::temp_dir().join(format!(
            "lantern_model_gltf_hunyuan_data_uri_{}_{}.glb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(
            &path,
            data_uri_textured_triangle_glb(TINY_JPEG_BASE64, "image/png"),
        )
        .unwrap();

        let imported = import_glb(
            &path,
            &GltfImportOptions {
                texture_id_prefix: "hunyuan".to_string(),
                model_name: None,
            },
        )
        .unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(imported.images.len(), 1);
        assert_eq!(imported.images[0].mime_type, "image/png");
        assert_eq!(imported.images[0].suggested_extension, "png");
        assert!(imported.images[0].bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(
            imported.model.materials[0]
                .base_color_texture
                .as_ref()
                .unwrap()
                .asset_id,
            "hunyuan_image_0"
        );
    }

    fn minimal_triangle_glb() -> Vec<u8> {
        let mut binary = Vec::with_capacity(68);
        for value in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0_u16, 1, 2] {
            binary.extend_from_slice(&index.to_le_bytes());
        }
        while binary.len() % 4 != 0 {
            binary.push(0);
        }
        let mut json = br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":68}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36,"target":34962},{"buffer":0,"byteOffset":36,"byteLength":24,"target":34962},{"buffer":0,"byteOffset":60,"byteLength":6,"target":34963}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"},{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}],"meshes":[{"name":"triangle","primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2}]}],"nodes":[{"name":"root","mesh":0}],"scenes":[{"nodes":[0]}],"scene":0}"#.to_vec();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }

        let total_length = 12 + 8 + json.len() + 8 + binary.len();
        let mut glb = Vec::with_capacity(total_length);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total_length as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(binary.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
        glb.extend_from_slice(&binary);
        glb
    }

    fn minimal_textured_triangle_glb() -> (Vec<u8>, Vec<u8>) {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[204, 153, 102, 255]).unwrap();
        }

        let glb = textured_triangle_glb(&png_bytes, "image/png", false);
        (glb, png_bytes)
    }

    fn textured_triangle_glb(
        image_bytes: &[u8],
        mime_type: &str,
        use_webp_extension: bool,
    ) -> Vec<u8> {
        let mut binary = Vec::with_capacity(68 + image_bytes.len() + 3);
        for value in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0_u16, 1, 2] {
            binary.extend_from_slice(&index.to_le_bytes());
        }
        while binary.len() < 68 {
            binary.push(0);
        }
        binary.extend_from_slice(image_bytes);
        let declared_binary_length = binary.len();
        while binary.len() % 4 != 0 {
            binary.push(0);
        }

        let (extension_declarations, texture) = if use_webp_extension {
            (
                r#""extensionsUsed":["EXT_texture_webp"],"extensionsRequired":["EXT_texture_webp"],"#,
                r#"{"extensions":{"EXT_texture_webp":{"source":0}}}"#,
            )
        } else {
            ("", r#"{"source":0}"#)
        };

        let mut json = format!(
            concat!(
                "{{\"asset\":{{\"version\":\"2.0\"}},",
                "{extension_declarations}",
                "\"buffers\":[{{\"byteLength\":{declared_binary_length}}}],",
                "\"bufferViews\":[",
                "{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":36,\"target\":34962}},",
                "{{\"buffer\":0,\"byteOffset\":36,\"byteLength\":24,\"target\":34962}},",
                "{{\"buffer\":0,\"byteOffset\":60,\"byteLength\":6,\"target\":34963}},",
                "{{\"buffer\":0,\"byteOffset\":68,\"byteLength\":{image_length}}}],",
                "\"accessors\":[",
                "{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,0]}},",
                "{{\"bufferView\":1,\"componentType\":5126,\"count\":3,\"type\":\"VEC2\"}},",
                "{{\"bufferView\":2,\"componentType\":5123,\"count\":3,\"type\":\"SCALAR\"}}],",
                "\"images\":[{{\"bufferView\":3,\"mimeType\":\"{mime_type}\"}}],",
                "\"textures\":[{texture}],",
                "\"materials\":[{{\"name\":\"paint\",\"doubleSided\":true,",
                "\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.8,0.7,0.6,1.0],\"baseColorTexture\":{{\"index\":0}},\"metallicFactor\":0.1,\"roughnessFactor\":0.8,\"metallicRoughnessTexture\":{{\"index\":0}}}},",
                "\"normalTexture\":{{\"index\":0,\"scale\":0.7}},\"occlusionTexture\":{{\"index\":0,\"strength\":0.6}}}}],",
                "\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0,\"TEXCOORD_0\":1}},\"indices\":2,\"material\":0}}]}}],",
                "\"nodes\":[{{\"mesh\":0}}],\"scenes\":[{{\"nodes\":[0]}}],\"scene\":0}}"
            ),
            declared_binary_length = declared_binary_length,
            image_length = image_bytes.len(),
            extension_declarations = extension_declarations,
            mime_type = mime_type,
            texture = texture,
        )
        .into_bytes();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }

        let total_length = 12 + 8 + json.len() + 8 + binary.len();
        let mut glb = Vec::with_capacity(total_length);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total_length as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(binary.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
        glb.extend_from_slice(&binary);
        glb
    }

    fn data_uri_textured_triangle_glb(base64_payload: &str, declared_mime: &str) -> Vec<u8> {
        let mut binary = Vec::with_capacity(68);
        for value in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0_u16, 1, 2] {
            binary.extend_from_slice(&index.to_le_bytes());
        }
        while binary.len() < 68 {
            binary.push(0);
        }

        let mut json = format!(
            concat!(
                "{{\"asset\":{{\"version\":\"2.0\"}},",
                "\"buffers\":[{{\"byteLength\":68}}],",
                "\"bufferViews\":[",
                "{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":36,\"target\":34962}},",
                "{{\"buffer\":0,\"byteOffset\":36,\"byteLength\":24,\"target\":34962}},",
                "{{\"buffer\":0,\"byteOffset\":60,\"byteLength\":6,\"target\":34963}}],",
                "\"accessors\":[",
                "{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,0]}},",
                "{{\"bufferView\":1,\"componentType\":5126,\"count\":3,\"type\":\"VEC2\"}},",
                "{{\"bufferView\":2,\"componentType\":5123,\"count\":3,\"type\":\"SCALAR\"}}],",
                "\"images\":[{{\"uri\":\"data:{declared_mime};base64,{base64_payload}\"}}],",
                "\"textures\":[{{\"source\":0}}],",
                "\"materials\":[{{\"pbrMetallicRoughness\":{{\"baseColorTexture\":{{\"index\":0}}}}}}],",
                "\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0,\"TEXCOORD_0\":1}},\"indices\":2,\"material\":0}}]}}],",
                "\"nodes\":[{{\"mesh\":0}}],\"scenes\":[{{\"nodes\":[0]}}],\"scene\":0}}"
            ),
            declared_mime = declared_mime,
            base64_payload = base64_payload,
        )
        .into_bytes();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }

        let total_length = 12 + 8 + json.len() + 8 + binary.len();
        let mut glb = Vec::with_capacity(total_length);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total_length as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(binary.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
        glb.extend_from_slice(&binary);
        glb
    }
}
