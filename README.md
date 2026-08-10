# Lantern Engine

Lantern is a dependency-light Rust game engine used by Mr Wane.

It includes SDL-backed window/audio/input plumbing, a software framebuffer,
2D helpers, and a growing 3D renderer with meshes, materials, culling,
depth clipping, fog, directional lights, point lights, collision helpers,
and first-person controller utilities.

Lantern builds headless by default so engine tests can run without native
windowing libraries. Native desktop games should enable the SDL3 backend:

```toml
lantern_engine = { path = "../LanternEngine", features = ["sdl3"] }
```

Run the desktop demo with:

```sh
cargo run --features sdl3 --example sdl3_demo
```


TODO:
- Rebrand to OpenLanternEngine
- Expand SDL features used
- Use Decode crate for image/video/audio decoding
- Move SDL into lantern engine
- Build storage API for storing saves, notes, appstates, etc. on every platform. For mac that would be ~/.library/, windows ProgramData, Linux xyz and for the web it gets tricky support localStorage and the lantern-api for now
- Build lantern-api to facilitate multi player games on openlantern.games
- Develop a handful of pure rust games and apps on lantern (2048, MrWane, Lurkrift, FlappyKitty, Stash, Calculator)
- Develop lantern-studio.....lantern studio will be a visual game designer for building lantern games. Studio itself should also be built in lantern..
- Lantern studio will have tiers:
    - 1. Free - Get a taste of lantern. Able to use all features except for AI and anything that incours storage/compute costs for us....eg web devlopment is limited to users localstorage unless they use the offline desktop native lantern studio
    - 2. Starter: $10....Light AI, Light Storage, Light usage limits for lantern-api games
    - 2. Indie: $50....Medium AI, Medium Storage, Medium usage limits for lantern-api games.
    - 3. Pro: $100...High Medium AI, High Medium Storage, High Medium usage limits for lantern-api games.
