//! One texture with every glyph and icon drawn so far, made on demand at the exact pixel size.
//! After Androi's atlas (GPL-3.0); text that needs shaping (Arabic) is new here.
use crate::locale::Locale;
use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;

pub const SIZE: u32 = 2048;

/// The phone's own fonts for what Inter lacks: path and, for a collection, whether the language picks the face.
const FALLBACK: &[(&str, bool)] = &[
    ("/system/fonts/NotoNaskhArabicUI-Regular.ttf", false),
    ("/system/fonts/NotoNaskhArabic-Regular.ttf", false),
    ("/system/fonts/NotoSansCJK-Regular.ttc", true),
    ("/system/fonts/DroidSansFallback.ttf", false),
    // For pictures of the UI made on a computer.
    ("/usr/share/fonts/truetype/noto/NotoNaskhArabic-Regular.ttf", false),
    ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", false),
];

#[derive(Clone, Copy, Default)]
pub struct Glyph { pub uv: [f32; 4], pub w: f32, pub h: f32, ox: f32, oy: f32 }

#[derive(Clone, Copy)]
pub enum Weight { Medium, Bold, Black }

struct Face { bytes: &'static [u8], index: u32, font: FontRef<'static> }

impl Face {
    fn new(bytes: &'static [u8], index: u32) -> Option<Self> {
        Some(Face { bytes, index, font: FontRef::try_from_slice_and_index(bytes, index).ok()? })
    }
}

pub struct Atlas {
    pub data: Vec<u8>,
    pub dirty: bool,
    x: u32,
    y: u32,
    row: u32,
    /// Three weights of Inter, then the phone's fonts as they are needed.
    faces: Vec<Face>,
    tried: usize,
    locale: Locale,
    glyphs: HashMap<(usize, u16, u32), Glyph>,
    icons: HashMap<(&'static str, u32), Glyph>,
}

macro_rules! icons {
    ($($name:literal),*) => {
        fn icon_svg(name: &str) -> Option<&'static str> {
            match name { $($name => Some(include_str!(concat!("../assets/icons/", $name, ".svg"))),)* _ => None }
        }
    };
}
icons!("harmou", "cpu", "hard-drive", "memory-stick", "smartphone", "shield-check", "download", "file-up", "settings", "house", "info", "github", "x", "chevron-right", "chevron-left", "play", "languages", "trash-2", "terminal", "circle-check", "circle-x", "circle-alert", "layers", "folder-open", "monitor-smartphone", "refresh-cw", "scroll-text", "check");

fn needs_shaping(c: char) -> bool { matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}') }

impl Atlas {
    pub fn new() -> Self {
        let inter: [&'static [u8]; 3] = [include_bytes!("../assets/fonts/Inter-500.ttf"), include_bytes!("../assets/fonts/Inter-700.ttf"), include_bytes!("../assets/fonts/Inter-800.ttf")];
        Atlas {
            data: vec![0; (SIZE * SIZE) as usize],
            dirty: true,
            x: 1,
            y: 1,
            row: 0,
            faces: inter.into_iter().map(|b| Face::new(b, 0).expect("bundled font")).collect(),
            tried: 0,
            locale: Locale::English,
            glyphs: HashMap::new(),
            icons: HashMap::new(),
        }
    }

    /// Chinese characters have a form of their own in each language.
    pub fn set_locale(&mut self, locale: Locale) {
        if std::mem::replace(&mut self.locale, locale) == locale { return; }
        self.faces.truncate(3);
        self.tried = 0;
        self.glyphs.retain(|k, _| k.0 < 3);
    }

    fn pick(&mut self, weight: Weight, c: char) -> (usize, GlyphId) {
        let own = weight as usize;
        let id = self.faces[own].font.glyph_id(c);
        if id.0 != 0 || c.is_whitespace() || c.is_control() { return (own, id); }
        loop {
            if let Some(found) = self.faces.iter().enumerate().skip(3).map(|(i, f)| (i, f.font.glyph_id(c))).find(|f| f.1 .0 != 0) { return found; }
            let Some((path, collection)) = FALLBACK.get(self.tried) else { return (own, id) };
            self.tried += 1;
            let index = match self.locale { _ if !collection => 0, Locale::ChineseSimplified => 2, Locale::ChineseTraditional => 3, _ => 0 };
            // Fonts stay for as long as the app runs; a language change reads at most these few again.
            if let Some(face) = std::fs::read(path).ok().and_then(|b| Face::new(b.leak(), index)) { self.faces.push(face); }
        }
    }

    /// Shelves of glyphs; when the texture is full it starts over, and the next frame draws everything again.
    fn place(&mut self, w: u32, h: u32) -> (u32, u32) {
        if self.x + w + 1 > SIZE { self.x = 1; self.y += self.row + 1; self.row = 0; }
        if self.y + h + 1 > SIZE {
            self.glyphs.clear();
            self.icons.clear();
            self.data.fill(0);
            (self.x, self.y, self.row) = (1, 1, 0);
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row = self.row.max(h);
        self.dirty = true;
        at
    }

    fn uv(x: u32, y: u32, w: u32, h: u32) -> [f32; 4] { [x, y, x + w, y + h].map(|v| v as f32 / SIZE as f32) }

    /// `px` for another font, so that its em is as large as Inter's: ab_glyph measures from the highest to the lowest line.
    fn size(&self, face: usize, px: f32) -> f32 {
        let em = |f: &Face| f.font.height_unscaled() / f.font.units_per_em().unwrap_or(1000.0);
        px * em(&self.faces[face]) / em(&self.faces[0])
    }

    fn glyph(&mut self, face: usize, id: GlyphId, px: f32) -> Glyph {
        let px = self.size(face, px);
        let key = (face, id.0, (px * 4.0).round() as u32);
        if let Some(g) = self.glyphs.get(&key) { return *g; }
        let outline = self.faces[face].font.outline_glyph(id.with_scale(PxScale::from(px)));
        let g = match outline {
            None => Glyph::default(),
            Some(o) => {
                let b = o.px_bounds();
                let (w, h) = (b.width().ceil() as u32 + 1, b.height().ceil() as u32 + 1);
                let (ax, ay) = self.place(w, h);
                o.draw(|x, y, cover| if let Some(d) = self.data.get_mut(((ay + y) * SIZE + ax + x) as usize) { *d = (cover * 255.0).round() as u8; });
                Glyph { uv: Self::uv(ax, ay, w, h), w: w as f32, h: h as f32, ox: b.min.x, oy: b.min.y }
            }
        };
        self.glyphs.insert(key, g);
        g
    }

    /// Where each glyph of one line goes, as (face, glyph, x), and the line's width.
    fn line(&mut self, weight: Weight, px: f32, text: &str) -> (Vec<(usize, GlyphId, f32)>, f32) {
        let mut out = Vec::with_capacity(text.len());
        let mut pen = 0.0;
        if !text.chars().any(needs_shaping) {
            let mut last: Option<(usize, GlyphId)> = None;
            for c in text.chars() {
                let (face, id) = self.pick(weight, c);
                let font = self.faces[face].font.as_scaled(self.size(face, px));
                if let Some((f, before)) = last { if f == face { pen += font.kern(before, id); } }
                out.push((face, id, pen));
                pen += font.h_advance(id);
                last = Some((face, id));
            }
            return (out, pen);
        }
        let bidi = unicode_bidi::BidiInfo::new(text, None);
        for para in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(para, para.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                let mut parts: Vec<(usize, String)> = vec![];
                for c in text[run].chars() {
                    // A space stays in the font of the word before it.
                    let face = match parts.last() { Some(p) if c.is_whitespace() => p.0, _ => self.pick(weight, c).0 };
                    match parts.last_mut() { Some(p) if p.0 == face => p.1.push(c), _ => parts.push((face, c.into())) }
                }
                if rtl { parts.reverse(); }
                for (face, part) in parts {
                    let f = &self.faces[face];
                    let Some(shaper) = rustybuzz::Face::from_slice(f.bytes, f.index) else { continue };
                    let mut buffer = rustybuzz::UnicodeBuffer::new();
                    buffer.push_str(&part);
                    buffer.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
                    let shaped = rustybuzz::shape(&shaper, &[], buffer);
                    let scale = self.size(face, px) / f.font.height_unscaled();
                    for (info, at) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                        out.push((face, GlyphId(info.glyph_id as u16), pen + at.x_offset as f32 * scale));
                        pen += at.x_advance as f32 * scale;
                    }
                }
            }
        }
        (out, pen)
    }

    pub fn measure(&mut self, weight: Weight, px: f32, text: &str) -> f32 { self.line(weight, px, text).1 }

    /// Each glyph of a line whose top left is (x, y), as its rectangle and place in the texture.
    pub fn layout(&mut self, weight: Weight, px: f32, text: &str, x: f32, y: f32) -> Vec<([f32; 4], [f32; 4])> {
        let base = (y + self.faces[weight as usize].font.as_scaled(px).ascent()).round();
        let line = self.line(weight, px, text).0;
        line.into_iter()
            .map(|(face, id, at)| { let g = self.glyph(face, id, px); ([(x + at).round() + g.ox, base + g.oy, g.w, g.h], g.uv) })
            .filter(|(r, _)| r[2] > 0.0)
            .collect()
    }

    /// An icon as a mask, `px` pixels square.
    pub fn icon(&mut self, name: &'static str, px: f32) -> Glyph {
        let size = px.round().max(4.0) as u32;
        if let Some(g) = self.icons.get(&(name, size)) { return *g; }
        let tree = icon_svg(name).and_then(|svg| resvg::usvg::Tree::from_str(svg, &Default::default()).ok());
        let (Some(tree), Some(mut pix)) = (tree, resvg::tiny_skia::Pixmap::new(size, size)) else { return Glyph::default() };
        let scale = resvg::tiny_skia::Transform::from_scale(size as f32 / tree.size().width(), size as f32 / tree.size().height());
        resvg::render(&tree, scale, &mut pix.as_mut());
        let (ax, ay) = self.place(size, size);
        for (i, p) in pix.pixels().iter().enumerate() {
            let i = i as u32;
            self.data[((ay + i / size) * SIZE + ax + i % size) as usize] = p.alpha();
        }
        let g = Glyph { uv: Self::uv(ax, ay, size, size), w: size as f32, h: size as f32, ox: 0.0, oy: 0.0 };
        self.icons.insert((name, size), g);
        g
    }
}

impl Default for Atlas { fn default() -> Self { Self::new() } }
