use std::fs::File;
use std::io::Write;

use crate::Color;

pub struct Frame {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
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
        let threshold = threshold.clamp(0.0, 1.0);
        let intensity = intensity.max(0.0);
        if intensity <= 0.0 || self.width == 0 || self.height == 0 {
            return;
        }
        let source = self.pixels.clone();
        for y in 0..self.height {
            for x in 0..self.width {
                let mut acc_r = 0.0;
                let mut acc_g = 0.0;
                let mut acc_b = 0.0;
                let mut weight_sum = 0.0;
                for oy in -2..=2 {
                    let sy = y as i32 + oy;
                    if sy < 0 || sy >= self.height as i32 {
                        continue;
                    }
                    for ox in -2..=2 {
                        let sx = x as i32 + ox;
                        if sx < 0 || sx >= self.width as i32 {
                            continue;
                        }
                        let weight = match ox.abs().max(oy.abs()) {
                            0 => 0.45,
                            1 => 0.22,
                            _ => 0.08,
                        };
                        let pixel = source[sy as usize * self.width + sx as usize];
                        let r = ((pixel >> 16) & 0xff) as f32;
                        let g = ((pixel >> 8) & 0xff) as f32;
                        let b = (pixel & 0xff) as f32;
                        let luma = (r * 0.2126 + g * 0.7152 + b * 0.0722) / 255.0;
                        if luma < threshold {
                            continue;
                        }
                        let excess =
                            ((luma - threshold) / (1.0 - threshold).max(0.001)).clamp(0.0, 1.0);
                        acc_r += r * weight * excess;
                        acc_g += g * weight * excess;
                        acc_b += b * weight * excess;
                        weight_sum += weight;
                    }
                }
                if weight_sum <= 0.0 {
                    continue;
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

    /// Applies a compact filmic grade suitable for the low-resolution renderer.
    /// Contrast and saturation are centered around 1.0; tint strength is 0..=1.
    pub fn color_grade(&mut self, contrast: f32, saturation: f32, tint: Color, tint_strength: f32) {
        let contrast = contrast.max(0.0);
        let saturation = saturation.max(0.0);
        let tint_strength = tint_strength.clamp(0.0, 1.0);
        let tr = tint.r() as f32;
        let tg = tint.g() as f32;
        let tb = tint.b() as f32;
        for pixel in &mut self.pixels {
            let mut r = ((*pixel >> 16) & 0xff) as f32;
            let mut g = ((*pixel >> 8) & 0xff) as f32;
            let mut b = (*pixel & 0xff) as f32;
            let luma = r * 0.2126 + g * 0.7152 + b * 0.0722;
            r = luma + (r - luma) * saturation;
            g = luma + (g - luma) * saturation;
            b = luma + (b - luma) * saturation;
            r = (r - 128.0) * contrast + 128.0;
            g = (g - 128.0) * contrast + 128.0;
            b = (b - 128.0) * contrast + 128.0;
            r += (tr - r) * tint_strength;
            g += (tg - g) * tint_strength;
            b += (tb - b) * tint_strength;
            *pixel = 0xff00_0000
                | ((r.clamp(0.0, 255.0) as u32) << 16)
                | ((g.clamp(0.0, 255.0) as u32) << 8)
                | (b.clamp(0.0, 255.0) as u32);
        }
    }

    pub fn blit_argb(&mut self, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) {
        if pixels.len() < width * height {
            return;
        }
        for sy in 0..height as i32 {
            let dy = y + sy;
            if dy < 0 || dy >= self.height as i32 {
                continue;
            }
            for sx in 0..width as i32 {
                let dx = x + sx;
                if dx < 0 || dx >= self.width as i32 {
                    continue;
                }
                self.pixels[dy as usize * self.width + dx as usize] =
                    pixels[sy as usize * width + sx as usize];
            }
        }
    }

    pub fn blit_argb_alpha(&mut self, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) {
        if pixels.len() < width * height {
            return;
        }
        for sy in 0..height as i32 {
            let dy = y + sy;
            if dy < 0 || dy >= self.height as i32 {
                continue;
            }
            for sx in 0..width as i32 {
                let dx = x + sx;
                if dx < 0 || dx >= self.width as i32 {
                    continue;
                }
                let src = pixels[sy as usize * width + sx as usize];
                let alpha = ((src >> 24) & 0xff) as f32 / 255.0;
                if alpha <= 0.0 {
                    continue;
                }
                let dst_index = dy as usize * self.width + dx as usize;
                let dst = self.pixels[dst_index];
                let sr = ((src >> 16) & 0xff) as f32;
                let sg = ((src >> 8) & 0xff) as f32;
                let sb = (src & 0xff) as f32;
                let dr = ((dst >> 16) & 0xff) as f32;
                let dg = ((dst >> 8) & 0xff) as f32;
                let db = (dst & 0xff) as f32;
                let r = (dr + (sr - dr) * alpha).clamp(0.0, 255.0) as u32;
                let g = (dg + (sg - dg) * alpha).clamp(0.0, 255.0) as u32;
                let b = (db + (sb - db) * alpha).clamp(0.0, 255.0) as u32;
                self.pixels[dst_index] = 0xff00_0000 | (r << 16) | (g << 8) | b;
            }
        }
    }

    pub fn set(&mut self, x: i32, y: i32, color: Color) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            self.pixels[y as usize * self.width + x as usize] = color.argb();
        }
    }

    pub fn set_argb(&mut self, x: i32, y: i32, argb: u32) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            self.pixels[y as usize * self.width + x as usize] = argb;
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32);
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
}

fn grain_noise(seed: u32, index: u32) -> u8 {
    let mut v = seed ^ index.wrapping_mul(0x9e37_79b9);
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    (v >> 24) as u8
}

#[cfg(test)]
mod tests {
    use super::Frame;
    use crate::Color;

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
    fn color_grade_preserves_black_and_applies_tint() {
        let mut frame = Frame::new(2, 1);
        frame.set(0, 0, Color::BLACK);
        frame.set(1, 0, Color::rgb(180, 100, 60));

        frame.color_grade(1.0, 0.7, Color::rgb(90, 110, 130), 0.25);

        assert_eq!(frame.pixels()[0], Color::BLACK.argb());
        let graded = frame.pixels()[1];
        assert_ne!(graded, Color::rgb(180, 100, 60).argb());
        assert!((graded & 0xff) > ((graded >> 16) & 0xff));
    }
}
