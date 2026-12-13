pub mod action;
pub mod animation;
pub mod assets;
pub mod audio;
pub mod behavior;
pub mod camera;
pub mod capture;
pub mod collision3d;
pub mod config;
pub mod controller3d;
pub mod devtools;
pub mod draw;
pub mod engine;
pub mod frame;
pub mod frustum;
pub mod gpu;
mod gpu_post;
pub mod gpu_shader;
pub mod graphics;
pub mod input;
pub mod log;
pub mod manifest;
pub mod math;
pub mod mesh;
pub mod model;
pub mod model_animation;
pub mod model_asset_pack;
#[cfg(feature = "gltf-import")]
pub mod model_gltf;
pub mod model_graphics;
pub mod pathfinding;
pub mod platform;
pub mod prelude;
pub mod registry;
pub mod render3d;
pub mod replay;
#[cfg(feature = "rustv")]
mod rustv;
#[cfg(feature = "rustv")]
pub use rustv::pointer::PointerContact;
pub mod scene;
pub mod scene2d;
pub mod scene3d;
mod sdl;
pub mod settings;
pub mod sidebar_nav;
pub mod storage;
pub mod terrain;
pub mod text;
pub mod typeface;
pub mod visit;
pub mod visual;
#[cfg(target_os = "emscripten")]
mod webgl;
pub mod world3d;

/// Exports SDL's Android shared-library entry point for an application's
/// `fn() -> Result<(), String>` runner. Desktop and browser builds compile no
/// symbol from this macro.
///
/// Android packages load the Rust `cdylib` as `libmain.so` through SDLActivity.
/// Keep ordinary desktop `main` functions as thin callers of the same runner.
#[macro_export]
macro_rules! android_main {
    ($run:path, $application:expr) => {
        #[cfg(target_os = "android")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn SDL_main(
            _argument_count: core::ffi::c_int,
            _arguments: *mut *mut core::ffi::c_char,
        ) -> core::ffi::c_int {
            match $run() {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("{} could not start: {error}", $application);
                    1
                }
            }
        }
    };
}

pub use action::{ActionBinding, ActionInput, ActionMap, ButtonBinding};
pub use animation::{
    RigError, RigJoint, Timer, TransformPose, TransformRig, animation_smoothing, blend_transform,
    pulse,
};
pub use assets::{TextureAsset, TextureLoadLimits};
pub use audio::{Audio, AudioClip, AudioClipCursor, AudioClipPlayback};
pub use behavior::{
    BEHAVIOR_ASSET_VERSION, BEHAVIOR_V1_HEADER, BEHAVIOR_V2_HEADER, BehaviorAsset,
    BehaviorCompileError, BehaviorCompiler, BehaviorDiagnostic, BehaviorDiagnosticSeverity,
    BehaviorEdge, BehaviorEvent, BehaviorGroup, BehaviorHost, BehaviorHostEffect, BehaviorMetadata,
    BehaviorNode, BehaviorNodeFamily, BehaviorNodeKind, BehaviorParseError, BehaviorParseReport,
    BehaviorPort, BehaviorPortDirection, BehaviorPortType, BehaviorProgram,
    BehaviorReferenceCatalog, BehaviorReferenceKind, BehaviorRuntime, BehaviorSourceVersion,
    BehaviorStepReport, BehaviorTraceEvent, BehaviorTracePhase, NoopBehaviorHost, parse_behavior,
    serialize_behavior_v2,
};
pub use camera::{Camera2D, Camera3D, RayHit, cast_grid_ray};
pub use capture::{
    ContactSheetConfig, FrameCapture, read_ppm, write_capture_from_env, write_contact_sheet,
    write_contact_sheet_from_env, write_frame_ppm, write_labeled_capture_from_env,
    write_ppm_pixels,
};
pub use collision3d::{Aabb, Ray3, resolve_aabb_move};
pub use config::{
    EngineConfig, GraphicsBackendKind, GraphicsOverlayResolution, NativeMultisampling,
    SoftwarePresentation, browser_low_power_adapter,
};
pub use controller3d::FirstPersonController;
pub use devtools::{
    DeveloperConsole, DeveloperConsoleConfig, DeveloperConsoleStats, FileWatcher,
    draw_developer_console_overlay,
};
pub use engine::{
    Diagnostics, DrawableExtent, Engine, EngineControl, Game, GraphicsLifecycle,
    GraphicsMaintenance, GraphicsRenderTexture, GraphicsSubmission, GraphicsSubmissionError,
    MAX_GRAPHICS_RENDER_TEXTURE_EDGE, MAX_GRAPHICS_RENDER_TEXTURES, SystemCursor, WindowExtent,
    WindowState,
};
pub use frame::{Bloom, ColorGrade, Frame, FrameBlend, FrameClip, Fxaa, RoundedShadow};
pub use frustum::{Frustum, Plane, transform_aabb};
pub use gpu::{GpuAdapterInfo, NativePresentMode, NativeShaderFormat};
pub use graphics::{
    GraphicsMaterial, GraphicsResourceError, GraphicsResources, MAX_SHADOW_MAP_RESOLUTION,
    MIN_SHADOW_MAP_RESOLUTION, MaterialHandle, MeshHandle, ModelHandle, ResourceRevision,
    SceneDraw, SceneEncoder, SceneEnvironment, SceneModelDraw, ScenePacket, ScenePostProcess,
    SceneShadow, SceneValidationError, SceneValidationReport, ShadowLight, ShadowMapSettings,
    TextureHandle, ToneMapper,
};
pub use input::{
    DEFAULT_GAMEPAD_STICK_DEAD_ZONE, DroppedFile, GAMEPAD_AXIS_COUNT, GAMEPAD_BUTTON_COUNT,
    GAMEPAD_DIGITAL_STICK_THRESHOLD, GAMEPAD_TRIGGER_BUTTON_THRESHOLD, GamepadAxis, GamepadButton,
    Input, KEY_COUNT, Key, MOUSE_BUTTON_COUNT, MouseButton, PHYSICAL_GAMEPAD_BUTTON_COUNT,
    PresentationInput,
};
pub use log::Log;
pub use manifest::{AssetEntry, AssetManifest};
pub use math::{Color, Mat4, Quat, Vec2, Vec3};
pub use mesh::{Mesh, Vertex};
pub use model::{
    MODEL_VALIDATION_ERROR_LIMIT, MODEL_VERTEX_INFLUENCES, ModelAsset, ModelMeshAsset,
    ModelNodeAsset, ModelPrimitiveAsset, ModelValidationDiagnostics, ModelVertex, MorphTargetAsset,
    PbrAlphaMode, PbrMaterialAsset, PbrTextureRef, SkinAsset, TransformTrs,
};
pub use model_animation::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationPlayer,
    AnimationValidationDiagnostics, ModelAnimationError, ModelPose, MorphWeightAnimationTrack,
    PlaybackMode, QuatAnimationTrack, SkinPalette, Vec3AnimationTrack,
};
pub use model_asset_pack::{
    MODEL_ASSET_PACK_EXTENSION, MODEL_ASSET_PACK_VERSION, ModelAssetPackError,
    ModelAssetPackLimits, decode_model_asset_pack, decode_model_asset_pack_with_limits,
    encode_model_asset_pack, encode_model_asset_pack_with_limits, load_model_asset_pack,
    load_model_asset_pack_with_limits, write_model_asset_pack, write_model_asset_pack_with_limits,
};
#[cfg(feature = "gltf-import")]
pub use model_gltf::{
    GltfImageAsset, GltfImportError, GltfImportOptions, GltfImportReport, ImportedGltfModel,
    import_glb,
};
pub use model_graphics::{
    ModelGraphicsBindings, ModelGraphicsError, PbrMaterialBinding, PbrTextureBinding,
    PbrTextureSlot, PreparedModelDraw, prepare_model_draws, prepare_validated_model_draws,
};
pub use pathfinding::{GridPathError, GridPathfinder, GridPoint};
#[cfg(target_os = "android")]
pub use platform::android_external_storage_path;
pub use platform::application_data_path;
pub use registry::{AssetLoadDiagnostics, AssetRegistry};
pub use render3d::{
    AmbientOcclusion, DepthBuffer, DirectionalLight, Fog, HemisphereLight, Material, MeshBatch,
    PointLight, RenderOptions, RenderStats, Renderer3D, SoftwareLighting, SpotLight, TextureFilter,
};
pub use replay::{InputFrame, InputReplay};
pub use scene::{Scene, SceneSignal, SceneStack};
pub use scene2d::{
    Aabb2D, SCENE2D_ASSET_VERSION, SCENE2D_V1_HEADER, Scene2D, Scene2DAssets, Scene2DMoveReport,
    Scene2DRenderLayers, Scene2DRuntime, Scene2DTriggerEvent, SceneAnimation2D, SceneCamera2D,
    SceneCollider2D, ScenePrefab2D, ScenePrefabInstance2D, SceneSprite2D, SceneTexture2D,
    SceneTilemap2D, SceneTrigger2D, Transform2D, draw_scene2d, draw_scene2d_debug,
    draw_scene2d_debug_layers, draw_scene2d_debug_layers_with_camera,
    draw_scene2d_with_camera_and_layers, draw_scene2d_with_layers,
};
pub use scene3d::{MeshInstance, Scene3D, Transform3D};
pub use settings::Settings;
pub use sidebar_nav::{
    SidebarNav, SidebarNavAction, SidebarNavConfig, SidebarNavItem, SidebarNavLayout,
    SidebarNavPresentation, SidebarNavRect, SidebarNavStyle, draw_sidebar_nav,
};
pub use storage::{
    BlockingHttpLanternApiClient, FileStorage, LanternApiClient, LanternApiMethod,
    LanternApiRequest, LanternApiResponse, LanternApiStorage, LocalStorageBackend, MemoryStorage,
    NoopLanternApiClient, STORAGE_NS_APP_STATE, STORAGE_NS_NOTES, STORAGE_NS_SAVES,
    STORAGE_NS_SETTINGS, StorageBackend, StorageDocument, StorageNamespace, StoragePaths,
    StorageProvider, StorageScope,
};
pub use terrain::{HeightField2D, HeightFieldError, TerrainChunk, TerrainChunkConfig};
pub use text::{
    TextAlign, TextFont, TextMetrics, TextStyle, draw_text, draw_text_scaled, draw_text_styled,
    draw_text_wrapped, measure_text, measure_text_styled, measure_text_wrapped,
};
pub use typeface::{TextClip, TrueTypeFont, TrueTypeTextMetrics};
pub use visit::VisitCounter;
pub use visual::{
    SceneAtmosphere, TerrainPatchConfig, VisualAsset, VisualAssetCatalog, VisualCatalogDiagnostics,
    VisualManifest, VisualMaterialCatalog, VisualMaterialDef, VisualMaterialEntry,
    VisualRenderConfig, build_terrain_patch, build_visual_batch, build_visual_graphics_material,
    build_visual_instance, build_visual_material, validate_visual_catalogs,
};
pub use world3d::{
    BobAnimation, DayCycleSample, DayPhase, FlickerAnimation, LevelCatalog, LevelDescriptor,
    LevelId, LevelIdError, LevelLoadCommand, LevelSession, LevelSessionCommand, LevelSessionError,
    LevelSwapCommand, LevelTransitionFade, LevelTransitionFailure, LevelTransitionPhase,
    LevelTransitionState, LevelTransitionTicket, LevelValidationIssue, Particle3D,
    ParticleEmitter3D, ParticleSystem3D, PortalTransition, SaveSlot, ScatterArea, ScatterConfig,
    SpawnHandoff, SpinAnimation, WORLD_RUNTIME_SNAPSHOT_VERSION, WindField3D, World3D,
    WorldAssetBundle, WorldAssetBundlePaths, WorldAssetDependencyReport, WorldBuilder,
    WorldCameraProfile, WorldClock, WorldClockConfig, WorldCollider, WorldCommand,
    WorldControllerConfig, WorldControllerProfile, WorldDebugOverlayConfig, WorldDebugOverlayStats,
    WorldDiagnostics, WorldEntity, WorldEnvironment, WorldEvent, WorldEventKind, WorldFlow,
    WorldFlowEvent, WorldInteractable, WorldLevel, WorldLight, WorldPrefab, WorldPrefabCatalog,
    WorldPrefabCollider, WorldPrefabInteractable, WorldRayHit, WorldRayHitKind, WorldRuntime,
    WorldRuntimeSnapshot, WorldSaveStore, WorldSequence, WorldSequenceStep, WorldSnapshotEntity,
    WorldSnapshotLight, WorldSnapshotMigrationReport, WorldSnapshotMigrationStep,
    WorldSnapshotMigrator, WorldSnapshotRestoreReport, WorldSnapshotSpawn, WorldSpawn, WorldState,
    WorldStateValue, WorldStaticGeometry, WorldStaticGeometryKind, WorldStaticMesh,
    WorldStaticVisual, WorldTerrain, WorldTerrainHeight, WorldTransition, WorldTransitionKind,
    WorldTransitionState, WorldTrigger, bob_transform, build_world_selection_marker,
    camera_center_ray, collider_for_entity, default_world_render_config, draw_world_debug_overlay,
    flicker_light, player_world_bounds, player_world_bounds_for_eye_height, raycast_world,
    raycast_world_colliders, raycast_world_entities, scatter_world_entities,
    selection_marker_transform, spin_transform, update_first_person_in_world,
    world_position_blocked,
};
