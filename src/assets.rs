use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureLoadLimits {
    pub max_source_bytes: u64,
    pub max_edge: usize,
    pub max_pixels: usize,
}

impl Default for TextureLoadLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 512 * 1024 * 1024,
            max_edge: 16_384,
            max_pixels: 64 * 1024 * 1024,
        }
    }
}

impl TextureLoadLimits {
    fn validate_dimensions(self, width: usize, height: usize) -> Result<usize, String> {
        let pixels = width
            .checked_mul(height)
            .ok_or_else(|| "texture dimensions overflow".to_string())?;
        if width == 0 || height == 0 {
            return Err("texture dimensions must be greater than zero".to_string());
        }
        if width > self.max_edge || height > self.max_edge || pixels > self.max_pixels {
            return Err(format!(
                "texture {width}x{height} exceeds the configured {}px / {}-pixel limit",
                self.max_edge, self.max_pixels
            ));
        }
        Ok(pixels)
    }

    fn inspect_file(self, file: &File) -> Result<(), String> {
        let bytes = file.metadata().map_err(|error| error.to_string())?.len();
        if bytes > self.max_source_bytes {
            Err(format!(
                "texture source is {bytes} bytes and exceeds the configured {}-byte limit",
                self.max_source_bytes
            ))
        } else {
            Ok(())
        }
    }
}

#[derive(Clone)]
pub struct TextureAsset {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Color>,
    /// Optional unpremultiplied 8-bit alpha plane. An empty plane means the
    /// texture is fully opaque and keeps procedural RGB textures compact.
    pub alpha: Vec<u8>,
}

impl TextureAsset {
    pub fn load(path: &str) -> Result<Self, String> {
        Self::load_with_limits(path, TextureLoadLimits::default())
    }

    pub fn load_with_limits(path: &str, limits: TextureLoadLimits) -> Result<Self, String> {
        match Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png") => Self::load_png_with_limits(path, limits),
            Some("ppm") => Self::load_ppm_with_limits(path, limits),
            Some(extension) => Err(format!("unsupported texture format '.{extension}'")),
            None => Err("texture path has no extension".to_string()),
        }
    }

    pub fn load_ppm(path: &str) -> Result<Self, String> {
        Self::load_ppm_with_limits(path, TextureLoadLimits::default())
    }

    pub fn load_ppm_with_limits(path: &str, limits: TextureLoadLimits) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        limits.inspect_file(&file)?;
        let mut bytes = Vec::new();
        file.take(limits.max_source_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > limits.max_source_bytes {
            return Err(format!(
                "texture source exceeds the configured {}-byte limit",
                limits.max_source_bytes
            ));
        }
        let mut cursor = 0;
        let magic = next_ppm_token(&bytes, &mut cursor).ok_or("missing ppm magic")?;
        if magic != "P6" && magic != "P3" {
            return Err("unsupported ppm format".to_string());
        }
        let width: usize = next_ppm_token(&bytes, &mut cursor)
            .ok_or("missing ppm width")?
            .parse()
            .map_err(|_| "invalid ppm width".to_string())?;
        let height: usize = next_ppm_token(&bytes, &mut cursor)
            .ok_or("missing ppm height")?
            .parse()
            .map_err(|_| "invalid ppm height".to_string())?;
        let max: usize = next_ppm_token(&bytes, &mut cursor)
            .ok_or("missing ppm max value")?
            .parse()
            .map_err(|_| "invalid ppm max value".to_string())?;
        if max != 255 {
            return Err("only 8-bit ppm files are supported".to_string());
        }
        let pixel_count = limits.validate_dimensions(width, height)?;
        if magic == "P3" {
            let mut pixels = Vec::with_capacity(pixel_count);
            for _ in 0..pixel_count {
                let r = parse_ppm_u8(&bytes, &mut cursor, "red")?;
                let g = parse_ppm_u8(&bytes, &mut cursor, "green")?;
                let b = parse_ppm_u8(&bytes, &mut cursor, "blue")?;
                pixels.push(Color::rgb(r, g, b));
            }
            return Ok(Self {
                width,
                height,
                pixels,
                alpha: Vec::new(),
            });
        }
        if cursor >= bytes.len() || !bytes[cursor].is_ascii_whitespace() {
            return Err("ppm binary header has no raster separator".to_string());
        }
        if bytes[cursor] == b'\r' && bytes.get(cursor + 1) == Some(&b'\n') {
            cursor += 2;
        } else {
            cursor += 1;
        }
        let color_bytes = pixel_count
            .checked_mul(3)
            .ok_or_else(|| "ppm byte dimensions overflow".to_string())?;
        if bytes.len().saturating_sub(cursor) < color_bytes {
            return Err("ppm data is truncated".to_string());
        }
        let mut pixels = Vec::with_capacity(pixel_count);
        for i in 0..pixel_count {
            let p = cursor + i * 3;
            pixels.push(Color::rgb(bytes[p], bytes[p + 1], bytes[p + 2]));
        }
        Ok(Self {
            width,
            height,
            pixels,
            alpha: Vec::new(),
        })
    }

    pub fn load_png(path: &str) -> Result<Self, String> {
        Self::load_png_with_limits(path, TextureLoadLimits::default())
    }

    pub fn load_png_with_limits(path: &str, limits: TextureLoadLimits) -> Result<Self, String> {
        let file = File::open(path).map_err(|err| err.to_string())?;
        limits.inspect_file(&file)?;
        let mut decoder = png::Decoder::new(BufReader::new(
            file.take(limits.max_source_bytes.saturating_add(1)),
        ));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|err| err.to_string())?;
        let header = reader.info();
        limits.validate_dimensions(header.width as usize, header.height as usize)?;
        let buffer_size = reader
            .output_buffer_size()
            .ok_or_else(|| "png output buffer is too large".to_string())?;
        let mut bytes = vec![0; buffer_size];
        let info = reader
            .next_frame(&mut bytes)
            .map_err(|err| err.to_string())?;
        let (pixels, alpha) = png_pixels_to_colors(&bytes[..info.buffer_size()], info.color_type)?;
        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            pixels,
            alpha,
        })
    }

    pub fn sample_nearest(&self, u: f32, v: f32) -> Color {
        self.nearest_index(u, v)
            .map_or(Color::WHITE, |index| self.pixels[index])
    }

    pub fn sample_linear(&self, u: f32, v: f32) -> Color {
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return Color::WHITE;
        }
        let u = u.rem_euclid(1.0) * self.width as f32 - 0.5;
        let v = v.rem_euclid(1.0) * self.height as f32 - 0.5;
        let x0 = u.floor() as isize;
        let y0 = v.floor() as isize;
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let c00 = self.pixel_wrapped(x0, y0);
        let c10 = self.pixel_wrapped(x0 + 1, y0);
        let c01 = self.pixel_wrapped(x0, y0 + 1);
        let c11 = self.pixel_wrapped(x0 + 1, y0 + 1);
        c00.mix(c10, tx).mix(c01.mix(c11, tx), ty)
    }

    pub fn has_alpha(&self) -> bool {
        self.alpha.len() == self.width * self.height && !self.alpha.is_empty()
    }

    pub fn sample_alpha_nearest(&self, u: f32, v: f32) -> u8 {
        if !self.has_alpha() {
            return 255;
        }
        self.nearest_index(u, v)
            .map_or(255, |index| self.alpha[index])
    }

    /// Samples both retained planes with one wrapped-coordinate calculation.
    /// The software rasterizer calls this for every nearest-filtered fragment,
    /// so avoiding duplicate floating-point remainder work is significant.
    #[inline]
    pub(crate) fn sample_nearest_with_alpha(&self, u: f32, v: f32) -> (Color, u8) {
        self.nearest_index(u, v)
            .map_or((Color::WHITE, 255), |index| {
                (
                    self.pixels[index],
                    self.alpha.get(index).copied().unwrap_or(255),
                )
            })
    }

    pub fn sample_alpha_linear(&self, u: f32, v: f32) -> u8 {
        if !self.has_alpha() || self.width == 0 || self.height == 0 {
            return 255;
        }
        let u = u.rem_euclid(1.0) * self.width as f32 - 0.5;
        let v = v.rem_euclid(1.0) * self.height as f32 - 0.5;
        let x0 = u.floor() as isize;
        let y0 = v.floor() as isize;
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let a00 = self.alpha_wrapped(x0, y0) as f32;
        let a10 = self.alpha_wrapped(x0 + 1, y0) as f32;
        let a01 = self.alpha_wrapped(x0, y0 + 1) as f32;
        let a11 = self.alpha_wrapped(x0 + 1, y0 + 1) as f32;
        let top = a00 + (a10 - a00) * tx;
        let bottom = a01 + (a11 - a01) * tx;
        (top + (bottom - top) * ty).clamp(0.0, 255.0) as u8
    }

    fn pixel_wrapped(&self, x: isize, y: isize) -> Color {
        let x = x.rem_euclid(self.width as isize) as usize;
        let y = y.rem_euclid(self.height as isize) as usize;
        self.pixels[y * self.width + x]
    }

    fn alpha_wrapped(&self, x: isize, y: isize) -> u8 {
        let x = x.rem_euclid(self.width as isize) as usize;
        let y = y.rem_euclid(self.height as isize) as usize;
        self.alpha[y * self.width + x]
    }

    #[inline]
    fn nearest_index(&self, u: f32, v: f32) -> Option<usize> {
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return None;
        }
        let u = wrap_unit(u);
        let v = wrap_unit(v);
        let x = (u * self.width as f32) as usize;
        let y = (v * self.height as f32) as usize;
        Some(y.min(self.height - 1) * self.width + x.min(self.width - 1))
    }

    pub fn solid(width: usize, height: usize, color: Color) -> Self {
        Self {
            width,
            height,
            pixels: vec![color; width * height],
            alpha: Vec::new(),
        }
    }

    pub fn with_alpha(
        width: usize,
        height: usize,
        pixels: Vec<Color>,
        alpha: Vec<u8>,
    ) -> Result<Self, String> {
        let expected = width
            .checked_mul(height)
            .ok_or_else(|| "texture dimensions overflow".to_string())?;
        if pixels.len() != expected || alpha.len() != expected {
            return Err("texture color and alpha planes must match its dimensions".to_string());
        }
        Ok(Self {
            width,
            height,
            pixels,
            alpha: if alpha.iter().all(|value| *value == 255) {
                Vec::new()
            } else {
                alpha
            },
        })
    }

    /// Builds a square unpremultiplied texture whose alpha fades radially from
    /// opaque at `inner_radius` to transparent at `outer_radius`. Radii are
    /// normalized so `1.0` reaches the midpoint of each texture edge.
    pub fn radial_alpha(size: usize, color: Color, inner_radius: f32, outer_radius: f32) -> Self {
        let size = size.max(1);
        let inner = inner_radius.max(0.0);
        let outer = outer_radius.max(inner + 0.0001);
        let mut alpha = Vec::with_capacity(size * size);
        for y in 0..size {
            for x in 0..size {
                let nx = ((x as f32 + 0.5) / size as f32 - 0.5) * 2.0;
                let ny = ((y as f32 + 0.5) / size as f32 - 0.5) * 2.0;
                let distance = (nx * nx + ny * ny).sqrt();
                let amount = 1.0 - smoothstep(inner, outer, distance);
                alpha.push((amount * 255.0).round() as u8);
            }
        }
        Self {
            width: size,
            height: size,
            pixels: vec![color; size * size],
            alpha,
        }
    }

    pub fn checkerboard(width: usize, height: usize, cell_size: usize, a: Color, b: Color) -> Self {
        let cell_size = cell_size.max(1);
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let even = ((x / cell_size) + (y / cell_size)).is_multiple_of(2);
                pixels.push(if even { a } else { b });
            }
        }
        Self {
            width,
            height,
            pixels,
            alpha: Vec::new(),
        }
    }
}

#[inline]
fn wrap_unit(value: f32) -> f32 {
    if !value.is_finite() || value.abs() >= 16_777_216.0 {
        return 0.0;
    }
    let fraction = value - value as i32 as f32;
    if fraction < 0.0 {
        fraction + 1.0
    } else {
        fraction
    }
}

/// Renderer-owned mip data derived from a texture on first trilinear use.
#[derive(Clone, Debug)]
pub(crate) struct TextureMipChain {
    levels: Vec<TextureMipLevel>,
}

/// Identifies how a texture's retained mip levels interpret alpha.
///
/// The mode is part of native and software cache identity because the same
/// source texture can legitimately be sampled as ordinary straight alpha in
/// one material and as an alpha-tested silhouette at different cutoffs in
/// others.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum TextureMipMode {
    Disabled,
    Standard,
    AlphaCoverage(u32),
}

impl TextureMipMode {
    pub(crate) fn for_filter(mipmapped: bool, alpha_cutoff: Option<f32>) -> Self {
        if !mipmapped {
            return Self::Disabled;
        }
        match alpha_cutoff.filter(|cutoff| cutoff.is_finite() && *cutoff > 0.0) {
            Some(cutoff) => Self::AlphaCoverage(cutoff.clamp(0.0, 1.0).to_bits()),
            None => Self::Standard,
        }
    }

    pub(crate) const fn mipmapped(self) -> bool {
        !matches!(self, Self::Disabled)
    }

    pub(crate) fn alpha_cutoff(self) -> Option<f32> {
        match self {
            Self::AlphaCoverage(bits) => Some(f32::from_bits(bits)),
            Self::Disabled | Self::Standard => None,
        }
    }
}

#[derive(Clone, Debug)]
struct TextureMipLevel {
    width: usize,
    height: usize,
    pixels: Vec<Color>,
    alpha: Vec<u8>,
}

impl TextureMipLevel {
    fn sample_linear(&self, u: f32, v: f32) -> Color {
        let u = u.rem_euclid(1.0) * self.width as f32 - 0.5;
        let v = v.rem_euclid(1.0) * self.height as f32 - 0.5;
        let x0 = u.floor() as isize;
        let y0 = v.floor() as isize;
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let index = |x: isize, y: isize| {
            y.rem_euclid(self.height as isize) as usize * self.width
                + x.rem_euclid(self.width as isize) as usize
        };
        let i00 = index(x0, y0);
        let i10 = index(x0 + 1, y0);
        let i01 = index(x0, y0 + 1);
        let i11 = index(x0 + 1, y0 + 1);
        self.pixels[i00]
            .mix(self.pixels[i10], tx)
            .mix(self.pixels[i01].mix(self.pixels[i11], tx), ty)
    }

    fn sample_alpha_linear(&self, u: f32, v: f32) -> u8 {
        if self.alpha.is_empty() {
            return 255;
        }
        let u = u.rem_euclid(1.0) * self.width as f32 - 0.5;
        let v = v.rem_euclid(1.0) * self.height as f32 - 0.5;
        let x0 = u.floor() as isize;
        let y0 = v.floor() as isize;
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let index = |x: isize, y: isize| {
            y.rem_euclid(self.height as isize) as usize * self.width
                + x.rem_euclid(self.width as isize) as usize
        };
        let sample = |x: isize, y: isize| f32::from(self.alpha[index(x, y)]);
        let top = sample(x0, y0) * (1.0 - tx) + sample(x0 + 1, y0) * tx;
        let bottom = sample(x0, y0 + 1) * (1.0 - tx) + sample(x0 + 1, y0 + 1) * tx;
        (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8
    }
}

impl TextureMipChain {
    pub(crate) fn build_with_mode(texture: &TextureAsset, mode: TextureMipMode) -> Option<Self> {
        let expected = texture.width.checked_mul(texture.height)?;
        if texture.width == 0
            || texture.height == 0
            || texture.pixels.len() != expected
            || (!texture.alpha.is_empty() && texture.alpha.len() != expected)
            || !mode.mipmapped()
        {
            return None;
        }
        let target_coverage = mode
            .alpha_cutoff()
            .filter(|_| texture.has_alpha())
            .map(|cutoff| alpha_test_coverage(&texture.alpha, 1, 0, cutoff));
        let mut levels = Vec::new();
        let mut area_level = downsample_mip_level(
            texture.width,
            texture.height,
            &texture.pixels,
            &texture.alpha,
        );
        loop {
            let complete = area_level.width == 1 && area_level.height == 1;
            // Retain cutoff coverage in the sampled representation without
            // feeding the correction into the next box reduction. Recursive
            // correction compounds alpha loss and produces contour bands in
            // soft, low-cutoff foliage.
            let mut retained_level = area_level.clone();
            if let (Some(cutoff), Some(coverage)) = (mode.alpha_cutoff(), target_coverage) {
                preserve_alpha_test_coverage(&mut retained_level.alpha, 1, 0, cutoff, coverage);
            }
            levels.push(retained_level);
            if complete {
                break;
            }
            area_level = downsample_mip_level(
                area_level.width,
                area_level.height,
                &area_level.pixels,
                &area_level.alpha,
            );
        }
        Some(Self { levels })
    }

    pub(crate) fn sample_with_alpha(
        &self,
        texture: &TextureAsset,
        u: f32,
        v: f32,
        lod: f32,
    ) -> (Color, u8) {
        let last = self.levels.len();
        let lod = lod.clamp(0.0, last as f32);
        let low = lod.floor() as usize;
        let high = (low + 1).min(last);
        let amount = lod - low as f32;
        let sample = |level: usize| {
            if level == 0 {
                (
                    texture.sample_linear(u, v),
                    texture.sample_alpha_linear(u, v),
                )
            } else {
                let level = &self.levels[level - 1];
                (level.sample_linear(u, v), level.sample_alpha_linear(u, v))
            }
        };
        let (low_color, low_alpha) = sample(low);
        if low == high {
            return (low_color, low_alpha);
        }
        let (high_color, high_alpha) = sample(high);
        let alpha = (f32::from(low_alpha) * (1.0 - amount) + f32::from(high_alpha) * amount)
            .round()
            .clamp(0.0, 255.0) as u8;
        (low_color.mix(high_color, amount), alpha)
    }
}

fn downsample_mip_level(
    source_width: usize,
    source_height: usize,
    colors: &[Color],
    alpha: &[u8],
) -> TextureMipLevel {
    let width = source_width.div_ceil(2).max(1);
    let height = source_height.div_ceil(2).max(1);
    let mut pixels = Vec::with_capacity(width * height);
    let mut downsampled_alpha = (!alpha.is_empty()).then(|| Vec::with_capacity(width * height));
    for y in 0..height {
        for x in 0..width {
            let mut linear = [0.0; 3];
            let mut alpha_sum = 0.0;
            let mut color_weight = 0.0;
            let mut samples = 0_u32;
            for source_y in y * 2..(y * 2 + 2).min(source_height) {
                for source_x in x * 2..(x * 2 + 2).min(source_width) {
                    let index = source_y * source_width + source_x;
                    let color = colors[index];
                    let opacity = alpha
                        .get(index)
                        .map_or(1.0, |value| f32::from(*value) / 255.0);
                    alpha_sum += opacity;
                    color_weight += opacity;
                    linear[0] += srgb_to_linear(color.r()) * opacity;
                    linear[1] += srgb_to_linear(color.g()) * opacity;
                    linear[2] += srgb_to_linear(color.b()) * opacity;
                    samples += 1;
                }
            }
            let inverse_color_weight = 1.0 / color_weight.max(f32::EPSILON);
            pixels.push(Color::rgb(
                linear_to_srgb(linear[0] * inverse_color_weight),
                linear_to_srgb(linear[1] * inverse_color_weight),
                linear_to_srgb(linear[2] * inverse_color_weight),
            ));
            if let Some(alpha) = downsampled_alpha.as_mut() {
                alpha.push(((alpha_sum / samples as f32) * 255.0).round() as u8);
            }
        }
    }
    TextureMipLevel {
        width,
        height,
        pixels,
        alpha: downsampled_alpha.unwrap_or_default(),
    }
}

pub(crate) fn alpha_test_coverage(
    samples: &[u8],
    stride: usize,
    offset: usize,
    cutoff: f32,
) -> f32 {
    let count = alpha_sample_count(samples, stride, offset);
    if count == 0 {
        return 0.0;
    }
    let threshold = alpha_test_threshold(cutoff);
    let passing = samples
        .iter()
        .skip(offset)
        .step_by(stride)
        .filter(|alpha| **alpha >= threshold)
        .count();
    passing as f32 / count as f32
}

pub(crate) fn preserve_alpha_test_coverage(
    samples: &mut [u8],
    stride: usize,
    offset: usize,
    cutoff: f32,
    target_coverage: f32,
) {
    let count = alpha_sample_count(samples, stride, offset);
    if count == 0 {
        return;
    }
    let threshold = alpha_test_threshold(cutoff);
    let desired = (target_coverage.clamp(0.0, 1.0) * count as f32).round() as usize;
    let current = samples
        .iter()
        .skip(offset)
        .step_by(stride)
        .filter(|alpha| **alpha >= threshold)
        .count();
    if current == desired {
        return;
    }

    if current > desired {
        // Reducing coverage with a multiplier pushes every surviving texel
        // down against a low cutoff and turns distant foliage into contour
        // bands. An additive reduction keeps opaque leaf clusters materially
        // stronger than their feathered edges while retaining monotonic
        // cutoff coverage.
        let passing_at = |shift: i16| {
            samples
                .iter()
                .skip(offset)
                .step_by(stride)
                .filter(|alpha| shifted_alpha(**alpha, shift) >= threshold)
                .count()
        };
        let mut low = -255_i16;
        let mut high = 0_i16;
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            if passing_at(middle) >= desired {
                high = middle;
            } else {
                low = middle;
            }
        }
        let low_error = passing_at(low).abs_diff(desired);
        let high_error = passing_at(high).abs_diff(desired);
        let mut shift = if high_error <= low_error { high } else { low };
        if passing_at(shift) == desired {
            // Coverage counts are plateaus. Prefer the least destructive
            // point on the matching plateau so retained leaf interiors stay
            // well above the cutoff instead of every edge hugging it.
            let mut plateau_low = shift;
            let mut plateau_high = 0_i16;
            while plateau_low + 1 < plateau_high {
                let middle = plateau_low + (plateau_high - plateau_low) / 2;
                if passing_at(middle) <= desired {
                    plateau_low = middle;
                } else {
                    plateau_high = middle;
                }
            }
            shift = plateau_low;
        }
        let original_alpha: u64 = samples
            .iter()
            .skip(offset)
            .step_by(stride)
            .map(|alpha| u64::from(*alpha))
            .sum();
        let shifted_alpha_sum: u64 = samples
            .iter()
            .skip(offset)
            .step_by(stride)
            .map(|alpha| u64::from(shifted_alpha(*alpha, shift)))
            .sum();
        if original_alpha > 0 && shifted_alpha_sum * 100 < original_alpha * 72 {
            // A fixed low cutoff can make exact discrete coverage require
            // throwing away most integrated opacity in coarse foliage mips.
            // Retain the area-filtered alpha in that case: it is the stable
            // representation of subpixel leaf gaps and avoids converting a
            // soft canopy into horizontal alpha-test bands.
            return;
        }
        for alpha in samples.iter_mut().skip(offset).step_by(stride) {
            *alpha = shifted_alpha(*alpha, shift);
        }
        return;
    }

    // Expanding coverage retains exact zeroes by scaling nonzero feather
    // samples instead of adding opacity into the transparent matte border.
    let passing_at = |scale: f32| {
        samples
            .iter()
            .skip(offset)
            .step_by(stride)
            .filter(|alpha| scaled_alpha(**alpha, scale) >= threshold)
            .count()
    };
    let mut low = 1.0_f32;
    let mut high = 1.0_f32;
    while passing_at(high) < desired && high < 256.0 {
        high *= 2.0;
    }
    for _ in 0..24 {
        let middle = (low + high) * 0.5;
        if passing_at(middle) >= desired {
            high = middle;
        } else {
            low = middle;
        }
    }
    let low_count = passing_at(low);
    let high_count = passing_at(high);
    let low_error = low_count.abs_diff(desired);
    let high_error = high_count.abs_diff(desired);
    let scale = if high_error <= low_error { high } else { low };
    for alpha in samples.iter_mut().skip(offset).step_by(stride) {
        *alpha = scaled_alpha(*alpha, scale);
    }
}

fn alpha_sample_count(samples: &[u8], stride: usize, offset: usize) -> usize {
    if stride == 0 || offset >= samples.len() {
        0
    } else {
        (samples.len() - 1 - offset) / stride + 1
    }
}

fn alpha_test_threshold(cutoff: f32) -> u8 {
    (cutoff.clamp(0.0, 1.0) * 255.0).ceil().clamp(1.0, 255.0) as u8
}

fn scaled_alpha(alpha: u8, scale: f32) -> u8 {
    (f32::from(alpha) * scale).round().clamp(0.0, 255.0) as u8
}

fn shifted_alpha(alpha: u8, shift: i16) -> u8 {
    (i16::from(alpha) + shift).clamp(0, 255) as u8
}

fn srgb_to_linear(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

fn png_pixels_to_colors(
    bytes: &[u8],
    color_type: png::ColorType,
) -> Result<(Vec<Color>, Vec<u8>), String> {
    let channels = color_type.samples();
    if channels == 0 || !bytes.len().is_multiple_of(channels) {
        return Err("png data has an invalid channel count".to_string());
    }
    let mut pixels = Vec::with_capacity(bytes.len() / channels);
    let mut alpha = Vec::with_capacity(bytes.len() / channels);
    for pixel in bytes.chunks_exact(channels) {
        let (color, opacity) = match color_type {
            png::ColorType::Grayscale => (Color::rgb(pixel[0], pixel[0], pixel[0]), 255),
            png::ColorType::GrayscaleAlpha => (Color::rgb(pixel[0], pixel[0], pixel[0]), pixel[1]),
            png::ColorType::Rgb => (Color::rgb(pixel[0], pixel[1], pixel[2]), 255),
            png::ColorType::Rgba => (Color::rgb(pixel[0], pixel[1], pixel[2]), pixel[3]),
            png::ColorType::Indexed => {
                return Err("indexed png data was not expanded".to_string());
            }
        };
        pixels.push(color);
        alpha.push(opacity);
    }
    if alpha.iter().all(|value| *value == 255) {
        alpha.clear();
    }
    Ok((pixels, alpha))
}

fn next_ppm_token(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    loop {
        while *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
            *cursor += 1;
        }
        if *cursor < bytes.len() && bytes[*cursor] == b'#' {
            while *cursor < bytes.len() && bytes[*cursor] != b'\n' {
                *cursor += 1;
            }
            continue;
        }
        break;
    }
    let start = *cursor;
    while *cursor < bytes.len() && !bytes[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
    (start < *cursor).then(|| String::from_utf8_lossy(&bytes[start..*cursor]).into_owned())
}

fn parse_ppm_u8(bytes: &[u8], cursor: &mut usize, channel: &str) -> Result<u8, String> {
    let value: u16 = next_ppm_token(bytes, cursor)
        .ok_or_else(|| format!("missing ppm {channel} channel"))?
        .parse()
        .map_err(|_| format!("invalid ppm {channel} channel"))?;
    if value > 255 {
        return Err(format!("ppm {channel} channel is outside 0..255"));
    }
    Ok(value as u8)
}

fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    let amount = ((value - start) / (end - start).max(0.0001)).clamp(0.0, 1.0);
    amount * amount * (3.0 - 2.0 * amount)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        TextureAsset, TextureLoadLimits, TextureMipChain, TextureMipMode, alpha_test_coverage,
        downsample_mip_level, preserve_alpha_test_coverage,
    };
    use crate::Color;

    fn test_asset_path(name: &str) -> PathBuf {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("assets");
        std::fs::create_dir_all(&directory).unwrap();
        let path = std::path::Path::new(name);
        let stem = path.file_stem().and_then(|value| value.to_str()).unwrap();
        let extension = path.extension().and_then(|value| value.to_str()).unwrap();
        directory.join(format!("{stem}-{}.{extension}", std::process::id()))
    }

    #[test]
    fn checkerboard_alternates_cells() {
        let texture = TextureAsset::checkerboard(4, 2, 1, Color::BLACK, Color::WHITE);

        assert_eq!(texture.pixels[0], Color::BLACK);
        assert_eq!(texture.pixels[1], Color::WHITE);
    }

    #[test]
    fn nearest_sampling_wraps_once_for_color_and_alpha() {
        let texture = TextureAsset::with_alpha(
            2,
            2,
            vec![
                Color::rgb(1, 0, 0),
                Color::rgb(2, 0, 0),
                Color::rgb(3, 0, 0),
                Color::rgb(4, 0, 0),
            ],
            vec![10, 20, 30, 40],
        )
        .unwrap();

        assert_eq!(
            texture.sample_nearest_with_alpha(-0.25, 1.25),
            (Color::rgb(2, 0, 0), 20)
        );
        assert_eq!(texture.sample_nearest(-0.25, 1.25), Color::rgb(2, 0, 0));
        assert_eq!(texture.sample_alpha_nearest(-0.25, 1.25), 20);
    }

    #[test]
    fn linear_sample_blends_neighbors() {
        let texture = TextureAsset {
            width: 2,
            height: 1,
            pixels: vec![Color::BLACK, Color::WHITE],
            alpha: Vec::new(),
        };

        let sample = texture.sample_linear(0.5, 0.5);

        assert!(sample.r() > 100 && sample.r() < 200);
    }

    #[test]
    fn mip_chain_builds_gamma_correct_color_levels() {
        let texture = TextureAsset {
            width: 4,
            height: 4,
            pixels: (0..16)
                .map(|index| {
                    if (index + index / 4) & 1 == 0 {
                        Color::BLACK
                    } else {
                        Color::WHITE
                    }
                })
                .collect(),
            alpha: Vec::new(),
        };

        let chain = TextureMipChain::build_with_mode(&texture, TextureMipMode::Standard).unwrap();
        assert_eq!(chain.levels.len(), 2);
        assert_eq!(
            chain
                .levels
                .iter()
                .map(|level| (level.width, level.height))
                .collect::<Vec<_>>(),
            [(2, 2), (1, 1)]
        );
        let color = chain.sample_with_alpha(&texture, 0.37, 0.61, 2.0).0;
        assert!((186..=189).contains(&color.r()));
    }

    #[test]
    fn mip_chain_preserves_non_power_of_two_edge_texels() {
        let texture = TextureAsset {
            width: 3,
            height: 1,
            pixels: vec![Color::BLACK, Color::BLACK, Color::WHITE],
            alpha: Vec::new(),
        };

        let chain = TextureMipChain::build_with_mode(&texture, TextureMipMode::Standard).unwrap();
        assert_eq!(chain.levels[0].width, 2);
        let color = chain.levels[0].sample_linear(0.75, 0.5);
        assert_eq!(color.r(), 255);
    }

    #[test]
    fn software_cutout_mips_preserve_alpha_test_coverage() {
        let texture = TextureAsset::with_alpha(
            4,
            4,
            vec![Color::rgb(64, 128, 32); 16],
            vec![
                255, 0, 255, 0, 127, 127, 100, 100, 255, 0, 255, 0, 50, 50, 0, 0,
            ],
        )
        .unwrap();
        let standard = TextureMipChain::build_with_mode(&texture, TextureMipMode::Standard)
            .expect("straight-alpha mip chain");
        let covered = TextureMipChain::build_with_mode(
            &texture,
            TextureMipMode::AlphaCoverage(0.5_f32.to_bits()),
        )
        .expect("cutout mip chain");

        assert_eq!(standard.levels[0].alpha, [127, 114, 89, 64]);
        assert_eq!(
            standard.levels[0]
                .alpha
                .iter()
                .filter(|alpha| **alpha >= 128)
                .count(),
            0
        );
        assert_eq!(
            covered.levels[0]
                .alpha
                .iter()
                .filter(|alpha| **alpha >= 128)
                .count(),
            1
        );
    }

    #[test]
    fn software_cutoff_correction_does_not_compound_into_deeper_reductions() {
        let colors = vec![Color::rgb(64, 128, 32); 64];
        let alpha = (0..8)
            .flat_map(|y| (0..8).map(move |x| ((x * 41 + y * 67 + x * y * 13) % 256) as u8))
            .collect::<Vec<_>>();
        let texture = TextureAsset::with_alpha(8, 8, colors, alpha).unwrap();
        let cutoff = 0.35_f32;
        let target_coverage = alpha_test_coverage(&texture.alpha, 1, 0, cutoff);
        let first_area = downsample_mip_level(8, 8, &texture.pixels, &texture.alpha);
        let mut expected_second = downsample_mip_level(
            first_area.width,
            first_area.height,
            &first_area.pixels,
            &first_area.alpha,
        );
        preserve_alpha_test_coverage(&mut expected_second.alpha, 1, 0, cutoff, target_coverage);

        let chain = TextureMipChain::build_with_mode(
            &texture,
            TextureMipMode::AlphaCoverage(cutoff.to_bits()),
        )
        .unwrap();
        assert_eq!(chain.levels[1].alpha, expected_second.alpha);
    }

    #[test]
    fn low_cutoff_coverage_remap_retains_deep_mip_contrast() {
        let cutoff = 0.08;
        let mut already_representative = [132];
        preserve_alpha_test_coverage(&mut already_representative, 1, 0, cutoff, 0.52);
        assert_eq!(
            already_representative,
            [132],
            "a quantized deep mip that already represents coverage must not be squeezed to cutoff"
        );

        let mut reduced = [160, 130, 100, 80];
        preserve_alpha_test_coverage(&mut reduced, 1, 0, cutoff, 0.5);
        assert_eq!(
            reduced,
            [160, 130, 100, 80],
            "a destructive low-cutoff remap should retain area-filtered alpha instead of banding"
        );
    }

    #[test]
    fn png_loader_decodes_rgba_pixels() {
        let path = test_asset_path("lantern-texture-test.png");
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(file, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 255, 0, 255, 0, 128])
            .unwrap();
        writer.finish().unwrap();

        let texture = TextureAsset::load(&path.to_string_lossy()).unwrap();

        assert_eq!(texture.width, 2);
        assert_eq!(texture.height, 1);
        assert_eq!(texture.pixels[0], Color::rgb(255, 0, 0));
        assert_eq!(texture.pixels[1], Color::rgb(0, 255, 0));
        assert_eq!(texture.sample_alpha_nearest(0.0, 0.0), 255);
        assert_eq!(texture.sample_alpha_nearest(0.75, 0.0), 128);
        assert!(texture.has_alpha());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn ascii_ppm_loader_decodes_pixels() {
        let path = test_asset_path("lantern-texture-test-ascii.ppm");
        std::fs::write(&path, "P3\n2 1\n255\n255 0 0\n0 255 0\n").unwrap();

        let texture = TextureAsset::load(&path.to_string_lossy()).unwrap();

        assert_eq!(texture.width, 2);
        assert_eq!(texture.height, 1);
        assert_eq!(texture.pixels[0], Color::rgb(255, 0, 0));
        assert_eq!(texture.pixels[1], Color::rgb(0, 255, 0));
        assert!(!texture.has_alpha());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn binary_ppm_keeps_whitespace_valued_first_pixel_bytes() {
        let path = test_asset_path("lantern-texture-test-binary.ppm");
        let mut source = b"P6\n1 1\n255\n".to_vec();
        source.extend_from_slice(&[10, 32, 9]);
        std::fs::write(&path, source).unwrap();

        let texture = TextureAsset::load(&path.to_string_lossy()).unwrap();

        assert_eq!(texture.pixels, [Color::rgb(10, 32, 9)]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn texture_limits_reject_dimensions_and_source_size_before_pixel_allocation() {
        let ppm = test_asset_path("lantern-texture-limit.ppm");
        std::fs::write(&ppm, "P3\n100 100\n255\n0 0 0\n").unwrap();
        let dimensions = match TextureAsset::load_with_limits(
            &ppm.to_string_lossy(),
            TextureLoadLimits {
                max_source_bytes: 1024,
                max_edge: 128,
                max_pixels: 64,
            },
        ) {
            Ok(_) => panic!("oversized dimensions entered allocation"),
            Err(error) => error,
        };
        assert!(dimensions.contains("100x100"));

        let source = match TextureAsset::load_with_limits(
            &ppm.to_string_lossy(),
            TextureLoadLimits {
                max_source_bytes: 8,
                max_edge: 128,
                max_pixels: 16_384,
            },
        ) {
            Ok(_) => panic!("oversized source was read"),
            Err(error) => error,
        };
        assert!(source.contains("byte limit"));
        std::fs::remove_file(ppm).unwrap();
    }

    #[test]
    fn linear_alpha_sampling_blends_neighbors() {
        let texture = TextureAsset::with_alpha(2, 1, vec![Color::WHITE; 2], vec![0, 255]).unwrap();

        let alpha = texture.sample_alpha_linear(0.5, 0.5);

        assert!(alpha > 100 && alpha < 155);
    }

    #[test]
    fn radial_alpha_has_soft_opaque_center_and_transparent_corners() {
        let texture = TextureAsset::radial_alpha(17, Color::WHITE, 0.2, 1.0);

        assert_eq!(texture.sample_alpha_nearest(0.5, 0.5), 255);
        assert_eq!(texture.sample_alpha_nearest(0.0, 0.0), 0);
        let feather = texture.sample_alpha_nearest(0.75, 0.5);
        assert!(feather > 0 && feather < 255);
    }
}
