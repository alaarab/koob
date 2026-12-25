//! Draws what a game's `draw` asked for into a PNG file, without a browser.
use ab_glyph::{Font, FontRef, OutlineCurve};
use resvg::usvg;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tiny_skia::*;

/// One call of a drawing function. The runtime makes these.
#[repr(C)]
pub struct Draw {
    kind: i64,
    numbers: [f64; 6],
    color: i64,
    text: *const u8,
    text_len: i64,
}

/// Inter, with the letters that Western European languages use. Its license is next to it.
const FONT: &[u8] = include_bytes!("font.ttf");

pub struct Canvas {
    pub width: f32,
    pub height: f32,
    /// Where the game's pictures are.
    pub dir: PathBuf,
    pictures: HashMap<String, Option<usvg::Tree>>,
}

fn paint(color: i64) -> Paint<'static> {
    let mut p = Paint::default();
    let [see_through, r, g, b] = (color as u32).to_be_bytes();
    p.set_color_rgba8(r, g, b, 255 - see_through);
    p
}

/// The outlines of a text whose middle is at 0, 0.
fn outlines(text: &str, size: f32) -> Option<tiny_skia::Path> {
    let font = FontRef::try_from_slice(FONT).unwrap();
    let k = size / font.units_per_em().unwrap();
    let width: f32 = text.chars().map(|c| font.h_advance_unscaled(font.glyph_id(c)) * k).sum();
    // Where browsers put the middle of a line.
    let base = size * 0.31;
    let mut x = -width / 2.0;
    let mut path = PathBuilder::new();
    for c in text.chars() {
        let id = font.glyph_id(c);
        let at = |p: ab_glyph::Point| (x + p.x * k, base - p.y * k);
        let mut last = None;
        for curve in font.outline(id).map(|o| o.curves).unwrap_or_default() {
            let from = match &curve {
                OutlineCurve::Line(a, _) | OutlineCurve::Quad(a, ..) | OutlineCurve::Cubic(a, ..) => at(*a),
            };
            if last != Some(from) {
                if last.is_some() {
                    path.close();
                }
                path.move_to(from.0, from.1);
            }
            let to = match curve {
                OutlineCurve::Line(_, b) => {
                    path.line_to(at(b).0, at(b).1);
                    at(b)
                }
                OutlineCurve::Quad(_, b, c) => {
                    path.quad_to(at(b).0, at(b).1, at(c).0, at(c).1);
                    at(c)
                }
                OutlineCurve::Cubic(_, b, c, d) => {
                    path.cubic_to(at(b).0, at(b).1, at(c).0, at(c).1, at(d).0, at(d).1);
                    at(d)
                }
            };
            last = Some(to);
        }
        if last.is_some() {
            path.close();
        }
        x += font.h_advance_unscaled(id) * k;
    }
    path.finish()
}

/// A slice of a circle, in short straight pieces.
fn slice(x: f32, y: f32, r: f32, from: f64, to: f64) -> Option<tiny_skia::Path> {
    let round = std::f64::consts::TAU;
    let turn = if to - from >= round { round } else { (to - from).rem_euclid(round) };
    let steps = (turn * (r as f64).sqrt() * 2.0).ceil().clamp(2.0, 400.0);
    let mut path = PathBuilder::new();
    path.move_to(x, y);
    for i in 0..=steps as usize {
        let a = from + turn * i as f64 / steps;
        path.line_to(x + r * a.cos() as f32, y + r * a.sin() as f32);
    }
    path.close();
    path.finish()
}

impl Canvas {
    pub fn new(width: f32, height: f32, dir: &Path) -> Canvas {
        Canvas { width, height, dir: dir.into(), pictures: HashMap::new() }
    }
    /// Pictures are 100 by 100 in here, whatever their real size, and are stretched from that.
    fn load(&mut self, name: &str) -> Result<&usvg::Tree, String> {
        let dir = &self.dir;
        let tree = self.pictures.entry(name.into()).or_insert_with(|| {
            let kind = crate::web::picture_kind(Path::new(name))?;
            let bytes = std::fs::read(dir.join(name)).ok()?;
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><image width="100" height="100" preserveAspectRatio="none" href="data:image/{kind};base64,{}"/></svg>"#,
                crate::web::base64(&bytes)
            );
            usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()
        });
        tree.as_ref().ok_or_else(|| format!("there is no picture `{name}` in the game's folder"))
    }

    pub fn save(&mut self, draws: &[Draw], path: &Path) -> Result<(), String> {
        // Small games get two pixels for each of theirs, so that details can be seen.
        let k = if self.width.max(self.height) <= 700.0 { 2.0 } else { 1.0 };
        let bad = || format!("a picture can't be {} by {}", self.width, self.height);
        let mut out = Pixmap::new((self.width * k) as u32, (self.height * k) as u32).ok_or_else(bad)?;
        out.fill(Color::from_rgba8(11, 13, 18, 255));
        let scale = Transform::from_scale(k, k);
        for d in draws {
            let [a, b, c, e, f, _] = d.numbers.map(|n| n as f32);
            let text = if d.text.is_null() { "".into() } else { String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(d.text, d.text_len as usize) }) };
            let color = paint(d.color);
            let mut fill = |path: Option<tiny_skia::Path>, t: Transform| {
                if let Some(p) = path {
                    out.fill_path(&p, &color, FillRule::Winding, t, None);
                }
            };
            match d.kind {
                0 => fill(Rect::from_xywh(0.0, 0.0, self.width, self.height).map(PathBuilder::from_rect), scale),
                // A width below 0 goes to the other side, as in a browser.
                1 => fill(Rect::from_ltrb(a.min(a + c), b.min(b + e), a.max(a + c), b.max(b + e)).map(PathBuilder::from_rect), scale),
                2 => fill(PathBuilder::from_circle(a, b, c), scale),
                3 => fill(slice(a, b, c, d.numbers[3], d.numbers[4]), scale),
                4 => {
                    let mut p = PathBuilder::new();
                    p.move_to(a, b);
                    // A line without a length still has round ends.
                    p.line_to(if (a, b) == (c, e) { c + 0.001 } else { c }, e);
                    let stroke = Stroke { width: f, line_cap: LineCap::Round, ..Stroke::default() };
                    if let Some(p) = p.finish().filter(|_| f > 0.0) {
                        out.stroke_path(&p, &color, &stroke, scale, None);
                    }
                }
                5 => fill(outlines(&text, c), scale.pre_translate(a, b)),
                _ => {
                    let t = scale.pre_translate(a, b).pre_concat(Transform::from_rotate(f.to_degrees())).pre_scale(c / 100.0, e / 100.0).pre_translate(-50.0, -50.0);
                    resvg::render(self.load(&text)?, t, &mut out.as_mut());
                }
            }
        }
        out.save_png(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}
