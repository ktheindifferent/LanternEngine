use lantern_engine::prelude::*;

const WORLD_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/assets/world_demo.txt"
);
const VISUALS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/assets/visuals.txt");
const MATERIALS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/assets/materials.txt");
const TEXTURES_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/assets/textures.txt");
const PREFABS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/assets/prefabs.txt");
const ENVIRONMENT_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/assets/environment.txt"
);
const LEVEL_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/assets/level.txt");
const SAVE_SLOT: &str = "quick";
const CAMERA_PROFILE: &str = "player_cam";
const CONTROLLER_PROFILE: &str = "player";

#[derive(Clone, Copy, PartialEq)]
enum DemoAction {
    Interact,
    DebugOverlay,
    ReloadWorld,
    Console,
    SaveSnapshot,
    LoadSnapshot,
}

struct Demo {
    renderer: Renderer3D,
    terrain: Option<Mesh>,
    static_meshes: Vec<WorldStaticMesh>,
    bundle: WorldAssetBundle,
    world: WorldRuntime,
    saves: WorldSaveStore,
    flow: WorldFlow,
    camera: Camera3D,
    controller: FirstPersonController,
    controller_config: WorldControllerConfig,
    actions: ActionMap<DemoAction>,
    picked: Option<WorldRayHit>,
    debug_overlay: bool,
    console_visible: bool,
    console: DeveloperConsole,
    validation_errors: Vec<String>,
    last_dt: f32,
    time: f32,
}

impl Demo {
    fn new(width: usize, height: usize) -> Self {
        let bundle = load_bundle().unwrap();
        let flow = WorldFlow::with_profiles(CAMERA_PROFILE, CONTROLLER_PROFILE);
        let camera = flow.camera(&bundle.world).unwrap().unwrap();
        let controller_config = flow.controller_config(&bundle.world).unwrap_or_default();
        let controller = flow
            .first_person_controller(&bundle.world)
            .unwrap_or_default();
        let mut console = DeveloperConsole::new(12);
        console.push("asset bundle loaded");
        let saves = WorldSaveStore::for_app("LanternEngineSdl3Demo").unwrap();
        console.push(format!("save dir {}", saves.root().display()));
        let mut world = WorldRuntime::new(bundle.world.clone());
        let _ = world.sync_entity_colliders(&bundle.visuals);
        let (terrain, static_meshes) = build_level_render_assets(&bundle);

        Self {
            renderer: Renderer3D::new(width, height),
            terrain,
            static_meshes,
            bundle,
            world,
            saves,
            flow,
            camera,
            controller,
            controller_config,
            actions: ActionMap::new_buttons([
                ButtonBinding::key(DemoAction::Interact, Key::E),
                ButtonBinding::mouse(DemoAction::Interact, MouseButton::Left),
                ButtonBinding::key(DemoAction::DebugOverlay, Key::F),
                ButtonBinding::key(DemoAction::ReloadWorld, Key::R),
                ButtonBinding::key(DemoAction::Console, Key::Tab),
                ButtonBinding::key(DemoAction::SaveSnapshot, Key::K),
                ButtonBinding::key(DemoAction::LoadSnapshot, Key::L),
            ]),
            picked: None,
            debug_overlay: false,
            console_visible: true,
            console,
            validation_errors: Vec::new(),
            last_dt: 0.0,
            time: 0.0,
        }
    }

    fn reload_world(&mut self, reason: &str) {
        match self.bundle.reload_with_report() {
            Ok(asset_report) => {
                let report = self
                    .world
                    .reload_world_preserving_snapshot(self.bundle.world.clone());
                let _ = self.world.sync_entity_colliders(&self.bundle.visuals);
                (self.terrain, self.static_meshes) = build_level_render_assets(&self.bundle);
                self.validation_errors.clear();
                self.console
                    .push(format!("asset bundle reloaded: {reason}"));
                self.record_asset_report("asset reload", &asset_report);
                self.record_restore_report("reload restore", &report);
            }
            Err(err) => {
                self.validation_errors = err.lines().map(str::to_string).collect();
                if self.validation_errors.is_empty() {
                    self.validation_errors.push(err);
                }
                self.console
                    .push(format!("asset bundle reload failed: {reason}"));
            }
        }
    }

    fn record_events(&mut self, events: Vec<WorldEvent>) {
        let flow_events = match self.flow.apply_events(self.world.world(), &events) {
            Ok(flow_events) => flow_events,
            Err(err) => {
                self.console.push(format!("flow error: {err}"));
                Vec::new()
            }
        };
        for event in events {
            self.console.push(format_world_event(&event));
        }
        self.apply_flow_events(&flow_events);
    }
}

impl Game for Demo {
    fn update(&mut self, input: &Input, _audio: &mut Audio, control: &mut EngineControl, dt: f32) {
        self.last_dt = dt;
        self.time += dt;
        self.flow.update_transition(dt);
        match self.flow.update_sequences(self.world.world(), dt) {
            Ok(events) => self.apply_sequence_events(events),
            Err(err) => self.console.push(format!("sequence error: {err}")),
        }
        self.flow.clear_finished_transition();
        if input.pressed(Key::Escape) {
            control.quit();
        }
        if self.actions.pressed(input, DemoAction::DebugOverlay) {
            self.debug_overlay = !self.debug_overlay;
        }
        if self.actions.pressed(input, DemoAction::Console) {
            self.console_visible = !self.console_visible;
        }
        if self.actions.pressed(input, DemoAction::ReloadWorld) {
            self.reload_world("manual");
        } else if self.actions.pressed(input, DemoAction::SaveSnapshot) {
            self.save_snapshot();
        } else if self.actions.pressed(input, DemoAction::LoadSnapshot) {
            self.load_snapshot();
        } else {
            match self.bundle.reload_if_changed_with_report() {
                Ok(asset_report) if asset_report.changed() => {
                    let report = self
                        .world
                        .reload_world_preserving_snapshot(self.bundle.world.clone());
                    let _ = self.world.sync_entity_colliders(&self.bundle.visuals);
                    (self.terrain, self.static_meshes) = build_level_render_assets(&self.bundle);
                    self.validation_errors.clear();
                    self.console.push("asset bundle reloaded: file changed");
                    self.record_asset_report("asset reload", &asset_report);
                    self.record_restore_report("reload restore", &report);
                }
                Ok(_) => {}
                Err(err) => {
                    self.validation_errors = err.lines().map(str::to_string).collect();
                    if self.validation_errors.is_empty() {
                        self.validation_errors.push(err);
                    }
                    self.console
                        .push("asset bundle reload failed: file changed");
                }
            }
        }

        let base = Transform3D::from_position(Vec3::new(0.0, 0.65, 0.0));
        let mut crate_transform = spin_transform(
            base,
            self.time,
            SpinAnimation {
                axis: Vec3::new(0.35, 1.0, 0.0),
                radians_per_second: 1.0,
            },
        );
        crate_transform = bob_transform(
            crate_transform,
            self.time,
            BobAnimation {
                amplitude: 0.08,
                frequency: 1.0,
                phase: 0.0,
            },
        );
        let _ = self.world.update_entity_transform("crate", crate_transform);
        let _ = self.world.sync_entity_colliders(&self.bundle.visuals);

        self.world.update_first_person(
            &mut self.controller,
            input,
            &mut self.camera,
            dt,
            self.controller_config,
        );

        let ray = camera_center_ray(self.camera);
        self.picked = self
            .world
            .raycast(&self.bundle.visuals, ray, 6.0)
            .unwrap_or(None);
        if self.actions.pressed(input, DemoAction::Interact) {
            if let Some(hit) = &self.picked {
                if hit.kind == WorldRayHitKind::Entity {
                    if let Ok(events) = self.world.interact_with_target(&hit.id, self.camera.pos) {
                        self.record_events(events);
                    }
                }
            }
        }
        if let Ok(events) = self.world.triggers_at(self.camera.pos) {
            self.record_events(events);
        }
    }

    fn render(&mut self, frame: &mut Frame) {
        let atmosphere = self.bundle.environment.atmosphere;
        atmosphere.draw_background(frame);
        self.renderer.begin(frame);

        let vp = self
            .camera
            .view_projection(frame.width() as f32 / frame.height() as f32);
        let light = self.bundle.environment.light;
        let mut point_lights = self.world.world().point_lights();
        if let Some(point) = point_lights.first_mut() {
            *point = flicker_light(
                *point,
                self.time,
                FlickerAnimation {
                    base_intensity: 1.4,
                    amplitude: 0.35,
                    frequency: 1.7,
                    phase: 0.0,
                },
            );
        }

        if let Some(terrain) = &self.terrain {
            self.renderer.draw_mesh_material(
                frame,
                terrain,
                Mat4::IDENTITY,
                vp,
                &Material {
                    albedo: self.terrain_albedo(),
                    light,
                    point_lights: &point_lights,
                    fog: Some(atmosphere.fog),
                    ..Material::default()
                },
            );
        }
        for static_mesh in &self.static_meshes {
            self.renderer.draw_mesh_material(
                frame,
                &static_mesh.mesh,
                static_mesh.transform.matrix(),
                vp,
                &Material {
                    albedo: static_mesh.color,
                    light,
                    point_lights: &point_lights,
                    fog: Some(atmosphere.fog),
                    ..Material::default()
                },
            );
        }
        if let Some(level) = &self.bundle.level {
            let static_visual_scene = level
                .build_static_visual_scene(
                    &self.bundle.visuals,
                    &self.bundle.materials,
                    &self.bundle.textures,
                    VisualRenderConfig {
                        light,
                        ..default_world_render_config(&point_lights, Some(atmosphere.fog))
                    },
                )
                .unwrap();
            self.renderer.draw_scene(frame, &static_visual_scene, vp);
        }

        let scene = self
            .world
            .build_scene(
                &self.bundle.visuals,
                &self.bundle.materials,
                &self.bundle.textures,
                VisualRenderConfig {
                    light,
                    ..default_world_render_config(&point_lights, Some(atmosphere.fog))
                },
            )
            .unwrap();
        self.renderer.set_options(RenderOptions {
            backface_culling: false,
            perspective_correct: true,
            frustum_culling: true,
            depth_clipping: true,
        });
        self.renderer.draw_scene(frame, &scene, vp);

        if let Some(hit) = &self.picked {
            let marker = build_world_selection_marker(
                hit,
                "marker",
                &self.bundle.visuals,
                &self.bundle.materials,
                &self.bundle.textures,
                VisualRenderConfig {
                    texture_filter: TextureFilter::Nearest,
                    light,
                    point_lights: &point_lights,
                    fog: Some(atmosphere.fog),
                    ..VisualRenderConfig::default()
                },
                0.7,
            )
            .unwrap();
            let mut marker_scene = Scene3D::new();
            marker_scene.add(marker);
            self.renderer.draw_scene(frame, &marker_scene, vp);
        }

        let overlay_stats = if self.debug_overlay {
            Some(draw_world_debug_overlay(
                frame,
                &self.world,
                vp,
                self.picked.as_ref(),
                WorldDebugOverlayConfig::default(),
            ))
        } else {
            None
        };

        let cx = frame.width() as i32 / 2;
        let cy = frame.height() as i32 / 2;
        let crosshair = if self.picked.is_some() {
            Color::rgb(255, 230, 90)
        } else {
            Color::rgb(230, 235, 230)
        };
        frame.line(cx - 5, cy, cx - 2, cy, crosshair);
        frame.line(cx + 2, cy, cx + 5, cy, crosshair);
        frame.line(cx, cy - 5, cx, cy - 2, crosshair);
        frame.line(cx, cy + 2, cx, cy + 5, crosshair);

        if let Some(hit) = &self.picked {
            draw_text(
                frame,
                6,
                6,
                &format!("target: {}", hit.id),
                Color::rgb(255, 245, 160),
            );
        } else {
            draw_text(frame, 6, 6, "Lantern SDL3 demo", Color::WHITE);
        }
        if let Some(stats) = overlay_stats {
            draw_text(
                frame,
                6,
                16,
                &format!("debug boxes: {} lines: {}", stats.boxes, stats.lines),
                Color::rgb(160, 235, 255),
            );
        }
        let transition_alpha = self.flow.transition_alpha();
        if transition_alpha > 0.0 {
            frame.fade(Color::BLACK, transition_alpha);
        }
        if self.console_visible || !self.validation_errors.is_empty() {
            let console_lines = self.console_lines(overlay_stats);
            draw_developer_console_overlay(
                frame,
                &console_lines,
                DeveloperConsoleConfig {
                    x: 6,
                    y: 28,
                    width: 228,
                    max_lines: 12,
                    ..DeveloperConsoleConfig::default()
                },
            );
        }
    }
}

impl Demo {
    fn console_lines(&self, overlay_stats: Option<WorldDebugOverlayStats>) -> Vec<String> {
        let fps = if self.last_dt > 0.0001 {
            1.0 / self.last_dt
        } else {
            0.0
        };
        let picked = self.picked.as_ref().map_or("-", |hit| hit.id.as_str());
        let mut lines = vec![
            format!("fps {:.0} dt {:.2}ms", fps, self.last_dt * 1000.0),
            format!(
                "camera {:.2} {:.2} {:.2} yaw {:.2}",
                self.camera.pos.x, self.camera.pos.y, self.camera.pos.z, self.camera.yaw
            ),
            format!(
                "profiles cam {} ctrl {}",
                self.flow.active_camera_profile().unwrap_or("-"),
                self.flow.active_controller_profile().unwrap_or("-")
            ),
            format!(
                "state switch_used {} reset_used {} switches {}",
                self.world.state().flag("switch_used"),
                self.world.state().flag("entry_reset_used"),
                self.world.state().counter("switches")
            ),
            format!("picked {picked}"),
        ];
        if let Some(transition) = self.flow.transition() {
            lines.push(format!(
                "transition {} {:.0}% alpha {:.2}",
                transition.id,
                transition.progress() * 100.0,
                transition.alpha()
            ));
        }
        if let Some(stats) = overlay_stats {
            lines.push(format!(
                "overlay boxes {} lines {}",
                stats.boxes, stats.lines
            ));
        }
        for error in &self.validation_errors {
            lines.push(format!("error {error}"));
        }
        lines.extend(self.console.lines().rev().take(6).map(str::to_string));
        lines
    }

    fn terrain_albedo(&self) -> Color {
        self.bundle
            .level
            .as_ref()
            .and_then(|level| level.terrain.map(|terrain| terrain.color))
            .unwrap_or(self.bundle.environment.terrain_albedo)
    }

    fn apply_flow_events(&mut self, flow_events: &[WorldFlowEvent]) {
        for event in flow_events {
            match &event.command {
                WorldCommand::SetCameraProfile { .. } => {
                    if let Ok(Some(camera)) = self.flow.camera(self.world.world()) {
                        self.camera = camera;
                    }
                }
                WorldCommand::SetControllerProfile { .. } => {
                    self.controller_config = self
                        .flow
                        .controller_config(self.world.world())
                        .unwrap_or_default();
                    self.controller = self
                        .flow
                        .first_person_controller(self.world.world())
                        .unwrap_or_default();
                }
                WorldCommand::MovePlayerToSpawn { .. } => {
                    if let Some(spawn_id) = self.flow.take_player_spawn() {
                        if let Some(spawn) = self.world.world().spawn(&spawn_id) {
                            self.camera.pos = spawn.position;
                            self.camera.yaw = spawn.yaw;
                        }
                    }
                }
                WorldCommand::StartTransition { .. } => {}
                WorldCommand::RunSequence { .. } => {}
                _ => {}
            }
        }
    }

    fn apply_sequence_events(&mut self, events: Vec<WorldEvent>) {
        let mut applied = Vec::new();
        for event in events {
            match self.world.apply_command(&event.command) {
                Ok(Some(mut applied_event)) => {
                    applied_event.kind = event.kind;
                    applied_event.source = event.source;
                    applied.push(applied_event);
                }
                Ok(None) => {}
                Err(err) => self.console.push(format!("sequence error: {err}")),
            }
        }
        self.record_events(applied);
    }

    fn save_snapshot(&mut self) {
        let snapshot = self.world.snapshot();
        match self.saves.save_slot(SAVE_SLOT, "Quick Save", &snapshot) {
            Ok(slot) => self
                .console
                .push(format!("slot {} saved at {}", slot.id, slot.updated_at)),
            Err(err) => self.console.push(format!("snapshot save failed: {err}")),
        }
    }

    fn load_snapshot(&mut self) {
        let migrator = WorldSnapshotMigrator::new().sanitize_numbers();
        match self.saves.load_slot(SAVE_SLOT).and_then(|slot| {
            slot.migrated_snapshot(&migrator)
                .map_err(|err| format!("snapshot migration failed: {err}"))
        }) {
            Ok((snapshot, migration)) => {
                self.record_migration_report("slot migration", &migration);
                let report = self.world.restore_snapshot_tolerant(snapshot);
                let _ = self.world.sync_entity_colliders(&self.bundle.visuals);
                self.console.push(format!("slot {SAVE_SLOT} loaded"));
                self.record_restore_report("slot restore", &report);
            }
            Err(err) => self.console.push(format!("snapshot load failed: {err}")),
        }
    }

    fn record_restore_report(&mut self, label: &str, report: &WorldSnapshotRestoreReport) {
        self.console.push(format!(
            "{label}: restored {} warnings {}",
            report.restored_records(),
            report.warning_count()
        ));
        for warning in report.warnings().into_iter().take(4) {
            self.console.push(format!("{label}: {warning}"));
        }
    }

    fn record_migration_report(&mut self, label: &str, report: &WorldSnapshotMigrationReport) {
        if report.is_empty() {
            return;
        }
        self.console.push(format!(
            "{label}: version {} -> {} steps {}",
            report.source_version,
            report.target_version,
            report.applied_steps.len()
        ));
        for note in report
            .notes
            .iter()
            .chain(report.applied_steps.iter())
            .take(4)
        {
            self.console.push(format!("{label}: {note}"));
        }
    }

    fn record_asset_report(&mut self, label: &str, report: &WorldAssetDependencyReport) {
        if report.changed() {
            self.console.push(format!(
                "{label}: changed files {}",
                report.changed_files.len()
            ));
            for path in report.changed_files.iter().take(3) {
                self.console.push(format!("{label}: {}", path.display()));
            }
        }
        if !report.is_ok() {
            self.console.push(format!(
                "{label}: dependency errors {}",
                report.error_count()
            ));
            for error in report.errors().into_iter().take(4) {
                self.console.push(format!("{label}: {error}"));
            }
        }
    }
}

fn load_bundle() -> Result<WorldAssetBundle, String> {
    WorldAssetBundle::load(
        WorldAssetBundlePaths::new(WORLD_PATH, VISUALS_PATH, MATERIALS_PATH, TEXTURES_PATH)
            .with_prefabs(PREFABS_PATH)
            .with_environment(ENVIRONMENT_PATH)
            .with_level(LEVEL_PATH),
    )
}

fn build_level_render_assets(bundle: &WorldAssetBundle) -> (Option<Mesh>, Vec<WorldStaticMesh>) {
    bundle.level.as_ref().map_or_else(
        || (None, Vec::new()),
        |level| (level.build_terrain_mesh(), level.static_meshes()),
    )
}

fn format_world_event(event: &WorldEvent) -> String {
    let source = if event.source.is_empty() {
        "command"
    } else {
        event.source.as_str()
    };
    match &event.command {
        WorldCommand::EmitSignal { signal } => format!("{source}: signal {signal}"),
        WorldCommand::PlaySound { id } => format!("{source}: sound {id}"),
        WorldCommand::ToggleEntityVisible { id } => format!("{source}: toggle visible {id}"),
        WorldCommand::SetEntityVisible { id, visible } => {
            format!("{source}: visible {id} {visible}")
        }
        WorldCommand::SetEntityEnabled { id, enabled } => {
            format!("{source}: enabled {id} {enabled}")
        }
        WorldCommand::ToggleEntityEnabled { id } => format!("{source}: toggle enabled {id}"),
        WorldCommand::SetEntityTransform { id, .. } => format!("{source}: transform {id}"),
        WorldCommand::TranslateEntity { id, .. } => format!("{source}: translate {id}"),
        WorldCommand::MoveEntityToSpawn { id, spawn } => {
            format!("{source}: move {id} to {spawn}")
        }
        WorldCommand::SetLightIntensity { id, intensity } => {
            format!("{source}: light {id} {intensity:.2}")
        }
        WorldCommand::SetSpawn { id, .. } => format!("{source}: set spawn {id}"),
        WorldCommand::SetCameraProfile { id } => format!("{source}: camera profile {id}"),
        WorldCommand::SetControllerProfile { id } => format!("{source}: controller profile {id}"),
        WorldCommand::StartTransition { id } => format!("{source}: transition {id}"),
        WorldCommand::RunSequence { id } => format!("{source}: sequence {id}"),
        WorldCommand::MovePlayerToSpawn { spawn } => format!("{source}: player spawn {spawn}"),
        WorldCommand::SetFlag { key, value } => format!("{source}: flag {key} {value}"),
        WorldCommand::ToggleFlag { key } => format!("{source}: toggle flag {key}"),
        WorldCommand::SetCounter { key, value } => format!("{source}: counter {key} {value}"),
        WorldCommand::AddCounter { key, delta } => format!("{source}: counter {key} +{delta}"),
        WorldCommand::IfFlag { key, value, .. } => format!("{source}: if flag {key} {value}"),
        WorldCommand::IfCounterAtLeast { key, value, .. } => {
            format!("{source}: if counter {key} >= {value}")
        }
    }
}

fn main() -> Result<(), String> {
    let mut config = EngineConfig::new("Lantern SDL3 Demo", 320, 180);
    config.scale = 4;
    config.capture_mouse = true;
    config.target_fps = Some(60);
    config.startup_capture_path = std::env::var("LANTERN_CAPTURE_FRAME").ok();

    let mut engine = Engine::from_config(config)?;
    let mut demo = Demo::new(320, 180);
    engine.run(&mut demo)
}
