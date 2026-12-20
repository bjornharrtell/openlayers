//! Text labels and icons: pure layout plus bitmap compositing helpers.
//!
//! Text measuring/drawing and image decoding are done by the browser
//! (Canvas2D); this module only talks to them through `TextProvider` and
//! `ImageProvider` so everything else is native-testable with fakes.
//!
//! Approximations (documented, see PORT_STATUS.md): no declutter; line
//! placement draws a straight label rotated to one segment (no curved text
//! path); rich text arrays are flattened to plain text by the facade;
//! `rotate_with_view` is stored but ignored; text `scale` resamples the
//! bitmap rendered at `scale = 1`.
use crate::style::{
    IconAnchorUnits, IconOrigin, IconStyle, Rgba, TextAlign, TextBaseline, TextStyle,
};
use std::rc::Rc;
use tiny_skia::{IntSize, Pixmap, Transform};

/// Straight (non-premultiplied) RGBA8 bitmap.
#[derive(Clone, Debug, PartialEq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Bitmap {
    /// Solid-color bitmap (straight RGBA).
    pub fn solid(width: u32, height: u32, color: [u8; 4]) -> Self {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            rgba.extend_from_slice(&color);
        }
        Self {
            width,
            height,
            rgba,
        }
    }
}

/// Load state of an image.
#[derive(Clone, Debug)]
pub enum ImageState {
    Loading,
    Ready(Rc<Bitmap>),
    Failed,
}

/// Supplies decoded icon bitmaps by `src`. A request for an unknown `src`
/// starts the load and returns `Loading`.
pub trait ImageProvider {
    fn image(&self, src: &str, cross_origin: Option<&str>) -> ImageState;
    /// Increases whenever any image becomes ready (or fails).
    fn generation(&self) -> u64;
}

/// Measures and draws text (Canvas2D in the browser).
pub trait TextProvider {
    /// Advance width of one line in CSS px.
    fn measure(&self, font: &str, text: &str) -> f32;
    /// Line height in CSS px.
    fn line_height(&self, font: &str) -> f32;
    /// Render the label (background, stroke, fill) into a bitmap of
    /// `ceil(bbox.w * ratio) x ceil(bbox.h * ratio)` pixels.
    fn render_label(&self, layout: &LabelLayout, style: &TextStyle, ratio: f32) -> Option<Bitmap>;
}

/// 2x3 affine matrix: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };
    pub fn translate(x: f32, y: f32) -> Self {
        Self {
            e: x,
            f: y,
            ..Self::IDENTITY
        }
    }
    pub fn scale(x: f32, y: f32) -> Self {
        Self {
            a: x,
            d: y,
            ..Self::IDENTITY
        }
    }
    /// Clockwise on screen (y down) for positive radians.
    pub fn rotate(r: f32) -> Self {
        let (s, c) = r.sin_cos();
        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }
    /// `self * o`: `o` is applied first.
    pub fn then(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        [
            self.a * p[0] + self.c * p[1] + self.e,
            self.b * p[0] + self.d * p[1] + self.f,
        ]
    }
    pub fn to_transform(&self) -> Transform {
        Transform::from_row(self.a, self.b, self.c, self.d, self.e, self.f)
    }
}

// ---- text layout ----

fn align_factor(a: TextAlign) -> f32 {
    match a {
        TextAlign::Left | TextAlign::Start => 0.0,
        TextAlign::Center => 0.5,
        TextAlign::Right | TextAlign::End => 1.0,
    }
}

fn baseline_factor(b: TextBaseline) -> f32 {
    match b {
        TextBaseline::Top => 0.0,
        TextBaseline::Hanging => 0.2,
        TextBaseline::Middle => 0.5,
        TextBaseline::Alphabetic | TextBaseline::Ideographic => 0.8,
        TextBaseline::Bottom => 1.0,
    }
}

/// Measured label geometry in CSS px, relative to the label anchor and
/// before offset, scale and rotation.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelLayout {
    pub lines: Vec<String>,
    pub widths: Vec<f32>,
    pub line_height: f32,
    /// Size of the text block (widest line x all lines).
    pub text_size: [f32; 2],
    /// Top-left of the text block.
    pub text_origin: [f32; 2],
    /// x of each line's start, relative to `text_origin`.
    pub line_x: Vec<f32>,
    /// Bitmap box `[x, y, w, h]`: the background box (text block plus
    /// padding) with a background, else the text block grown by half the
    /// stroke width.
    pub bbox: [f32; 4],
}

/// Lay out `style.text` with `m`. Empty text gives `None`.
pub fn layout_label(style: &TextStyle, m: &dyn TextProvider) -> Option<LabelLayout> {
    if style.text.is_empty() {
        return None;
    }
    let lines: Vec<String> = style.text.split('\n').map(str::to_owned).collect();
    let widths: Vec<f32> = lines.iter().map(|l| m.measure(&style.font, l)).collect();
    let line_height = m.line_height(&style.font);
    let tw = widths.iter().cloned().fold(0.0, f32::max);
    let th = line_height * lines.len() as f32;
    let (ax, ay) = (
        align_factor(style.text_align),
        baseline_factor(style.text_baseline),
    );
    let origin = [-tw * ax, -th * ay];
    let line_x = widths.iter().map(|w| (tw - w) * ax).collect();
    let has_bg = style.background_fill.is_some() || style.background_stroke.is_some();
    let bbox = if has_bg {
        let [pt, pr, pb, pl] = style.padding;
        let bw = style
            .background_stroke
            .as_ref()
            .map_or(0.0, |s| s.width / 2.0);
        [
            origin[0] - pl - bw,
            origin[1] - pt - bw,
            tw + pl + pr + 2.0 * bw,
            th + pt + pb + 2.0 * bw,
        ]
    } else {
        let sw = style.stroke.as_ref().map_or(0.0, |s| s.width / 2.0);
        [origin[0] - sw, origin[1] - sw, tw + 2.0 * sw, th + 2.0 * sw]
    };
    Some(LabelLayout {
        lines,
        widths,
        line_height,
        text_size: [tw, th],
        text_origin: origin,
        line_x,
        bbox,
    })
}

/// Matrix mapping bitmap pixels (origin = `bbox` top-left, `ratio` px per
/// CSS px) to device pixels for a label anchored at `anchor` with `angle`
/// (extra, radians, e.g. the line angle). Offset is in CSS px, rotated with
/// the label but not scaled.
pub fn label_transform(
    style: &TextStyle,
    layout: &LabelLayout,
    anchor: [f32; 2],
    angle: f32,
    ratio: f32,
) -> Affine {
    Affine::translate(anchor[0], anchor[1])
        .then(&Affine::rotate(angle + style.rotation))
        .then(&Affine::translate(
            style.offset_x * ratio,
            style.offset_y * ratio,
        ))
        .then(&Affine::scale(style.scale[0], style.scale[1]))
        .then(&Affine::translate(
            layout.bbox[0] * ratio,
            layout.bbox[1] * ratio,
        ))
}

/// Label box corners in device pixels (clockwise from top-left).
pub fn label_corners(
    style: &TextStyle,
    layout: &LabelLayout,
    anchor: [f32; 2],
    angle: f32,
    ratio: f32,
) -> [[f32; 2]; 4] {
    let t = label_transform(style, layout, anchor, angle, ratio);
    let (w, h) = (layout.bbox[2] * ratio, layout.bbox[3] * ratio);
    [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|p| t.apply(p))
}

// ---- line placement ----

fn seg_len(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

/// Midpoint along the length of a polyline (pixel space).
pub fn line_midpoint(line: &[[f32; 2]]) -> Option<[f32; 2]> {
    if line.is_empty() {
        return None;
    }
    let total: f32 = line.windows(2).map(|w| seg_len(w[0], w[1])).sum();
    let mut left = total / 2.0;
    for w in line.windows(2) {
        let l = seg_len(w[0], w[1]);
        if left <= l && l > 0.0 {
            let t = left / l;
            return Some([
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ]);
        }
        left -= l;
    }
    line.last().copied()
}

/// Anchor and angle for a straight label along a polyline: the midpoint
/// of the first segment at least `label_w` long, else of the longest
/// segment. The angle is kept in (-pi/2, pi/2] so text is never upside
/// down. Returns `None` for degenerate lines.
pub fn line_label_anchor(line: &[[f32; 2]], label_w: f32) -> Option<([f32; 2], f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, w) in line.windows(2).enumerate() {
        let l = seg_len(w[0], w[1]);
        if l <= 0.0 {
            continue;
        }
        if l >= label_w {
            best = Some((i, l));
            break;
        }
        if best.is_none_or(|b| l > b.1) {
            best = Some((i, l));
        }
    }
    let (i, _) = best?;
    let (a, b) = (line[i], line[i + 1]);
    let mut ang = (b[1] - a[1]).atan2(b[0] - a[0]);
    if ang > std::f32::consts::FRAC_PI_2 {
        ang -= std::f32::consts::PI;
    } else if ang <= -std::f32::consts::FRAC_PI_2 {
        ang += std::f32::consts::PI;
    }
    Some(([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], ang))
}

/// Area centroid of a ring (pixel space); falls back to the vertex mean.
pub fn ring_centroid(ring: &[[f32; 2]]) -> Option<[f32; 2]> {
    if ring.is_empty() {
        return None;
    }
    let (mut a, mut cx, mut cy) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..ring.len() {
        let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
        let cr = p[0] as f64 * q[1] as f64 - q[0] as f64 * p[1] as f64;
        a += cr;
        cx += (p[0] as f64 + q[0] as f64) * cr;
        cy += (p[1] as f64 + q[1] as f64) * cr;
    }
    if a.abs() < 1e-9 {
        let n = ring.len() as f32;
        return Some([
            ring.iter().map(|p| p[0]).sum::<f32>() / n,
            ring.iter().map(|p| p[1]).sum::<f32>() / n,
        ]);
    }
    Some([(cx / (3.0 * a)) as f32, (cy / (3.0 * a)) as f32])
}

// ---- icon layout ----

/// Resolved icon geometry in CSS px.
#[derive(Clone, Debug, PartialEq)]
pub struct IconLayout {
    /// Source rectangle in the image `[x, y, w, h]` (clamped to it).
    pub src: [u32; 4],
    /// Anchor inside the (unscaled) icon, displacement applied.
    pub anchor: [f32; 2],
    pub scale: [f32; 2],
}

/// Anchor/size math of `ol/style/Icon`: `image_size` is the decoded size
/// (or `img_size`). `width`/`height` replace `scale`.
pub fn icon_layout(icon: &IconStyle, image_size: [f32; 2]) -> IconLayout {
    let size = icon.size.unwrap_or([
        (image_size[0] - icon.offset[0]).max(0.0),
        (image_size[1] - icon.offset[1]).max(0.0),
    ]);
    let px = |v: f32, u: IconAnchorUnits, s: f32| match u {
        IconAnchorUnits::Fraction => v * s,
        IconAnchorUnits::Pixels => v,
    };
    let mut ax = px(icon.anchor[0], icon.anchor_x_units, size[0]);
    let mut ay = px(icon.anchor[1], icon.anchor_y_units, size[1]);
    if matches!(
        icon.anchor_origin,
        IconOrigin::TopRight | IconOrigin::BottomRight
    ) {
        ax = size[0] - ax;
    }
    if matches!(
        icon.anchor_origin,
        IconOrigin::BottomLeft | IconOrigin::BottomRight
    ) {
        ay = size[1] - ay;
    }
    // Displacement: x right, y up.
    ax -= icon.displacement[0];
    ay += icon.displacement[1];
    let scale = match (icon.width, icon.height) {
        (Some(w), Some(h)) if size[0] > 0.0 && size[1] > 0.0 => [w / size[0], h / size[1]],
        (Some(w), None) if size[0] > 0.0 => [w / size[0]; 2],
        (None, Some(h)) if size[1] > 0.0 => [h / size[1]; 2],
        _ => icon.scale,
    };
    let clamp = |v: f32, max: f32| v.clamp(0.0, max.max(0.0));
    let x = clamp(icon.offset[0], image_size[0]);
    let y = clamp(icon.offset[1], image_size[1]);
    let w = clamp(size[0], image_size[0] - x);
    let h = clamp(size[1], image_size[1] - y);
    IconLayout {
        src: [x as u32, y as u32, w as u32, h as u32],
        anchor: [ax, ay],
        scale,
    }
}

/// Matrix from source-rect pixels to device pixels for an icon at `pos`.
pub fn icon_transform(icon: &IconStyle, l: &IconLayout, pos: [f32; 2], ratio: f32) -> Affine {
    Affine::translate(pos[0], pos[1])
        .then(&Affine::rotate(icon.rotation))
        .then(&Affine::scale(l.scale[0] * ratio, l.scale[1] * ratio))
        .then(&Affine::translate(-l.anchor[0], -l.anchor[1]))
}

/// Screen box `[x0, y0, x1, y1]` (px, relative to the point, y down) an
/// icon covers, from declared sizes only (`size`, `img_size`). `None` when
/// the size is unknown. Used for hit detection.
pub fn icon_hit_box(icon: &IconStyle) -> Option<[f32; 4]> {
    let image = icon.img_size.or(icon.size)?;
    let l = icon_layout(icon, image);
    let size = [l.src[2] as f32, l.src[3] as f32];
    let t = icon_transform(icon, &l, [0.0, 0.0], 1.0);
    let pts = [
        [0.0, 0.0],
        [size[0], 0.0],
        [size[0], size[1]],
        [0.0, size[1]],
    ]
    .map(|p| t.apply(p));
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in pts {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    Some(b)
}

// ---- bitmaps ----

/// Crop `src` (clamped) to a premultiplied pixmap, multiplying by `tint`.
pub fn bitmap_to_pixmap(b: &Bitmap, src: Option<[u32; 4]>, tint: Option<Rgba>) -> Option<Pixmap> {
    let [sx, sy, sw, sh] = src.unwrap_or([0, 0, b.width, b.height]);
    let (sw, sh) = (
        sw.min(b.width.saturating_sub(sx)),
        sh.min(b.height.saturating_sub(sy)),
    );
    if sw == 0 || sh == 0 || b.rgba.len() < (b.width * b.height * 4) as usize {
        return None;
    }
    let t = tint.unwrap_or([1.0; 4]);
    let mut data = Vec::with_capacity((sw * sh * 4) as usize);
    for y in sy..sy + sh {
        for x in sx..sx + sw {
            let i = ((y * b.width + x) * 4) as usize;
            let a = b.rgba[i + 3] as f32 / 255.0 * t[3];
            for (k, tk) in t.iter().take(3).enumerate() {
                let c = b.rgba[i + k] as f32 / 255.0 * tk;
                data.push((c * a * 255.0).round() as u8);
            }
            data.push((a * 255.0).round() as u8);
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(sw, sh)?)
}

// ---- deterministic fakes (tests and native tools) ----

/// Fixed advance per char, solid-color label bitmaps.
pub struct FakeText {
    pub advance: f32,
    pub line_height: f32,
}

impl Default for FakeText {
    fn default() -> Self {
        Self {
            advance: 6.0,
            line_height: 12.0,
        }
    }
}

impl TextProvider for FakeText {
    fn measure(&self, _font: &str, text: &str) -> f32 {
        self.advance * text.chars().count() as f32
    }
    fn line_height(&self, _font: &str) -> f32 {
        self.line_height
    }
    fn render_label(&self, layout: &LabelLayout, style: &TextStyle, ratio: f32) -> Option<Bitmap> {
        let w = (layout.bbox[2] * ratio).ceil() as u32;
        let h = (layout.bbox[3] * ratio).ceil() as u32;
        let c = style
            .background_fill
            .as_ref()
            .or(style.fill.as_ref())?
            .color;
        let to8 = |v: f32| (v * 255.0).round() as u8;
        Some(Bitmap::solid(
            w,
            h,
            [to8(c[0]), to8(c[1]), to8(c[2]), to8(c[3])],
        ))
    }
}

/// Images that become ready on demand.
#[derive(Default)]
pub struct FakeImages {
    ready: std::cell::RefCell<std::collections::HashMap<String, Rc<Bitmap>>>,
    requested: std::cell::RefCell<Vec<String>>,
    gen: std::cell::Cell<u64>,
}

impl FakeImages {
    pub fn make_ready(&self, src: &str, b: Bitmap) {
        self.ready.borrow_mut().insert(src.into(), Rc::new(b));
        self.gen.set(self.gen.get() + 1);
    }
    pub fn requested(&self) -> Vec<String> {
        self.requested.borrow().clone()
    }
}

impl ImageProvider for FakeImages {
    fn image(&self, src: &str, _cross_origin: Option<&str>) -> ImageState {
        if let Some(b) = self.ready.borrow().get(src) {
            return ImageState::Ready(b.clone());
        }
        let mut r = self.requested.borrow_mut();
        if !r.iter().any(|s| s == src) {
            r.push(src.into());
        }
        ImageState::Loading
    }
    fn generation(&self) -> u64 {
        self.gen.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{Fill, Stroke};

    fn ts(text: &str) -> TextStyle {
        TextStyle {
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn centered_box_from_measure() {
        let l = layout_label(&ts("abcd"), &FakeText::default()).unwrap();
        assert_eq!(l.text_size, [24.0, 12.0]);
        assert_eq!(l.bbox, [-12.0, -6.0, 24.0, 12.0]);
    }

    #[test]
    fn multiline_alignment_and_baseline() {
        let mut s = ts("ab\nabcd");
        s.text_align = TextAlign::Right;
        s.text_baseline = TextBaseline::Bottom;
        let l = layout_label(&s, &FakeText::default()).unwrap();
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.text_size, [24.0, 24.0]);
        assert_eq!(l.text_origin, [-24.0, -24.0]);
        assert_eq!(l.line_x, vec![12.0, 0.0]);
        s.text_align = TextAlign::Left;
        s.text_baseline = TextBaseline::Top;
        let l = layout_label(&s, &FakeText::default()).unwrap();
        assert_eq!(l.text_origin, [0.0, 0.0]);
        assert_eq!(l.line_x, vec![0.0, 0.0]);
        assert!(layout_label(&ts(""), &FakeText::default()).is_none());
    }

    #[test]
    fn background_padding_and_stroke_box() {
        let mut s = ts("abcd");
        s.background_fill = Some(Fill::default());
        s.padding = [1.0, 2.0, 3.0, 4.0]; // top right bottom left
        let l = layout_label(&s, &FakeText::default()).unwrap();
        assert_eq!(l.bbox, [-16.0, -7.0, 30.0, 16.0]);
        let mut s = ts("abcd");
        s.stroke = Some(Stroke {
            width: 4.0,
            ..Default::default()
        });
        let l = layout_label(&s, &FakeText::default()).unwrap();
        assert_eq!(l.bbox, [-14.0, -8.0, 28.0, 16.0]);
    }

    #[test]
    fn offset_scale_rotation_transform() {
        let mut s = ts("abcd");
        s.offset_y = -10.0;
        let l = layout_label(&s, &FakeText::default()).unwrap();
        let c = label_corners(&s, &l, [100.0, 50.0], 0.0, 1.0);
        assert_eq!(c[0], [88.0, 34.0]);
        assert_eq!(c[2], [112.0, 46.0]);
        // scale 2 about the (offset) anchor; offset itself is not scaled.
        s.scale = [2.0, 2.0];
        let c = label_corners(&s, &l, [100.0, 50.0], 0.0, 1.0);
        assert_eq!(c[0], [76.0, 28.0]);
        assert_eq!(c[2], [124.0, 52.0]);
        // quarter turn clockwise about the point.
        s.scale = [1.0, 1.0];
        s.offset_y = 0.0;
        s.rotation = std::f32::consts::FRAC_PI_2;
        let c = label_corners(&s, &l, [0.0, 0.0], 0.0, 1.0);
        // top-left (-12,-6) -> (6,-12)
        assert!(
            (c[0][0] - 6.0).abs() < 1e-4 && (c[0][1] + 12.0).abs() < 1e-4,
            "{c:?}"
        );
    }

    #[test]
    fn line_anchor_picks_long_segment_and_keeps_upright() {
        let line = [[0.0, 0.0], [10.0, 0.0], [10.0, 100.0]];
        let (p, a) = line_label_anchor(&line, 30.0).unwrap();
        assert_eq!(p, [10.0, 50.0]);
        assert!((a - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        // Right-to-left line is flipped to read left-to-right.
        let (_, a) = line_label_anchor(&[[100.0, 0.0], [0.0, 0.0]], 10.0).unwrap();
        assert!(a.abs() < 1e-5);
        assert!(line_label_anchor(&[[1.0, 1.0], [1.0, 1.0]], 1.0).is_none());
        assert_eq!(line_midpoint(&line), Some([10.0, 45.0]));
    }

    #[test]
    fn centroid_of_square() {
        let r = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert_eq!(ring_centroid(&r), Some([5.0, 5.0]));
    }

    #[test]
    fn icon_anchor_math() {
        let mut i = IconStyle::default();
        let l = icon_layout(&i, [20.0, 10.0]);
        assert_eq!(
            (l.anchor, l.scale, l.src),
            ([10.0, 5.0], [1.0, 1.0], [0, 0, 20, 10])
        );
        i.anchor = [4.0, 2.0];
        i.anchor_x_units = IconAnchorUnits::Pixels;
        i.anchor_y_units = IconAnchorUnits::Pixels;
        i.anchor_origin = IconOrigin::BottomRight;
        assert_eq!(icon_layout(&i, [20.0, 10.0]).anchor, [16.0, 8.0]);
        i.anchor_origin = IconOrigin::TopLeft;
        i.displacement = [3.0, 2.0];
        assert_eq!(icon_layout(&i, [20.0, 10.0]).anchor, [1.0, 4.0]);
        i.width = Some(40.0);
        assert_eq!(icon_layout(&i, [20.0, 10.0]).scale, [2.0, 2.0]);
        i.height = Some(10.0);
        assert_eq!(icon_layout(&i, [20.0, 10.0]).scale, [2.0, 1.0]);
        i.size = Some([8.0, 8.0]);
        i.offset = [4.0, 2.0];
        assert_eq!(icon_layout(&i, [20.0, 10.0]).src, [4, 2, 8, 8]);
    }

    #[test]
    fn icon_hit_box_scaled() {
        let i = IconStyle {
            img_size: Some([20.0, 10.0]),
            scale: [2.0, 2.0],
            ..Default::default()
        };
        assert_eq!(icon_hit_box(&i), Some([-20.0, -10.0, 20.0, 10.0]));
        assert_eq!(icon_hit_box(&IconStyle::default()), None);
    }

    #[test]
    fn tint_and_premultiply() {
        let b = Bitmap::solid(2, 2, [200, 100, 50, 128]);
        let p = bitmap_to_pixmap(&b, None, None).unwrap();
        let c = p.pixel(0, 0).unwrap();
        assert_eq!(c.alpha(), 128);
        assert_eq!(c.red(), 100); // 200 * 128/255
        let p = bitmap_to_pixmap(&b, None, Some([0.0, 1.0, 1.0, 0.5])).unwrap();
        let c = p.pixel(1, 1).unwrap();
        assert_eq!((c.red(), c.alpha()), (0, 64));
        let p = bitmap_to_pixmap(&b, Some([1, 1, 5, 5]), None).unwrap();
        assert_eq!((p.width(), p.height()), (1, 1));
    }
}
