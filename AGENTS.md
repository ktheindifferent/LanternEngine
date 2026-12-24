# LanternEngine Agent Notes

LanternEngine is the reusable RustV game engine split from MrWane.

## Project Role

- Keep Lantern engine-first and game-agnostic. Add reusable APIs here when MrWane needs rendering, asset, input, persistence, diagnostics, or test infrastructure that would also help future games.
- MrWane consumes Lantern as a git submodule. When Lantern APIs change, update MrWane in the same work session whenever practical so the downstream game keeps compiling.
- Backport compatibility updates to MrWane after Lantern changes: submodule pointer, imports, material/asset call sites, validation tests, and docs when affected.

## Current Engine Direction

- Lantern is being upgraded for high-quality playable 3D games.
- Existing important systems include software 3D rendering, cameras, frustum culling, mesh loading, OBJ support, visual asset catalogs, material catalogs, terrain patch helpers, mesh batches, input/action mapping, collision helpers, replay support, asset registries, audio, and settings.
- Favor small reusable systems over MrWane-specific special cases.

## Workflow

- Use `cargo fmt --all` and `cargo test` before committing engine changes.
- If an API is public, export it from `src/native/lib.rv` and from `src/native/prelude.rv` when it is commonly useful to games. The Cargo entry point loads the generated module tree.
- Keep tests close to the module that owns behavior.
- Do not break MrWane silently. After changing exported APIs, run MrWane tests from its stable checkout when available.

## Repository Relationship

- Lantern remote: `git@github.com:ktheindifferent/LanternEngine.git`.
- MrWane remote: `git@github.com:ktheindifferent/MrWane.git`.
- It is acceptable and expected to update Lantern while working on MrWane when the game exposes missing engine capabilities.

## Save/Game Data Policy

- Lantern has no user save compatibility guarantee yet.
- This is super-alpha work. It is okay for related game saves or gameplay artifacts in downstream repos to be deleted or invalidated when needed for engine progress.
