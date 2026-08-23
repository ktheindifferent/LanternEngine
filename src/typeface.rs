//! Antialiased proportional-font rendering for Lantern's software framebuffer.

use std::collections::HashMap;
use std::sync::Mutex;

use fontdue::layout::{
    CoordinateSystem, GlyphRasterConfig, Layout, LayoutSettings, TextStyle as FontdueTextStyle,
};
use fontdue::{Font, FontSettings};

use crate::{Color, Frame};

const MEASURE_WIDTH: f32 = 1_000_000.0;
const MAX_CACHED_GLYPHS: usize = 8_192;

/// A rectangular clip region for framebuffer text drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextClip {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl TextClip {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn contains(self, x: i32, y: i32) -> bool {
        self.width > 0
            && self.height > 0
            && x >= self.x
            && y >= self.y
            && x < self.x.saturating_add(self.width)
            && y < self.y.saturating_add(self.height)
    }
}

/// Pixel dimensions returned by proportional text measurement and drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrueTypeTextMetrics {
    pub width: i32,
    pub height: i32,
}

struct CachedGlyph {
    width: usize,
    height: usize,
    coverage: Vec<u8>,
}

struct TypefaceState {
    layout: Layout,
    glyphs: HashMap<GlyphRasterConfig, CachedGlyph>,
}

/// A parsed TrueType/OpenType face with a reusable antialiased glyph cache.
///
/// The typeface owns the parsed font and is safe to share. Glyphs are cached by
/// face, size, and glyph index after their first draw.
pub struct TrueTypeFont {
    font: Font,
    state: Mutex<TypefaceState>,
}

impl TrueTypeFont {
    /// Parses a font from TTF, OTF, or TTC bytes.
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Result<Self, String> {
        let font = Font::from_bytes(bytes.as_ref(), FontSettings::default())
            .map_err(|error| format!("could not parse font: {error}"))?;
        Ok(Self {
            font,
            state: Mutex::new(TypefaceState {
                layout: Layout::new(CoordinateSystem::PositiveYDown),
                glyphs: HashMap::new(),
            }),
        })
    }

    /// Returns the natural single-line dimensions at the requested em size.
    pub fn measure(&self, text: &str, px: f32) -> TrueTypeTextMetrics {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        layout(&mut state.layout, &self.font, 0, 0, text, px)
    }

    /// Draws antialiased text with the supplied top-left origin.
    pub fn draw(
        &self,
        frame: &mut Frame,
        x: i32,
        y: i32,
        text: &str,
        px: f32,
        color: Color,
    ) -> TrueTypeTextMetrics {
        let logical_extent = frame.logical_extent();
        let clip = TextClip::new(0, 0, logical_extent.0 as i32, logical_extent.1 as i32);
        self.draw_clipped(frame, (x, y), text, px, color, clip)
    }

    /// Draws antialiased text while constraining every glyph pixel to `clip`.
    pub fn draw_clipped(
        &self,
        frame: &mut Frame,
        origin: (i32, i32),
        text: &str,
        px: f32,
        color: Color,
        clip: TextClip,
    ) -> TrueTypeTextMetrics {
        if text.is_empty() || px <= 0.0 || clip.width <= 0 || clip.height <= 0 {
            return TrueTypeTextMetrics::default();
        }

        let (scale_x, scale_y) = frame.coordinate_scale();
        let raster_scale = ((scale_x + scale_y) * 0.5).max(f32::EPSILON);
        let physical_origin = frame.logical_to_physical(origin.0, origin.1);
        let physical_clip_start = frame.logical_to_physical(clip.x, clip.y);
        let physical_clip_end = frame.logical_to_physical(
            clip.x.saturating_add(clip.width),
            clip.y.saturating_add(clip.height),
        );
        let physical_clip = TextClip::new(
            physical_clip_start.0,
            physical_clip_start.1,
            physical_clip_end.0.saturating_sub(physical_clip_start.0),
            physical_clip_end.1.saturating_sub(physical_clip_start.1),
        );
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let physical_metrics = layout(
            &mut state.layout,
            &self.font,
            physical_origin.0,
            physical_origin.1,
            text,
            px * raster_scale,
        );
        let glyphs = state.layout.glyphs().clone();
        if state.glyphs.len() >= MAX_CACHED_GLYPHS {
            state.glyphs.clear();
        }

        for glyph in glyphs {
            // fontdue positions line-break and other control characters so it
            // can advance the layout, but some fonts map those characters to
            // their visible `.notdef` box. Controls affect layout only; they
            // must never paint a replacement glyph into editor text.
            if glyph.parent.is_control() {
                continue;
            }
            let bitmap = state.glyphs.entry(glyph.key).or_insert_with(|| {
                let (metrics, coverage) = self.font.rasterize_config(glyph.key);
                CachedGlyph {
                    width: metrics.width,
                    height: metrics.height,
                    coverage,
                }
            });
            let glyph_x = glyph.x as i32;
            let glyph_y = glyph.y as i32;
            for row in 0..bitmap.height {
                for column in 0..bitmap.width {
                    let target_x = glyph_x + column as i32;
                    let target_y = glyph_y + row as i32;
                    if physical_clip.contains(target_x, target_y) {
                        frame.blend_pixel_physical(
                            target_x,
                            target_y,
                            color,
                            bitmap.coverage[row * bitmap.width + column],
                        );
                    }
                }
            }
        }
        TrueTypeTextMetrics {
            width: (physical_metrics.width as f32 / scale_x.max(f32::EPSILON)).ceil() as i32,
            height: (physical_metrics.height as f32 / scale_y.max(f32::EPSILON)).ceil() as i32,
        }
    }
}

fn layout(
    layout: &mut Layout,
    font: &Font,
    x: i32,
    y: i32,
    text: &str,
    px: f32,
) -> TrueTypeTextMetrics {
    layout.reset(&LayoutSettings {
        x: x as f32,
        y: y as f32,
        max_width: Some(MEASURE_WIDTH),
        ..LayoutSettings::default()
    });
    layout.append(&[font], &FontdueTextStyle::new(text, px.max(1.0), 0));
    let width = layout
        .lines()
        .into_iter()
        .flatten()
        .map(|line| (MEASURE_WIDTH - line.padding).ceil() as i32)
        .max()
        .unwrap_or(0);
    TrueTypeTextMetrics {
        width,
        height: layout.height().ceil() as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::{TextClip, TrueTypeFont};

    #[test]
    fn rejects_invalid_font_data_with_context() {
        let error = TrueTypeFont::from_bytes(b"not a font").err().unwrap();
        assert!(error.starts_with("could not parse font:"));
    }

    #[test]
    fn text_clip_uses_half_open_edges_and_rejects_empty_regions() {
        let clip = TextClip::new(10, 20, 30, 40);
        assert!(clip.contains(10, 20));
        assert!(clip.contains(39, 59));
        assert!(!clip.contains(40, 59));
        assert!(!clip.contains(39, 60));
        assert!(!TextClip::new(0, 0, 0, 10).contains(0, 0));
    }
}
