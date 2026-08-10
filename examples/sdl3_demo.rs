use lantern_engine::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum DemoAction {
    Interact,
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
    time: f32,
}

impl Demo {
    fn new(width: usize, height: usize) -> Self {
        let visuals = VisualAssetCatalog::from_manifest(
            &VisualManifest::parse(
                "\
crate cube crate_tex 255 255 255 1 1 1
switch cube switch_tex 255 255 255 0.45 0.45 0.45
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
        let world = World3D::builder()
            .entity(
                "crate",
                "crate",
                Transform3D::from_position(Vec3::new(0.0, 0.65, 0.0)),
            )
            .entity(
                "switch",
                "switch",
                Transform3D::from_position(Vec3::new(1.35, 0.35, -1.2)),
            )
            .spawn("player", Vec3::new(0.0, 1.65, 5.0), 0.0)
            .light(
                "warm",
                PointLight {
                    position: Vec3::new(0.0, 1.8, 1.4),
                    color: Color::rgb(255, 190, 120),
                    intensity: 1.4,
                    radius: 5.0,
                },
            )
            .collider(
                "floor",
                Aabb::new(Vec3::new(-4.0, -0.2, -4.0), Vec3::new(4.0, 0.0, 4.0)),
            )
            .collider(
                "back_wall",
                Aabb::new(Vec3::new(-4.0, 0.0, -4.2), Vec3::new(4.0, 2.4, -4.0)),
            )
            .interactable(WorldInteractable::new(
                "switch_toggles_crate",
                "switch",
                [WorldCommand::ToggleEntityVisible {
                    id: "crate".to_string(),
                }],
            ))
            .trigger(WorldTrigger {
                once: true,
                ..WorldTrigger::new(
                    "entry",
                    Aabb::new(Vec3::new(-0.6, 0.0, 3.5), Vec3::new(0.6, 2.2, 5.2)),
                    [WorldCommand::SetEntityEnabled {
                        id: "switch".to_string(),
                        enabled: true,
                    }],
                )
            })
            .build();
        let spawn = world.spawn("player").unwrap();
        let spawn_position = spawn.position;
        let spawn_yaw = spawn.yaw;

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
            ]),
            picked: None,
            time: 0.0,
        }
    }
}

impl Game for Demo {
    fn update(&mut self, input: &Input, _audio: &mut Audio, control: &mut EngineControl, dt: f32) {
        self.time += dt;
        if input.pressed(Key::Escape) {
            control.quit();
        }
        update_first_person_in_world(
            &mut self.controller,
            input,
            &mut self.camera,
            self.world.world(),
            dt,
            WorldControllerConfig::default(),
        );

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

        let ray = camera_center_ray(self.camera);
        self.picked = self.world.raycast(&self.visuals, ray, 6.0).unwrap_or(None);
        if self.actions.pressed(input, DemoAction::Interact) {
            if let Some(hit) = &self.picked {
                if hit.kind == WorldRayHitKind::Entity {
                    let _ = self.world.interact_with_target(&hit.id, self.camera.pos);
                }
            }
        }
        let _ = self.world.triggers_at(self.camera.pos);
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
