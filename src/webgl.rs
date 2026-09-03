//! Emscripten OpenGL ES 3 / WebGL 2 renderer for backend-neutral scene packets.
//!
//! SDL GPU deliberately has no WebGL translation layer. This backend keeps
//! browser games on Lantern's authored mesh/material path instead of forcing
//! them through the low-resolution CPU framebuffer. Static scene batches are
//! instanced, immutable meshes and textures are revision cached, and the CPU
//! overlay is composited only after the 3D pass.

use std::collections::HashMap;

use glow::HasContext;

use crate::{
    Color, Frame, FrameCapture, GraphicsMaterial, GraphicsResources, Mat4, MaterialHandle,
    MeshHandle, ResourceRevision, ScenePacket, TextureAsset, TextureHandle, ToneMapper,
};

const MAX_POINT_LIGHTS: usize = 8;
const STATIC_VERTEX_FLOATS: usize = 12;
const INSTANCE_FLOATS: usize = 18;
const INSTANCE_STRIDE_BYTES: usize = INSTANCE_FLOATS * std::mem::size_of::<f32>();
const INSTANCE_BUFFER_FRAMES: usize = 3;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct MeshCacheKey {
    handle: MeshHandle,
    revision: ResourceRevision,
}

struct CachedMesh {
    vao: glow::NativeVertexArray,
    _vertex_buffer: glow::NativeBuffer,
    _index_buffer: glow::NativeBuffer,
    index_count: i32,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct TextureCacheKey {
    handle: TextureHandle,
    revision: ResourceRevision,
}

struct SceneUniforms {
    view_projection: Option<glow::UniformLocation>,
    view_position: Option<glow::UniformLocation>,
    material_uv_scale: Option<glow::UniformLocation>,
    albedo_factor: Option<glow::UniformLocation>,
    emissive_factor: Option<glow::UniformLocation>,
    material_params: Option<glow::UniformLocation>,
    normal_scale: Option<glow::UniformLocation>,
    occlusion_strength: Option<glow::UniformLocation>,
    has_albedo: Option<glow::UniformLocation>,
    has_normal: Option<glow::UniformLocation>,
    has_orm: Option<glow::UniformLocation>,
    has_emissive: Option<glow::UniformLocation>,
    directional_direction: Option<glow::UniformLocation>,
    directional_color: Option<glow::UniformLocation>,
    ambient_sky: Option<glow::UniformLocation>,
    ambient_ground: Option<glow::UniformLocation>,
    ambient_intensity: Option<glow::UniformLocation>,
    point_count: Option<glow::UniformLocation>,
    point_geometry: Option<glow::UniformLocation>,
    point_radiance: Option<glow::UniformLocation>,
    fog_color: Option<glow::UniformLocation>,
    fog_range: Option<glow::UniformLocation>,
    exposure: Option<glow::UniformLocation>,
    tone_mapper: Option<glow::UniformLocation>,
    vignette: Option<glow::UniformLocation>,
    grain: Option<glow::UniformLocation>,
    viewport: Option<glow::UniformLocation>,
    low_power: Option<glow::UniformLocation>,
    shadow_view_projection: Option<glow::UniformLocation>,
    shadow_parameters: Option<glow::UniformLocation>,
    has_shadow: Option<glow::UniformLocation>,
}

struct ShadowUniforms {
    light_view_projection: Option<glow::UniformLocation>,
}

struct ShadowTarget {
    framebuffer: glow::NativeFramebuffer,
    depth_texture: glow::NativeTexture,
    resolution: i32,
}

struct SkyUniforms {
    clear_color: Option<glow::UniformLocation>,
    viewport: Option<glow::UniformLocation>,
}

impl SkyUniforms {
    fn new(gl: &glow::Context, program: glow::NativeProgram) -> Self {
        unsafe {
            Self {
                clear_color: gl.get_uniform_location(program, "u_clear_color"),
                viewport: gl.get_uniform_location(program, "u_viewport"),
            }
        }
    }
}

impl SceneUniforms {
    unsafe fn new(gl: &glow::Context, program: glow::NativeProgram) -> Self {
        let location = |name| unsafe { gl.get_uniform_location(program, name) };
        Self {
            view_projection: location("u_view_projection"),
            view_position: location("u_view_position"),
            material_uv_scale: location("u_material_uv_scale"),
            albedo_factor: location("u_albedo_factor"),
            emissive_factor: location("u_emissive_factor"),
            material_params: location("u_material_params"),
            normal_scale: location("u_normal_scale"),
            occlusion_strength: location("u_occlusion_strength"),
            has_albedo: location("u_has_albedo"),
            has_normal: location("u_has_normal"),
            has_orm: location("u_has_orm"),
            has_emissive: location("u_has_emissive"),
            directional_direction: location("u_directional_direction"),
            directional_color: location("u_directional_color"),
            ambient_sky: location("u_ambient_sky"),
            ambient_ground: location("u_ambient_ground"),
            ambient_intensity: location("u_ambient_intensity"),
            point_count: location("u_point_count"),
            point_geometry: location("u_point_geometry[0]"),
            point_radiance: location("u_point_radiance[0]"),
            fog_color: location("u_fog_color"),
            fog_range: location("u_fog_range"),
            exposure: location("u_exposure"),
            tone_mapper: location("u_tone_mapper"),
            vignette: location("u_vignette"),
            grain: location("u_grain"),
            viewport: location("u_viewport"),
            low_power: location("u_low_power"),
            shadow_view_projection: location("u_shadow_view_projection"),
            shadow_parameters: location("u_shadow_parameters"),
            has_shadow: location("u_has_shadow"),
        }
    }
}

pub(crate) struct WebGlContext {
    gl: glow::Context,
    scene_program: glow::NativeProgram,
    scene_uniforms: SceneUniforms,
    shadow_program: glow::NativeProgram,
    shadow_uniforms: ShadowUniforms,
    shadow_target: Option<ShadowTarget>,
    sky_program: glow::NativeProgram,
    sky_uniforms: SkyUniforms,
    overlay_program: glow::NativeProgram,
    fullscreen_vao: glow::NativeVertexArray,
    instance_buffer: glow::NativeBuffer,
    mesh_cache: HashMap<MeshCacheKey, CachedMesh>,
    texture_cache: HashMap<TextureCacheKey, glow::NativeTexture>,
    white_texture: glow::NativeTexture,
    flat_normal_texture: glow::NativeTexture,
    neutral_orm_texture: glow::NativeTexture,
    black_texture: glow::NativeTexture,
    overlay_texture: glow::NativeTexture,
    overlay_extent: (i32, i32),
    texture_anisotropy: f32,
    low_power_adapter: bool,
    instance_bytes: Vec<u8>,
    instance_slot_capacity: usize,
    next_instance_slot: usize,
}

impl WebGlContext {
    pub(crate) fn new(
        sdl: &crate::sdl::SdlApp,
        requested_texture_anisotropy: f32,
    ) -> Result<Self, String> {
        let gl =
            unsafe { glow::Context::from_loader_function(|name| sdl.webgl_proc_address(name)) };
        unsafe {
            let version = gl.get_parameter_string(glow::VERSION);
            if !version.contains("WebGL 2") && !version.contains("OpenGL ES 3") {
                return Err(format!(
                    "Lantern requires WebGL 2 / OpenGL ES 3, received {version}"
                ));
            }
            // WebGL exposes anisotropic filtering as an extension. It has a
            // disproportionate impact on long, grazing-angle terrain views.
            const MAX_TEXTURE_MAX_ANISOTROPY_EXT: u32 = 0x84ff;
            let supports_anisotropy = gl.supported_extensions().iter().any(|extension| {
                extension == "EXT_texture_filter_anisotropic"
                    || extension == "WEBKIT_EXT_texture_filter_anisotropic"
                    || extension == "MOZ_EXT_texture_filter_anisotropic"
            });
            let maximum_anisotropy = if supports_anisotropy {
                gl.get_parameter_f32(MAX_TEXTURE_MAX_ANISOTROPY_EXT)
                    .max(1.0)
            } else {
                1.0
            };
            let texture_anisotropy = requested_texture_anisotropy
                .clamp(1.0, maximum_anisotropy)
                .max(1.0);
            let scene_program = compile_program(&gl, SCENE_VERTEX_SHADER, SCENE_FRAGMENT_SHADER)?;
            let scene_uniforms = SceneUniforms::new(&gl, scene_program);
            let low_power_adapter = crate::config::browser_low_power_adapter();
            gl.use_program(Some(scene_program));
            for (name, unit) in [
                ("u_albedo_texture", 0),
                ("u_normal_texture", 1),
                ("u_orm_texture", 2),
                ("u_emissive_texture", 3),
                ("u_shadow_map", 4),
            ] {
                let location = gl.get_uniform_location(scene_program, name);
                gl.uniform_1_i32(location.as_ref(), unit);
            }
            gl.uniform_1_i32(
                scene_uniforms.low_power.as_ref(),
                i32::from(low_power_adapter),
            );

            let shadow_program =
                compile_program(&gl, SHADOW_VERTEX_SHADER, SHADOW_FRAGMENT_SHADER)?;
            let shadow_uniforms = ShadowUniforms {
                light_view_projection: gl
                    .get_uniform_location(shadow_program, "u_light_view_projection"),
            };

            let sky_program = compile_program(&gl, FULLSCREEN_VERTEX_SHADER, SKY_FRAGMENT_SHADER)?;
            let sky_uniforms = SkyUniforms::new(&gl, sky_program);
            let overlay_program =
                compile_program(&gl, FULLSCREEN_VERTEX_SHADER, OVERLAY_FRAGMENT_SHADER)?;
            gl.use_program(Some(overlay_program));
            let overlay_sampler = gl.get_uniform_location(overlay_program, "u_overlay");
            gl.uniform_1_i32(overlay_sampler.as_ref(), 0);

            let fullscreen_vao = gl.create_vertex_array()?;
            let instance_buffer = gl.create_buffer()?;
            let white_texture = solid_texture(&gl, [255, 255, 255, 255])?;
            let flat_normal_texture = solid_texture(&gl, [128, 128, 255, 255])?;
            let neutral_orm_texture = solid_texture(&gl, [255, 255, 0, 255])?;
            let black_texture = solid_texture(&gl, [0, 0, 0, 255])?;
            let overlay_texture = solid_texture(&gl, [0, 0, 0, 0])?;

            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::BACK);
            gl.front_face(glow::CCW);

            Ok(Self {
                gl,
                scene_program,
                scene_uniforms,
                shadow_program,
                shadow_uniforms,
                shadow_target: None,
                sky_program,
                sky_uniforms,
                overlay_program,
                fullscreen_vao,
                instance_buffer,
                mesh_cache: HashMap::new(),
                texture_cache: HashMap::new(),
                white_texture,
                flat_normal_texture,
                neutral_orm_texture,
                black_texture,
                overlay_texture,
                overlay_extent: (1, 1),
                texture_anisotropy,
                low_power_adapter,
                instance_bytes: Vec::with_capacity(INSTANCE_FLOATS * 4 * 256),
                instance_slot_capacity: 0,
                next_instance_slot: 0,
            })
        }
    }

    pub(crate) fn present_scene_with_overlay_capture(
        &mut self,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        overlay: &Frame,
        width: u32,
        height: u32,
        overlay_changed: bool,
        capture: bool,
    ) -> Result<Option<FrameCapture>, String> {
        packet
            .validate(resources)
            .map_err(|error| error.to_string())?;
        if !packet.model_draws().is_empty() {
            return Err(
                "WebGL 2 currently accepts static SceneDraw packets; animated model draws require a preposed mesh"
                    .to_string(),
            );
        }
        let width = i32::try_from(width).map_err(|_| "WebGL width exceeds i32".to_string())?;
        let height = i32::try_from(height).map_err(|_| "WebGL height exceeds i32".to_string())?;
        if width <= 0 || height <= 0 {
            return Ok(None);
        }

        unsafe {
            self.gl.viewport(0, 0, width, height);
            self.draw_sky(packet, width, height);
            self.draw_scene(packet, resources, width, height)?;
            self.draw_overlay(overlay, overlay_changed)?;
        }

        let captured = if capture {
            Some(unsafe { self.capture(width, height)? })
        } else {
            None
        };
        Ok(captured)
    }

    pub(crate) fn present_frame_capture(
        &mut self,
        frame: &Frame,
        width: u32,
        height: u32,
        capture: bool,
    ) -> Result<Option<FrameCapture>, String> {
        let width = i32::try_from(width).map_err(|_| "WebGL width exceeds i32".to_string())?;
        let height = i32::try_from(height).map_err(|_| "WebGL height exceeds i32".to_string())?;
        if width <= 0 || height <= 0 {
            return Ok(None);
        }
        unsafe {
            self.gl.viewport(0, 0, width, height);
            self.gl.clear_color(0.0, 0.0, 0.0, 1.0);
            self.gl
                .clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            self.draw_overlay(frame, true)?;
        }
        if capture {
            Ok(Some(unsafe { self.capture(width, height)? }))
        } else {
            Ok(None)
        }
    }

    unsafe fn draw_sky(&self, packet: &ScenePacket, width: i32, height: i32) {
        let clear = color_f32(packet.environment().clear_color);
        unsafe {
            self.gl.disable(glow::DEPTH_TEST);
            self.gl.disable(glow::CULL_FACE);
            self.gl.disable(glow::BLEND);
            self.gl.clear_color(clear[0], clear[1], clear[2], 1.0);
            self.gl
                .clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            self.gl.use_program(Some(self.sky_program));
            self.gl.bind_vertex_array(Some(self.fullscreen_vao));
            self.gl
                .uniform_3_f32_slice(self.sky_uniforms.clear_color.as_ref(), &clear);
            self.gl.uniform_2_f32(
                self.sky_uniforms.viewport.as_ref(),
                width as f32,
                height as f32,
            );
            self.gl.draw_arrays(glow::TRIANGLES, 0, 3);
            self.gl.clear(glow::DEPTH_BUFFER_BIT);
        }
    }

    unsafe fn draw_scene(
        &mut self,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        let draws = packet.draws();
        self.instance_bytes.clear();
        self.instance_bytes
            .reserve(draws.len().saturating_mul(INSTANCE_STRIDE_BYTES));
        for draw in draws {
            push_matrix_bytes(&mut self.instance_bytes, draw.transform);
            push_f32(&mut self.instance_bytes, draw.uv_scale.x);
            push_f32(&mut self.instance_bytes, draw.uv_scale.y);
        }
        let instance_stream_base = if draws.is_empty() {
            0
        } else {
            unsafe { self.upload_instance_stream()? }
        };

        let shadow_rendered = if self.low_power_adapter {
            false
        } else {
            unsafe { self.draw_shadow_map(packet, resources, instance_stream_base)? }
        };

        let gl = &self.gl;
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, width, height);
            gl.enable(glow::DEPTH_TEST);
            gl.enable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.depth_mask(true);
            gl.use_program(Some(self.scene_program));
            let vp = matrix_columns(packet.view_projection());
            gl.uniform_matrix_4_f32_slice(self.scene_uniforms.view_projection.as_ref(), false, &vp);
            let view = packet.view_position().unwrap_or_default();
            gl.uniform_3_f32(
                self.scene_uniforms.view_position.as_ref(),
                view.x,
                view.y,
                view.z,
            );
            gl.uniform_2_f32(
                self.scene_uniforms.viewport.as_ref(),
                width as f32,
                height as f32,
            );
            self.apply_environment(packet, shadow_rendered);
        }

        let mut start = 0;
        while start < draws.len() {
            let first = draws[start];
            let mut end = start + 1;
            while end < draws.len()
                && draws[end].mesh == first.mesh
                && draws[end].mesh_revision == first.mesh_revision
                && draws[end].material == first.material
                && draws[end].material_revision == first.material_revision
            {
                end += 1;
            }

            let mesh_key = MeshCacheKey {
                handle: first.mesh,
                revision: first.mesh_revision,
            };
            self.ensure_mesh(mesh_key, resources)?;
            let (vao, index_count) = {
                let cached = self
                    .mesh_cache
                    .get(&mesh_key)
                    .ok_or_else(|| "WebGL mesh cache insertion failed".to_string())?;
                (cached.vao, cached.index_count)
            };
            let material = resources.material(first.material).ok_or_else(|| {
                format!("WebGL scene references missing material {}", first.material)
            })?;
            unsafe { self.apply_material(material, first.material, resources)? };

            unsafe {
                self.gl.bind_vertex_array(Some(vao));
                self.gl
                    .bind_buffer(glow::ARRAY_BUFFER, Some(self.instance_buffer));
                let run_offset = start
                    .checked_mul(INSTANCE_STRIDE_BYTES)
                    .and_then(|offset| instance_stream_base.checked_add(offset))
                    .ok_or_else(|| "WebGL instance stream offset overflowed".to_string())?;
                self.configure_instance_attributes(run_offset)?;
                self.gl.draw_elements_instanced(
                    glow::TRIANGLES,
                    index_count,
                    glow::UNSIGNED_INT,
                    0,
                    i32::try_from(end - start)
                        .map_err(|_| "WebGL instance count exceeds i32".to_string())?,
                );
            }
            start = end;
        }
        unsafe {
            self.gl.bind_vertex_array(None);
            self.gl.depth_mask(true);
            self.gl.disable(glow::BLEND);
        }
        Ok(())
    }

    unsafe fn draw_shadow_map(
        &mut self,
        packet: &ScenePacket,
        resources: &GraphicsResources,
        instance_stream_base: usize,
    ) -> Result<bool, String> {
        let Some(shadow) = packet.shadow() else {
            return Ok(false);
        };
        let requested_resolution = i32::try_from(shadow.settings.resolution)
            .map_err(|_| "WebGL shadow resolution exceeds i32".to_string())?;
        self.ensure_shadow_target(requested_resolution)?;
        let target = self
            .shadow_target
            .as_ref()
            .ok_or_else(|| "WebGL shadow target allocation failed".to_string())?;
        let framebuffer = target.framebuffer;
        let resolution = target.resolution;
        let draws = packet.draws();

        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            self.gl.viewport(0, 0, resolution, resolution);
            self.gl.enable(glow::DEPTH_TEST);
            self.gl.depth_func(glow::LEQUAL);
            self.gl.depth_mask(true);
            self.gl.enable(glow::CULL_FACE);
            self.gl.cull_face(glow::FRONT);
            self.gl.disable(glow::BLEND);
            self.gl.clear_depth_f32(1.0);
            self.gl.clear(glow::DEPTH_BUFFER_BIT);
            self.gl.use_program(Some(self.shadow_program));
            let light_view_projection = matrix_columns(shadow.light_view_projection);
            self.gl.uniform_matrix_4_f32_slice(
                self.shadow_uniforms.light_view_projection.as_ref(),
                false,
                &light_view_projection,
            );
        }

        let mut start = 0;
        while start < draws.len() {
            let first = draws[start];
            let mut end = start + 1;
            while end < draws.len()
                && draws[end].mesh == first.mesh
                && draws[end].mesh_revision == first.mesh_revision
                && draws[end].material == first.material
                && draws[end].material_revision == first.material_revision
            {
                end += 1;
            }

            let material = resources.material(first.material).ok_or_else(|| {
                format!(
                    "WebGL shadow pass references missing material {}",
                    first.material
                )
            })?;
            // Transparent surfaces, emissive sky cards, and the camera-local
            // dome do not belong in the sunlight occluder set. Arena foliage
            // uses authored geometry, so the remaining opaque pass needs no
            // fragment texture lookups or alpha-discard branch.
            let casts_shadow = material.opacity >= 0.999
                && material.ambient < 1.5
                && material.emissive_intensity < 1.5;
            if casts_shadow {
                let mesh_key = MeshCacheKey {
                    handle: first.mesh,
                    revision: first.mesh_revision,
                };
                self.ensure_mesh(mesh_key, resources)?;
                let (vao, index_count) = {
                    let cached = self
                        .mesh_cache
                        .get(&mesh_key)
                        .ok_or_else(|| "WebGL shadow mesh cache insertion failed".to_string())?;
                    (cached.vao, cached.index_count)
                };
                unsafe {
                    self.gl.bind_vertex_array(Some(vao));
                    self.gl
                        .bind_buffer(glow::ARRAY_BUFFER, Some(self.instance_buffer));
                    let run_offset = start
                        .checked_mul(INSTANCE_STRIDE_BYTES)
                        .and_then(|offset| instance_stream_base.checked_add(offset))
                        .ok_or_else(|| {
                            "WebGL shadow instance stream offset overflowed".to_string()
                        })?;
                    self.configure_instance_attributes(run_offset)?;
                    self.gl.draw_elements_instanced(
                        glow::TRIANGLES,
                        index_count,
                        glow::UNSIGNED_INT,
                        0,
                        i32::try_from(end - start)
                            .map_err(|_| "WebGL shadow instance count exceeds i32".to_string())?,
                    );
                }
            }
            start = end;
        }

        unsafe {
            self.gl.bind_vertex_array(None);
            self.gl.cull_face(glow::BACK);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(true)
    }

    fn ensure_shadow_target(&mut self, resolution: i32) -> Result<(), String> {
        let resolution = resolution.clamp(64, 8_192);
        if self
            .shadow_target
            .as_ref()
            .is_some_and(|target| target.resolution == resolution)
        {
            return Ok(());
        }
        unsafe {
            if let Some(previous) = self.shadow_target.take() {
                self.gl.delete_framebuffer(previous.framebuffer);
                self.gl.delete_texture(previous.depth_texture);
            }
            let framebuffer = self.gl.create_framebuffer()?;
            let depth_texture = self.gl.create_texture()?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(depth_texture));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as i32,
                resolution,
                resolution,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                None,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_COMPARE_MODE,
                glow::COMPARE_REF_TO_TEXTURE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_COMPARE_FUNC,
                glow::LEQUAL as i32,
            );
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(depth_texture),
                0,
            );
            self.gl.draw_buffers(&[glow::NONE]);
            self.gl.read_buffer(glow::NONE);
            let status = self.gl.check_framebuffer_status(glow::FRAMEBUFFER);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                self.gl.delete_framebuffer(framebuffer);
                self.gl.delete_texture(depth_texture);
                return Err(format!(
                    "WebGL shadow framebuffer is incomplete: 0x{status:04x}"
                ));
            }
            self.shadow_target = Some(ShadowTarget {
                framebuffer,
                depth_texture,
                resolution,
            });
        }
        Ok(())
    }

    unsafe fn upload_instance_stream(&mut self) -> Result<usize, String> {
        let required = self.instance_bytes.len().max(INSTANCE_STRIDE_BYTES);
        if required > self.instance_slot_capacity {
            let slot_capacity = required
                .checked_next_power_of_two()
                .ok_or_else(|| "WebGL instance stream capacity overflowed".to_string())?;
            let total_capacity = slot_capacity
                .checked_mul(INSTANCE_BUFFER_FRAMES)
                .ok_or_else(|| "WebGL instance ring capacity overflowed".to_string())?;
            let total_capacity = i32::try_from(total_capacity)
                .map_err(|_| "WebGL instance ring exceeds i32".to_string())?;
            unsafe {
                self.gl
                    .bind_buffer(glow::ARRAY_BUFFER, Some(self.instance_buffer));
                self.gl
                    .buffer_data_size(glow::ARRAY_BUFFER, total_capacity, glow::DYNAMIC_DRAW);
            }
            self.instance_slot_capacity = slot_capacity;
            self.next_instance_slot = 0;
        }

        let base = self
            .next_instance_slot
            .checked_mul(self.instance_slot_capacity)
            .ok_or_else(|| "WebGL instance ring offset overflowed".to_string())?;
        self.next_instance_slot = (self.next_instance_slot + 1) % INSTANCE_BUFFER_FRAMES;
        let offset = i32::try_from(base)
            .map_err(|_| "WebGL instance ring offset exceeds i32".to_string())?;
        unsafe {
            self.gl
                .bind_buffer(glow::ARRAY_BUFFER, Some(self.instance_buffer));
            self.gl
                .buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, offset, &self.instance_bytes);
        }
        Ok(base)
    }

    unsafe fn configure_instance_attributes(&self, base: usize) -> Result<(), String> {
        let stride = i32::try_from(INSTANCE_STRIDE_BYTES)
            .map_err(|_| "WebGL instance stride exceeds i32".to_string())?;
        for column in 0..4_u32 {
            let location = 4 + column;
            let offset = base
                .checked_add(column as usize * 16)
                .and_then(|offset| i32::try_from(offset).ok())
                .ok_or_else(|| "WebGL instance matrix offset exceeds i32".to_string())?;
            unsafe {
                self.gl.enable_vertex_attrib_array(location);
                self.gl
                    .vertex_attrib_pointer_f32(location, 4, glow::FLOAT, false, stride, offset);
                self.gl.vertex_attrib_divisor(location, 1);
            }
        }
        let uv_offset = base
            .checked_add(64)
            .and_then(|offset| i32::try_from(offset).ok())
            .ok_or_else(|| "WebGL instance UV offset exceeds i32".to_string())?;
        unsafe {
            self.gl.enable_vertex_attrib_array(8);
            self.gl
                .vertex_attrib_pointer_f32(8, 2, glow::FLOAT, false, stride, uv_offset);
            self.gl.vertex_attrib_divisor(8, 1);
        }
        Ok(())
    }

    unsafe fn apply_environment(&self, packet: &ScenePacket, shadow_rendered: bool) {
        let gl = &self.gl;
        let environment = packet.environment();
        unsafe {
            if let Some(light) = environment.directional_light {
                let color = color_f32(light.color);
                gl.uniform_3_f32(
                    self.scene_uniforms.directional_direction.as_ref(),
                    light.direction.x,
                    light.direction.y,
                    light.direction.z,
                );
                gl.uniform_4_f32(
                    self.scene_uniforms.directional_color.as_ref(),
                    color[0],
                    color[1],
                    color[2],
                    light.intensity,
                );
            } else {
                gl.uniform_4_f32(
                    self.scene_uniforms.directional_color.as_ref(),
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                );
            }
            if let Some(ambient) = environment.ambient_light {
                let sky = color_f32(ambient.sky_color);
                let ground = color_f32(ambient.ground_color);
                gl.uniform_3_f32_slice(self.scene_uniforms.ambient_sky.as_ref(), &sky);
                gl.uniform_3_f32_slice(self.scene_uniforms.ambient_ground.as_ref(), &ground);
                gl.uniform_1_f32(
                    self.scene_uniforms.ambient_intensity.as_ref(),
                    ambient.intensity,
                );
            } else {
                gl.uniform_3_f32(self.scene_uniforms.ambient_sky.as_ref(), 1.0, 1.0, 1.0);
                gl.uniform_3_f32(
                    self.scene_uniforms.ambient_ground.as_ref(),
                    0.35,
                    0.35,
                    0.35,
                );
                gl.uniform_1_f32(self.scene_uniforms.ambient_intensity.as_ref(), 0.24);
            }

            let count = if self.low_power_adapter {
                0
            } else {
                environment.point_lights.len().min(MAX_POINT_LIGHTS)
            };
            let mut geometry = [0.0_f32; MAX_POINT_LIGHTS * 4];
            let mut radiance = [0.0_f32; MAX_POINT_LIGHTS * 4];
            for (index, light) in environment.point_lights.iter().take(count).enumerate() {
                let base = index * 4;
                geometry[base..base + 4].copy_from_slice(&[
                    light.position.x,
                    light.position.y,
                    light.position.z,
                    light.radius,
                ]);
                let color = color_f32(light.color);
                radiance[base..base + 4].copy_from_slice(&[
                    color[0],
                    color[1],
                    color[2],
                    light.intensity,
                ]);
            }
            gl.uniform_1_i32(self.scene_uniforms.point_count.as_ref(), count as i32);
            gl.uniform_4_f32_slice(self.scene_uniforms.point_geometry.as_ref(), &geometry);
            gl.uniform_4_f32_slice(self.scene_uniforms.point_radiance.as_ref(), &radiance);

            if let Some(fog) = environment.fog {
                let color = color_f32(fog.color);
                gl.uniform_3_f32_slice(self.scene_uniforms.fog_color.as_ref(), &color);
                gl.uniform_2_f32(self.scene_uniforms.fog_range.as_ref(), fog.start, fog.end);
            } else {
                gl.uniform_3_f32(self.scene_uniforms.fog_color.as_ref(), 0.0, 0.0, 0.0);
                gl.uniform_2_f32(self.scene_uniforms.fog_range.as_ref(), 1.0e9, 1.0e9 + 1.0);
            }

            let post = packet.post_process().unwrap_or_default();
            gl.uniform_1_f32(
                self.scene_uniforms.exposure.as_ref(),
                2.0_f32.powf(post.exposure_ev),
            );
            gl.uniform_1_i32(
                self.scene_uniforms.tone_mapper.as_ref(),
                i32::from(post.tone_mapper == ToneMapper::Reinhard),
            );
            gl.uniform_2_f32(
                self.scene_uniforms.vignette.as_ref(),
                post.vignette_intensity,
                post.vignette_roundness,
            );
            gl.uniform_2_f32(
                self.scene_uniforms.grain.as_ref(),
                post.grain_intensity,
                post.grain_seed,
            );

            if shadow_rendered
                && let (Some(shadow), Some(target)) = (packet.shadow(), &self.shadow_target)
            {
                let light_view_projection = matrix_columns(shadow.light_view_projection);
                gl.uniform_matrix_4_f32_slice(
                    self.scene_uniforms.shadow_view_projection.as_ref(),
                    false,
                    &light_view_projection,
                );
                gl.uniform_4_f32(
                    self.scene_uniforms.shadow_parameters.as_ref(),
                    1.0 / target.resolution as f32,
                    shadow.settings.depth_bias,
                    shadow.settings.normal_bias,
                    shadow.settings.strength,
                );
                gl.uniform_1_i32(self.scene_uniforms.has_shadow.as_ref(), 1);
                gl.active_texture(glow::TEXTURE4);
                gl.bind_texture(glow::TEXTURE_2D, Some(target.depth_texture));
            } else {
                gl.uniform_1_i32(self.scene_uniforms.has_shadow.as_ref(), 0);
                gl.uniform_4_f32(
                    self.scene_uniforms.shadow_parameters.as_ref(),
                    1.0,
                    0.0,
                    0.0,
                    0.0,
                );
            }
        }
    }

    unsafe fn apply_material(
        &mut self,
        material: &GraphicsMaterial,
        _handle: MaterialHandle,
        resources: &GraphicsResources,
    ) -> Result<(), String> {
        let albedo = color_f32(material.albedo);
        let emissive = color_f32(material.emissive);
        unsafe {
            if material.opacity < 0.999 {
                self.gl.enable(glow::BLEND);
                self.gl
                    .blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                self.gl.depth_mask(false);
            } else {
                self.gl.disable(glow::BLEND);
                self.gl.depth_mask(true);
            }
            self.gl.uniform_2_f32(
                self.scene_uniforms.material_uv_scale.as_ref(),
                material.uv_scale.x,
                material.uv_scale.y,
            );
            self.gl.uniform_4_f32(
                self.scene_uniforms.albedo_factor.as_ref(),
                albedo[0],
                albedo[1],
                albedo[2],
                material.opacity,
            );
            self.gl.uniform_4_f32(
                self.scene_uniforms.emissive_factor.as_ref(),
                emissive[0],
                emissive[1],
                emissive[2],
                material.emissive_intensity,
            );
            self.gl.uniform_4_f32(
                self.scene_uniforms.material_params.as_ref(),
                material.roughness,
                material.metallic,
                material.specular,
                material.alpha_cutoff,
            );
            self.gl.uniform_1_f32(
                self.scene_uniforms.normal_scale.as_ref(),
                material.normal_scale,
            );
            self.gl.uniform_1_f32(
                self.scene_uniforms.occlusion_strength.as_ref(),
                material.occlusion_strength,
            );

            let detail_maps = !self.low_power_adapter;
            let bindings = [
                (material.texture, self.white_texture),
                (
                    detail_maps.then_some(material.normal_texture).flatten(),
                    self.flat_normal_texture,
                ),
                (
                    detail_maps.then_some(material.orm_texture).flatten(),
                    self.neutral_orm_texture,
                ),
                (
                    detail_maps.then_some(material.emissive_texture).flatten(),
                    self.black_texture,
                ),
            ];
            for (unit, (handle, fallback)) in bindings.into_iter().enumerate() {
                let texture = if let Some(handle) = handle {
                    let revision = resources.texture_revision(handle).ok_or_else(|| {
                        format!("WebGL material references missing texture {handle}")
                    })?;
                    let key = TextureCacheKey { handle, revision };
                    self.ensure_texture(key, resources)?;
                    *self
                        .texture_cache
                        .get(&key)
                        .ok_or_else(|| "WebGL texture cache insertion failed".to_string())?
                } else {
                    fallback
                };
                self.gl.active_texture(glow::TEXTURE0 + unit as u32);
                self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            }
            self.gl.uniform_1_i32(
                self.scene_uniforms.has_albedo.as_ref(),
                i32::from(material.texture.is_some()),
            );
            self.gl.uniform_1_i32(
                self.scene_uniforms.has_normal.as_ref(),
                i32::from(detail_maps && material.normal_texture.is_some()),
            );
            self.gl.uniform_1_i32(
                self.scene_uniforms.has_orm.as_ref(),
                i32::from(detail_maps && material.orm_texture.is_some()),
            );
            self.gl.uniform_1_i32(
                self.scene_uniforms.has_emissive.as_ref(),
                i32::from(detail_maps && material.emissive_texture.is_some()),
            );
            if material.opacity < 0.999 {
                self.gl.enable(glow::BLEND);
                self.gl
                    .blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                self.gl.depth_mask(false);
            } else {
                self.gl.disable(glow::BLEND);
                self.gl.depth_mask(true);
            }
        }
        Ok(())
    }

    fn ensure_mesh(
        &mut self,
        key: MeshCacheKey,
        resources: &GraphicsResources,
    ) -> Result<(), String> {
        if self.mesh_cache.contains_key(&key) {
            return Ok(());
        }
        let mesh = resources
            .mesh(key.handle)
            .ok_or_else(|| format!("WebGL scene references missing mesh {}", key.handle))?;
        let index_count = i32::try_from(mesh.indices().len())
            .map_err(|_| "WebGL mesh index count exceeds i32".to_string())?;
        let mut vertex_bytes = Vec::with_capacity(mesh.vertices().len() * STATIC_VERTEX_FLOATS * 4);
        for vertex in mesh.vertices() {
            for value in [
                vertex.pos.x,
                vertex.pos.y,
                vertex.pos.z,
                vertex.normal.x,
                vertex.normal.y,
                vertex.normal.z,
                vertex.uv.x,
                vertex.uv.y,
                f32::from(vertex.color.r()) / 255.0,
                f32::from(vertex.color.g()) / 255.0,
                f32::from(vertex.color.b()) / 255.0,
                1.0,
            ] {
                push_f32(&mut vertex_bytes, value);
            }
        }
        let mut index_bytes = Vec::with_capacity(mesh.indices().len() * 4);
        for index in mesh.indices() {
            let index =
                u32::try_from(*index).map_err(|_| "WebGL mesh index exceeds u32".to_string())?;
            index_bytes.extend_from_slice(&index.to_ne_bytes());
        }
        unsafe {
            let vao = self.gl.create_vertex_array()?;
            let vertex_buffer = self.gl.create_buffer()?;
            let index_buffer = self.gl.create_buffer()?;
            self.gl.bind_vertex_array(Some(vao));
            self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertex_buffer));
            self.gl
                .buffer_data_u8_slice(glow::ARRAY_BUFFER, &vertex_bytes, glow::STATIC_DRAW);
            self.gl
                .bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(index_buffer));
            self.gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                &index_bytes,
                glow::STATIC_DRAW,
            );
            let stride = (STATIC_VERTEX_FLOATS * 4) as i32;
            for (location, size, offset) in [(0, 3, 0), (1, 3, 12), (2, 2, 24), (3, 4, 32)] {
                self.gl.enable_vertex_attrib_array(location);
                self.gl.vertex_attrib_pointer_f32(
                    location,
                    size,
                    glow::FLOAT,
                    false,
                    stride,
                    offset,
                );
            }
            self.gl
                .bind_buffer(glow::ARRAY_BUFFER, Some(self.instance_buffer));
            self.configure_instance_attributes(0)?;
            self.gl.bind_vertex_array(None);
            self.mesh_cache.insert(
                key,
                CachedMesh {
                    vao,
                    _vertex_buffer: vertex_buffer,
                    _index_buffer: index_buffer,
                    index_count,
                },
            );
        }
        Ok(())
    }

    fn ensure_texture(
        &mut self,
        key: TextureCacheKey,
        resources: &GraphicsResources,
    ) -> Result<(), String> {
        if self.texture_cache.contains_key(&key) {
            return Ok(());
        }
        let texture = resources
            .texture(key.handle)
            .ok_or_else(|| format!("WebGL scene references missing texture {}", key.handle))?;
        let rgba = texture_rgba(texture);
        let width = i32::try_from(texture.width)
            .map_err(|_| "WebGL texture width exceeds i32".to_string())?;
        let height = i32::try_from(texture.height)
            .map_err(|_| "WebGL texture height exceeds i32".to_string())?;
        unsafe {
            let gpu_texture = self.gl.create_texture()?;
            // Material uploads can happen after apply_environment has left
            // the directional depth texture on unit 4. Uploading through that
            // inherited unit replaced the sampler2DShadow binding for the rest
            // of frame one, making every scene draw report INVALID_OPERATION.
            // Use unit 0 as scratch and restore the caller's active unit; the
            // material binder assigns the finished texture immediately after.
            let previous_active_texture = self.gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            self.gl.active_texture(glow::TEXTURE0);
            self.gl.bind_texture(glow::TEXTURE_2D, Some(gpu_texture));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                Some(&rgba),
            );
            self.gl.generate_mipmap(glow::TEXTURE_2D);
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR_MIPMAP_LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            if self.texture_anisotropy > 1.0 {
                const TEXTURE_MAX_ANISOTROPY_EXT: u32 = 0x84fe;
                self.gl.tex_parameter_f32(
                    glow::TEXTURE_2D,
                    TEXTURE_MAX_ANISOTROPY_EXT,
                    self.texture_anisotropy,
                );
            }
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
            self.texture_cache.insert(key, gpu_texture);
            self.gl.active_texture(previous_active_texture);
        }
        Ok(())
    }

    unsafe fn draw_overlay(
        &mut self,
        overlay: &Frame,
        overlay_changed: bool,
    ) -> Result<(), String> {
        let width = i32::try_from(overlay.width())
            .map_err(|_| "WebGL overlay width exceeds i32".to_string())?;
        let height = i32::try_from(overlay.height())
            .map_err(|_| "WebGL overlay height exceeds i32".to_string())?;
        unsafe {
            self.gl.active_texture(glow::TEXTURE0);
            self.gl
                .bind_texture(glow::TEXTURE_2D, Some(self.overlay_texture));
            let resized = self.overlay_extent != (width, height);
            if overlay_changed || resized {
                // Frame pixels are ARGB u32 values. WebAssembly is
                // little-endian, so their byte representation is BGRA. Upload
                // that memory directly and swizzle once in the compositor.
                let overlay_bytes = std::slice::from_raw_parts(
                    overlay.pixels().as_ptr().cast::<u8>(),
                    overlay.pixels().len() * std::mem::size_of::<u32>(),
                );
                self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                if resized {
                    self.gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        width,
                        height,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        Some(overlay_bytes),
                    );
                } else {
                    self.gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        0,
                        0,
                        width,
                        height,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(overlay_bytes),
                    );
                }
            }
            if resized {
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                self.overlay_extent = (width, height);
            }
            self.gl.disable(glow::DEPTH_TEST);
            self.gl.disable(glow::CULL_FACE);
            self.gl.enable(glow::BLEND);
            self.gl
                .blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            self.gl.use_program(Some(self.overlay_program));
            self.gl.bind_vertex_array(Some(self.fullscreen_vao));
            self.gl.draw_arrays(glow::TRIANGLES, 0, 3);
            self.gl.disable(glow::BLEND);
        }
        Ok(())
    }

    unsafe fn capture(&self, width: i32, height: i32) -> Result<FrameCapture, String> {
        let byte_len = usize::try_from(width)
            .ok()
            .and_then(|width| {
                usize::try_from(height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "WebGL capture dimensions overflowed".to_string())?;
        let mut bottom_up = vec![0_u8; byte_len];
        unsafe {
            self.gl.read_pixels(
                0,
                0,
                width,
                height,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(&mut bottom_up),
            );
        }
        let row_bytes = usize::try_from(width).unwrap_or_default() * 4;
        let mut top_down = vec![0_u8; byte_len];
        for row in 0..usize::try_from(height).unwrap_or_default() {
            let source = row * row_bytes;
            let target = (usize::try_from(height).unwrap_or_default() - 1 - row) * row_bytes;
            top_down[target..target + row_bytes]
                .copy_from_slice(&bottom_up[source..source + row_bytes]);
        }
        FrameCapture::from_rgba(width as usize, height as usize, top_down)
    }
}

unsafe fn compile_program(
    gl: &glow::Context,
    vertex_source: &str,
    fragment_source: &str,
) -> Result<glow::NativeProgram, String> {
    unsafe {
        let program = gl.create_program()?;
        let vertex = compile_shader(gl, glow::VERTEX_SHADER, vertex_source)?;
        let fragment = compile_shader(gl, glow::FRAGMENT_SHADER, fragment_source)?;
        gl.attach_shader(program, vertex);
        gl.attach_shader(program, fragment);
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let error = gl.get_program_info_log(program);
            gl.delete_shader(vertex);
            gl.delete_shader(fragment);
            gl.delete_program(program);
            return Err(format!("WebGL shader program link failed: {error}"));
        }
        gl.detach_shader(program, vertex);
        gl.detach_shader(program, fragment);
        gl.delete_shader(vertex);
        gl.delete_shader(fragment);
        Ok(program)
    }
}

unsafe fn compile_shader(
    gl: &glow::Context,
    kind: u32,
    source: &str,
) -> Result<glow::NativeShader, String> {
    unsafe {
        let shader = gl.create_shader(kind)?;
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let error = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(format!("WebGL shader compilation failed: {error}"));
        }
        Ok(shader)
    }
}

unsafe fn solid_texture(gl: &glow::Context, rgba: [u8; 4]) -> Result<glow::NativeTexture, String> {
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            1,
            1,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            Some(&rgba),
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        Ok(texture)
    }
}

fn matrix_columns(matrix: Mat4) -> [f32; 16] {
    std::array::from_fn(|index| matrix.m[index % 4][index / 4])
}

fn push_matrix_bytes(destination: &mut Vec<u8>, matrix: Mat4) {
    for value in matrix_columns(matrix) {
        push_f32(destination, value);
    }
}

fn push_f32(destination: &mut Vec<u8>, value: f32) {
    destination.extend_from_slice(&value.to_ne_bytes());
}

fn color_f32(color: Color) -> [f32; 3] {
    [
        f32::from(color.r()) / 255.0,
        f32::from(color.g()) / 255.0,
        f32::from(color.b()) / 255.0,
    ]
}

fn texture_rgba(texture: &TextureAsset) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(texture.pixels.len() * 4);
    for (index, color) in texture.pixels.iter().copied().enumerate() {
        rgba.extend_from_slice(&[
            color.r(),
            color.g(),
            color.b(),
            texture.alpha.get(index).copied().unwrap_or(255),
        ]);
    }
    rgba
}

const FULLSCREEN_VERTEX_SHADER: &str = r#"#version 300 es
precision highp float;
out vec2 v_uv;
void main() {
    vec2 position = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    v_uv = position;
    gl_Position = vec4(position * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const SKY_FRAGMENT_SHADER: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform vec3 u_clear_color;
uniform vec2 u_viewport;
out vec4 out_color;

float sky_hash(vec2 point) {
    point = fract(point * vec2(123.34, 456.21));
    point += dot(point, point + 45.32);
    return fract(point.x * point.y);
}

float sky_noise(vec2 point) {
    vec2 cell = floor(point);
    vec2 local = fract(point);
    local = local * local * (3.0 - 2.0 * local);
    float a = sky_hash(cell);
    float b = sky_hash(cell + vec2(1.0, 0.0));
    float c = sky_hash(cell + vec2(0.0, 1.0));
    float d = sky_hash(cell + vec2(1.0, 1.0));
    return mix(mix(a, b, local.x), mix(c, d, local.x), local.y);
}

float sky_fbm(vec2 point) {
    float value = 0.0;
    float amplitude = 0.52;
    mat2 turn = mat2(0.82, -0.57, 0.57, 0.82);
    for (int octave = 0; octave < 4; ++octave) {
        value += sky_noise(point) * amplitude;
        point = turn * point * 2.03 + vec2(1.7, 3.1);
        amplitude *= 0.48;
    }
    return value;
}

void main() {
    float horizon = smoothstep(0.02, 0.82, v_uv.y);
    vec3 low = mix(u_clear_color, vec3(0.72, 0.84, 0.88), 0.58);
    vec3 high = mix(u_clear_color, vec3(0.055, 0.16, 0.34), 0.56);
    vec3 sky = mix(low, high, pow(horizon, 0.72));
    float aspect = u_viewport.x / max(u_viewport.y, 1.0);
    vec2 sun_delta = (v_uv - vec2(0.77, 0.78)) * vec2(aspect, 1.0);
    float sun = 1.0 - smoothstep(0.025, 0.055, length(sun_delta));
    float glow = 1.0 - smoothstep(0.04, 0.24, length(sun_delta));
    sky += vec3(1.0, 0.66, 0.28) * glow * 0.16;
    sky = mix(sky, vec3(1.0, 0.91, 0.68), sun * 0.96);

    // Four octaves of stable value noise produce broad, irregular cloud banks
    // without the vertical sine bands that made earlier skies look broken.
    // This is evaluated only by the fullscreen sky pass and has no texture
    // bandwidth or CPU cost.
    vec2 cloud_uv = vec2((v_uv.x - 0.5) * aspect * 2.5, v_uv.y * 3.2);
    float cloud_body = sky_fbm(cloud_uv + vec2(4.8, -0.7));
    float cloud_detail = sky_fbm(cloud_uv * 2.35 + vec2(-1.4, 5.3));
    float cloud = smoothstep(0.48, 0.66, cloud_body * 0.72 + cloud_detail * 0.28);
    cloud *= smoothstep(0.45, 0.61, v_uv.y) * (1.0 - smoothstep(0.91, 1.03, v_uv.y));
    float cloud_light = clamp(0.68 + v_uv.y * 0.30 + glow * 0.24, 0.0, 1.0);
    vec3 cloud_color = mix(vec3(0.64, 0.73, 0.78), vec3(1.0, 0.96, 0.86), cloud_light);
    sky = mix(sky, cloud_color, cloud * 0.34);

    // Two Appalachian silhouettes make the fog horizon feel like a basin
    // instead of an empty color boundary. Nearby terrain naturally overwrites
    // the lower part through the depth pass.
    float ridge_back = 0.355 + sin(v_uv.x * 8.0 + 0.7) * 0.025
                     + sin(v_uv.x * 19.0) * 0.012;
    float ridge_front = 0.305 + sin(v_uv.x * 6.2 - 0.4) * 0.038
                      + sin(v_uv.x * 14.7 + 1.1) * 0.016;
    float back_mask = 1.0 - smoothstep(ridge_back - 0.008, ridge_back + 0.008, v_uv.y);
    float front_mask = 1.0 - smoothstep(ridge_front - 0.008, ridge_front + 0.008, v_uv.y);
    sky = mix(sky, vec3(0.29, 0.43, 0.45), back_mask * 0.58);
    sky = mix(sky, vec3(0.16, 0.31, 0.30), front_mask * 0.68);
    out_color = vec4(sky, 1.0);
}
"#;

const OVERLAY_FRAGMENT_SHADER: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_overlay;
out vec4 out_color;
void main() {
    out_color = texture(u_overlay, vec2(v_uv.x, 1.0 - v_uv.y)).bgra;
}
"#;

const SHADOW_VERTEX_SHADER: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 a_position;
layout(location=4) in vec4 i_model_0;
layout(location=5) in vec4 i_model_1;
layout(location=6) in vec4 i_model_2;
layout(location=7) in vec4 i_model_3;

uniform mat4 u_light_view_projection;

void main() {
    mat4 model = mat4(i_model_0, i_model_1, i_model_2, i_model_3);
    gl_Position = u_light_view_projection * model * vec4(a_position, 1.0);
}
"#;

const SHADOW_FRAGMENT_SHADER: &str = r#"#version 300 es
precision highp float;
void main() {}
"#;

const SCENE_VERTEX_SHADER: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 a_position;
layout(location=1) in vec3 a_normal;
layout(location=2) in vec2 a_uv;
layout(location=3) in vec4 a_color;
layout(location=4) in vec4 i_model_0;
layout(location=5) in vec4 i_model_1;
layout(location=6) in vec4 i_model_2;
layout(location=7) in vec4 i_model_3;
layout(location=8) in vec2 i_uv_scale;

uniform mat4 u_view_projection;
uniform mat4 u_shadow_view_projection;
uniform vec2 u_material_uv_scale;

out vec3 v_world_position;
out vec3 v_normal;
out vec2 v_uv;
out vec4 v_color;
out vec4 v_shadow_position;

void main() {
    mat4 model = mat4(i_model_0, i_model_1, i_model_2, i_model_3);
    vec4 world = model * vec4(a_position, 1.0);
    v_world_position = world.xyz;
    v_normal = normalize(mat3(model) * a_normal);
    v_uv = a_uv * i_uv_scale * u_material_uv_scale;
    v_color = a_color;
    v_shadow_position = u_shadow_view_projection * world;
    gl_Position = u_view_projection * world;
}
"#;

const SCENE_FRAGMENT_SHADER: &str = r#"#version 300 es
precision highp float;
precision highp sampler2DShadow;

in vec3 v_world_position;
in vec3 v_normal;
in vec2 v_uv;
in vec4 v_color;
in vec4 v_shadow_position;

uniform sampler2D u_albedo_texture;
uniform sampler2D u_normal_texture;
uniform sampler2D u_orm_texture;
uniform sampler2D u_emissive_texture;
uniform sampler2DShadow u_shadow_map;
uniform vec2 u_material_uv_scale;
uniform vec4 u_albedo_factor;
uniform vec4 u_emissive_factor;
uniform vec4 u_material_params;
uniform float u_normal_scale;
uniform float u_occlusion_strength;
uniform int u_has_albedo;
uniform int u_has_normal;
uniform int u_has_orm;
uniform int u_has_emissive;
uniform vec3 u_view_position;
uniform vec3 u_directional_direction;
uniform vec4 u_directional_color;
uniform vec3 u_ambient_sky;
uniform vec3 u_ambient_ground;
uniform float u_ambient_intensity;
uniform int u_point_count;
uniform vec4 u_point_geometry[8];
uniform vec4 u_point_radiance[8];
uniform vec3 u_fog_color;
uniform vec2 u_fog_range;
uniform float u_exposure;
uniform int u_tone_mapper;
uniform vec2 u_vignette;
uniform vec2 u_grain;
uniform vec2 u_viewport;
uniform int u_low_power;
uniform vec4 u_shadow_parameters;
uniform int u_has_shadow;

out vec4 out_color;

vec3 srgb_to_linear(vec3 value) {
    value = max(value, vec3(0.0));
    return value * value;
}

vec3 linear_to_srgb(vec3 value) {
    return sqrt(max(value, vec3(0.0)));
}

vec3 direct_light(vec3 n, vec3 v, vec3 l, vec3 radiance, vec3 albedo, float roughness, float metallic) {
    vec3 h = normalize(v + l);
    float ndl = max(dot(n, l), 0.0);
    float gloss = mix(72.0, 7.0, roughness);
    float specular = pow(max(dot(n, h), 0.0), gloss) * ndl;
    vec3 specular_color = mix(vec3(0.035), albedo, metallic);
    vec3 diffuse = albedo * mix(1.0, 0.34, metallic) * ndl;
    return (diffuse + specular_color * specular) * radiance;
}

// Local lights are deliberately a softer stylized diffuse term. Applying the
// full GGX BRDF for every light over every terrain pixel was both visually
// noisy and disproportionately costly on integrated/browser GPUs. Authored
// metal/roughness remains active for the sun, where it is most legible.
vec3 local_light(vec3 n, vec3 l, vec3 radiance, vec3 albedo, float metallic) {
    float wrapped = max(dot(n, l) * 0.82 + 0.18, 0.0);
    return albedo * radiance * wrapped * mix(1.0, 0.62, metallic);
}

vec3 aces(vec3 value) {
    return clamp((value * (2.51 * value + 0.03)) / (value * (2.43 * value + 0.59) + 0.14), 0.0, 1.0);
}

float hash12(vec2 value) {
    vec3 p = fract(vec3(value.xyx) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

float sun_shadow(vec3 n, vec3 light_direction) {
    if (u_has_shadow == 0 || v_shadow_position.w <= 0.0) return 1.0;
    vec3 projected = v_shadow_position.xyz / v_shadow_position.w;
    vec3 coordinate = projected * 0.5 + 0.5;
    if (coordinate.x <= 0.0 || coordinate.x >= 1.0
        || coordinate.y <= 0.0 || coordinate.y >= 1.0
        || coordinate.z <= 0.0 || coordinate.z >= 1.0) return 1.0;
    float receiver_bias = u_shadow_parameters.y
        + (1.0 - max(dot(n, light_direction), 0.0)) * u_shadow_parameters.z;
    float visibility = 0.0;
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            vec2 offset = vec2(float(x), float(y)) * u_shadow_parameters.x;
            visibility += texture(u_shadow_map, vec3(coordinate.xy + offset,
                                                      coordinate.z - receiver_bias));
        }
    }
    visibility /= 9.0;
    return mix(1.0, visibility, clamp(u_shadow_parameters.w, 0.0, 1.0));
}

void main() {
    vec4 sampled_albedo = texture(u_albedo_texture, v_uv);
    bool ground_surface = max(u_material_uv_scale.x, u_material_uv_scale.y) > 64.0;
    float material_distance = length(u_view_position - v_world_position);
    if (u_low_power == 0 && ground_surface) {
        // A rotated, much larger copy of the same seamless source breaks the
        // obvious 7.5 m repetition. Fade high-frequency chroma and normal-map
        // response with distance so detailed grass stays crisp nearby without
        // turning the horizon into shimmering visual noise.
        vec2 broad_uv = vec2(v_uv.y, -v_uv.x) * 0.137 + vec2(0.31, 0.73);
        vec3 broad_albedo = texture(u_albedo_texture, broad_uv).rgb;
        float macro = sin(v_world_position.x * 0.017 + v_world_position.z * 0.011)
                    * sin(v_world_position.z * 0.014 - v_world_position.x * 0.006);
        sampled_albedo.rgb = mix(sampled_albedo.rgb, broad_albedo, 0.22);
        sampled_albedo.rgb *= 0.96 + macro * 0.055;
        float distant = smoothstep(75.0, 430.0, material_distance);
        float luminance = dot(sampled_albedo.rgb, vec3(0.2126, 0.7152, 0.0722));
        sampled_albedo.rgb = mix(sampled_albedo.rgb, vec3(luminance) * vec3(0.88, 1.02, 0.84), distant * 0.16);

        // Let steep/high terrain expose cooler slate and compacted soil. This
        // consumes the real mesh normal and world height, so mountains read as
        // formed land instead of a uniformly stretched green sheet.
        float slope = 1.0 - clamp(normalize(v_normal).y, 0.0, 1.0);
        float altitude = smoothstep(24.0, 68.0, v_world_position.y);
        float exposure_noise = sin(v_world_position.x * 0.021 - v_world_position.z * 0.017)
                             * sin(v_world_position.z * 0.013 + 1.7);
        float exposed = smoothstep(0.24, 0.66, slope + altitude * 0.16
                                   + exposure_noise * 0.055);
        vec3 earth = sampled_albedo.rgb * vec3(0.83, 0.76, 0.66);
        vec3 slate = vec3(luminance) * vec3(0.70, 0.76, 0.77);
        sampled_albedo.rgb = mix(sampled_albedo.rgb, earth, exposed * 0.34);
        sampled_albedo.rgb = mix(sampled_albedo.rgb, slate, exposed * exposed * 0.43);
    }
    vec4 base_srgb = vec4(sampled_albedo.rgb * u_albedo_factor.rgb * v_color.rgb,
                          sampled_albedo.a * u_albedo_factor.a * v_color.a);
    if (base_srgb.a < u_material_params.w) discard;

    vec3 albedo = srgb_to_linear(base_srgb.rgb);
    if (u_low_power != 0) {
        vec3 n = normalize(v_normal);
        float hemi = n.y * 0.5 + 0.5;
        vec3 ambient_color = srgb_to_linear(mix(u_ambient_ground, u_ambient_sky, hemi));
        float sun = max(dot(n, normalize(-u_directional_direction)), 0.0);
        vec3 sun_color = srgb_to_linear(u_directional_color.rgb) * u_directional_color.a;
        vec3 color = albedo * (ambient_color * u_ambient_intensity
                    + sun_color * (0.16 + sun * 0.84));
        color += srgb_to_linear(u_emissive_factor.rgb) * u_emissive_factor.a;
        float distance_to_camera = length(u_view_position - v_world_position);
        float fog = smoothstep(u_fog_range.x, u_fog_range.y, distance_to_camera);
        color = mix(color, srgb_to_linear(u_fog_color), fog) * u_exposure;
        color = u_tone_mapper == 0 ? aces(color) : color / (1.0 + color);
        out_color = vec4(linear_to_srgb(color), base_srgb.a);
        return;
    }

    vec3 n = normalize(v_normal);
    if (u_has_normal != 0) {
        vec3 dp1 = dFdx(v_world_position);
        vec3 dp2 = dFdy(v_world_position);
        vec2 duv1 = dFdx(v_uv);
        vec2 duv2 = dFdy(v_uv);
        float determinant = duv1.x * duv2.y - duv1.y * duv2.x;
        if (abs(determinant) > 0.000001) {
            vec3 tangent = normalize((dp1 * duv2.y - dp2 * duv1.y) / determinant);
            tangent = normalize(tangent - n * dot(n, tangent));
            vec3 bitangent = normalize(cross(n, tangent)) * sign(determinant);
            vec3 mapped = texture(u_normal_texture, v_uv).xyz * 2.0 - 1.0;
            float normal_lod = ground_surface ? mix(1.0, 0.28, smoothstep(45.0, 280.0, material_distance)) : 1.0;
            mapped.xy *= u_normal_scale * normal_lod;
            n = normalize(mat3(tangent, bitangent, n) * mapped);
        }
    }

    vec3 orm = u_has_orm != 0 ? texture(u_orm_texture, v_uv).rgb : vec3(1.0);
    float roughness = clamp(u_material_params.x * (u_has_orm != 0 ? orm.g : 1.0), 0.045, 1.0);
    float metallic = clamp(u_material_params.y * (u_has_orm != 0 ? orm.b : 1.0), 0.0, 1.0);
    float ao = mix(1.0, u_has_orm != 0 ? orm.r : 1.0, u_occlusion_strength);
    vec3 v = normalize(u_view_position - v_world_position);
    bool water_surface = u_has_albedo == 0 && base_srgb.a > 0.70 && base_srgb.a < 0.94
                      && roughness < 0.40 && u_material_params.z > 0.70;
    if (water_surface) {
        float time = u_grain.y;
        float wave_a = sin(v_world_position.x * 0.48 + v_world_position.z * 0.29 + time * 1.18);
        float wave_b = sin(v_world_position.x * -0.23 + v_world_position.z * 0.61 - time * 0.91);
        float wave_c = sin((v_world_position.x + v_world_position.z) * 1.17 + time * 1.73);
        n = normalize(n + vec3((wave_a + wave_c * 0.35) * 0.075, 0.0,
                               (wave_b - wave_c * 0.28) * 0.075));
        float fresnel = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 4.0);
        vec3 reflected_sky = srgb_to_linear(mix(u_ambient_ground, u_ambient_sky, 0.88));
        albedo = mix(albedo, reflected_sky, 0.18 + fresnel * 0.64);
        roughness = mix(0.24, 0.09, fresnel);
        ao = 1.0;
    }
    float hemi = n.y * 0.5 + 0.5;
    vec3 ambient_color = srgb_to_linear(mix(u_ambient_ground, u_ambient_sky, hemi));
    vec3 color = albedo * ambient_color * u_ambient_intensity * ao;
    vec3 sun_radiance = srgb_to_linear(u_directional_color.rgb) * u_directional_color.a;
    vec3 sun_direction = normalize(-u_directional_direction);
    float shadow = sun_shadow(n, sun_direction);
    color += direct_light(n, v, sun_direction, sun_radiance,
                          albedo, roughness, metallic) * shadow;

    for (int index = 0; index < 8; ++index) {
        if (index >= u_point_count) break;
        vec3 delta = u_point_geometry[index].xyz - v_world_position;
        float distance_to_light = length(delta);
        float radius = max(u_point_geometry[index].w, 0.001);
        float attenuation = 1.0 - smoothstep(0.0, radius, distance_to_light);
        attenuation *= attenuation;
        vec3 radiance = srgb_to_linear(u_point_radiance[index].rgb)
                      * u_point_radiance[index].a * attenuation;
        color += local_light(n, normalize(delta), radiance, albedo, metallic);
    }

    vec3 emissive_sample = u_has_emissive != 0
        ? srgb_to_linear(texture(u_emissive_texture, v_uv).rgb)
        : vec3(1.0);
    color += srgb_to_linear(u_emissive_factor.rgb) * emissive_sample * u_emissive_factor.a;

    float distance_to_camera = length(u_view_position - v_world_position);
    float fog = smoothstep(u_fog_range.x, u_fog_range.y, distance_to_camera);
    color = mix(color, srgb_to_linear(u_fog_color), fog);
    color *= u_exposure;
    color = u_tone_mapper == 0 ? aces(color) : color / (1.0 + color);

    vec2 centered = gl_FragCoord.xy / max(u_viewport, vec2(1.0)) * 2.0 - 1.0;
    float edge = pow(clamp(dot(centered, centered) * 0.5, 0.0, 1.0), u_vignette.y);
    color *= 1.0 - edge * u_vignette.x;
    // Film grain is intentionally omitted from live browser presentation: at
    // gameplay resolution it reads as texture shimmer, works against clarity,
    // and costs an extra procedural hash on every fragment.
    out_color = vec4(linear_to_srgb(color), base_srgb.a);
}
"#;
