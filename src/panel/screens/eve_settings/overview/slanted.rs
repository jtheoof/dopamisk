//! Italic text. EVE's font has no italic, so its letters are drawn from their
//! outlines, slanted. What it doesn't have, such as ★, stays upright.

use std::fmt::Write;

use gpui::{
    canvas, point, size, App, Bounds, FontId, FontWeight, IntoElement, Pixels, Point, RenderOnce,
    ShapedLine, SharedString, TransformationMatrix, UnderlineStyle, Window,
};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

use super::*;
use crate::ui_font::Outlines;

/// How far right a letter leans, for its height: 14 degrees, as browsers do.
const LEAN: f32 = 0.25;

/// A line of text in the style around it, slanted.
#[derive(IntoElement)]
pub struct Slanted {
    pub text: SharedString,
    pub underlined: bool,
}

impl RenderOnce for Slanted {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = window.text_style();
        if !cx.has_global::<Outlines>() {
            // The system's font, which has one.
            let text = div().italic().when(self.underlined, |d| d.underline());
            return text.child(self.text).into_any_element();
        }
        let font_size = style.font_size.to_pixels(window.rem_size());
        let run = style.to_run(self.text.len());
        let faces = [FontWeight::NORMAL, run.font.weight].map(|weight| {
            let font = gpui::Font {
                weight,
                ..run.font.clone()
            };
            window.text_system().resolve_font(&font)
        });
        let text = window.text_system();
        let line = text.shape_line(self.text, font_size, &[run], None);
        let (width, height) = (line.width, window.line_height());
        let paint = move |bounds: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            let ink = style.color;
            if let Err(e) = paint(&line, faces, bounds, ink, window, cx) {
                eprintln!("Panel: can't draw italic text: {e}");
            }
            if self.underlined {
                let y = gpui::underline_y_offset(height, line.ascent, line.descent);
                let under = UnderlineStyle {
                    thickness: size::LINE,
                    color: Some(ink),
                    wavy: false,
                };
                window.paint_underline(bounds.origin + point(Pixels::ZERO, y), width, &under);
            }
        };
        canvas(|_, _, _| (), paint)
            .flex_none()
            .w(width)
            .h(height)
            .into_any_element()
    }
}

/// Its letters in one picture, and the others one by one. `faces` are EVE's
/// regular font and the one asked for, the same where there's no bold.
fn paint(
    line: &ShapedLine,
    faces: [FontId; 2],
    bounds: Bounds<Pixels>,
    ink: gpui::Hsla,
    window: &mut Window,
    cx: &App,
) -> anyhow::Result<()> {
    let files = cx.global::<Outlines>();
    let regular = Face::parse(&files.regular, 0)?;
    let bold = files.bold.as_deref().map(|f| Face::parse(f, 0));
    let bold = bold.transpose()?;
    let above = (bounds.size.height - line.ascent - line.descent) / 2.;
    let baseline = above + line.ascent;

    // Room for what leans out, on whole pixels of the screen.
    let room = bounds.size.height * LEAN;
    let corner = bounds.origin - point(room, Pixels::ZERO);
    let corner = point(window.pixel_snap(corner.x), window.pixel_snap(corner.y));
    let (wide, high) = (bounds.size.width + room * 2., bounds.size.height);
    let area = Bounds::new(
        corner,
        size(window.pixel_snap(wide), window.pixel_snap(high)),
    );

    let mut path = SvgPath::default();
    for run in &line.runs {
        let face = match run.font_id {
            id if id == faces[0] => Some(&regular),
            id if id == faces[1] => bold.as_ref(),
            _ => None,
        };
        for glyph in run.glyphs.iter() {
            let at = bounds.origin + point(glyph.position.x, baseline + glyph.position.y);
            if let Some(face) = face {
                path.at = at - area.origin;
                path.scale = f32::from(line.font_size) / f32::from(face.units_per_em());
                // Nothing for a space.
                face.outline_glyph(GlyphId(glyph.id.0 as u16), &mut path);
            } else if glyph.is_emoji {
                window.paint_emoji(at, run.font_id, glyph.id, line.font_size)?;
            } else {
                window.paint_glyph(at, run.font_id, glyph.id, line.font_size, ink)?;
            }
        }
    }
    if path.d.is_empty() {
        return Ok(());
    }
    let svg = path.svg(area.size);
    // What the drawing is kept under.
    let name = SharedString::from(format!("slanted:{svg}"));
    let upright = TransformationMatrix::unit();
    window.paint_svg(area, name, Some(svg.as_bytes()), upright, ink, cx)
}

/// Outlines as an SVG path, each letter from `at` on its baseline.
#[derive(Default)]
struct SvgPath {
    d: String,
    at: Point<Pixels>,
    scale: f32,
}

impl SvgPath {
    fn put(&mut self, command: char, points: &[(f32, f32)]) {
        self.d.push(command);
        for (x, y) in points {
            let (x, y) = ((x + y * LEAN) * self.scale, -y * self.scale);
            let (x, y) = (f32::from(self.at.x) + x, f32::from(self.at.y) + y);
            let _ = write!(self.d, "{x:.2} {y:.2} ");
        }
    }

    fn svg(&self, area: gpui::Size<Pixels>) -> String {
        let (w, h) = (f32::from(area.width), f32::from(area.height));
        let d = &self.d;
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><path d="{d}"/></svg>"#
        )
    }
}

impl OutlineBuilder for SvgPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.put('M', &[(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.put('L', &[(x, y)]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.put('Q', &[(x1, y1), (x, y)]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.put('C', &[(x1, y1), (x2, y2), (x, y)]);
    }

    fn close(&mut self) {
        self.d.push('Z');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_lean_right_from_their_baseline() {
        let mut path = SvgPath {
            scale: 0.5,
            ..SvgPath::default()
        };
        path.move_to(10., 0.);
        path.line_to(10., 100.);
        path.close();
        assert_eq!(path.d, "M5.00 0.00 L17.50 -50.00 Z");
    }
}
