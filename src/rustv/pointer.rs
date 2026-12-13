//! Per-window contact state. Keep backend device identifiers private.
use super::*;
use crate::{Input, Vec2};

const MAX_CONTACTS: usize = 16;
const NEUTRAL: rv_Axes = rv_Axes {
    p_pressure: 0.0,
    p_tilt_x: 0.0,
    p_tilt_y: 0.0,
};

/// One finger or pen tip observed during the current simulation step.
/// Positions and motion are in logical coordinates. A quick tap can have
/// both `pressed` and `released` set. Cancellation also counts as release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerContact {
    /// Window-local ID valid for one continuous stroke.
    pub id: u32,
    pub pen: bool,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    /// Normalized pressure from zero to one.
    pub pressure: f32,
    /// Pen tilt in degrees in the range -90 to 90.
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub eraser: bool,
    pub barrel: bool,
    pub pressed: bool,
    pub released: bool,
    pub canceled: bool,
}

impl From<rv_Contact> for PointerContact {
    fn from(c: rv_Contact) -> Self {
        Self {
            id: c.p_id as u32,
            pen: c.p_tip.p_pen,
            x: c.p_pos.p_x,
            y: c.p_pos.p_y,
            dx: c.p_delta.p_x,
            dy: c.p_delta.p_y,
            pressure: c.p_axes.p_pressure,
            tilt_x: c.p_axes.p_tilt_x,
            tilt_y: c.p_axes.p_tilt_y,
            eraser: c.p_tip.p_eraser,
            barrel: c.p_tip.p_barrel,
            pressed: c.p_edges.p_pressed,
            released: c.p_edges.p_released,
            canceled: c.p_edges.p_canceled,
        }
    }
}

impl Input {
    /// Active contacts and releases in press order. Reading never consumes
    /// a contact. Edges and deltas last until the engine advances the input.
    pub fn contacts(&self) -> impl ExactSizeIterator<Item = PointerContact> + '_ {
        self.pointers.points.iter().map(|(_, c)| (*c).into())
    }

    /// Headless windows start focused until a focus change is reported.
    pub fn window_focused(&self) -> bool {
        self.pointers.focus.p_focused
    }
    /// True even when the window also regained focus before this update.
    pub fn focus_lost(&self) -> bool {
        self.pointers.focus.p_lost
    }
    /// True even when the window lost focus again before this update.
    pub fn focus_gained(&self) -> bool {
        self.pointers.focus.p_gained
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Touch(u64, u64),
    Pen(u32),
}

#[derive(Clone)]
pub(crate) struct Pointers {
    focus: rv_Focus,
    next: u32,
    points: Vec<(Source, rv_Contact)>,
    // Pen axes may arrive before the first tip-down event.
    pens: Vec<(u32, rv_Axes)>,
}

impl Default for Pointers {
    fn default() -> Self {
        Self {
            focus: rv_Focus {
                p_focused: true,
                p_lost: false,
                p_gained: false,
            },
            next: 0,
            points: Vec::new(),
            pens: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Phase {
    Press,
    Motion,
    Release,
    Cancel,
}

#[derive(Clone, Copy)]
pub(crate) struct Pen {
    pub id: u32,
    pub position: Vec2,
    pub phase: Phase,
    pub eraser: bool,
    pub barrel: bool,
    pub axis: Option<(u64, f32)>,
}

impl Pointers {
    pub(crate) fn advance(&mut self) {
        self.focus = rv_focus_next(self.focus);
        self.points.retain_mut(|(_, c)| {
            if c.p_edges.p_released {
                return false;
            }
            *c = rv_pointer_next(*c);
            true
        });
    }

    pub(crate) fn set_focus(&mut self, focused: bool) {
        self.focus = rv_focus_change(self.focus, focused);
        if !focused {
            for (_, c) in &mut self.points {
                if !c.p_edges.p_released {
                    *c = rv_cancel_contact(*c);
                }
            }
            self.pens.clear();
        }
    }

    fn live(&mut self, source: Source) -> Option<&mut rv_Contact> {
        self.points
            .iter_mut()
            .find(|(id, c)| *id == source && !c.p_edges.p_released)
            .map(|(_, c)| c)
    }

    fn contact(&mut self, source: Source, phase: Phase, pos: Vec2) -> Option<&mut rv_Contact> {
        if !self.focus.p_focused {
            return None;
        }
        if phase != Phase::Press {
            return self.live(source);
        }
        if !pos.is_finite() {
            return None;
        }
        if let Some(c) = self.live(source) {
            *c = rv_cancel_contact(*c);
        }
        // Never recycle an identifier or slot while its release is pending.
        if self.points.len() >= MAX_CONTACTS {
            return None;
        }
        loop {
            self.next = self.next.wrapping_add(1).max(1);
            if !self
                .points
                .iter()
                .any(|(_, c)| c.p_id == u64::from(self.next))
            {
                break;
            }
        }
        let c = rv_new_contact(
            self.next.into(),
            matches!(source, Source::Pen(_)),
            pos.into(),
        );
        self.points.push((source, c));
        self.points.last_mut().map(|(_, c)| c)
    }

    pub(crate) fn touch(
        &mut self,
        device: u64,
        finger: u64,
        phase: Phase,
        pos: Vec2,
        pressure: f32,
    ) {
        if let Some(c) = self.contact(Source::Touch(device, finger), phase, pos) {
            *c = rv_touch_move(
                *c,
                pos.into(),
                pressure,
                phase == Phase::Release,
                phase == Phase::Cancel,
            );
        }
    }

    pub(crate) fn pen(&mut self, pen: Pen) {
        if !self.focus.p_focused {
            return;
        }
        let slot = self.pens.iter().position(|(id, _)| *id == pen.id);
        let mut axes = slot.map(|i| self.pens[i].1).unwrap_or(NEUTRAL);
        if let Some((axis, value)) = pen.axis {
            if !value.is_finite() {
                return;
            }
            axes = rv_pen_axes(axes, axis, value);
            if let Some(i) = slot {
                self.pens.remove(i);
            }
            if self.pens.len() >= MAX_CONTACTS {
                self.pens.remove(0);
            }
            self.pens.push((pen.id, axes));
        }
        if let Some(c) = self.contact(Source::Pen(pen.id), pen.phase, pen.position) {
            *c = rv_pointer_move(
                *c,
                pen.position.into(),
                axes,
                pen.eraser,
                pen.barrel,
                pen.phase == Phase::Release,
            );
        }
    }

    pub(crate) fn pen_left(&mut self, id: u32) {
        if let Some(c) = self.live(Source::Pen(id)) {
            *c = rv_cancel_contact(*c);
        }
        self.pens.retain(|(device, _)| *device != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(input: &mut Input, device: u64, x: f32, phase: Phase) {
        input
            .pointers
            .touch(device, 2026, phase, Vec2::new(x, 2.0 * x), 1.5);
    }

    fn pen(phase: Phase, axis: Option<(u64, f32)>) -> Pen {
        Pen {
            id: 4056,
            position: Vec2::new(1.0, 2.0),
            phase,
            eraser: true,
            barrel: true,
            axis,
        }
    }

    #[test]
    fn window_local_ids_and_non_consuming_snapshots() {
        let mut a = Input::default();
        let mut b = Input::default();
        touch(&mut a, 12, 10.0, Phase::Press);
        touch(&mut a, 13, 20.0, Phase::Press);
        touch(&mut b, 12, 90.0, Phase::Press);
        touch(&mut a, 12, 17.0, Phase::Motion);
        touch(&mut a, 12, 15.0, Phase::Release);
        let samples = a.contacts().collect::<Vec<_>>();
        assert_eq!(samples, a.contacts().collect::<Vec<_>>());
        assert_eq!(samples.len(), 2);
        assert_eq!((samples[0].id, samples[1].id), (1, 2));
        assert_eq!((samples[0].dx, samples[0].dy), (5.0, 10.0));
        assert!(samples[0].pressed && samples[0].released && !samples[0].canceled);
        let other = b.contacts().next().unwrap();
        assert_eq!((other.id, other.x, other.pressure), (1, 90.0, 1.0));
        a.consume_transient();
        assert_eq!(a.contacts().len(), 1);
        let remaining = a.contacts().next().unwrap();
        assert!(!remaining.pressed && !remaining.released);
        assert_eq!((remaining.id, remaining.dx), (2, 0.0));
        assert!(b.contacts().next().unwrap().pressed);
    }

    #[test]
    fn focus_edges_survive_until_the_simulation_tick() {
        let mut input = Input::default();
        touch(&mut input, 1000, 1.0, Phase::Press);
        input.pointers.set_focus(false);
        input.pointers.set_focus(false);
        touch(&mut input, 2000, 2.0, Phase::Press);
        input.pointers.set_focus(true);
        assert!(input.window_focused() && input.focus_lost() && input.focus_gained());
        assert_eq!(input.contacts().len(), 1);
        let canceled = input.contacts().next().unwrap();
        assert!(canceled.canceled && canceled.released);
        assert_eq!(canceled.pressure, 0.0);
        input.consume_transient();
        assert!(input.window_focused() && !input.focus_lost() && !input.focus_gained());
        assert_eq!(input.contacts().len(), 0);
        input.pointers.set_focus(true);
        assert!(!input.focus_gained());
    }

    #[test]
    fn pen_pressure_precedes_contact_and_expires_on_exit() {
        let mut input = Input::default();
        for (index, value) in [(0, 0.4), (1, -98.0), (2, 30.0), (2, f32::NAN)] {
            input.pointers.pen(pen(Phase::Motion, Some((index, value))));
        }
        assert_eq!(input.contacts().len(), 0);
        input.pointers.pen(pen(Phase::Press, None));
        let p = input.contacts().next().unwrap();
        assert!(p.pen && p.eraser && p.barrel && p.pressed);
        assert_eq!((p.pressure, p.tilt_x, p.tilt_y), (0.4, -90.0, 30.0));
        input.pointers.pen_left(4056);
        assert!(input.contacts().next().unwrap().canceled);
        input.consume_transient();
        input.pointers.pen(pen(Phase::Press, None));
        let second = input.contacts().next().unwrap();
        assert_eq!(
            (second.pressure, second.tilt_x, second.tilt_y),
            (0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn bounded_slots_keep_pending_releases_and_skip_zero_ids() {
        let mut input = Input::default();
        touch(&mut input, 1, 4.0, Phase::Press);
        input.pointers.next = u32::MAX;
        touch(&mut input, 1, 5.0, Phase::Press);
        for device in 2..40 {
            touch(&mut input, device, 7.0, Phase::Press);
        }
        let all = input.contacts().collect::<Vec<_>>();
        assert_eq!(all.len(), MAX_CONTACTS);
        assert!(all[0].canceled);
        assert_eq!((all[0].id, all[1].id), (1, 2));
        input.consume_transient();
        touch(&mut input, 1, f32::NAN, Phase::Release);
        let released = input.contacts().next().unwrap();
        assert!(released.released && released.x == 5.0);
        input.consume_transient();
        touch(&mut input, 41, 10.0, Phase::Press);
        assert_eq!(input.contacts().len(), MAX_CONTACTS - 1);
    }
}
