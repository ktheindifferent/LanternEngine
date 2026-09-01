use std::collections::HashMap;
use std::sync::Arc;

use crate::assets::{TextureMipChain, TextureMipMode};
use crate::{Aabb, Color, Frame, Frustum, Mat4, Mesh, Scene3D, TextureAsset, Vec2, Vec3, Vertex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalLight {
    pub direction: Vec3,
    pub color: Color,
    pub intensity: f32,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            direction: Vec3::new(-0.35, -0.85, -0.25).normalized(),
            color: Color::WHITE,
            intensity: 0.85,
        }
    }
}

pub struct Material<'a> {
    pub albedo: Color,
    pub texture: Option<&'a TextureAsset>,
    pub texture_filter: TextureFilter,
    pub ambient: f32,
    pub emissive: Color,
    pub emissive_intensity: f32,
    pub alpha_cutoff: f32,
    /// Uniform surface opacity. Values below one use source-over blending and
    /// depth-test without writing depth, so general transparent surfaces
    /// should be submitted after opaque geometry.
    pub opacity: f32,
    /// Strength of view-dependent highlights. Zero disables specular lighting.
    pub specular: f32,
    /// Surface microsurface roughness in the `0..=1` range.
    pub roughness: f32,
    /// Optional sky/ground fill light used instead of flat white ambient light.
    pub ambient_light: Option<HemisphereLight>,
    pub light: DirectionalLight,
    pub point_light: Option<PointLight>,
    pub point_lights: &'a [PointLight],
    pub fog: Option<Fog>,
}

pub struct MeshBatch<'a> {
    pub mesh: &'a Mesh,
    pub material: Material<'a>,
    transforms: Vec<Mat4>,
}

impl<'a> MeshBatch<'a> {
    pub fn new(mesh: &'a Mesh, material: Material<'a>) -> Self {
        Self {
            mesh,
            material,
            transforms: Vec::new(),
        }
    }

    pub fn with_capacity(mesh: &'a Mesh, material: Material<'a>, capacity: usize) -> Self {
        Self {
            mesh,
            material,
            transforms: Vec::with_capacity(capacity),
        }
    }

    pub fn push(&mut self, transform: Mat4) {
        self.transforms.push(transform);
    }

    pub fn transforms(&self) -> &[Mat4] {
        &self.transforms
    }

    pub fn is_empty(&self) -> bool {
        self.transforms.is_empty()
    }
}

impl Default for Material<'_> {
    fn default() -> Self {
        Self {
            albedo: Color::WHITE,
            texture: None,
            texture_filter: TextureFilter::Nearest,
            ambient: 0.24,
            emissive: Color::BLACK,
            emissive_intensity: 0.0,
            alpha_cutoff: 0.0,
            opacity: 1.0,
            specular: 0.0,
            roughness: 0.75,
            ambient_light: None,
            light: DirectionalLight::default(),
            point_light: None,
            point_lights: &[],
            fog: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    pub position: Vec3,
    pub color: Color,
    pub intensity: f32,
    pub radius: f32,
}

impl PointLight {
    /// Returns the light's smooth radial attenuation at a world-space point.
    /// The curve is full strength at the origin and eases to zero with no
    /// visible derivative discontinuity at the light radius.
    pub fn attenuation_at(self, point: Vec3) -> f32 {
        if self.radius <= 0.0 {
            return 0.0;
        }
        let distance = (self.position - point).len();
        1.0 - smoothstep(0.0, self.radius, distance)
    }

    /// Returns the scalar light strength reaching a world-space point before
    /// surface orientation and light color are applied.
    pub fn influence_at(self, point: Vec3) -> f32 {
        self.intensity.max(0.0) * self.attenuation_at(point)
    }
}

/// A positional light constrained to a soft cone.
///
/// `direction` points away from the light into the illuminated volume.
/// `inner_angle` and `outer_angle` are cone half-angles in radians; light is
/// full strength inside the inner cone and smoothly fades to zero at the
/// outer cone. The renderer owns a copy of configured spotlights so callers
/// can update camera-mounted lights once per frame without changing every
/// material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpotLight {
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Color,
    pub intensity: f32,
    pub radius: f32,
    pub inner_angle: f32,
    pub outer_angle: f32,
}

impl SpotLight {
    /// Returns radial attenuation without applying the cone mask.
    pub fn radial_attenuation_at(self, point: Vec3) -> f32 {
        if self.radius <= 0.0 {
            return 0.0;
        }
        let distance = (point - self.position).len();
        1.0 - smoothstep(0.0, self.radius, distance)
    }

    /// Returns the smooth angular mask at a world-space point.
    pub fn cone_attenuation_at(self, point: Vec3) -> f32 {
        let direction = self.direction.normalized();
        if direction.len() <= 0.0001 {
            return 0.0;
        }
        let to_point = point - self.position;
        if to_point.len() <= 0.0001 {
            return 1.0;
        }
        let outer_angle = self.outer_angle.abs().clamp(0.0001, std::f32::consts::PI);
        let inner_angle = self.inner_angle.abs().min(outer_angle);
        let alignment = direction.dot(to_point.normalized());
        let outer_cos = outer_angle.cos();
        let inner_cos = inner_angle.cos();
        if (inner_cos - outer_cos).abs() <= 0.000001 {
            return if alignment >= outer_cos { 1.0 } else { 0.0 };
        }
        smoothstep(outer_cos, inner_cos, alignment)
    }

    /// Returns combined radial and cone attenuation in the `0..=1` range.
    pub fn attenuation_at(self, point: Vec3) -> f32 {
        self.radial_attenuation_at(point) * self.cone_attenuation_at(point)
    }

    /// Returns scalar light strength before surface orientation and color.
    pub fn influence_at(self, point: Vec3) -> f32 {
        self.intensity.max(0.0) * self.attenuation_at(point)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HemisphereLight {
    pub sky_color: Color,
    pub ground_color: Color,
    pub intensity: f32,
}

impl Default for HemisphereLight {
    fn default() -> Self {
        Self {
            sky_color: Color::WHITE,
            ground_color: Color::WHITE,
            intensity: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFilter {
    /// Chooses the closest texel. Useful for deliberately pixelated artwork.
    Nearest,
    /// Bilinearly blends the four nearest texels in the base texture.
    Linear,
    /// Bilinearly samples the two nearest mip levels and blends between them.
    ///
    /// Lantern derives a perspective-correct texture footprint per triangle,
    /// so distant and steeply angled surfaces select coarser levels instead of
    /// shimmering. Mip chains are generated lazily and cached by [`Renderer3D`].
    /// Straight-alpha mip levels exclude hidden matte color. Alpha-tested
    /// materials additionally preserve the authored cutoff coverage at every
    /// retained level.
    Trilinear,
}

/// Selects the cost and fidelity of the software renderer's lighting path.
///
/// Flat lighting evaluates hemisphere and directional light once per triangle,
/// retaining readable mesh shape without interpolating normals or evaluating
/// material light equations for every covered pixel. Point lights, spotlights,
/// view-dependent specular highlights, and captured surface normals require
/// [`SoftwareLighting::Fragment`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoftwareLighting {
    /// Retains albedo, textures, emissive color, opacity, depth, and fog only.
    Unlit,
    /// Evaluates ambient and directional lighting once for each triangle.
    Flat,
    /// Evaluates complete material and scene lighting for every covered pixel.
    #[default]
    Fragment,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct TextureCacheKey {
    width: usize,
    height: usize,
    pixels: usize,
    alpha: usize,
    signature: u64,
    mip_mode: TextureMipMode,
}

impl TextureCacheKey {
    fn new(texture: &TextureAsset, mip_mode: TextureMipMode) -> Self {
        let pixel = |index: usize| {
            texture
                .pixels
                .get(index.min(texture.pixels.len().saturating_sub(1)))
                .map_or(0, |color| u64::from(color.argb()))
        };
        let alpha = |index: usize| {
            texture
                .alpha
                .get(index.min(texture.alpha.len().saturating_sub(1)))
                .copied()
                .unwrap_or(255)
        };
        Self {
            width: texture.width,
            height: texture.height,
            pixels: texture.pixels.as_ptr() as usize,
            alpha: texture.alpha.as_ptr() as usize,
            signature: pixel(0)
                ^ pixel(texture.pixels.len() / 2).rotate_left(17)
                ^ pixel(texture.pixels.len().saturating_sub(1)).rotate_left(37)
                ^ u64::from(alpha(0)).rotate_left(7)
                ^ u64::from(alpha(texture.alpha.len().saturating_sub(1))).rotate_left(47),
            mip_mode,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: Color,
    pub start: f32,
    pub end: f32,
}

/// Controls the renderer's depth/normal-aware screen-space ambient occlusion
/// pass. Distances are measured in view-space world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientOcclusion {
    pub radius_pixels: usize,
    pub radius: f32,
    pub bias: f32,
    pub intensity: f32,
    pub fade_start: f32,
    pub fade_end: f32,
}

impl Default for AmbientOcclusion {
    fn default() -> Self {
        Self {
            radius_pixels: 3,
            radius: 1.0,
            bias: 0.025,
            intensity: 0.45,
            fade_start: 18.0,
            fade_end: 40.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DepthBuffer {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl DepthBuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            values: vec![f32::INFINITY; width * height],
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        if self.width != width || self.height != height {
            self.width = width;
            self.height = height;
            self.values.resize(width * height, f32::INFINITY);
        }
    }

    pub fn clear(&mut self) {
        self.values.fill(f32::INFINITY);
    }

    #[inline]
    fn test_index(&self, index: usize, depth: f32) -> bool {
        debug_assert!(index < self.values.len());
        depth < self.values[index]
    }

    #[inline]
    fn test_and_write_index(&mut self, index: usize, depth: f32) -> bool {
        debug_assert!(index < self.values.len());
        if depth < self.values[index] {
            self.values[index] = depth;
            true
        } else {
            false
        }
    }

    #[inline]
    fn write_index(&mut self, index: usize, depth: f32) {
        debug_assert!(index < self.values.len());
        self.values[index] = depth;
    }
}

#[derive(Clone, Debug)]
struct SurfaceBuffer {
    width: usize,
    height: usize,
    view_depth: Vec<f32>,
    normals: Vec<Vec3>,
}

impl SurfaceBuffer {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            view_depth: vec![f32::INFINITY; width * height],
            normals: vec![Vec3::ZERO; width * height],
        }
    }

    fn resize(&mut self, width: usize, height: usize) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.view_depth.resize(width * height, f32::INFINITY);
        self.normals.resize(width * height, Vec3::ZERO);
    }

    fn clear(&mut self) {
        self.view_depth.fill(f32::INFINITY);
        self.normals.fill(Vec3::ZERO);
    }

    #[cfg(test)]
    fn write(&mut self, x: i32, y: i32, view_depth: f32, normal: Vec3) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = y as usize * self.width + x as usize;
        self.view_depth[index] = view_depth;
        self.normals[index] = normal;
    }

    #[inline]
    fn write_index(&mut self, index: usize, view_depth: f32, normal: Vec3) {
        debug_assert!(index < self.view_depth.len());
        self.view_depth[index] = view_depth;
        self.normals[index] = normal;
    }
}

#[derive(Clone, Copy, Debug)]
struct ScreenVertex {
    x: f32,
    y: f32,
    z: f32,
    inv_w: f32,
    uv: Vec2,
    normal: Vec3,
    world_pos: Vec3,
    color: Color,
}

#[derive(Clone, Copy, Debug)]
struct ClipVertex {
    clip: [f32; 4],
    uv: Vec2,
    normal: Vec3,
    world_pos: Vec3,
    color: Color,
}

pub struct Renderer3D {
    depth: DepthBuffer,
    surface: SurfaceBuffer,
    stats: RenderStats,
    options: RenderOptions,
    lighting: SoftwareLighting,
    view_position: Option<Vec3>,
    spot_lights: Vec<SpotLight>,
    texture_mip_cache: HashMap<TextureCacheKey, Arc<TextureMipChain>>,
    clip_vertex_scratch: Vec<ClipVertex>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub instances_submitted: usize,
    pub instances_culled: usize,
    pub triangles_submitted: usize,
    pub triangles_drawn: usize,
    pub triangles_culled: usize,
    pub triangles_clipped: usize,
    pub pixels_drawn: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    pub backface_culling: bool,
    pub perspective_correct: bool,
    pub frustum_culling: bool,
    pub depth_clipping: bool,
    /// Records view depth and normals for screen-space passes such as ambient
    /// occlusion. Disable this when no post-pass consumes that surface data.
    pub capture_surface: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            backface_culling: false,
            perspective_correct: true,
            frustum_culling: true,
            depth_clipping: true,
            capture_surface: true,
        }
    }
}

impl Renderer3D {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            depth: DepthBuffer::new(width, height),
            surface: SurfaceBuffer::new(width, height),
            stats: RenderStats::default(),
            options: RenderOptions::default(),
            lighting: SoftwareLighting::Fragment,
            view_position: None,
            spot_lights: Vec::new(),
            texture_mip_cache: HashMap::new(),
            clip_vertex_scratch: Vec::new(),
        }
    }

    pub fn depth(&self) -> &DepthBuffer {
        &self.depth
    }

    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    pub fn options(&self) -> RenderOptions {
        self.options
    }

    pub fn set_options(&mut self, options: RenderOptions) {
        self.options = options;
    }

    /// Enables or disables per-fragment material and scene lighting.
    ///
    /// The unlit path retains albedo, textures, depth, opacity, emissive color,
    /// and fog, providing a bounded fallback for constrained software targets.
    pub fn set_lighting_enabled(&mut self, enabled: bool) {
        self.lighting = if enabled {
            SoftwareLighting::Fragment
        } else {
            SoftwareLighting::Unlit
        };
    }

    /// Selects unlit, flat per-triangle, or complete per-fragment lighting.
    pub fn set_software_lighting(&mut self, lighting: SoftwareLighting) {
        self.lighting = lighting;
    }

    pub fn software_lighting(&self) -> SoftwareLighting {
        self.lighting
    }

    /// Replaces the renderer-wide spotlights used for subsequent mesh draws.
    ///
    /// Lights persist across [`Self::begin`] calls until replaced or cleared.
    /// Keeping them on the renderer avoids copying the same camera-mounted
    /// flashlight into every material submitted during a scene pass.
    pub fn set_spot_lights(&mut self, lights: &[SpotLight]) {
        self.spot_lights.clear();
        self.spot_lights.extend_from_slice(lights);
    }

    pub fn spot_lights(&self) -> &[SpotLight] {
        &self.spot_lights
    }

    pub fn clear_spot_lights(&mut self) {
        self.spot_lights.clear();
    }

    /// Drops all lazily generated texture mip chains.
    ///
    /// Loaded textures are normally immutable and need no cache management.
    /// Call this after changing a [`TextureAsset`]'s public pixel or alpha
    /// planes in place, or after unloading a large group of streamed assets.
    pub fn clear_texture_mip_cache(&mut self) {
        self.texture_mip_cache.clear();
    }

    pub fn begin(&mut self, frame: &Frame) {
        self.begin_internal(frame, None);
    }

    /// Begins a 3D pass with the camera position needed for view-dependent
    /// material lighting such as specular highlights.
    pub fn begin_view(&mut self, frame: &Frame, view_position: Vec3) {
        self.begin_internal(frame, Some(view_position));
    }

    fn begin_internal(&mut self, frame: &Frame, view_position: Option<Vec3>) {
        self.depth.resize(frame.width(), frame.height());
        self.depth.clear();
        if self.options.capture_surface {
            self.surface.resize(frame.width(), frame.height());
            self.surface.clear();
        } else {
            self.surface.resize(0, 0);
        }
        self.stats = RenderStats::default();
        self.view_position = view_position;
    }

    /// Applies a lightweight screen-space contact-shadow pass to the completed
    /// 3D frame. Call this after submitting opaque/cutout geometry and before
    /// drawing HUD or other 2D overlays. Returns the number of shaded pixels.
    pub fn apply_ambient_occlusion(&self, frame: &mut Frame, config: AmbientOcclusion) -> usize {
        if config.intensity <= 0.0
            || config.radius <= 0.0
            || frame.width() != self.surface.width
            || frame.height() != self.surface.height
        {
            return 0;
        }
        let outer = config.radius_pixels.clamp(2, 8) as i32;
        let inner = (outer / 2).max(1);
        let offsets = [
            (-inner, 0),
            (inner, 0),
            (0, -inner),
            (0, inner),
            (-inner, -inner),
            (inner, -inner),
            (-inner, inner),
            (inner, inner),
            (-outer, 0),
            (outer, 0),
            (0, -outer),
            (0, outer),
            (-outer, -outer),
            (outer, -outer),
            (-outer, outer),
            (outer, outer),
        ];
        let mut shaded = 0;
        for y in 0..self.surface.height as i32 {
            for x in 0..self.surface.width as i32 {
                let index = y as usize * self.surface.width + x as usize;
                let depth = self.surface.view_depth[index];
                if !depth.is_finite() {
                    continue;
                }
                let normal = self.surface.normals[index];
                let bias = config.bias.max(0.0) + depth * 0.0015;
                let mut occlusion = 0.0;
                for (offset_x, offset_y) in offsets {
                    let sample_x = x + offset_x;
                    let sample_y = y + offset_y;
                    if sample_x < 0
                        || sample_y < 0
                        || sample_x >= self.surface.width as i32
                        || sample_y >= self.surface.height as i32
                    {
                        continue;
                    }
                    let sample_index = sample_y as usize * self.surface.width + sample_x as usize;
                    let sample_depth = self.surface.view_depth[sample_index];
                    if !sample_depth.is_finite() {
                        continue;
                    }
                    let delta = depth - sample_depth;
                    if delta <= bias || delta >= config.radius {
                        continue;
                    }
                    let range_weight = 1.0 - delta / config.radius;
                    let alignment = normal
                        .dot(self.surface.normals[sample_index])
                        .clamp(0.0, 1.0);
                    let orientation_weight = (1.0 - alignment).powf(0.75);
                    occlusion += range_weight * orientation_weight;
                }
                if occlusion <= 0.0 {
                    continue;
                }
                let distance_fade = if config.fade_end > config.fade_start {
                    1.0 - smoothstep(config.fade_start, config.fade_end, depth)
                } else {
                    1.0
                };
                let pixel = frame.pixels()[index];
                let color = Color::rgb(
                    ((pixel >> 16) & 0xff) as u8,
                    ((pixel >> 8) & 0xff) as u8,
                    (pixel & 0xff) as u8,
                );
                let luminance_weight = smoothstep(0.06, 0.24, color_luma(color));
                let amount =
                    (occlusion / offsets.len() as f32 * config.intensity.max(0.0) * distance_fade)
                        * luminance_weight;
                let amount = amount.clamp(0.0, 0.85);
                if amount <= 0.0 {
                    continue;
                }
                frame.set(x, y, color.shade(1.0 - amount));
                shaded += 1;
            }
        }
        shaded
    }

    pub fn draw_scene(&mut self, frame: &mut Frame, scene: &Scene3D<'_>, view_projection: Mat4) {
        let frustum = self
            .options
            .frustum_culling
            .then(|| Frustum::from_matrix(view_projection));
        for instance in scene.instances() {
            self.stats.instances_submitted += 1;
            if let Some(frustum) = frustum
                && !frustum.intersects_aabb(instance.world_bounds())
            {
                self.stats.instances_culled += 1;
                continue;
            }
            self.draw_mesh_material(
                frame,
                instance.mesh,
                instance.transform.matrix(),
                view_projection,
                &instance.material,
            );
        }
    }

    pub fn draw_mesh(
        &mut self,
        frame: &mut Frame,
        mesh: &Mesh,
        transform: Mat4,
        view_projection: Mat4,
    ) {
        self.draw_mesh_material(
            frame,
            mesh,
            transform,
            view_projection,
            &Material::default(),
        );
    }

    pub fn draw_mesh_material(
        &mut self,
        frame: &mut Frame,
        mesh: &Mesh,
        transform: Mat4,
        view_projection: Mat4,
        material: &Material<'_>,
    ) {
        let texture_mips = if material.texture_filter == TextureFilter::Trilinear {
            material.texture.and_then(|texture| {
                let mip_mode = TextureMipMode::for_filter(
                    true,
                    texture.has_alpha().then_some(material.alpha_cutoff),
                );
                let key = TextureCacheKey::new(texture, mip_mode);
                match self.texture_mip_cache.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => {
                        Some(Arc::clone(entry.get()))
                    }
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let chain = Arc::new(TextureMipChain::build_with_mode(texture, mip_mode)?);
                        entry.insert(Arc::clone(&chain));
                        Some(chain)
                    }
                }
            })
        } else {
            None
        };
        let mvp = view_projection * transform;
        let normal_matrix = transform.normal_matrix();
        let needs_normal = self.lighting != SoftwareLighting::Unlit || self.options.capture_surface;
        let needs_world_pos = self.lighting == SoftwareLighting::Fragment
            && material_needs_world_position(
                material,
                self.view_position,
                !self.spot_lights.is_empty(),
            );
        let mut clipped_vertices = std::mem::take(&mut self.clip_vertex_scratch);
        clipped_vertices.clear();
        clipped_vertices.reserve(
            mesh.vertices()
                .len()
                .saturating_sub(clipped_vertices.capacity()),
        );
        clipped_vertices.extend(mesh.vertices().iter().map(|vertex| {
            clip_vertex(
                *vertex,
                transform,
                mvp,
                normal_matrix,
                needs_normal,
                needs_world_pos,
            )
        }));

        for triangle in mesh.indices().as_chunks::<3>().0 {
            self.stats.triangles_submitted += 1;
            let Some(a) = clipped_vertices.get(triangle[0]).copied() else {
                continue;
            };
            let Some(b) = clipped_vertices.get(triangle[1]).copied() else {
                continue;
            };
            let Some(c) = clipped_vertices.get(triangle[2]).copied() else {
                continue;
            };

            if ![a, b, c].into_iter().all(clip_vertex_is_finite) {
                self.stats.triangles_culled += 1;
                continue;
            }

            // Keep only wholly in-frustum triangles on the direct hot path.
            // Any partial homogeneous-plane crossing must be clipped before
            // perspective division; merely bounding the raster rectangle can
            // still turn a close wall or foliage triangle into screen-sized
            // fragments when it crosses a side plane.
            let clip_codes = [clip_code(a), clip_code(b), clip_code(c)];
            if clip_codes
                .into_iter()
                .fold(u8::MAX, |mask, code| mask & code)
                != 0
            {
                self.stats.triangles_culled += 1;
                continue;
            }
            let inside_frustum = clip_codes.into_iter().all(|code| code == 0);
            if !self.options.depth_clipping || inside_frustum {
                let Some(a) = project_vertex(a, frame.width(), frame.height()) else {
                    continue;
                };
                let Some(b) = project_vertex(b, frame.width(), frame.height()) else {
                    continue;
                };
                let Some(c) = project_vertex(c, frame.width(), frame.height()) else {
                    continue;
                };
                self.draw_triangle(frame, a, b, c, material, texture_mips.as_deref());
                continue;
            }

            self.stats.triangles_clipped += 1;
            let (polygon, polygon_len) = clip_frustum_triangle(a, b, c);
            if polygon_len < 3 {
                self.stats.triangles_culled += 1;
                continue;
            }
            for i in 1..polygon_len - 1 {
                let Some(a) = project_vertex(polygon[0], frame.width(), frame.height()) else {
                    continue;
                };
                let Some(b) = project_vertex(polygon[i], frame.width(), frame.height()) else {
                    continue;
                };
                let Some(c) = project_vertex(polygon[i + 1], frame.width(), frame.height()) else {
                    continue;
                };
                self.draw_triangle(frame, a, b, c, material, texture_mips.as_deref());
            }
        }
        self.clip_vertex_scratch = clipped_vertices;
    }

    pub fn draw_mesh_material_culled(
        &mut self,
        frame: &mut Frame,
        mesh: &Mesh,
        transform: Mat4,
        view_projection: Mat4,
        material: &Material<'_>,
    ) {
        let frustum = self
            .options
            .frustum_culling
            .then(|| Frustum::from_matrix(view_projection));
        self.draw_mesh_material_with_frustum(
            frame,
            mesh,
            transform,
            view_projection,
            material,
            frustum,
        );
    }

    pub fn draw_mesh_material_with_frustum(
        &mut self,
        frame: &mut Frame,
        mesh: &Mesh,
        transform: Mat4,
        view_projection: Mat4,
        material: &Material<'_>,
        frustum: Option<Frustum>,
    ) {
        self.draw_mesh_material_with_bounds(
            frame,
            mesh,
            mesh.bounds(),
            transform,
            view_projection,
            material,
            frustum,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_mesh_material_with_bounds(
        &mut self,
        frame: &mut Frame,
        mesh: &Mesh,
        bounds: Aabb,
        transform: Mat4,
        view_projection: Mat4,
        material: &Material<'_>,
        frustum: Option<Frustum>,
    ) {
        self.stats.instances_submitted += 1;
        if let Some(frustum) = frustum
            && !frustum.intersects_transformed_aabb(bounds, transform)
        {
            self.stats.instances_culled += 1;
            return;
        }
        self.draw_mesh_material(frame, mesh, transform, view_projection, material);
    }

    pub fn draw_mesh_batch(
        &mut self,
        frame: &mut Frame,
        batch: &MeshBatch<'_>,
        view_projection: Mat4,
        frustum: Option<Frustum>,
    ) {
        for transform in batch.transforms() {
            self.draw_mesh_material_with_frustum(
                frame,
                batch.mesh,
                *transform,
                view_projection,
                &batch.material,
                frustum,
            );
        }
    }

    fn draw_triangle(
        &mut self,
        frame: &mut Frame,
        a: ScreenVertex,
        b: ScreenVertex,
        c: ScreenVertex,
        material: &Material<'_>,
        texture_mips: Option<&TextureMipChain>,
    ) {
        let area = edge(a.x, a.y, b.x, b.y, c.x, c.y);
        if area.abs() < 0.0001 {
            self.stats.triangles_culled += 1;
            return;
        }
        if self.options.backface_culling && area < 0.0 {
            self.stats.triangles_culled += 1;
            return;
        }
        self.stats.triangles_drawn += 1;

        let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
        let max_x = a.x.max(b.x).max(c.x).ceil().min(frame.width() as f32 - 1.0) as i32;
        let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
        let max_y =
            a.y.max(b.y)
                .max(c.y)
                .ceil()
                .min(frame.height() as f32 - 1.0) as i32;
        let opacity = material.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let writes_depth = opacity >= 1.0;
        let texture_has_alpha = material.texture.is_some_and(TextureAsset::has_alpha);
        let immediate_depth = writes_depth && material.alpha_cutoff <= 0.0 && !texture_has_alpha;
        let light_dir = if self.lighting != SoftwareLighting::Unlit {
            material.light.direction.normalized() * -1.0
        } else {
            Vec3::ZERO
        };
        let fog = material
            .fog
            .map(|fog| (fog, 1.0 / (fog.end - fog.start).max(0.001)));
        let constant_color = (a.color == b.color && a.color == c.color).then_some(a.color);
        let flat_light = (self.lighting == SoftwareLighting::Flat)
            .then(|| flat_light_color((a.normal + b.normal + c.normal).normalized(), material));
        let flat_opaque_color = (self.lighting != SoftwareLighting::Fragment
            && immediate_depth
            && material.texture.is_none()
            && fog.is_none())
        .then(|| {
            let mut color = material
                .albedo
                .multiply(constant_color.unwrap_or(Color::WHITE));
            if let Some(light) = flat_light {
                color = color.multiply(light);
            }
            if material.emissive_intensity > 0.0 {
                color = add_color(color, material.emissive.shade(material.emissive_intensity));
            }
            color
        })
        .filter(|_| constant_color.is_some());
        let texture_lod = material.texture.and_then(|texture| {
            (material.texture_filter == TextureFilter::Trilinear).then(|| {
                triangle_texture_lod(
                    a,
                    b,
                    c,
                    texture.width,
                    texture.height,
                    self.options.perspective_correct,
                )
            })
        });
        let interpolation = InterpolationNeeds {
            uv: material.texture.is_some(),
            normal: self.lighting == SoftwareLighting::Fragment || self.options.capture_surface,
            world_pos: self.lighting == SoftwareLighting::Fragment
                && material_needs_world_position(
                    material,
                    self.view_position,
                    !self.spot_lights.is_empty(),
                ),
            view_depth: fog.is_some() || self.options.capture_surface,
            constant_color,
        };

        let inv_area = area.recip();
        let sample_x = min_x as f32 + 0.5;
        let sample_y = min_y as f32 + 0.5;
        let mut row_w0 = edge(b.x, b.y, c.x, c.y, sample_x, sample_y) * inv_area;
        let mut row_w1 = edge(c.x, c.y, a.x, a.y, sample_x, sample_y) * inv_area;
        let mut row_w2 = edge(a.x, a.y, b.x, b.y, sample_x, sample_y) * inv_area;
        let w0_dx = (c.y - b.y) * inv_area;
        let w1_dx = (a.y - c.y) * inv_area;
        let w2_dx = (b.y - a.y) * inv_area;
        let w0_dy = (b.x - c.x) * inv_area;
        let w1_dy = (c.x - a.x) * inv_area;
        let w2_dy = (a.x - b.x) * inv_area;
        let frame_width = frame.width();

        // Emergency software tiers use opaque, untextured flat materials.
        // Keep their inner loop to coverage + depth + one framebuffer store;
        // constructing interpolation bundles and repeatedly multiplying the
        // same colors is disproportionately expensive in WebAssembly.
        if let Some(final_color) = flat_opaque_color {
            for y in min_y..=max_y {
                let mut w0 = row_w0;
                let mut w1 = row_w1;
                let mut w2 = row_w2;
                for x in min_x..=max_x {
                    if (w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                        || (w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
                    {
                        let pixel_index = y as usize * frame_width + x as usize;
                        let depth = a.z * w0 + b.z * w1 + c.z * w2;
                        if self.depth.test_and_write_index(pixel_index, depth) {
                            frame.set_physical_index(pixel_index, final_color);
                            self.stats.pixels_drawn += 1;
                        }
                    }
                    w0 += w0_dx;
                    w1 += w1_dx;
                    w2 += w2_dx;
                }
                row_w0 += w0_dy;
                row_w1 += w1_dy;
                row_w2 += w2_dy;
            }
            return;
        }

        // Opaque nearest-filtered materials are the workhorse of constrained
        // software scenes. With flat/unlit shading, every attribute except UV
        // is constant across a triangle, so advance the perspective numerator
        // and reciprocal denominator incrementally instead of constructing a
        // complete interpolation bundle for every covered pixel.
        let raster_bounds_area = ((max_x - min_x + 1).max(0) as usize)
            .saturating_mul((max_y - min_y + 1).max(0) as usize);
        let fast_nearest_texture = (self.lighting != SoftwareLighting::Fragment
            && immediate_depth
            && material.texture_filter == TextureFilter::Nearest
            && fog.is_none()
            // For very large triangles LLVM's general interpolation loop is
            // already excellent and its fewer live row accumulators win.
            // This specialization targets the many modest prop/actor faces
            // that dominate real software scenes.
            && raster_bounds_area <= 65_536)
            .then_some(material.texture)
            .flatten()
            .filter(|texture| !texture.has_alpha())
            .zip(constant_color);
        if let Some((texture, vertex_color)) = fast_nearest_texture {
            let base_color = material.albedo.multiply(vertex_color);
            let emissive = (material.emissive_intensity > 0.0)
                .then(|| material.emissive.shade(material.emissive_intensity));
            let shade_texel = |texel: Color| {
                let color = base_color.multiply(texel);
                let lit = flat_light.map_or(color, |light| color.multiply(light));
                emissive.map_or(lit, |emissive| add_color(lit, emissive))
            };

            if self.options.perspective_correct {
                let weighted_u = [a.uv.x * a.inv_w, b.uv.x * b.inv_w, c.uv.x * c.inv_w];
                let weighted_v = [a.uv.y * a.inv_w, b.uv.y * b.inv_w, c.uv.y * c.inv_w];
                let mut row_inverse_w = a.inv_w * row_w0 + b.inv_w * row_w1 + c.inv_w * row_w2;
                let mut row_u =
                    weighted_u[0] * row_w0 + weighted_u[1] * row_w1 + weighted_u[2] * row_w2;
                let mut row_v =
                    weighted_v[0] * row_w0 + weighted_v[1] * row_w1 + weighted_v[2] * row_w2;
                let inverse_w_dx = a.inv_w * w0_dx + b.inv_w * w1_dx + c.inv_w * w2_dx;
                let inverse_w_dy = a.inv_w * w0_dy + b.inv_w * w1_dy + c.inv_w * w2_dy;
                let u_dx = weighted_u[0] * w0_dx + weighted_u[1] * w1_dx + weighted_u[2] * w2_dx;
                let u_dy = weighted_u[0] * w0_dy + weighted_u[1] * w1_dy + weighted_u[2] * w2_dy;
                let v_dx = weighted_v[0] * w0_dx + weighted_v[1] * w1_dx + weighted_v[2] * w2_dx;
                let v_dy = weighted_v[0] * w0_dy + weighted_v[1] * w1_dy + weighted_v[2] * w2_dy;
                for y in min_y..=max_y {
                    let mut w0 = row_w0;
                    let mut w1 = row_w1;
                    let mut w2 = row_w2;
                    let mut inverse_w = row_inverse_w;
                    let mut u = row_u;
                    let mut v = row_v;
                    for x in min_x..=max_x {
                        if (w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                            || (w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
                        {
                            let pixel_index = y as usize * frame_width + x as usize;
                            let depth = a.z * w0 + b.z * w1 + c.z * w2;
                            if self.depth.test_and_write_index(pixel_index, depth) {
                                let reciprocal_w = inverse_w.max(0.000_001).recip();
                                let texel =
                                    texture.sample_nearest(u * reciprocal_w, v * reciprocal_w);
                                frame.set_physical_index(pixel_index, shade_texel(texel));
                                self.stats.pixels_drawn += 1;
                            }
                        }
                        w0 += w0_dx;
                        w1 += w1_dx;
                        w2 += w2_dx;
                        inverse_w += inverse_w_dx;
                        u += u_dx;
                        v += v_dx;
                    }
                    row_w0 += w0_dy;
                    row_w1 += w1_dy;
                    row_w2 += w2_dy;
                    row_inverse_w += inverse_w_dy;
                    row_u += u_dy;
                    row_v += v_dy;
                }
            } else {
                let mut row_u = a.uv.x * row_w0 + b.uv.x * row_w1 + c.uv.x * row_w2;
                let mut row_v = a.uv.y * row_w0 + b.uv.y * row_w1 + c.uv.y * row_w2;
                let u_dx = a.uv.x * w0_dx + b.uv.x * w1_dx + c.uv.x * w2_dx;
                let u_dy = a.uv.x * w0_dy + b.uv.x * w1_dy + c.uv.x * w2_dy;
                let v_dx = a.uv.y * w0_dx + b.uv.y * w1_dx + c.uv.y * w2_dx;
                let v_dy = a.uv.y * w0_dy + b.uv.y * w1_dy + c.uv.y * w2_dy;
                for y in min_y..=max_y {
                    let mut w0 = row_w0;
                    let mut w1 = row_w1;
                    let mut w2 = row_w2;
                    let mut u = row_u;
                    let mut v = row_v;
                    for x in min_x..=max_x {
                        if (w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                            || (w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
                        {
                            let pixel_index = y as usize * frame_width + x as usize;
                            let depth = a.z * w0 + b.z * w1 + c.z * w2;
                            if self.depth.test_and_write_index(pixel_index, depth) {
                                let texel = texture.sample_nearest(u, v);
                                frame.set_physical_index(pixel_index, shade_texel(texel));
                                self.stats.pixels_drawn += 1;
                            }
                        }
                        w0 += w0_dx;
                        w1 += w1_dx;
                        w2 += w2_dx;
                        u += u_dx;
                        v += v_dx;
                    }
                    row_w0 += w0_dy;
                    row_w1 += w1_dy;
                    row_w2 += w2_dy;
                    row_u += u_dy;
                    row_v += v_dy;
                }
            }
            return;
        }

        // Large terrain meshes deliberately vary their vertex tint to carry
        // biome and elevation color while using the same opaque nearest-
        // filtered ground tile. Keep that common case out of the general
        // interpolation bundle: UV and RGB-over-W can all advance as simple
        // row accumulators, with one shared reciprocal per visible pixel.
        let fast_varying_nearest_texture = (self.lighting != SoftwareLighting::Fragment
            && immediate_depth
            && material.texture_filter == TextureFilter::Nearest
            && fog.is_none()
            && self.options.perspective_correct
            && constant_color.is_none()
            && raster_bounds_area <= 65_536)
            .then_some(material.texture)
            .flatten()
            .filter(|texture| !texture.has_alpha());
        if let Some(texture) = fast_varying_nearest_texture {
            let emissive = (material.emissive_intensity > 0.0)
                .then(|| material.emissive.shade(material.emissive_intensity));
            let shade_texel = |texel: Color, vertex_color: Color| {
                let color = material.albedo.multiply(vertex_color).multiply(texel);
                let lit = flat_light.map_or(color, |light| color.multiply(light));
                emissive.map_or(lit, |emissive| add_color(lit, emissive))
            };
            let weighted_u = [a.uv.x * a.inv_w, b.uv.x * b.inv_w, c.uv.x * c.inv_w];
            let weighted_v = [a.uv.y * a.inv_w, b.uv.y * b.inv_w, c.uv.y * c.inv_w];
            let weighted_r = [
                f32::from(a.color.r()) * a.inv_w,
                f32::from(b.color.r()) * b.inv_w,
                f32::from(c.color.r()) * c.inv_w,
            ];
            let weighted_g = [
                f32::from(a.color.g()) * a.inv_w,
                f32::from(b.color.g()) * b.inv_w,
                f32::from(c.color.g()) * c.inv_w,
            ];
            let weighted_blue = [
                f32::from(a.color.b()) * a.inv_w,
                f32::from(b.color.b()) * b.inv_w,
                f32::from(c.color.b()) * c.inv_w,
            ];
            let weighted_value = |values: [f32; 3], w0: f32, w1: f32, w2: f32| {
                values[0] * w0 + values[1] * w1 + values[2] * w2
            };
            let mut row_inverse_w = a.inv_w * row_w0 + b.inv_w * row_w1 + c.inv_w * row_w2;
            let mut row_u = weighted_value(weighted_u, row_w0, row_w1, row_w2);
            let mut row_v = weighted_value(weighted_v, row_w0, row_w1, row_w2);
            let mut row_r = weighted_value(weighted_r, row_w0, row_w1, row_w2);
            let mut row_g = weighted_value(weighted_g, row_w0, row_w1, row_w2);
            let mut row_blue = weighted_value(weighted_blue, row_w0, row_w1, row_w2);
            let gradient = |values: [f32; 3], dw0: f32, dw1: f32, dw2: f32| {
                values[0] * dw0 + values[1] * dw1 + values[2] * dw2
            };
            let inverse_w_dx = a.inv_w * w0_dx + b.inv_w * w1_dx + c.inv_w * w2_dx;
            let inverse_w_dy = a.inv_w * w0_dy + b.inv_w * w1_dy + c.inv_w * w2_dy;
            let u_dx = gradient(weighted_u, w0_dx, w1_dx, w2_dx);
            let u_dy = gradient(weighted_u, w0_dy, w1_dy, w2_dy);
            let v_dx = gradient(weighted_v, w0_dx, w1_dx, w2_dx);
            let v_dy = gradient(weighted_v, w0_dy, w1_dy, w2_dy);
            let r_dx = gradient(weighted_r, w0_dx, w1_dx, w2_dx);
            let r_dy = gradient(weighted_r, w0_dy, w1_dy, w2_dy);
            let g_dx = gradient(weighted_g, w0_dx, w1_dx, w2_dx);
            let g_dy = gradient(weighted_g, w0_dy, w1_dy, w2_dy);
            let blue_dx = gradient(weighted_blue, w0_dx, w1_dx, w2_dx);
            let blue_dy = gradient(weighted_blue, w0_dy, w1_dy, w2_dy);
            for y in min_y..=max_y {
                let mut w0 = row_w0;
                let mut w1 = row_w1;
                let mut w2 = row_w2;
                let mut inverse_w = row_inverse_w;
                let mut u = row_u;
                let mut v = row_v;
                let mut r = row_r;
                let mut g = row_g;
                let mut blue = row_blue;
                for x in min_x..=max_x {
                    if (w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                        || (w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
                    {
                        let pixel_index = y as usize * frame_width + x as usize;
                        let depth = a.z * w0 + b.z * w1 + c.z * w2;
                        if self.depth.test_and_write_index(pixel_index, depth) {
                            let reciprocal_w = inverse_w.max(0.000_001).recip();
                            let vertex_color = Color::rgb(
                                (r * reciprocal_w).clamp(0.0, 255.0) as u8,
                                (g * reciprocal_w).clamp(0.0, 255.0) as u8,
                                (blue * reciprocal_w).clamp(0.0, 255.0) as u8,
                            );
                            let texel = texture.sample_nearest(u * reciprocal_w, v * reciprocal_w);
                            frame.set_physical_index(pixel_index, shade_texel(texel, vertex_color));
                            self.stats.pixels_drawn += 1;
                        }
                    }
                    w0 += w0_dx;
                    w1 += w1_dx;
                    w2 += w2_dx;
                    inverse_w += inverse_w_dx;
                    u += u_dx;
                    v += v_dx;
                    r += r_dx;
                    g += g_dx;
                    blue += blue_dx;
                }
                row_w0 += w0_dy;
                row_w1 += w1_dy;
                row_w2 += w2_dy;
                row_inverse_w += inverse_w_dy;
                row_u += u_dy;
                row_v += v_dy;
                row_r += r_dy;
                row_g += g_dy;
                row_blue += blue_dy;
            }
            return;
        }

        for y in min_y..=max_y {
            let mut w0 = row_w0;
            let mut w1 = row_w1;
            let mut w2 = row_w2;
            for x in min_x..=max_x {
                let pixel_index = y as usize * frame_width + x as usize;
                'pixel: {
                    if !((w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                        || (w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0))
                    {
                        break 'pixel;
                    }
                    let depth = a.z * w0 + b.z * w1 + c.z * w2;
                    let visible = if immediate_depth {
                        self.depth.test_and_write_index(pixel_index, depth)
                    } else {
                        self.depth.test_index(pixel_index, depth)
                    };
                    if visible {
                        let attrs =
                            interpolate_attrs(a, b, c, w0, w1, w2, self.options, interpolation);
                        let mut color = material.albedo.multiply(attrs.color);
                        let mut texel_alpha = 1.0;
                        if let Some(texture) = material.texture {
                            let (texel, alpha) = match material.texture_filter {
                                TextureFilter::Nearest => {
                                    texture.sample_nearest_with_alpha(attrs.uv.x, attrs.uv.y)
                                }
                                TextureFilter::Linear => (
                                    texture.sample_linear(attrs.uv.x, attrs.uv.y),
                                    texture.sample_alpha_linear(attrs.uv.x, attrs.uv.y),
                                ),
                                TextureFilter::Trilinear => texture_mips.map_or_else(
                                    || {
                                        (
                                            texture.sample_linear(attrs.uv.x, attrs.uv.y),
                                            texture.sample_alpha_linear(attrs.uv.x, attrs.uv.y),
                                        )
                                    },
                                    |mips| {
                                        mips.sample_with_alpha(
                                            texture,
                                            attrs.uv.x,
                                            attrs.uv.y,
                                            texture_lod.unwrap_or(0.0),
                                        )
                                    },
                                ),
                            };
                            texel_alpha = f32::from(alpha) / 255.0;
                            if material.alpha_cutoff > 0.0 {
                                let cutout_sample = if texture.has_alpha() {
                                    texel_alpha
                                } else {
                                    color_luma(texel)
                                };
                                if cutout_sample < material.alpha_cutoff {
                                    break 'pixel;
                                }
                                texel_alpha = 1.0;
                            } else if texel_alpha <= 0.0 {
                                break 'pixel;
                            }
                            color = color.multiply(texel);
                        }
                        let pixel_opacity = opacity * texel_alpha;
                        let mut lit = color;
                        if self.lighting == SoftwareLighting::Fragment {
                            let diffuse =
                                attrs.normal.dot(light_dir).max(0.0) * material.light.intensity;
                            let ambient_color =
                                material.ambient_light.map_or(Color::WHITE, |light| {
                                    let amount = (attrs.normal.y * 0.5 + 0.5).clamp(0.0, 1.0);
                                    light.ground_color.mix(light.sky_color, amount)
                                });
                            let ambient_intensity = material
                                .ambient_light
                                .map_or(1.0, |light| light.intensity.max(0.0));
                            lit = color
                                .shade(material.ambient.max(0.0) * ambient_intensity)
                                .multiply(ambient_color);
                            lit =
                                add_color(lit, color.shade(diffuse).multiply(material.light.color));
                            if let Some(view_position) = self.view_position {
                                let specular = specular_factor(
                                    attrs.normal,
                                    light_dir,
                                    view_position - attrs.world_pos,
                                    material.specular,
                                    material.roughness,
                                ) * material.light.intensity;
                                lit = add_color(lit, material.light.color.shade(specular));
                            }
                            if let Some(point) = material.point_light {
                                lit = apply_point_light(
                                    lit,
                                    color,
                                    attrs.normal,
                                    attrs.world_pos,
                                    point,
                                    self.view_position,
                                    material.specular,
                                    material.roughness,
                                );
                            }
                            for &point in material.point_lights {
                                lit = apply_point_light(
                                    lit,
                                    color,
                                    attrs.normal,
                                    attrs.world_pos,
                                    point,
                                    self.view_position,
                                    material.specular,
                                    material.roughness,
                                );
                            }
                            for &spot in &self.spot_lights {
                                lit = apply_spot_light(
                                    lit,
                                    color,
                                    attrs.normal,
                                    attrs.world_pos,
                                    spot,
                                    self.view_position,
                                    material.specular,
                                    material.roughness,
                                );
                            }
                        } else if let Some(light) = flat_light {
                            lit = color.multiply(light);
                        }
                        if material.emissive_intensity > 0.0 {
                            lit = add_color(
                                lit,
                                material.emissive.shade(material.emissive_intensity),
                            );
                        }
                        let final_color = if let Some((fog, inv_fog_range)) = fog {
                            let amount =
                                ((attrs.view_depth - fog.start) * inv_fog_range).clamp(0.0, 1.0);
                            lit.mix(fog.color, amount)
                        } else {
                            lit
                        };
                        let pixel_writes_depth = writes_depth && pixel_opacity >= 1.0;
                        if pixel_writes_depth && !immediate_depth {
                            self.depth.write_index(pixel_index, depth);
                        }
                        if pixel_writes_depth && self.options.capture_surface {
                            self.surface
                                .write_index(pixel_index, attrs.view_depth, attrs.normal);
                        }
                        if pixel_writes_depth {
                            frame.set_physical_index(pixel_index, final_color);
                        } else {
                            let destination = frame.pixels()[pixel_index];
                            let destination = Color::rgb(
                                ((destination >> 16) & 0xff) as u8,
                                ((destination >> 8) & 0xff) as u8,
                                (destination & 0xff) as u8,
                            );
                            frame.set_physical_index(
                                pixel_index,
                                destination.mix(final_color, pixel_opacity),
                            );
                        }
                        self.stats.pixels_drawn += 1;
                    }
                }
                w0 += w0_dx;
                w1 += w1_dx;
                w2 += w2_dx;
            }
            row_w0 += w0_dy;
            row_w1 += w1_dy;
            row_w2 += w2_dy;
        }
    }
}

fn clip_vertex(
    vertex: Vertex,
    transform: Mat4,
    mvp: Mat4,
    normal_matrix: [[f32; 3]; 3],
    needs_normal: bool,
    needs_world_pos: bool,
) -> ClipVertex {
    ClipVertex {
        clip: mvp.transform_point(vertex.pos),
        uv: vertex.uv,
        normal: if needs_normal {
            transform_normal(normal_matrix, vertex.normal)
        } else {
            Vec3::Y
        },
        world_pos: if needs_world_pos {
            point3(transform.transform_point(vertex.pos))
        } else {
            Vec3::ZERO
        },
        color: vertex.color,
    }
}

#[inline]
fn transform_normal(matrix: [[f32; 3]; 3], normal: Vec3) -> Vec3 {
    Vec3::new(
        matrix[0][0] * normal.x + matrix[0][1] * normal.y + matrix[0][2] * normal.z,
        matrix[1][0] * normal.x + matrix[1][1] * normal.y + matrix[1][2] * normal.z,
        matrix[2][0] * normal.x + matrix[2][1] * normal.y + matrix[2][2] * normal.z,
    )
    .normalized()
}

fn material_needs_world_position(
    material: &Material<'_>,
    view_position: Option<Vec3>,
    has_spot_lights: bool,
) -> bool {
    material.point_light.is_some()
        || !material.point_lights.is_empty()
        || has_spot_lights
        || (view_position.is_some() && material.specular > 0.0)
}

fn flat_light_color(normal: Vec3, material: &Material<'_>) -> Color {
    let normal = normal.normalized();
    let light_dir = material.light.direction.normalized() * -1.0;
    let diffuse = normal.dot(light_dir).max(0.0) * material.light.intensity.max(0.0);
    let ambient_color = material.ambient_light.map_or(Color::WHITE, |light| {
        let amount = (normal.y * 0.5 + 0.5).clamp(0.0, 1.0);
        light.ground_color.mix(light.sky_color, amount)
    });
    let ambient_intensity = material
        .ambient_light
        .map_or(1.0, |light| light.intensity.max(0.0));
    let ambient = Color::WHITE
        .shade(material.ambient.max(0.0) * ambient_intensity)
        .multiply(ambient_color);
    add_color(ambient, material.light.color.shade(diffuse))
}

fn project_vertex(vertex: ClipVertex, width: usize, height: usize) -> Option<ScreenVertex> {
    let clip = vertex.clip;
    if !clip.into_iter().all(f32::is_finite) || clip[3] <= 0.0001 {
        return None;
    }
    let inv_w = 1.0 / clip[3];
    let mut ndc = Vec3::new(clip[0] * inv_w, clip[1] * inv_w, clip[2] * inv_w);
    if ![ndc.x, ndc.y, ndc.z].into_iter().all(f32::is_finite) || ndc.z < -1.0001 || ndc.z > 1.0001 {
        return None;
    }
    ndc.z = ndc.z.clamp(-1.0, 1.0);
    Some(ScreenVertex {
        x: (ndc.x * 0.5 + 0.5) * width as f32,
        y: (1.0 - (ndc.y * 0.5 + 0.5)) * height as f32,
        z: ndc.z,
        inv_w,
        uv: vertex.uv,
        normal: vertex.normal,
        world_pos: vertex.world_pos,
        color: vertex.color,
    })
}

const CLIPPED_TRIANGLE_CAPACITY: usize = 12;

fn clip_frustum_triangle(
    a: ClipVertex,
    b: ClipVertex,
    c: ClipVertex,
) -> ([ClipVertex; CLIPPED_TRIANGLE_CAPACITY], usize) {
    let mut polygon = [a; CLIPPED_TRIANGLE_CAPACITY];
    polygon[1] = b;
    polygon[2] = c;
    let mut polygon_len = 3;
    let mut scratch = [a; CLIPPED_TRIANGLE_CAPACITY];
    for plane in 0..6 {
        polygon_len = clip_against_plane(&polygon[..polygon_len], plane, &mut scratch);
        std::mem::swap(&mut polygon, &mut scratch);
        if polygon_len == 0 {
            break;
        }
    }
    (polygon, polygon_len)
}

#[cfg(test)]
fn triangle_inside_frustum(a: ClipVertex, b: ClipVertex, c: ClipVertex) -> bool {
    [a, b, c].into_iter().all(|vertex| clip_code(vertex) == 0)
}

fn clip_vertex_is_finite(vertex: ClipVertex) -> bool {
    vertex.clip.into_iter().all(f32::is_finite)
        && [vertex.uv.x, vertex.uv.y].into_iter().all(f32::is_finite)
        && vertex.normal.is_finite()
        && vertex.world_pos.is_finite()
}

fn clip_plane_distance(vertex: ClipVertex, plane: usize) -> f32 {
    let [x, y, z, w] = vertex.clip;
    match plane {
        0 => z + w,
        1 => w - z,
        2 => x + w,
        3 => w - x,
        4 => y + w,
        _ => w - y,
    }
}

fn clip_code(vertex: ClipVertex) -> u8 {
    let [x, y, z, w] = vertex.clip;
    u8::from(z + w < 0.0)
        | (u8::from(w - z < 0.0) << 1)
        | (u8::from(x + w < 0.0) << 2)
        | (u8::from(w - x < 0.0) << 3)
        | (u8::from(y + w < 0.0) << 4)
        | (u8::from(w - y < 0.0) << 5)
}

fn clip_against_plane(
    vertices: &[ClipVertex],
    plane: usize,
    out: &mut [ClipVertex; CLIPPED_TRIANGLE_CAPACITY],
) -> usize {
    let Some(mut prev) = vertices.last().copied() else {
        return 0;
    };
    let mut out_len = 0;
    let mut prev_dist = clip_plane_distance(prev, plane);
    let mut prev_inside = prev_dist >= 0.0;
    for current in vertices.iter().copied() {
        let current_dist = clip_plane_distance(current, plane);
        let current_inside = current_dist >= 0.0;
        if current_inside != prev_inside {
            let t = prev_dist / (prev_dist - current_dist);
            out[out_len] = lerp_clip_vertex(prev, current, t);
            out_len += 1;
        }
        if current_inside {
            out[out_len] = current;
            out_len += 1;
        }
        prev = current;
        prev_dist = current_dist;
        prev_inside = current_inside;
    }
    out_len
}

fn lerp_clip_vertex(a: ClipVertex, b: ClipVertex, t: f32) -> ClipVertex {
    let t = t.clamp(0.0, 1.0);
    ClipVertex {
        clip: [
            a.clip[0] + (b.clip[0] - a.clip[0]) * t,
            a.clip[1] + (b.clip[1] - a.clip[1]) * t,
            a.clip[2] + (b.clip[2] - a.clip[2]) * t,
            a.clip[3] + (b.clip[3] - a.clip[3]) * t,
        ],
        uv: a.uv + (b.uv - a.uv) * t,
        normal: (a.normal + (b.normal - a.normal) * t).normalized(),
        world_pos: a.world_pos + (b.world_pos - a.world_pos) * t,
        color: a.color.mix(b.color, t),
    }
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[derive(Clone, Copy)]
struct InterpolatedAttrs {
    uv: Vec2,
    normal: Vec3,
    world_pos: Vec3,
    color: Color,
    view_depth: f32,
}

#[derive(Clone, Copy)]
struct InterpolationNeeds {
    uv: bool,
    normal: bool,
    world_pos: bool,
    view_depth: bool,
    constant_color: Option<Color>,
}

fn triangle_texture_lod(
    a: ScreenVertex,
    b: ScreenVertex,
    c: ScreenVertex,
    texture_width: usize,
    texture_height: usize,
    perspective_correct: bool,
) -> f32 {
    let area = edge(a.x, a.y, b.x, b.y, c.x, c.y);
    if area.abs() < 0.0001 {
        return 0.0;
    }
    let dw_dx = [(c.y - b.y) / area, (a.y - c.y) / area, (b.y - a.y) / area];
    let dw_dy = [(b.x - c.x) / area, (c.x - a.x) / area, (a.x - b.x) / area];
    let derivative = |values: [Vec2; 3], gradient: [f32; 3]| {
        values[0] * gradient[0] + values[1] * gradient[1] + values[2] * gradient[2]
    };
    let (uv_dx, uv_dy) = if perspective_correct {
        let inv_w = (a.inv_w + b.inv_w + c.inv_w) / 3.0;
        let uv_over_w = (a.uv * a.inv_w + b.uv * b.inv_w + c.uv * c.inv_w) / 3.0;
        let uv = uv_over_w / inv_w.max(0.000001);
        let inv_w_dx = a.inv_w * dw_dx[0] + b.inv_w * dw_dx[1] + c.inv_w * dw_dx[2];
        let inv_w_dy = a.inv_w * dw_dy[0] + b.inv_w * dw_dy[1] + c.inv_w * dw_dy[2];
        let weighted_uv = [a.uv * a.inv_w, b.uv * b.inv_w, c.uv * c.inv_w];
        (
            (derivative(weighted_uv, dw_dx) - uv * inv_w_dx) / inv_w.max(0.000001),
            (derivative(weighted_uv, dw_dy) - uv * inv_w_dy) / inv_w.max(0.000001),
        )
    } else {
        let uv = [a.uv, b.uv, c.uv];
        (derivative(uv, dw_dx), derivative(uv, dw_dy))
    };
    let footprint =
        |uv: Vec2| Vec2::new(uv.x * texture_width as f32, uv.y * texture_height as f32).len();
    footprint(uv_dx).max(footprint(uv_dy)).max(1.0).log2()
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn interpolate_attrs(
    a: ScreenVertex,
    b: ScreenVertex,
    c: ScreenVertex,
    w0: f32,
    w1: f32,
    w2: f32,
    options: RenderOptions,
    needs: InterpolationNeeds,
) -> InterpolatedAttrs {
    if options.perspective_correct {
        let perspective_w0 = a.inv_w * w0;
        let perspective_w1 = b.inv_w * w1;
        let perspective_w2 = c.inv_w * w2;
        let inv_w = (perspective_w0 + perspective_w1 + perspective_w2).max(0.000001);
        let reciprocal_w = inv_w.recip();
        let uv = if needs.uv {
            (a.uv * perspective_w0 + b.uv * perspective_w1 + c.uv * perspective_w2) * reciprocal_w
        } else {
            Vec2::new(0.0, 0.0)
        };
        // Normalization cancels the shared perspective denominator, avoiding
        // three divisions for every shaded fragment.
        let normal = if needs.normal {
            (a.normal * perspective_w0 + b.normal * perspective_w1 + c.normal * perspective_w2)
                .normalized()
        } else {
            Vec3::Y
        };
        let world_pos = if needs.world_pos {
            (a.world_pos * perspective_w0
                + b.world_pos * perspective_w1
                + c.world_pos * perspective_w2)
                * reciprocal_w
        } else {
            Vec3::ZERO
        };
        let color = needs.constant_color.unwrap_or_else(|| {
            mix3_weighted(
                a.color,
                b.color,
                c.color,
                perspective_w0 * reciprocal_w,
                perspective_w1 * reciprocal_w,
                perspective_w2 * reciprocal_w,
            )
        });
        InterpolatedAttrs {
            uv,
            normal,
            world_pos,
            color,
            view_depth: if needs.view_depth { reciprocal_w } else { 0.0 },
        }
    } else {
        let inv_w = (a.inv_w * w0 + b.inv_w * w1 + c.inv_w * w2).max(0.000001);
        InterpolatedAttrs {
            uv: if needs.uv {
                a.uv * w0 + b.uv * w1 + c.uv * w2
            } else {
                Vec2::new(0.0, 0.0)
            },
            normal: if needs.normal {
                (a.normal * w0 + b.normal * w1 + c.normal * w2).normalized()
            } else {
                Vec3::Y
            },
            world_pos: if needs.world_pos {
                a.world_pos * w0 + b.world_pos * w1 + c.world_pos * w2
            } else {
                Vec3::ZERO
            },
            color: needs
                .constant_color
                .unwrap_or_else(|| mix3_weighted(a.color, b.color, c.color, w0, w1, w2)),
            view_depth: if needs.view_depth { inv_w.recip() } else { 0.0 },
        }
    }
}

fn point3(v: [f32; 4]) -> Vec3 {
    if v[3].abs() > 0.0001 {
        Vec3::new(v[0] / v[3], v[1] / v[3], v[2] / v[3])
    } else {
        Vec3::new(v[0], v[1], v[2])
    }
}

fn add_color(a: Color, b: Color) -> Color {
    Color::rgb(
        a.r().saturating_add(b.r()),
        a.g().saturating_add(b.g()),
        a.b().saturating_add(b.b()),
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_point_light(
    lit: Color,
    color: Color,
    normal: Vec3,
    world_pos: Vec3,
    point: PointLight,
    view_position: Option<Vec3>,
    specular: f32,
    roughness: f32,
) -> Color {
    let to_light = point.position - world_pos;
    let attenuation = point.attenuation_at(world_pos);
    if attenuation <= 0.0 {
        return lit;
    }
    let light_dir = to_light.normalized();
    let point_diffuse = normal.dot(light_dir).max(0.0) * point.intensity * attenuation;
    let mut lit = add_color(lit, color.shade(point_diffuse).multiply(point.color));
    if let Some(view_position) = view_position {
        let highlight = specular_factor(
            normal,
            light_dir,
            view_position - world_pos,
            specular,
            roughness,
        ) * point.intensity
            * attenuation;
        lit = add_color(lit, point.color.shade(highlight));
    }
    lit
}

#[allow(clippy::too_many_arguments)]
fn apply_spot_light(
    lit: Color,
    color: Color,
    normal: Vec3,
    world_pos: Vec3,
    spot: SpotLight,
    view_position: Option<Vec3>,
    specular: f32,
    roughness: f32,
) -> Color {
    let attenuation = spot.attenuation_at(world_pos);
    if attenuation <= 0.0 || spot.intensity <= 0.0 {
        return lit;
    }
    let light_dir = (spot.position - world_pos).normalized();
    let diffuse = normal.dot(light_dir).max(0.0) * spot.intensity * attenuation;
    let mut lit = add_color(lit, color.shade(diffuse).multiply(spot.color));
    if let Some(view_position) = view_position {
        let highlight = specular_factor(
            normal,
            light_dir,
            view_position - world_pos,
            specular,
            roughness,
        ) * spot.intensity
            * attenuation;
        lit = add_color(lit, spot.color.shade(highlight));
    }
    lit
}

fn specular_factor(
    normal: Vec3,
    light_dir: Vec3,
    view_dir: Vec3,
    specular: f32,
    roughness: f32,
) -> f32 {
    if specular <= 0.0 {
        return 0.0;
    }
    let half_dir = (light_dir + view_dir.normalized()).normalized();
    let exponent = 4.0 + (1.0 - roughness.clamp(0.0, 1.0)).powi(2) * 124.0;
    normal.dot(half_dir).max(0.0).powf(exponent) * specular.max(0.0)
}

fn color_luma(color: Color) -> f32 {
    (color.r() as f32 * 0.2126 + color.g() as f32 * 0.7152 + color.b() as f32 * 0.0722) / 255.0
}

fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix3_weighted(a: Color, b: Color, c: Color, w0: f32, w1: f32, w2: f32) -> Color {
    Color::rgb(
        (a.r() as f32 * w0 + b.r() as f32 * w1 + c.r() as f32 * w2).clamp(0.0, 255.0) as u8,
        (a.g() as f32 * w0 + b.g() as f32 * w1 + c.g() as f32 * w2).clamp(0.0, 255.0) as u8,
        (a.b() as f32 * w0 + b.b() as f32 * w1 + c.b() as f32 * w2).clamp(0.0, 255.0) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        AmbientOcclusion, Fog, HemisphereLight, Material, PointLight, RenderOptions, Renderer3D,
        ScreenVertex, SoftwareLighting, SpotLight, TextureFilter, flat_light_color,
    };
    use crate::{
        Camera3D, Color, Frame, Mat4, Mesh, MeshBatch, MeshInstance, Scene3D, TextureAsset,
        Transform3D, Vec2, Vec3, Vertex,
    };

    #[test]
    fn renderer_draws_visible_cube_pixels() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_mesh(
            &mut frame,
            &Mesh::cube(1.0, Color::rgb(200, 80, 40)),
            Mat4::IDENTITY,
            camera.view_projection(aspect),
        );

        assert!(
            frame
                .pixels()
                .iter()
                .any(|pixel| *pixel != Color::BLACK.argb())
        );
        assert!(renderer.stats().triangles_submitted > 0);
        assert!(renderer.stats().pixels_drawn > 0);
    }

    #[test]
    fn disabled_lighting_keeps_flat_opaque_albedo_visible() {
        let mut frame = Frame::new(64, 48);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_options(RenderOptions {
            capture_surface: false,
            ..RenderOptions::default()
        });
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let albedo = Color::rgb(92, 147, 63);
        let material = Material {
            albedo,
            ambient: 0.0,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            ..Material::default()
        };
        let view_projection = camera.view_projection(frame.width() as f32 / frame.height() as f32);

        frame.clear(Color::BLACK);
        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::IDENTITY,
            view_projection,
            &material,
        );
        let center = frame.height() / 2 * frame.width() + frame.width() / 2;
        assert_eq!(frame.pixels()[center], Color::BLACK.argb());

        frame.clear(Color::BLACK);
        renderer.set_lighting_enabled(false);
        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::IDENTITY,
            view_projection,
            &material,
        );
        assert_eq!(frame.pixels()[center], albedo.argb());
        assert!(renderer.stats().pixels_drawn > 0);
    }

    #[test]
    fn flat_lighting_keeps_directional_shape_without_fragment_lighting() {
        let material = Material {
            ambient: 0.2,
            ambient_light: Some(HemisphereLight {
                sky_color: Color::rgb(210, 225, 240),
                ground_color: Color::rgb(90, 75, 60),
                intensity: 0.8,
            }),
            light: super::DirectionalLight {
                direction: Vec3::new(0.0, -1.0, 0.0),
                color: Color::rgb(255, 240, 220),
                intensity: 0.75,
            },
            ..Material::default()
        };

        let top = flat_light_color(Vec3::Y, &material);
        let bottom = flat_light_color(Vec3::Y * -1.0, &material);
        assert!(super::color_luma(top) > super::color_luma(bottom) + 0.4);

        let mut renderer = Renderer3D::new(8, 8);
        renderer.set_software_lighting(SoftwareLighting::Flat);
        assert_eq!(renderer.software_lighting(), SoftwareLighting::Flat);
    }

    #[test]
    fn renderer_draws_textured_material() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let texture = TextureAsset::solid(2, 2, Color::rgb(40, 220, 90));
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let material = Material {
            texture: Some(&texture),
            texture_filter: TextureFilter::Linear,
            ..Material::default()
        };
        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::IDENTITY,
            camera.view_projection(aspect),
            &material,
        );

        assert!(
            frame
                .pixels()
                .iter()
                .any(|pixel| *pixel != Color::BLACK.argb())
        );
    }

    #[test]
    fn unlit_opaque_nearest_texture_fast_path_preserves_tint_and_emissive() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let texture = TextureAsset::solid(2, 2, Color::rgb(80, 160, 220));
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_software_lighting(SoftwareLighting::Unlit);
        let material = Material {
            albedo: Color::rgb(128, 255, 128),
            texture: Some(&texture),
            texture_filter: TextureFilter::Nearest,
            emissive: Color::rgb(4, 3, 2),
            emissive_intensity: 1.0,
            ..Material::default()
        };
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::IDENTITY,
            camera.view_projection(aspect),
            &material,
        );

        let center = frame.height() / 2 * frame.width() + frame.width() / 2;
        assert_eq!(frame.pixels()[center], 0xff2c_a370);
        assert!(renderer.stats().pixels_drawn > 0);
    }

    #[test]
    fn varying_tint_nearest_texture_fast_path_matches_general_interpolation() {
        let texture =
            TextureAsset::checkerboard(8, 8, 2, Color::rgb(72, 154, 96), Color::rgb(184, 198, 132));
        let mesh = Mesh::new(
            vec![
                Vertex::with_normal_uv(
                    Vec3::new(-1.25, -0.85, 0.2),
                    Vec3::Y,
                    Vec2::new(0.0, 0.0),
                    Color::rgb(238, 190, 132),
                ),
                Vertex::with_normal_uv(
                    Vec3::new(1.35, -0.8, -0.4),
                    Vec3::Y,
                    Vec2::new(3.0, 0.0),
                    Color::rgb(142, 232, 177),
                ),
                Vertex::with_normal_uv(
                    Vec3::new(-0.15, 1.15, -1.1),
                    Vec3::Y,
                    Vec2::new(1.4, 3.0),
                    Color::rgb(176, 186, 240),
                ),
            ],
            vec![0, 1, 2],
        );
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mut renderer = Renderer3D::new(96, 72);
        renderer.set_software_lighting(SoftwareLighting::Unlit);
        renderer.set_options(RenderOptions {
            backface_culling: false,
            capture_surface: false,
            ..RenderOptions::default()
        });
        let projection = camera.view_projection(96.0 / 72.0);
        let mut fast = Frame::new(96, 72);
        fast.clear(Color::BLACK);
        renderer.begin(&fast);
        renderer.draw_mesh_material(
            &mut fast,
            &mesh,
            Mat4::IDENTITY,
            projection,
            &Material {
                albedo: Color::rgb(214, 241, 228),
                texture: Some(&texture),
                texture_filter: TextureFilter::Nearest,
                ..Material::default()
            },
        );

        // A zero-contribution fog value deliberately selects the general
        // interpolation path without changing the expected output color.
        let mut general = Frame::new(96, 72);
        general.clear(Color::BLACK);
        renderer.begin(&general);
        renderer.draw_mesh_material(
            &mut general,
            &mesh,
            Mat4::IDENTITY,
            projection,
            &Material {
                albedo: Color::rgb(214, 241, 228),
                texture: Some(&texture),
                texture_filter: TextureFilter::Nearest,
                fog: Some(Fog {
                    color: Color::rgb(17, 29, 43),
                    start: 10_000.0,
                    end: 20_000.0,
                }),
                ..Material::default()
            },
        );

        assert_eq!(fast.pixels(), general.pixels());
        assert!(
            fast.pixels()
                .iter()
                .any(|pixel| *pixel != Color::BLACK.argb())
        );
    }

    #[test]
    fn perspective_texture_gradient_chooses_coarser_mips_in_triangle_distance() {
        let vertex = |x, y, inv_w, uv| ScreenVertex {
            x,
            y,
            z: 0.5,
            inv_w,
            uv,
            normal: Vec3::Y,
            world_pos: Vec3::ZERO,
            color: Color::WHITE,
        };
        let a = vertex(0.0, 0.0, 1.0, Vec2::new(0.0, 0.0));
        let b = vertex(100.0, 0.0, 1.0, Vec2::new(4.0, 0.0));
        let c = vertex(0.0, 100.0, 1.0, Vec2::new(0.0, 4.0));
        let near_lod = super::triangle_texture_lod(a, b, c, 512, 512, true);
        let a = vertex(0.0, 0.0, 0.1, Vec2::new(0.0, 0.0));
        let b = vertex(20.0, 0.0, 0.1, Vec2::new(4.0, 0.0));
        let c = vertex(0.0, 20.0, 0.1, Vec2::new(0.0, 4.0));
        let far_lod = super::triangle_texture_lod(a, b, c, 512, 512, true);

        assert!(near_lod > 1.0);
        assert!(far_lod > near_lod + 1.0);
    }

    #[test]
    fn renderer_lazily_caches_and_clears_trilinear_mips() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let texture = TextureAsset::checkerboard(8, 8, 1, Color::BLACK, Color::WHITE);
        let material = Material {
            texture: Some(&texture),
            texture_filter: TextureFilter::Trilinear,
            ..Material::default()
        };
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let view_projection = camera.view_projection(frame.width() as f32 / frame.height() as f32);

        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::IDENTITY,
            view_projection,
            &material,
        );
        assert_eq!(renderer.texture_mip_cache.len(), 1);

        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::translation(Vec3::new(2.0, 0.0, 0.0)),
            view_projection,
            &material,
        );
        assert_eq!(renderer.texture_mip_cache.len(), 1);

        renderer.clear_texture_mip_cache();
        assert!(renderer.texture_mip_cache.is_empty());

        let alpha_texture =
            TextureAsset::with_alpha(2, 1, vec![Color::WHITE; 2], vec![0, 255]).unwrap();
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::IDENTITY,
            view_projection,
            &Material {
                texture: Some(&alpha_texture),
                texture_filter: TextureFilter::Trilinear,
                ..Material::default()
            },
        );
        assert_eq!(renderer.texture_mip_cache.len(), 1);

        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::WHITE),
            Mat4::translation(Vec3::new(-2.0, 0.0, 0.0)),
            view_projection,
            &Material {
                texture: Some(&alpha_texture),
                texture_filter: TextureFilter::Trilinear,
                alpha_cutoff: 0.5,
                ..Material::default()
            },
        );
        assert_eq!(
            renderer.texture_mip_cache.len(),
            2,
            "straight-alpha and cutoff-preserving mips must not alias in cache"
        );
    }

    #[test]
    fn alpha_cutoff_pixels_do_not_write_depth() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let transparent = TextureAsset::solid(2, 2, Color::BLACK);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let aspect = frame.width() as f32 / frame.height() as f32;
        let vp = camera.view_projection(aspect);
        let cutout = Material {
            texture: Some(&transparent),
            texture_filter: TextureFilter::Nearest,
            alpha_cutoff: 0.1,
            ..Material::default()
        };
        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::upright_quad(3.0, 3.0, Color::WHITE),
            Mat4::translation(Vec3::new(0.0, -1.5, 1.2)),
            vp,
            &cutout,
        );
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::rgb(180, 60, 40)),
            Mat4::IDENTITY,
            vp,
            &Material::default(),
        );

        assert!(renderer.stats().pixels_drawn > 0);
        assert!(
            frame
                .pixels()
                .iter()
                .any(|pixel| *pixel != Color::BLACK.argb())
        );
    }

    #[test]
    fn texture_alpha_drives_cutout_instead_of_color_luminance() {
        let background = Color::rgb(24, 36, 48);
        let mut frame = Frame::new(64, 48);
        frame.clear(background);
        let texture =
            TextureAsset::with_alpha(2, 1, vec![Color::WHITE, Color::WHITE], vec![0, 255]).unwrap();
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let material = Material {
            texture: Some(&texture),
            texture_filter: TextureFilter::Nearest,
            ambient: 1.0,
            alpha_cutoff: 0.5,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            ..Material::default()
        };
        let view_projection = camera.view_projection(frame.width() as f32 / frame.height() as f32);

        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::upright_quad(2.4, 2.4, Color::WHITE),
            Mat4::translation(Vec3::new(0.0, -1.2, 0.0)),
            view_projection,
            &material,
        );

        let row = frame.height() / 2;
        let left = frame.pixels()[row * frame.width() + frame.width() / 2 - 5];
        let right = frame.pixels()[row * frame.width() + frame.width() / 2 + 5];
        assert_eq!(left, background.argb());
        assert_ne!(right, background.argb());
    }

    #[test]
    fn texture_alpha_blends_surface_without_writing_depth() {
        let background = Color::rgb(20, 40, 60);
        let mut frame = Frame::new(64, 48);
        frame.clear(background);
        let texture = TextureAsset::with_alpha(1, 1, vec![Color::WHITE], vec![128]).unwrap();
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let material = Material {
            texture: Some(&texture),
            ambient: 1.0,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            ..Material::default()
        };
        let view_projection = camera.view_projection(frame.width() as f32 / frame.height() as f32);

        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::upright_quad(2.0, 2.0, Color::WHITE),
            Mat4::translation(Vec3::new(0.0, -1.0, 0.0)),
            view_projection,
            &material,
        );

        let index = frame.height() / 2 * frame.width() + frame.width() / 2;
        assert!(renderer.depth.values[index].is_infinite());
        assert!(renderer.surface.view_depth[index].is_infinite());
        assert_ne!(frame.pixels()[index], background.argb());
        assert_ne!(frame.pixels()[index], Color::WHITE.argb());
    }

    #[test]
    fn translucent_material_blends_without_writing_depth_or_surface() {
        let background = Color::rgb(40, 60, 80);
        let mut frame = Frame::new(64, 48);
        frame.clear(background);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let aspect = frame.width() as f32 / frame.height() as f32;
        let material = Material {
            ambient: 1.0,
            opacity: 0.5,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            ..Material::default()
        };

        renderer.begin(&frame);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::upright_quad(2.0, 2.0, Color::WHITE),
            Mat4::translation(Vec3::new(0.0, -1.0, 0.0)),
            camera.view_projection(aspect),
            &material,
        );

        let index = frame.height() / 2 * frame.width() + frame.width() / 2;
        let pixel = frame.pixels()[index];
        let red = (pixel >> 16) & 0xff;
        assert!(red > u32::from(background.r()) && red < 255);
        assert!(renderer.depth.values[index].is_infinite());
        assert!(renderer.surface.view_depth[index].is_infinite());
    }

    #[test]
    fn renderer_draws_mesh_batches() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 5.0),
            ..Camera3D::default()
        };
        let mesh = Mesh::cube(0.6, Color::rgb(120, 160, 90));
        let mut batch = MeshBatch::new(&mesh, Material::default());
        batch.push(Mat4::translation(Vec3::new(-0.5, 0.0, 0.0)));
        batch.push(Mat4::translation(Vec3::new(0.5, 0.0, 0.0)));
        let view_projection = camera.view_projection(frame.width() as f32 / frame.height() as f32);

        renderer.begin(&frame);
        renderer.draw_mesh_batch(&mut frame, &batch, view_projection, None);

        assert_eq!(renderer.stats().instances_submitted, 2);
        assert!(renderer.stats().pixels_drawn > 0);
    }

    #[test]
    fn point_light_brightens_nearby_geometry() {
        let mut unlit = Frame::new(64, 48);
        unlit.clear(Color::BLACK);
        let mut lit = Frame::new(64, 48);
        lit.clear(Color::BLACK);
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mesh = Mesh::cube(1.0, Color::rgb(80, 80, 80));
        let aspect = unlit.width() as f32 / unlit.height() as f32;
        let vp = camera.view_projection(aspect);
        let mut renderer = Renderer3D::new(unlit.width(), unlit.height());

        renderer.begin(&unlit);
        renderer.draw_mesh_material(
            &mut unlit,
            &mesh,
            Mat4::IDENTITY,
            vp,
            &Material {
                ambient: 0.05,
                light: super::DirectionalLight {
                    intensity: 0.0,
                    ..Default::default()
                },
                ..Material::default()
            },
        );
        renderer.begin(&lit);
        renderer.draw_mesh_material(
            &mut lit,
            &mesh,
            Mat4::IDENTITY,
            vp,
            &Material {
                ambient: 0.05,
                light: super::DirectionalLight {
                    intensity: 0.0,
                    ..Default::default()
                },
                point_light: Some(PointLight {
                    position: Vec3::new(0.0, 0.0, 2.0),
                    color: Color::WHITE,
                    intensity: 2.0,
                    radius: 5.0,
                }),
                ..Material::default()
            },
        );

        let unlit_sum: u64 = unlit.pixels().iter().map(|p| (*p & 0xff) as u64).sum();
        let lit_sum: u64 = lit.pixels().iter().map(|p| (*p & 0xff) as u64).sum();
        assert!(lit_sum > unlit_sum);
    }

    #[test]
    fn spotlight_has_smooth_radial_and_angular_falloff() {
        let light = SpotLight {
            position: Vec3::ZERO,
            direction: Vec3::new(0.0, 0.0, -1.0),
            color: Color::WHITE,
            intensity: 2.0,
            radius: 10.0,
            inner_angle: 10.0_f32.to_radians(),
            outer_angle: 25.0_f32.to_radians(),
        };

        let center = light.attenuation_at(Vec3::new(0.0, 0.0, -4.0));
        let feather = light.attenuation_at(Vec3::new(1.4, 0.0, -4.0));
        let outside = light.attenuation_at(Vec3::new(4.0, 0.0, -4.0));
        let beyond_radius = light.attenuation_at(Vec3::new(0.0, 0.0, -11.0));

        assert!(center > feather && feather > 0.0);
        assert_eq!(outside, 0.0);
        assert_eq!(beyond_radius, 0.0);
        assert!((light.influence_at(Vec3::new(0.0, 0.0, -4.0)) - center * 2.0).abs() < 0.0001);
    }

    #[test]
    fn spotlight_supports_hard_cones_and_rejects_zero_direction() {
        let hard = SpotLight {
            position: Vec3::ZERO,
            direction: Vec3::new(0.0, 0.0, -1.0),
            color: Color::WHITE,
            intensity: 1.0,
            radius: 10.0,
            inner_angle: 20.0_f32.to_radians(),
            outer_angle: 20.0_f32.to_radians(),
        };
        assert!(hard.cone_attenuation_at(Vec3::new(0.0, 0.0, -2.0)) > 0.99);
        assert_eq!(hard.cone_attenuation_at(Vec3::new(2.0, 0.0, -2.0)), 0.0);

        let invalid = SpotLight {
            direction: Vec3::ZERO,
            ..hard
        };
        assert_eq!(invalid.cone_attenuation_at(Vec3::new(0.0, 0.0, -2.0)), 0.0);
        assert_eq!(invalid.cone_attenuation_at(Vec3::ZERO), 0.0);
    }

    #[test]
    fn renderer_spotlight_illuminates_inside_cone_but_not_outside() {
        let mut frame = Frame::new(96, 64);
        frame.clear(Color::BLACK);
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 5.0),
            ..Camera3D::default()
        };
        let aspect = frame.width() as f32 / frame.height() as f32;
        let view_projection = camera.view_projection(aspect);
        let material = Material {
            ambient: 0.0,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            ..Material::default()
        };
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_spot_lights(&[SpotLight {
            position: Vec3::new(0.0, 0.0, 4.0),
            direction: Vec3::new(0.0, 0.0, -1.0),
            color: Color::WHITE,
            intensity: 2.0,
            radius: 8.0,
            inner_angle: 8.0_f32.to_radians(),
            outer_angle: 14.0_f32.to_radians(),
        }]);

        renderer.begin_view(&frame, camera.pos);
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(1.0, Color::rgb(80, 80, 80)),
            Mat4::IDENTITY,
            view_projection,
            &material,
        );
        renderer.draw_mesh_material(
            &mut frame,
            &Mesh::cube(0.7, Color::rgb(80, 80, 80)),
            Mat4::translation(Vec3::new(2.0, 0.0, 0.0)),
            view_projection,
            &material,
        );

        let center = frame.pixels()[frame.height() / 2 * frame.width() + frame.width() / 2] & 0xff;
        let outside = frame.pixels()[frame.height() / 2 * frame.width() + 70] & 0xff;
        assert!(center > 40, "spotlight center should be visibly lit");
        assert_eq!(outside, 0, "surface outside the cone should remain dark");

        renderer.clear_spot_lights();
        assert!(renderer.spot_lights().is_empty());
    }

    #[test]
    fn additional_point_lights_stack_on_materials() {
        let mut single = Frame::new(64, 48);
        single.clear(Color::BLACK);
        let mut stacked = Frame::new(64, 48);
        stacked.clear(Color::BLACK);
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mesh = Mesh::cube(1.0, Color::rgb(70, 70, 70));
        let aspect = single.width() as f32 / single.height() as f32;
        let vp = camera.view_projection(aspect);
        let mut renderer = Renderer3D::new(single.width(), single.height());
        let key = PointLight {
            position: Vec3::new(0.0, 0.0, 2.0),
            color: Color::WHITE,
            intensity: 1.2,
            radius: 5.0,
        };
        let fills = [
            PointLight {
                position: Vec3::new(-1.5, 0.0, 2.0),
                color: Color::rgb(255, 150, 90),
                intensity: 1.2,
                radius: 4.0,
            },
            PointLight {
                position: Vec3::new(1.5, 0.0, 2.0),
                color: Color::rgb(120, 180, 255),
                intensity: 1.0,
                radius: 4.0,
            },
        ];
        let base = Material {
            ambient: 0.05,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            point_light: Some(key),
            ..Material::default()
        };

        renderer.begin(&single);
        renderer.draw_mesh_material(&mut single, &mesh, Mat4::IDENTITY, vp, &base);
        renderer.begin(&stacked);
        renderer.draw_mesh_material(
            &mut stacked,
            &mesh,
            Mat4::IDENTITY,
            vp,
            &Material {
                point_lights: &fills,
                ..base
            },
        );

        let single_sum: u64 = single.pixels().iter().map(|p| (*p & 0xff) as u64).sum();
        let stacked_sum: u64 = stacked.pixels().iter().map(|p| (*p & 0xff) as u64).sum();
        assert!(stacked_sum > single_sum);
    }

    #[test]
    fn point_light_attenuation_eases_to_radius_without_a_hard_edge() {
        let light = PointLight {
            position: Vec3::ZERO,
            color: Color::WHITE,
            intensity: 2.0,
            radius: 10.0,
        };

        assert!((light.attenuation_at(Vec3::ZERO) - 1.0).abs() < 0.0001);
        assert!((light.attenuation_at(Vec3::new(5.0, 0.0, 0.0)) - 0.5).abs() < 0.0001);
        assert_eq!(light.attenuation_at(Vec3::new(10.0, 0.0, 0.0)), 0.0);
        assert_eq!(light.attenuation_at(Vec3::new(12.0, 0.0, 0.0)), 0.0);

        let near_edge = light.attenuation_at(Vec3::new(9.9, 0.0, 0.0));
        let edge_step = near_edge - light.attenuation_at(Vec3::new(10.0, 0.0, 0.0));
        let middle_step = light.attenuation_at(Vec3::new(5.0, 0.0, 0.0))
            - light.attenuation_at(Vec3::new(5.1, 0.0, 0.0));
        assert!(
            edge_step < middle_step,
            "attenuation should flatten at its radius"
        );
        assert!((light.influence_at(Vec3::new(5.0, 0.0, 0.0)) - 1.0).abs() < 0.0001);
    }

    #[test]
    fn point_light_with_invalid_radius_or_intensity_has_no_influence() {
        let light = PointLight {
            position: Vec3::ZERO,
            color: Color::WHITE,
            intensity: -1.0,
            radius: 0.0,
        };

        assert_eq!(light.attenuation_at(Vec3::ZERO), 0.0);
        assert_eq!(light.influence_at(Vec3::ZERO), 0.0);
    }

    #[test]
    fn view_pass_enables_surface_specular_highlights() {
        let mut matte = Frame::new(64, 48);
        matte.clear(Color::BLACK);
        let mut polished = Frame::new(64, 48);
        polished.clear(Color::BLACK);
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mesh = Mesh::cube(1.0, Color::rgb(70, 70, 70));
        let vp = camera.view_projection(matte.width() as f32 / matte.height() as f32);
        let mut renderer = Renderer3D::new(matte.width(), matte.height());
        let base = Material {
            ambient: 0.05,
            light: super::DirectionalLight {
                direction: Vec3::new(0.0, 0.0, -1.0),
                intensity: 0.8,
                ..Default::default()
            },
            ..Material::default()
        };

        renderer.begin_view(&matte, camera.pos);
        renderer.draw_mesh_material(&mut matte, &mesh, Mat4::IDENTITY, vp, &base);
        renderer.begin_view(&polished, camera.pos);
        renderer.draw_mesh_material(
            &mut polished,
            &mesh,
            Mat4::IDENTITY,
            vp,
            &Material {
                specular: 0.8,
                roughness: 0.25,
                ..base
            },
        );

        let matte_sum: u64 = matte.pixels().iter().map(|p| (*p & 0xff) as u64).sum();
        let polished_sum: u64 = polished.pixels().iter().map(|p| (*p & 0xff) as u64).sum();
        assert!(polished_sum > matte_sum);
    }

    #[test]
    fn hemisphere_light_tints_ambient_fill() {
        let mut neutral = Frame::new(64, 48);
        neutral.clear(Color::BLACK);
        let mut tinted = Frame::new(64, 48);
        tinted.clear(Color::BLACK);
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mesh = Mesh::cube(1.0, Color::WHITE);
        let vp = camera.view_projection(neutral.width() as f32 / neutral.height() as f32);
        let mut renderer = Renderer3D::new(neutral.width(), neutral.height());
        let base = Material {
            ambient: 1.0,
            light: super::DirectionalLight {
                intensity: 0.0,
                ..Default::default()
            },
            ..Material::default()
        };

        renderer.begin(&neutral);
        renderer.draw_mesh_material(&mut neutral, &mesh, Mat4::IDENTITY, vp, &base);
        renderer.begin(&tinted);
        renderer.draw_mesh_material(
            &mut tinted,
            &mesh,
            Mat4::IDENTITY,
            vp,
            &Material {
                ambient_light: Some(HemisphereLight {
                    sky_color: Color::rgb(80, 120, 255),
                    ground_color: Color::rgb(255, 80, 40),
                    intensity: 1.0,
                }),
                ..base
            },
        );

        assert_ne!(neutral.pixels(), tinted.pixels());
    }

    #[test]
    fn ambient_occlusion_darkens_recessed_surface_without_touching_background() {
        let mut frame = Frame::new(7, 7);
        frame.clear(Color::WHITE);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.begin(&frame);
        renderer.surface.write(3, 3, 2.0, Vec3::Z);
        renderer.surface.write(2, 3, 1.5, Vec3::X);
        let background_before = frame.pixels()[0];

        let shaded = renderer.apply_ambient_occlusion(
            &mut frame,
            AmbientOcclusion {
                radius_pixels: 2,
                radius: 1.0,
                bias: 0.01,
                intensity: 1.0,
                fade_start: 10.0,
                fade_end: 20.0,
            },
        );

        assert_eq!(shaded, 1);
        assert!(frame.pixels()[3 * 7 + 3] < Color::WHITE.argb());
        assert_eq!(frame.pixels()[0], background_before);
    }

    #[test]
    fn ambient_occlusion_can_be_disabled_without_changing_frame() {
        let mut frame = Frame::new(4, 4);
        frame.clear(Color::rgb(120, 130, 140));
        let before = frame.pixels().to_vec();
        let renderer = Renderer3D::new(frame.width(), frame.height());

        assert_eq!(
            renderer.apply_ambient_occlusion(
                &mut frame,
                AmbientOcclusion {
                    intensity: 0.0,
                    ..AmbientOcclusion::default()
                },
            ),
            0
        );
        assert_eq!(frame.pixels(), before.as_slice());
    }

    #[test]
    fn surface_capture_can_be_skipped_when_no_screen_space_pass_uses_it() {
        let mut frame = Frame::new(4, 4);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_options(RenderOptions {
            capture_surface: false,
            ..RenderOptions::default()
        });

        renderer.begin(&frame);

        assert!(renderer.surface.view_depth.is_empty());
        assert!(renderer.surface.normals.is_empty());
        assert_eq!(
            renderer.apply_ambient_occlusion(&mut frame, AmbientOcclusion::default()),
            0
        );
    }

    #[test]
    fn ambient_occlusion_ignores_depth_changes_on_continuous_surface() {
        let mut frame = Frame::new(7, 7);
        frame.clear(Color::WHITE);
        let before = frame.pixels().to_vec();
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.begin(&frame);
        renderer.surface.write(3, 3, 2.0, Vec3::Z);
        renderer.surface.write(2, 3, 1.5, Vec3::Z);

        let shaded = renderer.apply_ambient_occlusion(
            &mut frame,
            AmbientOcclusion {
                intensity: 1.0,
                fade_start: 10.0,
                fade_end: 20.0,
                ..AmbientOcclusion::default()
            },
        );

        assert_eq!(shaded, 0);
        assert_eq!(frame.pixels(), before.as_slice());
    }

    #[test]
    fn ambient_occlusion_does_not_crush_already_dark_pixels() {
        let mut frame = Frame::new(7, 7);
        frame.clear(Color::rgb(10, 10, 10));
        let before = frame.pixels().to_vec();
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.begin(&frame);
        renderer.surface.write(3, 3, 2.0, Vec3::Z);
        renderer.surface.write(2, 3, 1.5, Vec3::X);

        let shaded = renderer.apply_ambient_occlusion(
            &mut frame,
            AmbientOcclusion {
                intensity: 1.0,
                fade_start: 10.0,
                fade_end: 20.0,
                ..AmbientOcclusion::default()
            },
        );

        assert_eq!(shaded, 0);
        assert_eq!(frame.pixels(), before.as_slice());
    }

    #[test]
    fn renderer_draws_scene_instances() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let mesh = Mesh::cube(1.0, Color::rgb(160, 160, 220));
        let mut scene = Scene3D::new();
        scene.add(MeshInstance::new(
            &mesh,
            Transform3D::from_position(Vec3::ZERO),
            Material::default(),
        ));
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_scene(&mut frame, &scene, camera.view_projection(aspect));

        assert!(renderer.stats().triangles_submitted > 0);
        assert!(renderer.stats().pixels_drawn > 0);
    }

    #[test]
    fn renderer_reports_culled_degenerate_triangles() {
        let mut frame = Frame::new(64, 48);
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_options(RenderOptions {
            backface_culling: true,
            perspective_correct: true,
            frustum_culling: true,
            depth_clipping: true,
            capture_surface: true,
        });
        let mesh = Mesh::new(
            vec![
                Vertex::new(Vec3::ZERO, Color::WHITE),
                Vertex::new(Vec3::ZERO, Color::WHITE),
                Vertex::new(Vec3::ZERO, Color::WHITE),
            ],
            vec![0, 1, 2],
        );
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };

        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_mesh(
            &mut frame,
            &mesh,
            Mat4::IDENTITY,
            camera.view_projection(aspect),
        );

        assert!(renderer.options().backface_culling);
        assert_eq!(renderer.stats().triangles_submitted, 1);
        assert_eq!(renderer.stats().triangles_culled, 1);
    }

    #[test]
    fn renderer_culls_scene_instances_outside_frustum() {
        let mut frame = Frame::new(64, 48);
        let mesh = Mesh::cube(1.0, Color::WHITE);
        let mut scene = Scene3D::new();
        scene.add(MeshInstance::new(
            &mesh,
            Transform3D::from_position(Vec3::new(500.0, 0.0, 0.0)),
            Material::default(),
        ));
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mut renderer = Renderer3D::new(frame.width(), frame.height());

        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_scene(&mut frame, &scene, camera.view_projection(aspect));

        assert_eq!(renderer.stats().instances_submitted, 1);
        assert_eq!(renderer.stats().instances_culled, 1);
        assert_eq!(renderer.stats().triangles_submitted, 0);
    }

    #[test]
    fn renderer_culls_direct_mesh_draws_outside_frustum() {
        let mut frame = Frame::new(64, 48);
        let mesh = Mesh::cube(1.0, Color::WHITE);
        let camera = Camera3D {
            pos: Vec3::new(0.0, 0.0, 4.0),
            ..Camera3D::default()
        };
        let mut renderer = Renderer3D::new(frame.width(), frame.height());

        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_mesh_material_culled(
            &mut frame,
            &mesh,
            Mat4::translation(Vec3::new(500.0, 0.0, 0.0)),
            camera.view_projection(aspect),
            &Material::default(),
        );

        assert_eq!(renderer.stats().instances_submitted, 1);
        assert_eq!(renderer.stats().instances_culled, 1);
        assert_eq!(renderer.stats().triangles_submitted, 0);
    }

    #[test]
    fn renderer_clips_triangle_crossing_near_plane() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let mesh = Mesh::new(
            vec![
                Vertex::new(Vec3::new(-0.8, -0.6, -0.2), Color::WHITE),
                Vertex::new(Vec3::new(0.8, -0.6, -0.2), Color::WHITE),
                Vertex::new(Vec3::new(0.0, 0.8, 0.03), Color::WHITE),
            ],
            vec![0, 1, 2],
        );
        let camera = Camera3D {
            pos: Vec3::ZERO,
            near: 0.1,
            ..Camera3D::default()
        };
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_lighting_enabled(false);
        renderer.set_options(RenderOptions {
            perspective_correct: false,
            ..RenderOptions::default()
        });

        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_mesh(
            &mut frame,
            &mesh,
            Mat4::IDENTITY,
            camera.view_projection(aspect),
        );

        assert_eq!(renderer.stats().triangles_submitted, 1);
        assert!(renderer.stats().triangles_clipped > 0);
        assert!(renderer.stats().pixels_drawn > 0);
    }

    #[test]
    fn renderer_clips_ordinary_side_plane_crossings_before_projection() {
        let mut frame = Frame::new(64, 48);
        frame.clear(Color::BLACK);
        let mesh = Mesh::new(
            vec![
                Vertex::new(Vec3::new(-0.4, -0.7, -4.0), Color::WHITE),
                Vertex::new(Vec3::new(12.0, -0.7, -4.0), Color::WHITE),
                Vertex::new(Vec3::new(-0.4, 0.7, -4.0), Color::WHITE),
            ],
            vec![0, 1, 2],
        );
        let camera = Camera3D::default();
        let mut renderer = Renderer3D::new(frame.width(), frame.height());
        renderer.set_lighting_enabled(false);

        renderer.begin(&frame);
        let aspect = frame.width() as f32 / frame.height() as f32;
        renderer.draw_mesh(
            &mut frame,
            &mesh,
            Mat4::IDENTITY,
            camera.view_projection(aspect),
        );

        assert_eq!(renderer.stats().triangles_submitted, 1);
        assert!(renderer.stats().triangles_clipped > 0);
        assert!(renderer.stats().pixels_drawn > 0);
        assert!(renderer.stats().pixels_drawn < frame.width() * frame.height());
    }

    #[test]
    fn frustum_clipping_bounds_every_projected_vertex_to_the_viewport() {
        let vertex = |clip| super::ClipVertex {
            clip,
            uv: Vec2::new(0.0, 0.0),
            normal: Vec3::Y,
            world_pos: Vec3::ZERO,
            color: Color::WHITE,
        };
        assert_ne!(super::clip_code(vertex([2.0, 0.0, 0.0, 0.5])), 0);
        assert_eq!(super::clip_code(vertex([0.5, 0.0, 0.0, 0.5])), 0);
        let (polygon, polygon_len) = super::clip_frustum_triangle(
            vertex([-4.0, 0.0, 0.0, 1.0]),
            vertex([0.0, 4.0, 0.0, 1.0]),
            vertex([0.0, 0.0, 0.0, 1.0]),
        );

        assert!(polygon_len >= 3);
        assert!(polygon[..polygon_len].iter().copied().all(|point| {
            super::triangle_inside_frustum(point, point, point)
                && super::project_vertex(point, 64, 48).is_some_and(|projected| {
                    (-0.001..=64.001).contains(&projected.x)
                        && (-0.001..=48.001).contains(&projected.y)
                })
        }));
    }
}
