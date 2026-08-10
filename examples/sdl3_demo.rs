use lantern_engine::prelude::*;

const WORLD_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/assets/world_demo.txt"
);

#[derive(Clone, Copy, PartialEq)]
enum DemoAction {
    Interact,
    DebugOverlay,
    ReloadWorld,
    Console,
}

struct Demo {
    renderer: Renderer3D,
    terrain: Mesh,
    visuals: VisualAssetCatalog,
    materials: VisualMaterialCatalog,
    textures: AssetRegistry,
    world: WorldRuntime,
    camera: Camera3D,
    controller: FirstPersonController,
    actions: ActionMap<DemoAction>,
    picked: Option<WorldRayHit>,
    debug_overlay: bool,
    console_visible: bool,
    console: DeveloperConsole,
    world_watcher: FileWatcher,
    validation_errors: Vec<String>,
    last_dt: f32,
    time: f32,
}

impl Demo {
    fn new(width: usize, height: usize) -> Self {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse(
                "\
crate cube crate_tex 255 255 255 1 1 1
switch cube switch_tex 255 255 255 0.45 0.45 0.45
marker cube marker_tex 255 255 255 0.18 0.18 0.18
",
            )
            .unwrap(),
            "",
        )
        .unwrap();
        let materials = VisualMaterialCatalog::parse(
            "\
crate crate_tex 255 255 255 0.24 0 0 0 0 0
switch switch_tex 180 230 255 0.35 60 120 255 0.25 0
marker marker_tex 255 245 120 0.45 255 220 90 0.8 0
",
        )
        .unwrap();
        let mut textures = AssetRegistry::default();
        textures.insert_texture(
            "crate_tex",
            TextureAsset::checkerboard(
                16,
                16,
                4,
                Color::rgb(190, 80, 52),
                Color::rgb(235, 170, 90),
            ),
        );
        textures.insert_texture(
            "switch_tex",
            TextureAsset::checkerboard(
                16,
                16,
                4,
                Color::rgb(50, 90, 125),
                Color::rgb(120, 220, 250),
            ),
        );
        textures.insert_texture(
            "marker_tex",
            TextureAsset::solid(4, 4, Color::rgb(255, 245, 120)),
        );
        let world = World3D::load_validated(WORLD_PATH, &visuals).unwrap();
        let spawn = world.spawn("player").unwrap();
        let spawn_position = spawn.position;
        let spawn_yaw = spawn.yaw;
        let mut console = DeveloperConsole::new(12);
        console.push("world loaded");

        Self {
            renderer: Renderer3D::new(width, height),
            terrain: build_terrain_patch(
                TerrainPatchConfig::square(-8, -8, 16, 0.5),
                |x, z| ((x as f32 * 0.45).sin() + (z as f32 * 0.35).cos()) * 0.12,
                |_, _| Color::rgb(80, 110, 72),
            ),
            visuals,
            materials,
            textures,
            world: WorldRuntime::new(world),
            camera: Camera3D {
                pos: spawn_position,
                yaw: spawn_yaw,
                pitch: -0.16,
                ..Camera3D::default()
            },
            controller: FirstPersonController::default(),
            actions: ActionMap::new_buttons([
                ButtonBinding::key(DemoAction::Interact, Key::E),
                ButtonBinding::mouse(DemoAction::Interact, MouseButton::Left),
                ButtonBinding::key(DemoAction::DebugOverlay, Key::F),
                ButtonBinding::key(DemoAction::ReloadWorld, Key::R),
                ButtonBinding::key(DemoAction::Console, Key::Tab),
            ]),
            picked: None,
            debug_overlay: false,
            console_visible: true,
            console,
            world_watcher: FileWatcher::new(WORLD_PATH).unwrap(),
            validation_errors: Vec::new(),
            last_dt: 0.0,
            time: 0.0,
        }
    }

    fn reload_world(&mut self, reason: &str) {
        match World3D::load_validated(WORLD_PATH, &self.visuals) {
            Ok(world) => {
                self.world = WorldRuntime::new(world);
                let _ = self.world.sync_entity_colliders(&self.visuals);
                let _ = self.world_watcher.mark_seen();
                self.validation_errors.clear();
                self.console.push(format!("world reloaded: {reason}"));
            }
            Err(err) => {
                self.validation_errors = err.lines().map(str::to_string).collect();
                if self.validation_errors.is_empty() {
                    self.validation_errors.push(err);
                }
                self.console.push(format!("world reload failed: {reason}"));
            }
        }
    }

    fn record_events(&mut self, events: Vec<WorldEvent>) {
        for event in events {
            self.console.push(format_world_event(&event));
        }
    }
}

impl Game for Demo {
    fn update(&mut self, input: &Input, _audio: &mut Audio, control: &mut EngineControl, dt: f32) {
        self.last_dt = dt;
        self.time += dt;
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
        } else {
            match World3D::reload_if_changed(WORLD_PATH, &mut self.world_watcher, &self.visuals) {
                Ok(Some(world)) => {
                    self.world = WorldRuntime::new(world);
                    let _ = self.world.sync_entity_colliders(&self.visuals);
                    self.validation_errors.clear();
                    self.console.push("world reloaded: file changed");
                }
                Ok(None) => {}
                Err(err) => {
                    self.validation_errors = err.lines().map(str::to_string).collect();
                    if self.validation_errors.is_empty() {
                        self.validation_errors.push(err);
                    }
                    self.console.push("world reload failed: file changed");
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
        let _ = self.world.sync_entity_colliders(&self.visuals);

        self.world.update_first_person(
            &mut self.controller,
            input,
            &mut self.camera,
            dt,
            WorldControllerConfig::default(),
        );

        let ray = camera_center_ray(self.camera);
        self.picked = self.world.raycast(&self.visuals, ray, 6.0).unwrap_or(None);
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
        let atmosphere = SceneAtmosphere {
            sky_top: Color::rgb(60, 85, 135),
            sky_horizon: Color::rgb(150, 175, 195),
            ground_horizon: Color::rgb(82, 105, 84),
            ground_near: Color::rgb(42, 58, 46),
            fog: Fog {
                color: Color::rgb(125, 145, 150),
                start: 5.0,
                end: 18.0,
            },
        };
        atmosphere.draw_background(frame);
        self.renderer.begin(frame);

        let vp = self
            .camera
            .view_projection(frame.width() as f32 / frame.height() as f32);
        let light = DirectionalLight {
            direction: Vec3::new(-0.4, -1.0, -0.2).normalized(),
            color: Color::WHITE,
            intensity: 0.9,
        };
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

        self.renderer.draw_mesh_material(
            frame,
            &self.terrain,
            Mat4::IDENTITY,
            vp,
            &Material {
                albedo: Color::rgb(125, 150, 105),
                light,
                point_lights: &point_lights,
                fog: Some(atmosphere.fog),
                ..Material::default()
            },
        );

        let scene = self
            .world
            .build_scene(
                &self.visuals,
                &self.materials,
                &self.textures,
                VisualRenderConfig {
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
                &self.visuals,
                &self.materials,
                &self.textures,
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
            format!("picked {picked}"),
        ];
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
    }
}

fn main() -> Result<(), String> {
    let mut config = EngineConfig::new("Lantern SDL3 Demo", 320, 180);
    config.scale = 4;
    config.capture_mouse = true;
    config.target_fps = Some(60);

    let mut engine = Engine::from_config(config)?;
    let mut demo = Demo::new(320, 180);
    engine.run(&mut demo)
}
