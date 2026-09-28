//! Consecutive static-draw planning and transient GPU instance streaming.
//!
//! Lantern deliberately does not reorder scene packets. Only adjacent,
//! non-blended static draws with the exact same mesh, material revision, and
//! UV tiling become one indexed instanced command. Animated and blended draws
//! remain explicit ordered commands.

use std::ptr::null_mut;
use std::sync::OnceLock;

use sdl3_sys::everything::*;

use crate::SceneDraw;
use crate::gpu_shader::{GpuSceneInstance, SCENE_INSTANCE_STRIDE};
use crate::graphics::DrawPassVisibility;

#[cfg(test)]
use super::StaticInstanceKey;
use super::{PreparedDraw, last_error};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DrawCommand {
    Single {
        draw_index: usize,
    },
    Instanced {
        draw_index: usize,
        instance_count: u32,
        instance_offset: usize,
        source: InstanceSource,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InstanceSource {
    /// Compatibility/test path: matrices live in consecutive prepared draws.
    PreparedDraws,
    /// Compressed production path: matrices remain in the backend-neutral
    /// scene packet while one prepared record owns the shared GPU state.
    SceneDraws { start: usize },
}

impl DrawCommand {
    fn visible_in(self, draws: &[PreparedDraw], pass: DrawPassVisibility) -> bool {
        match self {
            Self::Instanced {
                draw_index,
                instance_count,
                source: InstanceSource::PreparedDraws,
                ..
            } => draws[draw_index..draw_index + instance_count as usize]
                .iter()
                .any(|draw| draw.pass_visibility.allows(pass)),
            _ => draws[self.draw_index()].pass_visibility.allows(pass),
        }
    }

    pub(super) const fn draw_index(self) -> usize {
        match self {
            Self::Single { draw_index } | Self::Instanced { draw_index, .. } => draw_index,
        }
    }

    pub(super) const fn instance_count(self) -> u32 {
        match self {
            Self::Single { .. } => 1,
            Self::Instanced { instance_count, .. } => instance_count,
        }
    }

    pub(super) const fn instance_offset(self) -> Option<usize> {
        match self {
            Self::Single { .. } => None,
            Self::Instanced {
                instance_offset, ..
            } => Some(instance_offset),
        }
    }

    #[cfg(test)]
    const fn instance_source(self) -> Option<InstanceSource> {
        match self {
            Self::Single { .. } => None,
            Self::Instanced { source, .. } => Some(source),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct InstancePlanStats {
    pub(super) input_draws: usize,
    pub(super) encoded_commands: usize,
    pub(super) instanced_commands: usize,
    pub(super) instanced_draws: usize,
}

pub(super) struct PreparedDrawPlan {
    commands: Vec<DrawCommand>,
    instance_count: usize,
    #[cfg(test)]
    instances: Vec<GpuSceneInstance>,
}

impl PreparedDrawPlan {
    pub(super) fn new(draws: &[PreparedDraw], _scene_draws: &[SceneDraw]) -> Self {
        let mut commands = Vec::with_capacity(draws.len());
        let mut instance_count = 0;
        #[cfg(test)]
        let mut instances = Vec::with_capacity(draws.len());
        let mut start = 0;
        while start < draws.len() {
            if let Some(range) = draws[start].static_scene_draw_range {
                debug_assert!(range.count >= 2);
                let instance_offset = instance_count;
                instance_count += range.count as usize;
                #[cfg(test)]
                instances.extend(
                    _scene_draws[range.start..range.start + range.count as usize]
                        .iter()
                        .map(|draw| GpuSceneInstance::new(draw.transform)),
                );
                commands.push(DrawCommand::Instanced {
                    draw_index: start,
                    instance_count: range.count,
                    instance_offset,
                    source: InstanceSource::SceneDraws { start: range.start },
                });
                start += 1;
                continue;
            }
            let Some(key) = draws[start].instance_key() else {
                commands.push(DrawCommand::Single { draw_index: start });
                start += 1;
                continue;
            };
            let mut end = start + 1;
            while end < draws.len() && draws[end].instance_key() == Some(key) {
                end += 1;
            }
            let run_len = end - start;
            if run_len >= 2 {
                let instance_offset = instance_count;
                instance_count += run_len;
                // Production writes these records straight into the mapped
                // SDL transfer buffer. Retain a test-only copy so planning
                // tests can still inspect the exact packed matrices.
                #[cfg(test)]
                instances.extend(draws[start..end].iter().map(|draw| GpuSceneInstance {
                    model: draw.uniform.model,
                    normal_matrix: draw.uniform.normal_matrix,
                }));
                commands.push(DrawCommand::Instanced {
                    draw_index: start,
                    instance_count: u32::try_from(run_len)
                        .expect("a prepared draw vector cannot exceed u32::MAX elements"),
                    instance_offset,
                    source: InstanceSource::PreparedDraws,
                });
            } else {
                commands.push(DrawCommand::Single { draw_index: start });
            }
            start = end;
        }
        let plan = Self {
            commands,
            instance_count,
            #[cfg(test)]
            instances,
        };
        if instance_diagnostics_enabled() {
            let stats = plan.stats();
            eprintln!(
                "Lantern GPU instance plan: input_draws={} encoded_commands={} instanced_commands={} instanced_draws={}",
                stats.input_draws,
                stats.encoded_commands,
                stats.instanced_commands,
                stats.instanced_draws,
            );
        }
        plan
    }

    pub(super) fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    pub(super) fn commands_for_pass<'a>(
        &'a self,
        draws: &'a [PreparedDraw],
        pass: DrawPassVisibility,
    ) -> impl Iterator<Item = DrawCommand> + 'a {
        self.commands
            .iter()
            .copied()
            .filter(move |command| command.visible_in(draws, pass))
    }

    pub(super) fn log_pass_diagnostics(&self, draws: &[PreparedDraw], has_shadow: bool) {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var_os("LANTERN_GPU_PASS_DIAGNOSTICS").is_some()) {
            return;
        }
        let count = |pass| {
            self.commands_for_pass(draws, pass)
                .fold((0, 0), |(commands, instances), command| {
                    (commands + 1, instances + command.instance_count() as usize)
                })
        };
        let (color_commands, color_instances) = count(DrawPassVisibility::COLOR);
        let (shadow_commands, shadow_instances) = if has_shadow {
            count(DrawPassVisibility::SHADOW)
        } else {
            (0, 0)
        };
        eprintln!(
            "Lantern GPU pass plan: color_commands={color_commands} color_instances={color_instances} shadow_commands={shadow_commands} shadow_instances={shadow_instances}"
        );
    }

    pub(super) const fn instance_count(&self) -> usize {
        self.instance_count
    }

    #[cfg(test)]
    pub(super) fn instances(&self) -> &[GpuSceneInstance] {
        &self.instances
    }

    pub(super) fn stats(&self) -> InstancePlanStats {
        let instanced_commands = self
            .commands
            .iter()
            .filter(|command| command.instance_offset().is_some())
            .count();
        let instanced_draws = self
            .commands
            .iter()
            .filter_map(|command| {
                command
                    .instance_offset()
                    .map(|_| command.instance_count() as usize)
            })
            .sum();
        let input_draws = self
            .commands
            .iter()
            .map(|command| command.instance_count() as usize)
            .sum();
        InstancePlanStats {
            input_draws,
            encoded_commands: self.commands.len(),
            instanced_commands,
            instanced_draws,
        }
    }
}

fn instance_diagnostics_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("LANTERN_GPU_INSTANCE_DIAGNOSTICS").is_some())
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DrawSpan {
    start: usize,
    len: usize,
    instanced: bool,
}

#[cfg(test)]
fn plan_runs(keys: &[Option<StaticInstanceKey>]) -> Vec<DrawSpan> {
    let mut spans = Vec::with_capacity(keys.len());
    let mut start = 0;
    while start < keys.len() {
        let Some(key) = keys[start] else {
            spans.push(DrawSpan {
                start,
                len: 1,
                instanced: false,
            });
            start += 1;
            continue;
        };
        let mut end = start + 1;
        while end < keys.len() && keys[end] == Some(key) {
            end += 1;
        }
        let len = end - start;
        if len >= 2 {
            spans.push(DrawSpan {
                start,
                len,
                instanced: true,
            });
        } else {
            spans.push(DrawSpan {
                start,
                len: 1,
                instanced: false,
            });
        }
        start = end;
    }
    spans
}

/// One packet-local stream. Render-texture packets and the main packet use
/// distinct streams so uploads recorded later in a command buffer cannot
/// replace instance data referenced by an earlier pass.
pub(super) struct InstanceStream {
    buffer: *mut SDL_GPUBuffer,
    transfer: *mut SDL_GPUTransferBuffer,
    capacity: u32,
}

pub(super) fn release_instance_streams(
    streams: &mut Vec<InstanceStream>,
    device: *mut SDL_GPUDevice,
) -> usize {
    let released = streams.len();
    for stream in streams.iter_mut() {
        stream.release(device);
    }
    streams.clear();
    released
}

impl Default for InstanceStream {
    fn default() -> Self {
        Self {
            buffer: null_mut(),
            transfer: null_mut(),
            capacity: 0,
        }
    }
}

impl InstanceStream {
    pub(super) fn upload(
        &mut self,
        device: *mut SDL_GPUDevice,
        command_buffer: *mut SDL_GPUCommandBuffer,
        plan: &PreparedDrawPlan,
        draws: &[PreparedDraw],
        scene_draws: &[SceneDraw],
    ) -> Result<*mut SDL_GPUBuffer, String> {
        if plan.instance_count() == 0 {
            return Ok(null_mut());
        }
        let byte_len = plan
            .instance_count()
            .checked_mul(SCENE_INSTANCE_STRIDE)
            .and_then(|len| u32::try_from(len).ok())
            .ok_or_else(|| "scene instance stream exceeds SDL GPU's 4 GiB limit".to_string())?;
        self.ensure_capacity(device, byte_len)?;

        let mapped = unsafe { SDL_MapGPUTransferBuffer(device, self.transfer, true) };
        if mapped.is_null() {
            return Err(last_error("SDL GPU scene-instance stream mapping failed"));
        }
        let mut written = 0;
        unsafe {
            let output = mapped.cast::<GpuSceneInstance>();
            for command in plan.commands() {
                let DrawCommand::Instanced {
                    draw_index,
                    instance_count,
                    instance_offset,
                    source,
                } = *command
                else {
                    continue;
                };
                debug_assert_eq!(instance_offset, written);
                let count = instance_count as usize;
                match source {
                    InstanceSource::PreparedDraws => {
                        for draw in &draws[draw_index..draw_index + count] {
                            output.add(written).write(GpuSceneInstance {
                                model: draw.uniform.model,
                                normal_matrix: draw.uniform.normal_matrix,
                            });
                            written += 1;
                        }
                    }
                    InstanceSource::SceneDraws { start } => {
                        for draw in &scene_draws[start..start + count] {
                            output
                                .add(written)
                                .write(GpuSceneInstance::new(draw.transform));
                            written += 1;
                        }
                    }
                }
            }
            SDL_UnmapGPUTransferBuffer(device, self.transfer);
        }
        debug_assert_eq!(written, plan.instance_count());

        let copy_pass = unsafe { SDL_BeginGPUCopyPass(command_buffer) };
        if copy_pass.is_null() {
            return Err(last_error(
                "SDL GPU scene-instance upload copy-pass creation failed",
            ));
        }
        let source = SDL_GPUTransferBufferLocation {
            transfer_buffer: self.transfer,
            offset: 0,
        };
        let destination = SDL_GPUBufferRegion {
            buffer: self.buffer,
            offset: 0,
            size: byte_len,
        };
        unsafe {
            SDL_UploadToGPUBuffer(copy_pass, &source, &destination, true);
            SDL_EndGPUCopyPass(copy_pass);
        }
        Ok(self.buffer)
    }

    fn ensure_capacity(&mut self, device: *mut SDL_GPUDevice, required: u32) -> Result<(), String> {
        if !self.buffer.is_null() && !self.transfer.is_null() && self.capacity >= required {
            return Ok(());
        }
        let capacity = required
            .checked_next_power_of_two()
            .unwrap_or(required)
            .max(16 * 1024);
        let buffer_info = SDL_GPUBufferCreateInfo {
            usage: SDL_GPU_BUFFERUSAGE_VERTEX,
            size: capacity,
            ..Default::default()
        };
        let buffer = unsafe { SDL_CreateGPUBuffer(device, &buffer_info) };
        if buffer.is_null() {
            return Err(last_error("SDL GPU scene-instance buffer creation failed"));
        }
        let transfer_info = SDL_GPUTransferBufferCreateInfo {
            usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD,
            size: capacity,
            ..Default::default()
        };
        let transfer = unsafe { SDL_CreateGPUTransferBuffer(device, &transfer_info) };
        if transfer.is_null() {
            unsafe { SDL_ReleaseGPUBuffer(device, buffer) };
            return Err(last_error(
                "SDL GPU scene-instance transfer-buffer creation failed",
            ));
        }

        self.release(device);
        self.buffer = buffer;
        self.transfer = transfer;
        self.capacity = capacity;
        Ok(())
    }

    pub(super) fn release(&mut self, device: *mut SDL_GPUDevice) {
        unsafe {
            if !self.transfer.is_null() {
                SDL_ReleaseGPUTransferBuffer(device, self.transfer);
            }
            if !self.buffer.is_null() {
                SDL_ReleaseGPUBuffer(device, self.buffer);
            }
        }
        self.buffer = null_mut();
        self.transfer = null_mut();
        self.capacity = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_shader::{GpuDrawUniform, GpuMatrix4, GpuShadowDrawUniform};
    use crate::{
        Color, GraphicsMaterial, GraphicsResources, Mat4, MaterialHandle, Mesh, MeshHandle,
    };

    fn key(
        resources: &GraphicsResources,
        mesh: MeshHandle,
        material: MaterialHandle,
        uv: [u32; 2],
    ) -> StaticInstanceKey {
        StaticInstanceKey {
            mesh: super::super::MeshCacheKey {
                handle: mesh,
                revision: resources.mesh_revision(mesh).unwrap(),
            },
            material,
            material_revision: resources.material_revision(material).unwrap(),
            uv_scale_bits: uv,
        }
    }

    fn resources() -> (GraphicsResources, MeshHandle, MeshHandle, MaterialHandle) {
        let mut resources = GraphicsResources::new();
        let first_mesh = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .unwrap();
        let second_mesh = resources
            .insert_mesh(Mesh::cube(2.0, Color::WHITE))
            .unwrap();
        let material = resources
            .insert_material(GraphicsMaterial::default())
            .unwrap();
        (resources, first_mesh, second_mesh, material)
    }

    fn prepared_draw(key: StaticInstanceKey, transform: Mat4, blend: bool) -> PreparedDraw {
        let texture = super::super::CachedTexture {
            texture: null_mut(),
            has_alpha: false,
            has_translucency: false,
        };
        let uniform = GpuDrawUniform {
            model: transform.into(),
            normal_matrix: GpuMatrix4::normal_from_mat4(transform),
            ..Default::default()
        };
        PreparedDraw {
            geometry: super::super::PreparedGeometry::Static(super::super::CachedMesh {
                vertex_buffer: null_mut(),
                index_buffer: null_mut(),
                index_count: 36,
                first_index: 0,
                vertex_offset: 0,
            }),
            textures: super::super::PreparedMaterialTextures {
                base_color: texture,
                normal: texture,
                orm: texture,
                emissive: texture,
                occlusion: texture,
            },
            sampler: null_mut(),
            uniform,
            shadow_uniform: GpuShadowDrawUniform {
                model: transform.into(),
                alpha_parameters: [0.0, 1.0, 0.0, 0.0],
                uv_scale_parameters: [1.0, 1.0, 0.0, 0.0],
                model_parameters: [0.0; 4],
            },
            blend,
            model_face_mode: None,
            submission_index: 0,
            static_instance_key: Some(key),
            static_scene_draw_range: None,
            pass_visibility: DrawPassVisibility::BOTH,
        }
    }

    fn scene_draw(
        resources: &GraphicsResources,
        mesh: MeshHandle,
        material: MaterialHandle,
        transform: Mat4,
        submission_index: u64,
    ) -> SceneDraw {
        SceneDraw {
            mesh,
            material,
            transform,
            uv_scale: crate::Vec2::new(1.0, 1.0),
            submission_index,
            mesh_revision: resources.mesh_revision(mesh).unwrap(),
            material_revision: resources.material_revision(material).unwrap(),
            texture_revision: None,
            normal_texture_revision: None,
            orm_texture_revision: None,
            emissive_texture_revision: None,
        }
    }

    #[test]
    fn compatible_consecutive_draws_form_one_instance_command() {
        let (resources, mesh, _, material) = resources();
        let repeated = key(
            &resources,
            mesh,
            material,
            [1.0_f32.to_bits(), 1.0_f32.to_bits()],
        );
        assert_eq!(
            plan_runs(&[Some(repeated), Some(repeated), Some(repeated)]),
            vec![DrawSpan {
                start: 0,
                len: 3,
                instanced: true,
            }]
        );
    }

    #[test]
    fn prepared_opaque_draws_stream_transforms_but_blended_draws_stay_ordered() {
        let (resources, mesh, _, material) = resources();
        let repeated = key(
            &resources,
            mesh,
            material,
            [1.0_f32.to_bits(), 1.0_f32.to_bits()],
        );
        let first_transform = Mat4::translation(crate::Vec3::new(1.0, 2.0, 3.0));
        let second_transform = Mat4::translation(crate::Vec3::new(4.0, 5.0, 6.0))
            * Mat4::rotation_y(0.7)
            * Mat4::scale(crate::Vec3::new(3.0, 0.5, 2.0));
        let opaque = PreparedDrawPlan::new(
            &[
                prepared_draw(repeated, first_transform, false),
                prepared_draw(repeated, second_transform, false),
            ],
            &[],
        );
        assert_eq!(opaque.commands().len(), 1);
        assert_eq!(opaque.commands()[0].instance_count(), 2);
        assert_eq!(opaque.instances().len(), 2);
        assert_eq!(opaque.instances()[0].model, first_transform.into());
        assert_eq!(opaque.instances()[1].model, second_transform.into());
        assert_eq!(
            opaque.instances()[1].normal_matrix,
            GpuMatrix4::normal_from_mat4(second_transform)
        );

        let blended = PreparedDrawPlan::new(
            &[
                prepared_draw(repeated, first_transform, true),
                prepared_draw(repeated, second_transform, true),
            ],
            &[],
        );
        assert_eq!(blended.commands().len(), 2);
        assert!(
            blended
                .commands()
                .iter()
                .all(|command| command.instance_offset().is_none())
        );
        assert!(blended.instances().is_empty());
    }

    #[test]
    fn compressed_scene_run_keeps_one_prepared_record_and_every_exact_instance() {
        let (resources, mesh, _, material) = resources();
        let repeated = key(
            &resources,
            mesh,
            material,
            [1.0_f32.to_bits(), 1.0_f32.to_bits()],
        );
        let transforms = [
            Mat4::translation(crate::Vec3::new(1.0, 2.0, 3.0)),
            Mat4::translation(crate::Vec3::new(4.0, 5.0, 6.0))
                * Mat4::rotation_y(0.7)
                * Mat4::scale(crate::Vec3::new(3.0, 0.5, 2.0)),
            Mat4::translation(crate::Vec3::new(7.0, 8.0, 9.0)),
        ];
        let scene_draws = transforms
            .into_iter()
            .enumerate()
            .map(|(index, transform)| {
                scene_draw(&resources, mesh, material, transform, index as u64)
            })
            .collect::<Vec<_>>();
        let mut prepared = prepared_draw(repeated, transforms[0], false);
        prepared.static_scene_draw_range = Some(super::super::StaticSceneDrawRange {
            start: 0,
            count: transforms.len() as u32,
        });

        let plan = PreparedDrawPlan::new(&[prepared], &scene_draws);
        assert_eq!(plan.commands().len(), 1);
        assert_eq!(plan.commands()[0].draw_index(), 0);
        assert_eq!(plan.commands()[0].instance_count(), 3);
        assert_eq!(
            plan.commands()[0].instance_source(),
            Some(InstanceSource::SceneDraws { start: 0 })
        );
        assert_eq!(plan.instances().len(), transforms.len());
        for (instance, transform) in plan.instances().iter().zip(transforms) {
            assert_eq!(*instance, GpuSceneInstance::new(transform));
        }
    }

    #[test]
    fn pass_filter_skips_only_complete_runs_without_changing_instance_offsets_or_order() {
        let (resources, mesh, _, material) = resources();
        let repeated = key(&resources, mesh, material, [1.0_f32.to_bits(); 2]);
        let scene_draws = (0..6)
            .map(|index| {
                scene_draw(
                    &resources,
                    mesh,
                    material,
                    Mat4::translation(crate::Vec3::new(index as f32, 0.0, 0.0)),
                    index,
                )
            })
            .collect::<Vec<_>>();
        let mut first = prepared_draw(repeated, Mat4::IDENTITY, false);
        first.refresh_static_instance_state(&scene_draws[0], 0, &[DrawPassVisibility::COLOR; 2]);
        let mut second = prepared_draw(repeated, Mat4::IDENTITY, false);
        second.refresh_static_instance_state(&scene_draws[2], 2, &[DrawPassVisibility::SHADOW; 2]);
        let mut mixed = prepared_draw(repeated, Mat4::IDENTITY, false);
        mixed.refresh_static_instance_state(
            &scene_draws[4],
            4,
            &[DrawPassVisibility::COLOR, DrawPassVisibility::SHADOW],
        );
        let mut ordered = prepared_draw(repeated, Mat4::IDENTITY, true);
        ordered.pass_visibility = DrawPassVisibility::SHADOW;
        let draws = [first, ordered, second, mixed];
        let plan = PreparedDrawPlan::new(&draws, &scene_draws);
        let color = plan
            .commands_for_pass(&draws, DrawPassVisibility::COLOR)
            .collect::<Vec<_>>();
        let shadow = plan
            .commands_for_pass(&draws, DrawPassVisibility::SHADOW)
            .collect::<Vec<_>>();
        assert_eq!(color, [plan.commands()[0], plan.commands()[3]]);
        assert_eq!(
            shadow,
            [plan.commands()[1], plan.commands()[2], plan.commands()[3]]
        );
        assert_eq!(color[0].instance_offset(), Some(0));
        assert_eq!(color[1].instance_offset(), Some(4));
        assert_eq!(shadow[1].instance_offset(), Some(2));
        assert_eq!(
            plan.instance_count(),
            6,
            "both passes share the unchanged union upload"
        );
        assert_eq!(plan.instances().len(), 6);
        for (instance, draw) in plan.instances().iter().zip(&scene_draws) {
            assert_eq!(*instance, GpuSceneInstance::new(draw.transform));
        }
    }

    #[test]
    fn pass_filter_keeps_mixed_uncompressed_runs_conservative() {
        let (resources, mesh, _, material) = resources();
        let repeated = key(&resources, mesh, material, [1.0_f32.to_bits(); 2]);
        let mut first = prepared_draw(repeated, Mat4::IDENTITY, false);
        first.pass_visibility = DrawPassVisibility::COLOR;
        let mut second = prepared_draw(repeated, Mat4::IDENTITY, false);
        second.pass_visibility = DrawPassVisibility::SHADOW;
        let draws = [first, second];
        let plan = PreparedDrawPlan::new(&draws, &[]);
        for pass in [DrawPassVisibility::COLOR, DrawPassVisibility::SHADOW] {
            assert_eq!(
                plan.commands_for_pass(&draws, pass).collect::<Vec<_>>(),
                plan.commands()
            );
        }
    }

    #[test]
    fn cached_prepared_state_refreshes_camera_visibility_and_run_length() {
        let (resources, mesh, _, material) = resources();
        let repeated = key(&resources, mesh, material, [1.0_f32.to_bits(); 2]);
        let mut cached = prepared_draw(repeated, Mat4::IDENTITY, false);
        let old_key = cached.instance_key();
        let moved = scene_draw(
            &resources,
            mesh,
            material,
            Mat4::translation(crate::Vec3::new(3.0, 4.0, 5.0)),
            42,
        );
        cached.refresh_static_instance_state(&moved, 7, &[DrawPassVisibility::SHADOW; 3]);
        assert_eq!(cached.pass_visibility, DrawPassVisibility::SHADOW);
        assert_eq!(
            cached.static_scene_draw_range,
            Some(super::super::StaticSceneDrawRange { start: 7, count: 3 })
        );
        assert_eq!(cached.uniform.model, moved.transform.into());
        assert_eq!(cached.shadow_uniform.model, moved.transform.into());
        assert_eq!(cached.submission_index, 42);
        cached.refresh_static_instance_state(&moved, 2, &[DrawPassVisibility::COLOR]);
        assert_eq!(cached.pass_visibility, DrawPassVisibility::COLOR);
        assert_eq!(cached.static_scene_draw_range, None);
        cached.refresh_static_instance_state(&moved, 0, &[DrawPassVisibility::BOTH]);
        assert_eq!(cached.pass_visibility, DrawPassVisibility::BOTH);
        assert_eq!(
            cached.instance_key(),
            old_key,
            "per-camera masks never enter retained resource identity"
        );
    }

    #[test]
    fn releasing_packet_streams_clears_auxiliary_camera_bookkeeping() {
        let mut streams = vec![
            InstanceStream::default(),
            InstanceStream::default(),
            InstanceStream::default(),
        ];
        assert_eq!(release_instance_streams(&mut streams, null_mut()), 3);
        assert!(streams.is_empty());
    }

    #[test]
    fn ordered_and_incompatible_draws_split_instance_runs() {
        let (resources, mesh, other_mesh, material) = resources();
        let first = key(
            &resources,
            mesh,
            material,
            [1.0_f32.to_bits(), 1.0_f32.to_bits()],
        );
        let different_mesh = key(
            &resources,
            other_mesh,
            material,
            [1.0_f32.to_bits(), 1.0_f32.to_bits()],
        );
        let different_uv = key(
            &resources,
            mesh,
            material,
            [2.0_f32.to_bits(), 1.0_f32.to_bits()],
        );
        assert_eq!(
            plan_runs(&[
                Some(first),
                None,
                Some(first),
                Some(different_mesh),
                Some(different_uv),
            ]),
            vec![
                DrawSpan {
                    start: 0,
                    len: 1,
                    instanced: false,
                },
                DrawSpan {
                    start: 1,
                    len: 1,
                    instanced: false,
                },
                DrawSpan {
                    start: 2,
                    len: 1,
                    instanced: false,
                },
                DrawSpan {
                    start: 3,
                    len: 1,
                    instanced: false,
                },
                DrawSpan {
                    start: 4,
                    len: 1,
                    instanced: false,
                },
            ]
        );
    }

    #[test]
    fn a_shared_plan_keeps_color_and_shadow_instance_counts_identical() {
        let plan = PreparedDrawPlan {
            commands: vec![
                DrawCommand::Instanced {
                    draw_index: 0,
                    instance_count: 2,
                    instance_offset: 0,
                    source: InstanceSource::PreparedDraws,
                },
                DrawCommand::Single { draw_index: 2 },
            ],
            instance_count: 2,
            instances: vec![GpuSceneInstance::new(Mat4::IDENTITY); 2],
        };
        let color_instances = plan
            .commands()
            .iter()
            .map(|command| command.instance_count())
            .collect::<Vec<_>>();
        let shadow_instances = plan
            .commands()
            .iter()
            .map(|command| command.instance_count())
            .collect::<Vec<_>>();
        assert_eq!(color_instances, shadow_instances);
        assert_eq!(color_instances, vec![2, 1]);
        assert_eq!(
            plan.stats(),
            InstancePlanStats {
                input_draws: 3,
                encoded_commands: 2,
                instanced_commands: 1,
                instanced_draws: 2,
            }
        );
    }
}
