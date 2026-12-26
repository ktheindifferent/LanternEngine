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

## Built-in labels

Use `draw_text_styled` with the same style passed to
`measure_text_styled`. For compact counters, menu labels and dialog text
the built-in styles need no font file at runtime.

| Style at scale one | Logical cell | Line advance |
| --- | --- | --- |
| `TextStyle::ui(1)` | 5 × 10 | 11 |
| `TextStyle::ui_readable(1)` | 6 × 12 | 13 |
| `TextStyle::ui_comfortable(1)` | 7 × 16 | 17 |

The [coverage atlas](../src/rustv/ui_font.rv) is prepared once for each
size you draw. All three sizes together store 22,230 bytes of opacity
values. Scaling a label reuses its atlas. The [built-in rasters](../assets/fonts/README.md)
cover space through tilde and use a question mark for missing characters.
Use the font stack below for additional scripts.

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

## Outline formats

Both builds use Lantern's [RustV text implementation](../src/rustv/README.md).
Load a TrueType or OpenType file, or the first face of a collection.
The reader accepts [Unicode cmap](https://learn.microsoft.com/en-us/typography/opentype/spec/cmap)
formats 0, 2, 4, 6, 10, 12 and 13. The unhinted rasterizer handles simple
and composite TrueType outlines and [CFF 1](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5176.CFF.pdf)
fonts with [Type 2](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5177.Type2.pdf)
paths. It supports local and global subroutines, flex curves and CID-keyed
faces. Use ordinary outlines for accents. Deprecated `endchar` composites,
CFF2, variation selection and embedded bitmap strikes are unsupported.

An invalid directory can fail the load. Glyph outlines are decoded on
demand. A character map entry can exist even if an invalid outline or a
resource limit prevents drawing its ink. Layout keeps the advance for
that glyph, so the next character stays in place.

Keep the [font licensing notices](../assets/fonts/README.md) with
redistributed copies.

## Cache lifetime

The stack retains up to 8,192 glyphs and 16 MiB of coverage masks. When
either limit is reached it evicts the oldest entries needed to fit the
incoming bitmap. The budget is shared by all sizes and faces in the stack.
An individual mask larger than 16 MiB is skipped while retaining its
advance. Layout streams positions. A separate reusable work area grows
as needed for up to 131,072 point records, 262,144 edges and four bytes
per mask pixel plus 16 bytes for coverage accumulation. These limits
apply per stack, shared between all glyph sizes and faces.

Use `font.cache_stats()` for the current glyph count and allocated coverage
bytes. Call `font.clear_cache()` after closing a large document to release
retained workspace and bitmap storage while keeping the faces available.
Calling it on every frame forces fresh rasterization.
