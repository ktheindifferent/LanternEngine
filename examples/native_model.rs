use lantern_engine::prelude::*;

struct NativeModelDemo {
    resources: GraphicsResources,
    model: ModelHandle,
    bindings: ModelGraphicsBindings,
    pose: ModelPose,
    floor: MeshHandle,
    floor_material: MaterialHandle,
    time: f32,
}

impl NativeModelDemo {
    fn new() -> Result<Self, String> {
        let mut resources = GraphicsResources::new();
        let model = resources
            .insert_model(animated_banner())
            .map_err(|error| error.to_string())?;
        let bindings = ModelGraphicsBindings::resolve(
            resources.model(model).expect("newly registered model"),
            &resources,
            |_| None,
        )
        .map_err(|error| error.to_string())?;
        let mut pose = ModelPose::from_bind_pose(resources.model(model).expect("registered model"));
        let time: f32 = 0.8;
        pose.local_mut(2).expect("tip joint").rotation =
            Quat::from_axis_angle(Vec3::Z, time.sin() * 0.55);
        pose.morph_weights_mut(0).expect("banner morph")[0] = (time * 1.7).sin() * 0.5 + 0.5;
        let floor = resources
            .insert_mesh(Mesh::plane(1.0, Color::WHITE))
            .map_err(|error| error.to_string())?;
        let floor_material = resources
            .insert_material(GraphicsMaterial {
                albedo: Color::rgb(62, 68, 75),
                roughness: 0.92,
                ..GraphicsMaterial::default()
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            resources,
            model,
            bindings,
            pose,
            floor,
            floor_material,
            time,
        })
    }

    fn scene_packet(&self) -> Result<ScenePacket, String> {
        let eye = Vec3::new(0.0, 0.35, 4.2);
        let view = Mat4::look_at(eye, Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
        let projection = Mat4::perspective(55.0_f32.to_radians(), 16.0 / 9.0, 0.05, 40.0);
        let light_view =
            Mat4::look_at(Vec3::new(-3.0, 5.0, 3.0), Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
        let light_projection = Mat4::perspective(50.0_f32.to_radians(), 1.0, 0.1, 16.0);
        let mut encoder = SceneEncoder::new(&self.resources);
        encoder
            .set_view(projection * view, Some(eye))
            .set_clear_color(Color::rgb(8, 11, 16))
            .set_directional_light(Some(DirectionalLight {
                direction: Vec3::new(-0.45, -1.0, -0.35).normalized(),
                color: Color::rgb(235, 224, 205),
                intensity: 2.2,
            }))
            .set_ambient_light(Some(HemisphereLight {
                sky_color: Color::rgb(75, 92, 128),
                ground_color: Color::rgb(25, 20, 24),
                intensity: 0.72,
            }))
            .set_shadow(Some(SceneShadow::directional(
                light_projection * light_view,
            )))
            .draw(
                self.floor,
                self.floor_material,
                Mat4::translation(Vec3::new(0.0, -1.02, 0.0))
                    * Mat4::scale(Vec3::new(7.0, 1.0, 7.0)),
            );
        encoder
            .draw_model(
                self.model,
                &self.bindings,
                &self.pose,
                Mat4::translation(Vec3::new(0.0, -1.0, 0.0)),
            )
            .map_err(|error| error.to_string())?;
        encoder.finish().map_err(|error| error.to_string())
    }
}

impl Game for NativeModelDemo {
    fn update(&mut self, input: &Input, _audio: &mut Audio, control: &mut EngineControl, dt: f32) {
        self.time = (self.time + dt) % std::f32::consts::TAU;
        self.pose.local_mut(2).expect("tip joint").rotation =
            Quat::from_axis_angle(Vec3::Z, self.time.sin() * 0.55);
        self.pose.morph_weights_mut(0).expect("banner morph")[0] =
            self.time.mul_add(1.7, 0.0).sin() * 0.5 + 0.5;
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
            18,
            18,
            2,
            "NATIVE MORPH + 4-WEIGHT SKINNING",
            Color::rgb(224, 231, 219),
        );
    }

    fn graphics_submission(&mut self) -> Result<Option<GraphicsSubmission<'_>>, String> {
        let packet = self.scene_packet()?;
        GraphicsSubmission::new(&self.resources, packet)
            .map(Some)
            .map_err(|error| error.to_string())
    }
}

fn animated_banner() -> ModelAsset {
    let mut vertices = vec![
        ModelVertex::new(Vec3::new(-0.72, 0.0, 0.0), Vec3::Z, Vec2::new(0.0, 1.0)),
        ModelVertex::new(Vec3::new(0.72, 0.0, 0.0), Vec3::Z, Vec2::new(1.0, 1.0)),
        ModelVertex::new(Vec3::new(-0.72, 2.0, 0.0), Vec3::Z, Vec2::new(0.0, 0.0)),
        ModelVertex::new(Vec3::new(0.72, 2.0, 0.0), Vec3::Z, Vec2::new(1.0, 0.0)),
    ];
    vertices[0].joints = [0, 1, 0, 0];
    vertices[0].weights = [1.0, 0.0, 0.0, 0.0];
    vertices[1].joints = [0, 1, 0, 0];
    vertices[1].weights = [1.0, 0.0, 0.0, 0.0];
    vertices[2].joints = [0, 1, 0, 0];
    vertices[2].weights = [0.15, 0.85, 0.0, 0.0];
    vertices[3].joints = [0, 1, 0, 0];
    vertices[3].weights = [0.15, 0.85, 0.0, 0.0];
    ModelAsset {
        name: "native animated banner".to_string(),
        nodes: vec![
            ModelNodeAsset {
                mesh: Some(0),
                skin: Some(0),
                morph_weights: vec![0.0],
                ..ModelNodeAsset::default()
            },
            ModelNodeAsset {
                name: "root joint".to_string(),
                ..ModelNodeAsset::default()
            },
            ModelNodeAsset {
                name: "tip joint".to_string(),
                parent: Some(1),
                local_transform: TransformTrs {
                    translation: Vec3::Y,
                    ..TransformTrs::default()
                },
                ..ModelNodeAsset::default()
            },
        ],
        meshes: vec![ModelMeshAsset {
            name: "banner".to_string(),
            primitives: vec![ModelPrimitiveAsset {
                vertices,
                indices: vec![0, 1, 2, 2, 1, 3],
                material: Some(0),
                morph_targets: vec![MorphTargetAsset {
                    name: "billow".to_string(),
                    position_deltas: vec![
                        Vec3::ZERO,
                        Vec3::ZERO,
                        Vec3::new(-0.28, 0.0, 0.38),
                        Vec3::new(0.28, 0.0, 0.38),
                    ],
                    ..MorphTargetAsset::default()
                }],
            }],
        }],
        materials: vec![PbrMaterialAsset {
            name: "weathered red cloth".to_string(),
            base_color_factor: [0.62, 0.08, 0.045, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.72,
            double_sided: true,
            ..PbrMaterialAsset::default()
        }],
        skins: vec![SkinAsset {
            name: "two joint banner".to_string(),
            skeleton_root: Some(1),
            joints: vec![1, 2],
            inverse_bind_matrices: vec![
                Mat4::IDENTITY,
                Mat4::translation(Vec3::new(0.0, -1.0, 0.0)),
            ],
        }],
        animations: Vec::new(),
    }
}

fn main() -> Result<(), String> {
    let mut config = EngineConfig::new("Lantern native animated model", 640, 360);
    config.scale = 1;
    config.graphics_backend = GraphicsBackendKind::SdlGpu;
    config.high_pixel_density = true;
    config.native_multisampling = NativeMultisampling::X4;
    config.fixed_timestep = Some(1.0 / 60.0);
    config.target_fps = Some(120);
    config.startup_capture_path = std::env::var("LANTERN_CAPTURE_FRAME").ok();
    let mut engine = Engine::from_config(config)?;
    let mut demo = NativeModelDemo::new()?;
    engine.run(&mut demo)
}
