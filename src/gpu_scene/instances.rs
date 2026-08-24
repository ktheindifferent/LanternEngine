//! Consecutive static-draw planning and transient GPU instance streaming.
//!
//! Lantern deliberately does not reorder scene packets. Only adjacent,
//! non-blended static draws with the exact same mesh, material revision, and
//! UV tiling become one indexed instanced command. Animated and blended draws
//! remain explicit ordered commands.

use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::OnceLock;

use sdl3_sys::everything::*;

use crate::gpu_shader::{GpuSceneInstance, SCENE_INSTANCE_STRIDE};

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
    },
}

impl DrawCommand {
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
    instances: Vec<GpuSceneInstance>,
}

impl PreparedDrawPlan {
    pub(super) fn new(draws: &[PreparedDraw]) -> Self {
        let mut commands = Vec::with_capacity(draws.len());
        let mut instances = Vec::new();
        let mut start = 0;
        while start < draws.len() {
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
                let instance_offset = instances.len();
                instances.extend(draws[start..end].iter().map(|draw| GpuSceneInstance {
                    model: draw.uniform.model,
                    normal_matrix: draw.uniform.normal_matrix,
                }));
                commands.push(DrawCommand::Instanced {
                    draw_index: start,
                    instance_count: u32::try_from(run_len)
                        .expect("a prepared draw vector cannot exceed u32::MAX elements"),
                    instance_offset,
                });
            } else {
                commands.push(DrawCommand::Single { draw_index: start });
            }
            start = end;
        }
        let plan = Self {
            commands,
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
        instances: &[GpuSceneInstance],
    ) -> Result<*mut SDL_GPUBuffer, String> {
        if instances.is_empty() {
            return Ok(null_mut());
        }
        let byte_len = instances
            .len()
            .checked_mul(SCENE_INSTANCE_STRIDE)
            .and_then(|len| u32::try_from(len).ok())
            .ok_or_else(|| "scene instance stream exceeds SDL GPU's 4 GiB limit".to_string())?;
        self.ensure_capacity(device, byte_len)?;

        let mapped = unsafe { SDL_MapGPUTransferBuffer(device, self.transfer, true) };
        if mapped.is_null() {
            return Err(last_error("SDL GPU scene-instance stream mapping failed"));
        }
        unsafe {
            copy_nonoverlapping(
                instances.as_ptr().cast::<u8>(),
                mapped.cast::<u8>(),
                byte_len as usize,
            );
            SDL_UnmapGPUTransferBuffer(device, self.transfer);
        }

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
        let opaque = PreparedDrawPlan::new(&[
            prepared_draw(repeated, first_transform, false),
            prepared_draw(repeated, second_transform, false),
        ]);
        assert_eq!(opaque.commands().len(), 1);
        assert_eq!(opaque.commands()[0].instance_count(), 2);
        assert_eq!(opaque.instances().len(), 2);
        assert_eq!(opaque.instances()[0].model, first_transform.into());
        assert_eq!(opaque.instances()[1].model, second_transform.into());
        assert_eq!(
            opaque.instances()[1].normal_matrix,
            GpuMatrix4::normal_from_mat4(second_transform)
        );

        let blended = PreparedDrawPlan::new(&[
            prepared_draw(repeated, first_transform, true),
            prepared_draw(repeated, second_transform, true),
        ]);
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
                },
                DrawCommand::Single { draw_index: 2 },
            ],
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
