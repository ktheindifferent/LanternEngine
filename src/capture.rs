use std::path::{Path, PathBuf};

use crate::Frame;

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
        .chunks_exact(3)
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
    use crate::{Color, Frame};

    #[test]
    fn ppm_roundtrip_preserves_frame_pixels() {
        let path = std::env::temp_dir().join("lantern_capture_roundtrip.ppm");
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
        let dir = std::env::temp_dir().join("lantern_contact_sheet_test");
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
