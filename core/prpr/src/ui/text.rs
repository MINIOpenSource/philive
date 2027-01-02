use super::Ui;
use crate::{
    core::{Matrix, Point, Vector},
    ext::get_viewport,
};
use glyph_brush::{
    ab_glyph::{Font, FontArc, ScaleFont},
    BrushAction, BrushError, FontId, GlyphBrush, GlyphBrushBuilder, GlyphCruncher, HorizontalAlign, Layout, Section, SectionGlyph, Text,
};
use macroquad::{
    miniquad::{Texture, TextureParams},
    prelude::*,
};
use once_cell::sync::Lazy;
use std::{borrow::Cow, cell::RefCell, thread::LocalKey};
use tracing::debug;

#[must_use = "DrawText does nothing until you 'draw' it"]
pub struct DrawText<'a, 's, 'ui> {
    pub ui: &'ui mut Ui<'a>,
    text: Option<Cow<'s, str>>,
    size: f32,
    pos: (f32, f32),
    anchor: (f32, f32),
    color: Color,
    max_width: Option<f32>,
    baseline: bool,
    multiline: bool,
    tnum: bool,
    scale: Matrix,
    h_align: HorizontalAlign,
}

impl<'a, 's, 'ui> DrawText<'a, 's, 'ui> {
    pub(crate) fn new(ui: &'ui mut Ui<'a>, text: Cow<'s, str>) -> Self {
        Self {
            ui,
            text: Some(text),
            size: 1.,
            pos: (0., 0.),
            anchor: (0., 0.),
            color: WHITE,
            max_width: None,
            baseline: true,
            multiline: false,
            tnum: false,
            scale: Matrix::identity(),
            h_align: HorizontalAlign::Left,
        }
    }

    pub fn h_center(mut self) -> Self {
        self.h_align = HorizontalAlign::Center;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn pos(mut self, x: f32, y: f32) -> Self {
        self.pos = (x, y);
        self
    }

    pub fn anchor(mut self, x: f32, y: f32) -> Self {
        self.anchor = (x, y);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    pub fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }

    pub fn no_baseline(mut self) -> Self {
        self.baseline = false;
        self
    }

    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    /// Enable tabular numerals (`tnum`): ASCII digits `'0'..='9'` share the same advance width
    /// (max digit advance of the active font) and are centered within each cell without changing font.
    pub fn tnum(mut self) -> Self {
        self.tnum = true;
        self
    }

    pub fn scale(mut self, scale: Matrix) -> Self {
        self.scale = scale;
        self
    }

    fn get_scale(&self, w: i32) -> f32 {
        0.04 * self.size * w as f32
    }

    fn bounds(&self, (x, y, w, h): (f32, f32, f32, f32)) -> Rect {
        let vp = get_viewport();
        let s = 2. / vp.2 as f32;
        let mut rect = Rect::new(self.pos.0 - x * s, self.pos.1 - y * s, w * s, h * s);
        rect.x -= rect.w * self.anchor.0;
        rect.y -= rect.h * self.anchor.1;
        rect
    }

    fn build_font_runs<'c>(text: &'c str, scale: f32, color: Color, fonts: &[FontArc]) -> Vec<Text<'c>> {
        if text.is_empty() {
            return Vec::new();
        }
        if fonts.len() <= 1 {
            return vec![Text::new(text).with_scale(scale).with_color(color)];
        }
        let mut runs = Vec::new();
        let mut last = 0usize;
        let mut cur_fid: Option<usize> = None;
        for (i, c) in text.char_indices() {
            let fid = if c == '\n' {
                cur_fid.unwrap_or(0)
            } else if c == ' ' || c == '\t' {
                let preferred = cur_fid.unwrap_or(0);
                if fonts[preferred].glyph_id(c).0 != 0 {
                    preferred
                } else if fonts[0].glyph_id(c).0 != 0 {
                    0
                } else if fonts[1].glyph_id(c).0 != 0 {
                    1
                } else {
                    0
                }
            } else if crate::companion_ui::is_cjk_char(c) && fonts[1].glyph_id(c).0 != 0 {
                1
            } else if fonts[0].glyph_id(c).0 != 0 {
                0
            } else if fonts[1].glyph_id(c).0 != 0 {
                1
            } else {
                0
            };
            match cur_fid {
                None => cur_fid = Some(fid),
                Some(prev) if prev != fid => {
                    if last < i {
                        runs.push(
                            Text::new(&text[last..i])
                                .with_scale(scale)
                                .with_color(color)
                                .with_font_id(FontId(prev)),
                        );
                    }
                    last = i;
                    cur_fid = Some(fid);
                }
                _ => {}
            }
        }
        if last < text.len() {
            runs.push(
                Text::new(&text[last..])
                    .with_scale(scale)
                    .with_color(color)
                    .with_font_id(FontId(cur_fid.unwrap_or(0))),
            );
        }
        runs
    }

    fn measure_inner<'c>(&mut self, text: &'c str, painter: &mut Option<&mut TextPainter>) -> (Section<'c>, (f32, f32, f32, f32)) {
        use glyph_brush::ab_glyph;
        let vp = get_viewport();
        let scale = self.get_scale(vp.2);

        let default_text_painter = &mut self.ui.text_painter;
        let painter = painter.as_deref_mut().unwrap_or(default_text_painter);

        let fonts_slice = painter.brush.fonts();
        let mut section: Section<'c> = Section::default()
            .with_layout(Layout::default().h_align(self.h_align))
            .with_text(Self::build_font_runs(text, scale, self.color, fonts_slice));

        let s = 2. / vp.2 as f32;
        if let Some(max_width) = self.max_width {
            section = section.with_bounds((max_width / s, f32::INFINITY));
        }
        let font = painter.brush.fonts()[0].as_scaled(scale);
        let line_height = if self.baseline { font.ascent() } else { font.height() };

        if !self.multiline {
            let bounds = section.bounds;
            let bounds = ab_glyph::Rect {
                min: ab_glyph::Point { x: 0., y: 0. },
                max: ab_glyph::Point { x: bounds.0, y: bounds.1 },
            };
            section.bounds.0 = f32::INFINITY;
            let glyphs: Vec<_> = painter.brush.glyphs(section.clone()).cloned().collect();
            let Some(last) = glyphs.last() else {
                return (section, (0., 0., 0., line_height));
            };
            let end = |glyph: &SectionGlyph| glyph.glyph.position.x + painter.brush.fonts()[glyph.font_id].as_scaled(scale).h_advance(glyph.glyph.id);
            if end(last) <= bounds.max.x {
                return (section, (0., 0., end(last), line_height));
            }
            let dots_fid = if painter.brush.fonts()[0].glyph_id('…').0 != 0 || painter.brush.fonts().len() <= 1 {
                0
            } else {
                1
            };
            let dots_font = painter.brush.fonts()[dots_fid].as_scaled(scale);
            let id = dots_font.glyph_id('…');
            let w = dots_font.h_advance(id);
            if w > bounds.max.x {
                return (section, (0., 0., 0., line_height));
            }
            let index = glyphs.partition_point(|it| end(it) <= bounds.max.x - w);
            let st = if index == 0 { 0. } else { end(&glyphs[index - 1]) };
            // `SectionGlyph::byte_index` is relative to its `section.text[section_index]` run,
            // so convert back to a global byte index in `text` and snap safely to a UTF-8 char boundary.
            let mut byte_index = if index == 0 {
                0
            } else {
                let g = &glyphs[index - 1];
                let run_start: usize = section
                    .text
                    .iter()
                    .take(g.section_index)
                    .map(|t| t.text.len())
                    .sum();
                let mut idx = (run_start + g.byte_index).min(text.len());
                while idx > 0 && !text.is_char_boundary(idx) {
                    idx -= 1;
                }
                // Include this glyph itself since `st = end(g) <= bounds.max.x - w` already fits.
                text[idx..].chars().next().map_or(idx, |c| (idx + c.len_utf8()).min(text.len()))
            };
            while byte_index > 0 && !text.is_char_boundary(byte_index) {
                byte_index -= 1;
            }
            let mut trunc_runs = Self::build_font_runs(&text[..byte_index], scale, self.color, painter.brush.fonts());
            trunc_runs.push(
                Text::new("…")
                    .with_scale(scale)
                    .with_color(self.color)
                    .with_font_id(FontId(dots_fid)),
            );
            return (
                section.with_text(trunc_runs),
                (0., 0., st + w, line_height),
            );
        }
        let bound = painter.brush.glyph_bounds(&section).unwrap_or_default();
        let mut height = bound.height();
        height += text.chars().take_while(|it| *it == '\n').count() as f32 * painter.line_gap(scale) * 3.;
        if self.baseline {
            height += painter.brush.fonts()[0].as_scaled(scale).descent();
        }
        (section, (bound.min.x, bound.min.y, bound.width(), height))
    }

    fn measure_tnum(&self, text: &str, painter: &TextPainter) -> (f32, f32, f32) {
        let vp = get_viewport();
        let scale = self.get_scale(vp.2);
        let fonts = painter.brush.fonts();
        let font0 = fonts[0].as_scaled(scale);
        let line_height = if self.baseline { font0.ascent() } else { font0.height() };
        let digit_w = ('0'..='9')
            .map(|d| font0.h_advance(font0.glyph_id(d)))
            .fold(0.0f32, f32::max);
        let mut total_w = 0.0f32;
        for c in text.chars() {
            if c.is_ascii_digit() {
                total_w += digit_w;
            } else {
                let fid = if fonts.len() > 1 && fonts[0].glyph_id(c).0 == 0 && fonts[1].glyph_id(c).0 != 0 {
                    1
                } else {
                    0
                };
                let sf = fonts[fid].as_scaled(scale);
                total_w += sf.h_advance(sf.glyph_id(c));
            }
        }
        (total_w, line_height, digit_w)
    }

    pub fn measure_with_font(&mut self, mut painter: Option<&mut TextPainter>) -> Rect {
        let text = self.text.take().unwrap();
        let rect = if self.tnum && !self.multiline {
            let p_ref: &TextPainter = painter.as_deref().unwrap_or(&self.ui.text_painter);
            let (w, h, _) = self.measure_tnum(&text, p_ref);
            self.bounds((0., 0., w, h))
        } else {
            let (_, bound) = self.measure_inner(&text, &mut painter);
            self.bounds(bound)
        };
        self.text = Some(text);
        rect
    }

    pub fn measure_using(&mut self, font: &'static LocalKey<RefCell<Option<TextPainter>>>) -> Rect {
        font.with(|it| self.measure_with_font(it.borrow_mut().as_mut()))
    }

    #[inline]
    pub fn measure(&mut self) -> Rect {
        self.measure_with_font(None)
    }

    pub fn draw_with_font(&mut self, mut painter: Option<&mut TextPainter>) -> Rect {
        let text = std::mem::take(&mut self.text).unwrap();
        let vp = get_viewport();
        let s = vp.2 as f32 / 2.;
        let rect = if self.tnum && !self.multiline {
            let scale = self.get_scale(vp.2);
            let (w, h, digit_w) = {
                let p_ref: &TextPainter = painter.as_deref().unwrap_or(&self.ui.text_painter);
                self.measure_tnum(&text, p_ref)
            };
            let rect = self.bounds((0., 0., w, h));
            let active_painter: &mut TextPainter = painter.as_deref_mut().unwrap_or(&mut self.ui.text_painter);
            let mut cursor_x = 0.0f32;
            for (i, c) in text.char_indices() {
                let ch_slice = &text[i..i + c.len_utf8()];
                let (fid, adv, cell_w) = {
                    let fonts = active_painter.brush.fonts();
                    if c.is_ascii_digit() {
                        let sf = fonts[0].as_scaled(scale);
                        (0usize, sf.h_advance(sf.glyph_id(c)), digit_w)
                    } else {
                        let fid = if fonts.len() > 1 && fonts[0].glyph_id(c).0 == 0 && fonts[1].glyph_id(c).0 != 0 {
                            1
                        } else {
                            0
                        };
                        let sf = fonts[fid].as_scaled(scale);
                        let adv = sf.h_advance(sf.glyph_id(c));
                        (fid, adv, adv)
                    }
                };
                let gx = cursor_x + (cell_w - adv) * 0.5;
                active_painter.brush.queue(Section {
                    screen_position: (gx, 0.0),
                    text: vec![Text::new(ch_slice)
                        .with_scale(scale)
                        .with_color(self.color)
                        .with_font_id(FontId(fid))],
                    ..Section::default()
                });
                cursor_x += cell_w;
            }
            rect
        } else {
            let (section, bound) = self.measure_inner(&text, &mut painter);
            let rect = self.bounds(bound);
            if let Some(painter) = &mut painter {
                painter.brush.queue(section);
            } else {
                self.ui.text_painter.brush.queue(section);
            }
            rect
        };
        let (draw_x, draw_y) = if self.scale == Matrix::identity() && vp.2 > 0 && vp.3 > 0 {
            let hw = vp.2 as f32 * 0.5;
            let hh = vp.3 as f32 * 0.5;
            (
                ((rect.x * s + hw).round() - hw) / s,
                ((rect.y * s + hh).round() - hh) / s,
            )
        } else {
            (rect.x, rect.y)
        };
        self.ui
            .with((Matrix::new_scaling(1. / s) * self.scale).append_translation(&Vector::new(draw_x, draw_y)), |ui| {
                /* ui.apply(|ui| {
                    let tr = Matrix::identity();
                    if let Some(painter) = painter {
                        painter.submit(tr, ui.alpha);
                    } else {
                        ui.text_painter.submit(tr, ui.alpha);
                    }
                }); */
                if let Some(painter) = painter {
                    painter.submit(ui.transform, ui.alpha);
                } else {
                    ui.text_painter.submit(ui.transform, ui.alpha);
                }
            });
        self.text = Some(text);
        rect
    }

    pub fn draw_using(&mut self, font: &'static LocalKey<RefCell<Option<TextPainter>>>) -> Rect {
        font.with(|it| self.draw_with_font(it.borrow_mut().as_mut()))
    }

    #[inline]
    pub fn draw(&mut self) -> Rect {
        self.draw_with_font(None)
    }
}

static TEXTURE_DIM: Lazy<u32> = Lazy::new(|| unsafe {
    use miniquad::gl::*;
    let mut size = 0;
    glGetIntegerv(GL_MAX_TEXTURE_SIZE, &mut size);
    // Keep initial per-painter atlas compact on mobile/OHOS (4 TextPainters × 1024² RGBA8 = 16 MB
    // instead of 4 × 4096² = 256 MB!) to avoid tiled-GPU texture ghosting stalls on glyph uploads.
    // GlyphBrush automatically grows the atlas via `BrushError::TextureTooSmall` if ever needed.
    #[cfg(any(target_os = "android", target_os = "ios", target_env = "ohos"))]
    let cap = 1024u32;
    #[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
    let cap = 2048u32;
    (size as u32).clamp(512, cap)
});

#[derive(Clone)]
struct MyVertex {
    pos: (f32, f32),
    uv: (f32, f32),
    color: Color,
}
impl MyVertex {
    pub fn new(x: f32, y: f32, u: f32, v: f32, color: Color) -> Self {
        Self {
            pos: (x, y),
            uv: (u, v),
            color,
        }
    }
}

pub struct TextPainter {
    brush: GlyphBrush<[MyVertex; 4]>,
    cache_texture: Texture2D,
    data_buffer: Vec<u8>,
    vertices_buffer: Vec<MyVertex>,
}

impl TextPainter {
    pub fn new(font: FontArc, fallback: Option<FontArc>) -> Self {
        let mut fonts = vec![font];
        if let Some(fallback) = fallback {
            fonts.push(fallback);
        }
        let dim = *TEXTURE_DIM;
        // Relax subpixel/scale cache tolerances on high-DPI displays so scrolling lists and
        // animated counters don't rasterize 10x redundant copies of complex CJK glyphs!
        let brush = GlyphBrushBuilder::using_fonts(fonts)
            .initial_cache_size((dim, dim))
            .draw_cache_position_tolerance(1.0)
            .draw_cache_scale_tolerance(1.0)
            .draw_cache_align_4x4(true)
            .build();
        let cache_texture = Self::new_cache_texture(brush.texture_dimensions());
        Self {
            brush,
            cache_texture,
            data_buffer: Vec::new(),
            vertices_buffer: Vec::new(),
        }
    }

    fn new_cache_texture(dim: (u32, u32)) -> Texture2D {
        debug!("creating cache texture: {}x{}", dim.0, dim.1);
        Texture2D::from_miniquad_texture(Texture::new_render_texture(
            unsafe { get_internal_gl() }.quad_context,
            TextureParams {
                width: dim.0,
                height: dim.1,
                filter: FilterMode::Linear,
                format: miniquad::TextureFormat::RGBA8,
                wrap: miniquad::TextureWrap::Clamp,
            },
        ))
    }

    pub fn line_gap(&self, scale: f32) -> f32 {
        self.brush.fonts()[0].as_scaled(scale).line_gap()
    }

    fn submit(&mut self, tr: Matrix, alpha: f32) {
        let mut flushed = false;
        let tex_id = self.cache_texture.raw_miniquad_texture_handle().gl_internal_id();
        loop {
            let cur_tex_id = self.cache_texture.raw_miniquad_texture_handle().gl_internal_id();
            let _ = tex_id;
            match self.brush.process_queued(
                |rect, tex_data| unsafe {
                    use miniquad::gl::*;
                    const GL_TEXTURE0_ENUM: u32 = 0x84C0;
                    if !flushed {
                        get_internal_gl().flush();
                        flushed = true;
                    }
                    // Avoid synchronous `glGetIntegerv` driver readbacks on every glyph upload!
                    glActiveTexture(GL_TEXTURE0_ENUM);
                    glPixelStorei(GL_UNPACK_ALIGNMENT, 4);
                    glBindTexture(GL_TEXTURE_2D, cur_tex_id);
                    let needed = tex_data.len() * 4;
                    self.data_buffer.clear();
                    self.data_buffer.reserve(needed);
                    static GAMMA_LUT: Lazy<[u8; 256]> = Lazy::new(|| {
                        std::array::from_fn(|i| {
                            if i == 0 {
                                0
                            } else {
                                ((i as f32 / 255.0).powf(0.84) * 255.0).round().clamp(0.0, 255.0) as u8
                            }
                        })
                    });
                    let lut = &*GAMMA_LUT;
                    for &a in tex_data {
                        let ga = lut[a as usize];
                        self.data_buffer.push(255);
                        self.data_buffer.push(255);
                        self.data_buffer.push(255);
                        self.data_buffer.push(ga);
                    }
                    glTexSubImage2D(
                        GL_TEXTURE_2D,
                        0,
                        rect.min[0] as _,
                        rect.min[1] as _,
                        rect.width() as _,
                        rect.height() as _,
                        GL_RGBA,
                        GL_UNSIGNED_BYTE,
                        self.data_buffer.as_ptr() as _,
                    );
                },
                |vertex| {
                    let pos = &vertex.pixel_coords;
                    let uv = &vertex.tex_coords;
                    let mut color: Color = vertex.extra.color.into();
                    color.a *= alpha;
                    [
                        MyVertex::new(pos.min.x, pos.min.y, uv.min.x, uv.min.y, color),
                        MyVertex::new(pos.max.x, pos.min.y, uv.max.x, uv.min.y, color),
                        MyVertex::new(pos.min.x, pos.max.y, uv.min.x, uv.max.y, color),
                        MyVertex::new(pos.max.x, pos.max.y, uv.max.x, uv.max.y, color),
                    ]
                },
            ) {
                Err(BrushError::TextureTooSmall { suggested }) => {
                    if !flushed {
                        unsafe { get_internal_gl() }.flush();
                        flushed = true;
                    }
                    self.cache_texture.delete();
                    self.cache_texture = Self::new_cache_texture(suggested);
                    self.brush.resize_texture(suggested.0, suggested.1);
                }
                Ok(BrushAction::Draw(vertices)) => {
                    self.vertices_buffer.clear();
                    self.vertices_buffer.extend(vertices.into_iter().flatten());
                    self.redraw(tr);
                    break;
                }
                Ok(BrushAction::ReDraw) => {
                    self.redraw(tr);
                    break;
                }
            }
        }
    }

    fn transform(&self, vertex: &MyVertex, tr: Matrix) -> Vertex {
        let pos = tr.transform_point(&Point::new(vertex.pos.0, vertex.pos.1));
        Vertex::new(pos.x, pos.y, 0., vertex.uv.0, vertex.uv.1, vertex.color)
    }

    fn redraw(&self, tr: Matrix) {
        if self.vertices_buffer.is_empty() {
            return;
        }
        let gl = unsafe { get_internal_gl() }.quad_gl;
        gl.texture(Some(self.cache_texture));
        for vertices in self.vertices_buffer.chunks_exact(4) {
            let vertices = [
                self.transform(&vertices[0], tr),
                self.transform(&vertices[1], tr),
                self.transform(&vertices[2], tr),
                self.transform(&vertices[3], tr),
            ];
            gl.geometry(&vertices, &[0, 2, 3, 0, 1, 3]);
        }
    }
}

impl Drop for TextPainter {
    fn drop(&mut self) {
        crate::ext::queue_texture_deletion(self.cache_texture);
    }
}
