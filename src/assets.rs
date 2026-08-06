use crate::Color;

#[derive(Clone)]
pub struct TextureAsset {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Color>,
}

impl TextureAsset {
    pub fn load_ppm(path: &str) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
        let mut cursor = 0;
        let magic = next_ppm_token(&bytes, &mut cursor).ok_or("missing ppm magic")?;
        if magic != "P6" {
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

    fn pixel_wrapped(&self, x: isize, y: isize) -> Color {
        let x = x.rem_euclid(self.width as isize) as usize;
        let y = y.rem_euclid(self.height as isize) as usize;
        self.pixels[y * self.width + x]
    }

    pub fn solid(width: usize, height: usize, color: Color) -> Self {
        Self {
            width,
            height,
            pixels: vec![color; width * height],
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
        }
    }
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

#[cfg(test)]
mod tests {
    use super::TextureAsset;
    use crate::Color;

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
        };

        let sample = texture.sample_linear(0.5, 0.5);

        assert!(sample.r() > 100 && sample.r() < 200);
    }
}
