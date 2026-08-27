//! Responsive sidebar navigation for native Lantern applications.
//!
//! Wide surfaces receive a persistent navigation column. Narrow surfaces keep
//! their content at full width and expose the same destinations through a
//! dismissible drawer. The state and hit testing live in the engine so apps do
//! not need to reimplement mobile drawer behavior.

use crate::{Color, Frame, FrameBlend, TextClip, TrueTypeFont};

/// Integer rectangle used by [`SidebarNav`] layout and hit testing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SidebarNavRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl SidebarNavRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        self.width > 0
            && self.height > 0
            && x >= self.x
            && y >= self.y
            && x < self.x.saturating_add(self.width)
            && y < self.y.saturating_add(self.height)
    }
}

/// Responsive presentation selected for the current surface width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarNavPresentation {
    Persistent,
    Drawer,
}

/// Geometry and sizing policy shared by layout, drawing, and hit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SidebarNavConfig {
    /// Width at which navigation changes from a drawer to a persistent column.
    pub persistent_breakpoint: i32,
    pub persistent_width: i32,
    pub drawer_width: i32,
    pub toggle_size: i32,
    pub header_height: i32,
    pub item_height: i32,
    pub item_gap: i32,
    pub padding: i32,
}

impl Default for SidebarNavConfig {
    fn default() -> Self {
        Self {
            persistent_breakpoint: 680,
            persistent_width: 208,
            drawer_width: 292,
            toggle_size: 40,
            header_height: 62,
            item_height: 44,
            item_gap: 6,
            padding: 10,
        }
    }
}

/// Calculated sidebar and content geometry for one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarNavLayout {
    pub presentation: SidebarNavPresentation,
    pub bounds: SidebarNavRect,
    pub content: SidebarNavRect,
    pub drawer: SidebarNavRect,
    pub scrim: SidebarNavRect,
    pub toggle: SidebarNavRect,
    pub items: Vec<SidebarNavRect>,
    pub drawer_visible: bool,
}

/// Result of routing a pointer click through the navigation surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarNavAction {
    None,
    Toggled(bool),
    Selected(usize),
    Dismissed,
}

/// Stateful responsive sidebar and mobile drawer controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarNav {
    config: SidebarNavConfig,
    drawer_open: bool,
}

impl Default for SidebarNav {
    fn default() -> Self {
        Self::new(SidebarNavConfig::default())
    }
}

impl SidebarNav {
    pub const fn new(config: SidebarNavConfig) -> Self {
        Self {
            config,
            drawer_open: false,
        }
    }

    pub const fn config(&self) -> SidebarNavConfig {
        self.config
    }

    pub const fn is_open(&self) -> bool {
        self.drawer_open
    }

    pub fn open(&mut self) {
        self.drawer_open = true;
    }

    pub fn close(&mut self) {
        self.drawer_open = false;
    }

    pub fn toggle(&mut self) {
        self.drawer_open = !self.drawer_open;
    }

    /// Computes responsive navigation geometry within an application-owned
    /// shell region. `bounds` can exclude a player bar or system inset.
    pub fn layout(&self, bounds: SidebarNavRect, item_count: usize) -> SidebarNavLayout {
        let config = self.config;
        let presentation = if bounds.width >= config.persistent_breakpoint {
            SidebarNavPresentation::Persistent
        } else {
            SidebarNavPresentation::Drawer
        };
        let persistent_width = config.persistent_width.clamp(0, bounds.width.max(0));
        let drawer_width = config
            .drawer_width
            .min((bounds.width - config.toggle_size - config.padding).max(config.toggle_size * 3))
            .clamp(0, bounds.width.max(0));
        let drawer = SidebarNavRect::new(
            bounds.x,
            bounds.y,
            match presentation {
                SidebarNavPresentation::Persistent => persistent_width,
                SidebarNavPresentation::Drawer => drawer_width,
            },
            bounds.height.max(0),
        );
        let content = match presentation {
            SidebarNavPresentation::Persistent => SidebarNavRect::new(
                bounds.x + drawer.width,
                bounds.y,
                (bounds.width - drawer.width).max(0),
                bounds.height.max(0),
            ),
            SidebarNavPresentation::Drawer => bounds,
        };
        let toggle = SidebarNavRect::new(
            bounds.x + config.padding,
            bounds.y + (config.header_height - config.toggle_size).max(0) / 2,
            config.toggle_size,
            config.toggle_size,
        );
        let item_width = (drawer.width - config.padding * 2).max(0);
        let item_y = bounds.y + config.header_height;
        let items = (0..item_count)
            .map(|index| {
                SidebarNavRect::new(
                    drawer.x + config.padding,
                    item_y + index as i32 * (config.item_height + config.item_gap),
                    item_width,
                    config.item_height,
                )
            })
            .collect();
        SidebarNavLayout {
            presentation,
            bounds,
            content,
            drawer,
            scrim: bounds,
            toggle,
            items,
            drawer_visible: presentation == SidebarNavPresentation::Persistent || self.drawer_open,
        }
    }

    /// Routes a click and updates drawer state. Selecting a destination on a
    /// narrow surface closes the drawer automatically.
    pub fn handle_click(&mut self, layout: &SidebarNavLayout, x: i32, y: i32) -> SidebarNavAction {
        if layout.presentation == SidebarNavPresentation::Drawer && layout.toggle.contains(x, y) {
            self.toggle();
            return SidebarNavAction::Toggled(self.drawer_open);
        }
        if !layout.drawer_visible {
            return SidebarNavAction::None;
        }
        if let Some(index) = layout.items.iter().position(|item| item.contains(x, y)) {
            if layout.presentation == SidebarNavPresentation::Drawer {
                self.close();
            }
            return SidebarNavAction::Selected(index);
        }
        if layout.presentation == SidebarNavPresentation::Drawer
            && layout.scrim.contains(x, y)
            && !layout.drawer.contains(x, y)
        {
            self.close();
            return SidebarNavAction::Dismissed;
        }
        SidebarNavAction::None
    }
}

/// One application destination rendered by [`draw_sidebar_nav`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SidebarNavItem<'a> {
    pub label: &'a str,
    pub selected: bool,
}

/// Colors and typography for the engine-provided navigation surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarNavStyle {
    pub surface: Color,
    pub selected_surface: Color,
    pub border: Color,
    pub text: Color,
    pub selected_text: Color,
    pub scrim: Color,
    pub scrim_alpha: u8,
    pub font_px: f32,
}

impl Default for SidebarNavStyle {
    fn default() -> Self {
        Self {
            surface: Color::rgb(17, 22, 31),
            selected_surface: Color::rgb(96, 220, 178),
            border: Color::rgb(46, 58, 75),
            text: Color::rgb(235, 240, 247),
            selected_text: Color::rgb(9, 12, 18),
            scrim: Color::BLACK,
            scrim_alpha: 164,
            font_px: 16.0,
        }
    }
}

/// Draws the complete responsive navigation surface, including the mobile
/// scrim, drawer, destination rows, and menu/close affordance.
pub fn draw_sidebar_nav(
    frame: &mut Frame,
    layout: &SidebarNavLayout,
    items: &[SidebarNavItem<'_>],
    title: &str,
    font: &TrueTypeFont,
    style: SidebarNavStyle,
) {
    if layout.presentation == SidebarNavPresentation::Drawer && layout.drawer_visible {
        frame.blend_rounded_rect(
            layout.scrim.x,
            layout.scrim.y,
            layout.scrim.width,
            layout.scrim.height,
            0,
            FrameBlend::new(style.scrim, style.scrim_alpha),
        );
    }
    if layout.drawer_visible {
        frame.rect(
            layout.drawer.x,
            layout.drawer.y,
            layout.drawer.width,
            layout.drawer.height,
            style.surface,
        );
        frame.rect_outline(
            layout.drawer.x,
            layout.drawer.y,
            layout.drawer.width,
            layout.drawer.height,
            style.border,
        );
        if !title.is_empty() {
            let title_x = layout.toggle.x + layout.toggle.width + 12;
            let title_y = layout.toggle.y
                + (layout.toggle.height - font.measure(title, style.font_px).height) / 2;
            let clip = TextClip::new(
                title_x,
                layout.drawer.y,
                (layout.drawer.x + layout.drawer.width - title_x - 8).max(0),
                layout.drawer.height,
            );
            font.draw_clipped(
                frame,
                (title_x, title_y),
                title,
                style.font_px,
                style.text,
                clip,
            );
        }
        for (rect, item) in layout.items.iter().zip(items) {
            if item.selected {
                frame.rounded_rect(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    5,
                    style.selected_surface,
                );
            }
            let color = if item.selected {
                style.selected_text
            } else {
                style.text
            };
            let metrics = font.measure(item.label, style.font_px);
            let text_x = rect.x + 14;
            let text_y = rect.y + (rect.height - metrics.height) / 2;
            font.draw_clipped(
                frame,
                (text_x, text_y),
                item.label,
                style.font_px,
                color,
                TextClip::new(rect.x, rect.y, rect.width, rect.height),
            );
        }
    }

    if layout.presentation == SidebarNavPresentation::Drawer {
        let toggle = layout.toggle;
        frame.rounded_rect(
            toggle.x,
            toggle.y,
            toggle.width,
            toggle.height,
            6,
            style.surface,
        );
        frame.rounded_rect_outline(
            toggle.x,
            toggle.y,
            toggle.width,
            toggle.height,
            6,
            style.border,
        );
        let left = toggle.x + 11;
        let right = toggle.x + toggle.width - 11;
        let top = toggle.y + 12;
        let bottom = toggle.y + toggle.height - 12;
        if layout.drawer_visible {
            frame.line(left, top, right, bottom, style.text);
            frame.line(right, top, left, bottom, style.text);
        } else {
            for offset in [0, 7, 14] {
                frame.line(left, top + offset, right, top + offset, style.text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SidebarNav, SidebarNavAction, SidebarNavPresentation, SidebarNavRect};

    #[test]
    fn narrow_layout_preserves_full_width_content_and_starts_closed() {
        let nav = SidebarNav::default();
        let bounds = SidebarNavRect::new(0, 42, 390, 600);
        let layout = nav.layout(bounds, 7);

        assert_eq!(layout.presentation, SidebarNavPresentation::Drawer);
        assert_eq!(layout.content, bounds);
        assert!(!layout.drawer_visible);
        assert_eq!(layout.items.len(), 7);
    }

    #[test]
    fn toggle_selection_and_outside_click_update_drawer_state() {
        let mut nav = SidebarNav::default();
        let bounds = SidebarNavRect::new(0, 42, 390, 600);
        let closed = nav.layout(bounds, 7);
        assert_eq!(
            nav.handle_click(&closed, closed.toggle.x + 1, closed.toggle.y + 1),
            SidebarNavAction::Toggled(true)
        );

        let open = nav.layout(bounds, 7);
        let row = open.items[3];
        assert_eq!(
            nav.handle_click(&open, row.x + 1, row.y + 1),
            SidebarNavAction::Selected(3)
        );
        assert!(!nav.is_open());

        nav.open();
        let open = nav.layout(bounds, 7);
        assert_eq!(
            nav.handle_click(&open, open.drawer.width + 8, open.bounds.y + 8),
            SidebarNavAction::Dismissed
        );
        assert!(!nav.is_open());
    }

    #[test]
    fn wide_layout_reserves_a_persistent_content_column() {
        let nav = SidebarNav::default();
        let layout = nav.layout(SidebarNavRect::new(0, 42, 1_440, 800), 7);

        assert_eq!(layout.presentation, SidebarNavPresentation::Persistent);
        assert!(layout.drawer_visible);
        assert_eq!(layout.content.x, layout.drawer.width);
        assert_eq!(layout.content.width + layout.drawer.width, 1_440);
    }
}
