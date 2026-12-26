# Built-in UI glyphs

`regular-16.bin` contains the coverage bytes for 95 printable Basic
Latin characters, ordered from space through `~`. Each 7 by 16 glyph
occupies 112 bytes in row order. The [UI font module](../../src/rustv/ui_font.rv)
reads these bytes to prepare the three [text styles](../../docs/rendering.md#built-in-labels).

The samples come from the regular 16-pixel Basic Latin rasters distributed
with [noto-sans-mono-bitmap 0.3.2](https://crates.io/crates/noto-sans-mono-bitmap/0.3.2).
They are unchanged. To reproduce the file, concatenate the seven integer
values of each row as unsigned bytes from `src/res_rasterized_characters/0x20_h16_wRegular.txt`
through `0x7e_h16_wRegular.txt` in ascending order. Omit delimiters and
line endings. The 10,640-byte result has SHA-256 digest
`af44ceee57edfa7c793e28faad37c1ebdaae60aa5e0ba0141dfb610de60d6cf6`.

Keep the [Noto Sans Mono and raster notices](NotoSansMono-LICENSE.txt)
with redistributed builds. No system font or font package is needed for
these labels.

## Proportional text

The [outline rasterizer](../../src/rustv/type_raster.rv) uses the layout
and coverage conventions of fontdue 0.9.4. Keep the
[MIT notice](LICENSE-fontdue) with redistributed builds. This engine
reads the application's own OpenType files at run time. The built-in
atlas above is independent of those files.
