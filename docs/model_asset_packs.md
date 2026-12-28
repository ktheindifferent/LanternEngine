# Offline model asset packs

Lantern's `.lmodel` pack stores a complete validated `ModelAsset` so a game can
load an offline-authored character without rebuilding its mesh, rig, morphs, or
animation curves at startup. Version 1 is deterministic,
little-endian, checksummed, and preserves:

- node names, parent relationships, local translation/rotation/scale, mesh and
  skin references, and bind-pose morph weights;
- every indexed `ModelVertex`, including intentionally duplicated UV-seam
  vertices, tangent handedness, UV0/UV1, vertex color, joints, and weights;
- PBR factors, all texture asset IDs and UV selections, alpha mode/cutoff, and
  double-sided state;
- skin joints, skeleton roots, and inverse-bind matrices;
- position, normal, and tangent morph deltas, including intentionally absent
  optional channels; and
- animation clips, channel targets, key times and values, morph-weight rows,
  and step/linear interpolation.

Texture image pixels are not embedded. `PbrTextureRef::asset_id` continues to
address the game's texture catalog, keeping image decoding, reuse, and GPU
upload independent from model topology.

## Migrating a runtime generator

Move the existing `build_character_model()` call into an offline asset tool:

```rust,no_run
use lantern_engine::write_model_asset_pack;

# fn build_character_model() -> lantern_engine::ModelAsset { unimplemented!() }
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model = build_character_model();
    write_model_asset_pack("assets/models/character.lmodel", &model)?;
    Ok(())
}
```

The game startup becomes a bounded file load:

```rust,no_run
use lantern_engine::{GraphicsResources, load_model_asset_pack};

let model = load_model_asset_pack("assets/models/character.lmodel")?;
let mut resources = GraphicsResources::new();
let character = resources.insert_model(model)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Both writing and loading run the engine's full model validation. A bad parent,
material, skin joint, vertex index, morph length, non-finite value, or animation
target is rejected with contextual diagnostics rather than reaching a renderer.

## Defensive limits and format policy

`ModelAssetPackLimits::default()` caps encoded bytes, strings, every top-level
collection, and cumulative nested vertices, indices, primitives, skin joints,
morph data, animation keys, and weight values. The decoder checks counts before
reserving memory and never reads more than `max_pack_bytes + 1` bytes from a
file. Trusted conversion tools can pass tailored limits to the `_with_limits`
functions; runtime builds should keep the defaults or tighten them for known
asset classes.

The header contains the `LANTMODL` magic, `MODEL_ASSET_PACK_VERSION`, reserved
flags, payload length, and a checksum. Unknown versions and flags fail closed.
The current loader accepts version 1 only. `MODEL_ASSET_PACK_VERSION` therefore
describes the writer revision, not an automatic migration promise: changing
version-1 field order or meaning is forbidden. A future version must retain a
version-1 decoder or ship an explicit offline migration tool before changing
the writer. The encoder writes fields in asset-vector order and does no map
iteration, so identical input produces identical bytes.

For importers and pipelines that already own bytes, use
`encode_model_asset_pack` / `decode_model_asset_pack`. For filesystem assets,
use `write_model_asset_pack` / `load_model_asset_pack`. Their `_with_limits`
variants accept explicit `ModelAssetPackLimits`.

Filesystem writes create/truncate the named file directly; conversion tools
that need crash-atomic replacement should write a sibling staging path and
rename it after success. The filesystem helpers require the target platform's
ordinary file APIs. Browser/wasm games should load pack bytes through their
asset transport and call `decode_model_asset_pack`.

## Import a scene

Enable `gltf-import` and use a RustV SDK with `native.json_index`. The
[reader](../src/native/model_gltf/README.md) handles JSON `.gltf` and
binary `.glb` as specified by [glTF 2.0](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).
A tool can save a pack and its referenced images together.

```rustv
use rust native;
use lantern_engine::{GltfImportOptions, encode_model_asset_pack, import_glb};
use std::fs;

fn main() -> result<(), Box<dyn std::error::Error>> {
    let options = GltfImportOptions { texture_id_prefix: "pilot".into(), ..Default::default() };
    let scene = import_glb("art/pilot.glb", &options)?;
    fs::create_dir_all("export")?;
    fs::write("export/pilot.lmodel", encode_model_asset_pack(&scene.model)?)?;
    for image in scene.images {
        fs::write(format!("export/{}.png", image.asset_id), image.bytes)?;
    }
    ok(())
}
```

The sample chooses a fixed prefix for filenames. Give each source a unique
prefix and register each PNG under its `asset_id` when loading the pack.
Inspect `scene.report` for missing animation or skin data and for generated
or repaired normals and tangents.

* Use triangle lists, strips or fans with explicit indices or vertices in
  drawing order. Lantern expands strips and fans into triangles following
  the [glTF vertex order](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#meshes-overview)
  before generating normals. Degenerate triangles still advance strip
  winding. Points and lines return `UnsupportedPrimitiveMode`.
* The reader supports dense, interleaved and sparse attributes, two UV sets,
  vertex colors, four skin weights and morph targets. Node weights take
  precedence over weights stored on the mesh.
* Matrices must decompose into translation, rotation and scale. Reflections
  use a signed Z scale. Nodes can also provide those components separately.
  Step and linear tracks animate translation, scale, rotation and weights.
  Bake cubic splines to linear keys.
* Textures can use `EXT_texture_webp` and materials can use
  `KHR_materials_emissive_strength`. Unknown required extensions fail the
  import. Optional ones without a reader are ignored.
* Use embedded bytes, base64 data URIs or relative filenames. URI escapes
  such as `%20` are decoded before canonical path checks. All external files
  must resolve inside the source directory. Use a private, stable directory
  during import. The reader does not fetch network resources or lock the tree.
* A source file may occupy at most 1 GiB. The SDK index permits 64 nested
  containers and this reader permits up to 2,097,152 tokens. Buffers, extracted
  images and expanded attribute data each have a separate 512 MiB allowance.
  Both the source indices and the expanded triangles count toward decoded
  storage. Each expanded primitive must fit within 16,777,216 indices.
  Index streams must avoid the reserved all-ones value for their width.
  These are input and conversion limits. Simultaneous allocations, the JSON
  tree and the final model also need memory.

For code that matches `GltfImportError::UnsupportedPrimitiveMode`, import
`lantern_engine::GltfPrimitiveMode` in place of `gltf::mesh::Mode`. Its seven
variants use the topology values 0 through 6. Call `mode.as_gl_enum()` to
get the number or `GltfPrimitiveMode::from_gl_enum(tag)` to check a tag.
The default, `Triangles`, is also used when a primitive omits its mode.
The authoring feature no longer needs the `gltf` or `serde_json` packages.

## Prepare textures for the game

Build the importer with `--features gltf-import`. It selects the file
format from the image bytes, including textures referenced through
`EXT_texture_webp`. It preserves existing PNG files. For still JPEG and
WebP it uses [the RustV reader](../src/rustv/image_import.rv) and emits
a PNG beside the model. Keep the exported textures with the pack. A game
loading those files can leave `gltf-import` disabled.

The reader returns eight bits per channel. It scales higher precision
predictive JPEG samples and preserves transparency in WebP. Animated WebP
is rejected. Each edge must fit 65,535 pixels and the whole image must
fit 67,108,864 pixels. The importer checks the RGBA frame and the decoder
workspace separately against a 512 MiB limit. It releases the workspace
before retrying a larger WebP table or encoding the PNG.

Run `cargo test --locked --lib --features gltf-import authoring_` to
exercise the allocation limit and compare decoded samples, including
alpha, after the PNG round trip.
