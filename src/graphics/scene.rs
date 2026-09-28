use std::error::Error;
use std::fmt;
use std::sync::Arc;

use crate::{
    Color, DirectionalLight, Fog, Frustum, HemisphereLight, Mat4, ModelGraphicsBindings,
    ModelGraphicsError, ModelPose, PbrMaterialBinding, PbrTextureRef, PbrTextureSlot, PointLight,
    SpotLight, Vec3, prepare_validated_model_draws,
};

use super::resources::GraphicsResourceStamp;
use super::{
    GraphicsResources, MaterialHandle, MeshHandle, ModelHandle, ResourceRevision, TextureHandle,
};

/// Smallest shadow-map edge accepted by [`ShadowMapSettings`].
pub const MIN_SHADOW_MAP_RESOLUTION: u32 = 64;

/// Largest shadow-map edge accepted by [`ShadowMapSettings`].
///
/// Hardware backends may impose a lower device-specific limit and report it
/// when the shadow target is allocated.
pub const MAX_SHADOW_MAP_RESOLUTION: u32 = 8_192;

/// Filmic curve applied when a scene opts into native HDR post-processing.
///
/// Both curves consume linear HDR color. [`Self::Aces`] preserves more
/// highlight color and contrast, while [`Self::Reinhard`] produces a softer,
/// lower-contrast shoulder that is useful for brightly lit scenes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToneMapper {
    Reinhard,
    #[default]
    Aces,
}

/// Backend-neutral controls for the native HDR presentation pass.
///
/// Supplying this through [`SceneEncoder::set_post_process`] makes native
/// backends shade the 3D scene into a linear floating-point target before
/// presentation. CPU overlays are composited after the pass, so their colors
/// and text are not tone-mapped or blurred. Software renderers may ignore this
/// optional request until they implement an equivalent HDR path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenePostProcess {
    /// Exposure compensation in photographic stops. Zero is neutral.
    pub exposure_ev: f32,
    pub tone_mapper: ToneMapper,
    /// Strength of thresholded, single-pass highlight bloom in `0..=4`.
    pub bloom_intensity: f32,
    /// Linear scene value above which pixels contribute to bloom.
    pub bloom_threshold: f32,
    /// Edge darkening strength in `0..=1`.
    pub vignette_intensity: f32,
    /// Shape exponent in `0.25..=4`; larger values keep the center clearer.
    pub vignette_roundness: f32,
    /// Monochromatic film-grain strength in `0..=1`.
    pub grain_intensity: f32,
    /// Finite, application-controlled phase for deterministic or animated grain.
    pub grain_seed: f32,
}

impl Default for ScenePostProcess {
    fn default() -> Self {
        Self {
            exposure_ev: 0.0,
            tone_mapper: ToneMapper::Aces,
            bloom_intensity: 0.08,
            bloom_threshold: 1.0,
            vignette_intensity: 0.12,
            vignette_roundness: 1.4,
            grain_intensity: 0.012,
            grain_seed: 0.0,
        }
    }
}

/// The scene light whose direct contribution is attenuated by a shadow map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowLight {
    /// The single directional light in [`SceneEnvironment`].
    Directional,
    /// A spotlight at the given stable environment-array index.
    SpotLight(usize),
}

/// Quality and artifact-control settings for one scene shadow map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowMapSettings {
    /// Width and height of the square depth map in pixels.
    pub resolution: u32,
    /// Constant receiver-depth offset in normalized shadow depth.
    pub depth_bias: f32,
    /// Extra receiver-depth offset at grazing surface angles.
    pub normal_bias: f32,
    /// Shadow opacity in the inclusive `0..=1` range.
    pub strength: f32,
}

impl Default for ShadowMapSettings {
    fn default() -> Self {
        Self {
            resolution: 1_024,
            depth_bias: 0.0015,
            normal_bias: 0.0025,
            strength: 0.85,
        }
    }
}

/// One backend-neutral shadow-map request for a [`ScenePacket`].
///
/// The game supplies the light-space view-projection matrix because it owns
/// the desired shadow volume. Directional lights normally use an orthographic
/// volume around the visible play area; spotlights normally use a perspective
/// projection matching the referenced cone. Lantern remaps the existing
/// OpenGL-style `-w..w` clip depth to the GPU's `0..w` range in its handwritten
/// native shaders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneShadow {
    pub light: ShadowLight,
    pub light_view_projection: Mat4,
    pub settings: ShadowMapSettings,
}

impl SceneShadow {
    pub const fn new(
        light: ShadowLight,
        light_view_projection: Mat4,
        settings: ShadowMapSettings,
    ) -> Self {
        Self {
            light,
            light_view_projection,
            settings,
        }
    }

    pub fn directional(light_view_projection: Mat4) -> Self {
        Self::new(
            ShadowLight::Directional,
            light_view_projection,
            ShadowMapSettings::default(),
        )
    }

    pub fn spot_light(light_index: usize, light_view_projection: Mat4) -> Self {
        Self::new(
            ShadowLight::SpotLight(light_index),
            light_view_projection,
            ShadowMapSettings::default(),
        )
    }
}

/// Frame-wide render state shared by every draw in a [`ScenePacket`].
#[derive(Clone, Debug, PartialEq)]
pub struct SceneEnvironment {
    pub clear_color: Color,
    pub directional_light: Option<DirectionalLight>,
    pub ambient_light: Option<HemisphereLight>,
    pub fog: Option<Fog>,
    pub point_lights: Vec<PointLight>,
    pub spot_lights: Vec<SpotLight>,
}

impl Default for SceneEnvironment {
    fn default() -> Self {
        Self {
            clear_color: Color::BLACK,
            directional_light: Some(DirectionalLight::default()),
            ambient_light: None,
            fog: None,
            point_lights: Vec::new(),
            spot_lights: Vec::new(),
        }
    }
}

/// One indexed-mesh submission in a scene packet.
///
/// `submission_index` is assigned monotonically by [`SceneEncoder`]. Backends
/// must preserve packet order unless a later API explicitly marks a group as
/// order-independent; even opaque coplanar draws can depend on submission
/// order with a strict depth comparison.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneDraw {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
    pub transform: Mat4,
    /// Per-instance UV multiplier composed with the material's UV scale.
    pub uv_scale: crate::Vec2,
    pub submission_index: u64,
    pub mesh_revision: ResourceRevision,
    pub material_revision: ResourceRevision,
    /// Revision of the legacy `GraphicsMaterial::texture` base-color slot.
    pub texture_revision: Option<ResourceRevision>,
    pub normal_texture_revision: Option<ResourceRevision>,
    pub orm_texture_revision: Option<ResourceRevision>,
    pub emissive_texture_revision: Option<ResourceRevision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneDrawResourceIdentity {
    mesh: MeshHandle,
    material: MaterialHandle,
    mesh_revision: ResourceRevision,
    material_revision: ResourceRevision,
    texture_revision: Option<ResourceRevision>,
    normal_texture_revision: Option<ResourceRevision>,
    orm_texture_revision: Option<ResourceRevision>,
    emissive_texture_revision: Option<ResourceRevision>,
}

impl From<&SceneDraw> for SceneDrawResourceIdentity {
    fn from(draw: &SceneDraw) -> Self {
        Self {
            mesh: draw.mesh,
            material: draw.material,
            mesh_revision: draw.mesh_revision,
            material_revision: draw.material_revision,
            texture_revision: draw.texture_revision,
            normal_texture_revision: draw.normal_texture_revision,
            orm_texture_revision: draw.orm_texture_revision,
            emissive_texture_revision: draw.emissive_texture_revision,
        }
    }
}

/// One animated model primitive captured in a scene packet.
///
/// Immutable geometry and material factors remain in the revisioned
/// [`crate::ModelAsset`] registered under `model`. Per-frame deformation data
/// is owned through [`Arc`] so queued packets never borrow a transient pose.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneModelDraw {
    pub model: ModelHandle,
    pub model_revision: ResourceRevision,
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
    pub material: Option<usize>,
    pub material_binding: PbrMaterialBinding,
    pub transform: Mat4,
    pub skin_palette: Option<Arc<[Mat4]>>,
    pub morph_weights: Arc<[f32]>,
    pub submission_index: u64,
}

impl SceneModelDraw {
    pub fn is_skinned(&self) -> bool {
        self.skin_palette.is_some()
    }
}

/// An owned, validated, deterministic list of scene draws.
///
/// A packet contains handles rather than copied mesh and texture data. Keep its
/// corresponding [`GraphicsResources`] alive until the backend has encoded the
/// packet, and call [`Self::validate`] if resources may have changed since the
/// packet was built.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenePacket {
    view_projection: Mat4,
    view_position: Option<Vec3>,
    environment: SceneEnvironment,
    post_process: Option<ScenePostProcess>,
    shadow: Option<SceneShadow>,
    draws: Vec<SceneDraw>,
    /// Packet-local results of the encoder's existing conservative bounds tests.
    /// Kept separate from public draws so submission/resource identity is unchanged.
    static_pass_visibility: Vec<DrawPassVisibility>,
    model_draws: Vec<SceneModelDraw>,
    validated_resources: Option<GraphicsResourceStamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DrawPassVisibility(u8);

impl DrawPassVisibility {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const COLOR: Self = Self(1);
    pub(crate) const SHADOW: Self = Self(2);
    pub(crate) const BOTH: Self = Self(3);

    const fn new(color: bool, shadow: bool) -> Self {
        Self(color as u8 | ((shadow as u8) << 1))
    }

    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) const fn allows(self, pass: Self) -> bool {
        self.0 & pass.0 != 0
    }
}

impl ScenePacket {
    pub fn view_projection(&self) -> Mat4 {
        self.view_projection
    }

    pub fn view_position(&self) -> Option<Vec3> {
        self.view_position
    }

    pub fn environment(&self) -> &SceneEnvironment {
        &self.environment
    }

    /// Optional native HDR and presentation treatment for this packet.
    pub fn post_process(&self) -> Option<ScenePostProcess> {
        self.post_process
    }

    pub fn shadow(&self) -> Option<SceneShadow> {
        self.shadow
    }

    /// Returns draws in their original submission order.
    pub fn draws(&self) -> &[SceneDraw] {
        &self.draws
    }

    pub(crate) fn static_pass_visibility(&self) -> &[DrawPassVisibility] {
        &self.static_pass_visibility
    }

    /// Returns animated model primitives in model-encoding order.
    ///
    /// Use each draw's `submission_index` when interleaving these with legacy
    /// [`SceneDraw`] records in a backend.
    pub fn model_draws(&self) -> &[SceneModelDraw] {
        &self.model_draws
    }

    pub fn len(&self) -> usize {
        self.draws.len() + self.model_draws.len()
    }

    pub fn is_empty(&self) -> bool {
        self.draws.is_empty() && self.model_draws.is_empty()
    }

    /// Revalidates this packet against a resource registry.
    ///
    /// Handles are scoped to the registry that created them. Validation also
    /// catches resources removed after the packet was encoded.
    pub fn validate(&self, resources: &GraphicsResources) -> Result<(), SceneValidationReport> {
        if self.validated_resources == Some(resources.validation_stamp()) {
            return Ok(());
        }
        self.validate_uncached(resources)
    }

    fn validate_uncached(
        &self,
        resources: &GraphicsResources,
    ) -> Result<(), SceneValidationReport> {
        let mut errors = Vec::new();
        validate_view(self, &mut errors);
        validate_environment(&self.environment, &mut errors);
        validate_post_process(self.post_process, &mut errors);
        validate_shadow(self.shadow, &self.environment, &mut errors);

        let mut last_valid_static_resources = None;
        for (draw_index, draw) in self.draws.iter().enumerate() {
            if !mat4_finite(draw.transform) {
                errors.push(SceneValidationError::NonFiniteTransform { draw_index });
            }
            let draw_uv_scale_valid = draw.uv_scale.x.is_finite()
                && draw.uv_scale.y.is_finite()
                && draw.uv_scale.x > 0.0
                && draw.uv_scale.y > 0.0;
            if !draw_uv_scale_valid {
                errors.push(SceneValidationError::InvalidUvScale { draw_index });
            }
            let resource_identity = SceneDrawResourceIdentity::from(draw);
            if let Some((previous_identity, material)) = last_valid_static_resources
                && previous_identity == resource_identity
            {
                validate_composed_uv_scale(
                    draw_index,
                    draw.uv_scale,
                    material,
                    draw_uv_scale_valid,
                    &mut errors,
                );
                continue;
            }
            let mut static_resources_valid = true;
            match resources.mesh_revision(draw.mesh) {
                None => {
                    static_resources_valid = false;
                    errors.push(SceneValidationError::MissingMesh {
                        draw_index,
                        handle: draw.mesh,
                    });
                }
                Some(current) if current != draw.mesh_revision => {
                    static_resources_valid = false;
                    errors.push(SceneValidationError::StaleMesh {
                        draw_index,
                        handle: draw.mesh,
                        encoded: draw.mesh_revision,
                        current,
                    });
                }
                Some(_) => {}
            }
            let Some(current_material_revision) = resources.material_revision(draw.material) else {
                last_valid_static_resources = None;
                errors.push(SceneValidationError::MissingMaterial {
                    draw_index,
                    handle: draw.material,
                });
                continue;
            };
            if current_material_revision != draw.material_revision {
                last_valid_static_resources = None;
                errors.push(SceneValidationError::StaleMaterial {
                    draw_index,
                    handle: draw.material,
                    encoded: draw.material_revision,
                    current: current_material_revision,
                });
                continue;
            }
            let Some(material) = resources.material(draw.material) else {
                last_valid_static_resources = None;
                errors.push(SceneValidationError::MissingMaterial {
                    draw_index,
                    handle: draw.material,
                });
                continue;
            };
            validate_composed_uv_scale(
                draw_index,
                draw.uv_scale,
                material,
                draw_uv_scale_valid,
                &mut errors,
            );
            for (texture, encoded_revision) in [
                (material.texture, draw.texture_revision),
                (material.normal_texture, draw.normal_texture_revision),
                (material.orm_texture, draw.orm_texture_revision),
                (material.emissive_texture, draw.emissive_texture_revision),
            ] {
                let Some(texture) = texture else {
                    continue;
                };
                match resources.texture_revision(texture) {
                    None => {
                        static_resources_valid = false;
                        errors.push(SceneValidationError::MissingTexture {
                            draw_index,
                            material: draw.material,
                            texture,
                        });
                    }
                    Some(current) if Some(current) != encoded_revision => {
                        static_resources_valid = false;
                        errors.push(SceneValidationError::StaleTexture {
                            draw_index,
                            handle: texture,
                            encoded: encoded_revision.unwrap_or(ResourceRevision::INVALID),
                            current,
                        });
                    }
                    Some(_) => {}
                }
            }
            last_valid_static_resources =
                static_resources_valid.then_some((resource_identity, material));
        }

        for (model_draw_index, draw) in self.model_draws.iter().enumerate() {
            validate_model_draw(model_draw_index, draw, resources, &mut errors);
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(SceneValidationReport { errors })
        }
    }
}

/// Builds a [`ScenePacket`] without exposing backend-specific command objects.
///
/// Draw methods intentionally do not fail immediately. [`Self::finish`]
/// validates the complete packet and returns every error in deterministic
/// field/draw order, which makes asset diagnostics useful in tools and tests.
#[derive(Clone, Copy)]
struct EncodedStaticResources {
    mesh: MeshHandle,
    material: MaterialHandle,
    bounds: Option<crate::Aabb>,
    mesh_revision: ResourceRevision,
    material_revision: ResourceRevision,
    texture_revision: Option<ResourceRevision>,
    normal_texture_revision: Option<ResourceRevision>,
    orm_texture_revision: Option<ResourceRevision>,
    emissive_texture_revision: Option<ResourceRevision>,
    material_uv_scale: Option<crate::Vec2>,
    missing_textures: [Option<TextureHandle>; 4],
}

const STATIC_RESOURCE_CACHE_SIZE: usize = 16;

fn static_resource_cache_index(mesh: MeshHandle, material: MaterialHandle) -> usize {
    // Arena slots are dense and often advance in similar manifest order. Use
    // the high bits of a multiplicative mix so correlated low slot bits do not
    // collapse into one direct-mapped entry.
    let mesh = mesh.slot().wrapping_mul(0x9e37_79b9);
    let material = material.slot().rotate_left(16);
    ((mesh ^ material) >> (u32::BITS - STATIC_RESOURCE_CACHE_SIZE.ilog2())) as usize
}

pub struct SceneEncoder<'a> {
    resources: &'a GraphicsResources,
    packet: ScenePacket,
    next_submission_index: u64,
    view_frustum: Option<Frustum>,
    shadow_frustum: Option<Frustum>,
    static_resource_cache: [Option<EncodedStaticResources>; STATIC_RESOURCE_CACHE_SIZE],
    static_validation_errors: Vec<SceneValidationError>,
}

impl<'a> SceneEncoder<'a> {
    pub fn new(resources: &'a GraphicsResources) -> Self {
        Self::with_capacity(resources, 0)
    }

    pub fn with_capacity(resources: &'a GraphicsResources, draw_capacity: usize) -> Self {
        Self {
            resources,
            packet: ScenePacket {
                view_projection: Mat4::IDENTITY,
                view_position: None,
                environment: SceneEnvironment::default(),
                post_process: None,
                shadow: None,
                draws: Vec::with_capacity(draw_capacity),
                static_pass_visibility: Vec::with_capacity(draw_capacity),
                model_draws: Vec::new(),
                validated_resources: None,
            },
            next_submission_index: 0,
            view_frustum: None,
            shadow_frustum: None,
            static_resource_cache: [None; STATIC_RESOURCE_CACHE_SIZE],
            static_validation_errors: Vec::new(),
        }
    }

    pub fn set_view(&mut self, view_projection: Mat4, view_position: Option<Vec3>) -> &mut Self {
        if self.packet.view_projection != view_projection {
            // Existing draws use the final packet camera at execution time. Their
            // earlier bounds classification must not survive a camera replacement.
            self.packet
                .static_pass_visibility
                .fill(DrawPassVisibility::BOTH);
        }
        self.packet.view_projection = view_projection;
        self.packet.view_position = view_position;
        if self.view_frustum.is_some() {
            self.view_frustum = Some(Frustum::from_matrix(view_projection));
        }
        self
    }

    /// Enables view-frustum filtering for subsequent static-mesh draws.
    ///
    /// Culling is opt-in because a packet may intentionally contain off-camera
    /// geometry for a shadow pass. When the packet has a shadow map, culling
    /// retains geometry intersecting either the view or light frustum. The
    /// color pass can omit complete off-camera instance runs, while the shadow
    /// pass keeps silhouettes that can reach the visible scene. Mixed runs stay
    /// conservative and use the same instance stream and submission order.
    pub fn set_frustum_culling(&mut self, enabled: bool) -> &mut Self {
        self.view_frustum = enabled.then(|| Frustum::from_matrix(self.packet.view_projection));
        self.shadow_frustum = if enabled {
            self.packet
                .shadow
                .map(|shadow| Frustum::from_matrix(shadow.light_view_projection))
        } else {
            None
        };
        self
    }

    pub fn set_environment(&mut self, environment: SceneEnvironment) -> &mut Self {
        self.packet.environment = environment;
        self
    }

    /// Enables or disables native HDR post-processing for the packet.
    ///
    /// `None` is the compatibility default and preserves direct swapchain
    /// rendering. Passing `Some` requests an RGBA16F scene target followed by
    /// the selected filmic curve and presentation effects.
    pub fn set_post_process(&mut self, post_process: Option<ScenePostProcess>) -> &mut Self {
        self.packet.post_process = post_process;
        self
    }

    pub fn set_clear_color(&mut self, color: Color) -> &mut Self {
        self.packet.environment.clear_color = color;
        self
    }

    pub fn set_directional_light(&mut self, light: Option<DirectionalLight>) -> &mut Self {
        self.packet.environment.directional_light = light;
        self
    }

    pub fn set_ambient_light(&mut self, light: Option<HemisphereLight>) -> &mut Self {
        self.packet.environment.ambient_light = light;
        self
    }

    pub fn set_fog(&mut self, fog: Option<Fog>) -> &mut Self {
        self.packet.environment.fog = fog;
        self
    }

    pub fn set_point_lights(&mut self, lights: &[PointLight]) -> &mut Self {
        self.packet.environment.point_lights.clear();
        self.packet
            .environment
            .point_lights
            .extend_from_slice(lights);
        self
    }

    pub fn set_spot_lights(&mut self, lights: &[SpotLight]) -> &mut Self {
        self.packet.environment.spot_lights.clear();
        self.packet
            .environment
            .spot_lights
            .extend_from_slice(lights);
        self
    }

    /// Enables or disables the packet's single reusable shadow-map pass.
    pub fn set_shadow(&mut self, shadow: Option<SceneShadow>) -> &mut Self {
        if self.packet.shadow != shadow {
            self.packet
                .static_pass_visibility
                .fill(DrawPassVisibility::BOTH);
        }
        self.packet.shadow = shadow;
        self.shadow_frustum = if self.view_frustum.is_some() {
            shadow.map(|shadow| Frustum::from_matrix(shadow.light_view_projection))
        } else {
            None
        };
        self
    }

    pub fn draw(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        transform: Mat4,
    ) -> &mut Self {
        self.draw_internal(mesh, material, transform, None, crate::Vec2::new(1.0, 1.0))
    }

    /// Records a static draw whose exact world-space bounds were retained by
    /// the caller alongside immutable geometry.
    ///
    /// Frustum behavior is identical to [`Self::draw`], including the union of
    /// camera and shadow visibility. Supplying the already-transformed bounds
    /// avoids rebuilding the same eight-corner enclosure for every camera and
    /// frame. Callers must rotate their cache identity whenever geometry or
    /// transform changes.
    pub fn draw_with_world_bounds(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        transform: Mat4,
        world_bounds: crate::Aabb,
    ) -> &mut Self {
        self.draw_internal(
            mesh,
            material,
            transform,
            Some(world_bounds),
            crate::Vec2::new(1.0, 1.0),
        )
    }

    fn draw_internal(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        transform: Mat4,
        supplied_world_bounds: Option<crate::Aabb>,
        uv_scale: crate::Vec2,
    ) -> &mut Self {
        let resolved = self.resolve_static_resources(mesh, material);
        self.draw_resolved_internal(transform, supplied_world_bounds, uv_scale, resolved)
    }

    fn resolve_static_resources(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
    ) -> EncodedStaticResources {
        // Static architecture revisits a compact visual catalog even when draw
        // order prevents adjacent instance runs. The encoder's immutable
        // resource borrow guarantees these values cannot change during its
        // lifetime, so a tiny exact direct-mapped cache avoids repeated arena
        // and material-texture probes without weakening generational identity.
        let cache_index = static_resource_cache_index(mesh, material);
        self.static_resource_cache[cache_index]
            .filter(|resolved| resolved.mesh == mesh && resolved.material == material)
            .unwrap_or_else(|| {
                let material_resource = self.resources.material(material);
                let resolved = EncodedStaticResources {
                    mesh,
                    material,
                    bounds: self.resources.mesh_bounds(mesh),
                    mesh_revision: self
                        .resources
                        .mesh_revision(mesh)
                        .unwrap_or(ResourceRevision::INVALID),
                    material_revision: self
                        .resources
                        .material_revision(material)
                        .unwrap_or(ResourceRevision::INVALID),
                    texture_revision: material_resource
                        .and_then(|material| material.texture)
                        .and_then(|texture| self.resources.texture_revision(texture)),
                    normal_texture_revision: material_resource
                        .and_then(|material| material.normal_texture)
                        .and_then(|texture| self.resources.texture_revision(texture)),
                    orm_texture_revision: material_resource
                        .and_then(|material| material.orm_texture)
                        .and_then(|texture| self.resources.texture_revision(texture)),
                    emissive_texture_revision: material_resource
                        .and_then(|material| material.emissive_texture)
                        .and_then(|texture| self.resources.texture_revision(texture)),
                    material_uv_scale: material_resource.map(|material| material.uv_scale),
                    missing_textures: material_resource.map_or([None; 4], |material| {
                        [
                            material.texture,
                            material.normal_texture,
                            material.orm_texture,
                            material.emissive_texture,
                        ]
                        .map(|texture| {
                            texture
                                .filter(|handle| self.resources.texture_revision(*handle).is_none())
                        })
                    }),
                };
                self.static_resource_cache[cache_index] = Some(resolved);
                resolved
            })
    }

    fn draw_resolved_internal(
        &mut self,
        transform: Mat4,
        supplied_world_bounds: Option<crate::Aabb>,
        uv_scale: crate::Vec2,
        resolved: EncodedStaticResources,
    ) -> &mut Self {
        let mut pass_visibility = DrawPassVisibility::BOTH;
        if let Some(view_frustum) = self.view_frustum
            && let Some(bounds) = resolved.bounds
        {
            // Resolve world bounds once. The main and shadow frusta inspect
            // the same model transform, so recomputing its enclosure for each
            // plane set only duplicates per-instance submission work.
            let world_bounds =
                supplied_world_bounds.unwrap_or_else(|| crate::transform_aabb(bounds, transform));
            let visible_to_view = view_frustum.intersects_aabb(world_bounds);
            let visible_to_shadow = self
                .shadow_frustum
                .is_some_and(|frustum| frustum.intersects_aabb(world_bounds));
            if !visible_to_view && !visible_to_shadow {
                return self;
            }
            pass_visibility = DrawPassVisibility::new(visible_to_view, visible_to_shadow);
        }
        let draw_index = self.packet.draws.len();
        let draw = SceneDraw {
            mesh: resolved.mesh,
            material: resolved.material,
            transform,
            uv_scale,
            submission_index: self.next_submission_index,
            mesh_revision: resolved.mesh_revision,
            material_revision: resolved.material_revision,
            texture_revision: resolved.texture_revision,
            normal_texture_revision: resolved.normal_texture_revision,
            orm_texture_revision: resolved.orm_texture_revision,
            emissive_texture_revision: resolved.emissive_texture_revision,
        };
        validate_encoded_static_draw(
            draw_index,
            &draw,
            resolved,
            &mut self.static_validation_errors,
        );
        self.packet.draws.push(draw);
        self.packet.static_pass_visibility.push(pass_visibility);
        self.next_submission_index = self.next_submission_index.saturating_add(1);
        self
    }

    /// Captures every primitive of one animated model instance.
    ///
    /// Model geometry is retained by revisioned handle. Skin palettes and
    /// morph weights are sampled from `pose` now and owned by the packet, so a
    /// caller may immediately advance or replace the pose after this returns.
    pub fn draw_model(
        &mut self,
        model: ModelHandle,
        bindings: &ModelGraphicsBindings,
        pose: &ModelPose,
        world_transform: Mat4,
    ) -> Result<&mut Self, ModelGraphicsError> {
        let asset = self
            .resources
            .model(model)
            .ok_or(ModelGraphicsError::InvalidModelHandle(model))?;
        let revision = self
            .resources
            .model_revision(model)
            .ok_or(ModelGraphicsError::InvalidModelHandle(model))?;
        bindings.validate_for_model(asset, self.resources)?;
        let prepared = prepare_validated_model_draws(asset, pose, world_transform)?;
        self.packet.model_draws.reserve(prepared.len());
        for draw in prepared {
            let material_binding = draw
                .material
                .and_then(|material| bindings.material(material))
                .unwrap_or_default();
            self.packet.model_draws.push(SceneModelDraw {
                model,
                model_revision: revision,
                node: draw.node,
                mesh: draw.mesh,
                primitive: draw.primitive,
                material: draw.material,
                material_binding,
                transform: draw.transform,
                skin_palette: draw.skin_palette,
                morph_weights: draw.morph_weights,
                submission_index: self.next_submission_index,
            });
            self.next_submission_index = self.next_submission_index.saturating_add(1);
        }
        Ok(self)
    }

    /// Records one draw with an additional per-instance UV multiplier.
    pub fn draw_tiled(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        transform: Mat4,
        uv_scale: crate::Vec2,
    ) -> &mut Self {
        self.draw_internal(mesh, material, transform, None, uv_scale)
    }

    /// Tiled counterpart to [`Self::draw_with_world_bounds`].
    pub fn draw_tiled_with_world_bounds(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        transform: Mat4,
        uv_scale: crate::Vec2,
        world_bounds: crate::Aabb,
    ) -> &mut Self {
        self.draw_internal(mesh, material, transform, Some(world_bounds), uv_scale)
    }

    pub fn draw_batch(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        transforms: impl IntoIterator<Item = Mat4>,
    ) -> &mut Self {
        let resolved = self.resolve_static_resources(mesh, material);
        let transforms = transforms.into_iter();
        let uv_scale = crate::Vec2::new(1.0, 1.0);
        let common_state_valid = resolved.mesh_revision != ResourceRevision::INVALID
            && resolved.material_revision != ResourceRevision::INVALID
            && resolved.material_uv_scale.is_some_and(|material_uv_scale| {
                material_uv_scale.x.is_finite()
                    && material_uv_scale.y.is_finite()
                    && material_uv_scale.x > 0.0
                    && material_uv_scale.y > 0.0
            })
            && resolved.missing_textures.iter().all(Option::is_none);
        if self.view_frustum.is_none() && common_state_valid {
            // A caller that has already classified a homogeneous batch can
            // disable generic frustum work around this call. Resolve and
            // validate its immutable resource/UV state once, then retain only
            // the transform-finiteness check that genuinely varies per draw.
            // This keeps the strict packet error contract while avoiding the
            // same resource checks for thousands of vegetation instances.
            self.packet.draws.reserve(transforms.size_hint().0);
            self.packet
                .static_pass_visibility
                .reserve(transforms.size_hint().0);
            for transform in transforms {
                let draw_index = self.packet.draws.len();
                if !mat4_finite(transform) {
                    self.static_validation_errors
                        .push(SceneValidationError::NonFiniteTransform { draw_index });
                }
                self.packet.draws.push(SceneDraw {
                    mesh: resolved.mesh,
                    material: resolved.material,
                    transform,
                    uv_scale,
                    submission_index: self.next_submission_index,
                    mesh_revision: resolved.mesh_revision,
                    material_revision: resolved.material_revision,
                    texture_revision: resolved.texture_revision,
                    normal_texture_revision: resolved.normal_texture_revision,
                    orm_texture_revision: resolved.orm_texture_revision,
                    emissive_texture_revision: resolved.emissive_texture_revision,
                });
                self.packet
                    .static_pass_visibility
                    .push(DrawPassVisibility::BOTH);
                self.next_submission_index = self.next_submission_index.saturating_add(1);
            }
            return self;
        }
        for transform in transforms {
            self.draw_resolved_internal(transform, None, uv_scale, resolved);
        }
        self
    }

    /// Records a homogeneous batch whose exact world-space bounds were
    /// retained alongside each immutable transform.
    ///
    /// This is the batched counterpart to [`Self::draw_with_world_bounds`].
    /// Input order and submission indices are preserved exactly, while the
    /// shared mesh and material are resolved only once for the complete batch.
    pub fn draw_batch_with_world_bounds(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        draws: impl IntoIterator<Item = (Mat4, crate::Aabb)>,
    ) -> &mut Self {
        let resolved = self.resolve_static_resources(mesh, material);
        for (transform, world_bounds) in draws {
            self.draw_resolved_internal(
                transform,
                Some(world_bounds),
                crate::Vec2::new(1.0, 1.0),
                resolved,
            );
        }
        self
    }

    /// Tiled counterpart to [`Self::draw_batch_with_world_bounds`].
    ///
    /// Each tuple contains the immutable transform, its per-instance UV
    /// multiplier, and its exact retained world-space bounds.
    pub fn draw_tiled_batch_with_world_bounds(
        &mut self,
        mesh: MeshHandle,
        material: MaterialHandle,
        draws: impl IntoIterator<Item = (Mat4, crate::Vec2, crate::Aabb)>,
    ) -> &mut Self {
        let resolved = self.resolve_static_resources(mesh, material);
        for (transform, uv_scale, world_bounds) in draws {
            self.draw_resolved_internal(transform, Some(world_bounds), uv_scale, resolved);
        }
        self
    }

    pub fn finish(self) -> Result<ScenePacket, SceneValidationReport> {
        let SceneEncoder {
            resources,
            mut packet,
            static_validation_errors,
            ..
        } = self;
        let mut errors = Vec::new();
        debug_assert_eq!(packet.draws.len(), packet.static_pass_visibility.len());
        validate_view(&packet, &mut errors);
        validate_environment(&packet.environment, &mut errors);
        validate_post_process(packet.post_process, &mut errors);
        validate_shadow(packet.shadow, &packet.environment, &mut errors);
        errors.extend(static_validation_errors);
        for (model_draw_index, draw) in packet.model_draws.iter().enumerate() {
            validate_model_draw(model_draw_index, draw, resources, &mut errors);
        }
        #[cfg(test)]
        assert_eq!(
            errors,
            packet
                .validate_uncached(resources)
                .err()
                .map(SceneValidationReport::into_errors)
                .unwrap_or_default(),
            "incremental encoder validation diverged from a full packet validation"
        );
        if !errors.is_empty() {
            return Err(SceneValidationReport { errors });
        }
        packet.validated_resources = Some(resources.validation_stamp());
        Ok(packet)
    }
}

/// One validation failure at a stable scene or draw location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneValidationError {
    NonFiniteViewProjection,
    NonFiniteViewPosition,
    InvalidDirectionalLight {
        field: &'static str,
    },
    InvalidAmbientLight {
        field: &'static str,
    },
    InvalidFog {
        field: &'static str,
    },
    InvalidPointLight {
        light_index: usize,
        field: &'static str,
    },
    InvalidSpotLight {
        light_index: usize,
        field: &'static str,
    },
    InvalidShadow {
        field: &'static str,
    },
    InvalidPostProcess {
        field: &'static str,
    },
    MissingDirectionalShadowLight,
    MissingSpotShadowLight {
        light_index: usize,
        light_count: usize,
    },
    NonFiniteTransform {
        draw_index: usize,
    },
    InvalidUvScale {
        draw_index: usize,
    },
    InvalidComposedUvScale {
        draw_index: usize,
    },
    MissingMesh {
        draw_index: usize,
        handle: MeshHandle,
    },
    MissingModel {
        model_draw_index: usize,
        handle: ModelHandle,
    },
    StaleModel {
        model_draw_index: usize,
        handle: ModelHandle,
        encoded: ResourceRevision,
        current: ResourceRevision,
    },
    InvalidModelPrimitive {
        model_draw_index: usize,
    },
    InvalidModelDeformation {
        model_draw_index: usize,
        field: &'static str,
    },
    InvalidModelTextureBinding {
        model_draw_index: usize,
        material: usize,
        slot: PbrTextureSlot,
    },
    MissingModelTexture {
        model_draw_index: usize,
        material: usize,
        slot: PbrTextureSlot,
        texture: TextureHandle,
    },
    StaleModelTexture {
        model_draw_index: usize,
        material: usize,
        slot: PbrTextureSlot,
        texture: TextureHandle,
        encoded: ResourceRevision,
        current: ResourceRevision,
    },
    MissingMaterial {
        draw_index: usize,
        handle: MaterialHandle,
    },
    MissingTexture {
        draw_index: usize,
        material: MaterialHandle,
        texture: TextureHandle,
    },
    StaleMesh {
        draw_index: usize,
        handle: MeshHandle,
        encoded: ResourceRevision,
        current: ResourceRevision,
    },
    StaleMaterial {
        draw_index: usize,
        handle: MaterialHandle,
        encoded: ResourceRevision,
        current: ResourceRevision,
    },
    StaleTexture {
        draw_index: usize,
        handle: TextureHandle,
        encoded: ResourceRevision,
        current: ResourceRevision,
    },
}

impl fmt::Display for SceneValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteViewProjection => write!(formatter, "view-projection is not finite"),
            Self::NonFiniteViewPosition => write!(formatter, "view position is not finite"),
            Self::InvalidDirectionalLight { field } => {
                write!(formatter, "directional light has invalid {field}")
            }
            Self::InvalidAmbientLight { field } => {
                write!(formatter, "ambient light has invalid {field}")
            }
            Self::InvalidFog { field } => write!(formatter, "fog has invalid {field}"),
            Self::InvalidPointLight { light_index, field } => {
                write!(formatter, "point light {light_index} has invalid {field}")
            }
            Self::InvalidSpotLight { light_index, field } => {
                write!(formatter, "spot light {light_index} has invalid {field}")
            }
            Self::InvalidShadow { field } => {
                write!(formatter, "scene shadow has invalid {field}")
            }
            Self::InvalidPostProcess { field } => {
                write!(formatter, "scene post-process has invalid {field}")
            }
            Self::MissingDirectionalShadowLight => {
                formatter.write_str("scene shadow selects a missing directional light")
            }
            Self::MissingSpotShadowLight {
                light_index,
                light_count,
            } => write!(
                formatter,
                "scene shadow selects spot light {light_index}, but only {light_count} exist"
            ),
            Self::NonFiniteTransform { draw_index } => {
                write!(formatter, "draw {draw_index} transform is not finite")
            }
            Self::InvalidUvScale { draw_index } => {
                write!(
                    formatter,
                    "draw {draw_index} UV scale must be finite and positive"
                )
            }
            Self::InvalidComposedUvScale { draw_index } => {
                write!(
                    formatter,
                    "draw {draw_index} material and instance UV scales do not compose to a finite positive value"
                )
            }
            Self::MissingMesh { draw_index, handle } => {
                write!(formatter, "draw {draw_index} references missing {handle}")
            }
            Self::MissingModel {
                model_draw_index,
                handle,
            } => write!(
                formatter,
                "model draw {model_draw_index} references missing {handle}"
            ),
            Self::StaleModel {
                model_draw_index,
                handle,
                encoded,
                current,
            } => write!(
                formatter,
                "model draw {model_draw_index} {handle} changed from revision {} to {}",
                encoded.get(),
                current.get()
            ),
            Self::InvalidModelPrimitive { model_draw_index } => write!(
                formatter,
                "model draw {model_draw_index} no longer identifies its encoded primitive"
            ),
            Self::InvalidModelDeformation {
                model_draw_index,
                field,
            } => write!(
                formatter,
                "model draw {model_draw_index} has invalid {field} deformation data"
            ),
            Self::InvalidModelTextureBinding {
                model_draw_index,
                material,
                slot,
            } => write!(
                formatter,
                "model draw {model_draw_index} material {material} has an invalid {} binding",
                slot.label()
            ),
            Self::MissingModelTexture {
                model_draw_index,
                material,
                slot,
                texture,
            } => write!(
                formatter,
                "model draw {model_draw_index} material {material} {} binding references missing {texture}",
                slot.label()
            ),
            Self::StaleModelTexture {
                model_draw_index,
                material,
                slot,
                texture,
                encoded,
                current,
            } => write!(
                formatter,
                "model draw {model_draw_index} material {material} {} {texture} changed from revision {} to {}",
                slot.label(),
                encoded.get(),
                current.get()
            ),
            Self::MissingMaterial { draw_index, handle } => {
                write!(formatter, "draw {draw_index} references missing {handle}")
            }
            Self::MissingTexture {
                draw_index,
                material,
                texture,
            } => write!(
                formatter,
                "draw {draw_index} {material} references missing {texture}"
            ),
            Self::StaleMesh {
                draw_index,
                handle,
                encoded,
                current,
            } => write!(
                formatter,
                "draw {draw_index} {handle} changed from revision {} to {}",
                encoded.get(),
                current.get()
            ),
            Self::StaleMaterial {
                draw_index,
                handle,
                encoded,
                current,
            } => write!(
                formatter,
                "draw {draw_index} {handle} changed from revision {} to {}",
                encoded.get(),
                current.get()
            ),
            Self::StaleTexture {
                draw_index,
                handle,
                encoded,
                current,
            } => write!(
                formatter,
                "draw {draw_index} {handle} changed from revision {} to {}",
                encoded.get(),
                current.get()
            ),
        }
    }
}

/// All errors found while validating a scene packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneValidationReport {
    errors: Vec<SceneValidationError>,
}

impl SceneValidationReport {
    pub fn errors(&self) -> &[SceneValidationError] {
        &self.errors
    }

    pub fn into_errors(self) -> Vec<SceneValidationError> {
        self.errors
    }

    pub fn len(&self) -> usize {
        self.errors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }
}

impl fmt::Display for SceneValidationReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.errors.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            error.fmt(formatter)?;
        }
        Ok(())
    }
}

impl Error for SceneValidationReport {}

fn validate_model_draw(
    model_draw_index: usize,
    draw: &SceneModelDraw,
    resources: &GraphicsResources,
    errors: &mut Vec<SceneValidationError>,
) {
    let Some(current_revision) = resources.model_revision(draw.model) else {
        errors.push(SceneValidationError::MissingModel {
            model_draw_index,
            handle: draw.model,
        });
        return;
    };
    if current_revision != draw.model_revision {
        errors.push(SceneValidationError::StaleModel {
            model_draw_index,
            handle: draw.model,
            encoded: draw.model_revision,
            current: current_revision,
        });
        return;
    }
    let Some(model) = resources.model(draw.model) else {
        errors.push(SceneValidationError::MissingModel {
            model_draw_index,
            handle: draw.model,
        });
        return;
    };
    let Some(node) = model.nodes.get(draw.node) else {
        errors.push(SceneValidationError::InvalidModelPrimitive { model_draw_index });
        return;
    };
    let Some(primitive) = model
        .meshes
        .get(draw.mesh)
        .and_then(|mesh| mesh.primitives.get(draw.primitive))
    else {
        errors.push(SceneValidationError::InvalidModelPrimitive { model_draw_index });
        return;
    };
    if node.mesh != Some(draw.mesh) || primitive.material != draw.material {
        errors.push(SceneValidationError::InvalidModelPrimitive { model_draw_index });
        return;
    }

    if !mat4_finite(draw.transform) {
        errors.push(SceneValidationError::InvalidModelDeformation {
            model_draw_index,
            field: "transform",
        });
    }
    match (node.skin, draw.skin_palette.as_deref()) {
        (Some(skin), Some(palette)) => {
            let expected = model.skins.get(skin).map_or(0, |skin| skin.joints.len());
            if palette.len() != expected || palette.iter().any(|matrix| !matrix.is_finite()) {
                errors.push(SceneValidationError::InvalidModelDeformation {
                    model_draw_index,
                    field: "skin palette",
                });
            }
        }
        (None, None) => {}
        _ => errors.push(SceneValidationError::InvalidModelDeformation {
            model_draw_index,
            field: "skin palette",
        }),
    }
    if draw.morph_weights.len() != primitive.morph_targets.len()
        || draw.morph_weights.iter().any(|weight| !weight.is_finite())
    {
        errors.push(SceneValidationError::InvalidModelDeformation {
            model_draw_index,
            field: "morph weights",
        });
    }

    let Some(material_index) = draw.material else {
        if draw.material_binding != PbrMaterialBinding::default() {
            errors.push(SceneValidationError::InvalidModelPrimitive { model_draw_index });
        }
        return;
    };
    let Some(material) = model.materials.get(material_index) else {
        errors.push(SceneValidationError::InvalidModelPrimitive { model_draw_index });
        return;
    };
    for slot in PbrTextureSlot::ALL {
        let expected = match slot {
            PbrTextureSlot::BaseColor => material.base_color_texture.as_ref(),
            PbrTextureSlot::MetallicRoughness => material.metallic_roughness_texture.as_ref(),
            PbrTextureSlot::Normal => material.normal_texture.as_ref(),
            PbrTextureSlot::Occlusion => material.occlusion_texture.as_ref(),
            PbrTextureSlot::Emissive => material.emissive_texture.as_ref(),
        };
        validate_model_texture_binding(
            model_draw_index,
            material_index,
            slot,
            expected,
            draw.material_binding.texture(slot),
            resources,
            errors,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_model_texture_binding(
    model_draw_index: usize,
    material: usize,
    slot: PbrTextureSlot,
    expected: Option<&PbrTextureRef>,
    binding: Option<crate::PbrTextureBinding>,
    resources: &GraphicsResources,
    errors: &mut Vec<SceneValidationError>,
) {
    let Some(binding) = binding else {
        if expected.is_some() {
            errors.push(SceneValidationError::InvalidModelTextureBinding {
                model_draw_index,
                material,
                slot,
            });
        }
        return;
    };
    if expected.is_none_or(|texture| texture.tex_coord != binding.tex_coord) {
        errors.push(SceneValidationError::InvalidModelTextureBinding {
            model_draw_index,
            material,
            slot,
        });
        return;
    }
    match resources.texture_revision(binding.texture) {
        None => errors.push(SceneValidationError::MissingModelTexture {
            model_draw_index,
            material,
            slot,
            texture: binding.texture,
        }),
        Some(current) if current != binding.revision => {
            errors.push(SceneValidationError::StaleModelTexture {
                model_draw_index,
                material,
                slot,
                texture: binding.texture,
                encoded: binding.revision,
                current,
            });
        }
        Some(_) => {}
    }
}

/// Validates one draw while the encoder still holds an immutable borrow of the
/// exact resource registry whose revisions it records. This preserves the
/// complete strict error contract while avoiding a second full packet and
/// registry walk in `finish`.
fn validate_encoded_static_draw(
    draw_index: usize,
    draw: &SceneDraw,
    resources: EncodedStaticResources,
    errors: &mut Vec<SceneValidationError>,
) {
    if !mat4_finite(draw.transform) {
        errors.push(SceneValidationError::NonFiniteTransform { draw_index });
    }
    let draw_uv_scale_valid = draw.uv_scale.x.is_finite()
        && draw.uv_scale.y.is_finite()
        && draw.uv_scale.x > 0.0
        && draw.uv_scale.y > 0.0;
    if !draw_uv_scale_valid {
        errors.push(SceneValidationError::InvalidUvScale { draw_index });
    }
    if resources.mesh_revision == ResourceRevision::INVALID {
        errors.push(SceneValidationError::MissingMesh {
            draw_index,
            handle: draw.mesh,
        });
    }
    if resources.material_revision == ResourceRevision::INVALID {
        errors.push(SceneValidationError::MissingMaterial {
            draw_index,
            handle: draw.material,
        });
        return;
    }
    if let Some(material_uv_scale) = resources.material_uv_scale {
        validate_composed_uv_values(
            draw_index,
            draw.uv_scale,
            material_uv_scale,
            draw_uv_scale_valid,
            errors,
        );
    }
    for texture in resources.missing_textures.into_iter().flatten() {
        errors.push(SceneValidationError::MissingTexture {
            draw_index,
            material: draw.material,
            texture,
        });
    }
}

fn validate_composed_uv_scale(
    draw_index: usize,
    draw_uv_scale: crate::Vec2,
    material: &crate::GraphicsMaterial,
    draw_uv_scale_valid: bool,
    errors: &mut Vec<SceneValidationError>,
) {
    validate_composed_uv_values(
        draw_index,
        draw_uv_scale,
        material.uv_scale,
        draw_uv_scale_valid,
        errors,
    );
}

fn validate_composed_uv_values(
    draw_index: usize,
    draw_uv_scale: crate::Vec2,
    material_uv_scale: crate::Vec2,
    draw_uv_scale_valid: bool,
    errors: &mut Vec<SceneValidationError>,
) {
    if !draw_uv_scale_valid {
        return;
    }
    let composed_uv_scale = crate::Vec2::new(
        material_uv_scale.x * draw_uv_scale.x,
        material_uv_scale.y * draw_uv_scale.y,
    );
    if !composed_uv_scale.x.is_finite()
        || !composed_uv_scale.y.is_finite()
        || composed_uv_scale.x <= 0.0
        || composed_uv_scale.y <= 0.0
    {
        errors.push(SceneValidationError::InvalidComposedUvScale { draw_index });
    }
}

fn validate_view(packet: &ScenePacket, errors: &mut Vec<SceneValidationError>) {
    if !mat4_finite(packet.view_projection) {
        errors.push(SceneValidationError::NonFiniteViewProjection);
    }
    if packet
        .view_position
        .is_some_and(|position| !vec3_finite(position))
    {
        errors.push(SceneValidationError::NonFiniteViewPosition);
    }
}

fn validate_environment(environment: &SceneEnvironment, errors: &mut Vec<SceneValidationError>) {
    if let Some(light) = environment.directional_light {
        if !valid_direction(light.direction) {
            errors.push(SceneValidationError::InvalidDirectionalLight { field: "direction" });
        }
        if !nonnegative_finite(light.intensity) {
            errors.push(SceneValidationError::InvalidDirectionalLight { field: "intensity" });
        }
    }
    if let Some(light) = environment.ambient_light
        && !nonnegative_finite(light.intensity)
    {
        errors.push(SceneValidationError::InvalidAmbientLight { field: "intensity" });
    }
    if let Some(fog) = environment.fog {
        if !fog.start.is_finite() {
            errors.push(SceneValidationError::InvalidFog { field: "start" });
        }
        if !fog.end.is_finite() {
            errors.push(SceneValidationError::InvalidFog { field: "end" });
        } else if fog.start.is_finite() && fog.end <= fog.start {
            errors.push(SceneValidationError::InvalidFog { field: "range" });
        }
    }
    for (light_index, light) in environment.point_lights.iter().copied().enumerate() {
        if !vec3_finite(light.position) {
            errors.push(SceneValidationError::InvalidPointLight {
                light_index,
                field: "position",
            });
        }
        if !nonnegative_finite(light.intensity) {
            errors.push(SceneValidationError::InvalidPointLight {
                light_index,
                field: "intensity",
            });
        }
        if !positive_finite(light.radius) {
            errors.push(SceneValidationError::InvalidPointLight {
                light_index,
                field: "radius",
            });
        }
    }
    for (light_index, light) in environment.spot_lights.iter().copied().enumerate() {
        if !vec3_finite(light.position) {
            errors.push(SceneValidationError::InvalidSpotLight {
                light_index,
                field: "position",
            });
        }
        if !valid_direction(light.direction) {
            errors.push(SceneValidationError::InvalidSpotLight {
                light_index,
                field: "direction",
            });
        }
        if !nonnegative_finite(light.intensity) {
            errors.push(SceneValidationError::InvalidSpotLight {
                light_index,
                field: "intensity",
            });
        }
        if !positive_finite(light.radius) {
            errors.push(SceneValidationError::InvalidSpotLight {
                light_index,
                field: "radius",
            });
        }
        if !light.inner_angle.is_finite()
            || !light.outer_angle.is_finite()
            || light.inner_angle < 0.0
            || light.outer_angle < light.inner_angle
            || light.outer_angle > std::f32::consts::PI
        {
            errors.push(SceneValidationError::InvalidSpotLight {
                light_index,
                field: "cone angles",
            });
        }
    }
}

fn validate_post_process(
    post_process: Option<ScenePostProcess>,
    errors: &mut Vec<SceneValidationError>,
) {
    let Some(post_process) = post_process else {
        return;
    };
    if !post_process.exposure_ev.is_finite() || !(-24.0..=24.0).contains(&post_process.exposure_ev)
    {
        errors.push(SceneValidationError::InvalidPostProcess { field: "exposure" });
    }
    if !post_process.bloom_intensity.is_finite()
        || !(0.0..=4.0).contains(&post_process.bloom_intensity)
    {
        errors.push(SceneValidationError::InvalidPostProcess {
            field: "bloom intensity",
        });
    }
    if !post_process.bloom_threshold.is_finite()
        || !(0.0..=65_504.0).contains(&post_process.bloom_threshold)
    {
        errors.push(SceneValidationError::InvalidPostProcess {
            field: "bloom threshold",
        });
    }
    if !post_process.vignette_intensity.is_finite()
        || !(0.0..=1.0).contains(&post_process.vignette_intensity)
    {
        errors.push(SceneValidationError::InvalidPostProcess {
            field: "vignette intensity",
        });
    }
    if !post_process.vignette_roundness.is_finite()
        || !(0.25..=4.0).contains(&post_process.vignette_roundness)
    {
        errors.push(SceneValidationError::InvalidPostProcess {
            field: "vignette roundness",
        });
    }
    if !post_process.grain_intensity.is_finite()
        || !(0.0..=1.0).contains(&post_process.grain_intensity)
    {
        errors.push(SceneValidationError::InvalidPostProcess {
            field: "grain intensity",
        });
    }
    if !post_process.grain_seed.is_finite() {
        errors.push(SceneValidationError::InvalidPostProcess {
            field: "grain seed",
        });
    }
}

fn validate_shadow(
    shadow: Option<SceneShadow>,
    environment: &SceneEnvironment,
    errors: &mut Vec<SceneValidationError>,
) {
    let Some(shadow) = shadow else {
        return;
    };
    if !mat4_finite(shadow.light_view_projection) {
        errors.push(SceneValidationError::InvalidShadow {
            field: "light view-projection",
        });
    }
    match shadow.light {
        ShadowLight::Directional if environment.directional_light.is_none() => {
            errors.push(SceneValidationError::MissingDirectionalShadowLight);
        }
        ShadowLight::SpotLight(light_index) if light_index >= environment.spot_lights.len() => {
            errors.push(SceneValidationError::MissingSpotShadowLight {
                light_index,
                light_count: environment.spot_lights.len(),
            });
        }
        _ => {}
    }
    if !(MIN_SHADOW_MAP_RESOLUTION..=MAX_SHADOW_MAP_RESOLUTION)
        .contains(&shadow.settings.resolution)
    {
        errors.push(SceneValidationError::InvalidShadow {
            field: "resolution",
        });
    }
    if !nonnegative_finite(shadow.settings.depth_bias) {
        errors.push(SceneValidationError::InvalidShadow {
            field: "depth bias",
        });
    }
    if !nonnegative_finite(shadow.settings.normal_bias) {
        errors.push(SceneValidationError::InvalidShadow {
            field: "normal bias",
        });
    }
    if !shadow.settings.strength.is_finite() || !(0.0..=1.0).contains(&shadow.settings.strength) {
        errors.push(SceneValidationError::InvalidShadow { field: "strength" });
    }
}

fn mat4_finite(matrix: Mat4) -> bool {
    matrix.m.iter().flatten().all(|value| value.is_finite())
}

fn vec3_finite(vector: Vec3) -> bool {
    vector.x.is_finite() && vector.y.is_finite() && vector.z.is_finite()
}

fn valid_direction(vector: Vec3) -> bool {
    if !vec3_finite(vector) {
        return false;
    }
    let length = vector.len();
    length.is_finite() && length > 0.0001
}

fn nonnegative_finite(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

fn positive_finite(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GraphicsMaterial, Mesh, ModelAsset, ModelMeshAsset, ModelNodeAsset, ModelPose,
        ModelPrimitiveAsset, ModelVertex, MorphTargetAsset, PbrMaterialAsset, PbrTextureRef,
        ScenePostProcess, SkinAsset, TextureAsset, ToneMapper, Vec2,
    };

    fn resources() -> (GraphicsResources, MeshHandle, MaterialHandle) {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        (resources, mesh, material)
    }

    fn triangle_mesh(center_x: f32) -> Mesh {
        Mesh::new(
            vec![
                crate::Vertex::new(Vec3::new(center_x - 0.5, -0.5, 0.0), Color::WHITE),
                crate::Vertex::new(Vec3::new(center_x + 0.5, -0.5, 0.0), Color::WHITE),
                crate::Vertex::new(Vec3::new(center_x, 0.5, 0.0), Color::WHITE),
            ],
            vec![0, 1, 2],
        )
    }

    fn animated_model() -> ModelAsset {
        let mut vertices = vec![
            ModelVertex::new(Vec3::ZERO, Vec3::Z, Vec2::new(0.0, 0.0)),
            ModelVertex::new(Vec3::X, Vec3::Z, Vec2::new(1.0, 0.0)),
            ModelVertex::new(Vec3::Y, Vec3::Z, Vec2::new(0.0, 1.0)),
        ];
        for vertex in &mut vertices {
            vertex.weights = [1.0, 0.0, 0.0, 0.0];
        }
        ModelAsset {
            nodes: vec![
                ModelNodeAsset {
                    mesh: Some(0),
                    skin: Some(0),
                    morph_weights: vec![0.25],
                    ..ModelNodeAsset::default()
                },
                ModelNodeAsset::default(),
            ],
            meshes: vec![ModelMeshAsset {
                primitives: vec![ModelPrimitiveAsset {
                    vertices,
                    indices: vec![0, 1, 2],
                    material: Some(0),
                    morph_targets: vec![MorphTargetAsset {
                        position_deltas: vec![Vec3::Y; 3],
                        ..MorphTargetAsset::default()
                    }],
                }],
                ..ModelMeshAsset::default()
            }],
            materials: vec![PbrMaterialAsset {
                base_color_texture: Some(PbrTextureRef::new("skin")),
                ..PbrMaterialAsset::default()
            }],
            skins: vec![SkinAsset {
                joints: vec![1],
                inverse_bind_matrices: vec![Mat4::IDENTITY],
                ..SkinAsset::default()
            }],
            ..ModelAsset::default()
        }
    }

    #[test]
    fn packet_preserves_deterministic_submission_order() {
        let (resources, mesh, material) = resources();
        let transforms = [
            Mat4::translation(Vec3::new(3.0, 0.0, 0.0)),
            Mat4::translation(Vec3::new(1.0, 0.0, 0.0)),
            Mat4::translation(Vec3::new(2.0, 0.0, 0.0)),
        ];
        let build = || {
            let mut encoder = SceneEncoder::with_capacity(&resources, transforms.len());
            encoder.draw_batch(mesh, material, transforms);
            encoder.finish().unwrap()
        };

        let first = build();
        let second = build();
        assert_eq!(first, second);
        assert_eq!(
            first
                .draws()
                .iter()
                .map(|draw| draw.submission_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(first.draws()[0].transform, transforms[0]);
        assert_eq!(first.draws()[1].transform, transforms[1]);
        assert_eq!(first.draws()[2].transform, transforms[2]);
    }

    #[test]
    fn static_resource_cache_preserves_exact_identity_across_hits_and_collisions() {
        let mut resources = GraphicsResources::new();
        let meshes = (0..20)
            .map(|size| {
                resources
                    .insert_mesh(Mesh::cube(1.0 + size as f32 * 0.01, Color::WHITE))
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let materials = (0..20)
            .map(|_| {
                resources
                    .insert_material(GraphicsMaterial::default())
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let first = (meshes[0], materials[0]);
        let first_index = static_resource_cache_index(first.0, first.1);
        let collision = meshes
            .iter()
            .copied()
            .flat_map(|mesh| {
                materials
                    .iter()
                    .copied()
                    .map(move |material| (mesh, material))
            })
            .find(|pair| {
                *pair != first && static_resource_cache_index(pair.0, pair.1) == first_index
            })
            .expect("dense handles must exercise a direct-map collision");
        let hit_gap = meshes
            .iter()
            .copied()
            .flat_map(|mesh| {
                materials
                    .iter()
                    .copied()
                    .map(move |material| (mesh, material))
            })
            .find(|pair| static_resource_cache_index(pair.0, pair.1) != first_index)
            .expect("dense handles must exercise another cache entry");

        let expected = [first, hit_gap, first, collision, first];
        let mut encoder = SceneEncoder::new(&resources);
        for (index, (mesh, material)) in expected.into_iter().enumerate() {
            encoder.draw(
                mesh,
                material,
                Mat4::translation(Vec3::new(index as f32, 0.0, 0.0)),
            );
        }
        let packet = encoder.finish().unwrap();
        assert_eq!(packet.draws().len(), expected.len());
        for (draw, (mesh, material)) in packet.draws().iter().zip(expected) {
            assert_eq!((draw.mesh, draw.material), (mesh, material));
            assert_eq!(draw.mesh_revision, resources.mesh_revision(mesh).unwrap());
            assert_eq!(
                draw.material_revision,
                resources.material_revision(material).unwrap()
            );
        }
    }

    #[test]
    fn unculled_batch_fast_path_retains_per_draw_transform_validation() {
        let (resources, mesh, material) = resources();
        let mut invalid = Mat4::IDENTITY;
        invalid.m[1][3] = f32::NAN;
        let mut encoder = SceneEncoder::new(&resources);
        encoder.draw_batch(mesh, material, [Mat4::IDENTITY, invalid]);

        let report = encoder.finish().unwrap_err();
        assert_eq!(
            report.errors(),
            &[SceneValidationError::NonFiniteTransform { draw_index: 1 }]
        );
    }

    #[test]
    fn finished_packet_caches_only_the_exact_validated_resource_state() {
        let (mut resources, mesh, material) = resources();
        let stamp = resources.validation_stamp();
        let packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };

        assert_eq!(packet.validated_resources, Some(stamp));
        assert!(packet.validate(&resources).is_ok());

        resources
            .insert_mesh(Mesh::cube(2.0, Color::WHITE))
            .unwrap();
        assert_ne!(
            packet.validated_resources,
            Some(resources.validation_stamp())
        );
        assert!(packet.validate(&resources).is_ok());
    }

    #[test]
    fn opt_in_frustum_culling_omits_static_meshes_behind_the_camera() {
        let (resources, mesh, material) = resources();
        let camera = crate::Camera3D::default();
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
            .set_frustum_culling(true)
            .draw(mesh, material, Mat4::translation(Vec3::new(0.0, 0.0, -5.0)))
            .draw(mesh, material, Mat4::translation(Vec3::new(0.0, 0.0, 5.0)));

        let packet = encoder.finish().unwrap();

        assert_eq!(packet.draws().len(), 1);
        assert_eq!(
            packet.draws()[0].transform,
            Mat4::translation(Vec3::new(0.0, 0.0, -5.0))
        );
    }

    #[test]
    fn retained_world_bounds_match_ordinary_camera_culling_and_packet_output() {
        let (resources, mesh, material) = resources();
        let camera = crate::Camera3D::default();
        let transform = Mat4::translation(Vec3::new(0.0, 0.0, -5.0));
        let world_bounds = crate::transform_aabb(resources.mesh_bounds(mesh).unwrap(), transform);

        let build = |cached_bounds| {
            let mut encoder = SceneEncoder::new(&resources);
            encoder
                .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
                .set_frustum_culling(true);
            if cached_bounds {
                encoder.draw_with_world_bounds(mesh, material, transform, world_bounds);
            } else {
                encoder.draw(mesh, material, transform);
            }
            encoder.finish().unwrap()
        };

        assert_eq!(build(false), build(true));
    }

    #[test]
    fn retained_world_bounds_batch_matches_individual_draws_exactly() {
        let (resources, mesh, material) = resources();
        let camera = crate::Camera3D::default();
        let transforms = [
            Mat4::translation(Vec3::new(-1.0, 0.0, -5.0)),
            Mat4::translation(Vec3::new(1.0, 0.0, -7.0)),
            Mat4::translation(Vec3::new(500.0, 0.0, 5.0)),
        ];
        let draws = transforms.map(|transform| {
            (
                transform,
                crate::transform_aabb(resources.mesh_bounds(mesh).unwrap(), transform),
            )
        });
        let build = |batched| {
            let mut encoder = SceneEncoder::new(&resources);
            encoder
                .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
                .set_frustum_culling(true);
            if batched {
                encoder.draw_batch_with_world_bounds(mesh, material, draws);
            } else {
                for (transform, world_bounds) in draws {
                    encoder.draw_with_world_bounds(mesh, material, transform, world_bounds);
                }
            }
            encoder.finish().unwrap()
        };

        assert_eq!(build(false), build(true));
    }

    #[test]
    fn tiled_retained_world_bounds_batch_matches_individual_draws_exactly() {
        let (resources, mesh, material) = resources();
        let camera = crate::Camera3D::default();
        let draws = [
            (
                Mat4::translation(Vec3::new(-1.0, 0.0, -5.0)),
                crate::Vec2::new(2.0, 3.0),
            ),
            (
                Mat4::translation(Vec3::new(1.0, 0.0, -7.0)),
                crate::Vec2::new(4.0, 5.0),
            ),
            (
                Mat4::translation(Vec3::new(500.0, 0.0, 5.0)),
                crate::Vec2::new(6.0, 7.0),
            ),
        ]
        .map(|(transform, uv_scale)| {
            (
                transform,
                uv_scale,
                crate::transform_aabb(resources.mesh_bounds(mesh).unwrap(), transform),
            )
        });
        let build = |batched| {
            let mut encoder = SceneEncoder::new(&resources);
            encoder
                .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
                .set_frustum_culling(true);
            if batched {
                encoder.draw_tiled_batch_with_world_bounds(mesh, material, draws);
            } else {
                for (transform, uv_scale, world_bounds) in draws {
                    encoder.draw_tiled_with_world_bounds(
                        mesh,
                        material,
                        transform,
                        uv_scale,
                        world_bounds,
                    );
                }
            }
            encoder.finish().unwrap()
        };

        assert_eq!(build(false), build(true));
    }

    #[test]
    fn frustum_culling_retains_off_camera_shadow_casters_visible_to_the_light() {
        let (resources, mesh, material) = resources();
        let camera = crate::Camera3D::default();
        let light_camera = crate::Camera3D {
            pos: Vec3::new(0.0, 0.0, 10.0),
            ..crate::Camera3D::default()
        };
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
            .set_directional_light(Some(DirectionalLight::default()))
            .set_shadow(Some(SceneShadow::directional(
                light_camera.view_projection(1.0),
            )))
            .set_frustum_culling(true)
            .draw(mesh, material, Mat4::translation(Vec3::new(0.0, 0.0, -5.0)))
            .draw(mesh, material, Mat4::translation(Vec3::new(0.0, 0.0, 5.0)))
            .draw(
                mesh,
                material,
                Mat4::translation(Vec3::new(500.0, 0.0, 5.0)),
            );

        let packet = encoder.finish().unwrap();

        assert_eq!(packet.draws().len(), 2);
        assert_eq!(
            packet.static_pass_visibility(),
            &[DrawPassVisibility::BOTH, DrawPassVisibility::SHADOW]
        );
        assert_eq!(
            packet.draws()[1].transform,
            Mat4::translation(Vec3::new(0.0, 0.0, 5.0))
        );
    }

    #[test]
    fn pass_visibility_tracks_independent_frusta_and_unculled_batches() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(0.2, Color::WHITE))
            .unwrap();
        let material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        let transform = |x| Mat4::translation(Vec3::new(x, 0.0, 0.0));
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_view(Mat4::IDENTITY, None)
            .set_directional_light(Some(DirectionalLight::default()))
            .set_shadow(Some(SceneShadow::directional(transform(-1.5))))
            .set_frustum_culling(true)
            .draw(mesh, material, transform(0.0))
            .draw(mesh, material, transform(0.75))
            .draw(mesh, material, transform(1.75))
            .draw(mesh, material, transform(5.0))
            .set_frustum_culling(false)
            .draw_batch(mesh, material, [transform(5.0), transform(6.0)])
            .set_frustum_culling(true)
            .draw(mesh, material, transform(7.0))
            .draw(mesh, material, transform(0.0));
        let packet = encoder.finish().unwrap();
        assert_eq!(packet.draws().len(), 6);
        assert_eq!(
            packet.static_pass_visibility(),
            &[
                DrawPassVisibility::COLOR,
                DrawPassVisibility::BOTH,
                DrawPassVisibility::SHADOW,
                DrawPassVisibility::BOTH,
                DrawPassVisibility::BOTH,
                DrawPassVisibility::COLOR,
            ]
        );
        assert_eq!(
            packet.clone().static_pass_visibility(),
            packet.static_pass_visibility()
        );
        let fresh = SceneEncoder::new(&resources).finish().unwrap();
        assert!(fresh.draws().is_empty());
        assert!(fresh.static_pass_visibility().is_empty());
    }

    #[test]
    fn replacing_packet_cameras_invalidates_prior_pass_visibility() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(0.2, Color::WHITE))
            .unwrap();
        let material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        for change in 0..3 {
            let mut encoder = SceneEncoder::new(&resources);
            encoder
                .set_view(Mat4::IDENTITY, None)
                .set_directional_light(Some(DirectionalLight::default()))
                .set_shadow(Some(SceneShadow::directional(Mat4::translation(
                    Vec3::new(-1.5, 0.0, 0.0),
                ))))
                .set_frustum_culling(true)
                .draw(mesh, material, Mat4::IDENTITY);
            assert_eq!(
                encoder.packet.static_pass_visibility(),
                &[DrawPassVisibility::COLOR]
            );
            match change {
                0 => {
                    encoder.set_view(Mat4::translation(Vec3::new(-0.5, 0.0, 0.0)), None);
                }
                1 => {
                    encoder.set_shadow(None);
                }
                _ => {
                    encoder.set_shadow(Some(SceneShadow::directional(Mat4::IDENTITY)));
                }
            }
            let packet = encoder.finish().unwrap();
            assert_eq!(packet.static_pass_visibility(), &[DrawPassVisibility::BOTH]);
            assert_eq!(packet.draws().len(), 1);
        }
    }

    #[test]
    fn frustum_culling_uses_replacement_mesh_bounds() {
        let mut resources = GraphicsResources::new();
        let mesh = resources.insert_mesh(triangle_mesh(0.0)).unwrap();
        let material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        let camera = crate::Camera3D::default();
        let transform = Mat4::translation(Vec3::new(0.0, 0.0, -5.0));

        let mut visible_encoder = SceneEncoder::new(&resources);
        visible_encoder
            .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
            .set_frustum_culling(true)
            .draw(mesh, material, transform);
        assert_eq!(visible_encoder.finish().unwrap().draws().len(), 1);

        resources.replace_mesh(mesh, triangle_mesh(100.0)).unwrap();
        let mut culled_encoder = SceneEncoder::new(&resources);
        culled_encoder
            .set_view(camera.view_projection(16.0 / 9.0), Some(camera.pos))
            .set_frustum_culling(true)
            .draw(mesh, material, transform);
        assert!(culled_encoder.finish().unwrap().draws().is_empty());
    }

    #[test]
    fn culled_tiled_draw_does_not_rewrite_the_previous_draw() {
        let (resources, mesh, material) = resources();
        let camera = crate::Camera3D::default();
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_view(camera.view_projection(1.0), Some(camera.pos))
            .set_frustum_culling(true)
            .draw_tiled(
                mesh,
                material,
                Mat4::translation(Vec3::new(0.0, 0.0, -5.0)),
                Vec2::new(2.0, 3.0),
            )
            .draw_tiled(
                mesh,
                material,
                Mat4::translation(Vec3::new(0.0, 0.0, 5.0)),
                Vec2::new(7.0, 9.0),
            );

        let packet = encoder.finish().unwrap();

        assert_eq!(packet.draws().len(), 1);
        assert_eq!(packet.draws()[0].uv_scale, Vec2::new(2.0, 3.0));
    }

    #[test]
    fn animated_model_draws_are_owned_interleaved_and_revision_checked() {
        let (mut resources, mesh, material) = resources();
        let texture = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let model = resources.insert_model(animated_model()).unwrap();
        let bindings = ModelGraphicsBindings::resolve(
            resources.model(model).unwrap(),
            &resources,
            |asset_id| (asset_id == "skin").then_some(texture),
        )
        .unwrap();
        let mut pose = ModelPose::from_bind_pose(resources.model(model).unwrap());

        let mut encoder = SceneEncoder::new(&resources);
        encoder.draw(mesh, material, Mat4::IDENTITY);
        encoder
            .draw_model(model, &bindings, &pose, Mat4::IDENTITY)
            .unwrap();
        encoder.draw(mesh, material, Mat4::IDENTITY);
        let packet = encoder.finish().unwrap();

        pose.morph_weights_mut(0).unwrap()[0] = 0.9;
        assert_eq!(packet.len(), 3);
        assert_eq!(packet.draws()[0].submission_index, 0);
        assert_eq!(packet.model_draws()[0].submission_index, 1);
        assert_eq!(packet.draws()[1].submission_index, 2);
        assert_eq!(packet.model_draws()[0].morph_weights.as_ref(), &[0.25]);
        assert_eq!(
            packet.model_draws()[0].skin_palette.as_ref().unwrap().len(),
            1
        );
        assert!(packet.validate(&resources).is_ok());

        resources.replace_model(model, animated_model()).unwrap();
        assert!(matches!(
            packet.validate(&resources).unwrap_err().errors(),
            [SceneValidationError::StaleModel { handle, .. }] if *handle == model
        ));
    }

    #[test]
    fn animated_model_packets_detect_texture_replacement() {
        let mut resources = GraphicsResources::new();
        let texture = resources
            .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
            .unwrap();
        let model = resources.insert_model(animated_model()).unwrap();
        let bindings =
            ModelGraphicsBindings::resolve(resources.model(model).unwrap(), &resources, |_| {
                Some(texture)
            })
            .unwrap();
        let pose = ModelPose::from_bind_pose(resources.model(model).unwrap());
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .draw_model(model, &bindings, &pose, Mat4::IDENTITY)
            .unwrap();
        let packet = encoder.finish().unwrap();

        resources
            .replace_texture(texture, TextureAsset::solid(1, 1, Color::BLACK))
            .unwrap();
        assert!(matches!(
            packet.validate(&resources).unwrap_err().errors(),
            [SceneValidationError::StaleModelTexture {
                texture: found,
                slot: PbrTextureSlot::BaseColor,
                ..
            }] if *found == texture
        ));
    }

    #[test]
    fn packets_are_owned_send_sync_values() {
        fn assert_owned_packet<T: Send + Sync + 'static>() {}

        assert_owned_packet::<ScenePacket>();
    }

    #[test]
    fn finish_reports_scene_errors_in_stable_order() {
        let (resources, mesh, material) = resources();
        let mut invalid_view = Mat4::IDENTITY;
        invalid_view.m[0][0] = f32::NAN;
        let mut invalid_transform = Mat4::IDENTITY;
        invalid_transform.m[2][3] = f32::INFINITY;
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_view(invalid_view, Some(Vec3::new(f32::NAN, 0.0, 0.0)))
            .draw(mesh, material, invalid_transform);

        let report = encoder.finish().unwrap_err();
        assert_eq!(
            report.errors(),
            &[
                SceneValidationError::NonFiniteViewProjection,
                SceneValidationError::NonFiniteViewPosition,
                SceneValidationError::NonFiniteTransform { draw_index: 0 },
            ]
        );
    }

    #[test]
    fn tiled_draws_preserve_positive_uv_scale_and_reject_invalid_values() {
        let (resources, mesh, material) = resources();
        let mut encoder = SceneEncoder::new(&resources);
        encoder.draw_tiled(mesh, material, Mat4::IDENTITY, crate::Vec2::new(3.0, 5.0));
        let packet = encoder.finish().unwrap();
        assert_eq!(packet.draws()[0].uv_scale, crate::Vec2::new(3.0, 5.0));

        let mut encoder = SceneEncoder::new(&resources);
        encoder.draw_tiled(mesh, material, Mat4::IDENTITY, crate::Vec2::new(0.0, 1.0));
        let report = encoder.finish().unwrap_err();
        assert_eq!(
            report.errors(),
            &[SceneValidationError::InvalidUvScale { draw_index: 0 }]
        );
    }

    #[test]
    fn packet_rejects_uv_scale_composition_overflow_and_underflow() {
        for material_scale in [f32::MAX, f32::MIN_POSITIVE] {
            let mut resources = GraphicsResources::new();
            let mesh = resources
                .insert_mesh(Mesh::cube(1.0, Color::WHITE))
                .unwrap();
            let material = resources
                .insert_material(GraphicsMaterial {
                    uv_scale: crate::Vec2::new(material_scale, 1.0),
                    ..GraphicsMaterial::default()
                })
                .unwrap();
            let draw_scale = if material_scale == f32::MAX {
                2.0
            } else {
                f32::MIN_POSITIVE
            };
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw_tiled(
                mesh,
                material,
                Mat4::IDENTITY,
                crate::Vec2::new(draw_scale, 1.0),
            );

            assert_eq!(
                encoder.finish().unwrap_err().errors(),
                &[SceneValidationError::InvalidComposedUvScale { draw_index: 0 }]
            );
        }
    }

    #[test]
    fn packet_detects_resources_removed_after_encoding() {
        let (mut resources, mesh, material) = resources();
        let packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        resources.remove_mesh(mesh).unwrap();

        let report = packet.validate(&resources).unwrap_err();
        assert_eq!(
            report.errors(),
            &[SceneValidationError::MissingMesh {
                draw_index: 0,
                handle: mesh,
            }]
        );
    }

    #[test]
    fn packet_detects_resources_replaced_after_encoding() {
        let mut resources = GraphicsResources::new();
        let mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let textures: [TextureHandle; 4] = std::array::from_fn(|index| {
            resources
                .insert_texture(crate::TextureAsset::solid(
                    2,
                    2,
                    Color::rgb(index as u8, 0, 0),
                ))
                .unwrap()
        });
        let material = resources
            .insert_material(GraphicsMaterial {
                texture: Some(textures[0]),
                normal_texture: Some(textures[1]),
                orm_texture: Some(textures[2]),
                emissive_texture: Some(textures[3]),
                ..GraphicsMaterial::default()
            })
            .unwrap();
        let packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let encoded_texture_revisions = [
            packet.draws()[0].texture_revision.unwrap(),
            packet.draws()[0].normal_texture_revision.unwrap(),
            packet.draws()[0].orm_texture_revision.unwrap(),
            packet.draws()[0].emissive_texture_revision.unwrap(),
        ];
        for texture in textures {
            resources
                .replace_texture(texture, crate::TextureAsset::solid(2, 2, Color::BLACK))
                .unwrap();
        }
        let current_texture_revisions =
            textures.map(|texture| resources.texture_revision(texture).unwrap());

        let report = packet.validate(&resources).unwrap_err();
        assert_eq!(
            report.errors(),
            &textures
                .into_iter()
                .enumerate()
                .map(|(index, handle)| SceneValidationError::StaleTexture {
                    draw_index: 0,
                    handle,
                    encoded: encoded_texture_revisions[index],
                    current: current_texture_revisions[index],
                })
                .collect::<Vec<_>>()
        );

        let packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let encoded_mesh_revision = packet.draws()[0].mesh_revision;
        resources
            .replace_mesh(mesh, Mesh::cube(2.0, Color::WHITE))
            .unwrap();
        let current_mesh_revision = resources.mesh_revision(mesh).unwrap();

        let report = packet.validate(&resources).unwrap_err();
        assert_eq!(
            report.errors(),
            &[SceneValidationError::StaleMesh {
                draw_index: 0,
                handle: mesh,
                encoded: encoded_mesh_revision,
                current: current_mesh_revision,
            }]
        );

        let packet = {
            let mut encoder = SceneEncoder::new(&resources);
            encoder.draw(mesh, material, Mat4::IDENTITY);
            encoder.finish().unwrap()
        };
        let encoded_material_revision = packet.draws()[0].material_revision;
        resources
            .replace_material(
                material,
                GraphicsMaterial {
                    albedo: Color::BLACK,
                    texture: Some(textures[0]),
                    ..GraphicsMaterial::default()
                },
            )
            .unwrap();
        let current_material_revision = resources.material_revision(material).unwrap();

        let report = packet.validate(&resources).unwrap_err();
        assert_eq!(
            report.errors(),
            &[SceneValidationError::StaleMaterial {
                draw_index: 0,
                handle: material,
                encoded: encoded_material_revision,
                current: current_material_revision,
            }]
        );
    }

    #[test]
    fn environment_validation_rejects_invalid_light_and_fog_state() {
        let (resources, _, _) = resources();
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_directional_light(Some(DirectionalLight {
                direction: Vec3::ZERO,
                color: Color::WHITE,
                intensity: -1.0,
            }))
            .set_fog(Some(Fog {
                color: Color::WHITE,
                start: 10.0,
                end: 5.0,
            }));

        let report = encoder.finish().unwrap_err();
        assert_eq!(
            report.errors(),
            &[
                SceneValidationError::InvalidDirectionalLight { field: "direction" },
                SceneValidationError::InvalidDirectionalLight { field: "intensity" },
                SceneValidationError::InvalidFog { field: "range" },
            ]
        );
    }

    #[test]
    fn environment_rejects_direction_lengths_that_overflow() {
        let (resources, _, _) = resources();
        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_directional_light(Some(DirectionalLight {
            direction: Vec3::new(f32::MAX, f32::MAX, f32::MAX),
            color: Color::WHITE,
            intensity: 1.0,
        }));

        let report = encoder.finish().unwrap_err();
        assert_eq!(
            report.errors(),
            &[SceneValidationError::InvalidDirectionalLight { field: "direction" }]
        );
    }

    #[test]
    fn shadow_request_is_owned_and_defaults_do_not_change_existing_packets() {
        let (resources, _, _) = resources();
        let packet = SceneEncoder::new(&resources).finish().unwrap();
        assert_eq!(packet.shadow(), None);
        assert_eq!(packet.post_process(), None);

        let light_view_projection = Mat4::perspective(0.8, 1.0, 0.1, 40.0)
            * Mat4::look_at(Vec3::new(3.0, 5.0, 4.0), Vec3::ZERO, Vec3::Y);
        let shadow = SceneShadow::directional(light_view_projection);
        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_shadow(Some(shadow));
        let packet = encoder.finish().unwrap();
        assert_eq!(packet.shadow(), Some(shadow));
    }

    #[test]
    fn post_process_is_opt_in_owned_and_validated_in_stable_order() {
        let (resources, _, _) = resources();
        let settings = ScenePostProcess {
            exposure_ev: 0.65,
            tone_mapper: ToneMapper::Reinhard,
            bloom_intensity: 0.16,
            bloom_threshold: 1.25,
            vignette_intensity: 0.2,
            vignette_roundness: 1.7,
            grain_intensity: 0.025,
            grain_seed: 42.0,
        };
        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_post_process(Some(settings));
        let packet = encoder.finish().unwrap();
        assert_eq!(packet.post_process(), Some(settings));

        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_post_process(Some(ScenePostProcess {
            exposure_ev: f32::INFINITY,
            bloom_intensity: 4.01,
            bloom_threshold: -0.01,
            vignette_intensity: 1.01,
            vignette_roundness: 0.24,
            grain_intensity: -0.01,
            grain_seed: f32::NAN,
            ..ScenePostProcess::default()
        }));
        assert_eq!(
            encoder.finish().unwrap_err().errors(),
            &[
                SceneValidationError::InvalidPostProcess { field: "exposure" },
                SceneValidationError::InvalidPostProcess {
                    field: "bloom intensity",
                },
                SceneValidationError::InvalidPostProcess {
                    field: "bloom threshold",
                },
                SceneValidationError::InvalidPostProcess {
                    field: "vignette intensity",
                },
                SceneValidationError::InvalidPostProcess {
                    field: "vignette roundness",
                },
                SceneValidationError::InvalidPostProcess {
                    field: "grain intensity",
                },
                SceneValidationError::InvalidPostProcess {
                    field: "grain seed"
                },
            ]
        );
    }

    #[test]
    fn shadow_selection_must_reference_an_environment_light() {
        let (resources, _, _) = resources();
        let mut encoder = SceneEncoder::new(&resources);
        encoder
            .set_directional_light(None)
            .set_shadow(Some(SceneShadow::directional(Mat4::IDENTITY)));
        assert_eq!(
            encoder.finish().unwrap_err().errors(),
            &[SceneValidationError::MissingDirectionalShadowLight]
        );

        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_shadow(Some(SceneShadow::spot_light(2, Mat4::IDENTITY)));
        assert_eq!(
            encoder.finish().unwrap_err().errors(),
            &[SceneValidationError::MissingSpotShadowLight {
                light_index: 2,
                light_count: 0,
            }]
        );
    }

    #[test]
    fn shadow_settings_report_each_invalid_field_in_stable_order() {
        let (resources, _, _) = resources();
        let mut invalid_matrix = Mat4::IDENTITY;
        invalid_matrix.m[1][2] = f32::NAN;
        let shadow = SceneShadow::new(
            ShadowLight::Directional,
            invalid_matrix,
            ShadowMapSettings {
                resolution: MAX_SHADOW_MAP_RESOLUTION + 1,
                depth_bias: -0.1,
                normal_bias: f32::INFINITY,
                strength: 1.1,
            },
        );
        let mut encoder = SceneEncoder::new(&resources);
        encoder.set_shadow(Some(shadow));
        assert_eq!(
            encoder.finish().unwrap_err().errors(),
            &[
                SceneValidationError::InvalidShadow {
                    field: "light view-projection",
                },
                SceneValidationError::InvalidShadow {
                    field: "resolution",
                },
                SceneValidationError::InvalidShadow {
                    field: "depth bias",
                },
                SceneValidationError::InvalidShadow {
                    field: "normal bias",
                },
                SceneValidationError::InvalidShadow { field: "strength" },
            ]
        );
    }
}
