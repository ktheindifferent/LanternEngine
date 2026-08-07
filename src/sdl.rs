use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr::null;

use crate::{Frame, Input, KEY_COUNT};

const SDL_INIT_VIDEO: u32 = 0x0000_0020;
const SDL_INIT_AUDIO: u32 = 0x0000_0010;
const SDL_WINDOWPOS_CENTERED: i32 = 0x2fff_0000;
const SDL_WINDOW_SHOWN: u32 = 0x0000_0004;
const SDL_WINDOW_FULLSCREEN_DESKTOP: u32 = 0x0000_1001;
const SDL_TEXTUREACCESS_STREAMING: i32 = 1;
const SDL_PIXELFORMAT_ARGB8888: u32 = 0x1636_2004;
const AUDIO_F32SYS: u16 = 0x8120;
const SDL_QUIT: u32 = 0x100;
const SDL_KEYDOWN: u32 = 0x300;
const SDL_KEYUP: u32 = 0x301;
const SDL_MOUSEMOTION: u32 = 0x400;
const SDL_MOUSEBUTTONDOWN: u32 = 0x401;
const SDL_MOUSEBUTTONUP: u32 = 0x402;
const SDL_MOUSEWHEEL: u32 = 0x403;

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
#[derive(Clone, Copy)]
struct SDL_Event {
    data: [u8; 56],
}

type SdlAudioDeviceId = u32;

#[repr(C)]
struct SDL_AudioSpec {
    freq: c_int,
    format: u16,
    channels: u8,
    silence: u8,
    samples: u16,
    padding: u16,
    size: u32,
    callback: Option<extern "C" fn(*mut c_void, *mut u8, c_int)>,
    userdata: *mut c_void,
}

unsafe extern "C" {
    fn SDL_Init(flags: u32) -> c_int;
    fn SDL_Quit();
    fn SDL_CreateWindow(
        title: *const c_char,
        x: c_int,
        y: c_int,
        w: c_int,
        h: c_int,
        flags: u32,
    ) -> *mut SDL_Window;
    fn SDL_CreateRenderer(window: *mut SDL_Window, index: c_int, flags: u32) -> *mut SDL_Renderer;
    fn SDL_CreateTexture(
        renderer: *mut SDL_Renderer,
        format: u32,
        access: c_int,
        w: c_int,
        h: c_int,
    ) -> *mut SDL_Texture;
    fn SDL_RenderSetLogicalSize(renderer: *mut SDL_Renderer, w: c_int, h: c_int) -> c_int;
    fn SDL_DestroyTexture(texture: *mut SDL_Texture);
    fn SDL_DestroyRenderer(renderer: *mut SDL_Renderer);
    fn SDL_DestroyWindow(window: *mut SDL_Window);
    fn SDL_SetWindowFullscreen(window: *mut SDL_Window, flags: u32) -> c_int;
    fn SDL_PollEvent(event: *mut SDL_Event) -> c_int;
    fn SDL_GetPerformanceCounter() -> u64;
    fn SDL_GetPerformanceFrequency() -> u64;
    fn SDL_SetRelativeMouseMode(enabled: c_int) -> c_int;
    fn SDL_UpdateTexture(
        texture: *mut SDL_Texture,
        rect: *const c_void,
        pixels: *const c_void,
        pitch: c_int,
    ) -> c_int;
    fn SDL_RenderClear(renderer: *mut SDL_Renderer) -> c_int;
    fn SDL_RenderCopy(
        renderer: *mut SDL_Renderer,
        texture: *mut SDL_Texture,
        srcrect: *const c_void,
        dstrect: *const c_void,
    ) -> c_int;
    fn SDL_RenderPresent(renderer: *mut SDL_Renderer);
    fn SDL_OpenAudioDevice(
        device: *const c_char,
        iscapture: c_int,
        desired: *const SDL_AudioSpec,
        obtained: *mut SDL_AudioSpec,
        allowed_changes: c_int,
    ) -> SdlAudioDeviceId;
    fn SDL_CloseAudioDevice(dev: SdlAudioDeviceId);
    fn SDL_PauseAudioDevice(dev: SdlAudioDeviceId, pause_on: c_int);
    fn SDL_QueueAudio(dev: SdlAudioDeviceId, data: *const c_void, len: u32) -> c_int;
    fn SDL_GetQueuedAudioSize(dev: SdlAudioDeviceId) -> u32;
    fn SDL_GetError() -> *const c_char;
}

pub struct SdlApp {
    window: *mut SDL_Window,
    renderer: *mut SDL_Renderer,
    texture: *mut SDL_Texture,
    audio: SdlAudioDeviceId,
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
            if SDL_Init(SDL_INIT_VIDEO | SDL_INIT_AUDIO) != 0 {
                return Err(last_error());
            }
            let title =
                CString::new(title).map_err(|_| "window title contains null".to_string())?;
            let flags = if fullscreen {
                SDL_WINDOW_SHOWN | SDL_WINDOW_FULLSCREEN_DESKTOP
            } else {
                SDL_WINDOW_SHOWN
            };
            let window = SDL_CreateWindow(
                title.as_ptr(),
                SDL_WINDOWPOS_CENTERED,
                SDL_WINDOWPOS_CENTERED,
                width * scale,
                height * scale,
                flags,
            );
            if window.is_null() {
                return Err(last_error());
            }

            let renderer = SDL_CreateRenderer(window, -1, 0);
            if renderer.is_null() {
                return Err(last_error());
            }
            if SDL_RenderSetLogicalSize(renderer, width, height) != 0 {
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

            if SDL_SetRelativeMouseMode(if capture_mouse { 1 } else { 0 }) != 0 {
                return Err(last_error());
            }

            let desired = SDL_AudioSpec {
                freq: 44_100,
                format: AUDIO_F32SYS,
                channels: 2,
                silence: 0,
                samples: 1024,
                padding: 0,
                size: 0,
                callback: None,
                userdata: std::ptr::null_mut(),
            };
            let mut obtained = SDL_AudioSpec {
                freq: 0,
                format: 0,
                channels: 0,
                silence: 0,
                samples: 0,
                padding: 0,
                size: 0,
                callback: None,
                userdata: std::ptr::null_mut(),
            };
            let audio = SDL_OpenAudioDevice(null(), 0, &desired, &mut obtained, 0);
            let sample_rate = if audio != 0 { obtained.freq } else { 44_100 };
            if audio != 0 {
                SDL_PauseAudioDevice(audio, 0);
            }

            Ok(Self {
                window,
                renderer,
                texture,
                audio,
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
        if freq == 0 {
            0.0
        } else {
            freq as f64
        }
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) -> Result<(), String> {
        unsafe {
            let flags = if fullscreen {
                SDL_WINDOW_FULLSCREEN_DESKTOP
            } else {
                0
            };
            if SDL_SetWindowFullscreen(self.window, flags) != 0 {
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
            if SDL_SetRelativeMouseMode(if captured { 1 } else { 0 }) != 0 {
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
            let mut event = SDL_Event { data: [0; 56] };
            while SDL_PollEvent(&mut event) != 0 {
                let kind = u32_at(&event, 0);
                match kind {
                    SDL_QUIT => input.quit = true,
                    SDL_KEYDOWN | SDL_KEYUP => {
                        let scancode = i32_at(&event, 16) as usize;
                        if scancode < KEY_COUNT {
                            let down = kind == SDL_KEYDOWN;
                            input.pressed[scancode] |= down && !input.keys[scancode];
                            input.keys[scancode] = down;
                        }
                    }
                    SDL_MOUSEMOTION => {
                        input.mouse_x = i32_at(&event, 20);
                        input.mouse_y = i32_at(&event, 24);
                        input.mouse_dx += i32_at(&event, 28);
                        input.mouse_dy += i32_at(&event, 32);
                        input.update_drag_state(input.mouse_x, input.mouse_y);
                    }
                    SDL_MOUSEBUTTONDOWN | SDL_MOUSEBUTTONUP => {
                        let x = i32_at(&event, 20);
                        let y = i32_at(&event, 24);
                        input.mouse_x = x;
                        input.mouse_y = y;
                        let button = event.data[16];
                        input.set_mouse_button(button, kind == SDL_MOUSEBUTTONDOWN, x, y);
                    }
                    SDL_MOUSEWHEEL => {
                        input.mouse_wheel_x += i32_at(&event, 16);
                        input.mouse_wheel_y += i32_at(&event, 20);
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn present(&mut self, frame: &Frame) -> Result<(), String> {
        unsafe {
            if SDL_UpdateTexture(
                self.texture,
                null(),
                frame.pixels().as_ptr().cast(),
                self.width * 4,
            ) != 0
            {
                return Err(last_error());
            }
            SDL_RenderClear(self.renderer);
            SDL_RenderCopy(self.renderer, self.texture, null(), null());
            SDL_RenderPresent(self.renderer);
        }
        Ok(())
    }

    pub fn queue_audio(&mut self, samples: &[f32]) -> Result<(), String> {
        if self.audio == 0 || samples.is_empty() {
            return Ok(());
        }
        unsafe {
            if SDL_GetQueuedAudioSize(self.audio) > self.sample_rate as u32 * 4 * 2 {
                return Ok(());
            }
            let len = std::mem::size_of_val(samples) as u32;
            if SDL_QueueAudio(self.audio, samples.as_ptr().cast(), len) != 0 {
                return Err(last_error());
            }
        }
        Ok(())
    }
}

impl Drop for SdlApp {
    fn drop(&mut self) {
        unsafe {
            if self.audio != 0 {
                SDL_CloseAudioDevice(self.audio);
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
