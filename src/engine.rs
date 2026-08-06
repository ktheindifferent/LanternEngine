use std::time::{Duration, Instant};

use crate::{Audio, EngineConfig, Frame, Input, Log, sdl};

#[derive(Clone, Copy, Default)]
pub struct Diagnostics {
    pub frame_seconds: f32,
    pub audio_sample_rate: i32,
    pub fullscreen: bool,
    pub mouse_captured: bool,
}

pub trait Game {
    fn update(&mut self, input: &Input, audio: &mut Audio, control: &mut EngineControl, dt: f32);
    fn render(&mut self, frame: &mut Frame);
}

pub struct EngineControl {
    fullscreen: bool,
    pub(crate) requested_fullscreen: Option<bool>,
    mouse_captured: bool,
    pub(crate) requested_mouse_capture: Option<bool>,
    pub(crate) requested_capture: Option<String>,
    quit: bool,
    frame_seconds: f32,
    diagnostics: Diagnostics,
}

impl EngineControl {
    fn new(diagnostics: Diagnostics) -> Self {
        Self {
            fullscreen: diagnostics.fullscreen,
            requested_fullscreen: None,
            mouse_captured: diagnostics.mouse_captured,
            requested_mouse_capture: None,
            requested_capture: None,
            quit: false,
            frame_seconds: diagnostics.frame_seconds,
            diagnostics,
        }
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        self.requested_fullscreen = Some(fullscreen);
    }

    pub fn toggle_fullscreen(&mut self) {
        self.set_fullscreen(!self.fullscreen);
    }

    pub fn mouse_captured(&self) -> bool {
        self.mouse_captured
    }

    pub fn set_mouse_capture(&mut self, captured: bool) {
        self.mouse_captured = captured;
        self.requested_mouse_capture = Some(captured);
    }

    pub fn capture_frame(&mut self, path: impl Into<String>) {
        self.requested_capture = Some(path.into());
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }

    pub fn frame_seconds(&self) -> f32 {
        self.frame_seconds
    }

    pub fn diagnostics(&self) -> Diagnostics {
        self.diagnostics
    }
}

pub struct Engine {
    sdl: sdl::SdlApp,
    input: Input,
    frame: Frame,
    audio: Audio,
    log: Log,
    target_frame: Option<Duration>,
    fixed_timestep: Option<f32>,
}

impl Engine {
    pub fn new(
        title: &str,
        width: usize,
        height: usize,
        scale: i32,
        fullscreen: bool,
    ) -> Result<Self, String> {
        let mut config = EngineConfig::new(title, width, height);
        config.scale = scale;
        config.fullscreen = fullscreen;
        Self::from_config(config)
    }

    pub fn from_config(config: EngineConfig) -> Result<Self, String> {
        let mut log = Log::new(config.log_path.as_deref());
        log.info(&format!(
            "starting SDL title='{}' size={}x{} scale={} fullscreen={} capture_mouse={}",
            config.title,
            config.width,
            config.height,
            config.scale,
            config.fullscreen,
            config.capture_mouse
        ));
        let sdl = match sdl::SdlApp::new(
            &config.title,
            config.width as i32,
            config.height as i32,
            config.scale,
            config.fullscreen,
            config.capture_mouse,
        ) {
            Ok(sdl) => sdl,
            Err(err) => {
                log.warn(&format!("SDL initialization failed: {err}"));
                return Err(err);
            }
        };
        let sample_rate = sdl.audio_sample_rate();
        let target_frame = config
            .target_fps
            .filter(|fps| *fps > 0)
            .map(|fps| Duration::from_secs_f32(1.0 / fps as f32));
        let mut engine = Self {
            sdl,
            input: Input::default(),
            frame: Frame::new(config.width, config.height),
            audio: Audio::new(sample_rate, config.audio_volume),
            log,
            target_frame,
            fixed_timestep: config.fixed_timestep,
        };
        engine.log.info("engine initialized");
        engine.log.info("audio initialized");
        Ok(engine)
    }

    pub fn set_audio_volume(&mut self, volume: f32) {
        self.audio.set_volume(volume);
    }

    pub fn run<G: Game>(&mut self, game: &mut G) -> Result<(), String> {
        let mut last = Instant::now();
        let capture_path = std::env::var("MR_WANE_CAPTURE_FRAME").ok();
        while !self.input.quit {
            self.input.begin_frame();
            self.sdl.poll(&mut self.input);

            let frame_start = Instant::now();
            let dt = (frame_start - last).as_secs_f32().min(0.05);
            last = frame_start;

            let mut control = EngineControl::new(Diagnostics {
                frame_seconds: dt,
                audio_sample_rate: self.audio.sample_rate(),
                fullscreen: self.sdl.fullscreen(),
                mouse_captured: self.sdl.mouse_captured(),
            });
            if let Some(fixed_dt) = self.fixed_timestep {
                game.update(&self.input, &mut self.audio, &mut control, fixed_dt);
            } else {
                game.update(&self.input, &mut self.audio, &mut control, dt);
            }
            if let Some(fullscreen) = control.requested_fullscreen {
                if let Err(err) = self.sdl.set_fullscreen(fullscreen) {
                    self.log.warn(&format!("fullscreen change failed: {err}"));
                    return Err(err);
                }
                self.log.info(if fullscreen {
                    "fullscreen enabled"
                } else {
                    "fullscreen disabled"
                });
            }
            if let Some(captured) = control.requested_mouse_capture {
                if let Err(err) = self.sdl.set_mouse_capture(captured) {
                    self.log
                        .warn(&format!("mouse capture change failed: {err}"));
                    return Err(err);
                }
                self.log.info(if captured {
                    "mouse captured"
                } else {
                    "mouse released"
                });
            }
            if control.quit {
                self.input.quit = true;
            }
            if let Err(err) = self.sdl.queue_audio(self.audio.drain()) {
                self.log.warn(&format!("audio queue failed: {err}"));
                return Err(err);
            }
            self.audio.clear_queue();
            game.render(&mut self.frame);
            if let Err(err) = self.sdl.present(&self.frame) {
                self.log.warn(&format!("present failed: {err}"));
                return Err(err);
            }
            if let Some(path) = control.requested_capture.as_deref() {
                self.frame.write_ppm(path)?;
            }
            if let Some(path) = capture_path.as_deref() {
                self.frame.write_ppm(path)?;
                self.input.quit = true;
            }

            if let Some(target_frame) = self.target_frame {
                let elapsed = frame_start.elapsed();
                if elapsed < target_frame {
                    std::thread::sleep(target_frame - elapsed);
                }
            }
        }
        Ok(())
    }
}
