use std::sync::OnceLock;

use crate::assets::{TextureMipMode, alpha_test_coverage, preserve_alpha_test_coverage};

use super::TextureColorSpace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextureMipUploadLevel {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) offset: u32,
    pub(super) row_pitch: u32,
    pub(super) byte_len: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TextureMipUpload {
    pub(super) bytes: Vec<u8>,
    pub(super) levels: Vec<TextureMipUploadLevel>,
}

pub(super) fn build_texture_mip_upload(
    width: u32,
    height: u32,
    rgba: &[u8],
    color_space: TextureColorSpace,
    mip_mode: TextureMipMode,
) -> Result<TextureMipUpload, String> {
    let expected = texture_byte_len(width, height)?;
    if width == 0 || height == 0 {
        return Err("RGBA texture upload dimensions cannot be zero".to_string());
    }
    if rgba.len() != expected as usize {
        return Err(format!(
            "RGBA texture upload has {} bytes but {width}x{height} requires {expected}",
            rgba.len()
        ));
    }

    let level_count = if mip_mode.mipmapped() {
        texture_mip_level_count(width, height)
    } else {
        1
    };
    let target_coverage = mip_mode
        .alpha_cutoff()
        .map(|cutoff| alpha_test_coverage(rgba, 4, 3, cutoff));
    let estimated_len = texture_mip_upload_byte_len(width, height, level_count)?;
    let mut bytes = Vec::with_capacity(estimated_len as usize);
    let mut levels = Vec::with_capacity(level_count as usize);
    let mut level_width = width;
    let mut level_height = height;
    let mut level_rgba = rgba.to_vec();
    loop {
        // Coverage correction is an upload representation, not input to the
        // next reduction. Feeding corrected alpha back into the box filter
        // compounds the adjustment at every level and can collapse a soft
        // foliage silhouette into bands. Keep the area-filtered chain as the
        // reduction source and correct only the bytes retained for this mip.
        let correction = (!levels.is_empty())
            .then(|| mip_mode.alpha_cutoff().zip(target_coverage))
            .flatten();
        let mut corrected_rgba = Vec::new();
        let upload_rgba = if let Some((cutoff, coverage)) = correction {
            corrected_rgba.clone_from(&level_rgba);
            preserve_alpha_test_coverage(&mut corrected_rgba, 4, 3, cutoff, coverage);
            corrected_rgba.as_slice()
        } else {
            // Opaque, data-map, and base-level uploads are already in their
            // final representation. Avoid cloning every complete mip merely
            // to copy that clone into the aligned transfer chain below.
            level_rgba.as_slice()
        };
        let unaligned_offset = u32::try_from(bytes.len())
            .map_err(|_| "texture mip offsets exceed SDL GPU's 4 GiB limit".to_string())?;
        let offset = align_texture_upload(unaligned_offset, TEXTURE_UPLOAD_OFFSET_ALIGNMENT)?;
        bytes.resize(offset as usize, 0);
        let byte_len = texture_byte_len(level_width, level_height)?;
        // SDL's transfer contract supports tightly packed rows and can make
        // an aligned staging copy on D3D12 when required. Keep the source
        // packed: SDL 3.4's Metal backend derives bytes-per-row from the
        // destination width and does not consume a larger advertised stride,
        // so padding here would be uploaded as transparent scanlines.
        let row_pitch = level_width
            .checked_mul(4)
            .ok_or_else(|| "texture mip row size exceeds SDL GPU limits".to_string())?;
        let storage_len = row_pitch
            .checked_mul(level_height)
            .ok_or_else(|| "texture mip storage exceeds SDL GPU limits".to_string())?;
        let storage_end = offset
            .checked_add(storage_len)
            .ok_or_else(|| "texture mip chain exceeds SDL GPU upload limits".to_string())?;
        bytes.resize(storage_end as usize, 0);
        debug_assert_eq!(row_pitch, level_width * 4);
        debug_assert_eq!(upload_rgba.len(), storage_len as usize);
        bytes[offset as usize..storage_end as usize].copy_from_slice(upload_rgba);
        levels.push(TextureMipUploadLevel {
            width: level_width,
            height: level_height,
            offset,
            row_pitch,
            byte_len,
        });
        if level_width == 1 && level_height == 1 {
            break;
        }
        if levels.len() == level_count as usize {
            break;
        }

        let next_width = (level_width / 2).max(1);
        let next_height = (level_height / 2).max(1);
        level_rgba = downsample_rgba_level(
            level_width,
            level_height,
            &level_rgba,
            next_width,
            next_height,
            color_space,
        );
        level_width = next_width;
        level_height = next_height;
    }
    debug_assert_eq!(levels.len(), level_count as usize);
    debug_assert_eq!(bytes.len(), estimated_len as usize);
    Ok(TextureMipUpload { bytes, levels })
}

pub(super) fn texture_mip_level_count(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return 0;
    }
    u32::BITS - width.max(height).leading_zeros()
}

const TEXTURE_UPLOAD_OFFSET_ALIGNMENT: u32 = 512;

#[cfg(test)]
pub(super) fn texture_mip_chain_byte_len(width: u32, height: u32) -> Result<u32, String> {
    texture_mip_upload_byte_len(width, height, texture_mip_level_count(width, height))
}

fn texture_mip_upload_byte_len(width: u32, height: u32, level_count: u32) -> Result<u32, String> {
    let mut width = width;
    let mut height = height;
    let mut total = 0_u32;
    if width == 0 || height == 0 || level_count == 0 {
        return Err("texture mip-chain dimensions cannot be zero".to_string());
    }
    for level in 0..level_count {
        total = align_texture_upload(total, TEXTURE_UPLOAD_OFFSET_ALIGNMENT)?;
        let row_pitch = width
            .checked_mul(4)
            .ok_or_else(|| "texture mip row size exceeds SDL GPU limits".to_string())?;
        total = total
            .checked_add(
                row_pitch
                    .checked_mul(height)
                    .ok_or_else(|| "texture mip storage exceeds SDL GPU limits".to_string())?,
            )
            .ok_or_else(|| "texture mip chain exceeds SDL GPU upload limits".to_string())?;
        if level + 1 == level_count {
            return Ok(total);
        }
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    unreachable!("nonzero mip count must return from the loop")
}

fn align_texture_upload(value: u32, alignment: u32) -> Result<u32, String> {
    debug_assert!(alignment.is_power_of_two());
    value
        .checked_add(alignment - 1)
        .map(|value| value & !(alignment - 1))
        .ok_or_else(|| "texture upload alignment exceeds SDL GPU limits".to_string())
}

fn downsample_rgba_level(
    source_width: u32,
    source_height: u32,
    source: &[u8],
    width: u32,
    height: u32,
    color_space: TextureColorSpace,
) -> Vec<u8> {
    let mut output = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let start_y = ((u64::from(y) * u64::from(source_height)) / u64::from(height)) as u32;
        let end_y = (((u64::from(y) + 1) * u64::from(source_height)) / u64::from(height))
            .max(u64::from(start_y + 1)) as u32;
        for x in 0..width {
            let start_x = ((u64::from(x) * u64::from(source_width)) / u64::from(width)) as u32;
            let end_x = (((u64::from(x) + 1) * u64::from(source_width)) / u64::from(width))
                .max(u64::from(start_x + 1)) as u32;
            let mut rgb = [0.0_f32; 3];
            let mut alpha_sum = 0.0_f32;
            let mut color_weight = 0.0_f32;
            let mut samples = 0_u32;
            for source_y in start_y..end_y {
                for source_x in start_x..end_x {
                    let index = ((source_y * source_width + source_x) * 4) as usize;
                    let alpha = f32::from(source[index + 3]) / 255.0;
                    alpha_sum += alpha;
                    let weight = match color_space {
                        // Straight-alpha color maps exclude transparent RGB so
                        // hidden matte colors cannot bleed into mip edges.
                        TextureColorSpace::Srgb => alpha,
                        // Normal/ORM maps are data. Their alpha channel is not
                        // a coverage signal and must not bias RGB reduction.
                        TextureColorSpace::Linear => 1.0,
                    };
                    color_weight += weight;
                    for channel in 0..3 {
                        let encoded = source[index + channel];
                        let value = match color_space {
                            TextureColorSpace::Linear => f32::from(encoded) / 255.0,
                            TextureColorSpace::Srgb => srgb_channel_to_linear(encoded),
                        };
                        rgb[channel] += value * weight;
                    }
                    samples += 1;
                }
            }
            let inverse_color_weight = 1.0 / color_weight.max(f32::EPSILON);
            for value in &mut rgb {
                *value *= inverse_color_weight;
            }
            output.extend(rgb.map(|value| match color_space {
                TextureColorSpace::Linear => linear_channel_to_u8(value),
                TextureColorSpace::Srgb => linear_channel_to_srgb(value),
            }));
            output.push(linear_channel_to_u8(alpha_sum / samples as f32));
        }
    }
    output
}

pub(super) fn srgb_channel_to_linear(value: u8) -> f32 {
    // Texture sources are byte encoded, so there are only 256 possible sRGB
    // inputs. Mip generation samples source texels repeatedly; retaining the
    // exact transfer-curve result removes millions of redundant `powf` calls
    // during large asset uploads without approximating or changing mip bytes.
    static SRGB_TO_LINEAR: OnceLock<[f32; 256]> = OnceLock::new();
    SRGB_TO_LINEAR.get_or_init(|| std::array::from_fn(|value| decode_srgb_channel(value as u8)))
        [usize::from(value)]
}

fn decode_srgb_channel(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    decode_srgb_unit(value)
}

fn decode_srgb_unit(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_channel_to_srgb(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    // Mip reduction produces arbitrary linear-light values, but its retained
    // representation has only 256 possible bytes. Find the exact f32 value at
    // which the former transfer-curve-plus-rounding implementation advances
    // to each byte, then use those monotonic thresholds for every texel. The
    // table is derived once with the reference curve, preserving byte output
    // while removing millions of repeated `powf` and `roundf` calls from a
    // large texture's first native upload.
    if !value.is_finite() {
        return 0;
    }
    let lookup = linear_to_srgb_lookup();
    let bits = if value == 0.0 { 0 } else { value.to_bits() };
    let prefix = (bits >> LINEAR_F32_PREFIX_SHIFT) as usize;
    let mut encoded = usize::from(lookup.prefix_codes[prefix]);
    // Across [0, 1], no high-16-bit f32 prefix spans more than one sRGB byte
    // transition. The compact prefix table therefore reduces the former
    // eight-comparison binary search to this single exact threshold check.
    if encoded < lookup.thresholds.len() && value >= lookup.thresholds[encoded] {
        encoded += 1;
    }
    encoded as u8
}

const LINEAR_F32_PREFIX_SHIFT: u32 = 16;
const LINEAR_F32_PREFIX_COUNT: usize = (1.0_f32.to_bits() >> LINEAR_F32_PREFIX_SHIFT) as usize + 1;

struct LinearToSrgbLookup {
    thresholds: [f32; 255],
    prefix_codes: [u8; LINEAR_F32_PREFIX_COUNT],
}

fn linear_to_srgb_lookup() -> &'static LinearToSrgbLookup {
    static LOOKUP: OnceLock<LinearToSrgbLookup> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        let thresholds = std::array::from_fn(|encoded| linear_to_srgb_transition(encoded as u8));
        let mut encoded = 0_usize;
        let prefix_codes = std::array::from_fn(|prefix| {
            let lower = f32::from_bits((prefix as u32) << LINEAR_F32_PREFIX_SHIFT);
            while encoded < thresholds.len() && lower >= thresholds[encoded] {
                encoded += 1;
            }
            encoded as u8
        });
        LinearToSrgbLookup {
            thresholds,
            prefix_codes,
        }
    })
}

fn linear_channel_to_u8(value: f32) -> u8 {
    // Inputs are clamped non-negative, so adding one half before Rust's
    // saturating/truncating float-to-u8 conversion is exactly `round()` for
    // every representable input while avoiding an out-of-line libm call.
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn linear_to_srgb_reference(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

/// Returns the lowest non-negative finite `f32` encoded above `lower_byte` by
/// the exact reference transfer curve. Positive finite f32 bit patterns are
/// monotonically ordered, so this one-time binary search also captures any
/// platform rounding at a byte boundary instead of approximating it.
fn linear_to_srgb_transition(lower_byte: u8) -> f32 {
    debug_assert!(lower_byte < u8::MAX);
    let mut below = 0.0_f32.to_bits();
    let mut at_or_above = 1.0_f32.to_bits();
    while below + 1 < at_or_above {
        let middle = below + (at_or_above - below) / 2;
        if linear_to_srgb_reference(f32::from_bits(middle)) <= lower_byte {
            below = middle;
        } else {
            at_or_above = middle;
        }
    }
    f32::from_bits(at_or_above)
}

pub(super) fn texture_byte_len(width: u32, height: u32) -> Result<u32, String> {
    width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "texture dimensions overflow SDL GPU upload limits".to_string())
}

#[cfg(test)]
mod tests {
    use crate::assets::{TextureMipMode, alpha_test_coverage, preserve_alpha_test_coverage};

    use super::{
        LINEAR_F32_PREFIX_COUNT, LINEAR_F32_PREFIX_SHIFT, TextureColorSpace,
        build_texture_mip_upload, downsample_rgba_level, linear_channel_to_srgb,
        linear_channel_to_u8, linear_to_srgb_reference, linear_to_srgb_transition,
    };

    #[test]
    fn table_srgb_encoding_is_reference_exact_at_every_byte_transition() {
        for lower in 0..u8::MAX {
            let transition = linear_to_srgb_transition(lower);
            let previous = f32::from_bits(transition.to_bits() - 1);
            assert_eq!(
                linear_channel_to_srgb(previous),
                linear_to_srgb_reference(previous)
            );
            assert_eq!(
                linear_channel_to_srgb(transition),
                linear_to_srgb_reference(transition)
            );
            assert_eq!(linear_channel_to_srgb(previous), lower);
            assert_eq!(linear_channel_to_srgb(transition), lower + 1);
        }
    }

    #[test]
    fn prefix_srgb_table_needs_at_most_one_exact_threshold_correction() {
        for prefix in 0..LINEAR_F32_PREFIX_COUNT {
            let lower_bits = (prefix as u32) << LINEAR_F32_PREFIX_SHIFT;
            let upper_bits = if prefix + 1 == LINEAR_F32_PREFIX_COUNT {
                1.0_f32.to_bits()
            } else {
                lower_bits | ((1 << LINEAR_F32_PREFIX_SHIFT) - 1)
            };
            let lower = f32::from_bits(lower_bits);
            let upper = f32::from_bits(upper_bits);
            let lower_encoded = linear_to_srgb_reference(lower);
            let upper_encoded = linear_to_srgb_reference(upper);
            assert!(
                upper_encoded.saturating_sub(lower_encoded) <= 1,
                "f32 prefix {prefix:#x} spans {lower_encoded}..={upper_encoded}"
            );
            assert_eq!(linear_channel_to_srgb(lower), lower_encoded);
            assert_eq!(linear_channel_to_srgb(upper), upper_encoded);
        }
    }

    #[test]
    fn direct_linear_byte_rounding_matches_round_for_all_u16_fractions() {
        for value in 0..=u16::MAX {
            let value = f32::from(value) / f32::from(u16::MAX);
            assert_eq!(
                linear_channel_to_u8(value),
                (value.clamp(0.0, 1.0) * 255.0).round() as u8
            );
        }
    }

    #[test]
    fn cutoff_correction_does_not_compound_into_deeper_reductions() {
        let mut source = Vec::with_capacity(8 * 8 * 4);
        for y in 0..8_u32 {
            for x in 0..8_u32 {
                let alpha = ((x * 41 + y * 67 + x * y * 13) % 256) as u8;
                source.extend_from_slice(&[64, 128, 32, alpha]);
            }
        }
        let cutoff = 0.35_f32;
        let target_coverage = alpha_test_coverage(&source, 4, 3, cutoff);
        let first_area = downsample_rgba_level(8, 8, &source, 4, 4, TextureColorSpace::Srgb);
        let mut expected_second =
            downsample_rgba_level(4, 4, &first_area, 2, 2, TextureColorSpace::Srgb);
        preserve_alpha_test_coverage(&mut expected_second, 4, 3, cutoff, target_coverage);

        let upload = build_texture_mip_upload(
            8,
            8,
            &source,
            TextureColorSpace::Srgb,
            TextureMipMode::AlphaCoverage(cutoff.to_bits()),
        )
        .unwrap();
        let second = &upload.levels[2];
        let mut actual_second = Vec::with_capacity(2 * 2 * 4);
        for row in 0..second.height as usize {
            let start = second.offset as usize + row * second.row_pitch as usize;
            actual_second
                .extend_from_slice(&upload.bytes[start..start + second.width as usize * 4]);
        }
        assert_eq!(actual_second, expected_second);

        let mut recursively_corrected_first = first_area;
        preserve_alpha_test_coverage(
            &mut recursively_corrected_first,
            4,
            3,
            cutoff,
            target_coverage,
        );
        let mut recursively_corrected_second = downsample_rgba_level(
            4,
            4,
            &recursively_corrected_first,
            2,
            2,
            TextureColorSpace::Srgb,
        );
        preserve_alpha_test_coverage(
            &mut recursively_corrected_second,
            4,
            3,
            cutoff,
            target_coverage,
        );
        assert_ne!(
            actual_second, recursively_corrected_second,
            "fixture must detect recursively compounded cutoff correction"
        );
    }
}
