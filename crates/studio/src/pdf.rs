//! **Pages of egui shapes as a PDF**, in lines and letters rather than pixels.
//!
//! What a page is drawn with here is what a window is: a painter's shapes. So
//! whatever can be drawn on the screen can be printed by drawing it once more
//! into a context nobody sees. Everything comes out black, whatever its colour
//! was: this is for paper, and for sheet music.
//!
//! Letters are kept as letters. Each font the text used becomes a Type 3 font,
//! which is a list of outlines, with what each of them says. So the file needs
//! no font on the machine that prints it, and its words can be searched and
//! copied. Hinting is lost by this, which matters on a screen and not on paper.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use egui::epaint::{PathShape, RectShape, TextShape};
use egui::{FontDefinitions, Pos2, Shape};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

/// A4, and what North America prints on, in points.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    #[default]
    A4,
    Letter,
}

impl Paper {
    pub const ALL: [Paper; 2] = [Paper::A4, Paper::Letter];

    pub fn size(self) -> egui::Vec2 {
        match self {
            Paper::A4 => egui::vec2(595.28, 841.89),
            Paper::Letter => egui::vec2(612.0, 792.0),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Paper::A4 => "A4",
            Paper::Letter => "US Letter",
        }
    }

    /// What is in the printers where a computer says it is: `en_US.UTF-8`.
    pub fn of(place: &str) -> Self {
        match ["_US", "_CA", "_MX"].iter().any(|c| place.contains(c)) {
            true => Paper::Letter,
            false => Paper::A4,
        }
    }
}

/// How many characters one Type 3 font can have.
const PER_FONT: usize = 256;

/// One of the program's fonts, and what has been used of it.
struct Face<'a> {
    font: FontRef<'a>,
    upem: f32,
    scale: f32,
    down: f32,
    used: Vec<(char, GlyphId)>,
    at: BTreeMap<char, usize>,
}

pub struct Pdf<'a> {
    paper: Paper,
    fonts: &'a FontDefinitions,
    faces: BTreeMap<&'a str, Face<'a>>,
    pages: Vec<String>,
}

impl<'a> Pdf<'a> {
    pub fn new(paper: Paper, fonts: &'a FontDefinitions) -> Self {
        Self {
            paper,
            fonts,
            faces: BTreeMap::new(),
            pages: Vec::new(),
        }
    }

    /// Add a page with these shapes on it, each of their units `scale` points.
    pub fn page(&mut self, shapes: impl IntoIterator<Item = Shape>, scale: f32) {
        let mut page = Page {
            out: String::from("0 g 0 G\n"),
            k: scale,
            tall: self.paper.size().y,
            width: -1.0,
        };
        for s in shapes {
            self.put(&mut page, &s);
        }
        self.pages.push(page.out);
    }

    fn put(&mut self, page: &mut Page, shape: &Shape) {
        match shape {
            Shape::Vec(all) => all.iter().for_each(|s| self.put(page, s)),
            Shape::LineSegment { points, stroke } => {
                page.pen(stroke.width);
                page.path(points, false);
                page.out.push_str("S\n");
            }
            Shape::Path(PathShape {
                points,
                closed,
                fill,
                stroke,
            }) => {
                let lined = stroke.width > 0.0;
                let filled = fill.a() > 0;
                if points.len() < 2 || !(lined || filled) {
                    return;
                }
                if lined {
                    page.pen(stroke.width);
                }
                page.path(points, *closed);
                page.out.push_str(match (filled, lined) {
                    (true, true) => "B\n",
                    (true, false) => "f\n",
                    _ => "S\n",
                });
            }
            Shape::CubicBezier(c) => {
                page.pen(c.stroke.width);
                let [a, b, d, e] = c.points.map(|p| page.at(p));
                let _ = writeln!(
                    page.out,
                    "{} {} m {} {} {} {} {} {} c S",
                    n(a.x), n(a.y), n(b.x), n(b.y), n(d.x), n(d.y), n(e.x), n(e.y),
                );
            }
            Shape::Rect(RectShape { rect, fill, .. }) if fill.a() > 0 => {
                let a = page.at(rect.left_bottom());
                let (w, h) = (rect.width() * page.k, rect.height() * page.k);
                let _ = writeln!(page.out, "{} {} {} {} re f", n(a.x), n(a.y), n(w), n(h));
            }
            // Four curves, each a quarter of it as near as the eye can tell.
            Shape::Circle(c) if c.fill.a() > 0 => {
                let (r, b) = (c.radius, c.radius * 0.5523);
                let to = |x: f32, y: f32| page.at(c.center + egui::vec2(x, y));
                let from = to(r, 0.0);
                let mut out = format!("{} {} m", n(from.x), n(from.y));
                for [a, d, e] in [
                    [(r, b), (b, r), (0.0, r)],
                    [(-b, r), (-r, b), (-r, 0.0)],
                    [(-r, -b), (-b, -r), (0.0, -r)],
                    [(b, -r), (r, -b), (r, 0.0)],
                ] {
                    for (x, y) in [a, d, e] {
                        let p = to(x, y);
                        let _ = write!(out, " {} {}", n(p.x), n(p.y));
                    }
                    out.push_str(" c");
                }
                let _ = writeln!(page.out, "{out} f");
            }
            Shape::Text(t) => self.text(page, t),
            // Nothing that is printed is drawn with the rest.
            _ => {}
        }
    }

    fn text(&mut self, page: &mut Page, t: &TextShape) {
        let Some(font) = t.galley.job.sections.first().map(|s| &s.format.font_id) else {
            return;
        };
        for row in &t.galley.rows {
            page.out.push_str("BT\n");
            let mut now = None;
            // Where the letter before ended by its own width.
            let mut free = 0.0;
            for g in &row.glyphs {
                // Two letters drawn as one: the second is said to have no width,
                // and stands after the first as if they were not.
                let joined = g.advance_width == 0.0 && g.uv_rect.is_nothing();
                let x = if joined { free } else { g.pos.x };
                let Some((name, i)) = self.letter(g.chr, &font.family) else {
                    continue;
                };
                let face = &self.faces[name];
                let wide = face.advance(face.used[i].1) / face.upem;
                free = x + wide * font.size * face.scale;
                let size = font.size * face.scale * page.k;
                let which = (name, i / PER_FONT, size.to_bits());
                if now != Some(which) {
                    now = Some(which);
                    let _ = writeln!(page.out, "/{} {} Tf", resource(name, i / PER_FONT), n(size));
                }
                let down = font.size * face.scale * face.down;
                let p = page.at(t.pos + row.pos.to_vec2() + egui::vec2(x, g.pos.y + down));
                let _ = writeln!(page.out, "1 0 0 1 {} {} Tm <{:02x}> Tj", n(p.x), n(p.y), i % PER_FONT);
            }
            page.out.push_str("ET\n");
        }
    }

    /// The font that has a character, and its place among those used of it.
    fn letter(&mut self, c: char, family: &egui::FontFamily) -> Option<(&'a str, usize)> {
        for name in self.fonts.families.get(family)? {
            if !self.faces.contains_key(name.as_str()) {
                let data = self.fonts.font_data.get(name)?;
                let Ok(font) = FontRef::from_index(&data.font, data.index) else {
                    continue;
                };
                let whole = font.metrics(Size::unscaled(), LocationRef::default());
                let face = Face {
                    upem: f32::from(whole.units_per_em.max(1)),
                    font,
                    scale: data.tweak.scale,
                    down: data.tweak.y_offset_factor,
                    used: Vec::new(),
                    at: BTreeMap::new(),
                };
                self.faces.insert(name, face);
            }
            let face = self.faces.get_mut(name.as_str())?;
            if let Some(i) = face.at.get(&c) {
                return Some((name, *i));
            }
            if let Some(id) = face.font.charmap().map(c) {
                let i = face.used.len();
                face.used.push((c, id));
                face.at.insert(c, i);
                return Some((name, i));
            }
        }
        None
    }

    /// The whole file.
    pub fn finish(self, title: &str) -> Vec<u8> {
        let mut file = File::default();
        let (catalog, tree, info) = (file.reserve(), file.reserve(), file.reserve());
        let mut fonts = String::new();
        for (name, face) in &self.faces {
            for (n, used) in face.used.chunks(PER_FONT).enumerate() {
                let id = face.write(used, &mut file);
                let _ = write!(fonts, "/{} {id} 0 R ", resource(name, n));
            }
        }
        let fonts = file.add(format!("<< {fonts}>>"));
        let size = self.paper.size();
        let mut kids = String::new();
        for page in &self.pages {
            let what = file.stream(page.as_bytes());
            let id = file.add(format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 {} {}] \
                 /Resources << /Font {fonts} 0 R >> /Contents {what} 0 R >>",
                n(size.x),
                n(size.y),
            ));
            let _ = write!(kids, "{id} 0 R ");
        }
        file.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
        let count = self.pages.len();
        file.set(tree, format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>"));
        let title = utf16(title, "feff");
        file.set(info, format!("<< /Title <{title}> /Producer (Applause) >>"));
        file.finish(catalog, info)
    }
}

impl Face<'_> {
    fn advance(&self, id: GlyphId) -> f32 {
        let all = (self.font).glyph_metrics(Size::unscaled(), LocationRef::default());
        all.advance_width(id).unwrap_or(0.0)
    }

    /// Up to 256 of its characters as a font of the file's.
    fn write(&self, used: &[(char, GlyphId)], file: &mut File) -> usize {
        let outlines = self.font.outline_glyphs();
        let (mut procs, mut names, mut widths, mut says) =
            (String::new(), String::new(), String::new(), String::new());
        for (i, (c, id)) in used.iter().enumerate() {
            let mut pen = Outline::default();
            if let Some(g) = outlines.get(*id) {
                let how = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
                // What cannot be drawn is a blank, as on the screen.
                let _ = g.draw(how, &mut pen);
            }
            let wide = n(self.advance(*id));
            let [a, b, d, e] = pen.within.unwrap_or_default();
            let what = format!(
                "{wide} 0 {} {} {} {} d1\n{}f",
                n(a), n(b), n(d), n(e), pen.out
            );
            let id = file.stream(what.as_bytes());
            let _ = write!(procs, "/c{i} {id} 0 R ");
            let _ = write!(names, "/c{i} ");
            let _ = write!(widths, "{wide} ");
            let _ = writeln!(says, "<{i:02x}> <{}>", utf16(&c.to_string(), ""));
        }
        // No more than a hundred to a block, which is the format's own rule.
        let says: Vec<&str> = says.lines().collect();
        let says: String = (says.chunks(100))
            .map(|l| format!("{} beginbfchar\n{}\nendbfchar\n", l.len(), l.join("\n")))
            .collect();
        let says = format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
             /CMapName /Said def /CMapType 2 def\n\
             1 begincodespacerange <00> <ff> endcodespacerange\n{says}\
             endcmap CMapName currentdict /CMap defineresource pop end end"
        );
        let says = file.stream(says.as_bytes());
        // Small steps: a thousandth is not enough places for a fine font.
        let em = format!("{:.8}", 1.0 / self.upem);
        file.add(format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 0 0] /FontMatrix [{em} 0 0 {em} 0 0] \
             /CharProcs << {procs}>> /Encoding << /Type /Encoding /Differences [0 {names}] >> \
             /FirstChar 0 /LastChar {} /Widths [{widths}] /Resources << >> /ToUnicode {says} 0 R >>",
            used.len() - 1,
        ))
    }
}

/// What a font is called on the pages, by its name in the program.
fn resource(name: &str, n: usize) -> String {
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("{name}.{n}")
}

/// A page being written.
struct Page {
    out: String,
    k: f32,
    tall: f32,
    width: f32,
}

impl Page {
    /// From the top left, down, to from the bottom left, up.
    fn at(&self, p: Pos2) -> Pos2 {
        egui::pos2(p.x * self.k, self.tall - p.y * self.k)
    }

    fn pen(&mut self, w: f32) {
        if self.width != w {
            self.width = w;
            let _ = writeln!(self.out, "{} w", n(w * self.k));
        }
    }

    fn path(&mut self, points: &[Pos2], closed: bool) {
        for (i, p) in points.iter().enumerate() {
            let p = self.at(*p);
            let how = if i == 0 { "m" } else { "l" };
            let _ = write!(self.out, "{} {} {how} ", n(p.x), n(p.y));
        }
        if closed {
            self.out.push_str("h ");
        }
    }
}

/// A number with no more places than a printer can use.
fn n(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0" } else { s }.to_string()
}

fn utf16(s: &str, first: &str) -> String {
    (s.encode_utf16()).fold(first.to_string(), |mut out, u| {
        let _ = write!(out, "{u:04x}");
        out
    })
}

/// One letter's outline.
#[derive(Default)]
struct Outline {
    out: String,
    last: (f32, f32),
    within: Option<[f32; 4]>,
}

impl Outline {
    fn add<const N: usize>(&mut self, points: [(f32, f32); N], how: &str) {
        for (x, y) in points {
            let _ = write!(self.out, "{} {} ", n(x), n(y));
            let r = self.within.get_or_insert([x, y, x, y]);
            *r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
            self.last = (x, y);
        }
        self.out.push_str(how);
        self.out.push('\n');
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add([(x, y)], "m");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add([(x, y)], "l");
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        // A PDF has cubic curves only, and every quadratic one is one of those.
        let (a, b) = self.last;
        let near = |from: f32, c: f32| from + (c - from) * 2.0 / 3.0;
        let first = (near(a, cx), near(b, cy));
        let second = (near(x, cx), near(y, cy));
        self.add([first, second, (x, y)], "c");
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.add([(ax, ay), (bx, by), (x, y)], "c");
    }

    fn close(&mut self) {
        self.out.push_str("h\n");
    }
}

/// The numbered objects a PDF is made of.
#[derive(Default)]
struct File {
    objects: Vec<Vec<u8>>,
}

impl File {
    /// A number for something written later.
    fn reserve(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn set(&mut self, id: usize, what: impl Into<Vec<u8>>) {
        self.objects[id - 1] = what.into();
    }

    fn add(&mut self, what: impl Into<Vec<u8>>) -> usize {
        let id = self.reserve();
        self.set(id, what);
        id
    }

    fn stream(&mut self, what: &[u8]) -> usize {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(what, 6);
        let mut out =
            format!("<< /Filter /FlateDecode /Length {} >>\nstream\n", packed.len())
                .into_bytes();
        out.extend(packed);
        out.extend(b"\nendstream");
        self.add(out)
    }

    fn finish(self, catalog: usize, info: usize) -> Vec<u8> {
        // The second line says that it is not only text.
        let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut places = Vec::new();
        for (i, what) in self.objects.iter().enumerate() {
            places.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(what);
            out.extend(b"\nendobj\n");
        }
        let (start, count) = (out.len(), places.len() + 1);
        out.extend(format!("xref\n0 {count}\n0000000000 65535 f \n").bytes());
        for p in places {
            out.extend(format!("{p:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {count} /Root {catalog} 0 R /Info {info} 0 R >>\n\
                 startxref\n{start}\n%%EOF\n"
            )
            .bytes(),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dots of a repeat sign were left out once.
    #[test]
    fn a_dot_is_a_filled_ring_of_four_curves() {
        let fonts = FontDefinitions::empty();
        let mut pdf = Pdf::new(Paper::A4, &fonts);
        let dot = Shape::circle_filled(egui::pos2(10.0, 41.89), 2.0, egui::Color32::BLACK);
        pdf.page([dot], 1.0);
        let page = &pdf.pages[0];
        assert!(page.contains("12 800 m"), "{page}");
        assert_eq!(page.matches(" c").count(), 4);
        assert!(page.ends_with(" 12 800 c f\n"), "{page}");
    }
}
