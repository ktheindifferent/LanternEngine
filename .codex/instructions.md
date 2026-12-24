# Codex Instructions for LanternEngine

- Treat this repo as the reusable engine, not the MrWane game.
- Prefer reusable, game-agnostic APIs for rendering, assets, materials, terrain, diagnostics, input, save/test hooks, and tooling.
- When public APIs change, update exports in `src/native/lib.rv` and usually `src/native/prelude.rv`.
- When a Lantern change affects MrWane, update the MrWane checkout and its `lantern_engine` submodule pointer in the same pass when possible.
- Run `cargo fmt --all` and `cargo test` before committing.
- If MrWane is available, run `cargo test --workspace` there after engine API changes.
- It is okay to make breaking alpha-stage API changes if MrWane is updated at the same time.
- It is okay for downstream MrWane saves/gameplay artifacts to be deleted or invalidated during alpha development.
