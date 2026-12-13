#[cfg(feature = "rustv")]
#[path = "rustv/pointer_sdl.rs"]
mod pointer;

mod native {
    #[cfg(not(target_os = "emscripten"))]
    use std::ffi::CStr;
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::ptr::null;
    #[cfg(target_os = "android")]
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::{
        Frame, GAMEPAD_AXIS_COUNT, GAMEPAD_BUTTON_COUNT, GamepadButton, GraphicsBackendKind, Input,
        KEY_COUNT, NativeMultisampling, PresentationInput, SoftwarePresentation, SystemCursor,
    };
    use sdl3_sys::audio::{SDL_AUDIO_F32, SDL_AudioSpec};
    #[cfg(not(target_os = "emscripten"))]
    use sdl3_sys::clipboard::{SDL_GetClipboardText, SDL_SetClipboardText};
    #[cfg(not(target_os = "emscripten"))]
    use sdl3_sys::gamepad::SDL_GetGamepads;
    use sdl3_sys::gamepad::{
        SDL_CloseGamepad, SDL_Gamepad, SDL_GamepadAxis as SysGamepadAxis,
        SDL_GamepadButton as SysGamepadButton, SDL_GamepadConnected, SDL_GetGamepadAxis,
        SDL_GetGamepadButton, SDL_GetGamepadID, SDL_GetGamepadName, SDL_OpenGamepad,
        SDL_RumbleGamepad,
    };
    #[cfg(target_os = "android")]
    use sdl3_sys::hints::SDL_HINT_ANDROID_BLOCK_ON_PAUSE;
    use sdl3_sys::hints::{SDL_HINT_MOUSE_RELATIVE_SYSTEM_SCALE, SDL_SetHint};
    use sdl3_sys::joystick::SDL_JoystickID;
    use sdl3_sys::mouse::{
        SDL_CreateSystemCursor, SDL_Cursor, SDL_DestroyCursor, SDL_GetDefaultCursor, SDL_SetCursor,
        SDL_SystemCursor,
    };
    #[cfg(not(target_os = "emscripten"))]
    use sdl3_sys::stdinc::SDL_free;
    #[cfg(not(target_os = "emscripten"))]
    use sdl3_sys::version::{
        SDL_GetVersion, SDL_VERSIONNUM_MAJOR, SDL_VERSIONNUM_MICRO, SDL_VERSIONNUM_MINOR,
    };
    #[cfg(target_os = "emscripten")]
    use sdl3_sys::video::{
        SDL_GL_CONTEXT_MAJOR_VERSION, SDL_GL_CONTEXT_MINOR_VERSION, SDL_GL_CONTEXT_PROFILE_ES,
        SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CreateContext, SDL_GL_DEPTH_SIZE,
        SDL_GL_DestroyContext, SDL_GL_GetProcAddress, SDL_GL_MULTISAMPLEBUFFERS,
        SDL_GL_MULTISAMPLESAMPLES, SDL_GL_SetAttribute, SDL_GL_SetSwapInterval, SDL_GL_SwapWindow,
    };
    #[cfg(not(target_os = "emscripten"))]
    use sdl3_sys::{
        pixels::SDL_PIXELFORMAT_RGBA32,
        rect::SDL_Point,
        surface::{SDL_CreateSurfaceFrom, SDL_DestroySurface},
        video::{
            SDL_HitTestResult, SDL_SetWindowHitTest, SDL_SetWindowIcon, SDL_Window as SysSdlWindow,
        },
    };

    const SDL_INIT_VIDEO: u32 = 0x0000_0020;
    const SDL_INIT_AUDIO: u32 = 0x0000_0010;
    const SDL_INIT_GAMEPAD: u32 = 0x0000_2000;
    const SDL_WINDOW_FULLSCREEN: u64 = 0x0000_0000_0000_0001;
    const SDL_WINDOW_OPENGL: u64 = 0x0000_0000_0000_0002;
    const SDL_WINDOW_BORDERLESS: u64 = 0x0000_0000_0000_0010;
    const SDL_WINDOW_RESIZABLE: u64 = 0x0000_0000_0000_0020;
    const SDL_WINDOW_MINIMIZED: u64 = 0x0000_0000_0000_0040;
    const SDL_WINDOW_MAXIMIZED: u64 = 0x0000_0000_0000_0080;
    const SDL_WINDOW_HIGH_PIXEL_DENSITY: u64 = 0x0000_0000_0000_2000;
    const SDL_TEXTUREACCESS_STREAMING: c_int = 1;
    const SDL_PIXELFORMAT_ARGB8888: u32 = 0x1636_2004;
    const SDL_LOGICAL_PRESENTATION_DISABLED: c_int = 0;
    const SDL_LOGICAL_PRESENTATION_STRETCH: c_int = 1;
    const SDL_LOGICAL_PRESENTATION_LETTERBOX: c_int = 2;
    const SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK: u32 = 0xffff_ffff;
    const SDL_AUDIO_PREROLL_MILLISECONDS: usize = 120;
    const SDL_EVENT_QUIT: u32 = 0x100;
    #[cfg(target_os = "android")]
    const SDL_EVENT_WILL_ENTER_BACKGROUND: u32 = 259;
    #[cfg(target_os = "android")]
    const SDL_EVENT_DID_ENTER_BACKGROUND: u32 = 260;
    #[cfg(target_os = "android")]
    const SDL_EVENT_WILL_ENTER_FOREGROUND: u32 = 261;
    #[cfg(target_os = "android")]
    const SDL_EVENT_DID_ENTER_FOREGROUND: u32 = 262;
    const SDL_EVENT_KEY_DOWN: u32 = 0x300;
    const SDL_EVENT_KEY_UP: u32 = 0x301;
    const SDL_EVENT_TEXT_INPUT: u32 = 0x303;
    const SDL_EVENT_MOUSE_MOTION: u32 = 0x400;
    const SDL_EVENT_MOUSE_BUTTON_DOWN: u32 = 0x401;
    const SDL_EVENT_MOUSE_BUTTON_UP: u32 = 0x402;
    const SDL_EVENT_MOUSE_WHEEL: u32 = 0x403;
    const SDL_EVENT_GAMEPAD_AXIS_MOTION: u32 =
        sdl3_sys::events::SDL_EVENT_GAMEPAD_AXIS_MOTION.value();
    const SDL_EVENT_GAMEPAD_BUTTON_DOWN: u32 =
        sdl3_sys::events::SDL_EVENT_GAMEPAD_BUTTON_DOWN.value();
    const SDL_EVENT_GAMEPAD_BUTTON_UP: u32 = sdl3_sys::events::SDL_EVENT_GAMEPAD_BUTTON_UP.value();
    const SDL_EVENT_GAMEPAD_ADDED: u32 = sdl3_sys::events::SDL_EVENT_GAMEPAD_ADDED.value();
    const SDL_EVENT_GAMEPAD_REMOVED: u32 = sdl3_sys::events::SDL_EVENT_GAMEPAD_REMOVED.value();
    const SDL_EVENT_DROP_FILE: u32 = 0x1000;
    const SDL_EVENT_DROP_BEGIN: u32 = 0x1002;
    const SDL_EVENT_DROP_COMPLETE: u32 = 0x1003;
    const SDL_MOUSEWHEEL_FLIPPED: c_int = 1;
    const SDL_SCANCODE_V: SdlScancode = 25;
    const SDL_KMOD_CTRL_OR_GUI: SdlKeymod = 0x0040 | 0x0080 | 0x0400 | 0x0800;
    #[cfg(not(target_os = "emscripten"))]
    const MAX_CLIPBOARD_TEXT_BYTES: usize = 64 * 1024;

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

    type SdlWindowId = u32;
    type SdlKeyboardId = u32;
    type SdlMouseId = u32;
    type SdlMouseButtonFlags = u32;
    type SdlKeycode = u32;
    type SdlKeymod = u16;
    type SdlScancode = c_int;
    type SdlMouseWheelDirection = c_int;

    #[repr(C)]
    union SDL_Event {
        #[cfg(feature = "rustv")]
        typed: sdl3_sys::events::SDL_Event,
        type_: u32,
        key: SDL_KeyboardEvent,
        text: SDL_TextInputEvent,
        motion: SDL_MouseMotionEvent,
        button: SDL_MouseButtonEvent,
        wheel: SDL_MouseWheelEvent,
        gamepad_axis: SDL_GamepadAxisEvent,
        gamepad_button: SDL_GamepadButtonEvent,
        gamepad_device: SDL_GamepadDeviceEvent,
        drop_event: SDL_DropEvent,
        padding: [u8; 128],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_KeyboardEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        window_id: SdlWindowId,
        which: SdlKeyboardId,
        scancode: SdlScancode,
        key: SdlKeycode,
        keymod: SdlKeymod,
        raw: u16,
        down: bool,
        repeat: bool,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_TextInputEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        window_id: SdlWindowId,
        text: *const c_char,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_MouseMotionEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        window_id: SdlWindowId,
        which: SdlMouseId,
        state: SdlMouseButtonFlags,
        x: f32,
        y: f32,
        xrel: f32,
        yrel: f32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_MouseButtonEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        window_id: SdlWindowId,
        which: SdlMouseId,
        button: u8,
        down: bool,
        clicks: u8,
        padding: u8,
        x: f32,
        y: f32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_MouseWheelEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        window_id: SdlWindowId,
        which: SdlMouseId,
        x: f32,
        y: f32,
        direction: SdlMouseWheelDirection,
        mouse_x: f32,
        mouse_y: f32,
        integer_x: i32,
        integer_y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_GamepadAxisEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        which: u32,
        axis: u8,
        padding1: u8,
        padding2: u8,
        padding3: u8,
        value: i16,
        padding4: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_GamepadButtonEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        which: u32,
        button: u8,
        down: bool,
        padding1: u8,
        padding2: u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_GamepadDeviceEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        which: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SDL_DropEvent {
        type_: u32,
        reserved: u32,
        timestamp: u64,
        window_id: SdlWindowId,
        x: f32,
        y: f32,
        source: *const c_char,
        data: *const c_char,
    }

    type SdlAudioStreamCallback = Option<
        extern "C" fn(
            userdata: *mut c_void,
            stream: *mut SDL_AudioStream,
            additional_amount: c_int,
            total_amount: c_int,
        ),
    >;

    #[cfg(target_os = "android")]
    type SdlEventFilter = Option<unsafe extern "C" fn(*mut c_void, *mut SDL_Event) -> bool>;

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
        #[cfg(target_os = "emscripten")]
        fn SDL_SetRenderVSync(renderer: *mut SDL_Renderer, vsync: c_int) -> bool;
        fn SDL_ConvertEventToRenderCoordinates(
            renderer: *mut SDL_Renderer,
            event: *mut SDL_Event,
        ) -> bool;
        fn SDL_DestroyTexture(texture: *mut SDL_Texture);
        fn SDL_DestroyRenderer(renderer: *mut SDL_Renderer);
        fn SDL_DestroyWindow(window: *mut SDL_Window);
        fn SDL_GetWindowFlags(window: *mut SDL_Window) -> u64;
        fn SDL_MaximizeWindow(window: *mut SDL_Window) -> bool;
        fn SDL_MinimizeWindow(window: *mut SDL_Window) -> bool;
        fn SDL_RestoreWindow(window: *mut SDL_Window) -> bool;
        fn SDL_SetWindowMinimumSize(window: *mut SDL_Window, width: c_int, height: c_int) -> bool;
        fn SDL_SetWindowFullscreen(window: *mut SDL_Window, fullscreen: bool) -> bool;
        fn SDL_SyncWindow(window: *mut SDL_Window) -> bool;
        #[cfg(target_os = "emscripten")]
        fn SDL_SetWindowSize(window: *mut SDL_Window, width: c_int, height: c_int) -> bool;
        fn SDL_GetWindowSize(window: *mut SDL_Window, w: *mut c_int, h: *mut c_int) -> bool;
        fn SDL_GetWindowSizeInPixels(window: *mut SDL_Window, w: *mut c_int, h: *mut c_int)
        -> bool;
        #[cfg(target_os = "emscripten")]
        fn emscripten_get_canvas_element_size(
            target: *const c_char,
            width: *mut c_int,
            height: *mut c_int,
        ) -> c_int;
        #[cfg(target_os = "emscripten")]
        fn emscripten_set_canvas_element_size(
            target: *const c_char,
            width: c_int,
            height: c_int,
        ) -> c_int;
        fn SDL_PollEvent(event: *mut SDL_Event) -> bool;
        #[cfg(target_os = "android")]
        fn SDL_AddEventWatch(filter: SdlEventFilter, userdata: *mut c_void) -> bool;
        #[cfg(target_os = "android")]
        fn SDL_RemoveEventWatch(filter: SdlEventFilter, userdata: *mut c_void);
        #[cfg(not(target_os = "emscripten"))]
        fn SDL_WaitEventTimeout(event: *mut SDL_Event, timeout_ms: c_int) -> bool;
        #[cfg(not(target_os = "emscripten"))]
        fn SDL_GetPerformanceCounter() -> u64;
        #[cfg(not(target_os = "emscripten"))]
        fn SDL_GetPerformanceFrequency() -> u64;
        fn SDL_SetWindowRelativeMouseMode(window: *mut SDL_Window, enabled: bool) -> bool;
        fn SDL_StartTextInput(window: *mut SDL_Window) -> bool;
        fn SDL_StopTextInput(window: *mut SDL_Window) -> bool;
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
        renderer: Option<SoftwarePresenter>,
        #[cfg(target_os = "emscripten")]
        gl_context: *mut c_void,
        audio_stream: *mut SDL_AudioStream,
        gamepads: Vec<OpenedGamepad>,
        active_gamepad_id: Option<u32>,
        sample_rate: i32,
        width: i32,
        #[cfg(target_os = "emscripten")]
        browser_drawable_extent: (i32, i32),
        fullscreen: bool,
        mouse_captured: bool,
        system_cursor: SystemCursor,
        owned_system_cursor: *mut SDL_Cursor,
        text_input_active: bool,
        #[cfg(not(target_os = "emscripten"))]
        window_hit_test: Option<Box<WindowHitTestState>>,
        #[cfg(target_os = "android")]
        backgrounded: Option<Box<AtomicBool>>,
    }

    #[cfg(not(target_os = "emscripten"))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct WindowHitTestState {
        drag_x: i32,
        drag_y: i32,
        drag_width: i32,
        drag_height: i32,
        resize_border: i32,
    }

    struct SoftwarePresenter {
        renderer: *mut SDL_Renderer,
        texture: *mut SDL_Texture,
        texture_width: i32,
        texture_height: i32,
    }

    struct OpenedGamepad {
        id: u32,
        handle: *mut SDL_Gamepad,
        name: String,
    }

    impl SdlApp {
        #[allow(clippy::too_many_arguments)]
        pub fn new(
            title: &str,
            width: i32,
            height: i32,
            scale: i32,
            fullscreen: bool,
            window_decorations: bool,
            software_presentation: SoftwarePresentation,
            high_pixel_density: bool,
            capture_mouse: bool,
            relative_mouse_system_scale: bool,
            android_background_updates: bool,
            audio_enabled: bool,
            graphics_backend: GraphicsBackendKind,
            _native_multisampling: NativeMultisampling,
        ) -> Result<Self, String> {
            unsafe {
                // Set this before mouse initialization so the first relative
                // event uses a single, deterministic scaling mode. SDL gives
                // environment variables priority, allowing users to override
                // the game setting for diagnostics.
                let _ = SDL_SetHint(
                    SDL_HINT_MOUSE_RELATIVE_SYSTEM_SCALE,
                    relative_mouse_system_scale_value(relative_mouse_system_scale),
                );
                #[cfg(target_os = "android")]
                let _ = SDL_SetHint(
                    SDL_HINT_ANDROID_BLOCK_ON_PAUSE,
                    android_block_on_pause_value(android_background_updates),
                );
                #[cfg(not(target_os = "android"))]
                let _ = android_background_updates;
                let init_flags = SDL_INIT_VIDEO
                    | SDL_INIT_GAMEPAD
                    | if audio_enabled { SDL_INIT_AUDIO } else { 0 };
                if !SDL_Init(init_flags) {
                    return Err(last_error());
                }
                #[cfg(target_os = "emscripten")]
                if graphics_backend == GraphicsBackendKind::WebGl {
                    if !SDL_GL_SetAttribute(
                        SDL_GL_CONTEXT_PROFILE_MASK,
                        SDL_GL_CONTEXT_PROFILE_ES.0,
                    ) || !SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 3)
                        || !SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 0)
                        || !SDL_GL_SetAttribute(SDL_GL_DEPTH_SIZE, 24)
                        || !SDL_GL_SetAttribute(
                            SDL_GL_MULTISAMPLEBUFFERS,
                            i32::from(_native_multisampling.samples() > 1),
                        )
                        || !SDL_GL_SetAttribute(
                            SDL_GL_MULTISAMPLESAMPLES,
                            i32::from(_native_multisampling.samples()),
                        )
                    {
                        return Err(format!(
                            "failed to request the WebGL 2 context: {}",
                            last_error()
                        ));
                    }
                }
                let title =
                    CString::new(title).map_err(|_| "window title contains null".to_string())?;
                let flags = window_flags(
                    fullscreen,
                    window_decorations,
                    high_pixel_density,
                    graphics_backend,
                );
                let window = SDL_CreateWindow(title.as_ptr(), width * scale, height * scale, flags);
                if window.is_null() {
                    return Err(last_error());
                }

                #[cfg(target_os = "emscripten")]
                let gl_context = if graphics_backend == GraphicsBackendKind::WebGl {
                    let mut context = SDL_GL_CreateContext(window.cast());
                    if context.is_null() && _native_multisampling.samples() > 1 {
                        // Browsers expose antialiasing as a context capability,
                        // not a guaranteed exact sample count. Retry without it
                        // instead of turning an unsupported quality request into
                        // a startup failure.
                        let _ = SDL_GL_SetAttribute(SDL_GL_MULTISAMPLEBUFFERS, 0);
                        let _ = SDL_GL_SetAttribute(SDL_GL_MULTISAMPLESAMPLES, 1);
                        context = SDL_GL_CreateContext(window.cast());
                    }
                    if context.is_null() {
                        SDL_DestroyWindow(window);
                        return Err(format!(
                            "failed to create the WebGL 2 context: {}",
                            last_error()
                        ));
                    }
                    // Browser presentation is already paced by
                    // requestAnimationFrame. Asking ANGLE for an additional
                    // swap interval can serialize the WebGL command queue a
                    // second time (and is especially costly on Vulkan-backed
                    // browsers), so keep SDL's swap unthrottled here.
                    let _ = SDL_GL_SetSwapInterval(0);
                    context.cast()
                } else {
                    std::ptr::null_mut()
                };

                let renderer = if graphics_backend == GraphicsBackendKind::Software {
                    #[cfg(target_os = "emscripten")]
                    pin_browser_software_extent(window, width, height, software_presentation)?;
                    let renderer = SDL_CreateRenderer(window, null());
                    if renderer.is_null() {
                        return Err(last_error());
                    }
                    if !SDL_SetRenderLogicalPresentation(
                        renderer,
                        width,
                        height,
                        logical_presentation_mode(software_presentation),
                    ) {
                        SDL_DestroyRenderer(renderer);
                        return Err(last_error());
                    }
                    #[cfg(target_os = "emscripten")]
                    let _ = SDL_SetRenderVSync(renderer, 0);
                    let texture = SDL_CreateTexture(
                        renderer,
                        SDL_PIXELFORMAT_ARGB8888,
                        SDL_TEXTUREACCESS_STREAMING,
                        width,
                        height,
                    );
                    if texture.is_null() {
                        SDL_DestroyRenderer(renderer);
                        return Err(last_error());
                    }
                    Some(SoftwarePresenter {
                        renderer,
                        texture,
                        texture_width: width,
                        texture_height: height,
                    })
                } else {
                    None
                };

                if !SDL_SetWindowRelativeMouseMode(window, capture_mouse) {
                    return Err(last_error());
                }
                let sample_rate = 44_100;
                let audio_stream = if audio_enabled {
                    let desired = SDL_AudioSpec {
                        format: SDL_AUDIO_F32,
                        channels: 2,
                        freq: sample_rate,
                    };
                    let stream = SDL_OpenAudioDeviceStream(
                        SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK,
                        &desired,
                        None,
                        std::ptr::null_mut(),
                    );
                    if stream.is_null() {
                        return Err(format!(
                            "failed to open the default SDL audio device: {}",
                            last_error()
                        ));
                    }
                    let preroll = vec![0.0_f32; audio_preroll_sample_count(sample_rate)];
                    if !SDL_PutAudioStreamData(
                        stream,
                        preroll.as_ptr().cast(),
                        std::mem::size_of_val(preroll.as_slice()) as c_int,
                    ) {
                        let error = last_error();
                        SDL_DestroyAudioStream(stream);
                        return Err(format!(
                            "failed to prime the default SDL audio device: {error}"
                        ));
                    }
                    if !SDL_ResumeAudioStreamDevice(stream) {
                        let error = last_error();
                        SDL_DestroyAudioStream(stream);
                        return Err(format!(
                            "failed to resume the default SDL audio device: {}",
                            error
                        ));
                    }
                    stream
                } else {
                    std::ptr::null_mut()
                };

                #[cfg(target_os = "android")]
                let backgrounded = if android_background_updates {
                    let mut state = Box::new(AtomicBool::new(false));
                    let userdata = (&mut *state as *mut AtomicBool).cast::<c_void>();
                    if !SDL_AddEventWatch(Some(android_lifecycle_event_watch), userdata) {
                        return Err(format!(
                            "failed to monitor Android lifecycle events: {}",
                            last_error()
                        ));
                    }
                    Some(state)
                } else {
                    None
                };

                let mut app = Self {
                    window,
                    renderer,
                    #[cfg(target_os = "emscripten")]
                    gl_context,
                    audio_stream,
                    gamepads: Vec::new(),
                    active_gamepad_id: None,
                    sample_rate,
                    width,
                    #[cfg(target_os = "emscripten")]
                    browser_drawable_extent: (width, height),
                    fullscreen,
                    mouse_captured: capture_mouse,
                    system_cursor: SystemCursor::Default,
                    owned_system_cursor: std::ptr::null_mut(),
                    text_input_active: false,
                    #[cfg(not(target_os = "emscripten"))]
                    window_hit_test: None,
                    #[cfg(target_os = "android")]
                    backgrounded,
                };
                app.open_existing_gamepads();
                Ok(app)
            }
        }

        pub fn fullscreen(&self) -> bool {
            self.fullscreen
        }

        #[cfg(not(target_os = "emscripten"))]
        fn open_existing_gamepads(&mut self) {
            unsafe {
                let mut count = 0;
                let ids = SDL_GetGamepads(&mut count);
                if ids.is_null() || count <= 0 {
                    return;
                }
                for &id in std::slice::from_raw_parts(ids, count as usize) {
                    self.open_gamepad(id.into());
                }
                SDL_free(ids.cast());
            }
        }

        #[cfg(target_os = "emscripten")]
        fn open_existing_gamepads(&mut self) {}

        fn open_gamepad(&mut self, id: u32) {
            if self.gamepads.iter().any(|gamepad| gamepad.id == id) {
                return;
            }
            let handle = unsafe { SDL_OpenGamepad(SDL_JoystickID(id)) };
            if handle.is_null() {
                return;
            }
            let opened_id = unsafe { SDL_GetGamepadID(handle) };
            let id = if opened_id == SDL_JoystickID(0) {
                id
            } else {
                opened_id.into()
            };
            let name = gamepad_name(handle);
            if gamepad_diagnostics_enabled() {
                eprintln!("Lantern gamepad connected id={} name={}", id, name);
            }
            self.gamepads.push(OpenedGamepad { id, handle, name });
            self.active_gamepad_id.get_or_insert(id);
        }

        fn close_gamepad(&mut self, id: u32) {
            let Some(index) = self.gamepads.iter().position(|gamepad| gamepad.id == id) else {
                return;
            };
            let gamepad = self.gamepads.remove(index);
            if gamepad_diagnostics_enabled() {
                eprintln!(
                    "Lantern gamepad disconnected id={} name={}",
                    id, gamepad.name
                );
            }
            unsafe { SDL_CloseGamepad(gamepad.handle) };
            if self.active_gamepad_id == Some(id) {
                self.active_gamepad_id = self.gamepads.first().map(|gamepad| gamepad.id);
            }
        }

        fn activate_gamepad(&mut self, id: u32) -> bool {
            if !self.gamepads.iter().any(|gamepad| gamepad.id == id) {
                self.open_gamepad(id);
            }
            if self.gamepads.iter().any(|gamepad| gamepad.id == id) {
                self.active_gamepad_id = Some(id);
                true
            } else {
                false
            }
        }

        fn sync_gamepad_input(
            &self,
            input: &mut Input,
            event_pressed: [bool; GAMEPAD_BUTTON_COUNT],
            event_released: [bool; GAMEPAD_BUTTON_COUNT],
        ) {
            let Some(gamepad) = self
                .active_gamepad_id
                .and_then(|id| self.gamepads.iter().find(|gamepad| gamepad.id == id))
                .filter(|gamepad| unsafe { SDL_GamepadConnected(gamepad.handle) })
            else {
                input.sync_gamepad_state(
                    false,
                    None,
                    [0.0; GAMEPAD_AXIS_COUNT],
                    [false; GAMEPAD_BUTTON_COUNT],
                    event_pressed,
                    event_released,
                );
                return;
            };
            let mut axes = [0.0; GAMEPAD_AXIS_COUNT];
            for (index, axis) in [
                SysGamepadAxis::LEFTX,
                SysGamepadAxis::LEFTY,
                SysGamepadAxis::RIGHTX,
                SysGamepadAxis::RIGHTY,
                SysGamepadAxis::LEFT_TRIGGER,
                SysGamepadAxis::RIGHT_TRIGGER,
            ]
            .into_iter()
            .enumerate()
            {
                axes[index] = normalized_gamepad_axis(index, unsafe {
                    SDL_GetGamepadAxis(gamepad.handle, axis)
                });
            }
            let mut buttons = [false; GAMEPAD_BUTTON_COUNT];
            for (index, down) in buttons
                .iter_mut()
                .enumerate()
                .take(GamepadButton::LeftTrigger as usize)
            {
                *down = unsafe {
                    SDL_GetGamepadButton(gamepad.handle, SysGamepadButton::new(index as c_int))
                };
            }
            input.sync_gamepad_state(
                true,
                Some(&gamepad.name),
                axes,
                buttons,
                event_pressed,
                event_released,
            );
        }

        pub fn maximized(&self) -> bool {
            unsafe { SDL_GetWindowFlags(self.window) & SDL_WINDOW_MAXIMIZED != 0 }
        }

        pub fn minimized(&self) -> bool {
            unsafe { SDL_GetWindowFlags(self.window) & SDL_WINDOW_MINIMIZED != 0 }
        }

        /// Reports whether Android has paused the activity while background
        /// updates remain enabled.
        #[cfg(target_os = "android")]
        pub fn backgrounded(&self) -> bool {
            self.backgrounded
                .as_ref()
                .is_some_and(|state| state.load(Ordering::Acquire))
        }

        /// Returns the SDL3 runtime actually linked into the native process.
        #[cfg(not(target_os = "emscripten"))]
        pub fn runtime_version(&self) -> (i32, i32, i32) {
            let version = SDL_GetVersion();
            (
                SDL_VERSIONNUM_MAJOR(version),
                SDL_VERSIONNUM_MINOR(version),
                SDL_VERSIONNUM_MICRO(version),
            )
        }

        /// Returns the window-coordinate extent used by SDL pointer events.
        ///
        /// This can differ from [`Self::drawable_extent`] on high-density
        /// displays, where one window coordinate covers multiple physical
        /// drawable pixels.
        pub fn window_extent(&self) -> Result<(u32, u32), String> {
            let mut width = 0;
            let mut height = 0;
            unsafe {
                if !SDL_GetWindowSize(self.window, &mut width, &mut height) {
                    return Err(last_error());
                }
            }
            Ok((width.max(0) as u32, height.max(0) as u32))
        }

        /// Returns the native drawable's current physical pixel extent.
        ///
        /// This can differ from the logical window size on high-density
        /// displays, after entering desktop fullscreen, or when a browser
        /// host resizes its canvas backing store.
        pub fn drawable_extent(&self) -> Result<(u32, u32), String> {
            let mut width = 0;
            let mut height = 0;
            #[cfg(target_os = "emscripten")]
            unsafe {
                if emscripten_get_canvas_element_size(c"#canvas".as_ptr(), &mut width, &mut height)
                    == 0
                {
                    return Ok((width.max(0) as u32, height.max(0) as u32));
                }
            }
            unsafe {
                if !SDL_GetWindowSizeInPixels(self.window, &mut width, &mut height) {
                    return Err(last_error());
                }
            }
            Ok((width.max(0) as u32, height.max(0) as u32))
        }

        #[cfg(target_os = "emscripten")]
        pub fn sync_browser_drawable_extent(
            &mut self,
            width: u32,
            height: u32,
        ) -> Result<(), String> {
            let width = i32::try_from(width)
                .map_err(|_| "browser drawable width exceeds SDL limits".to_string())?;
            let height = i32::try_from(height)
                .map_err(|_| "browser drawable height exceeds SDL limits".to_string())?;
            if self.browser_drawable_extent == (width, height) {
                return Ok(());
            }
            unsafe {
                if !SDL_SetWindowSize(self.window, width, height) {
                    return Err(last_error());
                }
            }
            self.browser_drawable_extent = (width, height);
            Ok(())
        }

        /// Records a browser-owned WebGL backing extent without asking SDL to
        /// resize the window. On high-density Firefox builds, feeding physical
        /// canvas pixels back through `SDL_SetWindowSize` treats them as CSS
        /// coordinates and multiplies them by device scale on every frame.
        #[cfg(target_os = "emscripten")]
        pub fn observe_browser_drawable_extent(
            &mut self,
            width: u32,
            height: u32,
        ) -> Result<(), String> {
            let width = i32::try_from(width)
                .map_err(|_| "browser drawable width exceeds SDL limits".to_string())?;
            let height = i32::try_from(height)
                .map_err(|_| "browser drawable height exceeds SDL limits".to_string())?;
            self.browser_drawable_extent = (width, height);
            Ok(())
        }

        /// Reasserts the authored software framebuffer after responsive CSS
        /// has laid out an Emscripten canvas. SDL's browser resize observer can
        /// otherwise promote the backing store to the element's CSS extent,
        /// making every software present repaint far more pixels than the game
        /// requested. The CSS box remains responsive and the browser scales
        /// the smaller backing store into it.
        #[cfg(target_os = "emscripten")]
        pub fn enforce_browser_software_extent(
            &mut self,
            width: u32,
            height: u32,
            software_presentation: SoftwarePresentation,
        ) -> Result<(), String> {
            let width = i32::try_from(width)
                .map_err(|_| "browser software width exceeds SDL limits".to_string())?;
            let height = i32::try_from(height)
                .map_err(|_| "browser software height exceeds SDL limits".to_string())?;
            unsafe {
                pin_browser_software_extent(self.window, width, height, software_presentation)?;
            }
            self.browser_drawable_extent = (width, height);
            Ok(())
        }

        pub(crate) fn raw_window(&self) -> *mut c_void {
            self.window.cast()
        }

        #[cfg(target_os = "emscripten")]
        pub(crate) fn webgl_proc_address(&self, name: &str) -> *const c_void {
            let Ok(name) = CString::new(name) else {
                return std::ptr::null();
            };
            unsafe {
                SDL_GL_GetProcAddress(name.as_ptr()).map_or(std::ptr::null(), |function| {
                    function as *const () as *const c_void
                })
            }
        }

        #[cfg(target_os = "emscripten")]
        pub(crate) fn swap_webgl(&self) -> Result<(), String> {
            if self.gl_context.is_null() {
                return Err("WebGL presentation requested without a current context".to_string());
            }
            unsafe {
                if !SDL_GL_SwapWindow(self.window.cast()) {
                    return Err(last_error());
                }
            }
            Ok(())
        }

        pub(crate) fn enable_software_presenter(
            &mut self,
            height: i32,
            software_presentation: SoftwarePresentation,
        ) -> Result<(), String> {
            if self.renderer.is_some() {
                return Ok(());
            }
            unsafe {
                #[cfg(target_os = "emscripten")]
                pin_browser_software_extent(
                    self.window,
                    self.width,
                    height,
                    software_presentation,
                )?;
                let renderer = SDL_CreateRenderer(self.window, null());
                if renderer.is_null() {
                    return Err(last_error());
                }
                if !SDL_SetRenderLogicalPresentation(
                    renderer,
                    self.width,
                    height,
                    logical_presentation_mode(software_presentation),
                ) {
                    SDL_DestroyRenderer(renderer);
                    return Err(last_error());
                }
                #[cfg(target_os = "emscripten")]
                let _ = SDL_SetRenderVSync(renderer, 0);
                let texture = SDL_CreateTexture(
                    renderer,
                    SDL_PIXELFORMAT_ARGB8888,
                    SDL_TEXTUREACCESS_STREAMING,
                    self.width,
                    height,
                );
                if texture.is_null() {
                    SDL_DestroyRenderer(renderer);
                    return Err(last_error());
                }
                self.renderer = Some(SoftwarePresenter {
                    renderer,
                    texture,
                    texture_width: self.width,
                    texture_height: height,
                });
            }
            Ok(())
        }

        #[cfg(not(target_os = "emscripten"))]
        pub fn now_ticks(&self) -> u64 {
            unsafe { SDL_GetPerformanceCounter() }
        }

        #[cfg(not(target_os = "emscripten"))]
        pub fn performance_frequency(&self) -> f64 {
            let freq = unsafe { SDL_GetPerformanceFrequency() };
            if freq == 0 { 0.0 } else { freq as f64 }
        }

        pub fn set_fullscreen(&mut self, fullscreen: bool) -> Result<(), String> {
            unsafe {
                if !SDL_SetWindowFullscreen(self.window, fullscreen) {
                    return Err(last_error());
                }
                // SDL fullscreen requests are asynchronous on macOS. Wait for
                // Cocoa to finish the Space/window transition before Metal
                // asks for another drawable or the engine reports success.
                if !SDL_SyncWindow(self.window) {
                    return Err("fullscreen transition timed out before the window reached its requested state".to_string());
                }
            }
            self.fullscreen = fullscreen;
            Ok(())
        }

        pub fn set_maximized(&mut self, maximized: bool) -> Result<(), String> {
            let changed = unsafe {
                if maximized {
                    SDL_MaximizeWindow(self.window)
                } else {
                    SDL_RestoreWindow(self.window)
                }
            };
            if !changed {
                return Err(unsafe { last_error() });
            }
            Ok(())
        }

        pub fn minimize(&mut self) -> Result<(), String> {
            if unsafe { SDL_MinimizeWindow(self.window) } {
                Ok(())
            } else {
                Err(unsafe { last_error() })
            }
        }

        pub fn set_minimum_window_extent(&mut self, width: u32, height: u32) -> Result<(), String> {
            let width = i32::try_from(width)
                .map_err(|_| "minimum window width exceeds SDL limits".to_string())?;
            let height = i32::try_from(height)
                .map_err(|_| "minimum window height exceeds SDL limits".to_string())?;
            if width <= 0 || height <= 0 {
                return Err("minimum window extent must be positive".to_string());
            }
            if unsafe { SDL_SetWindowMinimumSize(self.window, width, height) } {
                Ok(())
            } else {
                Err(unsafe { last_error() })
            }
        }

        /// Assigns the draggable title-bar region and resize border used by
        /// application-owned desktop window chrome.
        #[cfg(not(target_os = "emscripten"))]
        pub fn set_window_drag_region(
            &mut self,
            x: u32,
            y: u32,
            width: u32,
            height: u32,
            resize_border: u32,
        ) -> Result<(), String> {
            let state = Box::new(WindowHitTestState {
                drag_x: i32::try_from(x)
                    .map_err(|_| "window drag-region x exceeds SDL limits".to_string())?,
                drag_y: i32::try_from(y)
                    .map_err(|_| "window drag-region y exceeds SDL limits".to_string())?,
                drag_width: i32::try_from(width)
                    .map_err(|_| "window drag-region width exceeds SDL limits".to_string())?,
                drag_height: i32::try_from(height)
                    .map_err(|_| "window drag-region height exceeds SDL limits".to_string())?,
                resize_border: i32::try_from(resize_border)
                    .map_err(|_| "window resize border exceeds SDL limits".to_string())?,
            });
            if state.drag_width <= 0 || state.drag_height <= 0 {
                return Err("window drag region must have a positive extent".to_string());
            }
            let callback_data = state.as_ref() as *const WindowHitTestState as *mut c_void;
            let configured = unsafe {
                SDL_SetWindowHitTest(
                    self.window.cast::<SysSdlWindow>(),
                    Some(window_hit_test),
                    callback_data,
                )
            };
            if !configured {
                return Err(unsafe { last_error() });
            }
            self.window_hit_test = Some(state);
            Ok(())
        }

        #[cfg(not(target_os = "emscripten"))]
        pub fn set_window_icon_rgba(
            &mut self,
            width: u32,
            height: u32,
            pixels: &[u8],
        ) -> Result<(), String> {
            let width = i32::try_from(width)
                .map_err(|_| "window icon width exceeds SDL limits".to_string())?;
            let height = i32::try_from(height)
                .map_err(|_| "window icon height exceeds SDL limits".to_string())?;
            let pitch = width
                .checked_mul(4)
                .ok_or_else(|| "window icon pitch exceeds SDL limits".to_string())?;
            let required = usize::try_from(pitch)
                .ok()
                .and_then(|pitch| pitch.checked_mul(height as usize))
                .ok_or_else(|| "window icon dimensions exceed memory limits".to_string())?;
            if width <= 0 || height <= 0 || pixels.len() != required {
                return Err(format!(
                    "window icon must contain exactly {required} RGBA bytes"
                ));
            }
            let surface = unsafe {
                SDL_CreateSurfaceFrom(
                    width,
                    height,
                    SDL_PIXELFORMAT_RGBA32,
                    pixels.as_ptr().cast_mut().cast(),
                    pitch,
                )
            };
            if surface.is_null() {
                return Err(unsafe { last_error() });
            }
            let updated = unsafe {
                let updated = SDL_SetWindowIcon(self.window.cast::<SysSdlWindow>(), surface);
                SDL_DestroySurface(surface);
                updated
            };
            if updated {
                Ok(())
            } else {
                Err(unsafe { last_error() })
            }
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

        pub fn set_system_cursor(&mut self, cursor: SystemCursor) -> Result<(), String> {
            if cursor == self.system_cursor {
                return Ok(());
            }
            unsafe {
                let (replacement, replacement_owned) = if cursor == SystemCursor::Default {
                    (SDL_GetDefaultCursor(), false)
                } else {
                    (SDL_CreateSystemCursor(sdl_system_cursor(cursor)), true)
                };
                if replacement.is_null() {
                    return Err(last_error());
                }
                if !SDL_SetCursor(replacement) {
                    if replacement_owned {
                        SDL_DestroyCursor(replacement);
                    }
                    return Err(last_error());
                }
                let previous = std::mem::replace(
                    &mut self.owned_system_cursor,
                    if replacement_owned {
                        replacement
                    } else {
                        std::ptr::null_mut()
                    },
                );
                if !previous.is_null() {
                    SDL_DestroyCursor(previous);
                }
            }
            self.system_cursor = cursor;
            Ok(())
        }

        pub fn set_text_input(&mut self, active: bool) -> Result<(), String> {
            if active == self.text_input_active {
                return Ok(());
            }
            unsafe {
                let changed = if active {
                    SDL_StartTextInput(self.window)
                } else {
                    SDL_StopTextInput(self.window)
                };
                if !changed {
                    return Err(last_error());
                }
            }
            self.text_input_active = active;
            Ok(())
        }

        pub fn set_clipboard_text(&mut self, text: &str) -> Result<(), String> {
            #[cfg(not(target_os = "emscripten"))]
            {
                let text = CString::new(text)
                    .map_err(|_| "clipboard text contains an embedded NUL byte".to_string())?;
                if unsafe { SDL_SetClipboardText(text.as_ptr()) } {
                    Ok(())
                } else {
                    Err(unsafe { last_error() })
                }
            }
            #[cfg(target_os = "emscripten")]
            {
                let _ = text;
                Ok(())
            }
        }

        pub fn audio_sample_rate(&self) -> i32 {
            self.sample_rate
        }

        pub fn poll(&mut self, input: &mut Input) -> PresentationInput {
            let mut presentation_input = PresentationInput::default();
            let mut committed_text = String::new();
            let mut key_text_fallback = String::new();
            let mut clipboard_echo = None;
            let mut gamepad_event_pressed = [false; GAMEPAD_BUTTON_COUNT];
            let mut gamepad_event_released = [false; GAMEPAD_BUTTON_COUNT];
            unsafe {
                let mut event = SDL_Event { padding: [0; 128] };
                while SDL_PollEvent(&mut event) {
                    if let Some(presenter) = &self.renderer {
                        // SDL mouse coordinates arrive in the window/canvas
                        // space. Convert them through the renderer's logical
                        // presentation so game hit regions share frame-space
                        // coordinates at every native or CSS scale.
                        let _ = SDL_ConvertEventToRenderCoordinates(presenter.renderer, &mut event);
                    }
                    #[cfg(feature = "rustv")]
                    super::pointer::capture(&mut input.pointers, self.window.cast(), &event.typed);
                    let kind = event.type_;
                    match kind {
                        SDL_EVENT_QUIT => input.quit = true,
                        SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => {
                            let key = event.key;
                            if kind == SDL_EVENT_KEY_DOWN
                                && self.text_input_active
                                && is_paste_shortcut(key)
                            {
                                if let Some(text) = clipboard_text() {
                                    committed_text.push_str(&text);
                                    clipboard_echo = Some(text);
                                }
                            } else if kind == SDL_EVENT_KEY_DOWN
                                && let Some(character) = printable_key_event(key)
                            {
                                key_text_fallback.push(character);
                            }
                            let scancode = key.scancode as usize;
                            if scancode < KEY_COUNT {
                                let down = kind == SDL_EVENT_KEY_DOWN;
                                input.pressed[scancode] |= down && !input.keys[scancode];
                                input.repeated[scancode] |= down && key.repeat;
                                input.keys[scancode] = down;
                            }
                        }
                        SDL_EVENT_TEXT_INPUT => {
                            let text = event.text.text;
                            if !text.is_null() {
                                let value = std::ffi::CStr::from_ptr(text).to_string_lossy();
                                append_committed_text(
                                    &mut committed_text,
                                    &mut clipboard_echo,
                                    &value,
                                );
                            }
                        }
                        SDL_EVENT_MOUSE_MOTION => {
                            let motion = event.motion;
                            apply_mouse_motion(
                                input,
                                &mut presentation_input,
                                motion.x,
                                motion.y,
                                motion.xrel,
                                motion.yrel,
                            );
                        }
                        SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
                            let button_event = event.button;
                            let x = button_event.x as i32;
                            let y = button_event.y as i32;
                            input.mouse_x = x;
                            input.mouse_y = y;
                            input.set_mouse_button(
                                button_event.button,
                                kind == SDL_EVENT_MOUSE_BUTTON_DOWN,
                                x,
                                y,
                            );
                        }
                        SDL_EVENT_MOUSE_WHEEL => {
                            let wheel = event.wheel;
                            let direction = wheel_direction_multiplier(wheel.direction);
                            input.mouse_wheel_precise_x += wheel.x * direction as f32;
                            input.mouse_wheel_precise_y += wheel.y * direction as f32;
                            input.mouse_wheel_x += wheel.integer_x * direction;
                            input.mouse_wheel_y += wheel.integer_y * direction;
                            input.mouse_x = wheel.mouse_x as i32;
                            input.mouse_y = wheel.mouse_y as i32;
                        }
                        SDL_EVENT_GAMEPAD_ADDED => {
                            self.open_gamepad(event.gamepad_device.which);
                        }
                        SDL_EVENT_GAMEPAD_REMOVED => {
                            self.close_gamepad(event.gamepad_device.which);
                            gamepad_event_pressed = [false; GAMEPAD_BUTTON_COUNT];
                            gamepad_event_released = [false; GAMEPAD_BUTTON_COUNT];
                        }
                        SDL_EVENT_GAMEPAD_AXIS_MOTION => {
                            let gamepad_axis = event.gamepad_axis;
                            if gamepad_axis_is_active(gamepad_axis.axis, gamepad_axis.value) {
                                let changed = self.active_gamepad_id != Some(gamepad_axis.which);
                                if self.activate_gamepad(gamepad_axis.which) && changed {
                                    gamepad_event_pressed = [false; GAMEPAD_BUTTON_COUNT];
                                    gamepad_event_released = [false; GAMEPAD_BUTTON_COUNT];
                                }
                            }
                        }
                        SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => {
                            let gamepad_button = event.gamepad_button;
                            let down = kind == SDL_EVENT_GAMEPAD_BUTTON_DOWN;
                            if down {
                                let changed = self.active_gamepad_id != Some(gamepad_button.which);
                                if self.activate_gamepad(gamepad_button.which) && changed {
                                    gamepad_event_pressed = [false; GAMEPAD_BUTTON_COUNT];
                                    gamepad_event_released = [false; GAMEPAD_BUTTON_COUNT];
                                }
                            }
                            if self.active_gamepad_id == Some(gamepad_button.which) {
                                let index = gamepad_button.button as usize;
                                if index < GamepadButton::LeftTrigger as usize {
                                    gamepad_event_pressed[index] |= down;
                                    gamepad_event_released[index] |= !down;
                                }
                            }
                        }
                        SDL_EVENT_DROP_BEGIN => input.begin_drop_batch(),
                        SDL_EVENT_DROP_FILE => {
                            let drop_event = event.drop_event;
                            if !drop_event.data.is_null() {
                                let path =
                                    std::ffi::CStr::from_ptr(drop_event.data).to_string_lossy();
                                input.push_dropped_file(&path, drop_event.x, drop_event.y);
                            }
                        }
                        SDL_EVENT_DROP_COMPLETE => input.complete_drop_batch(),
                        _ => {}
                    }
                }
            }
            self.sync_gamepad_input(input, gamepad_event_pressed, gamepad_event_released);
            if self.text_input_active {
                input.push_text_input(&reconcile_text_input(&committed_text, &key_text_fallback));
            } else {
                input.push_text_input(&committed_text);
                input.push_text_input_fallback(&key_text_fallback);
            }
            presentation_input
        }

        /// Starts an optional whole-controller rumble effect. Unsupported
        /// devices and browser backends fail softly because haptics must never
        /// interrupt input or presentation.
        pub fn rumble_gamepad(
            &mut self,
            low_frequency: f32,
            high_frequency: f32,
            duration_ms: u32,
        ) -> bool {
            let gamepad = self
                .active_gamepad_id
                .and_then(|id| self.gamepads.iter().find(|gamepad| gamepad.id == id))
                .or_else(|| self.gamepads.first());
            let Some(gamepad) = gamepad else {
                return false;
            };
            let strength =
                |value: f32| (value.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
            unsafe {
                SDL_RumbleGamepad(
                    gamepad.handle,
                    strength(low_frequency),
                    strength(high_frequency),
                    duration_ms.min(5_000),
                )
            }
        }
        #[cfg(not(target_os = "emscripten"))]
        pub fn wait_for_event_timeout(&mut self, timeout: std::time::Duration) {
            let timeout_ms = timeout.as_millis().clamp(1, c_int::MAX as u128) as c_int;
            unsafe {
                // A null destination makes SDL leave the waking event queued;
                // `poll` immediately below can then process it normally.
                let _ = SDL_WaitEventTimeout(std::ptr::null_mut(), timeout_ms);
            }
        }

        pub fn present(&mut self, frame: &Frame) -> Result<(), String> {
            let Some(presenter) = self.renderer.as_mut() else {
                return Err("software presentation requested for an SDL GPU window".to_string());
            };
            let frame_width = i32::try_from(frame.width())
                .map_err(|_| "software frame width exceeds SDL limits".to_string())?;
            let frame_height = i32::try_from(frame.height())
                .map_err(|_| "software frame height exceeds SDL limits".to_string())?;
            unsafe {
                if (presenter.texture_width, presenter.texture_height)
                    != (frame_width, frame_height)
                {
                    let replacement = SDL_CreateTexture(
                        presenter.renderer,
                        SDL_PIXELFORMAT_ARGB8888,
                        SDL_TEXTUREACCESS_STREAMING,
                        frame_width,
                        frame_height,
                    );
                    if replacement.is_null() {
                        return Err(last_error());
                    }
                    SDL_DestroyTexture(presenter.texture);
                    presenter.texture = replacement;
                    presenter.texture_width = frame_width;
                    presenter.texture_height = frame_height;
                }
                if !SDL_UpdateTexture(
                    presenter.texture,
                    null(),
                    frame.pixels().as_ptr().cast(),
                    frame_width * 4,
                ) {
                    return Err(last_error());
                }
                if !SDL_RenderClear(presenter.renderer) {
                    return Err(last_error());
                }
                if !SDL_RenderTexture(presenter.renderer, presenter.texture, null(), null()) {
                    return Err(last_error());
                }
                if !SDL_RenderPresent(presenter.renderer) {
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
                for gamepad in self.gamepads.drain(..) {
                    SDL_CloseGamepad(gamepad.handle);
                }
                #[cfg(target_os = "android")]
                if let Some(state) = self.backgrounded.as_mut() {
                    let userdata = (&mut **state as *mut AtomicBool).cast::<c_void>();
                    SDL_RemoveEventWatch(Some(android_lifecycle_event_watch), userdata);
                }
                if !self.audio_stream.is_null() {
                    SDL_DestroyAudioStream(self.audio_stream);
                }
                if self.text_input_active {
                    let _ = SDL_StopTextInput(self.window);
                }
                if !self.owned_system_cursor.is_null() {
                    let default_cursor = SDL_GetDefaultCursor();
                    if !default_cursor.is_null() {
                        let _ = SDL_SetCursor(default_cursor);
                    }
                    SDL_DestroyCursor(self.owned_system_cursor);
                    self.owned_system_cursor = std::ptr::null_mut();
                }
                if let Some(presenter) = self.renderer.take() {
                    SDL_DestroyTexture(presenter.texture);
                    SDL_DestroyRenderer(presenter.renderer);
                }
                #[cfg(target_os = "emscripten")]
                if !self.gl_context.is_null() {
                    let _ = SDL_GL_DestroyContext(self.gl_context.cast());
                    self.gl_context = std::ptr::null_mut();
                }
                SDL_DestroyWindow(self.window);
                SDL_Quit();
            }
        }
    }

    #[cfg(target_os = "android")]
    unsafe extern "C" fn android_lifecycle_event_watch(
        userdata: *mut c_void,
        event: *mut SDL_Event,
    ) -> bool {
        if userdata.is_null() || event.is_null() {
            return true;
        }
        let backgrounded = unsafe { &*userdata.cast::<AtomicBool>() };
        match unsafe { (*event).type_ } {
            SDL_EVENT_WILL_ENTER_BACKGROUND | SDL_EVENT_DID_ENTER_BACKGROUND => {
                backgrounded.store(true, Ordering::Release);
            }
            SDL_EVENT_WILL_ENTER_FOREGROUND | SDL_EVENT_DID_ENTER_FOREGROUND => {
                backgrounded.store(false, Ordering::Release);
            }
            _ => {}
        }
        true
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

    #[cfg(not(target_os = "emscripten"))]
    unsafe extern "C" fn window_hit_test(
        window: *mut SysSdlWindow,
        point: *const SDL_Point,
        callback_data: *mut c_void,
    ) -> SDL_HitTestResult {
        if window.is_null() || point.is_null() || callback_data.is_null() {
            return SDL_HitTestResult::NORMAL;
        }
        let point = unsafe { &*point };
        let state = unsafe { &*callback_data.cast::<WindowHitTestState>() };
        let mut width = 0;
        let mut height = 0;
        if !unsafe { SDL_GetWindowSize(window.cast::<SDL_Window>(), &mut width, &mut height) } {
            return SDL_HitTestResult::NORMAL;
        }
        classify_window_hit_test(point.x, point.y, width, height, *state)
    }

    #[cfg(not(target_os = "emscripten"))]
    fn classify_window_hit_test(
        x: i32,
        y: i32,
        window_width: i32,
        window_height: i32,
        state: WindowHitTestState,
    ) -> SDL_HitTestResult {
        if window_width <= 0
            || window_height <= 0
            || x < 0
            || y < 0
            || x >= window_width
            || y >= window_height
        {
            return SDL_HitTestResult::NORMAL;
        }

        let border = state
            .resize_border
            .max(0)
            .min(window_width.min(window_height) / 2);
        let left = x < border;
        let right = x >= window_width - border;
        let top = y < border;
        let bottom = y >= window_height - border;
        match (left, right, top, bottom) {
            (true, _, true, _) => return SDL_HitTestResult::RESIZE_TOPLEFT,
            (_, true, true, _) => return SDL_HitTestResult::RESIZE_TOPRIGHT,
            (true, _, _, true) => return SDL_HitTestResult::RESIZE_BOTTOMLEFT,
            (_, true, _, true) => return SDL_HitTestResult::RESIZE_BOTTOMRIGHT,
            (_, _, true, _) => return SDL_HitTestResult::RESIZE_TOP,
            (_, true, _, _) => return SDL_HitTestResult::RESIZE_RIGHT,
            (_, _, _, true) => return SDL_HitTestResult::RESIZE_BOTTOM,
            (true, _, _, _) => return SDL_HitTestResult::RESIZE_LEFT,
            _ => {}
        }

        let drag_right = state.drag_x.saturating_add(state.drag_width);
        let drag_bottom = state.drag_y.saturating_add(state.drag_height);
        if x >= state.drag_x && x < drag_right && y >= state.drag_y && y < drag_bottom {
            SDL_HitTestResult::DRAGGABLE
        } else {
            SDL_HitTestResult::NORMAL
        }
    }

    fn window_flags(
        fullscreen: bool,
        window_decorations: bool,
        high_pixel_density: bool,
        graphics_backend: GraphicsBackendKind,
    ) -> u64 {
        let mut flags = SDL_WINDOW_RESIZABLE;
        if fullscreen {
            flags |= SDL_WINDOW_FULLSCREEN;
        }
        if !window_decorations {
            flags |= SDL_WINDOW_BORDERLESS;
        }
        if high_pixel_density
            && (graphics_backend != GraphicsBackendKind::Software || cfg!(target_os = "android"))
        {
            flags |= SDL_WINDOW_HIGH_PIXEL_DENSITY;
        }
        if graphics_backend == GraphicsBackendKind::WebGl {
            flags |= SDL_WINDOW_OPENGL;
        }
        flags
    }

    fn sdl_system_cursor(cursor: SystemCursor) -> SDL_SystemCursor {
        match cursor {
            SystemCursor::Default => SDL_SystemCursor::DEFAULT,
            SystemCursor::Pointer => SDL_SystemCursor::POINTER,
            SystemCursor::Text => SDL_SystemCursor::TEXT,
            SystemCursor::Crosshair => SDL_SystemCursor::CROSSHAIR,
            SystemCursor::Progress => SDL_SystemCursor::PROGRESS,
            SystemCursor::Wait => SDL_SystemCursor::WAIT,
            SystemCursor::Move => SDL_SystemCursor::MOVE,
            SystemCursor::NotAllowed => SDL_SystemCursor::NOT_ALLOWED,
            SystemCursor::ResizeHorizontal => SDL_SystemCursor::EW_RESIZE,
            SystemCursor::ResizeVertical => SDL_SystemCursor::NS_RESIZE,
            SystemCursor::ResizeNwSe => SDL_SystemCursor::NWSE_RESIZE,
            SystemCursor::ResizeNeSw => SDL_SystemCursor::NESW_RESIZE,
        }
    }

    fn wheel_direction_multiplier(direction: SdlMouseWheelDirection) -> i32 {
        if direction == SDL_MOUSEWHEEL_FLIPPED {
            -1
        } else {
            1
        }
    }

    fn normalized_gamepad_axis(index: usize, raw: i16) -> f32 {
        if index >= SysGamepadAxis::LEFT_TRIGGER.value() as usize {
            f32::from(raw.max(0)) / f32::from(i16::MAX)
        } else if raw >= 0 {
            f32::from(raw) / f32::from(i16::MAX)
        } else {
            f32::from(raw) / 32_768.0
        }
    }

    fn gamepad_axis_is_active(axis: u8, raw: i16) -> bool {
        if axis as usize >= SysGamepadAxis::LEFT_TRIGGER.value() as usize {
            raw > 4_096
        } else {
            raw.unsigned_abs() > 8_192
        }
    }

    fn gamepad_name(gamepad: *mut SDL_Gamepad) -> String {
        let name = unsafe { SDL_GetGamepadName(gamepad) };
        if name.is_null() {
            "GAMEPAD".to_string()
        } else {
            unsafe { std::ffi::CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
        }
    }

    fn gamepad_diagnostics_enabled() -> bool {
        std::env::var_os("LANTERN_GAMEPAD_DIAGNOSTICS").is_some()
    }

    fn audio_preroll_sample_count(sample_rate: i32) -> usize {
        sample_rate.max(0) as usize * 2 * SDL_AUDIO_PREROLL_MILLISECONDS / 1_000
    }

    fn apply_mouse_motion(
        input: &mut Input,
        presentation_input: &mut PresentationInput,
        x: f32,
        y: f32,
        xrel: f32,
        yrel: f32,
    ) {
        input.mouse_x = x as i32;
        input.mouse_y = y as i32;
        if xrel.is_finite() {
            input.mouse_dx += xrel;
        }
        if yrel.is_finite() {
            input.mouse_dy += yrel;
        }
        presentation_input.add_mouse_motion(xrel, yrel);
        input.update_drag_state(input.mouse_x, input.mouse_y);
    }

    fn printable_key_event(event: SDL_KeyboardEvent) -> Option<char> {
        const SHIFT: SdlKeymod = 0x0001 | 0x0002;
        const CTRL_ALT_GUI_MODE: SdlKeymod =
            0x0040 | 0x0080 | 0x0100 | 0x0200 | 0x0400 | 0x0800 | 0x4000;
        const CAPS: SdlKeymod = 0x2000;
        if event.keymod & CTRL_ALT_GUI_MODE != 0 {
            return None;
        }
        let scancode = event.scancode;
        let shifted = event.keymod & SHIFT != 0;
        if (4..=29).contains(&scancode) {
            let mut character = (b'a' + (scancode - 4) as u8) as char;
            if shifted ^ (event.keymod & CAPS != 0) {
                character = character.to_ascii_uppercase();
            }
            return Some(character);
        }
        Some(match (scancode, shifted) {
            (30, false) => '1',
            (31, false) => '2',
            (32, false) => '3',
            (33, false) => '4',
            (34, false) => '5',
            (35, false) => '6',
            (36, false) => '7',
            (37, false) => '8',
            (38, false) => '9',
            (39, false) => '0',
            (30, true) => '!',
            (31, true) => '@',
            (32, true) => '#',
            (33, true) => '$',
            (34, true) => '%',
            (35, true) => '^',
            (36, true) => '&',
            (37, true) => '*',
            (38, true) => '(',
            (39, true) => ')',
            (44, _) => ' ',
            (45, false) => '-',
            (45, true) => '_',
            (46, false) => '=',
            (46, true) => '+',
            (47, false) => '[',
            (47, true) => '{',
            (48, false) => ']',
            (48, true) => '}',
            (49, false) => '\\',
            (49, true) => '|',
            (51, false) => ';',
            (51, true) => ':',
            (52, false) => '\'',
            (52, true) => '"',
            (54, false) => ',',
            (54, true) => '<',
            (55, false) => '.',
            (55, true) => '>',
            (56, false) => '/',
            (56, true) => '?',
            _ => return None,
        })
    }

    fn is_paste_shortcut(event: SDL_KeyboardEvent) -> bool {
        event.scancode == SDL_SCANCODE_V && event.keymod & SDL_KMOD_CTRL_OR_GUI != 0
    }

    fn append_committed_text(
        committed: &mut String,
        clipboard_echo: &mut Option<String>,
        text: &str,
    ) {
        if clipboard_echo.as_deref() == Some(text) {
            *clipboard_echo = None;
        } else {
            committed.push_str(text);
        }
    }

    #[cfg(not(target_os = "emscripten"))]
    unsafe fn clipboard_text() -> Option<String> {
        let clipboard = unsafe { SDL_GetClipboardText() };
        if clipboard.is_null() {
            return None;
        }
        let bytes = unsafe { CStr::from_ptr(clipboard) }.to_bytes();
        let bounded = &bytes[..bytes.len().min(MAX_CLIPBOARD_TEXT_BYTES)];
        let text = String::from_utf8_lossy(bounded).into_owned();
        unsafe { SDL_free(clipboard.cast()) };
        (!text.is_empty()).then_some(text)
    }

    #[cfg(target_os = "emscripten")]
    unsafe fn clipboard_text() -> Option<String> {
        None
    }

    fn reconcile_text_input(committed: &str, fallback: &str) -> String {
        if fallback.is_empty() {
            return committed.to_string();
        }
        if committed.is_empty() {
            return fallback.to_string();
        }
        let missing = fallback
            .chars()
            .count()
            .saturating_sub(committed.chars().count());
        if missing <= 2
            && fallback.len() > committed.len()
            && (fallback.starts_with(committed) || fallback.ends_with(committed))
        {
            fallback.to_string()
        } else {
            committed.to_string()
        }
    }

    const fn relative_mouse_system_scale_value(enabled: bool) -> *const c_char {
        if enabled {
            c"1".as_ptr()
        } else {
            c"0".as_ptr()
        }
    }

    #[cfg(any(target_os = "android", test))]
    const fn android_block_on_pause_value(background_updates: bool) -> *const c_char {
        if background_updates {
            c"0".as_ptr()
        } else {
            c"1".as_ptr()
        }
    }

    const fn logical_presentation_mode(presentation: SoftwarePresentation) -> c_int {
        match presentation {
            SoftwarePresentation::Letterbox => SDL_LOGICAL_PRESENTATION_LETTERBOX,
            SoftwarePresentation::Stretch => SDL_LOGICAL_PRESENTATION_STRETCH,
            SoftwarePresentation::MatchDrawable => SDL_LOGICAL_PRESENTATION_DISABLED,
        }
    }

    /// Keeps the expensive browser canvas backing store at the authored
    /// software resolution. CSS may still scale the element to fill its page
    /// column; SDL then uploads/presents only the logical pixel budget instead
    /// of repainting every CSS pixel on the CPU. MatchDrawable deliberately
    /// opts out because responsive one-to-one framebuffer applications need
    /// the live canvas extent.
    #[cfg(target_os = "emscripten")]
    unsafe fn pin_browser_software_extent(
        window: *mut SDL_Window,
        width: c_int,
        height: c_int,
        presentation: SoftwarePresentation,
    ) -> Result<(), String> {
        if presentation == SoftwarePresentation::MatchDrawable {
            return Ok(());
        }
        if !unsafe { SDL_SetWindowSize(window, width, height) } {
            return Err(unsafe { last_error() });
        }
        if unsafe { emscripten_set_canvas_element_size(c"#canvas".as_ptr(), width, height) } != 0 {
            return Err("failed to size the browser software canvas".to_string());
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::{
            SDL_AUDIO_F32, SDL_AudioSpec, SDL_DropEvent, SDL_Event, SDL_GamepadAxisEvent,
            SDL_GamepadButtonEvent, SDL_GamepadDeviceEvent, SDL_KeyboardEvent,
            SDL_MouseButtonEvent, SDL_MouseMotionEvent, SDL_MouseWheelEvent, SDL_TextInputEvent,
            SDL_WINDOW_BORDERLESS, SDL_WINDOW_FULLSCREEN, SDL_WINDOW_HIGH_PIXEL_DENSITY,
            SDL_WINDOW_RESIZABLE, android_block_on_pause_value, append_committed_text,
            apply_mouse_motion, audio_preroll_sample_count, gamepad_axis_is_active,
            is_paste_shortcut, logical_presentation_mode, normalized_gamepad_axis,
            printable_key_event, reconcile_text_input, relative_mouse_system_scale_value,
            wheel_direction_multiplier, window_flags,
        };
        #[cfg(target_os = "linux")]
        use super::{
            SDL_GetVersion, SDL_VERSIONNUM_MAJOR, SDL_VERSIONNUM_MICRO, SDL_VERSIONNUM_MINOR,
        };
        #[cfg(not(target_os = "emscripten"))]
        use super::{SDL_HitTestResult, WindowHitTestState, classify_window_hit_test};
        use crate::{GraphicsBackendKind, Input, PresentationInput, SoftwarePresentation};

        #[test]
        fn software_presentation_modes_map_to_sdl() {
            assert_eq!(
                logical_presentation_mode(SoftwarePresentation::Letterbox),
                2
            );
            assert_eq!(logical_presentation_mode(SoftwarePresentation::Stretch), 1);
            assert_eq!(
                logical_presentation_mode(SoftwarePresentation::MatchDrawable),
                0
            );
        }

        #[test]
        fn fractional_relative_mouse_motion_is_preserved() {
            let mut input = Input::default();
            let mut presentation_input = PresentationInput::default();

            apply_mouse_motion(
                &mut input,
                &mut presentation_input,
                40.25,
                22.75,
                0.25,
                -0.375,
            );
            apply_mouse_motion(&mut input, &mut presentation_input, 40.75, 22.25, 0.5, -0.5);

            assert_eq!((input.mouse_x, input.mouse_y), (40, 22));
            assert_eq!((input.mouse_dx, input.mouse_dy), (0.75, -0.875));
            assert_eq!(
                (presentation_input.mouse_dx, presentation_input.mouse_dy),
                (0.75, -0.875)
            );
        }

        #[test]
        fn text_input_recovers_a_missing_edge_key_without_corrupting_composition() {
            assert_eq!(
                reconcile_text_input("rowser autosave", "Browser autosave"),
                "Browser autosave"
            );
            assert_eq!(
                reconcile_text_input("quick typ", "quick type"),
                "quick type"
            );
            assert_eq!(reconcile_text_input("é", "'e"), "é");
            assert_eq!(reconcile_text_input("pasted 🌙", ""), "pasted 🌙");
        }

        #[test]
        fn printable_key_fallback_respects_shift_and_shortcut_modifiers() {
            let mut event = SDL_KeyboardEvent {
                type_: 0,
                reserved: 0,
                timestamp: 0,
                window_id: 0,
                which: 0,
                scancode: 5,
                key: 0,
                keymod: 0x0001,
                raw: 0,
                down: true,
                repeat: false,
            };
            assert_eq!(printable_key_event(event), Some('B'));
            event.keymod = 0x0040;
            assert_eq!(printable_key_event(event), None);
        }

        #[test]
        fn paste_shortcut_accepts_command_or_control_v_without_duplicate_text() {
            let mut event = SDL_KeyboardEvent {
                type_: 0,
                reserved: 0,
                timestamp: 0,
                window_id: 0,
                which: 0,
                scancode: 25,
                key: 0,
                keymod: 0x0400,
                raw: 0,
                down: true,
                repeat: false,
            };
            assert!(is_paste_shortcut(event));
            event.keymod = 0x0040;
            assert!(is_paste_shortcut(event));
            event.keymod = 0;
            assert!(!is_paste_shortcut(event));
            event.scancode = 6;
            event.keymod = 0x0400;
            assert!(!is_paste_shortcut(event));

            let pasted = "rpa_example_token".to_string();
            let mut committed = pasted.clone();
            let mut clipboard_echo = Some(pasted.clone());
            append_committed_text(&mut committed, &mut clipboard_echo, &pasted);
            assert_eq!(committed, pasted);
            assert!(clipboard_echo.is_none());
        }

        #[test]
        fn relative_mouse_system_scaling_maps_to_sdl_hint_values() {
            let disabled =
                unsafe { std::ffi::CStr::from_ptr(relative_mouse_system_scale_value(false)) };
            let enabled =
                unsafe { std::ffi::CStr::from_ptr(relative_mouse_system_scale_value(true)) };

            assert_eq!(disabled.to_bytes(), b"0");
            assert_eq!(enabled.to_bytes(), b"1");
        }

        #[test]
        fn android_background_updates_disable_sdl_pause_blocking() {
            let normal = unsafe { std::ffi::CStr::from_ptr(android_block_on_pause_value(false)) };
            let background =
                unsafe { std::ffi::CStr::from_ptr(android_block_on_pause_value(true)) };

            assert_eq!(normal.to_bytes(), b"1");
            assert_eq!(background.to_bytes(), b"0");
        }

        #[cfg(not(target_os = "emscripten"))]
        #[test]
        fn custom_window_hit_test_prioritizes_resize_edges_over_title_dragging() {
            let state = WindowHitTestState {
                drag_x: 0,
                drag_y: 0,
                drag_width: 176,
                drag_height: 42,
                resize_border: 6,
            };

            assert_eq!(
                classify_window_hit_test(0, 0, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_TOPLEFT.value()
            );
            assert_eq!(
                classify_window_hit_test(899, 0, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_TOPRIGHT.value()
            );
            assert_eq!(
                classify_window_hit_test(0, 619, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_BOTTOMLEFT.value()
            );
            assert_eq!(
                classify_window_hit_test(899, 619, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_BOTTOMRIGHT.value()
            );
            assert_eq!(
                classify_window_hit_test(90, 2, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_TOP.value()
            );
            assert_eq!(
                classify_window_hit_test(2, 300, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_LEFT.value()
            );
            assert_eq!(
                classify_window_hit_test(897, 300, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_RIGHT.value()
            );
            assert_eq!(
                classify_window_hit_test(450, 617, 900, 620, state).value(),
                SDL_HitTestResult::RESIZE_BOTTOM.value()
            );
        }

        #[cfg(not(target_os = "emscripten"))]
        #[test]
        fn custom_window_hit_test_drags_only_the_declared_region() {
            let state = WindowHitTestState {
                drag_x: 0,
                drag_y: 0,
                drag_width: 176,
                drag_height: 42,
                resize_border: 6,
            };

            assert_eq!(
                classify_window_hit_test(80, 20, 900, 620, state).value(),
                SDL_HitTestResult::DRAGGABLE.value()
            );
            assert_eq!(
                classify_window_hit_test(180, 20, 900, 620, state).value(),
                SDL_HitTestResult::NORMAL.value()
            );
            assert_eq!(
                classify_window_hit_test(80, 48, 900, 620, state).value(),
                SDL_HitTestResult::NORMAL.value()
            );
            assert_eq!(
                classify_window_hit_test(-1, 20, 900, 620, state).value(),
                SDL_HitTestResult::NORMAL.value()
            );
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn linux_links_the_sdl_release_matching_the_bindings() {
            let version = SDL_GetVersion();

            assert_eq!(
                (
                    SDL_VERSIONNUM_MAJOR(version),
                    SDL_VERSIONNUM_MINOR(version),
                    SDL_VERSIONNUM_MICRO(version),
                ),
                (3, 4, 14)
            );
        }

        #[test]
        fn window_flags_apply_high_density_only_to_native_graphics() {
            assert_eq!(
                window_flags(false, true, true, GraphicsBackendKind::SdlGpu),
                SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY
            );
            assert_eq!(
                window_flags(false, true, true, GraphicsBackendKind::Auto),
                SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY
            );
            assert_eq!(
                window_flags(false, true, true, GraphicsBackendKind::Software),
                SDL_WINDOW_RESIZABLE
            );
        }

        #[test]
        fn window_flags_compose_fullscreen_without_changing_default_density() {
            assert_eq!(
                window_flags(true, true, false, GraphicsBackendKind::SdlGpu),
                SDL_WINDOW_RESIZABLE | SDL_WINDOW_FULLSCREEN
            );
            assert_eq!(
                window_flags(true, true, true, GraphicsBackendKind::SdlGpu),
                SDL_WINDOW_RESIZABLE | SDL_WINDOW_FULLSCREEN | SDL_WINDOW_HIGH_PIXEL_DENSITY
            );
        }

        #[test]
        fn borderless_window_flag_is_opt_in() {
            assert_eq!(
                window_flags(false, false, false, GraphicsBackendKind::SdlGpu),
                SDL_WINDOW_RESIZABLE | SDL_WINDOW_BORDERLESS
            );
            assert_eq!(
                window_flags(false, true, false, GraphicsBackendKind::SdlGpu),
                SDL_WINDOW_RESIZABLE
            );
        }

        #[test]
        fn wheel_direction_normalizes_natural_scrolling() {
            assert_eq!(wheel_direction_multiplier(0), 1);
            assert_eq!(wheel_direction_multiplier(1), -1);
        }

        #[test]
        fn gamepad_axis_normalization_preserves_full_ranges_and_filters_activity() {
            assert_eq!(normalized_gamepad_axis(0, i16::MIN), -1.0);
            assert_eq!(normalized_gamepad_axis(0, i16::MAX), 1.0);
            assert_eq!(normalized_gamepad_axis(4, -100), 0.0);
            assert_eq!(normalized_gamepad_axis(5, i16::MAX), 1.0);
            assert!(!gamepad_axis_is_active(0, 4_000));
            assert!(gamepad_axis_is_active(0, 12_000));
            assert!(!gamepad_axis_is_active(4, 4_000));
            assert!(gamepad_axis_is_active(4, 12_000));
        }

        #[test]
        fn sdl3_event_layout_matches_headers() {
            let audio_spec = SDL_AudioSpec {
                format: SDL_AUDIO_F32,
                channels: 2,
                freq: 44_100,
            };
            assert!(audio_spec.format == SDL_AUDIO_F32);
            assert_eq!(std::mem::size_of::<SDL_AudioSpec>(), 12);
            assert_eq!(std::mem::offset_of!(SDL_AudioSpec, channels), 4);
            assert_eq!(std::mem::offset_of!(SDL_AudioSpec, freq), 8);

            assert_eq!(std::mem::size_of::<SDL_Event>(), 128);
            assert_eq!(std::mem::size_of::<SDL_KeyboardEvent>(), 40);
            assert_eq!(std::mem::offset_of!(SDL_KeyboardEvent, scancode), 24);
            assert_eq!(std::mem::offset_of!(SDL_KeyboardEvent, key), 28);
            assert_eq!(std::mem::offset_of!(SDL_KeyboardEvent, keymod), 32);
            assert_eq!(std::mem::offset_of!(SDL_KeyboardEvent, raw), 34);
            assert_eq!(std::mem::offset_of!(SDL_KeyboardEvent, down), 36);
            assert_eq!(std::mem::offset_of!(SDL_KeyboardEvent, repeat), 37);

            assert_eq!(std::mem::size_of::<SDL_TextInputEvent>(), 32);
            assert_eq!(std::mem::offset_of!(SDL_TextInputEvent, window_id), 16);
            assert_eq!(std::mem::offset_of!(SDL_TextInputEvent, text), 24);

            assert_eq!(std::mem::size_of::<SDL_MouseMotionEvent>(), 48);
            assert_eq!(std::mem::offset_of!(SDL_MouseMotionEvent, x), 28);
            assert_eq!(std::mem::offset_of!(SDL_MouseMotionEvent, y), 32);
            assert_eq!(std::mem::offset_of!(SDL_MouseMotionEvent, xrel), 36);
            assert_eq!(std::mem::offset_of!(SDL_MouseMotionEvent, yrel), 40);

            assert_eq!(std::mem::size_of::<SDL_MouseButtonEvent>(), 40);
            assert_eq!(std::mem::offset_of!(SDL_MouseButtonEvent, button), 24);
            assert_eq!(std::mem::offset_of!(SDL_MouseButtonEvent, x), 28);
            assert_eq!(std::mem::offset_of!(SDL_MouseButtonEvent, y), 32);

            assert_eq!(std::mem::size_of::<SDL_MouseWheelEvent>(), 56);
            assert_eq!(std::mem::offset_of!(SDL_MouseWheelEvent, x), 24);
            assert_eq!(std::mem::offset_of!(SDL_MouseWheelEvent, y), 28);
            assert_eq!(std::mem::offset_of!(SDL_MouseWheelEvent, integer_x), 44);
            assert_eq!(std::mem::offset_of!(SDL_MouseWheelEvent, integer_y), 48);

            assert_eq!(std::mem::size_of::<SDL_GamepadAxisEvent>(), 32);
            assert_eq!(std::mem::offset_of!(SDL_GamepadAxisEvent, which), 16);
            assert_eq!(std::mem::offset_of!(SDL_GamepadAxisEvent, axis), 20);
            assert_eq!(std::mem::offset_of!(SDL_GamepadAxisEvent, value), 24);

            assert_eq!(std::mem::size_of::<SDL_GamepadButtonEvent>(), 24);
            assert_eq!(std::mem::offset_of!(SDL_GamepadButtonEvent, which), 16);
            assert_eq!(std::mem::offset_of!(SDL_GamepadButtonEvent, button), 20);
            assert_eq!(std::mem::offset_of!(SDL_GamepadButtonEvent, down), 21);

            assert_eq!(std::mem::size_of::<SDL_GamepadDeviceEvent>(), 24);
            assert_eq!(std::mem::offset_of!(SDL_GamepadDeviceEvent, which), 16);

            assert_eq!(std::mem::size_of::<SDL_DropEvent>(), 48);
            assert_eq!(std::mem::offset_of!(SDL_DropEvent, source), 32);
            assert_eq!(std::mem::offset_of!(SDL_DropEvent, data), 40);
        }

        #[test]
        fn sdl3_audio_spec_layout_matches_headers() {
            assert_eq!(std::mem::size_of_val(&SDL_AUDIO_F32), 4);
            assert_eq!(std::mem::size_of::<SDL_AudioSpec>(), 12);
            assert_eq!(std::mem::offset_of!(SDL_AudioSpec, format), 0);
            assert_eq!(std::mem::offset_of!(SDL_AudioSpec, channels), 4);
            assert_eq!(std::mem::offset_of!(SDL_AudioSpec, freq), 8);
        }

        #[test]
        fn audio_preroll_covers_a_ten_fps_frame_with_stereo_headroom() {
            assert_eq!(audio_preroll_sample_count(44_100), 10_584);
            assert_eq!(audio_preroll_sample_count(0), 0);
            assert_eq!(audio_preroll_sample_count(-1), 0);
        }
    }
}

pub use native::SdlApp;
