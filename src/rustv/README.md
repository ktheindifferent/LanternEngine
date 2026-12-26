# Portable game kernels

[build.rs](../../build.rs) compiles these RustV sources with `emit-sync --slices`. Start with [raster.rv](raster.rv) for software pixels, [controller.rv](controller.rv) for movement, [audio.rv](audio.rv) for sound and [ui_font.rv](ui_font.rv) for glyph coverage.

[packet.rv](packet.rv) exposes the SDK token index and string decoder to the
[game JSON reader](../native/json/README.md) in both build profiles.

[gltf_document.rv](gltf_document.rv) checks container chunks,
local resource URIs and attribute ranges. [gltf_transform.rv](gltf_transform.rv)
extracts rotation and signed scale for the [scene importer](../native/model_gltf/README.md).
These kernels are compiled only for `gltf-import`.

[png.rv](png.rv) shares the SDK codec between both builds. The caller checks file limits and provides separate output and scratch buffers. For `gltf-import`, [image_import.rv](image_import.rv) decodes still JPEG or WebP and packs grayscale, RGB or RGBA samples before PNG export. Match changes to the [host adapters](../native/rustv/README.md) and compare both builds.

For proportional text, [type_sfnt.rv](type_sfnt.rv) reads metrics and
character maps. [type_layout.rv](type_layout.rv) places each glyph.
[TrueType](type_truetype.rv) and [CFF](type_cff.rv) outlines share
[path storage](type_paths.rv). [Type 2 commands](type_charstring.rv)
use [cubic curves](type_cubic.rv). [type_raster.rv](type_raster.rv)
produces an antialiased mask for the [font cache](../native/typeface.rv).
See [font limits and formats](../../docs/rendering.md#outline-formats).

[Back to src](../README.md)
