use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::Color;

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
        match Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png") => Self::load_png(path),
            Some("ppm") => Self::load_ppm(path),
            Some(extension) => Err(format!("unsupported texture format '.{extension}'")),
            None => Err("texture path has no extension".to_string()),
        }
    }

    pub fn load_ppm(path: &str) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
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
        if magic == "P3" {
            let mut pixels = Vec::with_capacity(width * height);
            for _ in 0..width * height {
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
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if bytes.len().saturating_sub(cursor) < width * height * 3 {
            return Err("ppm data is truncated".to_string());
        }
        let mut pixels = Vec::with_capacity(width * height);
        for i in 0..width * height {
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
        let file = File::open(path).map_err(|err| err.to_string())?;
        let mut decoder = png::Decoder::new(BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|err| err.to_string())?;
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
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return Color::WHITE;
        }
        let u = u.rem_euclid(1.0);
        let v = v.rem_euclid(1.0);
        let x = (u * self.width as f32) as usize % self.width;
        let y = (v * self.height as f32) as usize % self.height;
        self.pixels[y * self.width + x]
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
        if !self.has_alpha() || self.width == 0 || self.height == 0 {
            return 255;
        }
        let u = u.rem_euclid(1.0);
        let v = v.rem_euclid(1.0);
        let x = (u * self.width as f32) as usize % self.width;
        let y = (v * self.height as f32) as usize % self.height;
        self.alpha[y * self.width + x]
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
                let even = ((x / cell_size) + (y / cell_size)) % 2 == 0;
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

/// Renderer-owned mip data derived from a texture on first trilinear use.
#[derive(Clone, Debug)]
pub(crate) struct TextureMipChain {
    levels: Vec<TextureMipLevel>,
}

#[derive(Clone, Debug)]
struct TextureMipLevel {
    width: usize,
    height: usize,
    pixels: Vec<Color>,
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
}

impl TextureMipChain {
    pub(crate) fn build(texture: &TextureAsset) -> Option<Self> {
        let expected = texture.width.checked_mul(texture.height)?;
        if texture.width == 0 || texture.height == 0 || texture.pixels.len() != expected {
            return None;
        }
        let mut levels = Vec::new();
        let mut level = downsample_mip_level(texture.width, texture.height, &texture.pixels);
        loop {
            let complete = level.width == 1 && level.height == 1;
            levels.push(level);
            if complete {
                break;
            }
            let source = levels.last().expect("mip chain is never empty");
            level = downsample_mip_level(source.width, source.height, &source.pixels);
        }
        Some(Self { levels })
    }

    pub(crate) fn sample(&self, texture: &TextureAsset, u: f32, v: f32, lod: f32) -> Color {
        let last = self.levels.len();
        let lod = lod.clamp(0.0, last as f32);
        let low = lod.floor() as usize;
        let high = (low + 1).min(last);
        let amount = lod - low as f32;
        let sample = |level: usize| {
            if level == 0 {
                texture.sample_linear(u, v)
            } else {
                self.levels[level - 1].sample_linear(u, v)
            }
        };
        let low_color = sample(low);
        if low == high {
            return low_color;
        }
        low_color.mix(sample(high), amount)
    }
}

fn downsample_mip_level(
    source_width: usize,
    source_height: usize,
    colors: &[Color],
) -> TextureMipLevel {
    let width = source_width.div_ceil(2).max(1);
    let height = source_height.div_ceil(2).max(1);
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut linear = [0.0; 3];
            let mut samples = 0_u32;
            for source_y in y * 2..(y * 2 + 2).min(source_height) {
                for source_x in x * 2..(x * 2 + 2).min(source_width) {
                    let index = source_y * source_width + source_x;
                    let color = colors[index];
                    linear[0] += srgb_to_linear(color.r());
                    linear[1] += srgb_to_linear(color.g());
                    linear[2] += srgb_to_linear(color.b());
                    samples += 1;
                }
            }
            let inverse_samples = 1.0 / samples as f32;
            pixels.push(Color::rgb(
                linear_to_srgb(linear[0] * inverse_samples),
                linear_to_srgb(linear[1] * inverse_samples),
                linear_to_srgb(linear[2] * inverse_samples),
            ));
        }
    }
    TextureMipLevel {
        width,
        height,
        pixels,
    }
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
    if channels == 0 || bytes.len() % channels != 0 {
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

    use super::{TextureAsset, TextureMipChain};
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

        let chain = TextureMipChain::build(&texture).unwrap();
        assert_eq!(chain.levels.len(), 2);
        assert_eq!(
            chain
                .levels
                .iter()
                .map(|level| (level.width, level.height))
                .collect::<Vec<_>>(),
            [(2, 2), (1, 1)]
        );
        let color = chain.sample(&texture, 0.37, 0.61, 2.0);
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

        let chain = TextureMipChain::build(&texture).unwrap();
        assert_eq!(chain.levels[0].width, 2);
        let color = chain.levels[0].sample_linear(0.75, 0.5);
        assert_eq!(color.r(), 255);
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
