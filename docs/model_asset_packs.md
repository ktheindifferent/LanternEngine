# Offline model asset packs

Lantern's `.lmodel` pack stores a complete validated `ModelAsset` so a game can
load an offline-authored character without rebuilding its mesh, rig, morphs, or
animation curves in Rust during startup. Version 1 is deterministic,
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
