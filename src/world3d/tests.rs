use super::{
    BobAnimation, FlickerAnimation, ScatterArea, ScatterConfig, SpinAnimation, StoragePaths,
    WORLD_RUNTIME_SNAPSHOT_VERSION, World3D, WorldBuilder, WorldCollider, WorldCommand,
    WorldControllerConfig, WorldEntity, WorldEventKind, WorldFlow, WorldInteractable,
    WorldPrefabCatalog, WorldRayHitKind, WorldRuntime, WorldRuntimeSnapshot, WorldSaveStore,
    WorldSnapshotMigrator, WorldState, WorldStateValue, WorldTransitionKind, WorldTrigger,
    bob_transform, build_world_selection_marker, camera_center_ray, collider_for_entity,
    draw_world_debug_overlay, flicker_light, raycast_world, raycast_world_colliders,
    scatter_world_entities, selection_marker_transform, spin_transform,
    update_first_person_in_world,
};
use crate::{
    Aabb, AssetRegistry, Camera3D, Color, FileWatcher, FirstPersonController, Frame, Input, Key,
    PointLight, Ray3, TextureAsset, Transform3D, Vec3, VisualAssetCatalog, VisualManifest,
    VisualMaterialCatalog, VisualRenderConfig, WorldDebugOverlayConfig,
};
use std::fs::{create_dir_all, remove_dir_all};
use std::fs::{remove_file, write};
use std::thread::sleep;
use std::time::Duration;

fn stable_test_dir(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-data")
        .join("world3d")
        .join(format!("{name}-{}-{}", std::process::id(), unique_suffix()))
}

#[test]
fn world_manifest_parses_records() {
    let world = World3D::parse(
        "\
entity crate crate_visual 0 1 2 0 0.5 0 1 2 1
spawn player 0 1.65 5 0.25
light warm 0 3 2 255 190 120 1.4 6
collider wall -4 0 -6 4 3 -5.5
interactable switch_use switch 3 toggle_visible crate
trigger entry -1 0 -1 1 2 1 once set_light_intensity warm 2
",
    )
    .unwrap();

    assert_eq!(world.entities().len(), 1);
    assert_eq!(world.spawns().len(), 1);
    assert_eq!(world.lights().len(), 1);
    assert_eq!(world.colliders().len(), 1);
    assert_eq!(world.interactables().len(), 1);
    assert_eq!(world.triggers().len(), 1);
    assert_eq!(world.spawn("player").unwrap().position.y, 1.65);
}

#[test]
fn world_manifest_merges_interaction_commands() {
    let world = World3D::parse(
        "\
entity switch crate 0 0 0 0 0 0 1 1 1
entity crate crate 0 0 0 0 0 0 1 1 1
spawn home 1 2 3 0.5
light warm 0 3 2 255 190 120 1.4 6
interactable switch_use switch 3 toggle_visible crate
interactable switch_use switch 3 move_to_spawn crate home
trigger entry -1 0 -1 1 2 1 once emit_signal entered
trigger entry -1 0 -1 1 2 1 once play_sound wake
",
    )
    .unwrap();

    assert_eq!(world.interactable("switch_use").unwrap().commands.len(), 2);
    assert_eq!(world.trigger("entry").unwrap().commands.len(), 2);
    assert!(matches!(
        world.interactable("switch_use").unwrap().commands[1],
        WorldCommand::MoveEntityToSpawn { .. }
    ));
}

#[test]
fn world_load_supports_includes_and_tags() {
    let dir = stable_test_dir("world-include");
    create_dir_all(&dir).unwrap();
    write(
        dir.join("props.txt"),
        "\
entity crate crate 0 0 0 0 0 0 1 1 1
tags crate prop pickup
",
    )
    .unwrap();
    write(
        dir.join("world.txt"),
        "include props.txt\nspawn player 0 1 0 0\n",
    )
    .unwrap();

    let world = World3D::load(dir.join("world.txt").to_str().unwrap()).unwrap();

    assert!(world.entity_has_tag("crate", "pickup"));
    assert_eq!(world.entities_with_tag("prop").count(), 1);
    assert!(world.spawn("player").is_some());
    remove_dir_all(dir).unwrap();
}

#[test]
fn in_memory_world_resolves_nested_includes_without_a_root_file() {
    let dir = stable_test_dir("in-memory-world");
    create_dir_all(dir.join("rooms/props")).unwrap();
    write(
        dir.join("rooms/room.world"),
        "include props/crate.world\nspawn room 1 2 3 0\n",
    )
    .unwrap();
    write(
        dir.join("rooms/props/crate.world"),
        "entity crate crate 0 0 0 0 0 0 1 1 1\ntags crate pickup\n",
    )
    .unwrap();
    let source = "# Unsaved root\ninclude rooms/room.world\nspawn player 4 5 6 0\n";
    let world = World3D::parse_with_base_directory(source, &dir).unwrap();
    assert!(world.entity_has_tag("crate", "pickup"));
    assert_eq!(
        world.spawn("room").unwrap().position,
        Vec3::new(1.0, 2.0, 3.0)
    );
    assert_eq!(
        world.spawn("player").unwrap().position,
        Vec3::new(4.0, 5.0, 6.0)
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    write(dir.join("saved.world"), source).unwrap();
    let saved = World3D::load(dir.join("saved.world").to_str().unwrap()).unwrap();
    assert_eq!(world.entities(), saved.entities());
    assert_eq!(world.spawns(), saved.spawns());
    remove_dir_all(dir).unwrap();
}

#[test]
fn in_memory_world_keeps_prefabs_include_errors_and_depth_limits() {
    let dir = stable_test_dir("in-memory-prefabs");
    create_dir_all(&dir).unwrap();
    write(
        dir.join("props.world"),
        "use_prefab box placed 2 0.5 1 0 0 0 1 1 1\n",
    )
    .unwrap();
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let prefabs = WorldPrefabCatalog::parse("prefab box crate 1 1 1\n").unwrap();
    let world = World3D::parse_with_base_directory_and_prefabs(
        "include props.world\n",
        &dir,
        &prefabs,
        &visuals,
    )
    .unwrap();
    assert_eq!(
        world.entity("placed").unwrap().transform.position,
        Vec3::new(2.0, 0.5, 1.0)
    );
    let error = World3D::parse_with_base_directory("include props.world\n", &dir).unwrap_err();
    assert!(error.contains("world line 1 include"));
    assert!(error.contains("without prefab catalog"));
    let error =
        World3D::parse_with_base_directory("# Draft\ninclude absent.world\n", &dir).unwrap_err();
    assert!(error.contains("world line 2 include"));
    assert!(error.contains("absent.world"));
    write(dir.join("cycle.world"), "include cycle.world\n").unwrap();
    let error = World3D::parse_with_base_directory("include cycle.world\n", &dir).unwrap_err();
    assert!(error.contains("world include depth exceeded"));
    remove_dir_all(dir).unwrap();
}

#[test]
fn world_manifest_parses_camera_controller_and_transition_profiles() {
    let world = World3D::parse(
        "\
spawn player 0 1.65 5 0.25
camera player_cam player -0.16 70 0.05 500
controller player 0.6 1.65 0.6 0 0.05 4 6.5 5 14 0.003 1.65
transition spawn_to_play fade 0.35
sequence entry_reset 0 start_transition spawn_to_play
sequence entry_reset 0 set_flag entry_reset_used true
sequence entry_reset 0.17 move_player_to_spawn player
sequence entry_reset 0.17 add_counter resets 1
",
    )
    .unwrap();

    let camera = world.camera_for_profile("player_cam").unwrap();
    let controller = world.controller_profile("player").unwrap();
    let transition = world.transition("spawn_to_play").unwrap();
    let sequence = world.sequence("entry_reset").unwrap();

    assert_eq!(camera.pos, Vec3::new(0.0, 1.65, 5.0));
    assert_eq!(camera.yaw, 0.25);
    assert_eq!(camera.pitch, -0.16);
    assert_eq!(camera.fov_y, 70.0_f32.to_radians());
    assert_eq!(controller.config.body_size, Vec3::new(0.6, 1.65, 0.6));
    assert_eq!(controller.walk_speed, 4.0);
    assert_eq!(controller.sprint_speed, 6.5);
    assert_eq!(
        controller.first_person_controller().mouse_sensitivity,
        0.003
    );
    assert_eq!(transition.kind, WorldTransitionKind::Fade);
    assert_eq!(transition.duration, 0.35);
    assert_eq!(sequence.steps.len(), 4);
    assert_eq!(sequence.steps[2].time, 0.17);
    assert!(matches!(
        sequence.steps[2].command,
        WorldCommand::MovePlayerToSpawn { .. }
    ));
    assert!(matches!(
        sequence.steps[3].command,
        WorldCommand::AddCounter { .. }
    ));
}

#[test]
fn world_validation_reports_bad_profiles() {
    let world = World3D::parse(
        "\
camera player_cam missing_spawn -0.16 0 0.05 500
controller player 0 1.65 0.6 0 -0.05 0 6.5 5 14 0.003 1.65
transition spawn_to_play fade -0.35
sequence bad_sequence -0.1 start_transition spawn_to_play
trigger bad -1 0 -1 1 2 1 once set_camera_profile missing_camera
trigger bad -1 0 -1 1 2 1 once set_controller_profile missing_controller
trigger bad -1 0 -1 1 2 1 once start_transition missing_transition
trigger bad -1 0 -1 1 2 1 once run_sequence missing_sequence
trigger bad -1 0 -1 1 2 1 once move_player_to_spawn missing_spawn
trigger bad -1 0 -1 1 2 1 once if_flag ready true run_sequence missing_nested_sequence
",
    )
    .unwrap();

    let diagnostics = world.validate(&VisualAssetCatalog::default());

    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("missing spawn"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("invalid fov"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("non-positive body size"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("negative ground clearance"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("negative duration"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("negative step time"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("invalid movement settings"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("missing camera profile"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("missing controller profile"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("missing transition"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|err| err.contains("missing sequence"))
    );
}

#[test]
fn world_state_stores_typed_values() {
    let mut state = WorldState::new();

    state.set_flag("ready", true);
    assert!(state.flag("ready"));
    assert!(!state.flag("missing"));
    assert!(!state.toggle_flag("ready"));
    assert!(!state.flag("ready"));

    state.set_counter("switches", 1);
    assert_eq!(state.add_counter("switches", 2), 3);
    assert_eq!(state.counter("switches"), 3);
    assert_eq!(state.counter("missing"), 0);

    state.set_float("volume", 0.75);
    state.set_text("level", "entry");
    assert_eq!(state.float("volume"), Some(0.75));
    assert_eq!(state.text("level"), Some("entry"));
    assert_eq!(
        state.get("level"),
        Some(&WorldStateValue::Text("entry".to_string()))
    );
}

#[test]
fn runtime_state_conditions_gate_commands() {
    let world = WorldBuilder::new()
        .entity("crate", "crate", Transform3D::default())
        .trigger(WorldTrigger::new(
            "entry",
            Aabb::new(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
            [
                WorldCommand::IfFlag {
                    key: "switch_used".to_string(),
                    value: true,
                    command: Box::new(WorldCommand::SetEntityEnabled {
                        id: "crate".to_string(),
                        enabled: false,
                    }),
                },
                WorldCommand::SetFlag {
                    key: "switch_used".to_string(),
                    value: true,
                },
                WorldCommand::IfFlag {
                    key: "switch_used".to_string(),
                    value: true,
                    command: Box::new(WorldCommand::SetEntityEnabled {
                        id: "crate".to_string(),
                        enabled: false,
                    }),
                },
                WorldCommand::AddCounter {
                    key: "switches".to_string(),
                    delta: 1,
                },
                WorldCommand::IfCounterAtLeast {
                    key: "switches".to_string(),
                    value: 1,
                    command: Box::new(WorldCommand::ToggleFlag {
                        key: "door_open".to_string(),
                    }),
                },
            ],
        ))
        .build();
    let mut runtime = WorldRuntime::new(world);

    let events = runtime.triggers_at(Vec3::ZERO).unwrap();

    assert_eq!(events.len(), 4);
    assert!(runtime.state().flag("switch_used"));
    assert!(runtime.state().flag("door_open"));
    assert_eq!(runtime.state().counter("switches"), 1);
    assert!(!runtime.entity_enabled("crate"));
    assert!(matches!(events[0].command, WorldCommand::SetFlag { .. }));
    assert!(matches!(
        events[1].command,
        WorldCommand::SetEntityEnabled { .. }
    ));
}

#[test]
fn runtime_snapshot_round_trips_world_state() {
    let world = WorldBuilder::new()
        .entity("crate", "crate", Transform3D::default())
        .spawn("player", Vec3::new(0.0, 1.0, 2.0), 0.25)
        .light(
            "warm",
            PointLight {
                position: Vec3::ZERO,
                color: Color::WHITE,
                intensity: 1.0,
                radius: 4.0,
            },
        )
        .trigger(WorldTrigger {
            once: true,
            ..WorldTrigger::new(
                "entry",
                Aabb::new(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
                [WorldCommand::SetFlag {
                    key: "entered".to_string(),
                    value: true,
                }],
            )
        })
        .build();
    let mut runtime = WorldRuntime::new(world.clone());

    runtime
        .apply_command(&WorldCommand::SetEntityVisible {
            id: "crate".to_string(),
            visible: false,
        })
        .unwrap();
    runtime
        .apply_command(&WorldCommand::SetEntityEnabled {
            id: "crate".to_string(),
            enabled: false,
        })
        .unwrap();
    runtime
        .update_entity_transform(
            "crate",
            Transform3D {
                position: Vec3::new(1.0, 2.0, 3.0),
                rotation: Vec3::new(0.1, 0.2, 0.3),
                scale: Vec3::new(1.5, 1.0, 0.75),
            },
        )
        .unwrap();
    runtime
        .apply_command(&WorldCommand::SetSpawn {
            id: "player".to_string(),
            position: Vec3::new(4.0, 5.0, 6.0),
            yaw: 0.75,
        })
        .unwrap();
    runtime
        .apply_command(&WorldCommand::SetLightIntensity {
            id: "warm".to_string(),
            intensity: 2.5,
        })
        .unwrap();
    runtime.state_mut().set_flag("switch_used", true);
    runtime.state_mut().set_counter("switches", 2);
    runtime.state_mut().set_float("volume", 0.75);
    runtime.state_mut().set_text("level", "entry");
    assert_eq!(runtime.triggers_at(Vec3::ZERO).unwrap().len(), 1);

    let text = runtime.snapshot().to_text();
    let snapshot = WorldRuntimeSnapshot::from_text(&text).unwrap();
    let mut restored = WorldRuntime::from_snapshot(world, snapshot).unwrap();

    assert!(restored.state().flag("switch_used"));
    assert_eq!(restored.state().counter("switches"), 2);
    assert_eq!(restored.state().float("volume"), Some(0.75));
    assert_eq!(restored.state().text("level"), Some("entry"));
    assert!(!restored.entity_visible("crate"));
    assert!(!restored.entity_enabled("crate"));
    assert!(restored.triggers_at(Vec3::ZERO).unwrap().is_empty());
    assert_eq!(
        restored.entity("crate").unwrap().transform.position,
        Vec3::new(1.0, 2.0, 3.0)
    );
    assert_eq!(
        restored.world().spawn("player").unwrap().position,
        Vec3::new(4.0, 5.0, 6.0)
    );
    assert_eq!(restored.world().spawn("player").unwrap().yaw, 0.75);
    assert_eq!(restored.world().light("warm").unwrap().light.intensity, 2.5);
}

#[test]
fn runtime_snapshot_text_writes_version_and_reads_legacy_as_version_zero() {
    let current = WorldRuntimeSnapshot::default().to_text();
    let current = WorldRuntimeSnapshot::from_text(&current).unwrap();
    let legacy = WorldRuntimeSnapshot::from_text("flag switch_used true\n").unwrap();

    assert_eq!(current.version, WORLD_RUNTIME_SNAPSHOT_VERSION);
    assert_eq!(legacy.version, 0);
    assert!(legacy.state.flag("switch_used"));
}

#[test]
fn runtime_snapshot_migrator_rewrites_ids_and_state_keys() {
    let snapshot = WorldRuntimeSnapshot::from_text(
        "\
flag old_flag true
counter debug_counter 1
counter score 99
hidden old_crate
disabled old_crate
fired_trigger old_entry
entity_transform old_crate 1 2 3 0 0 0 1 1 1
spawn old_player 4 5 6 0.5
light old_lamp 3
",
    )
    .unwrap();
    let migrator = WorldSnapshotMigrator::new()
        .with_target_version(7)
        .rename_entity_id("old_crate", "crate")
        .rename_spawn_id("old_player", "player")
        .rename_light_id("old_lamp", "lamp")
        .rename_trigger_id("old_entry", "entry")
        .rename_state_key("old_flag", "switch_used")
        .delete_state_key("debug_counter")
        .clamp_counter_state("score", 0, 10);

    let (snapshot, report) = migrator.migrate(snapshot);

    assert_eq!(snapshot.version, 7);
    assert!(snapshot.state.flag("switch_used"));
    assert!(snapshot.state.get("old_flag").is_none());
    assert!(snapshot.state.get("debug_counter").is_none());
    assert_eq!(snapshot.state.counter("score"), 10);
    assert_eq!(snapshot.hidden_entities, vec!["crate"]);
    assert_eq!(snapshot.disabled_entities, vec!["crate"]);
    assert_eq!(snapshot.fired_triggers, vec!["entry"]);
    assert_eq!(snapshot.entities[0].id, "crate");
    assert_eq!(snapshot.spawns[0].id, "player");
    assert_eq!(snapshot.lights[0].id, "lamp");
    assert_eq!(report.source_version, 0);
    assert_eq!(report.target_version, 7);
    assert!(report.applied_steps.len() >= 7);
}

#[test]
fn runtime_snapshot_migrator_sanitizes_and_clamps_numbers() {
    let snapshot = WorldRuntimeSnapshot::from_text(
        "\
float volume NaN
entity_transform crate NaN 2 3 0 0 0 inf 1 1
spawn player 4 NaN 6 inf
light warm -4
light broken NaN
",
    )
    .unwrap();
    let migrator = WorldSnapshotMigrator::new()
        .sanitize_numbers()
        .clamp_float_state("volume", 0.0, 1.0, 0.5)
        .clamp_all_light_intensities(0.0, 2.0, 1.0);

    let (snapshot, report) = migrator.migrate(snapshot);

    assert_eq!(snapshot.state.float("volume"), Some(0.5));
    assert_eq!(snapshot.entities[0].transform.position.x, 0.0);
    assert_eq!(snapshot.entities[0].transform.scale.x, 1.0);
    assert_eq!(snapshot.spawns[0].position.y, 0.0);
    assert_eq!(snapshot.spawns[0].yaw, 0.0);
    assert_eq!(snapshot.lights[0].intensity, 0.0);
    assert_eq!(snapshot.lights[1].intensity, 0.0);
    assert!(
        report
            .applied_steps
            .iter()
            .any(|step| step.contains("sanitized"))
    );
}

#[test]
fn runtime_snapshot_restore_reports_missing_world_records() {
    let world = WorldBuilder::new().build();
    let snapshot = WorldRuntimeSnapshot::from_text("hidden crate\n").unwrap();
    let err = WorldRuntime::from_snapshot(world, snapshot).unwrap_err();

    assert!(err.contains("missing hidden entity"));
}

#[test]
fn runtime_tolerant_snapshot_restore_reports_skipped_records() {
    let world = WorldBuilder::new()
        .entity("crate", "crate", Transform3D::default())
        .spawn("player", Vec3::ZERO, 0.0)
        .light(
            "warm",
            PointLight {
                position: Vec3::ZERO,
                color: Color::WHITE,
                intensity: 1.0,
                radius: 4.0,
            },
        )
        .build();
    let snapshot = WorldRuntimeSnapshot::from_text(
        "\
flag switch_used true
hidden crate
hidden missing_crate
disabled crate
disabled missing_disabled
fired_trigger missing_trigger
entity_transform crate 1 2 3 0 0 0 1 1 1
entity_transform missing_entity 0 0 0 0 0 0 1 1 1
spawn player 4 5 6 0.5
spawn missing_spawn 0 0 0 0
light warm 2
light warm NaN
light missing_light 1
",
    )
    .unwrap();
    let mut runtime = WorldRuntime::new(world);

    let report = runtime.restore_snapshot_tolerant(snapshot);

    assert!(!report.is_ok());
    assert_eq!(report.restored_state_values, 1);
    assert_eq!(report.restored_hidden_entities, 1);
    assert_eq!(report.restored_disabled_entities, 1);
    assert_eq!(report.restored_entity_transforms, 1);
    assert_eq!(report.restored_spawns, 1);
    assert_eq!(report.restored_lights, 1);
    assert_eq!(report.missing_hidden_entities, vec!["missing_crate"]);
    assert_eq!(report.missing_disabled_entities, vec!["missing_disabled"]);
    assert_eq!(report.missing_fired_triggers, vec!["missing_trigger"]);
    assert_eq!(report.missing_entity_transforms, vec!["missing_entity"]);
    assert_eq!(report.missing_spawns, vec!["missing_spawn"]);
    assert_eq!(report.missing_lights, vec!["missing_light"]);
    assert_eq!(report.invalid_records.len(), 1);
    assert!(report.invalid_records[0].contains("non-finite intensity"));
    assert!(runtime.state().flag("switch_used"));
    assert!(!runtime.entity_visible("crate"));
    assert!(!runtime.entity_enabled("crate"));
    assert_eq!(
        runtime.entity("crate").unwrap().transform.position,
        Vec3::new(1.0, 2.0, 3.0)
    );
    assert_eq!(
        runtime.world().spawn("player").unwrap().position,
        Vec3::new(4.0, 5.0, 6.0)
    );
    assert_eq!(runtime.world().light("warm").unwrap().light.intensity, 2.0);
    assert!(report.warning_count() >= 6);
    assert!(report.warnings()[0].contains("missing"));
}

#[test]
fn runtime_reload_world_preserves_compatible_snapshot_records() {
    let old_world = WorldBuilder::new()
        .entity("crate", "crate", Transform3D::default())
        .entity("removed", "crate", Transform3D::default())
        .trigger(WorldTrigger {
            once: true,
            ..WorldTrigger::new(
                "entry",
                Aabb::new(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)),
                [WorldCommand::EmitSignal {
                    signal: "entered".to_string(),
                }],
            )
        })
        .build();
    let new_world = WorldBuilder::new()
        .entity("crate", "crate", Transform3D::default())
        .build();
    let mut runtime = WorldRuntime::new(old_world);
    runtime.state_mut().set_counter("switches", 3);
    runtime
        .apply_command(&WorldCommand::SetEntityVisible {
            id: "crate".to_string(),
            visible: false,
        })
        .unwrap();
    runtime
        .update_entity_transform(
            "crate",
            Transform3D::from_position(Vec3::new(2.0, 0.0, 0.0)),
        )
        .unwrap();
    runtime
        .update_entity_transform(
            "removed",
            Transform3D::from_position(Vec3::new(3.0, 0.0, 0.0)),
        )
        .unwrap();
    let _ = runtime.triggers_at(Vec3::new(0.5, 0.5, 0.5)).unwrap();

    let report = runtime.reload_world_preserving_snapshot(new_world);

    assert_eq!(runtime.state().counter("switches"), 3);
    assert!(!runtime.entity_visible("crate"));
    assert_eq!(
        runtime.entity("crate").unwrap().transform.position,
        Vec3::new(2.0, 0.0, 0.0)
    );
    assert_eq!(report.missing_entity_transforms, vec!["removed"]);
    assert_eq!(report.missing_fired_triggers, vec!["entry"]);
}

#[test]
fn world_save_store_persists_slots() {
    let root = stable_test_dir("save-store");
    let _ = remove_dir_all(&root);
    let store = WorldSaveStore::new(&root);
    let mut snapshot = WorldRuntimeSnapshot::default();
    snapshot.state.set_flag("switch_used", true);
    snapshot.state.set_counter("switches", 2);

    let slot = store.save_slot("quick", "Quick Save", &snapshot).unwrap();
    let loaded = store.load_slot("quick").unwrap();
    let slots = store.list_slots().unwrap();

    assert_eq!(slot.id, "quick");
    assert_eq!(loaded.label, "Quick Save");
    assert!(loaded.snapshot().unwrap().state.flag("switch_used"));
    assert_eq!(loaded.snapshot().unwrap().state.counter("switches"), 2);
    let (migrated, migration) = loaded
        .migrated_snapshot(&WorldSnapshotMigrator::new().with_target_version(2))
        .unwrap();
    assert_eq!(migrated.version, 2);
    assert_eq!(migration.source_version, WORLD_RUNTIME_SNAPSHOT_VERSION);
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].id, "quick");
    assert!(store.delete_slot("quick").unwrap());
    assert!(!store.delete_slot("quick").unwrap());
    assert!(store.list_slots().unwrap().is_empty());
    remove_dir_all(root).unwrap();
}

#[test]
fn storage_paths_resolve_world_save_dir() {
    let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-data")
        .join("lantern-world-storage-paths");
    let paths = StoragePaths::with_data_dir("LanternTest", &data_dir);

    assert_eq!(paths.app_id(), "LanternTest");
    assert_eq!(paths.world_save_dir(), data_dir.join("world_saves"));
}

#[test]
fn world_save_store_rejects_unsafe_slot_ids() {
    let root = stable_test_dir("save-bad-slot");
    let store = WorldSaveStore::new(root);
    let err = store
        .save_slot("../bad", "Bad", &WorldRuntimeSnapshot::default())
        .unwrap_err();

    assert!(err.contains("unsupported characters"));
}

#[test]
fn world_flow_consumes_authored_flow_commands() {
    let world = World3D::parse(
        "\
spawn player 0 1.65 5 0.25
camera player_cam player -0.16 70 0.05 500
controller player 0.6 1.65 0.6 0 0.05 4 6.5 5 14 0.003 1.65
transition spawn_to_play fade 0.4
sequence entry_reset 0 start_transition spawn_to_play
sequence entry_reset 0.2 set_camera_profile player_cam
sequence entry_reset 0.2 set_controller_profile player
sequence entry_reset 0.2 move_player_to_spawn player
trigger entry -1 0 -1 1 2 1 once run_sequence entry_reset
",
    )
    .unwrap();
    let mut runtime = WorldRuntime::new(world);
    let events = runtime.triggers_at(Vec3::ZERO).unwrap();
    let mut flow = WorldFlow::new();
    let flow_events = flow.apply_events(runtime.world(), &events).unwrap();

    assert_eq!(flow_events.len(), 1);
    assert_eq!(
        flow.active_sequences().collect::<Vec<_>>(),
        vec!["entry_reset"]
    );
    let sequence_events = flow.update_sequences(runtime.world(), 0.0).unwrap();
    assert_eq!(sequence_events.len(), 1);
    assert_eq!(sequence_events[0].kind, WorldEventKind::SequenceFired);
    let flow_events = flow
        .apply_events(runtime.world(), &sequence_events)
        .unwrap();
    assert_eq!(flow_events.len(), 1);
    assert_eq!(flow.transition().unwrap().id, "spawn_to_play");
    assert_eq!(flow.transition_alpha(), 0.0);

    let sequence_events = flow.update_sequences(runtime.world(), 0.19).unwrap();
    assert!(sequence_events.is_empty());
    let sequence_events = flow.update_sequences(runtime.world(), 0.01).unwrap();
    assert_eq!(sequence_events.len(), 3);
    let flow_events = flow
        .apply_events(runtime.world(), &sequence_events)
        .unwrap();
    assert_eq!(flow_events.len(), 3);
    assert_eq!(flow.active_camera_profile(), Some("player_cam"));
    assert_eq!(flow.active_controller_profile(), Some("player"));
    assert_eq!(
        flow.camera(runtime.world()).unwrap().unwrap().pos,
        Vec3::new(0.0, 1.65, 5.0)
    );
    assert_eq!(
        flow.controller_config(runtime.world()).unwrap().body_size,
        Vec3::new(0.6, 1.65, 0.6)
    );
    flow.update_transition(0.2);
    assert_eq!(flow.transition().unwrap().progress(), 0.5);
    assert_eq!(flow.transition_alpha(), 1.0);
    flow.update_transition(0.2);
    assert!(flow.transition().unwrap().finished());
    assert_eq!(flow.transition_alpha(), 0.0);
    assert_eq!(flow.take_player_spawn().as_deref(), Some("player"));
    assert!(flow.active_sequences().next().is_none());
    assert_eq!(flow.recent_events().len(), 5);
}

#[test]
fn world_parse_expands_prefabs() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let prefabs = WorldPrefabCatalog::parse(
        "\
prefab crate_box crate 1 1 1
prefab_tags crate_box prop pickup
prefab_collider crate_box visual
prefab_interactable crate_box use 2.5 emit_signal {id}_used
",
    )
    .unwrap();

    let world = World3D::parse_with_prefabs(
        "use_prefab crate_box crate_a 2 0.5 1 0 0 0 1 1 1\n",
        &prefabs,
        &visuals,
    )
    .unwrap();

    assert_eq!(
        world.entity("crate_a").unwrap().transform.position,
        Vec3::new(2.0, 0.5, 1.0)
    );
    assert!(world.entity_has_tag("crate_a", "pickup"));
    assert!(world.collider("crate_a").is_some());
    assert!(world.interactable("crate_a_use").is_some());
}

#[test]
fn world_parse_errors_name_record_type() {
    let err = World3D::parse("entity crate crate nope 0 0 0 0 0 1 1 1\n").unwrap_err();

    assert!(err.contains("'entity' record"));
}

#[test]
fn world_records_replace_matching_ids() {
    let mut world = World3D::parse("entity crate crate 0 0 0 0 0 0 1 1 1\n").unwrap();
    world.add_entity(WorldEntity {
        id: "crate".to_string(),
        visual: "crate".to_string(),
        transform: Transform3D::from_position(Vec3::new(2.0, 0.0, 0.0)),
        tags: Vec::new(),
    });

    assert_eq!(world.entities().len(), 1);
    assert_eq!(world.entity("crate").unwrap().transform.position.x, 2.0);
}

#[test]
fn world_builder_creates_records() {
    let world = WorldBuilder::new()
        .entity(
            "crate",
            "crate_visual",
            Transform3D::from_position(Vec3::new(1.0, 2.0, 3.0)),
        )
        .spawn("player", Vec3::new(0.0, 1.65, 4.0), 0.25)
        .light(
            "lamp",
            PointLight {
                position: Vec3::new(2.0, 3.0, 4.0),
                color: Color::WHITE,
                intensity: 2.0,
                radius: 8.0,
            },
        )
        .collider(
            "floor",
            Aabb::new(Vec3::new(-2.0, -0.1, -2.0), Vec3::new(2.0, 0.0, 2.0)),
        )
        .build();

    assert_eq!(world.entities().len(), 1);
    assert_eq!(world.spawns().len(), 1);
    assert_eq!(world.lights().len(), 1);
    assert_eq!(world.colliders().len(), 1);
    assert_eq!(World3D::builder().build().entities().len(), 0);
}

#[test]
fn world_builder_creates_interactions() {
    let world = WorldBuilder::new()
        .entity("switch", "crate", Transform3D::default())
        .entity("crate", "crate", Transform3D::default())
        .interactable(WorldInteractable::new(
            "switch_use",
            "switch",
            [WorldCommand::ToggleEntityVisible {
                id: "crate".to_string(),
            }],
        ))
        .trigger(WorldTrigger {
            once: true,
            ..WorldTrigger::new(
                "entry",
                Aabb::new(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
                [WorldCommand::SetEntityEnabled {
                    id: "crate".to_string(),
                    enabled: false,
                }],
            )
        })
        .build();

    assert_eq!(world.interactables().len(), 1);
    assert_eq!(world.triggers().len(), 1);
    assert_eq!(
        world.interactable_for_target("switch").unwrap().id,
        "switch_use"
    );
}

#[test]
fn world_builds_scene_from_visual_catalogs() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube crate_tex 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let materials =
        VisualMaterialCatalog::parse("crate crate_tex 255 255 255 0.24 0 0 0 0 0\n").unwrap();
    let mut textures = AssetRegistry::default();
    textures.insert_texture("crate_tex", TextureAsset::solid(2, 2, Color::WHITE));
    let world = World3D::parse("entity box crate 0 1 0 0 0 0 1 1 1\n").unwrap();

    let scene = world
        .build_scene(
            &visuals,
            &materials,
            &textures,
            VisualRenderConfig::default(),
        )
        .unwrap();

    assert_eq!(scene.instances().len(), 1);
}

#[test]
fn runtime_filters_and_updates_entities() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube crate_tex 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let materials =
        VisualMaterialCatalog::parse("crate crate_tex 255 255 255 0.24 0 0 0 0 0\n").unwrap();
    let mut textures = AssetRegistry::default();
    textures.insert_texture("crate_tex", TextureAsset::solid(2, 2, Color::WHITE));
    let world = WorldBuilder::new()
        .entity("near", "crate", Transform3D::from_position(Vec3::ZERO))
        .entity(
            "far",
            "crate",
            Transform3D::from_position(Vec3::new(10.0, 0.0, 0.0)),
        )
        .build();
    let mut runtime = WorldRuntime::new(world);

    runtime
        .update_entity_transform("far", Transform3D::from_position(Vec3::new(2.0, 0.0, 0.0)))
        .unwrap();
    assert_eq!(runtime.nearby_entities(Vec3::ZERO, 3.0).len(), 2);

    assert!(runtime.set_entity_visible("near", false));
    assert!(!runtime.entity_active("near"));
    let scene = runtime
        .build_scene(
            &visuals,
            &materials,
            &textures,
            VisualRenderConfig::default(),
        )
        .unwrap();
    assert_eq!(scene.instances().len(), 1);

    assert!(runtime.set_entity_enabled("far", false));
    assert_eq!(runtime.active_entities().count(), 0);
    assert!(!runtime.set_entity_enabled("missing", false));
}

#[test]
fn runtime_applies_interactions_and_triggers() {
    let world = WorldBuilder::new()
        .entity("switch", "crate", Transform3D::default())
        .entity("crate", "crate", Transform3D::default())
        .spawn("home", Vec3::new(3.0, 0.0, 0.0), 0.25)
        .light(
            "warm",
            PointLight {
                position: Vec3::ZERO,
                color: Color::WHITE,
                intensity: 1.0,
                radius: 4.0,
            },
        )
        .interactable(WorldInteractable::new(
            "switch_use",
            "switch",
            [
                WorldCommand::ToggleEntityVisible {
                    id: "crate".to_string(),
                },
                WorldCommand::TranslateEntity {
                    id: "switch".to_string(),
                    delta: Vec3::new(1.0, 0.0, 0.0),
                },
                WorldCommand::MoveEntityToSpawn {
                    id: "crate".to_string(),
                    spawn: "home".to_string(),
                },
                WorldCommand::SetLightIntensity {
                    id: "warm".to_string(),
                    intensity: 2.0,
                },
                WorldCommand::EmitSignal {
                    signal: "used".to_string(),
                },
            ],
        ))
        .trigger(WorldTrigger {
            once: true,
            ..WorldTrigger::new(
                "entry",
                Aabb::new(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)),
                [WorldCommand::SetEntityEnabled {
                    id: "crate".to_string(),
                    enabled: false,
                }],
            )
        })
        .build();
    let mut runtime = WorldRuntime::new(world);

    let events = runtime
        .interact_with_target("switch", Vec3::new(0.0, 0.0, 0.5))
        .unwrap();
    assert_eq!(events.len(), 5);
    assert_eq!(events[0].kind, WorldEventKind::InteractionFired);
    assert!(!runtime.entity_visible("crate"));
    assert_eq!(
        runtime.entity("switch").unwrap().transform.position,
        Vec3::new(1.0, 0.0, 0.0)
    );
    assert_eq!(
        runtime.entity("crate").unwrap().transform.position,
        Vec3::new(3.0, 0.0, 0.0)
    );
    assert_eq!(runtime.world().light("warm").unwrap().light.intensity, 2.0);

    let events = runtime.triggers_at(Vec3::ZERO).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, WorldEventKind::TriggerFired);
    assert!(!runtime.entity_enabled("crate"));
    assert!(runtime.triggers_at(Vec3::ZERO).unwrap().is_empty());
}

#[test]
fn runtime_entity_colliders_follow_active_entities() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let world = WorldBuilder::new()
        .entity("crate", "crate", Transform3D::from_position(Vec3::ZERO))
        .build();
    let mut runtime = WorldRuntime::new(world);

    runtime.sync_entity_colliders(&visuals).unwrap();
    let bounds = Aabb::from_center_size(Vec3::ZERO, Vec3::new(0.5, 0.5, 0.5));
    assert!(runtime.collides(bounds));
    assert!(runtime.entity_collider_bounds("crate").is_some());

    runtime.set_entity_visible("crate", false);
    assert!(!runtime.collides(bounds));
}

#[test]
fn world_reports_missing_visuals() {
    let visuals = VisualAssetCatalog::default();
    let world = World3D::parse("entity box missing 0 0 0 0 0 0 1 1 1\n").unwrap();

    let diagnostics = world.validate(&visuals);

    assert!(!diagnostics.is_ok());
    assert!(diagnostics.errors[0].contains("missing visual"));
}

#[test]
fn world_reports_bad_interaction_references() {
    let visuals = VisualAssetCatalog::default();
    let world = World3D::parse(
        "\
interactable use_missing missing 3 toggle_visible also_missing
trigger entry -1 0 -1 1 1 1 once set_light_intensity missing_light 1
",
    )
    .unwrap();

    let diagnostics = world.validate(&visuals);

    assert!(!diagnostics.is_ok());
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|error| error.contains("targets missing entity"))
    );
    assert!(
        diagnostics
            .errors
            .iter()
            .any(|error| error.contains("missing light"))
    );
}

#[test]
fn world_reload_reports_changed_files() {
    let path = stable_test_dir("world-reload").with_extension("txt");
    create_dir_all(path.parent().unwrap()).unwrap();
    let path_str = path.to_str().unwrap();
    write(
        &path,
        "entity crate crate 0 0 0 0 0 0 1 1 1\nspawn player 0 1 0 0\n",
    )
    .unwrap();
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let mut watcher = FileWatcher::new(&path).unwrap();

    assert!(
        World3D::reload_if_changed(path_str, &mut watcher, &visuals)
            .unwrap()
            .is_none()
    );
    sleep(Duration::from_millis(20));
    write(
        &path,
        "entity crate crate 1 0 0 0 0 0 1 1 1\nspawn player 0 1 0 0\n",
    )
    .unwrap();
    let world = World3D::reload_if_changed(path_str, &mut watcher, &visuals)
        .unwrap()
        .unwrap();

    assert_eq!(world.entity("crate").unwrap().transform.position.x, 1.0);
    remove_file(path).unwrap();
}

#[test]
fn world_load_validated_returns_diagnostics() {
    let path = stable_test_dir("world-invalid").with_extension("txt");
    create_dir_all(path.parent().unwrap()).unwrap();
    let path_str = path.to_str().unwrap();
    write(&path, "entity crate missing 0 0 0 0 0 0 1 1 1\n").unwrap();
    let visuals = VisualAssetCatalog::default();

    let err = World3D::load_validated(path_str, &visuals).unwrap_err();

    assert!(err.contains("missing visual"));
    remove_file(path).unwrap();
}

#[test]
fn world_ground_height_uses_topmost_collider() {
    let world = World3D::parse(
        "\
collider floor -5 -1 -5 5 0 5
collider platform -1 0 -1 1 2 1
",
    )
    .unwrap();

    assert_eq!(world.ground_height_at(0.0, 0.0, -10.0), 2.0);
    assert_eq!(world.ground_height_at(4.0, 4.0, -10.0), 0.0);
}

#[test]
fn controller_ground_query_does_not_climb_door_jambs() {
    let world =
        World3D::parse("collider floor -5 -0.2 -5 5 0 5\ncollider jamb -0.4 0 -0.4 0.4 3 0.4\n")
            .unwrap();

    assert_eq!(world.ground_height_at(0.0, 0.0, -10.0), 3.0);
    assert_eq!(
        world.reachable_ground_height_at(0.0, 0.0, 0.0, 0.36, -10.0),
        0.0
    );
}

#[test]
fn runtime_standing_support_accepts_a_landed_prop_but_not_empty_void() {
    let world = World3D::parse("collider floor -5 -0.2 -5 5 0 5\ncollider table -1 0 -1 1 0.8 1\n")
        .unwrap();
    let runtime = WorldRuntime::new(world);

    assert!(runtime.has_floor_support_at(3.0, 3.0, 0.0));
    assert!(!runtime.has_floor_support_at(0.0, 0.0, 0.8));
    assert!(runtime.has_floor_column_below_at(0.0, 0.0, 0.8));
    assert!(!runtime.has_floor_column_below_at(6.0, 6.0, 0.8));
    assert!(runtime.has_standing_support_at(0.0, 0.0, 0.8));
    assert!(!runtime.has_standing_support_at(6.0, 6.0, 0.0));
}

#[test]
fn world_controller_uses_floor_and_wall_colliders() {
    let mut world = World3D::default();
    world.add_collider(WorldCollider {
        id: "floor".to_string(),
        bounds: Aabb::new(Vec3::new(-4.0, -0.2, -4.0), Vec3::new(4.0, 0.0, 4.0)),
    });
    world.add_collider(WorldCollider {
        id: "wall".to_string(),
        bounds: Aabb::new(Vec3::new(-1.0, 0.0, -0.8), Vec3::new(1.0, 2.0, -0.2)),
    });
    let mut input = Input::default();
    input.set_key_down(Key::W, true);
    let mut camera = Camera3D {
        pos: Vec3::new(0.0, 1.65, 0.0),
        ..Camera3D::default()
    };
    let mut controller = FirstPersonController::default();

    update_first_person_in_world(
        &mut controller,
        &input,
        &mut camera,
        &world,
        0.1,
        WorldControllerConfig::default(),
    );

    assert_eq!(camera.pos.z, 0.0);
    assert_eq!(camera.pos.y, controller.eye_height);
}

#[test]
fn raycast_picks_nearest_world_target() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let mut world = WorldBuilder::new()
        .entity(
            "crate",
            "crate",
            Transform3D::from_position(Vec3::new(0.0, 0.0, -3.0)),
        )
        .collider(
            "wall",
            Aabb::new(Vec3::new(-1.0, -1.0, -6.0), Vec3::new(1.0, 1.0, -5.0)),
        )
        .build();
    let ray = Ray3::new(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0));

    let hit = raycast_world(&world, &visuals, ray, 10.0).unwrap().unwrap();
    assert_eq!(hit.kind, WorldRayHitKind::Entity);
    assert_eq!(hit.id, "crate");
    assert!((hit.distance - 2.5).abs() < 0.01);

    world.add_collider(WorldCollider {
        id: "near_wall".to_string(),
        bounds: Aabb::new(Vec3::new(-1.0, -1.0, -2.0), Vec3::new(1.0, 1.0, -1.0)),
    });
    let hit = raycast_world_colliders(&world, ray, 10.0).unwrap();
    assert_eq!(hit.kind, WorldRayHitKind::Collider);
    assert_eq!(hit.id, "near_wall");
    assert!((hit.point.z + 1.0).abs() < 0.01);
}

#[test]
fn selection_marker_uses_hit_point() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("marker cube marker_tex 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let materials =
        VisualMaterialCatalog::parse("marker marker_tex 255 245 120 0.4 255 220 80 0.5 0\n")
            .unwrap();
    let mut textures = AssetRegistry::default();
    textures.insert_texture("marker_tex", TextureAsset::solid(2, 2, Color::WHITE));
    let hit = super::WorldRayHit {
        id: "crate".to_string(),
        kind: WorldRayHitKind::Entity,
        distance: 2.0,
        point: Vec3::new(1.0, 2.0, 3.0),
        bounds: Aabb::from_center_size(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)),
    };

    let transform = selection_marker_transform(&hit, 0.25);
    let marker = build_world_selection_marker(
        &hit,
        "marker",
        &visuals,
        &materials,
        &textures,
        VisualRenderConfig::default(),
        0.25,
    )
    .unwrap();

    assert_eq!(transform.position, hit.point);
    assert_eq!(marker.transform.position, hit.point);
    assert_eq!(marker.transform.scale, Vec3::new(0.25, 0.25, 0.25));
}

#[test]
fn debug_overlay_draws_visible_world_boxes() {
    let world = WorldBuilder::new()
        .entity(
            "crate",
            "crate",
            Transform3D::from_position(Vec3::new(0.0, 0.0, -4.0)),
        )
        .collider(
            "wall",
            Aabb::new(Vec3::new(-1.0, -1.0, -5.0), Vec3::new(1.0, 1.0, -4.0)),
        )
        .trigger(WorldTrigger::new(
            "entry",
            Aabb::new(Vec3::new(-0.5, -0.5, -3.5), Vec3::new(0.5, 0.5, -3.0)),
            [WorldCommand::EmitSignal {
                signal: "entry".to_string(),
            }],
        ))
        .build();
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 1 1 1\n").unwrap(),
        "",
    )
    .unwrap();
    let mut runtime = WorldRuntime::new(world);
    runtime.sync_entity_colliders(&visuals).unwrap();
    let camera = Camera3D::default();
    let mut frame = Frame::new(80, 60);

    let stats = draw_world_debug_overlay(
        &mut frame,
        &runtime,
        camera.view_projection(80.0 / 60.0),
        None,
        WorldDebugOverlayConfig::default(),
    );

    assert!(stats.boxes >= 3);
    assert!(stats.lines > 0);
    assert!(frame.pixels().iter().any(|pixel| *pixel != 0));
}

#[test]
fn debug_overlay_skips_boxes_behind_camera() {
    let world = WorldBuilder::new()
        .collider(
            "behind",
            Aabb::new(Vec3::new(-1.0, -1.0, 4.0), Vec3::new(1.0, 1.0, 5.0)),
        )
        .build();
    let runtime = WorldRuntime::new(world);
    let camera = Camera3D::default();
    let mut frame = Frame::new(80, 60);

    let stats = draw_world_debug_overlay(
        &mut frame,
        &runtime,
        camera.view_projection(80.0 / 60.0),
        None,
        WorldDebugOverlayConfig::default(),
    );

    assert_eq!(stats.boxes, 0);
    assert_eq!(stats.lines, 0);
}

#[test]
fn camera_center_ray_uses_camera_forward() {
    let camera = Camera3D {
        pos: Vec3::new(1.0, 2.0, 3.0),
        yaw: std::f32::consts::FRAC_PI_2,
        ..Camera3D::default()
    };

    let ray = camera_center_ray(camera);

    assert_eq!(ray.origin, camera.pos);
    assert!(ray.dir.x > 0.99);
}

#[test]
fn scatter_entities_are_deterministic_and_grounded() {
    let config = ScatterConfig {
        min_scale: 0.5,
        max_scale: 1.5,
        ..ScatterConfig::new(3, ScatterArea::new(-2.0, 2.0, -2.0, 2.0), 42)
    };
    let a = scatter_world_entities("tree", "pine", config, |x, z| x + z);
    let b = scatter_world_entities("tree", "pine", config, |x, z| x + z);

    assert_eq!(a, b);
    assert_eq!(a.len(), 3);
    assert!(
        (a[0].transform.position.y - (a[0].transform.position.x + a[0].transform.position.z)).abs()
            < 0.001
    );
}

#[test]
fn collider_for_entity_uses_visual_bounds() {
    let visuals = VisualAssetCatalog::from_manifest(
        &VisualManifest::parse("crate cube - 255 255 255 2 3 4\n").unwrap(),
        "",
    )
    .unwrap();
    let entity = WorldEntity {
        id: "box".to_string(),
        visual: "crate".to_string(),
        transform: Transform3D::from_position(Vec3::new(1.0, 2.0, 3.0)),
        tags: Vec::new(),
    };

    let collider = collider_for_entity(&entity, visuals.find("crate").unwrap());

    assert!(collider.bounds.contains(Vec3::new(0.0, 0.5, 1.0)));
    assert!(collider.bounds.contains(Vec3::new(2.0, 3.5, 5.0)));
}

#[test]
fn animation_helpers_adjust_transforms_and_lights() {
    let transform = Transform3D::default();
    let bobbed = bob_transform(
        transform,
        0.25,
        BobAnimation {
            amplitude: 2.0,
            frequency: 1.0,
            phase: 0.0,
        },
    );
    let spun = spin_transform(
        transform,
        2.0,
        SpinAnimation {
            axis: Vec3::Y,
            radians_per_second: 0.5,
        },
    );
    let light = flicker_light(
        PointLight {
            position: Vec3::ZERO,
            color: Color::WHITE,
            intensity: 1.0,
            radius: 5.0,
        },
        0.25,
        FlickerAnimation {
            base_intensity: 1.0,
            amplitude: 0.5,
            frequency: 1.0,
            phase: 0.0,
        },
    );

    assert!(bobbed.position.y > 1.9);
    assert_eq!(spun.rotation.y, 1.0);
    assert!(light.intensity > 1.4);
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}
