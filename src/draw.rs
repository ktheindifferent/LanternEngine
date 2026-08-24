use crate::{Color, Frame};

pub fn panel(frame: &mut Frame, x: i32, y: i32, w: i32, h: i32, fill: Color, border: Color) {
    frame.rect(x, y, w, h, fill);
    frame.rect_outline(x, y, w, h, border);
}

#[allow(clippy::too_many_arguments)]
pub fn progress_bar(
    frame: &mut Frame,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    amount: f32,
    fill: Color,
    back: Color,
) {
    frame.rect(x, y, w, h, back);
    let inner = ((w - 2).max(0) as f32 * amount.clamp(0.0, 1.0)) as i32;
    frame.rect(x + 1, y + 1, inner, (h - 2).max(0), fill);
}

pub fn sprite_batch_argb(frame: &mut Frame, sprites: &[SpriteRef<'_>]) {
    for sprite in sprites {
        if sprite.alpha {
            frame.blit_argb_alpha(
                sprite.x,
                sprite.y,
                sprite.width,
                sprite.height,
                sprite.pixels,
            );
        } else {
            frame.blit_argb(
                sprite.x,
                sprite.y,
                sprite.width,
                sprite.height,
                sprite.pixels,
            );
        }
    }
}

pub struct SpriteRef<'a> {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
    pub pixels: &'a [u32],
    pub alpha: bool,
}
