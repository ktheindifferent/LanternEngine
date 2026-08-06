pub struct EngineConfig {
    pub title: String,
    pub width: usize,
    pub height: usize,
    pub scale: i32,
    pub fullscreen: bool,
    pub capture_mouse: bool,
    pub audio_volume: f32,
    pub log_path: Option<String>,
    pub target_fps: Option<u32>,
    pub fixed_timestep: Option<f32>,
}

impl EngineConfig {
    pub fn new(title: impl Into<String>, width: usize, height: usize) -> Self {
        Self {
            title: title.into(),
            width,
            height,
            scale: 4,
            fullscreen: false,
            capture_mouse: true,
            audio_volume: 0.7,
            log_path: None,
            target_fps: Some(500),
            fixed_timestep: None,
        }
    }
}
