//! Converts a parsed Excalidraw scene into an SVG document.
//!
//! Shape generation mirrors Excalidraw's own renderer (`shape.ts`): the
//! hand-drawn look comes from `roughr` (a port of rough.js, which Excalidraw
//! uses), seeded with each element's `seed` so output is deterministic.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::fmt::Write;

use perfect_freehand::{InputPoint, StrokeOptions, get_stroke};
use roughr::core::{Drawable, FillStyle, OpSet, OpSetType, OpType, Options, OptionsBuilder};
use roughr::generator::Generator;
use roughr::{Point2D, Srgba};

use crate::fonts;
use crate::scene::{Element, Scene};

pub struct RenderOptions {
    pub padding: f64,
    /// `None` renders a transparent background.
    pub background: Option<String>,
    pub dark: bool,
    /// Output size relative to the drawing (1.0 = one pixel per unit).
    pub scale: f64,
    /// Shrink the output so it is at most this many pixels wide.
    pub max_width: Option<f64>,
    /// Embed the bundled fonts used by text, subset to the characters drawn.
    pub embed_fonts: bool,
}

const DARK_FILTER: &str = "invert(93%) hue-rotate(180deg)";
const FRAME_STROKE: &str = "#bbb";
const FRAME_NAME_COLOR: &str = "#999";
const FRAME_NAME_SIZE: f64 = 14.0;

pub fn render(scene: &Scene, opts: &RenderOptions) -> String {
    let canvas_bg = scene
        .app_state
        .view_background_color
        .clone()
        .unwrap_or_else(|| "#ffffff".into());

    let elements: Vec<&Element> = scene.elements.iter().filter(|e| !e.is_deleted).collect();

    // Frames clip the elements that belong to them.
    let frame_clips: HashMap<&str, String> = elements
        .iter()
        .filter(|e| is_frame(e))
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), format!("frame-clip-{i}")))
        .collect();

    // Arrow id -> its bound label.
    let arrow_ids: HashSet<&str> = elements
        .iter()
        .filter(|e| e.kind == "arrow")
        .map(|e| e.id.as_str())
        .collect();
    let arrow_labels: HashMap<&str, &Element> = elements
        .iter()
        .filter(|e| e.kind == "text" && !e.text.is_empty())
        .filter_map(|e| {
            let container = e.container_id.as_deref()?;
            arrow_ids.contains(container).then_some((container, *e))
        })
        .collect();

    let mut defs = String::new();
    let mut body = String::new();
    let mut bounds = Bounds::default();

    for el in &elements {
        if let Some(clip) = frame_clips.get(el.id.as_str()) {
            let _ = write!(
                defs,
                r#"<clipPath id="{clip}"><rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="8"/></clipPath>"#,
                el.x, el.y, el.width, el.height
            );
        }

        let mut local = Bounds::default();
        let fragment = render_element(el, scene, &canvas_bg, opts.dark, &mut local);
        if fragment.is_empty() {
            continue;
        }

        let (cx, cy) = rotation_center(el);
        let mut scene_bounds = Bounds::default();
        scene_bounds.merge_transformed(&local, el.x, el.y, el.angle, cx, cy);
        bounds.merge(&scene_bounds);

        let mut clip = el
            .frame_id
            .as_deref()
            .and_then(|f| frame_clips.get(f))
            .map(|c| format!(r#" clip-path="url(#{c})""#))
            .unwrap_or_default();

        // Like Excalidraw, hide the part of an arrow that sits under its label.
        if let (Some(label), Some((x0, y0, x1, y1))) =
            (arrow_labels.get(el.id.as_str()), scene_bounds.get())
        {
            let id = format!("arrow-label-mask-{}", defs.len());
            let m = el.stroke_width + 1.0;
            let (w, h) = (x1 - x0 + 2.0 * m, y1 - y0 + 2.0 * m);
            let _ = write!(
                defs,
                r##"<mask id="{id}" maskUnits="userSpaceOnUse" x="{:.2}" y="{:.2}" width="{w:.2}" height="{h:.2}"><rect x="{:.2}" y="{:.2}" width="{w:.2}" height="{h:.2}" fill="#fff"/><rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" transform="rotate({:.4} {:.2} {:.2})" fill="#000"/></mask>"##,
                x0 - m,
                y0 - m,
                x0 - m,
                y0 - m,
                label.x,
                label.y,
                label.width,
                label.height,
                label.angle.to_degrees(),
                label.x + label.width / 2.0,
                label.y + label.height / 2.0
            );
            let _ = write!(clip, r#" mask="url(#{id})""#);
        }
        let opacity = if el.opacity < 100.0 {
            format!(r#" opacity="{:.2}""#, (el.opacity / 100.0).max(0.0))
        } else {
            String::new()
        };
        let _ = write!(
            body,
            r#"<g{clip}{opacity}><g transform="translate({:.2} {:.2}) rotate({:.4} {:.2} {:.2})">{fragment}</g></g>"#,
            el.x,
            el.y,
            el.angle.to_degrees(),
            cx,
            cy
        );
    }

    if opts.embed_fonts {
        let css = fonts::font_face_css(&used_font_chars(&elements));
        if !css.is_empty() {
            let _ = write!(defs, "<style>{css}</style>");
        }
    }

    let (min_x, min_y, max_x, max_y) = bounds.get().unwrap_or((0.0, 0.0, 0.0, 0.0));
    let width = (max_x - min_x + 2.0 * opts.padding).max(1.0).ceil();
    let height = (max_y - min_y + 2.0 * opts.padding).max(1.0).ceil();

    let mut doc = String::with_capacity(body.len() + defs.len() + 512);
    let scale = match opts.max_width {
        Some(max) if width * opts.scale > max => max / width,
        _ => opts.scale,
    };
    let out_width = (width * scale).round().max(1.0);
    let out_height = (height * scale).round().max(1.0);

    let _ = write!(
        doc,
        r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="{out_width}" height="{out_height}" viewBox="0 0 {width} {height}" preserveAspectRatio="none">"#
    );
    if !defs.is_empty() {
        let _ = write!(doc, "<defs>{defs}</defs>");
    }
    if opts.dark {
        let _ = write!(doc, r#"<g filter="{DARK_FILTER}">"#);
    }
    if let Some(bg) = &opts.background {
        let _ = write!(
            doc,
            r#"<rect width="{width}" height="{height}" fill="{}"/>"#,
            escape(bg)
        );
    }
    let _ = write!(
        doc,
        r#"<g transform="translate({:.2} {:.2})">{body}</g>"#,
        opts.padding - min_x,
        opts.padding - min_y
    );
    if opts.dark {
        doc.push_str("</g>");
    }
    doc.push_str("</svg>");

    doc
}

/// Characters drawn with each bundled font, keyed by font name.
fn used_font_chars<'a>(elements: &[&Element]) -> HashMap<&'a str, HashSet<char>> {
    let mut used: HashMap<&str, HashSet<char>> = HashMap::new();
    for el in elements {
        if el.kind != "text" || el.text.is_empty() || is_transparent(&el.stroke_color) {
            continue;
        }
        let chain = fonts::bundled_for(el.font_family as u32);
        for c in el.text.chars() {
            // The first font in the chain that has the glyph is the one drawn.
            if let Some(font) = chain.iter().find(|f| f.covers(c)).or(chain.first()) {
                used.entry(font.name).or_default().insert(c);
            }
        }
    }
    used
}

fn is_frame(el: &Element) -> bool {
    matches!(el.kind.as_str(), "frame" | "magicframe")
}

fn is_linear(el: &Element) -> bool {
    matches!(el.kind.as_str(), "line" | "arrow" | "freedraw")
}

/// Rotation center in element-local coordinates.
fn rotation_center(el: &Element) -> (f64, f64) {
    if is_linear(el) && !el.points.is_empty() {
        let (min_x, min_y, max_x, max_y) = points_bbox(&el.points);
        ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0)
    } else {
        (el.width / 2.0, el.height / 2.0)
    }
}

fn points_bbox(pts: &[[f64; 2]]) -> (f64, f64, f64, f64) {
    pts.iter().fold(
        (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
        |(a, b, c, d), p| (a.min(p[0]), b.min(p[1]), c.max(p[0]), d.max(p[1])),
    )
}

/// Renders one element in its local coordinate system (origin at `x, y`,
/// unrotated). Extends `local` with the drawn geometry.
fn render_element(
    el: &Element,
    scene: &Scene,
    canvas_bg: &str,
    dark: bool,
    local: &mut Bounds,
) -> String {
    let mut out = String::new();
    match el.kind.as_str() {
        "rectangle" | "diamond" | "ellipse" | "embeddable" | "iframe" | "stickynote" => {
            let d = shape_drawable(el);
            draw(&mut out, &d, &Style::outline(el), local);
        }
        "line" | "arrow" => render_linear(&mut out, el, canvas_bg, local),
        "freedraw" => render_freedraw(&mut out, el, local),
        "text" => {
            render_text(&mut out, el);
            local.add_rect(0.0, 0.0, el.width, el.height);
        }
        "image" => {
            render_image(&mut out, el, scene, dark);
            if !out.is_empty() {
                local.add_rect(0.0, 0.0, el.width, el.height);
            }
        }
        "frame" | "magicframe" => {
            let _ = write!(
                out,
                r#"<rect width="{:.2}" height="{:.2}" rx="8" fill="none" stroke="{FRAME_STROKE}" stroke-width="2"/>"#,
                el.width, el.height
            );
            let name = el.name.as_deref().unwrap_or("Frame");
            let _ = write!(
                out,
                r#"<text x="0" y="-6" font-family="sans-serif" font-size="{FRAME_NAME_SIZE}" fill="{FRAME_NAME_COLOR}">{}</text>"#,
                escape(name)
            );
            local.add_rect(
                0.0,
                -6.0 - FRAME_NAME_SIZE,
                el.width,
                el.height + 6.0 + FRAME_NAME_SIZE,
            );
        }
        _ => {}
    }
    out
}

// ---------------------------------------------------------------------------
// Rough options & styling
// ---------------------------------------------------------------------------

fn is_transparent(color: &str) -> bool {
    let c = color.trim();
    c.is_empty() || c.eq_ignore_ascii_case("transparent") || (c.len() == 9 && c.ends_with("00"))
}

/// Port of Excalidraw's `adjustRoughness`: small shapes get less roughness.
fn adjust_roughness(el: &Element) -> f64 {
    let max = el.width.abs().max(el.height.abs());
    let min = el.width.abs().min(el.height.abs());
    if (min >= 20.0 && max >= 50.0)
        || (min >= 15.0 && el.roundness.is_some())
        || (el.kind == "freedraw" && max >= 50.0)
    {
        return el.roughness;
    }
    (el.roughness / if max < 10.0 { 3.0 } else { 2.0 }).min(2.5)
}

fn fill_style(name: &str) -> FillStyle {
    match name {
        "solid" => FillStyle::Solid,
        "cross-hatch" => FillStyle::CrossHatch,
        "zigzag" => FillStyle::ZigZag,
        "zigzag-line" => FillStyle::ZigZagLine,
        "dots" => FillStyle::Dots,
        "dashed" => FillStyle::Dashed,
        _ => FillStyle::Hachure,
    }
}

/// roughr only needs to know *whether* a stroke/fill exists; actual colors are
/// written by [`draw`].
const MARKER: Srgba = Srgba::new(0.0, 0.0, 0.0, 1.0);

/// Port of Excalidraw's `generateRoughOptions`.
fn rough_options(el: &Element, continuous_path: bool, with_fill: bool) -> Options {
    let solid = el.stroke_style == "solid";
    let mut b = OptionsBuilder::default();
    b.seed(el.seed as u64)
        .stroke(MARKER)
        .stroke_width((el.stroke_width + if solid { 0.0 } else { 0.5 }) as f32)
        .fill_weight((el.stroke_width / 2.0) as f32)
        .hachure_gap((el.stroke_width * 4.0) as f32)
        .roughness(adjust_roughness(el) as f32)
        .disable_multi_stroke(!solid)
        .preserve_vertices(continuous_path || el.roughness < 2.0);
    if with_fill && !is_transparent(&el.background_color) {
        b.fill(MARKER).fill_style(fill_style(&el.fill_style));
    }
    if el.kind == "ellipse" {
        b.curve_fitting(1.0);
    }
    b.build().expect("valid rough options")
}

fn dash_array(el: &Element) -> Option<String> {
    let sw = el.stroke_width;
    match el.stroke_style.as_str() {
        "dashed" => Some(format!("8 {:.2}", 8.0 + sw)),
        "dotted" => Some(format!("1.5 {:.2}", 6.0 + sw)),
        _ => None,
    }
}

struct Style {
    stroke: Option<String>,
    stroke_width: f64,
    dash: Option<String>,
    fill: Option<String>,
    fill_weight: f64,
}

impl Style {
    fn outline(el: &Element) -> Self {
        let solid = el.stroke_style == "solid";
        Self {
            stroke: (!is_transparent(&el.stroke_color)).then(|| el.stroke_color.clone()),
            stroke_width: el.stroke_width + if solid { 0.0 } else { 0.5 },
            dash: dash_array(el),
            fill: (!is_transparent(&el.background_color)).then(|| el.background_color.clone()),
            fill_weight: el.stroke_width / 2.0,
        }
    }
}

fn ops_to_d(set: &OpSet<f64>, local: &mut Bounds) -> String {
    let mut d = String::with_capacity(set.ops.len() * 40);
    for op in &set.ops {
        let p = &op.data;
        match op.op {
            OpType::Move => {
                let _ = write!(d, "M{:.2} {:.2}", p[0], p[1]);
            }
            OpType::LineTo => {
                let _ = write!(d, "L{:.2} {:.2}", p[0], p[1]);
            }
            OpType::BCurveTo => {
                let _ = write!(
                    d,
                    "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                    p[0], p[1], p[2], p[3], p[4], p[5]
                );
            }
        }
        for [x, y] in p.as_chunks::<2>().0 {
            local.add(*x, *y);
        }
    }
    d
}

fn draw(out: &mut String, drawable: &Drawable<f64>, style: &Style, local: &mut Bounds) {
    for set in &drawable.sets {
        match set.op_set_type {
            OpSetType::Path => {
                let Some(stroke) = &style.stroke else {
                    continue;
                };
                let d = ops_to_d(set, local);
                let _ = write!(
                    out,
                    r#"<path d="{d}" fill="none" stroke="{}" stroke-width="{:.2}" stroke-linecap="round" stroke-linejoin="round""#,
                    escape(stroke),
                    style.stroke_width
                );
                if let Some(dash) = &style.dash {
                    let _ = write!(out, r#" stroke-dasharray="{dash}""#);
                }
                out.push_str("/>");
            }
            OpSetType::FillPath => {
                let Some(fill) = &style.fill else { continue };
                let d = ops_to_d(set, local);
                let _ = write!(
                    out,
                    r#"<path d="{d}" fill="{}" stroke="none"/>"#,
                    escape(fill)
                );
            }
            OpSetType::FillSketch => {
                let Some(fill) = &style.fill else { continue };
                let d = ops_to_d(set, local);
                let _ = write!(
                    out,
                    r#"<path d="{d}" fill="none" stroke="{}" stroke-width="{:.2}" stroke-linecap="round"/>"#,
                    escape(fill),
                    style.fill_weight
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

/// Port of Excalidraw's `getCornerRadius`.
fn corner_radius(x: f64, el: &Element) -> f64 {
    match el.roundness {
        Some(r) if r.kind == 1 || r.kind == 2 => x * 0.25,
        Some(r) if r.kind == 3 => {
            let fixed = r.value.unwrap_or(32.0);
            if x <= fixed / 0.25 { x * 0.25 } else { fixed }
        }
        _ => 0.0,
    }
}

fn shape_drawable(el: &Element) -> Drawable<f64> {
    let g = Generator::default();
    let (w, h) = (el.width, el.height);
    match el.kind.as_str() {
        "ellipse" => g.ellipse(
            w / 2.0,
            h / 2.0,
            w,
            h,
            &Some(rough_options(el, false, true)),
        ),
        "diamond" => {
            let (top_x, top_y) = ((w / 2.0).floor() + 1.0, 0.0);
            let (right_x, right_y) = (w, (h / 2.0).floor() + 1.0);
            let (bottom_x, bottom_y) = (top_x, h);
            let (left_x, left_y) = (0.0, right_y);
            if el.roundness.is_some() {
                let vr = corner_radius((top_x - left_x).abs(), el);
                let hr = corner_radius((right_y - top_y).abs(), el);
                let d = format!(
                    "M {} {} L {} {} C {rx} {ry}, {rx} {ry}, {} {} L {} {} C {bx} {by}, {bx} {by}, {} {} L {} {} C {lx} {ly}, {lx} {ly}, {} {} L {} {} C {tx} {ty}, {tx} {ty}, {} {}",
                    top_x + vr,
                    top_y + hr,
                    right_x - vr,
                    right_y - hr,
                    right_x - vr,
                    right_y + hr,
                    bottom_x + vr,
                    bottom_y - hr,
                    bottom_x - vr,
                    bottom_y - hr,
                    left_x + vr,
                    left_y + hr,
                    left_x + vr,
                    left_y - hr,
                    top_x - vr,
                    top_y + hr,
                    top_x + vr,
                    top_y + hr,
                    rx = right_x,
                    ry = right_y,
                    bx = bottom_x,
                    by = bottom_y,
                    lx = left_x,
                    ly = left_y,
                    tx = top_x,
                    ty = top_y,
                );
                g.path(d, &Some(rough_options(el, true, true)))
            } else {
                let pts = [
                    Point2D::new(top_x, top_y),
                    Point2D::new(right_x, right_y),
                    Point2D::new(bottom_x, bottom_y),
                    Point2D::new(left_x, left_y),
                ];
                g.polygon(&pts, &Some(rough_options(el, false, true)))
            }
        }
        // rectangle, embeddable, iframe
        _ => {
            if el.roundness.is_some() {
                let r = corner_radius(w.min(h), el);
                let d = format!(
                    "M {r} 0 L {} 0 Q {w} 0, {w} {r} L {w} {} Q {w} {h}, {} {h} L {r} {h} Q 0 {h}, 0 {} L 0 {r} Q 0 0, {r} 0",
                    w - r,
                    h - r,
                    w - r,
                    h - r
                );
                g.path(d, &Some(rough_options(el, true, true)))
            } else {
                g.rectangle(0.0, 0.0, w, h, &Some(rough_options(el, false, true)))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Lines & arrows
// ---------------------------------------------------------------------------

fn is_path_a_loop(pts: &[[f64; 2]]) -> bool {
    if pts.len() < 3 {
        return false;
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    (a[0] - b[0]).hypot(a[1] - b[1]) <= 8.0
}

/// Port of Excalidraw's `generateElbowArrowShape`.
fn elbow_path(pts: &[[f64; 2]], radius: f64) -> String {
    let horizontal = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).abs() >= (p[1] - q[1]).abs();
    let dist = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let mut d = format!("M {} {}", pts[0][0], pts[0][1]);
    for i in 1..pts.len().saturating_sub(1) {
        let (prev, p, next) = (pts[i - 1], pts[i], pts[i + 1]);
        let corner = radius.min(dist(p, next) / 2.0).min(dist(p, prev) / 2.0);
        let offset = |q: [f64; 2]| -> [f64; 2] {
            if horizontal(p, q) {
                [
                    if q[0] < p[0] {
                        p[0] - corner
                    } else {
                        p[0] + corner
                    },
                    p[1],
                ]
            } else {
                [
                    p[0],
                    if q[1] < p[1] {
                        p[1] - corner
                    } else {
                        p[1] + corner
                    },
                ]
            }
        };
        let (a, b) = (offset(prev), offset(next));
        let _ = write!(
            d,
            " L {} {} Q {} {}, {} {}",
            a[0], a[1], p[0], p[1], b[0], b[1]
        );
    }
    let last = pts[pts.len() - 1];
    let _ = write!(d, " L {} {}", last[0], last[1]);
    d
}

fn render_linear(out: &mut String, el: &Element, canvas_bg: &str, local: &mut Bounds) {
    if el.points.len() < 2 {
        return;
    }
    let g = Generator::default();
    let pts: Vec<Point2D<f64>> = el.points.iter().map(|p| Point2D::new(p[0], p[1])).collect();
    let closed = el.kind == "line" && is_path_a_loop(&el.points);

    let drawable = if el.kind == "arrow" && el.elbowed {
        g.path(
            elbow_path(&el.points, 16.0),
            &Some(rough_options(el, true, false)),
        )
    } else if el.roundness.is_none() {
        if closed {
            g.polygon(&pts, &Some(rough_options(el, false, true)))
        } else {
            g.linear_path(&pts, false, &Some(rough_options(el, false, false)))
        }
    } else {
        g.curve(&pts, &Some(rough_options(el, false, closed)))
    };

    let mut style = Style::outline(el);
    if !closed {
        style.fill = None;
    }
    draw(out, &drawable, &style, local);

    if el.kind != "arrow" {
        return;
    }
    let Some(path_set) = drawable
        .sets
        .iter()
        .find(|s| s.op_set_type == OpSetType::Path)
    else {
        return;
    };
    for (head, start) in [(&el.start_arrowhead, true), (&el.end_arrowhead, false)] {
        if let Some(head) = head {
            render_arrowhead(out, el, path_set, head, start, canvas_bg, local);
        }
    }
}

fn arrowhead_size(head: &str) -> f64 {
    match head {
        "arrow" => 25.0,
        "diamond" | "diamond_outline" => 12.0,
        h if h.starts_with("crowfoot") => 20.0,
        _ => 15.0,
    }
}

fn arrowhead_angle(head: &str) -> f64 {
    match head {
        "bar" => 90.0,
        "arrow" => 20.0,
        _ => 25.0,
    }
}

fn rotate(p: (f64, f64), c: (f64, f64), angle_deg: f64) -> (f64, f64) {
    let (s, co) = angle_deg.to_radians().sin_cos();
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    (c.0 + dx * co - dy * s, c.1 + dx * s + dy * co)
}

fn rotate_rad(p: (f64, f64), c: (f64, f64), angle: f64) -> (f64, f64) {
    rotate(p, c, angle.to_degrees())
}

/// Port of Excalidraw's `getArrowheadPoints`.
fn arrowhead_points(el: &Element, set: &OpSet<f64>, head: &str, start: bool) -> Option<Vec<f64>> {
    let ops = &set.ops;
    if ops.len() < 2 {
        return None;
    }
    let index = if start { 1 } else { ops.len() - 1 };
    let prev = &ops[index - 1].data;
    let p0 = match ops[index - 1].op {
        OpType::BCurveTo => (prev[4], prev[5]),
        _ => (prev[0], prev[1]),
    };
    let data = &ops[index].data;
    let (p1, p2, p3) = match ops[index].op {
        OpType::BCurveTo => ((data[0], data[1]), (data[2], data[3]), (data[4], data[5])),
        _ => (p0, (data[0], data[1]), (data[0], data[1])),
    };

    let eq = |t: f64, a: f64, b: f64, c: f64, d: f64| {
        (1.0 - t).powi(3) * d
            + 3.0 * t * (1.0 - t).powi(2) * c
            + 3.0 * t * t * (1.0 - t) * b
            + a * t.powi(3)
    };
    let (x2, y2) = if start { p0 } else { p3 };
    let (x1, y1) = (
        eq(0.3, p0.0, p1.0, p2.0, p3.0),
        eq(0.3, p0.1, p1.1, p2.1, p3.1),
    );

    let distance = (x2 - x1).hypot(y2 - y1);
    if distance == 0.0 {
        return None;
    }
    let (nx, ny) = ((x2 - x1) / distance, (y2 - y1) / distance);

    let pts = &el.points;
    let n = pts.len();
    let (c, p) = if start {
        (pts[0], pts[1])
    } else {
        (pts[n - 1], pts[n - 2])
    };
    let length = (c[0] - p[0]).hypot(c[1] - p[1]);

    let diamond = head == "diamond" || head == "diamond_outline";
    let min_size = arrowhead_size(head).min(length * if diamond { 0.25 } else { 0.5 });
    let (xs, ys) = (x2 - nx * min_size, y2 - ny * min_size);

    if matches!(head, "dot" | "circle" | "circle_outline") {
        let diameter = (ys - y2).hypot(xs - x2) + el.stroke_width - 2.0;
        return Some(vec![x2, y2, diameter]);
    }

    let angle = arrowhead_angle(head);
    if head == "crowfoot_many" || head == "crowfoot_one_or_many" {
        let (x3, y3) = rotate((x2, y2), (xs, ys), -angle);
        let (x4, y4) = rotate((x2, y2), (xs, ys), angle);
        return Some(vec![xs, ys, x3, y3, x4, y4]);
    }

    let (x3, y3) = rotate((xs, ys), (x2, y2), -angle);
    let (x4, y4) = rotate((xs, ys), (x2, y2), angle);

    if diamond {
        let (ox, oy) = if start {
            rotate_rad(
                (x2 + min_size * 2.0, y2),
                (x2, y2),
                (p[1] - y2).atan2(p[0] - x2),
            )
        } else {
            rotate_rad(
                (x2 - min_size * 2.0, y2),
                (x2, y2),
                (y2 - p[1]).atan2(x2 - p[0]),
            )
        };
        return Some(vec![x2, y2, x3, y3, ox, oy, x4, y4]);
    }

    Some(vec![x2, y2, x3, y3, x4, y4])
}

fn render_arrowhead(
    out: &mut String,
    el: &Element,
    set: &OpSet<f64>,
    head: &str,
    start: bool,
    canvas_bg: &str,
    local: &mut Bounds,
) {
    let Some(p) = arrowhead_points(el, set, head, start) else {
        return;
    };
    let g = Generator::default();
    let mut opts = rough_options(el, false, false);
    let roughness = opts.roughness.unwrap_or(0.0);
    let mut style = Style::outline(el);
    style.dash = None;

    let outline_fill = if head.ends_with("_outline") {
        canvas_bg
    } else {
        el.stroke_color.as_str()
    };
    let mut filled = |opts: &mut Options, max_roughness: f32| {
        opts.roughness = Some(roughness.min(max_roughness));
        opts.fill = Some(MARKER);
        opts.fill_style = Some(FillStyle::Solid);
        style.fill = Some(outline_fill.to_string());
    };

    let drawables = match head {
        "dot" | "circle" | "circle_outline" => {
            filled(&mut opts, 0.5);
            vec![g.circle(p[0], p[1], p[2], &Some(opts))]
        }
        "triangle" | "triangle_outline" => {
            filled(&mut opts, 1.0);
            let pts = [
                Point2D::new(p[0], p[1]),
                Point2D::new(p[2], p[3]),
                Point2D::new(p[4], p[5]),
                Point2D::new(p[0], p[1]),
            ];
            vec![g.polygon(&pts, &Some(opts))]
        }
        "diamond" | "diamond_outline" => {
            filled(&mut opts, 1.0);
            let pts = [
                Point2D::new(p[0], p[1]),
                Point2D::new(p[2], p[3]),
                Point2D::new(p[4], p[5]),
                Point2D::new(p[6], p[7]),
                Point2D::new(p[0], p[1]),
            ];
            vec![g.polygon(&pts, &Some(opts))]
        }
        _ => {
            if el.stroke_style == "dotted" {
                style.dash = Some("1.5 0.5".into());
            }
            opts.roughness = Some(roughness.min(1.0));
            let o = Some(opts);
            let mut v = Vec::new();
            if head == "crowfoot_one" || head == "crowfoot_one_or_many" {
                // Bar across the line, like the "bar" arrowhead.
                let bar = arrowhead_points(el, set, "bar", start).unwrap_or_else(|| p.clone());
                v.push(g.line(bar[2], bar[3], bar[4], bar[5], &o));
            }
            if head != "crowfoot_one" {
                v.push(g.line(p[2], p[3], p[0], p[1], &o));
                v.push(g.line(p[4], p[5], p[0], p[1], &o));
            }
            v
        }
    };
    for d in &drawables {
        draw(out, d, &style, local);
    }
}

// ---------------------------------------------------------------------------
// Freedraw
// ---------------------------------------------------------------------------

fn render_freedraw(out: &mut String, el: &Element, local: &mut Bounds) {
    // Excalidraw fills closed freedraw loops with a rough polygon.
    if is_path_a_loop(&el.points) && !is_transparent(&el.background_color) {
        let pts: Vec<Point2D<f64>> = el.points.iter().map(|p| Point2D::new(p[0], p[1])).collect();
        let mut opts = rough_options(el, false, true);
        opts.stroke = None;
        let d = Generator::default().polygon(&pts, &Some(opts));
        draw(out, &d, &Style::outline(el), local);
    }
    if is_transparent(&el.stroke_color) {
        return;
    }

    let input: Vec<InputPoint> = if el.points.is_empty() {
        vec![InputPoint::Array([0.0, 0.0], Some(0.5))]
    } else if el.simulate_pressure {
        el.points
            .iter()
            .map(|p| InputPoint::Array(*p, None))
            .collect()
    } else {
        el.points
            .iter()
            .enumerate()
            .map(|(i, p)| InputPoint::Array(*p, Some(el.pressures.get(i).copied().unwrap_or(0.5))))
            .collect()
    };
    let options = StrokeOptions {
        size: Some(el.stroke_width * 4.25),
        thinning: Some(0.6),
        smoothing: Some(0.5),
        streamline: Some(0.5),
        easing: Some(|t| (t * PI / 2.0).sin()),
        simulate_pressure: Some(el.simulate_pressure),
        last: Some(true),
        ..Default::default()
    };
    let outline = get_stroke(&input, &options);
    if outline.is_empty() {
        return;
    }

    // Excalidraw's `getSvgPathFromStroke`: quadratic curves through midpoints.
    let med = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let first = outline[0];
    let mut d = format!("M{:.2} {:.2}Q", first[0], first[1]);
    for (i, p) in outline.iter().enumerate() {
        let next = outline.get(i + 1).copied().unwrap_or(first);
        let m = med(*p, next);
        let _ = write!(d, "{:.2} {:.2} {:.2} {:.2} ", p[0], p[1], m[0], m[1]);
        local.add(p[0], p[1]);
    }
    let _ = write!(d, "L{:.2} {:.2}Z", first[0], first[1]);
    let _ = write!(
        out,
        r#"<path d="{d}" fill="{}" stroke="none"/>"#,
        escape(&el.stroke_color)
    );
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// (unitsPerEm, ascender, descender) from Excalidraw's `FONT_METRICS`.
fn font_metrics(id: u32) -> (f64, f64, f64) {
    match id {
        1 | 5 => (1000.0, 886.0, -374.0),
        3 => (2048.0, 1900.0, -480.0),
        6 => (1000.0, 1011.0, -353.0),
        7 => (1000.0, 923.0, -220.0),
        8 => (1000.0, 750.0, -250.0),
        9 => (2048.0, 1854.0, -434.0),
        _ => (2048.0, 1577.0, -471.0), // Helvetica
    }
}

fn default_line_height(id: u32) -> f64 {
    match id {
        2 => 1.15,
        3 => 1.2,
        _ => 1.25,
    }
}

fn render_text(out: &mut String, el: &Element) {
    if el.text.is_empty() || is_transparent(&el.stroke_color) {
        return;
    }
    let family = el.font_family as u32;
    let line_height_px = el.font_size
        * el.line_height
            .unwrap_or_else(|| default_line_height(family));
    let (upm, asc, desc) = font_metrics(family);
    let em = el.font_size / upm;
    let vertical_offset = em * asc + (line_height_px - em * asc + em * desc) / 2.0;
    let (anchor, x) = match el.text_align.as_str() {
        "center" => ("middle", el.width / 2.0),
        "right" => ("end", el.width),
        _ => ("start", 0.0),
    };
    let _ = write!(
        out,
        r#"<g font-family="{}" font-size="{:.2}" fill="{}" text-anchor="{anchor}" xml:space="preserve">"#,
        fonts::css_family(family),
        el.font_size,
        escape(&el.stroke_color)
    );
    for (i, line) in el.text.lines().enumerate() {
        let _ = write!(
            out,
            r#"<text x="{x:.2}" y="{:.2}">{}</text>"#,
            i as f64 * line_height_px + vertical_offset,
            escape(line)
        );
    }
    out.push_str("</g>");
}

// ---------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------

fn render_image(out: &mut String, el: &Element, scene: &Scene, dark: bool) {
    let Some(file) = el.file_id.as_ref().and_then(|id| scene.files.get(id)) else {
        return;
    };
    if file.data_url.is_empty() {
        return;
    }
    let (w, h) = (el.width, el.height);
    let [sx, sy] = el.scale.unwrap_or([1.0, 1.0]);
    let tx = if sx < 0.0 { w } else { 0.0 };
    let ty = if sy < 0.0 { h } else { 0.0 };

    // Undo the dark-mode inversion for raster images, as Excalidraw does.
    let is_svg = file.data_url.starts_with("data:image/svg");
    if dark && !is_svg {
        let _ = write!(out, r#"<g filter="{DARK_FILTER}">"#);
    }
    let _ = write!(
        out,
        r#"<g transform="translate({tx:.2} {ty:.2}) scale({sx} {sy})">"#
    );
    let href = escape(&file.data_url);
    match el.crop {
        Some(c) if c.width > 0.0 && c.height > 0.0 => {
            let _ = write!(
                out,
                r#"<svg width="{w:.2}" height="{h:.2}" viewBox="{} {} {} {}" preserveAspectRatio="none"><image width="{}" height="{}" href="{href}" preserveAspectRatio="none"/></svg>"#,
                c.x, c.y, c.width, c.height, c.natural_width, c.natural_height
            );
        }
        _ => {
            let _ = write!(
                out,
                r#"<image width="{w:.2}" height="{h:.2}" href="{href}" preserveAspectRatio="none"/>"#
            );
        }
    }
    out.push_str("</g>");
    if dark && !is_svg {
        out.push_str("</g>");
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

#[derive(Default, Clone, Copy)]
struct Bounds {
    b: Option<(f64, f64, f64, f64)>,
}

impl Bounds {
    fn add(&mut self, x: f64, y: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        self.b = Some(match self.b {
            None => (x, y, x, y),
            Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
        });
    }

    fn add_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.add(x, y);
        self.add(x + w, y + h);
    }

    fn get(&self) -> Option<(f64, f64, f64, f64)> {
        self.b
    }

    fn merge(&mut self, other: &Bounds) {
        if let Some((a, b, c, d)) = other.b {
            self.add(a, b);
            self.add(c, d);
        }
    }

    /// Merges element-local bounds after applying the element's transform.
    fn merge_transformed(&mut self, local: &Bounds, x: f64, y: f64, angle: f64, cx: f64, cy: f64) {
        let Some((a, b, c, d)) = local.b else { return };
        for (px, py) in [(a, b), (c, b), (c, d), (a, d)] {
            let (rx, ry) = rotate_rad((px, py), (cx, cy), angle);
            self.add(rx + x, ry + y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roughr::core::Op;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    fn opts() -> RenderOptions {
        RenderOptions {
            padding: 10.0,
            background: Some("#ffffff".into()),
            dark: false,
            scale: 1.0,
            max_width: None,
            embed_fonts: false,
        }
    }

    fn render_json(json: &str, render_opts: &RenderOptions) -> String {
        render(&crate::scene::parse(json).unwrap(), render_opts)
    }

    /// Value of attribute `name` on the root `<svg>` element.
    fn root_attr(doc: &str, name: &str) -> String {
        let root = &doc[..doc.find('>').unwrap()];
        let start = root.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        root[start..].split('"').next().unwrap().to_string()
    }

    /// A straight path from (0, 0) to (`len`, 0), shaped like roughr output.
    fn straight_set(len: f64) -> OpSet<f64> {
        OpSet {
            op_set_type: OpSetType::Path,
            ops: vec![
                Op {
                    op: OpType::Move,
                    data: vec![0.0, 0.0],
                },
                Op {
                    op: OpType::BCurveTo,
                    data: vec![len / 3.0, 0.0, len * 2.0 / 3.0, 0.0, len, 0.0],
                },
            ],
            size: None,
            path: None,
        }
    }

    fn arrow(len: f64) -> Element {
        Element {
            kind: "arrow".into(),
            width: len,
            points: vec![[0.0, 0.0], [len, 0.0]],
            ..Default::default()
        }
    }

    const RECT_200X100: &str =
        r#"{"elements":[{"type":"rectangle","x":0,"y":0,"width":200,"height":100,"roughness":0}]}"#;

    // --- helpers -------------------------------------------------------------

    #[test]
    fn corner_radius_follows_roundness_type() {
        let with = |kind, value| Element {
            roundness: Some(crate::scene::Roundness { kind, value }),
            ..Default::default()
        };
        assert_eq!(corner_radius(100.0, &Element::default()), 0.0);
        assert_eq!(corner_radius(100.0, &with(1, None)), 25.0);
        assert_eq!(corner_radius(100.0, &with(2, None)), 25.0);
        // Adaptive: proportional below the cutoff (32 / 0.25 = 128), fixed above.
        assert_eq!(corner_radius(100.0, &with(3, None)), 25.0);
        assert_eq!(corner_radius(400.0, &with(3, None)), 32.0);
        assert_eq!(corner_radius(400.0, &with(3, Some(10.0))), 10.0);
    }

    #[test]
    fn adjust_roughness_reduces_small_shapes_only() {
        let shape = |w, h| Element {
            width: w,
            height: h,
            roughness: 2.0,
            ..Default::default()
        };
        assert_eq!(adjust_roughness(&shape(100.0, 100.0)), 2.0);
        assert_eq!(adjust_roughness(&shape(30.0, 30.0)), 1.0);
        assert!(close(adjust_roughness(&shape(5.0, 5.0)), 2.0 / 3.0));
    }

    #[test]
    fn is_transparent_detects_invisible_colors() {
        assert!(is_transparent("transparent"));
        assert!(is_transparent(""));
        assert!(is_transparent("#ff000000"));
        assert!(!is_transparent("#ff0000"));
        assert!(!is_transparent("#ff0000ff"));
    }

    #[test]
    fn escape_handles_xml_specials() {
        assert_eq!(escape(r#"a<b & "c">"#), "a&lt;b &amp; &quot;c&quot;&gt;");
    }

    #[test]
    fn is_path_a_loop_needs_three_points_and_close_ends() {
        assert!(is_path_a_loop(&[[0.0, 0.0], [50.0, 0.0], [5.0, 5.0]]));
        assert!(!is_path_a_loop(&[[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]]));
        assert!(!is_path_a_loop(&[[0.0, 0.0], [1.0, 1.0]]));
    }

    #[test]
    fn elbow_path_rounds_corners() {
        assert_eq!(
            elbow_path(&[[0.0, 0.0], [100.0, 0.0]], 16.0),
            "M 0 0 L 100 0"
        );
        assert_eq!(
            elbow_path(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]], 16.0),
            "M 0 0 L 84 0 Q 100 0, 100 16 L 100 100"
        );
        // The radius is capped at half the shorter adjacent segment.
        assert_eq!(
            elbow_path(&[[0.0, 0.0], [10.0, 0.0], [10.0, 100.0]], 16.0),
            "M 0 0 L 5 0 Q 10 0, 10 5 L 10 100"
        );
    }

    // --- arrowheads ----------------------------------------------------------

    #[test]
    fn arrowhead_arrow_at_end() {
        let p = arrowhead_points(&arrow(100.0), &straight_set(100.0), "arrow", false).unwrap();
        let (dx, dy) = (
            25.0 * 20f64.to_radians().cos(),
            25.0 * 20f64.to_radians().sin(),
        );
        assert!(
            close(p[0], 100.0) && close(p[1], 0.0),
            "tip at the end point"
        );
        assert!(close(p[2], 100.0 - dx) && close(p[3], dy));
        assert!(close(p[4], 100.0 - dx) && close(p[5], -dy));
    }

    #[test]
    fn arrowhead_arrow_at_start_points_backwards() {
        let p = arrowhead_points(&arrow(100.0), &straight_set(100.0), "arrow", true).unwrap();
        assert!(
            close(p[0], 0.0) && close(p[1], 0.0),
            "tip at the start point"
        );
        assert!(p[2] > 0.0 && p[4] > 0.0, "barbs trail into the line");
    }

    #[test]
    fn arrowhead_shrinks_on_short_segments() {
        // Size is capped at half the last segment: min(25, 20 * 0.5) = 10.
        let p = arrowhead_points(&arrow(20.0), &straight_set(20.0), "arrow", false).unwrap();
        assert!(close(p[2], 20.0 - 10.0 * 20f64.to_radians().cos()));
    }

    #[test]
    fn arrowhead_dot_returns_diameter() {
        let p = arrowhead_points(&arrow(100.0), &straight_set(100.0), "dot", false).unwrap();
        // 15 (dot size) + stroke width (1) - 2
        assert_eq!(p.len(), 3);
        assert!(close(p[2], 14.0));
    }

    #[test]
    fn arrowhead_diamond_has_opposite_point() {
        let p = arrowhead_points(&arrow(100.0), &straight_set(100.0), "diamond", false).unwrap();
        assert_eq!(p.len(), 8);
        // Opposite point is 2 * 12 behind the tip.
        assert!(close(p[4], 76.0) && close(p[5], 0.0));
    }

    #[test]
    fn arrowhead_bar_is_perpendicular() {
        let p = arrowhead_points(&arrow(100.0), &straight_set(100.0), "bar", false).unwrap();
        assert!(close(p[2], 100.0) && close(p[4], 100.0));
        assert!(close(p[3], -p[5]));
    }

    // --- bounds --------------------------------------------------------------

    #[test]
    fn bounds_apply_rotation() {
        let mut local = Bounds::default();
        local.add_rect(0.0, 0.0, 100.0, 20.0);
        let mut b = Bounds::default();
        b.merge_transformed(&local, 0.0, 0.0, PI / 2.0, 50.0, 10.0);
        let (x0, y0, x1, y1) = b.get().unwrap();
        assert!(close(x1 - x0, 20.0) && close(y1 - y0, 100.0));
    }

    // --- render --------------------------------------------------------------

    #[test]
    fn empty_scene_is_just_padding() {
        let doc = render_json(r#"{"elements":[]}"#, &opts());
        assert_eq!(root_attr(&doc, "width"), "20");
        assert_eq!(root_attr(&doc, "height"), "20");
    }

    #[test]
    fn deleted_elements_are_skipped() {
        let deleted =
            r#"{"elements":[{"type":"rectangle","width":100,"height":100,"isDeleted":true}]}"#;
        assert_eq!(
            render_json(deleted, &opts()),
            render_json(r#"{"elements":[]}"#, &opts())
        );
    }

    #[test]
    fn size_is_drawing_plus_padding() {
        let doc = render_json(RECT_200X100, &opts());
        assert_eq!(root_attr(&doc, "width"), "220");
        assert_eq!(root_attr(&doc, "height"), "120");
        assert_eq!(root_attr(&doc, "viewBox"), "0 0 220 120");
    }

    #[test]
    fn scale_and_max_width() {
        let size = |scale, max_width| {
            let doc = render_json(
                RECT_200X100,
                &RenderOptions {
                    scale,
                    max_width,
                    ..opts()
                },
            );
            (root_attr(&doc, "width"), root_attr(&doc, "height"))
        };
        assert_eq!(size(2.0, None), ("440".into(), "240".into()));
        assert_eq!(size(1.0, Some(110.0)), ("110".into(), "60".into()));
        // Applied after scale.
        assert_eq!(size(2.0, Some(330.0)), ("330".into(), "180".into()));
        // Never enlarges.
        assert_eq!(size(1.0, Some(1000.0)), ("220".into(), "120".into()));
    }

    #[test]
    fn background_and_dark_mode() {
        let doc = render_json(RECT_200X100, &opts());
        assert!(doc.contains(r##"fill="#ffffff""##));
        assert!(!doc.contains(DARK_FILTER));

        let doc = render_json(
            RECT_200X100,
            &RenderOptions {
                background: None,
                dark: true,
                ..opts()
            },
        );
        assert!(!doc.contains(r##"fill="#ffffff""##));
        assert!(doc.contains(DARK_FILTER));
    }

    #[test]
    fn opacity_is_applied() {
        let json = r#"{"elements":[{"type":"rectangle","width":10,"height":10,"opacity":50}]}"#;
        assert!(render_json(json, &opts()).contains(r#"opacity="0.50""#));
    }

    #[test]
    fn text_lines_are_escaped_and_positioned() {
        let json = r#"{"elements":[{"type":"text","width":100,"height":50,"text":"a<b\n& c",
            "fontSize":20,"fontFamily":5,"lineHeight":1.25,"textAlign":"center"}]}"#;
        let doc = render_json(json, &opts());
        // Baseline from Excalifont metrics: 0.02 * 886 + (25 - 17.72 - 7.48) / 2
        assert!(
            doc.contains(r#"<text x="50.00" y="17.62">a&lt;b</text>"#),
            "{doc}"
        );
        assert!(doc.contains(r#"<text x="50.00" y="42.62">&amp; c</text>"#));
        assert!(doc.contains(r#"text-anchor="middle""#));
    }

    #[test]
    fn frame_children_are_clipped() {
        let json = r#"{"elements":[
            {"type":"frame","id":"f","width":100,"height":100},
            {"type":"rectangle","id":"r","x":50,"y":50,"width":100,"height":100,"frameId":"f"}]}"#;
        let doc = render_json(json, &opts());
        assert!(doc.contains(r#"<clipPath id="frame-clip-0">"#));
        assert!(doc.contains(r#"clip-path="url(#frame-clip-0)""#));
    }

    #[test]
    fn arrow_labels_mask_the_arrow() {
        let json = r#"{"elements":[
            {"type":"arrow","id":"a","width":200,"points":[[0,0],[200,0]]},
            {"type":"text","id":"t","x":80,"y":-10,"width":40,"height":20,"text":"hi","containerId":"a"}]}"#;
        let doc = render_json(json, &opts());
        assert!(doc.contains(r#"<mask id="arrow-label-mask-"#));
        assert!(doc.contains(r#"mask="url(#arrow-label-mask-"#));
    }

    #[test]
    fn fonts_are_embedded_only_when_requested_and_used() {
        let json = r#"{"elements":[{"type":"text","width":100,"height":25,"text":"hello","fontFamily":5}]}"#;
        assert!(!render_json(json, &opts()).contains("@font-face"));

        let doc = render_json(
            json,
            &RenderOptions {
                embed_fonts: true,
                ..opts()
            },
        );
        assert!(doc.contains(r#"font-family:"Excalifont""#));
        // Virgil is only a fallback and Excalifont covers every character.
        assert!(!doc.contains(r#"font-family:"Virgil""#));
    }

    #[test]
    fn used_font_chars_skips_invisible_text() {
        let scene = crate::scene::parse(
            r#"{"elements":[
                {"type":"text","text":"ab","fontFamily":5},
                {"type":"text","text":"zz","fontFamily":5,"strokeColor":"transparent"},
                {"type":"text","text":"cd","fontFamily":2}]}"#,
        )
        .unwrap();
        let elements: Vec<&Element> = scene.elements.iter().collect();
        let used = used_font_chars(&elements);
        assert_eq!(used.len(), 1);
        assert_eq!(used["Excalifont"], HashSet::from(['a', 'b']));
    }

    #[test]
    fn output_is_deterministic() {
        let json = include_str!("../tests/fixtures/shapes.excalidraw");
        assert_eq!(render_json(json, &opts()), render_json(json, &opts()));
    }
}
