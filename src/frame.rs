use std::fs::File;
use std::io::Write;

use crate::Color;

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
    pixels: Vec<u32>,
    bloom_extract: Vec<[f32; 3]>,
    bloom_blur: Vec<[f32; 3]>,
    antialias_scratch: Vec<u32>,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            logical_width: width.max(1),
            logical_height: height.max(1),
            pixels: vec![0; width * height],
            bloom_extract: Vec::new(),
            bloom_blur: Vec::new(),
            antialias_scratch: Vec::new(),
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
        self.logical_width = width.max(1);
        self.logical_height = height.max(1);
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
            map_axis(x, self.width, self.logical_width),
            map_axis(y, self.height, self.logical_height),
        )
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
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
        for physical_y in y0..y1 {
            for physical_x in x0..x1 {
                self.blend_pixel_physical(physical_x, physical_y, color, coverage);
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

    pub fn rect_outline(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        self.line(x, y, x + w - 1, y, color);
        self.line(x, y + h - 1, x + w - 1, y + h - 1, color);
        self.line(x, y, x, y + h - 1, color);
        self.line(x + w - 1, y, x + w - 1, y + h - 1, color);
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

    fn logical_pixel_bounds(&self, x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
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
        let x0 = map_axis(x, self.width, self.logical_width).clamp(0, self.width as i32);
        let y0 = map_axis(y, self.height, self.logical_height).clamp(0, self.height as i32);
        let x1 = map_axis(x.saturating_add(width), self.width, self.logical_width)
            .clamp(0, self.width as i32);
        let y1 = map_axis(y.saturating_add(height), self.height, self.logical_height)
            .clamp(0, self.height as i32);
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

fn grain_noise(seed: u32, index: u32) -> u8 {
    let mut v = seed ^ index.wrapping_mul(0x9e37_79b9);
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    (v >> 24) as u8
}

fn argb_luma(pixel: u32) -> f32 {
    let r = ((pixel >> 16) & 0xff) as f32 / 255.0;
    let g = ((pixel >> 8) & 0xff) as f32 / 255.0;
    let b = (pixel & 0xff) as f32 / 255.0;
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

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

fn gaussian_kernel(radius: usize) -> Vec<f32> {
    let sigma = (radius as f32 * 0.5).max(0.5);
    let divisor = 2.0 * sigma * sigma;
    (-(radius as i32)..=radius as i32)
        .map(|offset| (-(offset * offset) as f32 / divisor).exp())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Bloom, ColorGrade, Frame, Fxaa};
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
