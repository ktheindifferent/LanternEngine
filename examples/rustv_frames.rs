//! Emit exact pixels after each operation so check-rustv.sh can detect
//! changes even if a later pass would have hidden the first difference.
use lantern_engine::{Bloom, Color, ColorGrade, Frame, Fxaa};
use std::io::{self, Write};

struct Samples(u32);

impl Samples {
    fn word(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn value(&mut self) -> f32 {
        (self.word() % 2001) as f32 / 1000.0 - 0.25
    }
}

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut random = Samples(0x9fac_e711);
    for case in 0..256 {
        let (width, height) = match case {
            0 => (0, 0),
            1 => (1, 31),
            2 => (29, 1),
            3 => (3, 3),
            _ => (
                (random.word() % 39 + 1) as usize,
                (random.word() % 29 + 1) as usize,
            ),
        };
        let mut frame = Frame::new(width, height);
        let size = (width, height);
        let input: Vec<_> = (0..width * height).map(|_| random.word()).collect();
        let tint = Color::rgb(
            random.word() as u8,
            random.word() as u8,
            random.word() as u8,
        );
        let mut record = |name: &str, frame: &Frame| {
            writeln!(out, "{case} {name} {size:?} {:?}", frame.pixels())
        };
        // Restart each pass from a mix of transparent and opaque pixels.
        frame.blit_argb(0, 0, width, height, &input);
        frame.fade(tint, random.value());
        record("fade", &frame)?;
        frame.blit_argb(0, 0, width, height, &input);
        frame.grain(random.word(), random.value());
        record("grain", &frame)?;
        frame.blit_argb(0, 0, width, height, &input);
        frame.vignette(tint, random.value());
        record("vignette", &frame)?;
        frame.blit_argb(0, 0, width, height, &input);
        frame.color_grade(ColorGrade {
            exposure: random.value() * 10.0 - 6.0,
            contrast: random.value(),
            saturation: random.value(),
            lift: random.value() - 0.75,
            tint,
            tint_strength: random.value(),
        });
        record("grade", &frame)?;
        frame.blit_argb(0, 0, width, height, &input);
        frame.apply_fxaa(Fxaa {
            absolute_threshold: random.value() * 0.1,
            relative_threshold: random.value() * 0.2,
            blend_strength: random.value(),
        });
        record("fxaa", &frame)?;
        frame.blit_argb(0, 0, width, height, &input);
        frame.apply_bloom(Bloom {
            threshold: random.value(),
            soft_knee: random.value(),
            radius: case % 15,
            intensity: random.value(),
        });
        record("bloom", &frame)?;
        frame.apply_bloom(Bloom::default());
        frame.apply_fxaa(Fxaa::default());
        frame.color_grade(ColorGrade::default());
        record("composite", &frame)?;

        let w = 1 + (random.word() % 23) as usize;
        let h = 1 + (random.word() % 19) as usize;
        frame.set_logical_extent(w, h);
        let clip = frame.push_clip_rect(-1, 1, w as i32, h as i32);
        let (x, y) = ((case % 11) as i32 - 7, (case % 7) as i32 - 3);
        let dst = (case % 31, case % 21);
        frame.blit_argb_scaled(x, y, dst, size, &input);
        record("nearest", &frame)?;
        frame.blit_argb_scaled_linear(x, y, dst, size, &input);
        record("linear", &frame)?;
        frame.blit_argb_alpha_scaled(x, y, dst, size, &input);
        record("alpha", &frame)?;
        frame.restore_clip(clip);
        frame.blend_pixel(x, y, tint, random.word() as u8);
        frame.rounded_rect_outline(x, y, 17, 15, 4, tint);
        frame.filled_circle(x, y, 3.25, tint);
        frame.line(x, y, w as i32 - 2, h as i32 + 1, tint);
        frame.filled_triangle((x, y), (w as i32, 1), (4, h as i32), tint);
        record("geometry", &frame)?;
    }
    out.flush()
}
