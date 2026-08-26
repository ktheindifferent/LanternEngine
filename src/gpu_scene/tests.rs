use std::ptr::null_mut;

use crate::assets::TextureMipMode;
use crate::{
    Color, GraphicsLifecycle, GraphicsMaterial, GraphicsResources, Mat4, Mesh, NativeMultisampling,
    SceneDraw, TextureAsset, TextureFilter, Vec2,
};

use super::instances::InstanceStream;

use super::mips::{
    build_texture_mip_upload, texture_byte_len, texture_mip_chain_byte_len, texture_mip_level_count,
};
use super::{
    CaptureChannelOrder, CaptureLayout, MAX_TEXTURE_MIP_LOD, MeshCacheKey, SdlSceneRenderer,
    TextureCacheKey, TextureColorSpace, choose_supported_multisampling, material_needs_blending,
    merge_monotonic_by_key, mesh_cache_key_is_current, render_texture_color_target,
    scene_clear_color, scene_color_target, scene_sampler_descriptors, sdl_sample_count,
    static_instance_key, static_mesh_page_capacity, static_scene_run_end, static_vertex_input,
    texture_cache_key_is_current, texture_rgba_bytes,
};

#[test]
fn static_mesh_pages_keep_default_capacity_and_round_oversized_meshes() {
    assert_eq!(static_mesh_page_capacity(1, 1_024, "test").unwrap(), 1_024);
    assert_eq!(
        static_mesh_page_capacity(1_025, 1_024, "test").unwrap(),
        2_048
    );
    assert!(static_mesh_page_capacity(u32::MAX, 1_024, "test").is_err());
}

#[test]
fn prepared_draw_merge_returns_empty_and_single_streams_directly() {
    type Indexed = (u64, &'static str);
    let key = |item: &Indexed| item.0;

    assert!(merge_monotonic_by_key(Vec::new(), Vec::new(), key).is_empty());

    let static_only = vec![(1, "static-1"), (4, "static-4")];
    let static_allocation = static_only.as_ptr();
    let merged = merge_monotonic_by_key(static_only, Vec::new(), key);
    assert_eq!(merged, [(1, "static-1"), (4, "static-4")]);
    assert_eq!(merged.as_ptr(), static_allocation);

    let model_only = vec![(2, "model-2"), (7, "model-7")];
    let model_allocation = model_only.as_ptr();
    let merged = merge_monotonic_by_key(Vec::new(), model_only, key);
    assert_eq!(merged, [(2, "model-2"), (7, "model-7")]);
    assert_eq!(merged.as_ptr(), model_allocation);
}

#[test]
fn prepared_draw_merge_preserves_interleaved_submission_order() {
    let static_draws = vec![(0, "static-0"), (4, "static-4"), (7, "static-7")];
    let model_draws = vec![(1, "model-1"), (2, "model-2"), (9, "model-9")];

    assert_eq!(
        merge_monotonic_by_key(static_draws, model_draws, |item| item.0),
        [
            (0, "static-0"),
            (1, "model-1"),
            (2, "model-2"),
            (4, "static-4"),
            (7, "static-7"),
            (9, "model-9"),
        ]
    );
}

#[test]
fn prepared_draw_merge_defensively_stabilizes_equal_and_max_indices() {
    let static_draws = vec![(3, "static-3a"), (3, "static-3b"), (u64::MAX, "static-max")];
    let model_draws = vec![(3, "model-3"), (u64::MAX, "model-max")];

    assert_eq!(
        merge_monotonic_by_key(static_draws, model_draws, |item| item.0),
        [
            (3, "static-3a"),
            (3, "static-3b"),
            (3, "model-3"),
            (u64::MAX, "static-max"),
            (u64::MAX, "model-max"),
        ]
    );
}

#[test]
fn prepared_draw_merge_matches_the_previous_stable_sort_order() {
    let static_draws: Vec<_> = (0_u64..160)
        .map(|ordinal| (ordinal * 3 / 2, ("static", ordinal)))
        .collect();
    let model_draws: Vec<_> = (0_u64..127)
        .map(|ordinal| (ordinal * 5 / 3, ("model", ordinal)))
        .collect();
    let mut stable_sorted = static_draws.clone();
    stable_sorted.extend(model_draws.iter().copied());
    stable_sorted.sort_by_key(|item| item.0);

    assert_eq!(
        merge_monotonic_by_key(static_draws, model_draws, |item| item.0),
        stable_sorted
    );
}

#[test]
fn static_instance_runs_stop_at_model_submission_gaps_and_blended_draws() {
    let mut resources = GraphicsResources::new();
    let mesh = resources
        .insert_mesh(Mesh::cube(1.0, Color::WHITE))
        .unwrap();
    let material = resources
        .insert_material(GraphicsMaterial::default())
        .unwrap();
    let draw = |submission_index| SceneDraw {
        mesh,
        material,
        transform: Mat4::IDENTITY,
        uv_scale: Vec2::new(1.0, 1.0),
        submission_index,
        mesh_revision: resources.mesh_revision(mesh).unwrap(),
        material_revision: resources.material_revision(material).unwrap(),
        texture_revision: None,
        normal_texture_revision: None,
        orm_texture_revision: None,
        emissive_texture_revision: None,
    };
    let draws = [draw(0), draw(1), draw(3), draw(4)];
    let key = static_instance_key(&draws[0]);

    let mut moved = draw(99);
    moved.transform = Mat4::translation(crate::Vec3::new(12.0, -3.0, 8.0));
    assert_eq!(
        static_instance_key(&moved),
        key,
        "cross-frame state reuse must ignore transform and submission index"
    );
    moved.uv_scale = Vec2::new(2.0, 1.0);
    assert_ne!(
        static_instance_key(&moved),
        key,
        "prepared material state must retain exact UV identity"
    );

    assert_eq!(static_scene_run_end(&draws, 0, key, false), 2);
    assert_eq!(static_scene_run_end(&draws, 2, key, false), 4);
    assert_eq!(static_scene_run_end(&draws, 0, key, true), 1);
}

#[test]
fn instanced_vertex_inputs_match_shader_locations_and_packed_stride() {
    let (buffers, attributes) = static_vertex_input(true, false);
    assert_eq!(buffers.len(), 2);
    assert_eq!(
        buffers[1].slot,
        crate::gpu_shader::SCENE_INSTANCE_BUFFER_SLOT
    );
    assert_eq!(
        buffers[1].pitch,
        crate::gpu_shader::SCENE_INSTANCE_STRIDE as u32
    );
    assert!(buffers[1].input_rate == super::SDL_GPU_VERTEXINPUTRATE_INSTANCE);
    assert_eq!(buffers[1].instance_step_rate, 1);
    assert_eq!(
        attributes
            .iter()
            .map(|attribute| attribute.location)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
    );
    assert!(attributes[4..].iter().all(
        |attribute| attribute.buffer_slot == crate::gpu_shader::SCENE_INSTANCE_BUFFER_SLOT
    ));

    let (shadow_buffers, shadow_attributes) = static_vertex_input(true, true);
    assert_eq!(shadow_buffers.len(), 2);
    assert_eq!(
        shadow_attributes
            .iter()
            .map(|attribute| attribute.location)
            .collect::<Vec<_>>(),
        [0, 2, 4, 5, 6, 7]
    );
}

#[test]
fn multisampling_falls_back_through_supported_quality_levels() {
    assert_eq!(
        choose_supported_multisampling(NativeMultisampling::X4, |level| {
            level == NativeMultisampling::X2
        }),
        NativeMultisampling::X2
    );
    assert_eq!(
        choose_supported_multisampling(NativeMultisampling::X4, |_| false),
        NativeMultisampling::Off
    );
    assert_eq!(
        choose_supported_multisampling(NativeMultisampling::X2, |level| {
            level == NativeMultisampling::X2
        }),
        NativeMultisampling::X2
    );
    assert_eq!(
        choose_supported_multisampling(NativeMultisampling::Off, |_| {
            panic!("disabled multisampling must not query adapter support")
        }),
        NativeMultisampling::Off
    );
    assert!(sdl_sample_count(NativeMultisampling::X4) == super::SDL_GPU_SAMPLECOUNT_4);
}

#[test]
fn multisample_scene_target_resolves_once_into_single_sample_output() {
    let multisample = std::ptr::dangling_mut::<super::SDL_GPUTexture>();
    let resolved = std::ptr::without_provenance_mut::<super::SDL_GPUTexture>(2);
    let clear = super::SDL_FColor {
        r: 0.1,
        g: 0.2,
        b: 0.3,
        a: 1.0,
    };

    let target = scene_color_target(multisample, resolved, clear, NativeMultisampling::X4);
    assert_eq!(target.texture, multisample);
    assert_eq!(target.resolve_texture, resolved);
    assert!(target.store_op == super::SDL_GPU_STOREOP_RESOLVE);
    assert!(target.cycle);

    let target = scene_color_target(
        std::ptr::null_mut(),
        resolved,
        clear,
        NativeMultisampling::Off,
    );
    assert_eq!(target.texture, resolved);
    assert!(target.resolve_texture.is_null());
    assert!(target.store_op == super::SDL_GPU_STOREOP_STORE);
}

#[test]
fn persistent_render_texture_cycles_color_and_resolve_storage() {
    let multisample = std::ptr::dangling_mut::<super::SDL_GPUTexture>();
    let resolved = std::ptr::without_provenance_mut::<super::SDL_GPUTexture>(2);
    let target = render_texture_color_target(
        multisample,
        resolved,
        super::SDL_FColor::default(),
        NativeMultisampling::X4,
    );

    assert!(target.cycle);
    assert!(target.cycle_resolve_texture);
    assert_eq!(target.texture, multisample);
    assert_eq!(target.resolve_texture, resolved);

    let target = render_texture_color_target(
        std::ptr::null_mut(),
        resolved,
        super::SDL_FColor::default(),
        NativeMultisampling::Off,
    );
    assert!(target.cycle);
    assert!(!target.cycle_resolve_texture);
    assert_eq!(target.texture, resolved);
}

#[test]
fn hdr_clear_color_is_decoded_to_linear_while_compatibility_stays_encoded() {
    let color = Color::rgb(128, 64, 255);
    let compatibility = scene_clear_color(color, false);
    assert!((compatibility.r - 128.0 / 255.0).abs() < 0.0001);
    assert!((compatibility.g - 64.0 / 255.0).abs() < 0.0001);
    assert_eq!(compatibility.b, 1.0);

    let hdr = scene_clear_color(color, true);
    assert!((hdr.r - 0.215_86).abs() < 0.0001);
    assert!((hdr.g - 0.051_27).abs() < 0.0001);
    assert_eq!(hdr.b, 1.0);
    assert_eq!(hdr.a, 1.0);
}

#[test]
fn capture_rows_use_cross_backend_alignment_without_repacking_pixels() {
    let rgba = CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM, 65, 3)
        .expect("RGBA8 capture layout");
    assert_eq!(rgba.row_pitch, 512);
    assert_eq!(rgba.pixels_per_row, 128);
    assert_eq!(rgba.byte_len, 1_536);
    assert_eq!(rgba.channel_order, CaptureChannelOrder::Rgba);

    let bgra = CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM_SRGB, 64, 2)
        .expect("BGRA8 capture layout");
    assert_eq!(bgra.row_pitch, 256);
    assert_eq!(bgra.byte_len, 512);
    assert_eq!(bgra.channel_order, CaptureChannelOrder::Bgra);
}

#[test]
fn capture_layout_rejects_hdr_and_overflowing_targets() {
    assert!(CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_R16G16B16A16_FLOAT, 320, 200).is_err());
    assert!(CaptureLayout::new(super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM, u32::MAX, 2).is_err());
}

#[test]
fn cache_keys_include_typed_handle_and_revision() {
    let mut resources = GraphicsResources::new();
    let mesh = resources
        .insert_mesh(crate::Mesh::cube(1.0, Color::WHITE))
        .unwrap();
    let first_mesh_revision = resources.mesh_revision(mesh).unwrap();
    let first_mesh_key = MeshCacheKey {
        handle: mesh,
        revision: first_mesh_revision,
    };
    assert!(mesh_cache_key_is_current(first_mesh_key, &resources));
    resources
        .replace_mesh(mesh, crate::Mesh::cube(2.0, Color::WHITE))
        .unwrap();
    let second_mesh_revision = resources.mesh_revision(mesh).unwrap();
    assert!(!mesh_cache_key_is_current(first_mesh_key, &resources));
    assert_ne!(
        MeshCacheKey {
            handle: mesh,
            revision: first_mesh_revision,
        },
        MeshCacheKey {
            handle: mesh,
            revision: second_mesh_revision,
        }
    );

    let texture = resources
        .insert_texture(TextureAsset::solid(1, 1, Color::WHITE))
        .unwrap();
    let first_texture_revision = resources.texture_revision(texture).unwrap();
    let first_texture_key = TextureCacheKey {
        handle: texture,
        revision: first_texture_revision,
        color_space: TextureColorSpace::Srgb,
        mip_mode: TextureMipMode::Disabled,
    };
    assert!(texture_cache_key_is_current(first_texture_key, &resources));
    resources
        .replace_texture(texture, TextureAsset::solid(2, 1, Color::BLACK))
        .unwrap();
    let second_texture_revision = resources.texture_revision(texture).unwrap();
    assert!(!texture_cache_key_is_current(first_texture_key, &resources));
    assert_ne!(
        TextureCacheKey {
            handle: texture,
            revision: first_texture_revision,
            color_space: TextureColorSpace::Linear,
            mip_mode: TextureMipMode::Disabled,
        },
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Linear,
            mip_mode: TextureMipMode::Disabled,
        }
    );
    assert_ne!(
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mip_mode: TextureMipMode::Disabled,
        },
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mip_mode: TextureMipMode::Standard,
        }
    );
    assert_ne!(
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mip_mode: TextureMipMode::AlphaCoverage(0.08_f32.to_bits()),
        },
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mip_mode: TextureMipMode::AlphaCoverage(0.5_f32.to_bits()),
        },
        "alpha cutoff is part of native texture cache identity"
    );
    assert_ne!(
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Linear,
            mip_mode: TextureMipMode::Disabled,
        },
        TextureCacheKey {
            handle: texture,
            revision: second_texture_revision,
            color_space: TextureColorSpace::Srgb,
            mip_mode: TextureMipMode::Disabled,
        }
    );

    let current_mesh_key = MeshCacheKey {
        handle: mesh,
        revision: second_mesh_revision,
    };
    let current_texture_key = TextureCacheKey {
        handle: texture,
        revision: second_texture_revision,
        color_space: TextureColorSpace::Srgb,
        mip_mode: TextureMipMode::Disabled,
    };
    resources.remove_mesh(mesh).unwrap();
    resources.remove_texture(texture).unwrap();
    assert!(!mesh_cache_key_is_current(current_mesh_key, &resources));
    assert!(!texture_cache_key_is_current(
        current_texture_key,
        &resources
    ));
}

#[test]
fn lifecycle_maintenance_retains_main_stream_only_until_native_scene_stops() {
    let resources = GraphicsResources::new();
    let mut renderer = SdlSceneRenderer::default();
    renderer
        .instance_streams
        .resize_with(4, InstanceStream::default);
    let first_stream = renderer.instance_streams.as_ptr();

    renderer.maintain_graphics(
        null_mut(),
        &resources,
        GraphicsLifecycle::AuxiliaryTargetsInactive,
    );
    assert_eq!(renderer.instance_streams.len(), 1);
    assert_eq!(renderer.instance_streams.as_ptr(), first_stream);
    assert_eq!(renderer.resource_stamp, Some(resources.validation_stamp()));

    // Repeated main-scene-only maintenance must reuse the surviving stream,
    // not churn it once per exterior frame.
    renderer.maintain_graphics(
        null_mut(),
        &resources,
        GraphicsLifecycle::AuxiliaryTargetsInactive,
    );
    assert_eq!(renderer.instance_streams.len(), 1);
    assert_eq!(renderer.instance_streams.as_ptr(), first_stream);

    renderer.maintain_graphics(
        null_mut(),
        &resources,
        GraphicsLifecycle::NativeSceneInactive,
    );
    assert!(renderer.instance_streams.is_empty());
}

#[test]
fn pre_present_reconciliation_observes_resource_epoch_without_a_drawable() {
    let mut resources = GraphicsResources::new();
    let mut renderer = SdlSceneRenderer::default();

    renderer.reconcile_native_submission(null_mut(), &resources, &[]);
    let initial_stamp = renderer.resource_stamp;
    assert_eq!(initial_stamp, Some(resources.validation_stamp()));

    let fallback = resources
        .insert_texture(TextureAsset::solid(2, 2, Color::BLACK))
        .unwrap();
    renderer.reconcile_native_submission(null_mut(), &resources, &[]);
    assert_ne!(renderer.resource_stamp, initial_stamp);
    assert_eq!(renderer.resource_stamp, Some(resources.validation_stamp()));

    resources.remove_texture(fallback).unwrap();
    renderer.reconcile_native_submission(null_mut(), &resources, &[]);
    assert_eq!(renderer.resource_stamp, Some(resources.validation_stamp()));
    assert_eq!(renderer.instance_streams.len(), 0);
}

#[test]
fn texture_upload_interleaves_optional_alpha() {
    let texture = TextureAsset {
        width: 2,
        height: 1,
        pixels: vec![Color::rgb(1, 2, 3), Color::rgb(4, 5, 6)],
        alpha: vec![7, 8],
    };
    assert_eq!(
        texture_rgba_bytes(&texture).unwrap(),
        vec![1, 2, 3, 7, 4, 5, 6, 8]
    );

    let opaque = TextureAsset::solid(1, 1, Color::rgb(9, 10, 11));
    assert_eq!(texture_rgba_bytes(&opaque).unwrap(), vec![9, 10, 11, 255]);
}

#[test]
fn gpu_mip_layout_covers_npot_and_single_texel_textures() {
    let rgba = vec![255; 7 * 3 * 4];
    let upload = build_texture_mip_upload(
        7,
        3,
        &rgba,
        TextureColorSpace::Linear,
        TextureMipMode::Standard,
    )
    .unwrap();
    assert_eq!(texture_mip_level_count(7, 3), 3);
    assert_eq!(texture_mip_chain_byte_len(7, 3), Ok(1_028));
    assert_eq!(
        upload
            .levels
            .iter()
            .map(|level| (
                level.width,
                level.height,
                level.offset,
                level.row_pitch,
                level.byte_len
            ))
            .collect::<Vec<_>>(),
        [(7, 3, 0, 28, 84), (3, 1, 512, 12, 12), (1, 1, 1_024, 4, 4)]
    );
    assert_eq!(upload.bytes.len(), 1_028);

    let single = build_texture_mip_upload(
        1,
        1,
        &[1, 2, 3, 4],
        TextureColorSpace::Srgb,
        TextureMipMode::Standard,
    )
    .unwrap();
    assert_eq!(texture_mip_level_count(1, 1), 1);
    assert_eq!(single.levels.len(), 1);
    assert_eq!(&single.bytes[..4], &[1, 2, 3, 4]);
    assert!(single.bytes[4..].iter().all(|byte| *byte == 0));

    let base_only = build_texture_mip_upload(
        7,
        3,
        &rgba,
        TextureColorSpace::Linear,
        TextureMipMode::Disabled,
    )
    .unwrap();
    assert_eq!(base_only.levels.len(), 1);
    assert_eq!(base_only.bytes.len(), 84);
}

#[test]
fn gpu_mips_include_npot_edges_and_filter_alpha_without_color_fringes() {
    let source = [
        255, 0, 0, 255, // opaque red
        0, 255, 0, 255, // opaque green
        0, 0, 255, 0, // transparent blue must not tint the mip
    ];
    let linear = build_texture_mip_upload(
        3,
        1,
        &source,
        TextureColorSpace::Linear,
        TextureMipMode::Standard,
    )
    .unwrap();
    let linear_last = linear.levels.last().unwrap();
    assert_eq!(
        &linear.bytes[linear_last.offset as usize..linear_last.offset as usize + 4],
        &[85, 85, 85, 170]
    );

    let srgb = build_texture_mip_upload(
        3,
        1,
        &source,
        TextureColorSpace::Srgb,
        TextureMipMode::Standard,
    )
    .unwrap();
    let srgb_last = srgb.levels.last().unwrap();
    assert_eq!(
        &srgb.bytes[srgb_last.offset as usize..srgb_last.offset as usize + 4],
        &[188, 188, 0, 170]
    );
}

#[test]
fn gpu_cutout_mips_preserve_coverage_without_changing_blend_alpha() {
    let alpha = [
        255, 0, 255, 0, 127, 127, 100, 100, 255, 0, 255, 0, 50, 50, 0, 0,
    ];
    let mut source = Vec::with_capacity(alpha.len() * 4);
    for alpha in alpha {
        source.extend_from_slice(&[64, 128, 32, alpha]);
    }
    let cutoff = 0.5_f32;
    let standard = build_texture_mip_upload(
        4,
        4,
        &source,
        TextureColorSpace::Srgb,
        TextureMipMode::Standard,
    )
    .unwrap();
    let covered = build_texture_mip_upload(
        4,
        4,
        &source,
        TextureColorSpace::Srgb,
        TextureMipMode::AlphaCoverage(cutoff.to_bits()),
    )
    .unwrap();
    let alphas = |upload: &super::mips::TextureMipUpload| {
        let level = &upload.levels[1];
        (0..level.width * level.height)
            .map(|index| {
                let row = index / level.width;
                let column = index % level.width;
                upload.bytes[level.offset as usize
                    + row as usize * level.row_pitch as usize
                    + column as usize * 4
                    + 3]
            })
            .collect::<Vec<_>>()
    };
    let standard_alpha = alphas(&standard);
    let covered_alpha = alphas(&covered);

    assert_eq!(standard_alpha, [127, 114, 89, 64]);
    assert_eq!(
        standard_alpha.iter().filter(|alpha| **alpha >= 128).count(),
        0,
        "straight-alpha blend mips must remain ordinary area averages"
    );
    assert_eq!(
        covered_alpha.iter().filter(|alpha| **alpha >= 128).count(),
        1,
        "masked mip should retain the base level's 25% cutoff coverage"
    );
}

#[test]
fn gpu_sampler_modes_keep_bilinear_base_only_and_mipmapped_anisotropic_distinct() {
    let samplers = scene_sampler_descriptors(8.0);
    assert!(samplers.nearest.min_filter == super::SDL_GPU_FILTER_NEAREST);
    assert_eq!(samplers.nearest.max_lod, 0.0);
    assert!(samplers.linear.min_filter == super::SDL_GPU_FILTER_LINEAR);
    assert!(samplers.linear.mipmap_mode == super::SDL_GPU_SAMPLERMIPMAPMODE_NEAREST);
    assert_eq!(samplers.linear.max_lod, 0.0);
    assert!(samplers.trilinear.mipmap_mode == super::SDL_GPU_SAMPLERMIPMAPMODE_LINEAR);
    assert_eq!(samplers.trilinear.max_lod, MAX_TEXTURE_MIP_LOD);
    assert_eq!(samplers.trilinear.max_anisotropy, 8.0);
    assert!(samplers.trilinear.enable_anisotropy);

    let fallback = scene_sampler_descriptors(1.0);
    assert!(!fallback.trilinear.enable_anisotropy);
    assert_eq!(fallback.trilinear.max_anisotropy, 1.0);
    assert_eq!(scene_sampler_descriptors(0.0).trilinear.max_anisotropy, 1.0);
    assert_eq!(
        scene_sampler_descriptors(999.0).trilinear.max_anisotropy,
        16.0
    );
    assert_eq!(
        scene_sampler_descriptors(f32::NAN).trilinear.max_anisotropy,
        1.0
    );

    assert_eq!(
        super::base_color_mip_mode(TextureFilter::Trilinear, true, Some(0.42)),
        TextureMipMode::AlphaCoverage(0.42_f32.to_bits())
    );
    assert_eq!(
        super::base_color_mip_mode(TextureFilter::Trilinear, true, None),
        TextureMipMode::Standard
    );
    assert_eq!(
        super::base_color_mip_mode(TextureFilter::Linear, true, Some(0.42)),
        TextureMipMode::Disabled
    );
}

#[test]
fn material_color_spaces_choose_srgb_only_for_color_data() {
    assert!(TextureColorSpace::Srgb.format() == super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM_SRGB);
    assert!(TextureColorSpace::Linear.format() == super::SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM);
}

#[test]
fn blend_classification_keeps_cutouts_depth_writing() {
    let mut material = GraphicsMaterial::default();
    assert!(!material_needs_blending(&material, false));
    assert!(material_needs_blending(&material, true));

    material.alpha_cutoff = 0.5;
    assert!(!material_needs_blending(&material, true));
    material.opacity = 0.75;
    assert!(material_needs_blending(&material, true));
}

#[test]
fn texture_upload_size_is_checked() {
    assert_eq!(texture_byte_len(1920, 1080), Ok(8_294_400));
    assert!(texture_byte_len(u32::MAX, 2).is_err());
}
