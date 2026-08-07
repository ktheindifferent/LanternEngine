use crate::{Color, Frame};

#[derive(Clone, Copy, Debug, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TextStyle {
    pub scale: i32,
    pub char_spacing: i32,
    pub line_spacing: i32,
    pub shadow: Option<Color>,
    pub align: TextAlign,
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
            align: TextAlign::Left,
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
    let line_height = line_height_for(style).max(1);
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
        (lines.max(1)) * line_height,
    )
}

pub fn measure_text_wrapped(text: &str, max_width: i32, style: TextStyle) -> TextMetrics {
    let style = normalized_style(style);
    if max_width <= 0 {
        let (width, height) = measure_text_styled(text, style);
        return TextMetrics { width, height };
    }

    let lines = wrap_lines(text, max_width, style);
    let mut metrics = TextMetrics {
        width: 0,
        height: 0,
    };
    let line_height = line_height_for(style).max(1);

    for line in &lines {
        let width = measure_text_styled(line, style).0;
        metrics.width = metrics.width.max(width);
        metrics.height += line_height;
    }
    if metrics.height == 0 {
        metrics.height = line_height;
    }

    metrics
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

    let lines = wrap_lines(text, max_width, style);
    if lines.is_empty() {
        return TextMetrics {
            width: 0,
            height: line_height_for(style).max(1),
        };
    }

    let mut cursor_y = y;
    let mut metrics = TextMetrics {
        width: 0,
        height: 0,
    };
    let line_height = line_height_for(style).max(1);

    for line in &lines {
        let line_width = measure_text_styled(line, style).0;
        let free = (max_width - line_width).max(0);
        let line_x = match style.align {
            TextAlign::Left => x,
            TextAlign::Center => x + free / 2,
            TextAlign::Right => x + free,
        };
        let _ = draw_text_styled(frame, line_x, cursor_y, line, color, style);
        metrics.width = metrics.width.max(line_width);
        metrics.height += line_height;
        cursor_y += line_height;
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
    let line_height = line_height_for(style).max(1);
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
        align: style.align,
    }
}

fn wrap_lines(text: &str, max_width: i32, style: TextStyle) -> Vec<String> {
    if max_width <= 0 {
        return text.split('\n').map(str::to_string).collect();
    }

    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }

        for word in paragraph.split_ascii_whitespace() {
            let word_width = measure_text_styled(word, style).0;

            if current.is_empty() {
                if word_width <= max_width {
                    current.push_str(word);
                } else {
                    let parts = split_long_word(word, max_width, style);
                    if let Some((first, rest)) = parts.split_first() {
                        current.push_str(first);
                        for part in rest {
                            lines.push(std::mem::take(&mut current));
                            current.push_str(part);
                        }
                    }
                }
                continue;
            }

            let candidate = format!("{current} {word}");
            if measure_text_styled(&candidate, style).0 <= max_width {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(std::mem::take(&mut current));
                if word_width <= max_width {
                    current.push_str(word);
                } else {
                    let parts = split_long_word(word, max_width, style);
                    if let Some((first, rest)) = parts.split_first() {
                        current.push_str(first);
                        for part in rest {
                            lines.push(std::mem::take(&mut current));
                            current.push_str(part);
                        }
                    }
                }
            }
        }

        lines.push(std::mem::take(&mut current));
    }

    if lines.is_empty() {
        lines.push(String::new());
    }

    lines
}

fn split_long_word(word: &str, max_width: i32, style: TextStyle) -> Vec<String> {
    let mut lines = Vec::new();
    let mut segment = String::new();

    for ch in word.chars() {
        let mut candidate = segment.clone();
        candidate.push(ch);
        if segment.is_empty() {
            segment = candidate;
            if measure_text_styled(&segment, style).0 > max_width {
                return vec![word.to_string()];
            }
            continue;
        }

        if measure_text_styled(&candidate, style).0 <= max_width {
            segment = candidate;
        } else {
            lines.push(std::mem::take(&mut segment));
            segment = String::new();
            segment.push(ch);
            if measure_text_styled(&segment, style).0 > max_width {
                return vec![word.to_string()];
            }
        }
    }

    if !segment.is_empty() {
        lines.push(segment);
    }
    if lines.is_empty() {
        lines.push(word.to_string());
    }
    lines
}

fn glyph_width() -> i32 {
    5
}

fn glyph_height() -> i32 {
    7
}

fn line_height_for(style: TextStyle) -> i32 {
    glyph_height() * style.scale + style.line_spacing * style.scale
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
