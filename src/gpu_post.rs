//! CPU-to-native-shader ABI for Lantern's opt-in HDR presentation pass.
//!
//! Lantern ships handwritten MSL and precompiled SPIR-V. SDL GPU supplies only
//! portable resource and command primitives; no runtime translation is used.

use crate::{ScenePostProcess, ToneMapper};

pub(super) const POST_METAL_SOURCE: &[u8] = include_bytes!("../assets/shaders/post.metal");
pub(super) const POST_VERTEX_SPIRV: &[u8] = include_bytes!("../assets/shaders/spirv/post.vert.spv");
pub(super) const POST_FRAGMENT_SPIRV: &[u8] =
    include_bytes!("../assets/shaders/spirv/post.frag.spv");
#[cfg(test)]
pub(super) const POST_VERTEX_ENTRY: &str = "lantern_post_vertex";
#[cfg(test)]
pub(super) const POST_FRAGMENT_ENTRY: &str = "lantern_post_fragment";
pub(super) const POST_FRAGMENT_SAMPLER_COUNT: u32 = 1;
pub(super) const POST_FRAGMENT_UNIFORM_BUFFER_COUNT: u32 = 1;
pub(super) const POST_UNIFORM_SLOT: u32 = 0;

/// Std140-compatible parameters consumed by `LanternPostUniform` in each pack.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GpuPostUniform {
    /// Exposure multiplier, tone-map selector, bloom intensity, threshold.
    pub exposure_tone_bloom: [f32; 4],
    /// Vignette intensity/roundness, grain intensity/seed.
    pub vignette_grain: [f32; 4],
    /// Inverse width/height followed by width/height.
    pub texture_geometry: [f32; 4],
}

impl GpuPostUniform {
    pub(super) fn new(settings: ScenePostProcess, width: u32, height: u32) -> Self {
        let width = width.max(1) as f32;
        let height = height.max(1) as f32;
        Self {
            exposure_tone_bloom: [
                settings.exposure_ev.exp2(),
                match settings.tone_mapper {
                    ToneMapper::Reinhard => 0.0,
                    ToneMapper::Aces => 1.0,
                },
                settings.bloom_intensity,
                settings.bloom_threshold,
            ],
            vignette_grain: [
                settings.vignette_intensity,
                settings.vignette_roundness,
                settings.grain_intensity,
                settings.grain_seed,
            ],
            texture_geometry: [width.recip(), height.recip(), width, height],
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{align_of, offset_of, size_of};

    use crate::{ScenePostProcess, ToneMapper};

    use super::{
        GpuPostUniform, POST_FRAGMENT_ENTRY, POST_FRAGMENT_SAMPLER_COUNT, POST_FRAGMENT_SPIRV,
        POST_FRAGMENT_UNIFORM_BUFFER_COUNT, POST_METAL_SOURCE, POST_UNIFORM_SLOT,
        POST_VERTEX_ENTRY, POST_VERTEX_SPIRV,
    };

    #[test]
    fn post_uniform_layout_matches_handwritten_metal_abi() {
        assert_eq!(align_of::<GpuPostUniform>(), 16);
        assert_eq!(size_of::<GpuPostUniform>(), 48);
        assert_eq!(offset_of!(GpuPostUniform, exposure_tone_bloom), 0);
        assert_eq!(offset_of!(GpuPostUniform, vignette_grain), 16);
        assert_eq!(offset_of!(GpuPostUniform, texture_geometry), 32);
        assert_eq!(POST_UNIFORM_SLOT, 0);
        assert_eq!(POST_FRAGMENT_SAMPLER_COUNT, 1);
        assert_eq!(POST_FRAGMENT_UNIFORM_BUFFER_COUNT, 1);
    }

    #[test]
    fn post_uniform_packs_exposure_curve_and_physical_extent() {
        let uniform = GpuPostUniform::new(
            ScenePostProcess {
                exposure_ev: 1.0,
                tone_mapper: ToneMapper::Reinhard,
                bloom_intensity: 0.25,
                bloom_threshold: 1.5,
                vignette_intensity: 0.2,
                vignette_roundness: 1.8,
                grain_intensity: 0.03,
                grain_seed: 7.0,
            },
            1280,
            720,
        );
        assert_eq!(uniform.exposure_tone_bloom, [2.0, 0.0, 0.25, 1.5]);
        assert_eq!(uniform.vignette_grain, [0.2, 1.8, 0.03, 7.0]);
        assert_eq!(uniform.texture_geometry[2..], [1280.0, 720.0]);
        assert!((uniform.texture_geometry[0] - 1.0 / 1280.0).abs() < f32::EPSILON);
        assert!((uniform.texture_geometry[1] - 1.0 / 720.0).abs() < f32::EPSILON);
    }

    #[test]
    fn post_shader_declares_explicit_msl_entrypoints_and_bindings() {
        let source = std::str::from_utf8(POST_METAL_SOURCE).expect("Metal source is UTF-8");
        assert!(source.contains(POST_VERTEX_ENTRY));
        assert!(source.contains(POST_FRAGMENT_ENTRY));
        assert!(source.contains("[[texture(0)]]"));
        assert!(source.contains("[[sampler(0)]]"));
        assert!(source.contains("[[buffer(0)]]"));
        assert!(source.contains("lantern_aces"));
        assert!(source.contains("lantern_reinhard"));
        assert!(!source.to_ascii_lowercase().contains("wgsl"));
    }

    #[test]
    fn post_spirv_binaries_have_valid_headers() {
        for binary in [POST_VERTEX_SPIRV, POST_FRAGMENT_SPIRV] {
            assert_eq!(&binary[..4], &[0x03, 0x02, 0x23, 0x07]);
            assert_eq!(binary.len() % 4, 0);
        }
    }
}
