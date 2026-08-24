use std::path::{Path, PathBuf};

use crate::Frame;

/// One fully rendered frame copied into owned, tightly packed RGBA8 pixels.
///
/// Native GPU captures use the drawable pixel dimensions reported by the
/// swapchain, which can differ from the logical [`Frame`] dimensions on a
/// high-DPI display. Pixels are ordered from the top-left, one row at a time,
/// with four bytes per pixel in red, green, blue, alpha order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameCapture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl FrameCapture {
    /// Builds a capture from tightly packed RGBA8 pixels.
    pub fn from_rgba(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, String> {
        let expected = capture_byte_len(width, height)?;
        if rgba.len() != expected {
            return Err(format!(
                "frame capture expected {expected} RGBA bytes for {width}x{height}, got {}",
                rgba.len()
            ));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Copies a software frame into the same owned RGBA8 representation used
    /// by native GPU readback.
    pub fn from_frame(frame: &Frame) -> Self {
        let mut rgba = Vec::with_capacity(frame.pixels().len() * 4);
        for pixel in frame.pixels().iter().copied() {
            rgba.extend_from_slice(&[
                ((pixel >> 16) & 0xff) as u8,
                ((pixel >> 8) & 0xff) as u8,
                (pixel & 0xff) as u8,
                ((pixel >> 24) & 0xff) as u8,
            ]);
        }
        Self {
            width: frame.width(),
            height: frame.height(),
            rgba,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// Writes the RGB channels as a binary PPM image. Alpha remains available
    /// through [`Self::rgba`] but is not part of the PPM file format.
    pub fn write_ppm(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let mut bytes = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        bytes.reserve(self.width.saturating_mul(self.height).saturating_mul(3));
        for pixel in self.rgba.as_chunks::<4>().0 {
            bytes.extend_from_slice(&pixel[..3]);
        }
        std::fs::write(path, bytes)
    }

    pub(crate) fn from_strided_rgba(
        width: usize,
        height: usize,
        row_pitch: usize,
        bytes: &[u8],
    ) -> Result<Self, String> {
        Self::from_strided(width, height, row_pitch, bytes, false)
    }

    pub(crate) fn from_strided_bgra(
        width: usize,
        height: usize,
        row_pitch: usize,
        bytes: &[u8],
    ) -> Result<Self, String> {
        Self::from_strided(width, height, row_pitch, bytes, true)
    }

    fn from_strided(
        width: usize,
        height: usize,
        row_pitch: usize,
        bytes: &[u8],
        swap_red_blue: bool,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Self::from_rgba(width, height, Vec::new());
        }
        let packed_pitch = width
            .checked_mul(4)
            .ok_or_else(|| "frame capture row pitch overflowed host limits".to_string())?;
        if row_pitch < packed_pitch {
            return Err(format!(
                "frame capture row pitch {row_pitch} is smaller than {packed_pitch} bytes"
            ));
        }
        let required = row_pitch
            .checked_mul(height)
            .ok_or_else(|| "frame capture transfer size overflowed host limits".to_string())?;
        if bytes.len() < required {
            return Err(format!(
                "frame capture transfer contains {} bytes, expected at least {required}",
                bytes.len()
            ));
        }

        let mut rgba = Vec::with_capacity(capture_byte_len(width, height)?);
        for row in bytes.chunks_exact(row_pitch).take(height) {
            if swap_red_blue {
                for pixel in row[..packed_pitch].as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
                }
            } else {
                rgba.extend_from_slice(&row[..packed_pitch]);
            }
        }
        Self::from_rgba(width, height, rgba)
    }
}

fn capture_byte_len(width: usize, height: usize) -> Result<usize, String> {
    width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "frame capture dimensions overflowed host limits".to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactSheetConfig {
    pub thumb_width: usize,
    pub thumb_height: usize,
    pub gap: usize,
    pub columns: usize,
    pub background: u32,
}

impl Default for ContactSheetConfig {
    fn default() -> Self {
        Self {
            thumb_width: 80,
            thumb_height: 45,
            gap: 4,
            columns: 4,
            background: 0x0b0d0c,
        }
    }
}

pub fn write_frame_ppm(path: impl AsRef<Path>, frame: &Frame) -> std::io::Result<()> {
    write_ppm_pixels(path, frame.width(), frame.height(), frame.pixels())
}

pub fn write_capture_from_env(env_var: &str, frame: &Frame) -> std::io::Result<Option<PathBuf>> {
    let Ok(path) = std::env::var(env_var) else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    write_frame_ppm(&path, frame)?;
    Ok(Some(path))
}

pub fn write_labeled_capture_from_env(
    dir_env_var: &str,
    label: &str,
    frame: &Frame,
) -> std::io::Result<Option<PathBuf>> {
    let Ok(dir) = std::env::var(dir_env_var) else {
        return Ok(None);
    };
    std::fs::create_dir_all(&dir)?;
    let path = Path::new(&dir).join(format!("{label}.ppm"));
    write_frame_ppm(&path, frame)?;
    Ok(Some(path))
}

pub fn write_contact_sheet_from_env(
    output_env_var: &str,
    dir_env_var: &str,
    config: ContactSheetConfig,
) -> std::io::Result<Option<PathBuf>> {
    let Ok(output) = std::env::var(output_env_var) else {
        return Ok(None);
    };
    let Ok(dir) = std::env::var(dir_env_var) else {
        return Ok(None);
    };
    let output = PathBuf::from(output);
    write_contact_sheet(&dir, &output, config)?;
    Ok(Some(output))
}

pub fn write_contact_sheet(
    capture_dir: impl AsRef<Path>,
    output: impl AsRef<Path>,
    config: ContactSheetConfig,
) -> std::io::Result<()> {
    let output = output.as_ref();
    let mut paths = std::fs::read_dir(capture_dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("ppm"))
        .filter(|path| path != output)
        .collect::<Vec<_>>();
    paths.sort();
    if paths.is_empty()
        || config.columns == 0
        || config.thumb_width == 0
        || config.thumb_height == 0
    {
        return Ok(());
    }

    let rows = paths.len().div_ceil(config.columns);
    let sheet_w = config.columns * config.thumb_width + (config.columns + 1) * config.gap;
    let sheet_h = rows * config.thumb_height + (rows + 1) * config.gap;
    let mut pixels = vec![0xff00_0000 | config.background; sheet_w * sheet_h];

    for (index, path) in paths.iter().enumerate() {
        let Some((src_w, src_h, src_pixels)) = read_ppm(path)? else {
            continue;
        };
        let ox = config.gap + (index % config.columns) * (config.thumb_width + config.gap);
        let oy = config.gap + (index / config.columns) * (config.thumb_height + config.gap);
        for y in 0..config.thumb_height {
            let sy = y * src_h / config.thumb_height;
            for x in 0..config.thumb_width {
                let sx = x * src_w / config.thumb_width;
                pixels[(oy + y) * sheet_w + ox + x] = src_pixels[sy * src_w + sx];
            }
        }
    }
    write_ppm_pixels(output, sheet_w, sheet_h, &pixels)
}

pub fn read_ppm(path: impl AsRef<Path>) -> std::io::Result<Option<(usize, usize, Vec<u32>)>> {
    let bytes = std::fs::read(path)?;
    let mut tokens = Vec::new();
    let mut index = 0;
    while tokens.len() < 4 && index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let start = index;
        while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        tokens.push(
            std::str::from_utf8(&bytes[start..index])
                .ok()
                .unwrap_or_default()
                .to_string(),
        );
    }
    if index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    if tokens.first().map(String::as_str) != Some("P6") {
        return Ok(None);
    }
    let Some(width) = tokens.get(1).and_then(|value| value.parse().ok()) else {
        return Ok(None);
    };
    let Some(height) = tokens.get(2).and_then(|value| value.parse().ok()) else {
        return Ok(None);
    };
    if tokens.get(3).map(String::as_str) != Some("255") {
        return Ok(None);
    }
    let Some(data) = bytes.get(index..) else {
        return Ok(None);
    };
    if data.len() < width * height * 3 {
        return Ok(None);
    }
    let pixels = data
        .as_chunks::<3>()
        .0
        .iter()
        .take(width * height)
        .map(|rgb| 0xff00_0000 | ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32)
        .collect();
    Ok(Some((width, height, pixels)))
}

pub fn write_ppm_pixels(
    path: impl AsRef<Path>,
    width: usize,
    height: usize,
    pixels: &[u32],
) -> std::io::Result<()> {
    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    for pixel in pixels.iter().take(width * height) {
        bytes.push(((pixel >> 16) & 0xff) as u8);
        bytes.push(((pixel >> 8) & 0xff) as u8);
        bytes.push((pixel & 0xff) as u8);
    }
    std::fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path(name: &str) -> std::path::PathBuf {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("capture");
        std::fs::create_dir_all(&directory).unwrap();
        directory.join(name)
    }
    use crate::{Color, Frame};

    #[test]
    fn owned_capture_validates_rgba_length() {
        assert!(FrameCapture::from_rgba(2, 1, vec![0; 8]).is_ok());
        assert!(FrameCapture::from_rgba(2, 1, vec![0; 7]).is_err());
        assert!(FrameCapture::from_rgba(usize::MAX, 2, Vec::new()).is_err());
    }

    #[test]
    fn strided_gpu_rows_are_tightly_packed_and_bgra_is_swizzled() {
        let bytes = [
            30, 20, 10, 40, 60, 50, 40, 70, 0, 0, 0, 0, // padded row
            90, 80, 70, 100, 120, 110, 100, 130, 0, 0, 0, 0,
        ];
        let capture = FrameCapture::from_strided_bgra(2, 2, 12, &bytes).expect("valid capture");

        assert_eq!((capture.width(), capture.height()), (2, 2));
        assert_eq!(
            capture.rgba(),
            &[
                10, 20, 30, 40, 40, 50, 60, 70, 70, 80, 90, 100, 100, 110, 120, 130
            ]
        );
    }

    #[test]
    fn empty_strided_captures_do_not_divide_rows_by_zero() {
        let capture = FrameCapture::from_strided_rgba(0, 4, 0, &[]).expect("empty capture");

        assert_eq!((capture.width(), capture.height()), (0, 4));
        assert!(capture.rgba().is_empty());
    }

    #[test]
    fn software_frames_use_the_same_owned_rgba_layout() {
        let mut frame = Frame::new(1, 1);
        frame.set_argb(0, 0, 0x7f12_3456);
        let capture = FrameCapture::from_frame(&frame);

        assert_eq!(capture.rgba(), &[0x12, 0x34, 0x56, 0x7f]);
    }

    #[test]
    fn owned_capture_writes_rgb_channels_without_reordering() {
        let path = test_path("lantern-owned-frame-capture.ppm");
        let capture = FrameCapture::from_rgba(1, 1, vec![9, 27, 81, 123]).unwrap();

        capture.write_ppm(&path).expect("write owned capture");
        let (width, height, pixels) = read_ppm(&path)
            .expect("read owned capture")
            .expect("valid capture PPM");

        assert_eq!((width, height), (1, 1));
        assert_eq!(pixels, vec![0xff09_1b51]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn ppm_roundtrip_preserves_frame_pixels() {
        let path = test_path("lantern-capture-roundtrip.ppm");
        let mut frame = Frame::new(3, 2);
        frame.clear(Color::rgb(12, 34, 56));
        frame.set(1, 1, Color::rgb(90, 80, 70));

        write_frame_ppm(&path, &frame).expect("write ppm");
        let (w, h, pixels) = read_ppm(&path)
            .expect("read ppm")
            .expect("valid ppm should parse");

        assert_eq!((w, h), (3, 2));
        assert_eq!(pixels[4], 0xff5a_5046);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn contact_sheet_combines_sorted_ppm_captures() {
        let dir = test_path("lantern-contact-sheet-test");
        let output = dir.join("sheet.ppm");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");

        let mut first = Frame::new(4, 4);
        first.clear(Color::rgb(200, 10, 10));
        write_frame_ppm(dir.join("b.ppm"), &first).expect("write first");
        let mut second = Frame::new(4, 4);
        second.clear(Color::rgb(10, 200, 10));
        write_frame_ppm(dir.join("a.ppm"), &second).expect("write second");

        write_contact_sheet(
            &dir,
            &output,
            ContactSheetConfig {
                thumb_width: 2,
                thumb_height: 2,
                gap: 1,
                columns: 2,
                ..Default::default()
            },
        )
        .expect("write sheet");
        let (w, h, pixels) = read_ppm(&output)
            .expect("read sheet")
            .expect("valid sheet should parse");

        assert_eq!((w, h), (7, 4));
        assert_eq!(pixels[1 + w], 0xff0a_c80a);
        assert_eq!(pixels[4 + w], 0xffc8_0a0a);
        let _ = std::fs::remove_dir_all(dir);
    }
}
