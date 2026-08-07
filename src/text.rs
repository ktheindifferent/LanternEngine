use crate::{Color, Frame};

#[derive(Clone, Copy, Debug, Default)]
pub struct TextStyle {
    pub scale: i32,
    pub char_spacing: i32,
    pub line_spacing: i32,
    pub shadow: Option<Color>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMetrics {
    pub width: i32,
    pub height: i32,
}

impl TextStyle {
    pub const fn with_scale(scale: i32) -> Self {
        Self {
            scale,
            char_spacing: 1,
            line_spacing: 1,
            shadow: None,
        }
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self::with_scale(1)
    }
}

pub fn draw_text(frame: &mut Frame, x: i32, y: i32, text: &str, color: Color) {
    let _ = draw_text_styled(frame, x, y, text, color, TextStyle::default());
}

pub fn draw_text_scaled(
    frame: &mut Frame,
    x: i32,
    y: i32,
    scale: i32,
    text: &str,
    color: Color,
) {
    let _ = draw_text_styled(
        frame,
        x,
        y,
        text,
        color,
        TextStyle::with_scale(scale),
    );
}

pub fn measure_text(text: &str, scale: i32) -> (i32, i32) {
    measure_text_styled(text, TextStyle::with_scale(scale))
}

pub fn measure_text_styled(text: &str, style: TextStyle) -> (i32, i32) {
    let style = normalized_style(style);
    let line_height = glyph_height() * style.scale + style.line_spacing * style.scale;

    let mut max_width = 0;
    let mut lines = 0;

    for line in text.split('\n') {
        let chars = line.chars().count() as i32;
        let width = if chars > 0 {
            chars * glyph_width() * style.scale + (chars - 1) * style.char_spacing * style.scale
        } else {
            0
        };
        max_width = max_width.max(width);
        lines += 1;
    }

    (
        max_width,
        (lines.max(1) as i32) * line_height.max(1),
    )
}

pub fn draw_text_wrapped(
    frame: &mut Frame,
    x: i32,
    y: i32,
    text: &str,
    max_width: i32,
    color: Color,
    style: TextStyle,
) -> TextMetrics {
    let style = normalized_style(style);
    if max_width <= 0 {
        return draw_text_styled(frame, x, y, text, color, style);
    }

    let line_height = glyph_height() * style.scale + style.line_spacing * style.scale;
    let mut metrics = TextMetrics {
        width: 0,
        height: 0,
    };
    let mut cursor_y = y;
    let mut draw_line = |yy: i32, segment: &str| {
        if segment.is_empty() {
            return;
        }
        let _ = draw_text_styled(frame, x, yy, segment, color, style);
        let segment_width = measure_text_styled(segment, style).0;
        metrics.width = metrics.width.max(segment_width);
    };

    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            metrics.height = metrics.height.max(cursor_y - y + line_height.max(1));
            cursor_y += line_height.max(1);
            continue;
        }

        let mut line = String::new();
        for word in paragraph.split_ascii_whitespace() {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            let candidate_width = measure_text_styled(&candidate, style).0;
            if !line.is_empty() && candidate_width > max_width {
                draw_line(cursor_y, &line);
                metrics.height = metrics.height.max(cursor_y - y + line_height.max(1));
                cursor_y += line_height.max(1);
                line.clear();
            }
            if line.is_empty() {
                line.push_str(word);
            } else {
                line.push(' ');
                line.push_str(word);
            }
        }
        draw_line(cursor_y, &line);
        metrics.height = metrics.height.max(cursor_y - y + line_height.max(1));
        cursor_y += line_height.max(1);
    }

    metrics
}

pub fn draw_text_styled(
    frame: &mut Frame,
    x: i32,
    y: i32,
    text: &str,
    color: Color,
    style: TextStyle,
) -> TextMetrics {
    let style = normalized_style(style);
    let mut cursor_x = x;
    let mut cursor_y = y;
    let line_height = glyph_height() * style.scale + style.line_spacing * style.scale;
    let mut max_x = x;
    let mut lines = 1;

    let char_advance = glyph_width() * style.scale + style.char_spacing * style.scale;

    for ch in text.chars() {
        if ch == '\n' {
            cursor_y += line_height;
            cursor_x = x;
            lines += 1;
            continue;
        }
        if let Some(shadow) = style.shadow {
            draw_glyph(
                frame,
                cursor_x + style.scale,
                cursor_y + style.scale,
                ch,
                shadow,
                style.scale,
            );
        }
        draw_glyph(
            frame,
            cursor_x,
            cursor_y,
            ch,
            color,
            style.scale,
        );
        cursor_x += char_advance;
        max_x = max_x.max(cursor_x);
    }

    let line_height = line_height.max(1);
    TextMetrics {
        width: max_x - x,
        height: lines.max(1) * line_height,
    }
}

fn normalized_style(style: TextStyle) -> TextStyle {
    TextStyle {
        scale: style.scale.max(1),
        char_spacing: style.char_spacing.max(0),
        line_spacing: style.line_spacing.max(0),
        shadow: style.shadow,
    }
}

fn glyph_width() -> i32 {
    5
}

fn glyph_height() -> i32 {
    7
}

fn draw_glyph(frame: &mut Frame, x: i32, y: i32, ch: char, color: Color, scale: i32) {
    let rows = glyph(ch);
    for (yy, row) in rows.iter().enumerate() {
        for xx in 0..5 {
            if row & (1 << (4 - xx)) != 0 {
                for oy in 0..scale {
                    for ox in 0..scale {
                        frame.set(
                            x + xx * scale + ox,
                            y + yy as i32 * scale + oy,
                            color,
                        );
                    }
                }
            }
        }
    }
}

fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 14],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [1, 1, 1, 1, 17, 17, 14],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [18, 18, 18, 31, 2, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 6, 4, 8],
        ':' => [0, 4, 4, 0, 4, 4, 0],
        ';' => [0, 4, 4, 0, 4, 4, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '=' => [0, 31, 0, 0, 31, 0, 0],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '[' => [30, 16, 16, 16, 16, 16, 30],
        ']' => [30, 2, 2, 2, 2, 2, 30],
        '\\' => [17, 17, 10, 4, 10, 17, 17],
        _ => [0, 0, 0, 0, 0, 0, 0],
    }
}
