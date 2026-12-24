# Drawing text in scrollable panels

Set the logical extent once per viewport. Use the same logical coordinates
for text, borders and input. The framebuffer applies the physical scale and
intersects a label's clip with the active parent clip.

```rust
use lantern_engine::{Color, Frame, TextClip, TrueTypeFont, TrueTypeTextMetrics};

fn paint_row(
    frame: &mut Frame,
    font: &TrueTypeFont,
    title: &str,
    scroll_y: i32,
) -> TrueTypeTextMetrics {
    let saved = frame.push_clip_rect(16, 48, 320, 240);
    let y = 52_i32.saturating_sub(scroll_y);
    let metrics = font.draw_clipped(
        frame,
        (24, y),
        title,
        16.0,
        Color::rgb(228, 234, 240),
        TextClip::new(24, y, 304, 24),
    );
    frame.restore_clip(saved);
    metrics
}
```

Clip rectangles include the top and left edges and exclude the bottom and
right edges. A positive-sized clip that falls outside the panel still yields
the text dimensions. Glyphs outside the intersection require no bitmap.
Empty text, an empty text clip and nonpositive or nonfinite sizes return
zero dimensions. At fractional display scales, physical rounding can make
the size returned by drawing differ from a logical `measure` call.

## Loading a fallback face

Load the font once and reuse it across frames. Pass faces in priority order.
The first face supplies line spacing and the baseline. Each missing character
takes its advance and ink from the first face that contains it. Newlines
advance the layout without drawing a missing-character box.

```rust
use lantern_engine::TrueTypeFont;

fn load_faces(primary: &[u8], fallback: &[u8]) -> Result<TrueTypeFont, String> {
    let font = TrueTypeFont::from_faces([primary, fallback])?;
    if !font.has_glyph('文') {
        return Err("the label needs a face covering 文".into());
    }
    Ok(font)
}
```

This is per-character fallback. Applications that need bidirectional
reordering or script-specific shaping should handle those separately.

## Cache lifetime

The stack retains up to 8,192 glyphs and 16 MiB of coverage masks. When
either limit is reached it evicts the oldest entries needed to fit the
incoming bitmap. The budget is shared by all sizes and faces in the stack.
An individual mask larger than 16 MiB is skipped while retaining its
advance. Layout storage and parsed font data are separate allocations.

Use `font.cache_stats()` for the current glyph count and allocated coverage
bytes. Call `font.clear_cache()` after closing a large document to release
both retained layout and bitmap storage while keeping the faces available.
Calling it on every frame forces fresh rasterization.
