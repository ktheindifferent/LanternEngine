#[cfg(feature = "sdl3")]
use lantern_engine::prelude::*;

#[cfg(feature = "sdl3")]
struct Demo {
    renderer: Renderer3D,
    cube: Mesh,
    terrain: Mesh,
    texture: TextureAsset,
    time: f32,
}

#[cfg(feature = "sdl3")]
impl Demo {
    fn new(width: usize, height: usize) -> Self {
        Self {
            renderer: Renderer3D::new(width, height),
            cube: Mesh::cube(1.0, Color::WHITE),
            terrain: build_terrain_patch(
                TerrainPatchConfig::square(-8, -8, 16, 0.5),
                |x, z| ((x as f32 * 0.45).sin() + (z as f32 * 0.35).cos()) * 0.12,
                |_, _| Color::rgb(80, 110, 72),
            ),
            texture: TextureAsset::checkerboard(
                16,
                16,
                4,
                Color::rgb(190, 80, 52),
                Color::rgb(235, 170, 90),
            ),
            time: 0.0,
        }
    }
}

#[cfg(feature = "sdl3")]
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
        self.renderer.draw_mesh_material(
            frame,
            &self.cube,
            Mat4::translation(Vec3::new(0.0, 1.15, 0.0))
                * Mat4::rotation_y(self.time)
                * Mat4::rotation_x(self.time * 0.4),
            vp,
            &Material {
                texture: Some(&self.texture),
                texture_filter: TextureFilter::Nearest,
                light,
                point_light: Some(point),
                fog: Some(atmosphere.fog),
                ..Material::default()
            },
        );

        draw_text(frame, 6, 6, "Lantern SDL3 demo - Esc quits", Color::WHITE);
    }
}

#[cfg(feature = "sdl3")]
fn main() -> Result<(), String> {
    let mut config = EngineConfig::new("Lantern SDL3 Demo", 320, 180);
    config.scale = 4;
    config.capture_mouse = false;
    config.target_fps = Some(60);

    let mut engine = Engine::from_config(config)?;
    let mut demo = Demo::new(320, 180);
    engine.run(&mut demo)
}

#[cfg(not(feature = "sdl3"))]
fn main() -> Result<(), String> {
    Err("run this example with --features sdl3".to_string())
}
