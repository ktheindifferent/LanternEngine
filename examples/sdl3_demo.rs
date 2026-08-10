use lantern_engine::prelude::*;

struct Demo {
    renderer: Renderer3D,
    terrain: Mesh,
    visuals: VisualAssetCatalog,
    materials: VisualMaterialCatalog,
    textures: AssetRegistry,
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
        let point = PointLight {
            position: Vec3::new(0.0, 1.8, 1.4),
            color: Color::rgb(255, 190, 120),
            intensity: 1.4,
            radius: 5.0,
        };

        self.renderer.draw_mesh_material(
            frame,
            &self.terrain,
            Mat4::IDENTITY,
            vp,
            &Material {
                albedo: Color::rgb(125, 150, 105),
                light,
                point_light: Some(point),
                fog: Some(atmosphere.fog),
                ..Material::default()
            },
        );
        let crate_asset = self.visuals.find("crate").unwrap();
        let crate_instance = build_visual_instance(
            crate_asset,
            Transform3D {
                position: Vec3::new(0.0, 1.15, 0.0),
                rotation: Vec3::new(self.time * 0.4, self.time, 0.0),
                ..Transform3D::default()
            },
            &self.materials,
            &self.textures,
            VisualRenderConfig {
                texture_filter: TextureFilter::Nearest,
                light,
                point_light: Some(point),
                fog: Some(atmosphere.fog),
                ..VisualRenderConfig::default()
            },
        )
        .unwrap();
        let mut scene = Scene3D::new();
        scene.add(crate_instance);
        self.renderer.draw_scene(frame, &scene, vp);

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
