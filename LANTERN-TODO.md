# Lantern roadmap

This is the canonical improvement backlog for LanternEngine and the products
built on it. It replaces the unprioritized wishlist formerly at the bottom of
the README. Keep engine work game-agnostic, attach acceptance criteria to work
before implementation, and move reusable behavior out of applications only
after at least two consumers agree on the abstraction.

Last audited: 2026-08-26.

## Current baseline

- Native Linux builds use a pinned, statically linked SDL3 and handwritten
  Vulkan shaders; macOS has a Metal shader pack and unsupported native GPU
  targets retain the software fallback.
- The engine has deterministic software rendering, native scene packets,
  retained GPU resources, animated glTF model import, world/prefab manifests,
  action mapping, storage providers, audio synthesis, captures, and replay.
- Desktop tools have density-aware raster primitives, clipping, TrueType text,
  IME/text input, clipboard requests, multi-file drop batches, custom window
  chrome, and optional audio initialization.
- The 2026-08-26 integration reduced native draw/upload overhead, shares mesh
  storage, caches world bounds, improves fixed-step audio cadence, and adds
  renderer/frame diagnostics. Unit tests and warning-denied Clippy pass on the
  canonical Linux checkout.
- A follow-up integration avoids logical-coordinate division for identity-sized
  UI frames, caches repeated and interleaved static visual state within each
  scene packet, validates homogeneous draw batches without repeated resource
  checks, and replaces per-channel sRGB threshold searches with an exact prefix
  lookup.
  Mesh bounds now use generation-checked arena-slot indexing instead of a hash
  lookup on the scene preparation path. Immutable native meshes now share
  vertex/index pages, and instance draws select their source record with
  `first_instance` so adjacent commands do not rebind an identical stream.
- GitHub CI now enforces formatting, locked tests, and warning-denied Clippy on
  pull requests and pushes to `main`.

## P0 — make Lantern consumable and publishable

### Browser and WASM release target

- Produce a repeatable LanternStudio browser build using
  `wasm32-unknown-emscripten`, including the pinned SDL3 build, shell HTML,
  preload assets, and JavaScript lifecycle hooks.
- Add a browser smoke test that loads the module, presents a frame, accepts
  pointer/keyboard/text input, and round-trips a local storage document.
- Publish versioned Studio artifacts for openlantern.games; never make the web
  service compile the editor during a request.
- Document browser limitations explicitly: threads, audio unlock, filesystem,
  clipboard permissions, file dialogs, GPU fallback, and maximum asset size.
- Definition of done: a clean CI runner produces a hashed artifact which the
  prealpha site can serve without manual file copying.

### One dependency and release policy

- Replace the current mixture of sibling paths, escaping paths, symlinks,
  submodules, and old Git revisions with one documented policy:
  immutable Git revisions for reproducible application builds, sibling path
  overrides for local development, and annotated release tags for promotion.
- Add a downstream compatibility manifest and automated smoke matrix for
  LanternStudio, MrWane, maps, stash, Ohm, Parquety, and LanternCalculator.
- Decide whether the engine remains private/all-rights-reserved or becomes the
  OpenLanternEngine public project before publishing crates, docs, or source.
- Adopt SemVer and write migration notes before the first external SDK release.
- Definition of done: every standalone clone resolves Lantern without reaching
  outside its repository, and CI proves the pinned engine revision.

### Cross-platform release gates

- Extend CI from Linux to macOS and Windows, including native shader-pack
  selection and software-renderer fallback tests.
- Add an Emscripten compile/smoke job and validate checked-in SPIR-V whenever
  GLSL changes.
- Add a headless capture golden-test lane with intentionally reviewed image
  updates and useful diff artifacts.
- Build signed, checksummed desktop artifacts and generate an SBOM for release
  candidates.

### Hosted API foundation

- Define versioned `/api/v1` contracts for health, identity, projects, builds,
  games, releases, saves, scores, and multiplayer sessions.
- Choose tenant-aware persistence, migrations, object storage, background job
  execution, observability, backup/restore, and retention policies.
- Add authentication, scoped tokens, quotas, idempotency keys, request-size
  limits, audit events, abuse controls, and per-environment secrets.
- Keep the prealpha catalog read-only until authorization and moderation are
  tested. Do not accept or execute arbitrary game/editor uploads on the web
  service.

## P1 — shared editor and runtime systems

### Extract a real `lantern_uix` layer

Lantern currently supplies drawing and platform primitives, while its apps each
own higher-level widgets. Extract only the common portions of LanternStudio,
stash, Parquety, maps, and LanternCalculator into a separate engine module or
crate:

- constraints and flex/grid-like layout, scroll containers, split panes,
  virtual lists, overlays, menus, tooltips, and modal focus trapping;
- stable widget IDs, keyboard focus traversal, pointer capture, drag/drop,
  command routing, undo/redo integration, and accessibility semantics;
- single- and multi-line editing with selection, composition ranges, clipboard,
  validation, and platform shortcut conventions;
- theme tokens, density scaling, state styling, icon/SVG ingestion, and visual
  regression fixtures.

Definition of done: two applications delete their private implementations of a
widget in the same change, and keyboard-only use is covered by tests.

### Studio/runtime contract

- Separate editor state, project schema, compiler/build orchestration, and the
  native presentation shell so LanternStudio can run natively or in a browser.
- Version project documents and add tolerant migrations, validation diagnostics,
  autosave/recovery, content hashing, and deterministic export bundles.
- Define an extension boundary for inspectors, importers, node types, templates,
  and build targets. Prefer a data protocol over loading untrusted native code.
- Add remote-build progress/cancellation and a downloadable build provenance
  report.

### Renderer and asset lifecycle

- Promote frame, texture-upload, instancing, cache-hit, culling, and residency
  counters from environment-only logs to a bounded typed diagnostics snapshot.
- Add explicit resource budgets and eviction telemetry for meshes, textures,
  render targets, animation buffers, and decoded source assets.
- Report static-mesh page used/resident bytes and fragmentation, then tune page
  sizes from measured scenes before adding partial compaction; the current
  generation-safe policy deliberately retires all shared mesh pages when one
  registered mesh revision becomes stale.
- Move file/decode/upload work off the presentation loop with cancellation and
  generation-safe handoff; measure first-frame and hot-reload latency.
- Add render-graph dependency scheduling before allowing nested render textures
  or postprocess graphs.
- Close shader parity gaps across Vulkan, Metal, Windows GPU backends, software,
  and browser presentation.

### Audio

- Add device enumeration/selection, disconnect recovery, latency reporting,
  streaming decoders, music buses, fades, spatial emitters, and limiter policy.
- Preserve the deterministic synth path for tests and make real-device smoke
  tests opt-in.

### World, gameplay, and networking

- Add asynchronous level streaming with progress, cancellation, memory budgets,
  and atomic world handoff.
- Extend animation state machines, navigation, character collision, and prefab
  overrides without embedding game-specific behavior in the engine.
- Specify deterministic tick/input snapshots and rollback boundaries before
  offering multiplayer helpers.
- Provide a small, mockable Lantern API client with retry, timeout, offline,
  and version-negotiation behavior.

## P1 — openlantern.games product work

- Publish generated API docs, authored guides, runnable examples, migration
  notes, support status, and a version selector from a reproducible docs build.
- Serve the compiled LanternStudio artifact in an isolated browser context with
  a clear local-only/offline mode.
- Define a signed game package containing metadata, engine compatibility,
  content hashes, permissions, provenance, screenshots, and executable assets.
- Build marketplace review/moderation, ownership, visibility, licensing,
  reporting, takedown, and rollback workflows before public submissions.
- Separate free/starter/indie/pro product entitlements from engine capability;
  enforce metered server costs in the API, never by weakening local projects.
- Add privacy, terms, acceptable-use, incident response, and data-export/delete
  paths before collecting public accounts or payments.

## P2 — ecosystem and polish

- Curate complete Rust examples: 2048, FlappyKitty, a first-person scene, maps,
  stash, calculator, and one networked sample.
- Create an engine cookbook, architecture decision records, contributor setup,
  performance budgets, and a public compatibility/support table.
- Evaluate a portable shader source pipeline, WebGPU, controller/haptics,
  localization, screen readers, and mobile only after P0 release gates are
  reliable.
- Add package discovery, templates, and a stable CLI once project/export schema
  evolution is controlled.

## Consumer migration audit

| Consumer | Current local relationship | Target |
| --- | --- | --- |
| LanternStudio | sibling path with `gltf-import` | keep path for coordinated development; CI also tests an immutable revision |
| MrWane | Git submodule plus path dependency | advance submodule to each promoted engine revision |
| maps | path escaping into MrWane's submodule | pin Lantern directly so a standalone clone builds |
| stash | path through a tracked symlink | pin Lantern directly and retire the symlink after verification |
| Ohm/music | immutable Git revision plus sibling patch | advance the revision; keep the patch as an opt-in developer override |
| Parquety | old immutable Git revision | advance and add an origin/CI before treating it as released |
| LanternCalculator | sibling path in an unpushed repository | create its repository, then add immutable CI coverage |

## Backlog hygiene

- Record measured evidence for performance work and retain before/after capture
  or timing artifacts when practical.
- Link each shipped item to its tests, downstream migration, and documentation.
- Keep secrets, customer data, private package payloads, and deployment tokens
  out of repositories and browser bundles.
- Review this file at each engine promotion; remove completed work instead of
  leaving stale checkboxes indefinitely.
