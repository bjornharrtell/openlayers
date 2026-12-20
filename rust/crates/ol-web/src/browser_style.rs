//! Canvas2D-backed `TextProvider` and `ImageProvider` (wasm32 only).
//! Text is measured and drawn by the browser; icons are decoded by an
//! `Image` element and read back with `getImageData`. Not exercised by
//! native tests (the logic around them is, with fakes in `ol_render::label`).
use ol_render::label::{Bitmap, ImageProvider, ImageState, LabelLayout, TextProvider};
use ol_render::style::{Rgba, TextStyle};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

fn canvas2d(w: u32, h: u32) -> Option<(HtmlCanvasElement, CanvasRenderingContext2d)> {
    let doc = web_sys::window()?.document()?;
    let c: HtmlCanvasElement = doc.create_element("canvas").ok()?.dyn_into().ok()?;
    c.set_width(w.max(1));
    c.set_height(h.max(1));
    let ctx: CanvasRenderingContext2d = c.get_context("2d").ok()??.dyn_into().ok()?;
    Some((c, ctx))
}

fn css(c: Rgba) -> String {
    format!(
        "rgba({},{},{},{})",
        (c[0] * 255.0).round(),
        (c[1] * 255.0).round(),
        (c[2] * 255.0).round(),
        c[3]
    )
}

/// Text measuring and label drawing with Canvas2D.
pub struct CanvasText {
    ctx: CanvasRenderingContext2d,
    widths: RefCell<HashMap<(String, String), f32>>,
    heights: RefCell<HashMap<String, f32>>,
    bitmaps: RefCell<HashMap<String, Option<Bitmap>>>,
}

impl CanvasText {
    pub fn new() -> Option<Self> {
        let (_, ctx) = canvas2d(1, 1)?;
        Some(Self {
            ctx,
            widths: Default::default(),
            heights: Default::default(),
            bitmaps: Default::default(),
        })
    }
}

impl TextProvider for CanvasText {
    fn measure(&self, font: &str, text: &str) -> f32 {
        let key = (font.to_string(), text.to_string());
        if let Some(w) = self.widths.borrow().get(&key) {
            return *w;
        }
        self.ctx.set_font(font);
        let w = self
            .ctx
            .measure_text(text)
            .map(|m| m.width() as f32)
            .unwrap_or(0.0);
        let mut c = self.widths.borrow_mut();
        if c.len() > 4096 {
            c.clear();
        }
        c.insert(key, w);
        w
    }

    fn line_height(&self, font: &str) -> f32 {
        if let Some(h) = self.heights.borrow().get(font) {
            return *h;
        }
        self.ctx.set_font(font);
        let h = self
            .ctx
            .measure_text("M")
            .map(|m| (m.font_bounding_box_ascent() + m.font_bounding_box_descent()) as f32)
            .unwrap_or(0.0);
        // Fall back to 1.5 x the width of "M" (as OL's measureTextHeight).
        let h = if h > 0.0 {
            h
        } else {
            self.measure(font, "M") * 1.5
        };
        self.heights.borrow_mut().insert(font.to_string(), h);
        h
    }

    fn render_label(&self, l: &LabelLayout, s: &TextStyle, ratio: f32) -> Option<Bitmap> {
        let key = format!("{s:?}|{ratio}");
        if let Some(b) = self.bitmaps.borrow().get(&key) {
            return b.clone();
        }
        let (w, h) = (
            (l.bbox[2] * ratio).ceil() as u32,
            (l.bbox[3] * ratio).ceil() as u32,
        );
        let out = (|| {
            if w == 0 || h == 0 {
                return None;
            }
            let (_, ctx) = canvas2d(w, h)?;
            ctx.scale(ratio as f64, ratio as f64).ok()?;
            // Work in CSS px with the origin at the bbox top-left.
            let (bx, by) = (l.bbox[0] as f64, l.bbox[1] as f64);
            if s.background_fill.is_some() || s.background_stroke.is_some() {
                let bw = s.background_stroke.as_ref().map_or(0.0, |k| k.width as f64);
                let (x, y) = (bw / 2.0, bw / 2.0);
                let (rw, rh) = (l.bbox[2] as f64 - bw, l.bbox[3] as f64 - bw);
                if let Some(f) = &s.background_fill {
                    ctx.set_fill_style_str(&css(f.color));
                    ctx.fill_rect(x, y, rw, rh);
                }
                if let Some(k) = &s.background_stroke {
                    ctx.set_stroke_style_str(&css(k.color));
                    ctx.set_line_width(k.width as f64);
                    ctx.stroke_rect(x, y, rw, rh);
                }
            }
            ctx.set_font(&s.font);
            ctx.set_text_align("left");
            ctx.set_text_baseline("middle");
            if let Some(k) = &s.stroke {
                ctx.set_stroke_style_str(&css(k.color));
                ctx.set_line_width(k.width as f64);
                ctx.set_line_join("round");
            }
            for (i, line) in l.lines.iter().enumerate() {
                let x = l.text_origin[0] as f64 + l.line_x[i] as f64 - bx;
                let y = l.text_origin[1] as f64 + (i as f64 + 0.5) * l.line_height as f64 - by;
                if s.stroke.is_some() {
                    let _ = ctx.stroke_text(line, x, y);
                }
                if let Some(f) = &s.fill {
                    ctx.set_fill_style_str(&css(f.color));
                    let _ = ctx.fill_text(line, x, y);
                }
            }
            let d = ctx.get_image_data(0.0, 0.0, w as f64, h as f64).ok()?;
            Some(Bitmap {
                width: w,
                height: h,
                rgba: d.data().0,
            })
        })();
        let mut c = self.bitmaps.borrow_mut();
        if c.len() > 512 {
            c.clear();
        }
        c.insert(key, out.clone());
        out
    }
}

/// Icon decoding with `Image` + `getImageData`, cached by `src`.
#[derive(Default)]
pub struct CanvasImages {
    states: Rc<RefCell<HashMap<String, ImageState>>>,
    generation: Rc<Cell<u64>>,
}

impl CanvasImages {
    pub fn new() -> Self {
        Self::default()
    }

    fn start(&self, src: &str, cross_origin: Option<&str>) {
        let Ok(img) = HtmlImageElement::new() else {
            self.states
                .borrow_mut()
                .insert(src.to_string(), ImageState::Failed);
            return;
        };
        if let Some(c) = cross_origin {
            img.set_cross_origin(Some(c));
        }
        let (states, gen, key) = (
            self.states.clone(),
            self.generation.clone(),
            src.to_string(),
        );
        let img2 = img.clone();
        let on_load = Closure::once_into_js({
            let (states, gen, key) = (states.clone(), gen.clone(), key.clone());
            move || {
                let (w, h) = (img2.natural_width(), img2.natural_height());
                let bmp = (|| {
                    if w == 0 || h == 0 {
                        return None;
                    }
                    let (_, ctx) = canvas2d(w, h)?;
                    ctx.draw_image_with_html_image_element(&img2, 0.0, 0.0)
                        .ok()?;
                    let d = ctx.get_image_data(0.0, 0.0, w as f64, h as f64).ok()?;
                    Some(Bitmap {
                        width: w,
                        height: h,
                        rgba: d.data().0,
                    })
                })();
                let st = match bmp {
                    Some(b) => ImageState::Ready(Rc::new(b)),
                    None => {
                        web_sys::console::warn_1(&format!("ol: icon has no size: {key}").into());
                        ImageState::Failed
                    }
                };
                states.borrow_mut().insert(key, st);
                gen.set(gen.get() + 1);
            }
        });
        let on_error = Closure::once_into_js(move || {
            // Logged once: the failed state is cached so it is not retried.
            web_sys::console::warn_1(&format!("ol: icon failed to load: {key}").into());
            states.borrow_mut().insert(key, ImageState::Failed);
            gen.set(gen.get() + 1);
        });
        img.set_onload(Some(on_load.unchecked_ref()));
        img.set_onerror(Some(on_error.unchecked_ref()));
        img.set_src(src);
    }
}

impl ImageProvider for CanvasImages {
    fn image(&self, src: &str, cross_origin: Option<&str>) -> ImageState {
        if let Some(s) = self.states.borrow().get(src) {
            return s.clone();
        }
        self.states
            .borrow_mut()
            .insert(src.to_string(), ImageState::Loading);
        self.start(src, cross_origin);
        ImageState::Loading
    }
    fn generation(&self) -> u64 {
        self.generation.get()
    }
}
