use std::fs::File;
use std::io::Write;

use crate::Color;

#[cfg(feature = "rustv")]
#[path = "rustv/frame.rs"]
mod port;

/// Configures a soft-threshold bloom pass. Radius is measured in pixels and is
/// clamped to keep the software blur bounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    pub threshold: f32,
    pub soft_knee: f32,
    pub intensity: f32,
    pub radius: usize,
}

impl Default for Bloom {
    fn default() -> Self {
        Self {
            threshold: 0.65,
            soft_knee: 0.1,
            intensity: 0.35,
            radius: 3,
        }
    }
}

/// Applies a compact display-space color grade after scene rendering.
/// Exposure is measured in stops; the remaining scalar controls use `1.0` as
/// their neutral value. Lift is an additive normalized-color offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorGrade {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub lift: f32,
    pub tint: Color,
    pub tint_strength: f32,
}

/// Configures the fast approximate anti-aliasing pass.
///
/// The pass looks for high-contrast luminance discontinuities and blends only
/// across the detected edge direction. It is intended to run after 3D scene
/// post-processing and before crisp HUD/text drawing. Unlike a full-screen
/// blur, flat regions and texture detail below the configured thresholds are
/// left untouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fxaa {
    /// Minimum absolute luminance range considered an edge.
    pub absolute_threshold: f32,
    /// Edge threshold relative to the brightest local sample.
    pub relative_threshold: f32,
    /// Maximum contribution from the cross-edge samples.
    pub blend_strength: f32,
}

/// Opaque saved framebuffer clip state returned by [`Frame::push_clip_rect`].
///
/// Callers restore this token after drawing a nested surface. Keeping the
/// physical bounds private prevents UI code from accidentally mixing logical
/// and drawable coordinates on high-density displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameClip {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// Color and opacity used by alpha-blended framebuffer primitives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameBlend {
    pub color: Color,
    pub alpha: u8,
}

impl FrameBlend {
    pub const fn new(color: Color, alpha: u8) -> Self {
        Self { color, alpha }
    }
}

/// Visual parameters for a compact rounded-rectangle drop shadow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedShadow {
    pub radius: i32,
    pub spread: i32,
    pub color: Color,
    pub peak_alpha: u8,
}

impl RoundedShadow {
    pub const fn new(radius: i32, spread: i32, color: Color, peak_alpha: u8) -> Self {
        Self {
            radius,
            spread,
            color,
            peak_alpha,
        }
    }
}

impl Default for Fxaa {
    fn default() -> Self {
        Self {
            absolute_threshold: 0.0312,
            relative_threshold: 0.125,
            blend_strength: 0.75,
        }
    }
}

impl Default for ColorGrade {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            lift: 0.0,
            tint: Color::WHITE,
            tint_strength: 0.0,
        }
    }
}

pub struct Frame {
    width: usize,
    height: usize,
    logical_width: usize,
    logical_height: usize,
    logical_x_edges: Vec<i32>,
    logical_y_edges: Vec<i32>,
    pixels: Vec<u32>,
    bloom_extract: Vec<[f32; 3]>,
    bloom_blur: Vec<[f32; 3]>,
    antialias_scratch: Vec<u32>,
    scaled_blit_x: Vec<usize>,
    scaled_blit_linear_x: Vec<LinearBlitSample>,
    scaled_blit_linear_rows: Vec<u32>,
    clip: Option<FrameClip>,
}

#[derive(Clone, Copy, Debug, Default)]
struct LinearBlitSample {
    first: usize,
    second: usize,
    blend: u16,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            logical_width: width.max(1),
            logical_height: height.max(1),
            logical_x_edges: Vec::new(),
            logical_y_edges: Vec::new(),
            pixels: vec![0; width * height],
            bloom_extract: Vec::new(),
            bloom_blur: Vec::new(),
            antialias_scratch: Vec::new(),
            scaled_blit_x: Vec::new(),
            scaled_blit_linear_x: Vec::new(),
            scaled_blit_linear_rows: Vec::new(),
            clip: None,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Sets the coordinate extent used by subsequent 2D drawing operations.
    ///
    /// The pixel storage and [`Self::width`] / [`Self::height`] remain at the
    /// physical framebuffer extent. This lets high-density desktop tools lay
    /// out controls in window coordinates while rasterizing them directly into
    /// every drawable pixel. Newly created frames use an identity mapping.
    pub fn set_logical_extent(&mut self, width: usize, height: usize) {
        let width = width.max(1);
        let height = height.max(1);
        if self.logical_width != width || self.logical_height != height {
            self.logical_width = width;
            self.logical_height = height;
            self.logical_x_edges = logical_axis_edges(self.width, width);
            self.logical_y_edges = logical_axis_edges(self.height, height);
        }
        self.clip = None;
    }

    /// Returns the active logical 2D drawing extent.
    pub fn logical_extent(&self) -> (usize, usize) {
        (self.logical_width, self.logical_height)
    }

    /// Returns physical pixels per logical drawing unit on each axis.
    pub fn coordinate_scale(&self) -> (f32, f32) {
        (
            self.width as f32 / self.logical_width as f32,
            self.height as f32 / self.logical_height as f32,
        )
    }

    /// Maps one logical point to the physical framebuffer.
    pub fn logical_to_physical(&self, x: i32, y: i32) -> (i32, i32) {
        (
            cached_axis_edge(x, self.width, self.logical_width, &self.logical_x_edges),
            cached_axis_edge(y, self.height, self.logical_height, &self.logical_y_edges),
        )
    }

    /// Intersects subsequent 2D drawing with a logical rectangle and returns
    /// the previous clip token for restoration.
    ///
    /// Clips nest by intersection, so a child surface can never escape its
    /// parent's bounds. Full-frame passes such as [`Self::clear`] and bloom are
    /// intentionally unaffected; shape, text, and blit primitives honor the
    /// active clip.
    pub fn push_clip_rect(&mut self, x: i32, y: i32, width: i32, height: i32) -> Option<FrameClip> {
        let previous = self.clip;
        let (left, top) = self.logical_to_physical(x, y);
        let (right, bottom) = self.logical_to_physical(
            x.saturating_add(width.max(0)),
            y.saturating_add(height.max(0)),
        );
        let mut next = FrameClip {
            left: left.clamp(0, self.width as i32),
            top: top.clamp(0, self.height as i32),
            right: right.clamp(0, self.width as i32),
            bottom: bottom.clamp(0, self.height as i32),
        };
        if let Some(parent) = previous {
            next.left = next.left.max(parent.left);
            next.top = next.top.max(parent.top);
            next.right = next.right.min(parent.right);
            next.bottom = next.bottom.min(parent.bottom);
        }
        self.clip = Some(next);
        previous
    }

    /// Restores a clip token previously returned by [`Self::push_clip_rect`].
    pub fn restore_clip(&mut self, clip: Option<FrameClip>) {
        self.clip = clip;
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Copies every physical pixel from another frame with the same extent.
    ///
    /// Logical coordinates and scratch buffers remain owned by the destination.
    /// This is useful for restoring a pre-rendered static UI surface without
    /// rerunning its rasterization work.
    pub fn copy_pixels_from(&mut self, source: &Self) -> bool {
        if (self.width, self.height) != (source.width, source.height) {
            return false;
        }
        self.pixels.copy_from_slice(&source.pixels);
        true
    }

    /// Restores a logical rectangle from a frame with identical physical and
    /// logical extents. The destination's active clip is honored.
    pub fn copy_rect_from(
        &mut self,
        source: &Self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> bool {
        if (
            self.width,
            self.height,
            self.logical_width,
            self.logical_height,
        ) != (
            source.width,
            source.height,
            source.logical_width,
            source.logical_height,
        ) {
            return false;
        }
        let Some((x0, y0, x1, y1)) = self.logical_rect_bounds(x, y, width, height) else {
            return true;
        };
        for physical_y in y0 as usize..y1 as usize {
            let start = physical_y * self.width + x0 as usize;
            let end = physical_y * self.width + x1 as usize;
            self.pixels[start..end].copy_from_slice(&source.pixels[start..end]);
        }
        true
    }

    pub fn write_ppm(&self, path: &str) -> Result<(), String> {
        let mut file = File::create(path).map_err(|err| err.to_string())?;
        writeln!(file, "P6\n{} {}\n255", self.width, self.height).map_err(|err| err.to_string())?;
        for pixel in &self.pixels {
            let r = ((pixel >> 16) & 0xff) as u8;
            let g = ((pixel >> 8) & 0xff) as u8;
            let b = (pixel & 0xff) as u8;
            file.write_all(&[r, g, b]).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color.argb());
    }

    /// Clears every pixel to transparent black.
    ///
    /// Lantern stores frame pixels as straight-alpha `0xAARRGGBB`. This is
    /// primarily useful for CPU-drawn overlays that are composited over a
    /// native GPU scene; ordinary software frames should continue to use
    /// [`Self::clear`] with an opaque color.
    pub fn clear_transparent(&mut self) {
        self.pixels.fill(0);
    }

    #[cfg(not(feature = "rustv"))]
    pub fn fade(&mut self, color: Color, amount: f32) {
        let amount = amount.clamp(0.0, 1.0);
        let tint = color.argb();
        let tr = ((tint >> 16) & 0xff) as f32;
        let tg = ((tint >> 8) & 0xff) as f32;
        let tb = (tint & 0xff) as f32;
        for pixel in &mut self.pixels {
            let r = ((*pixel >> 16) & 0xff) as f32;
            let g = ((*pixel >> 8) & 0xff) as f32;
            let b = (*pixel & 0xff) as f32;
            let nr = (r + (tr - r) * amount).clamp(0.0, 255.0) as u32;
            let ng = (g + (tg - g) * amount).clamp(0.0, 255.0) as u32;
            let nb = (b + (tb - b) * amount).clamp(0.0, 255.0) as u32;
            *pixel = 0xff00_0000 | (nr << 16) | (ng << 8) | nb;
        }
    }

    pub fn bloom(&mut self, threshold: f32, intensity: f32) {
        self.apply_bloom(Bloom {
            threshold,
            intensity,
            radius: 2,
            ..Bloom::default()
        });
    }

    /// Adds a separable Gaussian glow from a soft bright-pass. Unlike a box
    /// blur, the contribution falls off smoothly and isolated highlights do
    /// not get renormalized into square halos.
    #[cfg(not(feature = "rustv"))]
    pub fn apply_bloom(&mut self, config: Bloom) {
        let threshold = config.threshold.clamp(0.0, 1.0);
        let soft_knee = config.soft_knee.clamp(0.0, 1.0);
        let intensity = config.intensity.max(0.0);
        let radius = config.radius.min(12);
        if intensity <= 0.0 || radius == 0 || self.width == 0 || self.height == 0 {
            return;
        }

        self.bloom_extract.resize(self.pixels.len(), [0.0; 3]);
        self.bloom_blur.resize(self.pixels.len(), [0.0; 3]);
        let knee = (threshold * soft_knee).max(0.0001);
        for (index, pixel) in self.pixels.iter().copied().enumerate() {
            let r = ((pixel >> 16) & 0xff) as f32;
            let g = ((pixel >> 8) & 0xff) as f32;
            let b = (pixel & 0xff) as f32;
            let luma = (r * 0.2126 + g * 0.7152 + b * 0.0722) / 255.0;
            let hard = (luma - threshold).max(0.0);
            let soft = ((luma - threshold + knee) / (2.0 * knee)).clamp(0.0, 1.0);
            let contribution = hard.max(soft * soft * knee) / luma.max(0.0001);
            self.bloom_extract[index] = [r * contribution, g * contribution, b * contribution];
        }

        let kernel = gaussian_kernel(radius);
        for y in 0..self.height {
            for x in 0..self.width {
                let mut acc_r = 0.0;
                let mut acc_g = 0.0;
                let mut acc_b = 0.0;
                let mut weight_sum = 0.0;
                for offset in -(radius as i32)..=radius as i32 {
                    let sx = x as i32 + offset;
                    if sx < 0 || sx >= self.width as i32 {
                        continue;
                    }
                    let weight = kernel[(offset + radius as i32) as usize];
                    let sample = self.bloom_extract[y * self.width + sx as usize];
                    acc_r += sample[0] * weight;
                    acc_g += sample[1] * weight;
                    acc_b += sample[2] * weight;
                    weight_sum += weight;
                }
                self.bloom_blur[y * self.width + x] =
                    [acc_r / weight_sum, acc_g / weight_sum, acc_b / weight_sum];
            }
        }

        for y in 0..self.height {
            for x in 0..self.width {
                let mut acc_r = 0.0;
                let mut acc_g = 0.0;
                let mut acc_b = 0.0;
                let mut weight_sum = 0.0;
                for offset in -(radius as i32)..=radius as i32 {
                    let sy = y as i32 + offset;
                    if sy < 0 || sy >= self.height as i32 {
                        continue;
                    }
                    let weight = kernel[(offset + radius as i32) as usize];
                    let sample = self.bloom_blur[sy as usize * self.width + x];
                    acc_r += sample[0] * weight;
                    acc_g += sample[1] * weight;
                    acc_b += sample[2] * weight;
                    weight_sum += weight;
                }
                let index = y * self.width + x;
                let dst = self.pixels[index];
                let r = ((dst >> 16) & 0xff) as f32;
                let g = ((dst >> 8) & 0xff) as f32;
                let b = (dst & 0xff) as f32;
                let nr = (r + acc_r / weight_sum * intensity).clamp(0.0, 255.0) as u32;
                let ng = (g + acc_g / weight_sum * intensity).clamp(0.0, 255.0) as u32;
                let nb = (b + acc_b / weight_sum * intensity).clamp(0.0, 255.0) as u32;
                self.pixels[index] = 0xff00_0000 | (nr << 16) | (ng << 8) | nb;
            }
        }
    }

    /// Applies exposure, contrast, saturation, lift, and normalized tint in a
    /// single traversal. The default grade is pixel-identical to no pass.
    #[cfg(not(feature = "rustv"))]
    pub fn color_grade(&mut self, grade: ColorGrade) {
        if grade == ColorGrade::default() {
            return;
        }
        let exposure = grade.exposure.clamp(-8.0, 8.0).exp2();
        let contrast = grade.contrast.max(0.0);
        let saturation = grade.saturation.max(0.0);
        let tint_strength = grade.tint_strength.clamp(0.0, 1.0);
        let tint = grade.tint.argb();
        let tint_r = ((tint >> 16) & 0xff) as f32 / 255.0;
        let tint_g = ((tint >> 8) & 0xff) as f32 / 255.0;
        let tint_b = (tint & 0xff) as f32 / 255.0;
        let tint_luma = (tint_r * 0.2126 + tint_g * 0.7152 + tint_b * 0.0722).max(0.001);
        let tint_scale = [tint_r / tint_luma, tint_g / tint_luma, tint_b / tint_luma];

        for pixel in &mut self.pixels {
            let mut channels = [
                ((*pixel >> 16) & 0xff) as f32 / 255.0,
                ((*pixel >> 8) & 0xff) as f32 / 255.0,
                (*pixel & 0xff) as f32 / 255.0,
            ];
            for channel in &mut channels {
                *channel *= exposure;
            }
            let luma = channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722;
            for (channel, tint) in channels.iter_mut().zip(tint_scale) {
                *channel = luma + (*channel - luma) * saturation;
                *channel = (*channel - 0.5) * contrast + 0.5 + grade.lift;
                *channel *= 1.0 + (tint - 1.0) * tint_strength;
                *channel = (*channel).clamp(0.0, 1.0);
            }
            let r = (channels[0] * 255.0).round() as u32;
            let g = (channels[1] * 255.0).round() as u32;
            let b = (channels[2] * 255.0).round() as u32;
            *pixel = 0xff00_0000 | (r << 16) | (g << 8) | b;
        }
    }

    /// Applies a single-pass, edge-aware anti-aliasing filter.
    ///
    /// This is a software-friendly approximation of FXAA: it detects the
    /// dominant local edge orientation from a 3x3 luminance neighborhood and
    /// blends across that edge. Call it before drawing UI when text and HUD
    /// geometry should remain perfectly sharp.
    #[cfg(not(feature = "rustv"))]
    pub fn apply_fxaa(&mut self, config: Fxaa) {
        if self.width < 3 || self.height < 3 {
            return;
        }
        let absolute_threshold = config.absolute_threshold.clamp(0.0, 1.0);
        let relative_threshold = config.relative_threshold.clamp(0.0, 1.0);
        let blend_strength = config.blend_strength.clamp(0.0, 1.0);
        if blend_strength <= 0.0 {
            return;
        }

        self.antialias_scratch.resize(self.pixels.len(), 0);
        self.antialias_scratch.copy_from_slice(&self.pixels);

        for y in 1..self.height - 1 {
            for x in 1..self.width - 1 {
                let center_index = y * self.width + x;
                let center = self.pixels[center_index];
                let north = self.pixels[(y - 1) * self.width + x];
                let south = self.pixels[(y + 1) * self.width + x];
                let west = self.pixels[y * self.width + x - 1];
                let east = self.pixels[y * self.width + x + 1];
                let north_west = self.pixels[(y - 1) * self.width + x - 1];
                let north_east = self.pixels[(y - 1) * self.width + x + 1];
                let south_west = self.pixels[(y + 1) * self.width + x - 1];
                let south_east = self.pixels[(y + 1) * self.width + x + 1];

                let luma_center = argb_luma(center);
                let luma_north = argb_luma(north);
                let luma_south = argb_luma(south);
                let luma_west = argb_luma(west);
                let luma_east = argb_luma(east);
                let luma_min = luma_center
                    .min(luma_north)
                    .min(luma_south)
                    .min(luma_west)
                    .min(luma_east);
                let luma_max = luma_center
                    .max(luma_north)
                    .max(luma_south)
                    .max(luma_west)
                    .max(luma_east);
                let luma_range = luma_max - luma_min;
                if luma_range < absolute_threshold.max(relative_threshold * luma_max.max(0.0001)) {
                    continue;
                }

                let horizontal_edge = (luma_north + luma_south - 2.0 * luma_center).abs() * 2.0
                    + (argb_luma(north_west) + argb_luma(south_west) - 2.0 * luma_west).abs()
                    + (argb_luma(north_east) + argb_luma(south_east) - 2.0 * luma_east).abs();
                let vertical_edge = (luma_west + luma_east - 2.0 * luma_center).abs() * 2.0
                    + (argb_luma(north_west) + argb_luma(north_east) - 2.0 * luma_north).abs()
                    + (argb_luma(south_west) + argb_luma(south_east) - 2.0 * luma_south).abs();

                let (sample_a, sample_b, neighbor_luma) = if horizontal_edge >= vertical_edge {
                    (north, south, (luma_north + luma_south) * 0.5)
                } else {
                    (west, east, (luma_west + luma_east) * 0.5)
                };
                let edge_contrast =
                    ((luma_center - neighbor_luma).abs() / luma_range.max(0.0001)).clamp(0.0, 1.0);
                let neighborhood_luma = (luma_north + luma_south + luma_west + luma_east) * 0.25;
                let subpixel = ((neighborhood_luma - luma_center).abs() / luma_range.max(0.0001))
                    .clamp(0.0, 1.0);
                let blend = (edge_contrast * 0.65 + subpixel * subpixel * 0.35) * blend_strength;
                if blend <= 0.0 {
                    continue;
                }
                let across_edge = mix_argb(sample_a, sample_b, 0.5);
                self.antialias_scratch[center_index] = mix_argb(center, across_edge, blend);
            }
        }

        std::mem::swap(&mut self.pixels, &mut self.antialias_scratch);
    }

    #[cfg(not(feature = "rustv"))]
    pub fn vignette(&mut self, color: Color, intensity: f32) {
        let intensity = intensity.clamp(0.0, 1.0);
        if intensity <= 0.0 || self.width == 0 || self.height == 0 {
            return;
        }
        let tint = color.argb();
        let tr = ((tint >> 16) & 0xff) as f32;
        let tg = ((tint >> 8) & 0xff) as f32;
        let tb = (tint & 0xff) as f32;
        let cx = (self.width.saturating_sub(1)) as f32 * 0.5;
        let cy = (self.height.saturating_sub(1)) as f32 * 0.5;
        let max_dist = (cx * cx + cy * cy).sqrt().max(0.001);
        for y in 0..self.height {
            for x in 0..self.width {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let edge = ((dx * dx + dy * dy).sqrt() / max_dist).powf(1.7);
                let amount = (edge * intensity).clamp(0.0, 1.0);
                if amount <= 0.0 {
                    continue;
                }
                let index = y * self.width + x;
                let pixel = self.pixels[index];
                let r = ((pixel >> 16) & 0xff) as f32;
                let g = ((pixel >> 8) & 0xff) as f32;
                let b = (pixel & 0xff) as f32;
                let nr = (r + (tr - r) * amount).clamp(0.0, 255.0) as u32;
                let ng = (g + (tg - g) * amount).clamp(0.0, 255.0) as u32;
                let nb = (b + (tb - b) * amount).clamp(0.0, 255.0) as u32;
                self.pixels[index] = 0xff00_0000 | (nr << 16) | (ng << 8) | nb;
            }
        }
    }

    #[cfg(not(feature = "rustv"))]
    pub fn grain(&mut self, seed: u32, amount: f32) {
        let amount = amount.max(0.0);
        if amount <= 0.0 {
            return;
        }
        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let noise = grain_noise(seed, i as u32) as f32 / 255.0 - 0.5;
            let delta = noise * amount * 255.0;
            let r = (((*pixel >> 16) & 0xff) as f32 + delta).clamp(0.0, 255.0) as u32;
            let g = (((*pixel >> 8) & 0xff) as f32 + delta).clamp(0.0, 255.0) as u32;
            let b = ((*pixel & 0xff) as f32 + delta).clamp(0.0, 255.0) as u32;
            *pixel = 0xff00_0000 | (r << 16) | (g << 8) | b;
        }
    }

    pub fn blit_argb(&mut self, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) {
        if pixels.len() < width * height {
            return;
        }
        for sy in 0..height as i32 {
            for sx in 0..width as i32 {
                self.set_argb(x + sx, y + sy, pixels[sy as usize * width + sx as usize]);
            }
        }
    }

    /// Scales an opaque ARGB source into a logical destination rectangle.
    ///
    /// Sampling and clipping happen directly in physical framebuffer space,
    /// avoiding a logical-coordinate conversion for every source pixel. This
    /// is intended for frequently updated surfaces such as decoded video and
    /// remains gap-free on fractional high-density window scales.
    pub fn blit_argb_scaled(
        &mut self,
        x: i32,
        y: i32,
        destination_extent: (usize, usize),
        source_extent: (usize, usize),
        pixels: &[u32],
    ) {
        let (destination_width, destination_height) = destination_extent;
        let (source_width, source_height) = source_extent;
        if destination_width == 0
            || destination_height == 0
            || source_width == 0
            || source_height == 0
            || pixels.len() < source_width.saturating_mul(source_height)
        {
            return;
        }
        let Ok(destination_width_i32) = i32::try_from(destination_width) else {
            return;
        };
        let Ok(destination_height_i32) = i32::try_from(destination_height) else {
            return;
        };
        let raw_x0 = map_axis(x, self.width, self.logical_width);
        let raw_y0 = map_axis(y, self.height, self.logical_height);
        let raw_x1 = map_axis(
            x.saturating_add(destination_width_i32),
            self.width,
            self.logical_width,
        );
        let raw_y1 = map_axis(
            y.saturating_add(destination_height_i32),
            self.height,
            self.logical_height,
        );
        let physical_width = i64::from(raw_x1).saturating_sub(i64::from(raw_x0));
        let physical_height = i64::from(raw_y1).saturating_sub(i64::from(raw_y0));
        if physical_width <= 0 || physical_height <= 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) =
            self.logical_rect_bounds(x, y, destination_width_i32, destination_height_i32)
        else {
            return;
        };
        let source_width_i64 = i64::try_from(source_width).unwrap_or(i64::MAX);
        let source_height_i64 = i64::try_from(source_height).unwrap_or(i64::MAX);

        self.scaled_blit_x.clear();
        self.scaled_blit_x.reserve((x1 - x0) as usize);
        self.scaled_blit_x.extend((x0..x1).map(|physical_x| {
            i64::from(physical_x)
                .saturating_sub(i64::from(raw_x0))
                .saturating_mul(source_width_i64)
                .div_euclid(physical_width)
                .clamp(0, source_width_i64 - 1) as usize
        }));

        for physical_y in y0..y1 {
            let source_y = i64::from(physical_y)
                .saturating_sub(i64::from(raw_y0))
                .saturating_mul(source_height_i64)
                .div_euclid(physical_height)
                .clamp(0, source_height_i64 - 1) as usize;
            let source_row = source_y * source_width;
            let destination_row = physical_y as usize * self.width;
            for (offset, &source_x) in self.scaled_blit_x.iter().enumerate() {
                self.pixels[destination_row + x0 as usize + offset] = pixels[source_row + source_x];
            }
        }
    }

    /// Scales an opaque ARGB source with pixel-center-aligned bilinear filtering.
    ///
    /// This is intended for a 3D scene rendered below the final presentation
    /// resolution and composited before native-resolution HUD drawing. Sampling
    /// happens directly in physical framebuffer space, and the horizontal
    /// source coordinates are retained between calls so a recurring game frame
    /// does not allocate. Use [`Self::blit_argb_scaled`] when crisp nearest-
    /// neighbor enlargement is the authored look.
    pub fn blit_argb_scaled_linear(
        &mut self,
        x: i32,
        y: i32,
        destination_extent: (usize, usize),
        source_extent: (usize, usize),
        pixels: &[u32],
    ) {
        let (destination_width, destination_height) = destination_extent;
        let (source_width, source_height) = source_extent;
        if destination_width == 0
            || destination_height == 0
            || source_width == 0
            || source_height == 0
            || pixels.len() < source_width.saturating_mul(source_height)
        {
            return;
        }
        let Ok(destination_width_i32) = i32::try_from(destination_width) else {
            return;
        };
        let Ok(destination_height_i32) = i32::try_from(destination_height) else {
            return;
        };
        let raw_x0 = map_axis(x, self.width, self.logical_width);
        let raw_y0 = map_axis(y, self.height, self.logical_height);
        let raw_x1 = map_axis(
            x.saturating_add(destination_width_i32),
            self.width,
            self.logical_width,
        );
        let raw_y1 = map_axis(
            y.saturating_add(destination_height_i32),
            self.height,
            self.logical_height,
        );
        let physical_width = i64::from(raw_x1).saturating_sub(i64::from(raw_x0));
        let physical_height = i64::from(raw_y1).saturating_sub(i64::from(raw_y0));
        if physical_width <= 0 || physical_height <= 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) =
            self.logical_rect_bounds(x, y, destination_width_i32, destination_height_i32)
        else {
            return;
        };

        self.scaled_blit_linear_x.clear();
        self.scaled_blit_linear_x.reserve((x1 - x0) as usize);
        self.scaled_blit_linear_x.extend((x0..x1).map(|physical_x| {
            linear_blit_sample(
                i64::from(physical_x).saturating_sub(i64::from(raw_x0)),
                physical_width,
                source_width,
            )
        }));

        let horizontal_width = (x1 - x0) as usize;
        self.scaled_blit_linear_rows
            .resize(horizontal_width.saturating_mul(source_height), 0);
        for source_y in 0..source_height {
            let source_row = source_y * source_width;
            let filtered_row = source_y * horizontal_width;
            for (offset, horizontal) in self.scaled_blit_linear_x.iter().enumerate() {
                self.scaled_blit_linear_rows[filtered_row + offset] = mix_argb_fixed(
                    pixels[source_row + horizontal.first],
                    pixels[source_row + horizontal.second],
                    horizontal.blend,
                );
            }
        }

        for physical_y in y0..y1 {
            let vertical = linear_blit_sample(
                i64::from(physical_y).saturating_sub(i64::from(raw_y0)),
                physical_height,
                source_height,
            );
            let first_row = vertical.first * horizontal_width;
            let second_row = vertical.second * horizontal_width;
            let destination_row = physical_y as usize * self.width;
            for offset in 0..horizontal_width {
                self.pixels[destination_row + x0 as usize + offset] = mix_argb_fixed(
                    self.scaled_blit_linear_rows[first_row + offset],
                    self.scaled_blit_linear_rows[second_row + offset],
                    vertical.blend,
                );
            }
        }
    }

    /// Scales straight-alpha ARGB pixels into a logical destination rectangle.
    ///
    /// Sampling, clipping, and source-over composition happen directly in the
    /// physical framebuffer. This avoids one logical-coordinate conversion per
    /// thumbnail pixel while preserving transparent image edges.
    pub fn blit_argb_alpha_scaled(
        &mut self,
        x: i32,
        y: i32,
        destination_extent: (usize, usize),
        source_extent: (usize, usize),
        pixels: &[u32],
    ) {
        let (destination_width, destination_height) = destination_extent;
        let (source_width, source_height) = source_extent;
        if destination_width == 0
            || destination_height == 0
            || source_width == 0
            || source_height == 0
            || pixels.len() < source_width.saturating_mul(source_height)
        {
            return;
        }
        let Ok(destination_width_i32) = i32::try_from(destination_width) else {
            return;
        };
        let Ok(destination_height_i32) = i32::try_from(destination_height) else {
            return;
        };
        let raw_x0 = cached_axis_edge(x, self.width, self.logical_width, &self.logical_x_edges);
        let raw_y0 = cached_axis_edge(y, self.height, self.logical_height, &self.logical_y_edges);
        let raw_x1 = cached_axis_edge(
            x.saturating_add(destination_width_i32),
            self.width,
            self.logical_width,
            &self.logical_x_edges,
        );
        let raw_y1 = cached_axis_edge(
            y.saturating_add(destination_height_i32),
            self.height,
            self.logical_height,
            &self.logical_y_edges,
        );
        let physical_width = i64::from(raw_x1).saturating_sub(i64::from(raw_x0));
        let physical_height = i64::from(raw_y1).saturating_sub(i64::from(raw_y0));
        if physical_width <= 0 || physical_height <= 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) =
            self.logical_rect_bounds(x, y, destination_width_i32, destination_height_i32)
        else {
            return;
        };
        let source_width_i64 = i64::try_from(source_width).unwrap_or(i64::MAX);
        let source_height_i64 = i64::try_from(source_height).unwrap_or(i64::MAX);

        for physical_y in y0..y1 {
            let source_y = i64::from(physical_y)
                .saturating_sub(i64::from(raw_y0))
                .saturating_mul(source_height_i64)
                .div_euclid(physical_height)
                .clamp(0, source_height_i64 - 1) as usize;
            let source_row = source_y * source_width;
            let destination_row = physical_y as usize * self.width;
            for physical_x in x0..x1 {
                let source_x = i64::from(physical_x)
                    .saturating_sub(i64::from(raw_x0))
                    .saturating_mul(source_width_i64)
                    .div_euclid(physical_width)
                    .clamp(0, source_width_i64 - 1) as usize;
                let source = pixels[source_row + source_x];
                let index = destination_row + physical_x as usize;
                match source >> 24 {
                    0 => {}
                    255 => self.pixels[index] = source,
                    _ => self.pixels[index] = source_over_argb(source, self.pixels[index]),
                }
            }
        }
    }

    /// Blits straight-alpha `0xAARRGGBB` pixels using source-over blending.
    ///
    /// The destination alpha is preserved correctly, including when this
    /// frame was initialized with [`Self::clear_transparent`] for native GPU
    /// overlay composition.
    pub fn blit_argb_alpha(&mut self, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) {
        if pixels.len() < width * height {
            return;
        }
        for sy in 0..height as i32 {
            for sx in 0..width as i32 {
                let src = pixels[sy as usize * width + sx as usize];
                self.blend_argb(x + sx, y + sy, src);
            }
        }
    }

    pub fn set(&mut self, x: i32, y: i32, color: Color) {
        let Some((x0, y0, x1, y1)) = self.logical_pixel_bounds(x, y) else {
            return;
        };
        for physical_y in y0..y1 {
            let row = physical_y as usize * self.width;
            for physical_x in x0..x1 {
                self.pixels[row + physical_x as usize] = color.argb();
            }
        }
    }

    /// Writes one already-clipped physical framebuffer sample.
    ///
    /// 3D rasterizers derive coordinates from the physical frame extent and
    /// perform their own rectangle clipping. Keeping that hot path separate
    /// avoids remapping the same known-valid sample through the logical 2D
    /// coordinate system for every shaded fragment.
    #[inline]
    pub(crate) fn set_physical_index(&mut self, index: usize, color: Color) {
        debug_assert!(index < self.pixels.len());
        self.pixels[index] = color.argb();
    }

    /// Blends one color onto a pixel using an 8-bit coverage value.
    ///
    /// Coverage is independent of [`Color`], which remains opaque throughout
    /// Lantern. This is useful for antialiased vector edges and rasterized font
    /// glyphs without requiring callers to read or rewrite the framebuffer.
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Color, coverage: u8) {
        if coverage == 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.logical_pixel_bounds(x, y) else {
            return;
        };
        let source = (u32::from(coverage) << 24) | (color.argb() & 0x00ff_ffff);
        if coverage == u8::MAX {
            for physical_y in y0..y1 {
                let start = physical_y as usize * self.width + x0 as usize;
                let end = physical_y as usize * self.width + x1 as usize;
                self.pixels[start..end].fill(source);
            }
        } else {
            for physical_y in y0..y1 {
                let row = physical_y as usize * self.width;
                for physical_x in x0..x1 {
                    let index = row + physical_x as usize;
                    self.pixels[index] = source_over_argb(source, self.pixels[index]);
                }
            }
        }
    }

    pub fn set_argb(&mut self, x: i32, y: i32, argb: u32) {
        let Some((x0, y0, x1, y1)) = self.logical_pixel_bounds(x, y) else {
            return;
        };
        for physical_y in y0..y1 {
            let row = physical_y as usize * self.width;
            for physical_x in x0..x1 {
                self.pixels[row + physical_x as usize] = argb;
            }
        }
    }

    /// Blends a color over one pixel with straight alpha coverage.
    ///
    /// This preserves the destination alpha, which makes it suitable for
    /// anti-aliased UI primitives drawn into transparent overlay frames.
    pub fn blend(&mut self, x: i32, y: i32, color: Color, alpha: u8) {
        self.blend_pixel(x, y, color, alpha);
    }

    /// Alpha-blends one uniform logical rectangle in physical row spans.
    ///
    /// This is equivalent to calling [`Self::blend`] for every logical pixel,
    /// but maps and clips the rectangle once. It keeps large translucent UI
    /// panels inexpensive on fractional high-density framebuffers.
    pub fn blend_rect(&mut self, x: i32, y: i32, w: i32, h: i32, blend: FrameBlend) {
        if blend.alpha == 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.logical_rect_bounds(x, y, w, h) else {
            return;
        };
        let source = (u32::from(blend.alpha) << 24) | (blend.color.argb() & 0x00ff_ffff);
        if blend.alpha == u8::MAX {
            for physical_y in y0..y1 {
                let start = physical_y as usize * self.width + x0 as usize;
                let end = physical_y as usize * self.width + x1 as usize;
                self.pixels[start..end].fill(source);
            }
        } else {
            for physical_y in y0..y1 {
                let row = physical_y as usize * self.width;
                for physical_x in x0..x1 {
                    let index = row + physical_x as usize;
                    self.pixels[index] = source_over_argb(source, self.pixels[index]);
                }
            }
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        let Some((x0, y0, x1, y1)) = self.logical_rect_bounds(x, y, w, h) else {
            return;
        };
        for yy in y0..y1 {
            let row = yy as usize * self.width;
            for xx in x0..x1 {
                self.pixels[row + xx as usize] = color.argb();
            }
        }
    }

    /// Fills a rectangle with a top-to-bottom color ramp in logical pixels.
    ///
    /// This intentionally stays in the backend-neutral framebuffer API so
    /// desktop tools and game HUDs can share the same visual primitive at any
    /// drawable density.
    pub fn vertical_gradient_rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        top: Color,
        bottom: Color,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        let denominator = (h - 1).max(1) as f32;
        for row in 0..h {
            self.rect(x, y + row, w, 1, top.mix(bottom, row as f32 / denominator));
        }
    }

    /// Fills a small-radius rectangle in logical coordinates.
    ///
    /// The radius is clamped to the available extent. A zero radius is
    /// pixel-identical to [`Self::rect`].
    pub fn rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let radius = radius.max(0).min(w / 2).min(h / 2);
        if radius == 0 {
            self.rect(x, y, w, h, color);
            return;
        }
        self.rect(x, y + radius, w, h - radius * 2, color);
        for row in 0..radius {
            let inset = rounded_corner_inset(radius, row);
            let span = (w - inset * 2).max(0);
            self.rect(x + inset, y + row, span, 1, color);
            self.rect(x + inset, y + h - row - 1, span, 1, color);
        }
    }

    /// Alpha-blends a small-radius rectangle over the current framebuffer.
    pub fn blend_rounded_rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        blend: FrameBlend,
    ) {
        if w <= 0 || h <= 0 || blend.alpha == 0 {
            return;
        }
        let radius = radius.max(0).min(w / 2).min(h / 2);
        if radius == 0 {
            self.blend_rect(x, y, w, h, blend);
            return;
        }
        self.blend_rect(x, y + radius, w, h - radius * 2, blend);
        for row in 0..radius {
            let inset = rounded_corner_inset(radius, row);
            let span = (w - inset * 2).max(0);
            self.blend_rect(x + inset, y + row, span, 1, blend);
            self.blend_rect(x + inset, y + h - row - 1, span, 1, blend);
        }
    }

    /// Draws a one-logical-pixel outline around a small-radius rectangle.
    pub fn rounded_rect_outline(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        color: Color,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        let radius = radius.max(0).min(w / 2).min(h / 2);
        if radius == 0 {
            self.rect_outline(x, y, w, h, color);
            return;
        }
        let left_center = x + radius;
        let right_center = x + w - radius - 1;
        let top_center = y + radius;
        let bottom_center = y + h - radius - 1;
        self.line(left_center, y, right_center, y, color);
        self.line(left_center, y + h - 1, right_center, y + h - 1, color);
        self.line(x, top_center, x, bottom_center, color);
        self.line(x + w - 1, top_center, x + w - 1, bottom_center, color);
        for offset in 0..=radius {
            let perpendicular = ((radius * radius - offset * offset).max(0) as f32)
                .sqrt()
                .round() as i32;
            for (px, py) in [
                (left_center - offset, top_center - perpendicular),
                (left_center - perpendicular, top_center - offset),
                (right_center + offset, top_center - perpendicular),
                (right_center + perpendicular, top_center - offset),
                (left_center - offset, bottom_center + perpendicular),
                (left_center - perpendicular, bottom_center + offset),
                (right_center + offset, bottom_center + perpendicular),
                (right_center + perpendicular, bottom_center + offset),
            ] {
                self.set(px, py, color);
            }
        }
    }

    /// Paints a compact layered drop shadow around a rounded rectangle.
    /// Callers normally draw the opaque panel after this method.
    pub fn rounded_rect_shadow(&mut self, x: i32, y: i32, w: i32, h: i32, shadow: RoundedShadow) {
        let spread = shadow.spread.clamp(0, 16);
        if spread == 0 || shadow.peak_alpha == 0 || w <= 0 || h <= 0 {
            return;
        }
        for layer in (1..=spread).rev() {
            let strength = (spread - layer + 1) as f32 / spread as f32;
            let alpha = (f32::from(shadow.peak_alpha) * strength * strength)
                .round()
                .clamp(0.0, 255.0) as u8;
            let outer_x = x - layer;
            let outer_y = y - layer + 1;
            let outer_w = w + layer * 2;
            let outer_h = h + layer * 2;
            let outer_radius = (shadow.radius + layer)
                .max(0)
                .min(outer_w / 2)
                .min(outer_h / 2);
            let inner_radius = shadow.radius.max(0).min(w / 2).min(h / 2);
            let blend = FrameBlend::new(shadow.color, alpha);
            for outer_row in 0..outer_h {
                let outer_inset = if outer_row < outer_radius {
                    rounded_corner_inset(outer_radius, outer_row)
                } else if outer_row >= outer_h - outer_radius {
                    rounded_corner_inset(outer_radius, outer_h - outer_row - 1)
                } else {
                    0
                };
                let row_y = outer_y + outer_row;
                let outer_left = outer_x + outer_inset;
                let outer_right = outer_x + outer_w - outer_inset;
                let inner_row = row_y - y;
                if inner_row < 0 || inner_row >= h {
                    self.blend_rect(outer_left, row_y, outer_right - outer_left, 1, blend);
                    continue;
                }
                let inner_inset = if inner_row < inner_radius {
                    rounded_corner_inset(inner_radius, inner_row)
                } else if inner_row >= h - inner_radius {
                    rounded_corner_inset(inner_radius, h - inner_row - 1)
                } else {
                    0
                };
                let inner_left = x + inner_inset;
                let inner_right = x + w - inner_inset;
                self.blend_rect(
                    outer_left,
                    row_y,
                    inner_left.min(outer_right) - outer_left,
                    1,
                    blend,
                );
                let right_start = inner_right.max(outer_left);
                self.blend_rect(right_start, row_y, outer_right - right_start, 1, blend);
            }
        }
    }

    pub fn rect_outline(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        self.line(x, y, x + w - 1, y, color);
        self.line(x, y + h - 1, x + w - 1, y + h - 1, color);
        self.line(x, y, x, y + h - 1, color);
        self.line(x + w - 1, y, x + w - 1, y + h - 1, color);
    }

    /// Draws an antialiased filled circle in logical coordinates.
    ///
    /// The edge coverage is evaluated at logical-pixel centers and then
    /// composited through [`Self::blend`], so circles remain smooth on both
    /// ordinary and high-density framebuffers and continue to honor clips.
    pub fn filled_circle(&mut self, center_x: i32, center_y: i32, radius: f32, color: Color) {
        if !radius.is_finite() || radius <= 0.0 {
            return;
        }
        let extent = radius.ceil() as i32 + 1;
        for y in center_y - extent..=center_y + extent {
            for x in center_x - extent..=center_x + extent {
                let dx = x as f32 + 0.5 - center_x as f32;
                let dy = y as f32 + 0.5 - center_y as f32;
                let coverage = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend(x, y, color, (coverage * 255.0).round() as u8);
                }
            }
        }
    }

    /// Draws an antialiased circular stroke in logical coordinates.
    pub fn circle_outline(
        &mut self,
        center_x: i32,
        center_y: i32,
        radius: f32,
        thickness: f32,
        color: Color,
    ) {
        if !radius.is_finite() || !thickness.is_finite() || radius <= 0.0 || thickness <= 0.0 {
            return;
        }
        let half_width = thickness * 0.5;
        let extent = (radius + half_width).ceil() as i32 + 1;
        for y in center_y - extent..=center_y + extent {
            for x in center_x - extent..=center_x + extent {
                let dx = x as f32 + 0.5 - center_x as f32;
                let dy = y as f32 + 0.5 - center_y as f32;
                let distance = (dx * dx + dy * dy).sqrt();
                let coverage = (half_width + 0.5 - (distance - radius).abs()).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend(x, y, color, (coverage * 255.0).round() as u8);
                }
            }
        }
    }

    /// Draws an antialiased filled triangle in logical coordinates.
    ///
    /// Four subpixel samples provide stable edge coverage without allocating a
    /// temporary mask. Degenerate triangles are ignored.
    pub fn filled_triangle(&mut self, a: (i32, i32), b: (i32, i32), c: (i32, i32), color: Color) {
        let signed_area =
            (b.0 - a.0) as f32 * (c.1 - a.1) as f32 - (b.1 - a.1) as f32 * (c.0 - a.0) as f32;
        if signed_area.abs() <= f32::EPSILON {
            return;
        }
        let left = a.0.min(b.0).min(c.0) - 1;
        let right = a.0.max(b.0).max(c.0) + 1;
        let top = a.1.min(b.1).min(c.1) - 1;
        let bottom = a.1.max(b.1).max(c.1) + 1;
        let edge = |from: (i32, i32), to: (i32, i32), x: f32, y: f32| {
            (x - from.0 as f32) * (to.1 - from.1) as f32
                - (y - from.1 as f32) * (to.0 - from.0) as f32
        };
        let orientation = signed_area.signum();
        let samples = [
            (0.25_f32, 0.25_f32),
            (0.75, 0.25),
            (0.25, 0.75),
            (0.75, 0.75),
        ];
        for y in top..=bottom {
            for x in left..=right {
                let covered = samples
                    .iter()
                    .filter(|(sample_x, sample_y)| {
                        let px = x as f32 + sample_x;
                        let py = y as f32 + sample_y;
                        edge(a, b, px, py) * orientation <= 0.0
                            && edge(b, c, px, py) * orientation <= 0.0
                            && edge(c, a, px, py) * orientation <= 0.0
                    })
                    .count();
                if covered > 0 {
                    self.blend(x, y, color, (covered * 255 / samples.len()) as u8);
                }
            }
        }
    }

    /// Draws an antialiased round-capped line with a logical-pixel thickness.
    ///
    /// This is intended for editor chrome such as graph connections,
    /// transform gizmos, timelines, and scalable icons. Use [`Self::line`] for
    /// exact one-pixel raster lines where antialiasing is not wanted.
    pub fn line_thick(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: f32, color: Color) {
        if !thickness.is_finite() || thickness <= 0.0 {
            return;
        }
        let start_x = x0 as f32;
        let start_y = y0 as f32;
        let delta_x = x1 as f32 - start_x;
        let delta_y = y1 as f32 - start_y;
        let length_squared = delta_x * delta_x + delta_y * delta_y;
        let radius = thickness * 0.5;
        if length_squared <= f32::EPSILON {
            self.filled_circle(x0, y0, radius, color);
            return;
        }
        let extent = radius.ceil() as i32 + 1;
        let left = x0.min(x1) - extent;
        let right = x0.max(x1) + extent;
        let top = y0.min(y1) - extent;
        let bottom = y0.max(y1) + extent;
        for y in top..=bottom {
            for x in left..=right {
                let sample_x = x as f32 + 0.5;
                let sample_y = y as f32 + 0.5;
                let projection = (((sample_x - start_x) * delta_x
                    + (sample_y - start_y) * delta_y)
                    / length_squared)
                    .clamp(0.0, 1.0);
                let nearest_x = start_x + delta_x * projection;
                let nearest_y = start_y + delta_y * projection;
                let distance =
                    ((sample_x - nearest_x).powi(2) + (sample_y - nearest_y).powi(2)).sqrt();
                let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend(x, y, color, (coverage * 255.0).round() as u8);
                }
            }
        }
    }

    /// Draws an antialiased cubic Bézier stroke in logical coordinates.
    ///
    /// The curve is adaptively divided from its control-polygon length and
    /// rendered with round-capped logical strokes. This keeps editor graph
    /// wires and motion paths crisp across drawable densities without exposing
    /// backend-specific tessellation to applications.
    pub fn cubic_bezier_thick(
        &mut self,
        start: (f32, f32),
        control_a: (f32, f32),
        control_b: (f32, f32),
        end: (f32, f32),
        thickness: f32,
        color: Color,
    ) {
        if !thickness.is_finite()
            || thickness <= 0.0
            || ![
                start.0,
                start.1,
                control_a.0,
                control_a.1,
                control_b.0,
                control_b.1,
                end.0,
                end.1,
            ]
            .into_iter()
            .all(f32::is_finite)
        {
            return;
        }
        let distance = |from: (f32, f32), to: (f32, f32)| {
            ((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt()
        };
        let control_length =
            distance(start, control_a) + distance(control_a, control_b) + distance(control_b, end);
        let segments = (control_length / 7.0).ceil().clamp(8.0, 96.0) as usize;
        let evaluate = |t: f32| {
            let inverse = 1.0 - t;
            let a = inverse * inverse * inverse;
            let b = 3.0 * inverse * inverse * t;
            let c = 3.0 * inverse * t * t;
            let d = t * t * t;
            (
                start.0 * a + control_a.0 * b + control_b.0 * c + end.0 * d,
                start.1 * a + control_a.1 * b + control_b.1 * c + end.1 * d,
            )
        };
        let mut previous = start;
        for segment in 1..=segments {
            let current = evaluate(segment as f32 / segments as f32);
            self.line_thick(
                previous.0.round() as i32,
                previous.1.round() as i32,
                current.0.round() as i32,
                current.1.round() as i32,
                thickness,
                color,
            );
            previous = current;
        }
    }

    pub fn line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: Color) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set(x0, y0, color);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    pub(crate) fn blend_pixel_physical(&mut self, x: i32, y: i32, color: Color, coverage: u8) {
        if coverage == 0 || x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        if self.clip.is_some_and(|clip| {
            x < clip.left || x >= clip.right || y < clip.top || y >= clip.bottom
        }) {
            return;
        }
        let index = y as usize * self.width + x as usize;
        let source = (u32::from(coverage) << 24) | (color.argb() & 0x00ff_ffff);
        self.pixels[index] = source_over_argb(source, self.pixels[index]);
    }

    fn blend_argb(&mut self, x: i32, y: i32, source: u32) {
        if source >> 24 == 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.logical_pixel_bounds(x, y) else {
            return;
        };
        for physical_y in y0..y1 {
            let row = physical_y as usize * self.width;
            for physical_x in x0..x1 {
                let index = row + physical_x as usize;
                self.pixels[index] = source_over_argb(source, self.pixels[index]);
            }
        }
    }

    #[inline]
    fn logical_pixel_bounds(&self, x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
        // Native overlays and most software frames already match their logical
        // extent. Text calls this path once per covered glyph pixel, so avoid
        // four signed divisions for the overwhelmingly common identity map.
        if self.width == self.logical_width && self.height == self.logical_height {
            if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
                return None;
            }
            if self.clip.is_some_and(|clip| {
                x < clip.left || x >= clip.right || y < clip.top || y >= clip.bottom
            }) {
                return None;
            }
            return Some((x, y, x + 1, y + 1));
        }
        self.logical_rect_bounds(x, y, 1, 1)
    }

    fn logical_rect_bounds(
        &self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Option<(i32, i32, i32, i32)> {
        if width <= 0 || height <= 0 || self.width == 0 || self.height == 0 {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) =
            if self.width == self.logical_width && self.height == self.logical_height {
                (
                    x.clamp(0, self.width as i32),
                    y.clamp(0, self.height as i32),
                    x.saturating_add(width).clamp(0, self.width as i32),
                    y.saturating_add(height).clamp(0, self.height as i32),
                )
            } else {
                (
                    cached_axis_edge(x, self.width, self.logical_width, &self.logical_x_edges)
                        .clamp(0, self.width as i32),
                    cached_axis_edge(y, self.height, self.logical_height, &self.logical_y_edges)
                        .clamp(0, self.height as i32),
                    cached_axis_edge(
                        x.saturating_add(width),
                        self.width,
                        self.logical_width,
                        &self.logical_x_edges,
                    )
                    .clamp(0, self.width as i32),
                    cached_axis_edge(
                        y.saturating_add(height),
                        self.height,
                        self.logical_height,
                        &self.logical_y_edges,
                    )
                    .clamp(0, self.height as i32),
                )
            };
        if let Some(clip) = self.clip {
            x0 = x0.max(clip.left);
            y0 = y0.max(clip.top);
            x1 = x1.min(clip.right);
            y1 = y1.min(clip.bottom);
        }
        (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
    }
}

fn map_axis(value: i32, physical: usize, logical: usize) -> i32 {
    let physical = i64::try_from(physical).unwrap_or(i64::MAX);
    let logical = i64::try_from(logical.max(1)).unwrap_or(i64::MAX);
    let mapped = i64::from(value)
        .saturating_mul(physical)
        .div_euclid(logical);
    mapped.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

const MAX_LOGICAL_EDGE_CACHE: usize = 65_536;

fn logical_axis_edges(physical: usize, logical: usize) -> Vec<i32> {
    if physical == logical || logical > MAX_LOGICAL_EDGE_CACHE {
        return Vec::new();
    }
    (0..=logical)
        .map(|value| map_axis(value as i32, physical, logical))
        .collect()
}

#[inline]
fn cached_axis_edge(value: i32, physical: usize, logical: usize, edges: &[i32]) -> i32 {
    usize::try_from(value)
        .ok()
        .and_then(|index| edges.get(index))
        .copied()
        .unwrap_or_else(|| map_axis(value, physical, logical))
}

fn linear_blit_sample(
    destination: i64,
    destination_extent: i64,
    source_extent: usize,
) -> LinearBlitSample {
    if source_extent <= 1 || destination_extent <= 0 {
        return LinearBlitSample::default();
    }
    // Map destination pixel centers to source pixel centers. Eight fractional
    // bits keep the recurring presentation path integer-only while making the
    // interpolation error far smaller than one display channel value.
    let source_extent_i64 = i64::try_from(source_extent).unwrap_or(i64::MAX);
    let fixed = (destination.saturating_mul(2).saturating_add(1))
        .saturating_mul(source_extent_i64)
        .saturating_mul(128)
        .saturating_add(destination_extent / 2)
        .div_euclid(destination_extent)
        .saturating_sub(128)
        .clamp(0, source_extent_i64.saturating_sub(1).saturating_mul(256));
    let first = fixed.div_euclid(256) as usize;
    LinearBlitSample {
        first,
        second: (first + 1).min(source_extent - 1),
        blend: fixed.rem_euclid(256) as u16,
    }
}

#[inline]
fn mix_argb_fixed(first: u32, second: u32, blend: u16) -> u32 {
    if blend == 0 || first == second {
        return first;
    }
    let blend = u32::from(blend.min(256));
    let inverse = 256 - blend;
    // Red and blue occupy independent 16-bit lanes and can be blended in one
    // operation; green uses the middle byte. This opaque presenter path keeps
    // alpha fixed and avoids twelve scalar channel blends per destination.
    let red_blue =
        (((first & 0x00ff_00ff) * inverse + (second & 0x00ff_00ff) * blend + 0x0080_0080) >> 8)
            & 0x00ff_00ff;
    let green = (((first & 0x0000_ff00) * inverse + (second & 0x0000_ff00) * blend + 0x0000_8000)
        >> 8)
        & 0x0000_ff00;
    0xff00_0000 | red_blue | green
}

/// Composites two straight-alpha ARGB pixels with the Porter-Duff source-over
/// operation. Integer arithmetic keeps transparent destinations from
/// darkening the source color and makes the packing deterministic.
fn source_over_argb(source: u32, destination: u32) -> u32 {
    let source_alpha = u64::from((source >> 24) & 0xff);
    if source_alpha == 0 {
        return destination;
    }
    if source_alpha == 255 {
        return source;
    }

    let destination_alpha = u64::from((destination >> 24) & 0xff);
    if destination_alpha == 255 {
        // Preserve the original software-frame blend exactly. In particular,
        // its float-to-integer conversion truncates rather than rounds.
        let amount = source_alpha as f32 / 255.0;
        let blend_channel = |shift: u32| {
            let source_channel = ((source >> shift) & 0xff) as f32;
            let destination_channel = ((destination >> shift) & 0xff) as f32;
            (destination_channel + (source_channel - destination_channel) * amount)
                .clamp(0.0, 255.0) as u32
        };
        return 0xff00_0000
            | (blend_channel(16) << 16)
            | (blend_channel(8) << 8)
            | blend_channel(0);
    }
    let inverse_source_alpha = 255 - source_alpha;
    let alpha_numerator = source_alpha * 255 + destination_alpha * inverse_source_alpha;
    if alpha_numerator == 0 {
        return 0;
    }

    let channel = |shift: u32| {
        let source_channel = u64::from((source >> shift) & 0xff);
        let destination_channel = u64::from((destination >> shift) & 0xff);
        let numerator = source_channel * source_alpha * 255
            + destination_channel * destination_alpha * inverse_source_alpha;
        ((numerator + alpha_numerator / 2) / alpha_numerator) as u32
    };
    let alpha = ((alpha_numerator + 127) / 255) as u32;
    (alpha << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

#[cfg(not(feature = "rustv"))]
fn grain_noise(seed: u32, index: u32) -> u8 {
    let mut v = seed ^ index.wrapping_mul(0x9e37_79b9);
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    (v >> 24) as u8
}

#[cfg(not(feature = "rustv"))]
fn argb_luma(pixel: u32) -> f32 {
    let r = ((pixel >> 16) & 0xff) as f32 / 255.0;
    let g = ((pixel >> 8) & 0xff) as f32 / 255.0;
    let b = (pixel & 0xff) as f32 / 255.0;
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

#[cfg(not(feature = "rustv"))]
fn mix_argb(a: u32, b: u32, amount: f32) -> u32 {
    let amount = amount.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xff) as f32;
    let ag = ((a >> 8) & 0xff) as f32;
    let ab = (a & 0xff) as f32;
    let br = ((b >> 16) & 0xff) as f32;
    let bg = ((b >> 8) & 0xff) as f32;
    let bb = (b & 0xff) as f32;
    let r = (ar + (br - ar) * amount).round().clamp(0.0, 255.0) as u32;
    let g = (ag + (bg - ag) * amount).round().clamp(0.0, 255.0) as u32;
    let b = (ab + (bb - ab) * amount).round().clamp(0.0, 255.0) as u32;
    0xff00_0000 | (r << 16) | (g << 8) | b
}

fn rounded_corner_inset(radius: i32, row: i32) -> i32 {
    if radius <= 0 {
        return 0;
    }
    let distance = (radius - row - 1).max(0) as f32 + 0.5;
    let radius = radius as f32;
    (radius - (radius * radius - distance * distance).max(0.0).sqrt())
        .ceil()
        .max(0.0) as i32
}

#[cfg(not(feature = "rustv"))]
fn gaussian_kernel(radius: usize) -> Vec<f32> {
    let sigma = (radius as f32 * 0.5).max(0.5);
    let divisor = 2.0 * sigma * sigma;
    (-(radius as i32)..=radius as i32)
        .map(|offset| (-(offset * offset) as f32 / divisor).exp())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Bloom, ColorGrade, Frame, Fxaa, RoundedShadow};
    use crate::Color;

    #[test]
    fn logical_extent_rasterizes_shapes_at_physical_density() {
        let mut frame = Frame::new(20, 10);
        frame.set_logical_extent(10, 5);

        assert_eq!(frame.logical_extent(), (10, 5));
        assert_eq!(frame.coordinate_scale(), (2.0, 2.0));
        assert_eq!(frame.logical_to_physical(3, 2), (6, 4));

        frame.set(3, 2, Color::WHITE);
        for y in 0..10 {
            for x in 0..20 {
                let expected = (6..8).contains(&x) && (4..6).contains(&y);
                assert_eq!(frame.pixels()[y * 20 + x] == Color::WHITE.argb(), expected);
            }
        }
    }

    #[test]
    fn logical_edge_cache_preserves_fractional_scale_mapping_and_blending() {
        let mut frame = Frame::new(7, 5);
        frame.set_logical_extent(4, 3);

        assert_eq!(frame.logical_to_physical(0, 0), (0, 0));
        assert_eq!(frame.logical_to_physical(1, 1), (1, 1));
        assert_eq!(frame.logical_to_physical(3, 2), (5, 3));
        assert_eq!(frame.logical_to_physical(4, 3), (7, 5));
        assert_eq!(frame.logical_to_physical(-1, -1), (-2, -2));

        frame.clear(Color::BLACK);
        frame.blend_pixel(1, 1, Color::WHITE, 128);
        for y in 0..5 {
            for x in 0..7 {
                let covered = (1..3).contains(&x) && (1..3).contains(&y);
                let expected = if covered {
                    0xff80_8080
                } else {
                    Color::BLACK.argb()
                };
                assert_eq!(frame.pixels()[y * 7 + x], expected);
            }
        }

        frame.blend_pixel(3, 2, Color::rgb(20, 40, 60), u8::MAX);
        for y in 3..5 {
            for x in 5..7 {
                assert_eq!(frame.pixels()[y * 7 + x], 0xff14_283c);
            }
        }
    }

    #[test]
    fn physical_index_write_bypasses_logical_coordinate_mapping() {
        let mut frame = Frame::new(8, 4);
        frame.set_logical_extent(4, 2);

        frame.set_physical_index(7, Color::rgb(12, 34, 56));

        assert_eq!(frame.pixels()[7], Color::rgb(12, 34, 56).argb());
        assert_eq!(
            frame
                .pixels()
                .iter()
                .enumerate()
                .filter(|(index, pixel)| *index != 7 && **pixel != 0)
                .count(),
            0
        );
    }

    #[test]
    fn cached_frame_copies_support_full_and_logical_rect_restores() {
        let mut source = Frame::new(8, 4);
        source.set_logical_extent(4, 2);
        source.clear(Color::rgb(12, 24, 36));
        source.rect(1, 0, 1, 1, Color::WHITE);

        let mut full = Frame::new(8, 4);
        full.set_logical_extent(8, 4);
        assert!(full.copy_pixels_from(&source));
        assert_eq!(full.pixels(), source.pixels());
        assert_eq!(full.logical_extent(), (8, 4));

        let mut partial = Frame::new(8, 4);
        partial.set_logical_extent(4, 2);
        partial.clear(Color::BLACK);
        assert!(partial.copy_rect_from(&source, 1, 0, 1, 1));
        for y in 0..4 {
            for x in 0..8 {
                let expected = if y < 2 && (2..4).contains(&x) {
                    Color::WHITE.argb()
                } else {
                    Color::BLACK.argb()
                };
                assert_eq!(partial.pixels()[y * 8 + x], expected);
            }
        }

        assert!(!Frame::new(1, 1).copy_pixels_from(&source));
        assert!(!Frame::new(8, 4).copy_rect_from(&source, 0, 0, 1, 1));
    }

    #[test]
    fn logical_argb_blit_scales_without_gaps() {
        let mut frame = Frame::new(7, 3);
        frame.set_logical_extent(4, 2);
        frame.blit_argb(
            0,
            0,
            4,
            1,
            &[0xff11_0000, 0xff22_0000, 0xff33_0000, 0xff44_0000],
        );

        assert_eq!(
            &frame.pixels()[..7],
            &[
                0xff11_0000,
                0xff22_0000,
                0xff22_0000,
                0xff33_0000,
                0xff33_0000,
                0xff44_0000,
                0xff44_0000
            ]
        );
    }

    #[test]
    fn scaled_argb_blit_writes_directly_at_physical_density() {
        let mut frame = Frame::new(8, 4);
        frame.set_logical_extent(4, 2);
        frame.blit_argb_scaled(0, 0, (4, 2), (2, 1), &[0xffff_0000, 0xff00_00ff]);

        for row in frame.pixels().as_chunks::<8>().0 {
            assert_eq!(&row[..4], &[0xffff_0000; 4]);
            assert_eq!(&row[4..], &[0xff00_00ff; 4]);
        }
    }

    #[test]
    fn scaled_alpha_blit_composites_and_honors_fractional_logical_clips() {
        let mut frame = Frame::new(8, 4);
        frame.set_logical_extent(4, 2);
        frame.clear(Color::BLACK);
        let previous = frame.push_clip_rect(1, 0, 2, 2);
        frame.blit_argb_alpha_scaled(0, 0, (4, 2), (2, 1), &[0x80ff_ffff, 0xffff_0000]);
        frame.restore_clip(previous);

        for row in frame.pixels().as_chunks::<8>().0 {
            assert_eq!(&row[..2], &[Color::BLACK.argb(); 2]);
            assert_eq!(&row[2..4], &[0xff80_8080; 2]);
            assert_eq!(&row[4..6], &[0xffff_0000; 2]);
            assert_eq!(&row[6..], &[Color::BLACK.argb(); 2]);
        }
    }

    #[test]
    fn linear_scaled_argb_blit_smooths_between_source_pixel_centers() {
        let mut frame = Frame::new(3, 1);
        frame.blit_argb_scaled_linear(0, 0, (3, 1), (2, 1), &[0xffff_0000, 0xff00_00ff]);

        assert_eq!(frame.pixels()[0], 0xffff_0000);
        assert_eq!(frame.pixels()[1], 0xff80_0080);
        assert_eq!(frame.pixels()[2], 0xff00_00ff);
    }

    #[test]
    fn linear_scaled_argb_blit_honors_logical_to_physical_density() {
        let mut frame = Frame::new(6, 2);
        frame.set_logical_extent(3, 1);
        frame.blit_argb_scaled_linear(0, 0, (3, 1), (2, 1), &[0xff00_0000, 0xffff_ffff]);

        let expected = [
            0xff00_0000,
            0xff00_0000,
            0xff55_5555,
            0xffaa_aaaa,
            0xffff_ffff,
            0xffff_ffff,
        ];
        for row in frame.pixels().as_chunks::<6>().0 {
            assert_eq!(row, &expected);
        }
    }

    #[test]
    fn transparent_clear_and_argb_draws_preserve_overlay_alpha() {
        let mut frame = Frame::new(2, 1);
        frame.clear(Color::rgb(10, 20, 30));
        frame.clear_transparent();
        frame.set_argb(0, 0, 0x8040_2010);
        frame.set(1, 0, Color::rgb(7, 8, 9));

        assert_eq!(frame.pixels(), &[0x8040_2010, 0xff07_0809]);
    }

    #[test]
    fn blend_pixel_applies_coverage_and_clips_to_the_frame() {
        let mut frame = Frame::new(2, 1);
        frame.clear(Color::BLACK);

        frame.blend_pixel(0, 0, Color::WHITE, 128);
        frame.blend_pixel(1, 0, Color::rgb(20, 40, 60), 255);
        frame.blend_pixel(-1, 0, Color::WHITE, 255);

        assert_eq!(frame.pixels()[0] & 0x00ff_ffff, 0x0080_8080);
        assert_eq!(frame.pixels()[1], 0xff14_283c);
    }

    #[test]
    fn nested_logical_clip_rects_bound_shapes_text_pixels_and_restore() {
        let mut frame = Frame::new(20, 10);
        frame.set_logical_extent(10, 5);
        frame.clear(Color::BLACK);

        let root = frame.push_clip_rect(2, 1, 6, 3);
        frame.rect(0, 0, 10, 5, Color::WHITE);
        let nested = frame.push_clip_rect(4, 0, 4, 5);
        frame.blend_pixel(3, 2, Color::rgb(255, 0, 0), 255);
        frame.blend_pixel(5, 2, Color::rgb(255, 0, 0), 255);
        frame.restore_clip(nested);
        frame.set(3, 2, Color::rgb(0, 255, 0));
        frame.restore_clip(root);
        frame.set(0, 0, Color::rgb(0, 0, 255));

        assert_eq!(frame.pixels()[0], Color::rgb(0, 0, 255).argb());
        assert_eq!(frame.pixels()[4 * 20 + 6], Color::rgb(0, 255, 0).argb());
        assert_eq!(frame.pixels()[4 * 20 + 10], Color::rgb(255, 0, 0).argb());
        assert_eq!(frame.pixels()[2 * 20 + 3], Color::BLACK.argb());
        assert_eq!(frame.pixels()[8 * 20 + 16], Color::BLACK.argb());
    }

    #[test]
    fn rounded_rect_preserves_corners_and_fills_center_at_logical_density() {
        let mut frame = Frame::new(24, 16);
        frame.set_logical_extent(12, 8);
        frame.clear(Color::BLACK);

        frame.rounded_rect(1, 1, 10, 6, 3, Color::WHITE);

        assert_eq!(frame.pixels()[0], Color::BLACK.argb());
        assert_eq!(frame.pixels()[2 * 24 + 2], Color::BLACK.argb());
        assert_eq!(frame.pixels()[4 * 24 + 12], Color::WHITE.argb());
        assert_eq!(frame.pixels()[12 * 24 + 10], Color::WHITE.argb());
    }

    #[test]
    fn rounded_outline_and_shadow_leave_a_readable_layered_edge() {
        let mut frame = Frame::new(20, 14);
        frame.clear(Color::rgb(20, 24, 30));
        frame.rounded_rect_shadow(4, 3, 12, 8, RoundedShadow::new(3, 2, Color::BLACK, 100));
        let shadow = frame.pixels()[2 * 20 + 10];
        assert_ne!(shadow, Color::rgb(20, 24, 30).argb());

        frame.rounded_rect(4, 3, 12, 8, 3, Color::rgb(35, 45, 58));
        frame.rounded_rect_outline(4, 3, 12, 8, 3, Color::WHITE);
        assert_eq!(frame.pixels()[3 * 20 + 7], Color::WHITE.argb());
        assert_eq!(frame.pixels()[6 * 20 + 10], Color::rgb(35, 45, 58).argb());
    }

    #[test]
    fn vertical_gradient_reaches_both_end_colors() {
        let mut frame = Frame::new(3, 5);
        let top = Color::rgb(10, 20, 30);
        let bottom = Color::rgb(90, 100, 110);

        frame.vertical_gradient_rect(0, 0, 3, 5, top, bottom);

        assert_eq!(frame.pixels()[1], top.argb());
        assert_eq!(frame.pixels()[4 * 3 + 1], bottom.argb());
        assert_ne!(frame.pixels()[2 * 3 + 1], top.argb());
        assert_ne!(frame.pixels()[2 * 3 + 1], bottom.argb());
    }

    #[test]
    fn antialiased_vector_strokes_fill_centers_soften_edges_and_honor_clips() {
        let mut frame = Frame::new(32, 24);
        frame.clear(Color::BLACK);
        let clip = frame.push_clip_rect(4, 3, 22, 16);

        frame.filled_circle(10, 10, 5.0, Color::WHITE);
        frame.circle_outline(20, 10, 5.0, 2.0, Color::rgb(0, 255, 255));
        frame.line_thick(2, 20, 29, 2, 3.0, Color::rgb(255, 170, 40));
        frame.filled_triangle((17, 16), (21, 12), (25, 16), Color::rgb(80, 160, 240));
        frame.cubic_bezier_thick(
            (5.0, 4.0),
            (7.0, 4.0),
            (10.0, 7.0),
            (12.0, 4.0),
            2.0,
            Color::rgb(220, 90, 180),
        );
        frame.restore_clip(clip);

        assert_eq!(frame.pixels()[10 * 32 + 10], Color::WHITE.argb());
        assert_eq!(frame.pixels()[10 * 32 + 20], Color::BLACK.argb());
        assert_ne!(frame.pixels()[10 * 32 + 25], Color::BLACK.argb());
        assert_ne!(frame.pixels()[9 * 32 + 11], Color::BLACK.argb());
        assert_eq!(frame.pixels()[20 * 32 + 2], Color::BLACK.argb());
        assert_ne!(frame.pixels()[8 * 32 + 22], Color::BLACK.argb());
        assert_ne!(frame.pixels()[15 * 32 + 21], Color::BLACK.argb());
        assert_ne!(frame.pixels()[4 * 32 + 5], Color::BLACK.argb());
    }

    #[test]
    fn alpha_blit_uses_straight_source_over_on_transparent_and_opaque_pixels() {
        let source = [0x8064_3219];
        let mut transparent = Frame::new(1, 1);
        transparent.clear_transparent();
        transparent.blit_argb_alpha(0, 0, 1, 1, &source);
        assert_eq!(transparent.pixels()[0], source[0]);

        let mut opaque = Frame::new(1, 1);
        opaque.clear(Color::rgb(20, 40, 80));
        opaque.blit_argb_alpha(0, 0, 1, 1, &source);
        let pixel = opaque.pixels()[0];
        assert_eq!(pixel >> 24, 0xff);
        assert_eq!((pixel >> 16) & 0xff, 60);
        assert_eq!((pixel >> 8) & 0xff, 45);
        assert_eq!(pixel & 0xff, 52);

        let software_rounding_regression = [0x80fd_0000];
        opaque.clear(Color::BLACK);
        opaque.blit_argb_alpha(0, 0, 1, 1, &software_rounding_regression);
        assert_eq!((opaque.pixels()[0] >> 16) & 0xff, 126);
    }

    #[test]
    fn bloom_spreads_bright_pixels_to_neighbors() {
        let mut frame = Frame::new(7, 7);
        frame.clear(Color::BLACK);
        frame.set(3, 3, Color::rgb(255, 220, 120));
        let before = frame.pixels()[3 * 7 + 4];

        frame.bloom(0.45, 0.55);

        let after = frame.pixels()[3 * 7 + 4];
        assert!(after > before, "neighbor pixel should receive bloom");
    }

    #[test]
    fn bloom_ignores_dark_pixels_below_threshold() {
        let mut frame = Frame::new(5, 5);
        frame.clear(Color::BLACK);
        frame.set(2, 2, Color::rgb(30, 30, 30));
        let before = frame.pixels().to_vec();

        frame.bloom(0.5, 0.8);

        assert_eq!(frame.pixels(), before.as_slice());
    }

    #[test]
    fn bloom_falls_off_smoothly_from_an_isolated_highlight() {
        let mut frame = Frame::new(9, 9);
        frame.clear(Color::BLACK);
        frame.set(4, 4, Color::WHITE);

        frame.apply_bloom(Bloom {
            threshold: 0.5,
            soft_knee: 0.1,
            intensity: 1.0,
            radius: 3,
        });

        let near = frame.pixels()[4 * 9 + 5] & 0xff;
        let far = frame.pixels()[4 * 9 + 7] & 0xff;
        assert!(near > far, "Gaussian glow should fade with distance");
        assert!(far > 0, "configured radius should reach the outer sample");
    }

    #[test]
    fn default_color_grade_is_pixel_identical() {
        let mut frame = Frame::new(2, 1);
        frame.set(0, 0, Color::rgb(18, 93, 207));
        frame.set(1, 0, Color::rgb(240, 119, 7));
        let before = frame.pixels().to_vec();

        frame.color_grade(ColorGrade::default());

        assert_eq!(frame.pixels(), before.as_slice());
    }

    #[test]
    fn color_grade_controls_exposure_and_saturation() {
        let mut exposed = Frame::new(1, 1);
        exposed.set(0, 0, Color::rgb(40, 70, 100));
        let before = exposed.pixels()[0] & 0xff;
        exposed.color_grade(ColorGrade {
            exposure: 0.5,
            ..ColorGrade::default()
        });
        assert!((exposed.pixels()[0] & 0xff) > before);

        let mut monochrome = Frame::new(1, 1);
        monochrome.set(0, 0, Color::rgb(210, 80, 30));
        monochrome.color_grade(ColorGrade {
            saturation: 0.0,
            ..ColorGrade::default()
        });
        let pixel = monochrome.pixels()[0];
        assert_eq!((pixel >> 16) & 0xff, (pixel >> 8) & 0xff);
        assert_eq!((pixel >> 8) & 0xff, pixel & 0xff);
    }

    #[test]
    fn vignette_darkens_edges_more_than_center() {
        let mut frame = Frame::new(9, 9);
        frame.clear(Color::rgb(120, 120, 120));

        frame.vignette(Color::BLACK, 0.7);

        let center = frame.pixels()[4 * 9 + 4] & 0xff;
        let corner = frame.pixels()[0] & 0xff;
        assert!(corner < center);
    }

    #[test]
    fn grain_is_deterministic_for_seed() {
        let mut a = Frame::new(8, 8);
        a.clear(Color::rgb(80, 80, 80));
        let mut b = Frame::new(8, 8);
        b.clear(Color::rgb(80, 80, 80));

        a.grain(42, 0.08);
        b.grain(42, 0.08);

        assert_eq!(a.pixels(), b.pixels());
    }

    #[test]
    fn fxaa_preserves_uniform_regions() {
        let mut frame = Frame::new(9, 9);
        frame.clear(Color::rgb(83, 117, 146));
        let before = frame.pixels().to_vec();

        frame.apply_fxaa(Fxaa::default());

        assert_eq!(frame.pixels(), before.as_slice());
    }

    #[test]
    fn fxaa_blends_a_jagged_high_contrast_edge_without_touching_frame_border() {
        let mut frame = Frame::new(9, 9);
        frame.clear(Color::BLACK);
        for y in 0..9 {
            for x in (y / 2 + 3)..9 {
                frame.set(x, y, Color::WHITE);
            }
        }
        let border_before = frame.pixels()[8];

        frame.apply_fxaa(Fxaa::default());

        assert_eq!(frame.pixels()[8], border_before);
        assert!(frame.pixels().iter().any(|pixel| {
            let value = pixel & 0xff;
            value > 0 && value < 255
        }));
    }

    #[test]
    fn disabled_fxaa_is_pixel_identical() {
        let mut frame = Frame::new(5, 5);
        frame.clear(Color::BLACK);
        frame.set(2, 2, Color::WHITE);
        let before = frame.pixels().to_vec();

        frame.apply_fxaa(Fxaa {
            blend_strength: 0.0,
            ..Fxaa::default()
        });

        assert_eq!(frame.pixels(), before.as_slice());
    }
}
