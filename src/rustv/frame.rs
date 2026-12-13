//! Borrow the frame's existing storage for each RustV software pass.
use super::*;
use crate::rustv::*;

impl Frame {
    fn screen(&self) -> rv_Screen {
        rv_Screen {
            p_width: self.width as u64,
            p_height: self.height as u64,
        }
    }

    pub fn fade(&mut self, color: Color, amount: f32) {
        rv_frame_fade(&mut self.pixels, color.argb().into(), amount);
    }

    /// Adds a separable Gaussian glow from a soft bright-pass.
    pub fn apply_bloom(&mut self, config: Bloom) {
        if config.intensity.max(0.0) == 0.0 || config.radius == 0 || self.pixels.is_empty() {
            return;
        }
        let screen = self.screen();
        self.bloom_extract.resize(self.pixels.len(), [0.0; 3]);
        self.bloom_blur.resize(self.pixels.len(), [0.0; 3]);
        let mut weights = [0.0; 25];
        rv_frame_bloom(
            &mut self.pixels,
            screen,
            rv_Glow {
                p_threshold: config.threshold,
                p_knee: config.soft_knee,
                p_intensity: config.intensity,
                p_radius: config.radius as u64,
            },
            self.bloom_extract.as_flattened_mut(),
            self.bloom_blur.as_flattened_mut(),
            &mut weights,
        );
    }

    /// Applies exposure, contrast, saturation, lift, and normalized tint in a
    /// single traversal. The default grade is pixel-identical to no pass.
    pub fn color_grade(&mut self, grade: ColorGrade) {
        if grade != ColorGrade::default() {
            rv_frame_grade(
                &mut self.pixels,
                rv_Grade {
                    // Keep f32::exp2 for a bit-exact conversion from stops.
                    p_exposure: grade.exposure.clamp(-8.0, 8.0).exp2(),
                    p_contrast: grade.contrast,
                    p_saturation: grade.saturation,
                    p_lift: grade.lift,
                    p_tint: grade.tint.argb().into(),
                    p_strength: grade.tint_strength,
                },
            );
        }
    }

    /// Applies a single-pass, edge-aware anti-aliasing filter. Call before
    /// drawing text or other HUD elements that need sharp edges.
    pub fn apply_fxaa(&mut self, config: Fxaa) {
        if self.width < 3 || self.height < 3 || config.blend_strength <= 0.0 {
            return;
        }
        let screen = self.screen();
        self.antialias_scratch.clone_from(&self.pixels);
        rv_frame_fxaa(
            &self.pixels,
            &mut self.antialias_scratch,
            screen,
            rv_AntiAlias {
                p_absolute: config.absolute_threshold,
                p_relative: config.relative_threshold,
                p_strength: config.blend_strength,
            },
        );
        std::mem::swap(&mut self.pixels, &mut self.antialias_scratch);
    }

    pub fn vignette(&mut self, color: Color, intensity: f32) {
        let screen = self.screen();
        rv_frame_vignette(&mut self.pixels, screen, color.argb().into(), intensity);
    }

    pub fn grain(&mut self, seed: u32, amount: f32) {
        rv_frame_grain(&mut self.pixels, seed.into(), amount);
    }
}
