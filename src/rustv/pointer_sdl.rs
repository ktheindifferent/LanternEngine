//! Decode SDL unions at the polling boundary. All positions have already
//! passed through the same presentation transform as mouse coordinates.
use crate::{
    Vec2,
    rustv::pointer::{Pen, Phase, Pointers},
};
use sdl3_sys::{
    events::*,
    pen::*,
    touch::SDL_MOUSE_TOUCHID,
    video::{SDL_GetWindowID, SDL_Window},
};

fn pen(id: SDL_PenID, x: f32, y: f32, state: SDL_PenInputFlags) -> Pen {
    Pen {
        id: id.0,
        position: Vec2::new(x, y),
        phase: Phase::Motion,
        eraser: state.0 & SDL_PEN_INPUT_ERASER_TIP.0 != 0,
        barrel: state.0 & SDL_PEN_INPUT_BUTTON_1.0 != 0,
        axis: None,
    }
}

/// # Safety
/// The window is live and the event comes from a successful SDL_PollEvent.
/// Its type discriminates the initialized union member. No borrowed SDL data
/// or pointers leave this function.
pub(super) unsafe fn capture(points: &mut Pointers, window: *mut SDL_Window, event: &SDL_Event) {
    let kind = SDL_EventType(unsafe { event.r#type });
    // Avoid asking SDL for a window ID on unrelated events.
    let current = || unsafe { SDL_GetWindowID(window) };
    match kind {
        SDL_EVENT_FINGER_DOWN
        | SDL_EVENT_FINGER_MOTION
        | SDL_EVENT_FINGER_UP
        | SDL_EVENT_FINGER_CANCELED => {
            let touch = unsafe { event.tfinger };
            if touch.windowID.0 == 0
                || touch.windowID != current()
                || matches!(touch.touchID, SDL_MOUSE_TOUCHID | SDL_PEN_TOUCHID)
            {
                return;
            }
            let phase = match kind {
                SDL_EVENT_FINGER_DOWN => Phase::Press,
                SDL_EVENT_FINGER_UP => Phase::Release,
                SDL_EVENT_FINGER_CANCELED => Phase::Cancel,
                _ => Phase::Motion,
            };
            points.touch(
                touch.touchID.0,
                touch.fingerID.0,
                phase,
                Vec2::new(touch.x, touch.y),
                touch.pressure,
            );
        }
        SDL_EVENT_PEN_DOWN | SDL_EVENT_PEN_UP => {
            let tip = unsafe { event.ptouch };
            if tip.windowID == current() {
                points.pen(Pen {
                    phase: if kind == SDL_EVENT_PEN_DOWN {
                        Phase::Press
                    } else {
                        Phase::Release
                    },
                    eraser: tip.eraser,
                    ..pen(tip.which, tip.x, tip.y, tip.pen_state)
                });
            }
        }
        SDL_EVENT_PEN_MOTION => {
            let motion = unsafe { event.pmotion };
            if motion.windowID == current() {
                points.pen(pen(motion.which, motion.x, motion.y, motion.pen_state));
            }
        }
        SDL_EVENT_PEN_BUTTON_DOWN | SDL_EVENT_PEN_BUTTON_UP => {
            let b = unsafe { event.pbutton };
            if b.windowID == current() {
                points.pen(pen(b.which, b.x, b.y, b.pen_state));
            }
        }
        SDL_EVENT_PEN_AXIS => {
            let a = unsafe { event.paxis };
            if a.windowID == current() {
                let axis = match a.axis {
                    SDL_PEN_AXIS_PRESSURE => 0,
                    SDL_PEN_AXIS_XTILT => 1,
                    SDL_PEN_AXIS_YTILT => 2,
                    _ => return,
                };
                points.pen(Pen {
                    axis: Some((axis, a.value)),
                    ..pen(a.which, a.x, a.y, a.pen_state)
                });
            }
        }
        SDL_EVENT_PEN_PROXIMITY_OUT => {
            let exit = unsafe { event.pproximity };
            if exit.windowID.0 == 0 || exit.windowID == current() {
                points.pen_left(exit.which.0);
            }
        }
        SDL_EVENT_WINDOW_FOCUS_GAINED | SDL_EVENT_WINDOW_FOCUS_LOST => {
            let change = unsafe { event.window };
            if change.windowID == current() {
                points.set_focus(kind == SDL_EVENT_WINDOW_FOCUS_GAINED);
            }
        }
        _ => {}
    }
}
