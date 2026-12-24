# Shared single-line fields

Use `LineEdit` for a path, search box or short title. Keep one editor per
field if the selection should survive a focus change. The application owns
the string, field focus and actions such as Save or Cancel.

## Keyboard and text

While a field has focus, call `control.set_text_input(true)` and route its
input to `handle_input`. Switch text input off when focus leaves the last
editor. Use the return value to decide whether to refresh search results.
Moving the caret or copying text leaves a search result list intact.

```rust
use lantern_engine::{EngineControl, Input, Key, LineEdit};

let mut control = EngineControl::default();
let mut query = String::from("old search");
let mut editor = LineEdit::at_end(&query);
control.set_text_input(true);

let mut select = Input::default();
select.set_key_down(Key::LeftCtrl, true);
select.set_key_pressed(Key::A, true);
assert!(!editor.handle_input(&mut query, 80, &select, &mut control));
assert_eq!(editor.selected(&query), "old search");

let mut commit = Input::default();
commit.push_text_input("東京");
assert!(editor.handle_input(&mut query, 80, &commit, &mut control));
assert_eq!(query, "東京");
assert_eq!(editor.caret(), 2);
control.set_text_input(false);
```

Arrows move a caret or collapse a selection. Home and End go to the edges.
Add Shift to extend from the anchor. Control or Command with an arrow moves
to the next word start. Words are separated by Unicode whitespace. The
same modifier with Backspace or Delete erases to a word boundary.
Control or Command with A, C or X selects all, copies or cuts. The engine
delivers a paste through the text input stream. Return, Tab and Escape
remain available to the host.

Indices and the input limit count Unicode scalars. A combining mark has
its own position. The editor handles committed text from an input method.
The platform owns composition before the commit. Control characters,
line separators and paragraph separators are skipped. At the length
limit an insertion can replace a selection and preserves the suffix.
When the underlying string changes outside the widget, restore a saved
selection with `select` to clamp both endpoints.

## Drawing and mouse placement

Measure a field with the same font and scale used to draw it. Paint a
background under the selected pixel range, then the visible substring and
a vertical line at `caret_x`. Give the layout one fewer pixel than the
field width if the caret needs a pixel of its own.

```rust
use lantern_engine::{LineEdit, LineMotion};

let value = "123雪ABC";
let mut edit = LineEdit::at_end(value);
let width = |s: &str| s.chars().count() as i32 * 8;
let view = edit.layout(value, 32, width);
assert_eq!(view.visible, "雪ABC");
assert_eq!(view.start, 3);
assert_eq!(view.caret_x, 32);

// Convert a click from screen to field-local pixels.
let pointer_x = 108;
let field_x = 100;
let position = view.index_at(pointer_x - field_x, width);
edit.place(value, position, false);
edit.navigate(value, LineMotion::Right, true);
assert_eq!(edit.selected(value), "A");
assert_eq!(edit.layout(value, 32, width).selection, 24..32);
```

For a drag, call `place` with extension disabled on the first press and
enabled for later positions. A proportional font can supply
`|s| font.measure(s, 14.0).width` as the width callback. Layout borrows
the original UTF-8 text, so there is no rendered copy to synchronize.

## Wrapping labels and previews

Use `visit_text_lines` for a multiline preview in any of the built-in
fixed-width fonts. Measurement and drawing share the same row boundaries.
The callback receives a `TextLine` borrowing a slice of the input. Its
`source` preserves the original spelling and internal whitespace. Iterate
`row.chars()` for the glyphs to paint. This lets a preview inspect one row
at a time without allocating a new string for every word or line.

```rust
use lantern_engine::{TextStyle, visit_text_lines};

let message = "Go   up now\n";
let mut widths = Vec::new();
let bounds = visit_text_lines(message, 29, TextStyle::default(), |row| {
    if widths.is_empty() {
        assert_eq!(row.source, "Go   up");
        assert!(row.chars().eq("Go up".chars()));
    }
    widths.push(row.width);
});
assert_eq!(widths, [29, 17, 0]);
assert_eq!((bounds.width, bounds.height), (29, 24));
```

Pass a positive width to wrap at ASCII whitespace and collapse each run
between words into a single space. Long words split at Unicode scalar
boundaries. A width smaller than a single glyph leaves each word on a row
of its own. A zero or negative width preserves whitespace and breaks only
at newlines. A trailing newline contributes an empty row.

Row widths and `measure_text_styled` exclude the last character's spacing.
For compatibility, the width returned by unwrapped `draw_text_styled`
includes that spacing. Use the measured width when aligning a label.
