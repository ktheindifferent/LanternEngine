#[cfg(feature = "sdl3")]
mod native {
    use std::ffi::{CString, c_char, c_float, c_int, c_void};
    use std::ptr::null;

    use crate::{Frame, Input, KEY_COUNT};

    const SDL_INIT_VIDEO: u32 = 0x0000_0020;
    const SDL_INIT_AUDIO: u32 = 0x0000_0010;
    const SDL_WINDOW_FULLSCREEN: u64 = 0x0000_0000_0000_0001;
    const SDL_TEXTUREACCESS_STREAMING: c_int = 1;
    const SDL_PIXELFORMAT_ARGB8888: u32 = 0x1636_2004;
    const SDL_LOGICAL_PRESENTATION_INTEGER_SCALE: c_int = 4;
    #[cfg(target_endian = "little")]
    const SDL_AUDIO_F32: u16 = 0x8120;
    #[cfg(target_endian = "big")]
    const SDL_AUDIO_F32: u16 = 0x9120;
    const SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK: u32 = 0xffff_ffff;
    const SDL_EVENT_QUIT: u32 = 0x100;
    const SDL_EVENT_KEY_DOWN: u32 = 0x300;
    const SDL_EVENT_KEY_UP: u32 = 0x301;
    const SDL_EVENT_MOUSE_MOTION: u32 = 0x400;
    const SDL_EVENT_MOUSE_BUTTON_DOWN: u32 = 0x401;
    const SDL_EVENT_MOUSE_BUTTON_UP: u32 = 0x402;
    const SDL_EVENT_MOUSE_WHEEL: u32 = 0x403;

    #[repr(C)]
    struct SDL_Window {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct SDL_Renderer {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct SDL_Texture {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct SDL_AudioStream {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_Event {
        data: [u8; 128],
    }

    #[repr(C)]
    struct SDL_AudioSpec {
        format: u16,
        channels: c_int,
        freq: c_int,
    }

    type SdlAudioStreamCallback = Option<
        extern "C" fn(
            userdata: *mut c_void,
            stream: *mut SDL_AudioStream,
            additional_amount: c_int,
            total_amount: c_int,
        ),
    >;

    unsafe extern "C" {
        fn SDL_Init(flags: u32) -> bool;
        fn SDL_Quit();
        fn SDL_CreateWindow(
            title: *const c_char,
            w: c_int,
            h: c_int,
            flags: u64,
        ) -> *mut SDL_Window;
        fn SDL_CreateRenderer(window: *mut SDL_Window, name: *const c_char) -> *mut SDL_Renderer;
        fn SDL_CreateTexture(
            renderer: *mut SDL_Renderer,
            format: u32,
            access: c_int,
            w: c_int,
            h: c_int,
        ) -> *mut SDL_Texture;
        fn SDL_SetRenderLogicalPresentation(
            renderer: *mut SDL_Renderer,
            w: c_int,
            h: c_int,
            mode: c_int,
        ) -> bool;
        fn SDL_DestroyTexture(texture: *mut SDL_Texture);
        fn SDL_DestroyRenderer(renderer: *mut SDL_Renderer);
        fn SDL_DestroyWindow(window: *mut SDL_Window);
        fn SDL_SetWindowFullscreen(window: *mut SDL_Window, fullscreen: bool) -> bool;
        fn SDL_PollEvent(event: *mut SDL_Event) -> bool;
        fn SDL_GetPerformanceCounter() -> u64;
        fn SDL_GetPerformanceFrequency() -> u64;
        fn SDL_SetWindowRelativeMouseMode(window: *mut SDL_Window, enabled: bool) -> bool;
        fn SDL_UpdateTexture(
            texture: *mut SDL_Texture,
            rect: *const c_void,
            pixels: *const c_void,
            pitch: c_int,
        ) -> bool;
        fn SDL_RenderClear(renderer: *mut SDL_Renderer) -> bool;
        fn SDL_RenderTexture(
            renderer: *mut SDL_Renderer,
            texture: *mut SDL_Texture,
            srcrect: *const c_void,
            dstrect: *const c_void,
        ) -> bool;
        fn SDL_RenderPresent(renderer: *mut SDL_Renderer) -> bool;
        fn SDL_OpenAudioDeviceStream(
            devid: u32,
            spec: *const SDL_AudioSpec,
            callback: SdlAudioStreamCallback,
            userdata: *mut c_void,
        ) -> *mut SDL_AudioStream;
        fn SDL_ResumeAudioStreamDevice(stream: *mut SDL_AudioStream) -> bool;
        fn SDL_DestroyAudioStream(stream: *mut SDL_AudioStream);
        fn SDL_PutAudioStreamData(
            stream: *mut SDL_AudioStream,
            buf: *const c_void,
            len: c_int,
        ) -> bool;
        fn SDL_GetAudioStreamQueued(stream: *mut SDL_AudioStream) -> c_int;
        fn SDL_GetError() -> *const c_char;
    }

    pub struct SdlApp {
        window: *mut SDL_Window,
        renderer: *mut SDL_Renderer,
        texture: *mut SDL_Texture,
        audio_stream: *mut SDL_AudioStream,
        sample_rate: i32,
        width: i32,
        fullscreen: bool,
        mouse_captured: bool,
    }

    impl SdlApp {
        pub fn new(
            title: &str,
            width: i32,
            height: i32,
            scale: i32,
            fullscreen: bool,
            capture_mouse: bool,
        ) -> Result<Self, String> {
            unsafe {
                if !SDL_Init(SDL_INIT_VIDEO | SDL_INIT_AUDIO) {
                    return Err(last_error());
                }
                let title =
                    CString::new(title).map_err(|_| "window title contains null".to_string())?;
                let flags = if fullscreen { SDL_WINDOW_FULLSCREEN } else { 0 };
                let window = SDL_CreateWindow(title.as_ptr(), width * scale, height * scale, flags);
                if window.is_null() {
                    return Err(last_error());
                }

                let renderer = SDL_CreateRenderer(window, null());
                if renderer.is_null() {
                    return Err(last_error());
                }
                if !SDL_SetRenderLogicalPresentation(
                    renderer,
                    width,
                    height,
                    SDL_LOGICAL_PRESENTATION_INTEGER_SCALE,
                ) {
                    return Err(last_error());
                }

                let texture = SDL_CreateTexture(
                    renderer,
                    SDL_PIXELFORMAT_ARGB8888,
                    SDL_TEXTUREACCESS_STREAMING,
                    width,
                    height,
                );
                if texture.is_null() {
                    return Err(last_error());
                }

                if !SDL_SetWindowRelativeMouseMode(window, capture_mouse) {
                    return Err(last_error());
                }

                let sample_rate = 44_100;
                let desired = SDL_AudioSpec {
                    format: SDL_AUDIO_F32,
                    channels: 2,
                    freq: sample_rate,
                };
                let audio_stream = SDL_OpenAudioDeviceStream(
                    SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK,
                    &desired,
                    None,
                    std::ptr::null_mut(),
                );
                if !audio_stream.is_null() {
                    let _ = SDL_ResumeAudioStreamDevice(audio_stream);
                }

                Ok(Self {
                    window,
                    renderer,
                    texture,
                    audio_stream,
                    sample_rate,
                    width,
                    fullscreen,
                    mouse_captured: capture_mouse,
                })
            }
        }

        pub fn fullscreen(&self) -> bool {
            self.fullscreen
        }

        pub fn now_ticks(&self) -> u64 {
            unsafe { SDL_GetPerformanceCounter() }
        }

        pub fn performance_frequency(&self) -> f64 {
            let freq = unsafe { SDL_GetPerformanceFrequency() };
            if freq == 0 { 0.0 } else { freq as f64 }
        }

        pub fn set_fullscreen(&mut self, fullscreen: bool) -> Result<(), String> {
            unsafe {
                if !SDL_SetWindowFullscreen(self.window, fullscreen) {
                    return Err(last_error());
                }
            }
            self.fullscreen = fullscreen;
            Ok(())
        }

        pub fn mouse_captured(&self) -> bool {
            self.mouse_captured
        }

        pub fn set_mouse_capture(&mut self, captured: bool) -> Result<(), String> {
            unsafe {
                if !SDL_SetWindowRelativeMouseMode(self.window, captured) {
                    return Err(last_error());
                }
            }
            self.mouse_captured = captured;
            Ok(())
        }

        pub fn audio_sample_rate(&self) -> i32 {
            self.sample_rate
        }

        pub fn poll(&mut self, input: &mut Input) {
            unsafe {
                let mut event = SDL_Event { data: [0; 128] };
                while SDL_PollEvent(&mut event) {
                    let kind = u32_at(&event, 0);
                    match kind {
                        SDL_EVENT_QUIT => input.quit = true,
                        SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => {
                            let scancode = i32_at(&event, 24) as usize;
                            if scancode < KEY_COUNT {
                                let down = kind == SDL_EVENT_KEY_DOWN;
                                input.pressed[scancode] |= down && !input.keys[scancode];
                                input.keys[scancode] = down;
                            }
                        }
                        SDL_EVENT_MOUSE_MOTION => {
                            input.mouse_x = f32_at(&event, 28) as i32;
                            input.mouse_y = f32_at(&event, 32) as i32;
                            input.mouse_dx += f32_at(&event, 36) as i32;
                            input.mouse_dy += f32_at(&event, 40) as i32;
                            input.update_drag_state(input.mouse_x, input.mouse_y);
                        }
                        SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                            let x = f32_at(&event, 28) as i32;
                            let y = f32_at(&event, 32) as i32;
                            input.mouse_x = x;
                            input.mouse_y = y;
                            let button = event.data[24];
                            input.set_mouse_button(
                                button,
                                kind == SDL_EVENT_MOUSE_BUTTON_DOWN,
                                x,
                                y,
                            );
                        }
                        SDL_EVENT_MOUSE_WHEEL => {
                            input.mouse_wheel_x += f32_at(&event, 24).round() as i32;
                            input.mouse_wheel_y += f32_at(&event, 28).round() as i32;
                        }
                        _ => {}
                    }
                }
            }
        }

        pub fn present(&mut self, frame: &Frame) -> Result<(), String> {
            unsafe {
                if !SDL_UpdateTexture(
                    self.texture,
                    null(),
                    frame.pixels().as_ptr().cast(),
                    self.width * 4,
                ) {
                    return Err(last_error());
                }
                if !SDL_RenderClear(self.renderer) {
                    return Err(last_error());
                }
                if !SDL_RenderTexture(self.renderer, self.texture, null(), null()) {
                    return Err(last_error());
                }
                if !SDL_RenderPresent(self.renderer) {
                    return Err(last_error());
                }
            }
            Ok(())
        }

        pub fn queue_audio(&mut self, samples: &[f32]) -> Result<(), String> {
            if self.audio_stream.is_null() || samples.is_empty() {
                return Ok(());
            }
            unsafe {
                if SDL_GetAudioStreamQueued(self.audio_stream) > self.sample_rate * 4 * 2 {
                    return Ok(());
                }
                let len = std::mem::size_of_val(samples) as c_int;
                if !SDL_PutAudioStreamData(self.audio_stream, samples.as_ptr().cast(), len) {
                    return Err(last_error());
                }
            }
            Ok(())
        }
    }

    impl Drop for SdlApp {
        fn drop(&mut self) {
            unsafe {
                if !self.audio_stream.is_null() {
                    SDL_DestroyAudioStream(self.audio_stream);
                }
                SDL_DestroyTexture(self.texture);
                SDL_DestroyRenderer(self.renderer);
                SDL_DestroyWindow(self.window);
                SDL_Quit();
            }
        }
    }

    unsafe fn last_error() -> String {
        let ptr = unsafe { SDL_GetError() };
        if ptr.is_null() {
            return "unknown SDL error".to_string();
        }
        unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    fn u32_at(event: &SDL_Event, offset: usize) -> u32 {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&event.data[offset..offset + 4]);
        u32::from_ne_bytes(bytes)
    }

    fn i32_at(event: &SDL_Event, offset: usize) -> i32 {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&event.data[offset..offset + 4]);
        i32::from_ne_bytes(bytes)
    }

    fn f32_at(event: &SDL_Event, offset: usize) -> c_float {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&event.data[offset..offset + 4]);
        c_float::from_ne_bytes(bytes)
    }
}

#[cfg(not(feature = "sdl3"))]
mod headless {
    use std::time::Instant;

    use crate::{Frame, Input};

    pub struct SdlApp {
        start: Instant,
        sample_rate: i32,
        fullscreen: bool,
        mouse_captured: bool,
    }

    impl SdlApp {
        pub fn new(
            _title: &str,
            _width: i32,
            _height: i32,
            _scale: i32,
            fullscreen: bool,
            capture_mouse: bool,
        ) -> Result<Self, String> {
            Ok(Self {
                start: Instant::now(),
                sample_rate: 44_100,
                fullscreen,
                mouse_captured: capture_mouse,
            })
        }

        pub fn fullscreen(&self) -> bool {
            self.fullscreen
        }

        pub fn now_ticks(&self) -> u64 {
            self.start.elapsed().as_nanos() as u64
        }

        pub fn performance_frequency(&self) -> f64 {
            1_000_000_000.0
        }

        pub fn set_fullscreen(&mut self, fullscreen: bool) -> Result<(), String> {
            self.fullscreen = fullscreen;
            Ok(())
        }

        pub fn mouse_captured(&self) -> bool {
            self.mouse_captured
        }

        pub fn set_mouse_capture(&mut self, captured: bool) -> Result<(), String> {
            self.mouse_captured = captured;
            Ok(())
        }

        pub fn audio_sample_rate(&self) -> i32 {
            self.sample_rate
        }

        pub fn poll(&mut self, _input: &mut Input) {}

        pub fn present(&mut self, _frame: &Frame) -> Result<(), String> {
            Ok(())
        }

        pub fn queue_audio(&mut self, _samples: &[f32]) -> Result<(), String> {
            Ok(())
        }
    }
}

#[cfg(not(feature = "sdl3"))]
pub use headless::SdlApp;
#[cfg(feature = "sdl3")]
pub use native::SdlApp;
