# Scene authoring

Use [`import_glb`](../model_gltf.rv) to prepare a JSON `.gltf` or binary `.glb`
as a [runtime model pack](../../../docs/model_asset_packs.md#import-a-scene).
Build tools with `gltf-import`. Players that load prebuilt packs can omit it.

| Source | Responsibility |
| --- | --- |
| [Document](document.rv) | Decode the checked JSON index and reject duplicate names, invalid numbers and wrong field types. |
| [Accessors](accessors.rv) | Resolve buffer views, interleaved attributes, sparse updates and normalized integer channels. |
| [Materials](materials.rv) | Connect PBR texture slots to extracted image IDs, including WebP and emissive strength. |
| [Scene](scene.rv) | Assemble parent links, bind poses, initial morph weights and step or linear animation tracks. |
| [Checks](checks.rv) | Round-trip a sparse rig, verify matrix decomposition and reject invalid lengths, indices and references. |

The [portable reader](../../rustv/gltf_document.rv) checks GLB chunks and
borrowed byte ranges. [Basis conversion](../../rustv/gltf_transform.rv)
preserves reflections and reconstructs collapsed axes without dividing by zero.
The host resolves files and owns the model. Run `cargo test --locked --lib
--features gltf-import model_gltf::` from the engine root.

[Back to engine modules](../README.md)
