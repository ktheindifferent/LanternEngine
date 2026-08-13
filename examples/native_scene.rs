use lantern_engine::prelude::*;

struct NativeSceneDemo {
    resources: GraphicsResources,
    cube: MeshHandle,
    floor: MeshHandle,
    material: MaterialHandle,
    floor_material: MaterialHandle,
    angle: f32,
}

impl NativeSceneDemo {
    fn new() -> Result<Self, String> {
        let mut resources = GraphicsResources::new();
        let cube = resources
            .insert_mesh(Mesh::cube(1.0, Color::WHITE))
            .map_err(|error| error.to_string())?;
        let floor = resources
            .insert_mesh(Mesh::plane(1.0, Color::WHITE))
            .map_err(|error| error.to_string())?;
        let floor_texture = resources
            .insert_texture(TextureAsset::checkerboard(
                256,
                256,
                16,
                Color::rgb(38, 42, 47),
                Color::rgb(64, 69, 73),
            ))
            .map_err(|error| error.to_string())?;
        let material = resources
            .insert_material(GraphicsMaterial {
                albedo: Color::rgb(145, 170, 190),
                texture: Some(floor_texture),
                texture_filter: TextureFilter::Trilinear,
                ambient: 0.18,
                specular: 0.45,
                roughness: 0.3,
                ..GraphicsMaterial::default()
            })
            .map_err(|error| error.to_string())?;
        let floor_material = resources
            .insert_material(GraphicsMaterial {
                albedo: Color::rgb(178, 182, 185),
                texture: Some(floor_texture),
                texture_filter: TextureFilter::Trilinear,
                ambient: 0.28,
                specular: 0.08,
                roughness: 0.88,
                ..GraphicsMaterial::default()
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            resources,
            cube,
            floor,
            material,
            floor_material,
            angle: 0.0,
        })
    }

    fn scene_packet(&self) -> Result<ScenePacket, String> {
        let eye = Vec3::new(0.0, 1.6, 4.2);
        let view = Mat4::look_at(eye, Vec3::new(0.0, 0.3, 0.0), Vec3::Y);
        let projection = Mat4::perspective(58.0_f32.to_radians(), 16.0 / 9.0, 0.05, 100.0);
        let shadow_eye = Vec3::new(-3.8, 6.0, 3.2);
        let shadow_view = Mat4::look_at(shadow_eye, Vec3::ZERO, Vec3::Y);
        let shadow_projection = Mat4::perspective(52.0_f32.to_radians(), 1.0, 0.1, 18.0);
        let mut encoder = SceneEncoder::new(&self.resources);
        encoder
            .set_view(projection * view, Some(eye))
            .set_clear_color(Color::rgb(8, 11, 16))
            .set_post_process(Some(ScenePostProcess {
                exposure_ev: 2.0,
                bloom_intensity: 0.12,
                bloom_threshold: 0.9,
                vignette_intensity: 0.14,
                grain_intensity: 0.006,
                grain_seed: 11.0,
                ..ScenePostProcess::default()
            }))
            .set_directional_light(Some(DirectionalLight {
                direction: Vec3::new(-0.4, -1.0, -0.25).normalized(),
                color: Color::rgb(205, 220, 255),
                intensity: 1.15,
            }))
            .set_ambient_light(Some(HemisphereLight {
                sky_color: Color::rgb(65, 85, 120),
                ground_color: Color::rgb(18, 15, 20),
                intensity: 0.72,
            }))
            .set_spot_lights(&[SpotLight {
                position: eye,
                direction: (Vec3::new(0.0, 0.3, 0.0) - eye).normalized(),
                color: Color::rgb(255, 224, 178),
                intensity: 1.65,
                radius: 9.0,
                inner_angle: 10.0_f32.to_radians(),
                outer_angle: 27.0_f32.to_radians(),
            }])
            .set_shadow(Some(SceneShadow::new(
                ShadowLight::Directional,
                shadow_projection * shadow_view,
                ShadowMapSettings::default(),
            )))
            .draw_tiled(
                self.floor,
                self.floor_material,
                Mat4::translation(Vec3::new(0.0, -0.72, 0.0))
                    * Mat4::scale(Vec3::new(8.0, 1.0, 8.0)),
                Vec2::new(12.0, 12.0),
            )
            .draw(
                self.cube,
                self.material,
                Mat4::rotation_y(self.angle) * Mat4::rotation_x(self.angle * 0.43),
            );
        encoder.finish().map_err(|error| error.to_string())
    }
}

impl Game for NativeSceneDemo {
    fn update(&mut self, input: &Input, _audio: &mut Audio, control: &mut EngineControl, dt: f32) {
        self.angle = (self.angle + dt * 0.7) % std::f32::consts::TAU;
        if input.pressed(Key::Escape) {
            control.quit();
        }
    }

    fn render(&mut self, frame: &mut Frame) {
        frame.clear(Color::rgb(8, 11, 16));
    }

    fn render_graphics_overlay(&mut self, frame: &mut Frame) {
        draw_text_scaled(
            frame,
            24,
            22,
            2,
            "LANTERN // NATIVE SDL GPU",
            Color::rgb(222, 231, 220),
        );
        let center_x = frame.width() as i32 / 2;
        let center_y = frame.height() as i32 / 2;
        frame.line(center_x - 7, center_y, center_x + 7, center_y, Color::WHITE);
        frame.line(center_x, center_y - 7, center_x, center_y + 7, Color::WHITE);
    }

    fn graphics_submission(&mut self) -> Result<Option<GraphicsSubmission<'_>>, String> {
        let packet = self.scene_packet()?;
        GraphicsSubmission::new(&self.resources, packet)
            .map(Some)
            .map_err(|error| error.to_string())
    }
}

fn main() -> Result<(), String> {
    let mut config = EngineConfig::new("Lantern native scene", 640, 360);
    config.scale = 1;
    config.graphics_backend = GraphicsBackendKind::SdlGpu;
    config.high_pixel_density = true;
    config.native_multisampling = NativeMultisampling::X4;
    config.fixed_timestep = Some(1.0 / 60.0);
    config.target_fps = Some(120);
    config.startup_capture_path = std::env::var("LANTERN_CAPTURE_FRAME").ok();
    let mut engine = Engine::from_config(config)?;
    let mut demo = NativeSceneDemo::new()?;
    engine.run(&mut demo)
}
