//! Backend-neutral graphics resources and scene submission.
//!
//! The types in this module deliberately contain no SDL or GPU API objects.
//! Games can build a validated [`ScenePacket`] once per frame, then either the
//! software renderer or a hardware backend can consume the same ordered draws.
//! Meshes, textures, and materials live in [`GraphicsResources`], where typed
//! generational handles and monotonically increasing revisions give backend
//! upload caches an explicit invalidation contract.

mod resources;
mod scene;

pub(crate) use resources::GraphicsResourceStamp;
pub(crate) use scene::DrawPassVisibility;

pub use resources::{
    GraphicsMaterial, GraphicsResourceError, GraphicsResources, MaterialHandle, MeshHandle,
    ModelHandle, ResourceRevision, TextureHandle,
};
pub use scene::{
    MAX_SHADOW_MAP_RESOLUTION, MIN_SHADOW_MAP_RESOLUTION, SceneDraw, SceneEncoder,
    SceneEnvironment, SceneModelDraw, ScenePacket, ScenePostProcess, SceneShadow,
    SceneValidationError, SceneValidationReport, ShadowLight, ShadowMapSettings, ToneMapper,
};
