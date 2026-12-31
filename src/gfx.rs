//! Drawing into a plain pixel buffer. All positions are logical pixels; the canvas scales them.
//! Text comes from DirectWrite (shaping and font fallback) and is cached as coverage masks.
use std::{cell::RefCell, collections::HashMap, ffi::c_void, rc::Rc};
use windows::{core::*, Win32::{Foundation::*, Graphics::DirectWrite::*}};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    pub fn r(&self) -> f32 { self.x + self.w }
    pub fn b(&self) -> f32 { self.y + self.h }
    pub fn inset(&self, d: f32) -> Rect { rect(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0)) }
    pub fn meets(&self, o: &Rect) -> bool { self.x < o.r() && o.x < self.r() && self.y < o.b() && o.y < self.b() }
    pub fn clip(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.r().min(o.r()) - x).max(0.0), (self.b().min(o.b()) - y).max(0.0))
    }
}

/// 0xAARRGGBB, not premultiplied.
pub type Color = u32;
pub const fn alpha(c: Color, a: u32) -> Color { c & 0xffffff | a << 24 }
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let f = |s: u32| { let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32); ((x + (y - x) * t).round() as u32) << s };
    0xff000000 | f(16) | f(8) | f(0)
}
/// Perceived brightness, 0 to 255.
pub fn luma(c: Color) -> u32 { ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8 }

#[inline(always)]
fn blend(d: &mut u32, c: u32, a: u32) {
    if a >= 255 { *d = c | 0xff000000; return }
    let (a, i) = (a + (a >> 7), 256 - (a + (a >> 7)));
    let rb = ((*d & 0xff00ff) * i + (c & 0xff00ff) * a) >> 8 & 0xff00ff;
    let g = ((*d & 0xff00) * i + (c & 0xff00) * a) >> 8 & 0xff00;
    *d = 0xff000000 | rb | g;
}

pub struct Image { pub w: i32, pub h: i32, pub px: Vec<u32> }
pub struct Mask { pub w: i32, pub h: i32, /// Advance width and line height in physical pixels.
    pub width: f32, pub ox: i32, pub oy: i32, pub a: Vec<u8> }

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font { Text, Semi, Icon }
type Key = (Box<str>, u32, Font, u32);

pub struct Canvas { pub w: i32, pub h: i32, pub px: Vec<u32>, pub scale: f32, clip: (i32, i32, i32, i32), fonts: Rc<Fonts> }

impl Canvas {
    pub fn new(fonts: Rc<Fonts>) -> Self { Canvas { w: 0, h: 0, px: Vec::new(), scale: 1.0, clip: (0, 0, 0, 0), fonts } }
    pub fn resize(&mut self, w: i32, h: i32, scale: f32) {
        if (w, h) != (self.w, self.h) {
            self.px = vec![0; (w * h) as usize];
            (self.w, self.h) = (w, h);
        }
        if self.scale != scale { self.fonts.forget() }
        self.scale = scale;
        self.clip = (0, 0, w, h);
    }
    pub fn size(&self) -> (f32, f32) { (self.w as f32 / self.scale, self.h as f32 / self.scale) }
    fn to_px(&self, r: Rect) -> (i32, i32, i32, i32) {
        // Far outside is far enough; larger numbers would overflow later on.
        let s = |v: f32| (v * self.scale).round().clamp(-1e6, 1e6) as i32;
        (s(r.x), s(r.y), s(r.r()), s(r.b()))
    }
    pub fn clip(&mut self, r: Option<Rect>) {
        let c = r.map(|r| self.to_px(r)).unwrap_or((0, 0, self.w, self.h));
        let (x, y) = (c.0.clamp(0, self.w), c.1.clamp(0, self.h));
        self.clip = (x, y, c.2.clamp(x, self.w), c.3.clamp(y, self.h));
    }
    pub fn fill(&mut self, r: Rect, c: Color) {
        let (x0, y0, x1, y1) = self.to_px(r);
        let k = self.clip;
        let (x0, y0, x1, y1) = (x0.max(k.0), y0.max(k.1), x1.min(k.2), y1.min(k.3));
        if x0 >= x1 { return }
        let a = c >> 24;
        for y in y0..y1 {
            let row = &mut self.px[(y * self.w + x0) as usize..(y * self.w + x1) as usize];
            if a == 255 { row.fill(c) } else { for p in row { blend(p, c, a) } }
        }
    }
    /// Rounded rectangle; `radii` go clockwise from the top left.
    pub fn round4(&mut self, r: Rect, radii: [f32; 4], c: Color) {
        let (x0, y0, x1, y1) = self.to_px(r);
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 || c >> 24 == 0 { return }
        let rr = radii.map(|v| (v * self.scale).min(w as f32 / 2.0).min(h as f32 / 2.0));
        let k = self.clip;
        let a = c >> 24;
        for y in y0.max(k.1)..y1.min(k.3) {
            let fy = (y - y0) as f32 + 0.5;
            // Corner that applies on the left and right end of this row.
            let left = if fy < rr[0] { (rr[0], rr[0] - fy) } else if h as f32 - fy < rr[3] { (rr[3], rr[3] - (h as f32 - fy)) } else { (0.0, 0.0) };
            let right = if fy < rr[1] { (rr[1], rr[1] - fy) } else if h as f32 - fy < rr[2] { (rr[2], rr[2] - (h as f32 - fy)) } else { (0.0, 0.0) };
            let (l, e) = (x0 + left.0.ceil() as i32, x1 - right.0.ceil() as i32);
            let line = (y * self.w) as usize;
            for x in x0.max(k.0)..l.min(k.2) {
                let dx = left.0 - ((x - x0) as f32 + 0.5);
                let cov = (left.0 + 0.5 - (dx * dx + left.1 * left.1).sqrt()).clamp(0.0, 1.0);
                blend(&mut self.px[line + x as usize], c, (a as f32 * cov) as u32);
            }
            for x in e.max(k.0)..x1.min(k.2) {
                let dx = right.0 - ((x1 - x) as f32 - 0.5);
                let cov = (right.0 + 0.5 - (dx * dx + right.1 * right.1).sqrt()).clamp(0.0, 1.0);
                blend(&mut self.px[line + x as usize], c, (a as f32 * cov) as u32);
            }
            let (l, e) = (l.max(k.0), e.min(k.2));
            if l < e {
                let row = &mut self.px[line + l as usize..line + e as usize];
                if a == 255 { row.fill(c) } else { for p in row { blend(p, c, a) } }
            }
        }
    }
    pub fn round(&mut self, r: Rect, rad: f32, c: Color) { self.round4(r, [rad; 4], c) }
    /// Rounded outline, drawn inside the rectangle.
    pub fn ring(&mut self, r: Rect, rad: f32, t: f32, c: Color) {
        let (x0, y0, x1, y1) = self.to_px(r);
        let (hw, hh) = ((x1 - x0) as f32 / 2.0, (y1 - y0) as f32 / 2.0);
        if hw <= 0.0 || hh <= 0.0 { return }
        let (cx, cy) = (x0 as f32 + hw, y0 as f32 + hh);
        let (rad, t) = ((rad * self.scale).min(hw).min(hh), (t * self.scale).max(1.0).round());
        let k = self.clip;
        let edge = rad.max(t).ceil() as i32 + 1;
        for y in y0.max(k.1)..y1.min(k.3) {
            let inner = y >= y0 + edge && y < y1 - edge;
            let mut x = x0.max(k.0);
            while x < x1.min(k.2) {
                if inner && x >= x0 + edge && x < x1 - edge { x = x1 - edge; continue }
                let (px, py) = ((x as f32 + 0.5 - cx).abs() - hw + rad, (y as f32 + 0.5 - cy).abs() - hh + rad);
                let d = (px.max(0.0).powi(2) + py.max(0.0).powi(2)).sqrt() + px.max(py).min(0.0) - rad;
                let cov = (0.5 - d).clamp(0.0, 1.0) * (d + t + 0.5).clamp(0.0, 1.0);
                if cov > 0.0 { blend(&mut self.px[(y * self.w + x) as usize], c, ((c >> 24) as f32 * cov) as u32) }
                x += 1;
            }
        }
    }
    /// Soft shadow around a floating panel. Draw it before the panel.
    pub fn shadow(&mut self, r: Rect, rad: f32, size: f32, strength: u32) {
        let steps = (size / 2.0) as i32;
        for i in 0..steps {
            let g = size - i as f32 * 2.0;
            self.round(rect(r.x - g, r.y - g + size * 0.35, r.w + 2.0 * g, r.h + 2.0 * g), rad + g, alpha(0, strength / steps as u32 + 1));
        }
    }
    fn stamp(&mut self, m: &Mask, x: i32, y: i32, c: Color) {
        let k = self.clip;
        let (x, y) = (x + m.ox, y + m.oy);
        let a = c >> 24;
        let (from, to) = ((k.0 - x).max(0), (k.2 - x).min(m.w));
        if from >= to { return }
        for j in (k.1 - y).max(0)..(k.3 - y).min(m.h) {
            let src = &m.a[(j * m.w + from) as usize..(j * m.w + to) as usize];
            let o = ((y + j) * self.w + x + from) as usize;
            for (p, &v) in self.px[o..o + src.len()].iter_mut().zip(src) {
                if v != 0 { blend(p, c, v as u32 * a / 255) }
            }
        }
    }
    pub fn measure(&self, s: &str, size: f32, f: Font) -> f32 { if s.is_empty() { 0.0 } else { self.fonts.mask(s, size * self.scale, f, 0).width / self.scale } }
    /// Draws one line inside `r`, vertically centred, cut with an ellipsis. Returns its width.
    pub fn text(&mut self, s: &str, r: Rect, size: f32, f: Font, c: Color) -> f32 { self.text_at(s, r, size, f, c, 0.0) }
    /// `align`: 0 left, 0.5 centre, 1 right.
    pub fn text_at(&mut self, s: &str, r: Rect, size: f32, f: Font, c: Color, align: f32) -> f32 {
        let max = (r.w * self.scale).floor();
        if s.is_empty() || max < 1.0 { return 0.0 }
        let mut m = self.fonts.mask(s, size * self.scale, f, 0);
        if m.width > max { m = self.fonts.mask(s, size * self.scale, f, max as u32) }
        let (x0, y0, _, y1) = self.to_px(r);
        let x = x0 + ((max - m.width).max(0.0) * align).round() as i32;
        // Small sizes next to each other stand on one baseline, that of size 14.
        let like = if f != Font::Icon && (12.0..15.0).contains(&size) { 14.0 } else { size };
        let ((h, up), (_, own)) = (self.fonts.line(like * self.scale, f), self.fonts.line(size * self.scale, f));
        let y = y0 + ((y1 - y0) as f32 / 2.0 - h / 2.0 + up).round() as i32 - own.round() as i32;
        self.stamp(&m, x, y, c);
        m.width / self.scale
    }
    /// One glyph of the Windows icon font, centred in `r`.
    pub fn icon(&mut self, ch: char, r: Rect, size: f32, c: Color) {
        let mut b = [0; 4];
        self.text_at(ch.encode_utf8(&mut b), r, size, Font::Icon, c, 0.5);
    }
    /// Draws a premultiplied picture scaled to fit inside `r`.
    pub fn image(&mut self, im: &Image, r: Rect) {
        let (x0, y0, x1, y1) = self.to_px(r);
        let f = ((x1 - x0) as f32 / im.w as f32).min((y1 - y0) as f32 / im.h as f32).min(1.0);
        let (w, h) = (((im.w as f32 * f).round() as i32).max(1), ((im.h as f32 * f).round() as i32).max(1));
        let (x, y) = (x0 + (x1 - x0 - w) / 2, y0 + (y1 - y0 - h) / 2);
        let k = self.clip;
        for j in (k.1 - y).max(0)..(k.3 - y).min(h) {
            let (a, b) = (j * im.h / h, (((j + 1) * im.h + h - 1) / h).min(im.h));
            for i in (k.0 - x).max(0)..(k.2 - x).min(w) {
                let (c, d) = (i * im.w / w, (((i + 1) * im.w + w - 1) / w).min(im.w));
                let (mut s, mut n) = ([0u32; 4], 0);
                for v in a..b { for u in c..d {
                    let p = im.px[(v * im.w + u) as usize];
                    for (q, t) in s.iter_mut().enumerate() { *t += p >> (q * 8) & 255 }
                    n += 1;
                } }
                let s = s.map(|v| v / n.max(1));
                let t = &mut self.px[((y + j) * self.w + x + i) as usize];
                let i = 255 - s[3].min(255);
                let f = |q: usize| (s[q] + (*t >> (q * 8) & 255) * i / 255).min(255) << (q * 8);
                *t = 0xff000000 | f(0) | f(1) | f(2);
            }
        }
    }
    pub fn forget(&self) { self.fonts.forget() }
}

pub struct Fonts {
    dw: IDWriteFactory2,
    formats: RefCell<HashMap<(u32, Font), (IDWriteTextFormat, f32, f32)>>,
    cache: RefCell<(HashMap<Key, Rc<Mask>>, usize)>,
    ellipsis: RefCell<HashMap<(u32, Font), IDWriteInlineObject>>,
    icon_face: HSTRING, text_face: HSTRING,
}
impl Fonts {
    pub fn new() -> Result<Rc<Self>> {
        unsafe {
            let dw: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let mut set = None;
            dw.GetSystemFontCollection(&mut set, false)?;
            let set = set.ok_or(E_FAIL)?;
            let pick = |names: &[&str]| names.iter().find(|n| {
                let (mut i, mut ok) = (0, BOOL(0));
                set.FindFamilyName(&HSTRING::from(**n), &mut i, &mut ok).is_ok() && ok.as_bool()
            }).map(|n| HSTRING::from(*n)).unwrap_or_else(|| HSTRING::from("Segoe UI"));
            Ok(Rc::new(Fonts {
                icon_face: pick(&["Segoe Fluent Icons", "Segoe MDL2 Assets"]),
                text_face: pick(&["Segoe UI Variable Text", "Segoe UI"]),
                dw, formats: Default::default(), cache: Default::default(), ellipsis: Default::default(),
            }))
        }
    }
    pub fn forget(&self) { *self.cache.borrow_mut() = Default::default(); }
    fn format(&self, px: f32, f: Font) -> (IDWriteTextFormat, f32, f32) {
        let key = (px.to_bits(), f);
        if let Some(v) = self.formats.borrow().get(&key) { return v.clone() }
        let v = unsafe {
            let (face, weight) = match f { Font::Text => (&self.text_face, 400), Font::Semi => (&self.text_face, 600), Font::Icon => (&self.icon_face, 400) };
            let t = self.dw.CreateTextFormat(face, None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, px, w!("en-us")).expect("text format");
            let _ = t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let l = self.dw.CreateTextLayout(&[b'x' as u16], &t, 9999.0, 9999.0).expect("text layout");
            let (mut m, mut n) = ([DWRITE_LINE_METRICS::default()], 0);
            let _ = l.GetLineMetrics(Some(&mut m), &mut n);
            // Fixed lines: a fallback font must not move the baseline.
            let _ = t.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, m[0].height, m[0].baseline);
            (t, m[0].height, m[0].baseline)
        };
        self.formats.borrow_mut().insert(key, v.clone());
        v
    }
    pub fn line(&self, px: f32, f: Font) -> (f32, f32) { let v = self.format(px, f); (v.1, v.2) }
    fn mask(&self, s: &str, px: f32, f: Font, max: u32) -> Rc<Mask> {
        let key: Key = (s.into(), px.to_bits(), f, max);
        if let Some(m) = self.cache.borrow().0.get(&key) { return m.clone() }
        let m = Rc::new(self.raster(s, px, f, max).unwrap_or(Mask { w: 0, h: 0, width: 0.0, ox: 0, oy: 0, a: Vec::new() }));
        let mut c = self.cache.borrow_mut();
        if c.1 > 1_500_000 { *c = Default::default() }
        c.1 += m.a.len() + s.len() + 96;
        c.0.insert(key, m.clone());
        m
    }
    fn raster(&self, s: &str, px: f32, f: Font, max: u32) -> Result<Mask> {
        unsafe {
            let (t, ..) = self.format(px, f);
            // Names on Windows are at most 255 units long; anything longer is cut anyway.
            let u: Vec<u16> = s.encode_utf16().take(600).map(|c| if c < 32 { 32 } else { c }).collect();
            let l = self.dw.CreateTextLayout(&u, &t, if max == 0 { 1e6 } else { max as f32 }, 1000.0)?;
            if max > 0 {
                let key = (px.to_bits(), f);
                let known = self.ellipsis.borrow().get(&key).cloned();
                let sign = match known { Some(s) => s, None => { let s = self.dw.CreateEllipsisTrimmingSign(&t)?; self.ellipsis.borrow_mut().insert(key, s.clone()); s } };
                l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign)?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            let sink = Sink::default();
            let parts = sink.parts.clone();
            let r: IDWriteTextRenderer = Sink { dw: Some(self.dw.clone()), parts: sink.parts }.into();
            l.Draw(None, &r, 0.0, 0.0)?;
            let parts = parts.borrow();
            let (mut b, mut any) = (RECT { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN }, false);
            for (p, _) in parts.iter() { any = true; b = RECT { left: b.left.min(p.left), top: b.top.min(p.top), right: b.right.max(p.right), bottom: b.bottom.max(p.bottom) } }
            if !any { return Ok(Mask { w: 0, h: 0, width: m.widthIncludingTrailingWhitespace, ox: 0, oy: 0, a: Vec::new() }) }
            let (w, h) = (b.right - b.left, b.bottom - b.top);
            let mut a = vec![0u8; (w * h) as usize];
            for (p, v) in parts.iter() {
                let pw = (p.right - p.left) as usize;
                for (j, row) in v.chunks_exact(pw).enumerate() {
                    let o = (p.top - b.top) as usize * w as usize + j * w as usize + (p.left - b.left) as usize;
                    for (d, &s) in a[o..o + pw].iter_mut().zip(row) { *d = (*d).max(s) }
                }
            }
            Ok(Mask { w, h, width: m.widthIncludingTrailingWhitespace.min(if max == 0 { f32::MAX } else { max as f32 }), ox: b.left, oy: b.top, a })
        }
    }
}

type Parts = Rc<RefCell<Vec<(RECT, Vec<u8>)>>>;
/// Collects the coverage of every glyph run of a layout.
#[implement(IDWriteTextRenderer)]
#[derive(Default)]
struct Sink { dw: Option<IDWriteFactory2>, parts: Parts }
impl IDWritePixelSnapping_Impl for Sink_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> { Ok(BOOL(0)) }
    fn GetCurrentTransform(&self, _: *const c_void, t: *mut DWRITE_MATRIX) -> Result<()> { unsafe { *t = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } } Ok(()) }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> { Ok(1.0) }
}
impl IDWriteTextRenderer_Impl for Sink_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        unsafe {
            let Some(dw) = &self.dw else { return Ok(()) };
            let a = dw.CreateGlyphRunAnalysis(run, None, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL, DWRITE_GRID_FIT_MODE_DISABLED, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, x, y)?;
            let b = a.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let n = (b.right - b.left).max(0) * (b.bottom - b.top).max(0);
            if n > 0 {
                let mut v = vec![0u8; n as usize];
                a.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &b, &mut v)?;
                self.parts.borrow_mut().push((b, v));
            }
            Ok(())
        }
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
    fn DrawInlineObject(&self, ctx: *const c_void, x: f32, y: f32, o: Ref<IDWriteInlineObject>, side: BOOL, rtl: BOOL, _: Ref<IUnknown>) -> Result<()> {
        unsafe { let me: IDWriteTextRenderer = self.to_interface(); o.ok()?.Draw(Some(ctx), &me, x, y, side.as_bool(), rtl.as_bool(), None) }
    }
}
