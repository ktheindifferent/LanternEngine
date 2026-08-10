use lantern_engine::prelude::*;

struct Demo {
    renderer: Renderer3D,
    terrain: Mesh,
    visuals: VisualAssetCatalog,
    materials: VisualMaterialCatalog,
    textures: AssetRegistry,
    world: World3D,
    time: f32,
}

impl Demo {
    fn new(width: usize, height: usize) -> Self {
        Self {
            renderer: Renderer3D::new(width, height),
            terrain: build_terrain_patch(
                TerrainPatchConfig::square(-8, -8, 16, 0.5),
                |x, z| ((x as f32 * 0.45).sin() + (z as f32 * 0.35).cos()) * 0.12,
                |_, _| Color::rgb(80, 110, 72),
            ),
            visuals: VisualAssetCatalog::from_manifest(
                &VisualManifest::parse("crate cube crate_tex 255 255 255 1 1 1\n").unwrap(),
                "",
            )
            .unwrap(),
            materials: VisualMaterialCatalog::parse("crate crate_tex 255 255 255 0.24 0 0 0 0 0\n")
                .unwrap(),
            textures: {
                let mut registry = AssetRegistry::default();
                registry.insert_texture(
                    "crate_tex",
                    TextureAsset::checkerboard(
                        16,
                        16,
                        4,
                        Color::rgb(190, 80, 52),
                        Color::rgb(235, 170, 90),
                    ),
                );
                registry
            },
            world: World3D::parse(
                "\
entity crate crate 0 1.15 0 0 0 0 1 1 1
spawn player 0 1.65 5 0
light warm 0 1.8 1.4 255 190 120 1.4 5
collider floor -4 -0.2 -4 4 0 4
",
            )
            .unwrap(),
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

        let camera = Camera3D {
            pos: Vec3::new(0.0, 2.2, 5.2),
            yaw: self.time * 0.35,
            pitch: -0.22,
            ..Camera3D::default()
        };
        let vp = camera.view_projection(frame.width() as f32 / frame.height() as f32);
        let light = DirectionalLight {
            direction: Vec3::new(-0.4, -1.0, -0.2).normalized(),
            color: Color::WHITE,
            intensity: 0.9,
        };
        let mut point_lights = self.world.point_lights();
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

        let mut world = self.world.clone();
        let mut crate_entity = world.entity("crate").unwrap().clone();
        crate_entity.transform = spin_transform(
            crate_entity.transform,
            self.time,
            SpinAnimation {
                axis: Vec3::new(0.35, 1.0, 0.0),
                radians_per_second: 1.0,
            },
        );
        crate_entity.transform = bob_transform(
            crate_entity.transform,
            self.time,
            BobAnimation {
                amplitude: 0.08,
                frequency: 1.0,
                phase: 0.0,
            },
        );
        world.add_entity(crate_entity);
        let scene = world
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

        let marker = build_visual_instance(
            self.visuals.find("crate").unwrap(),
            Transform3D::from_position(Vec3::new(-1.7, 0.55, -1.4)),
            &self.materials,
            &self.textures,
            VisualRenderConfig {
                texture_filter: TextureFilter::Nearest,
                light,
                point_lights: &point_lights,
                fog: Some(atmosphere.fog),
                ..VisualRenderConfig::default()
            },
        )
        .unwrap();
        let mut marker_scene = Scene3D::new();
        marker_scene.add(marker);
        self.renderer.draw_scene(frame, &marker_scene, vp);

        draw_text(frame, 6, 6, "Lantern SDL3 demo - Esc quits", Color::WHITE);
    }
}

fn main() -> Result<(), String> {
    let mut config = EngineConfig::new("Lantern SDL3 Demo", 320, 180);
    config.scale = 4;
    config.capture_mouse = false;
    config.target_fps = Some(60);

    let mut engine = Engine::from_config(config)?;
    let mut demo = Demo::new(320, 180);
    engine.run(&mut demo)
}
