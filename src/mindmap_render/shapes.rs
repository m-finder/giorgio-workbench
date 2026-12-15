use super::patterned_polyline;
use crate::mindmap_theme::MindMapStyle::{self, *};
use crate::model::MindMapLinePattern;
use cpui::{Color, FillRule, LineCap, LineJoin, Painter, Path, Rect, StrokeStyle};

type Point = (f32, f32);

pub fn paint_shape_preview(p: &mut Painter<'_>, style: MindMapStyle, centre: Point, scale: f32) {
    let (w, h) = match style {
        Circle => (25.0, 25.0),
        Ellipse | Diamond => (31.0, 25.0),
        Capsule | Parallelogram | Hexagon => (31.0, 22.0),
        VerticalHexagon | Barrel | Stack => (29.0, 24.0),
        Drop => (24.0, 24.0),
        Shield => (22.0, 25.0),
        Heart | Star | Gem => (27.0, 24.0),
        Cloud => (29.0, 22.0),
        AngleBrackets => (28.0, 14.0),
        DoubleAngleBrackets => (29.0, 13.0),
        LeftArrow | RightArrow => (28.0, 23.0),
        _ => (27.0, 22.0),
    };
    let (w, h) = (w * scale, h * scale);
    let rect = Rect::new(centre.0 - w / 2.0, centre.1 - h / 2.0, w, h);
    let width = (1.75 * scale).max(1.25);
    let color = p.theme().foreground;
    match style {
        Underline | DoubleUnderline => {
            let gap = if style == DoubleUnderline { 2.0 * width } else { 0.0 };
            underline(
                p,
                style,
                rect.inset(0.0, (h - gap - width) / 2.0),
                width,
                color,
                MindMapLinePattern::Solid,
            );
        }
        Square | Rounded | Capsule | Accent | Outline | Minimal => {
            let mut path = Path::new();
            if style == Minimal {
                path.move_to(rect.x + w * 0.15, rect.y).line_to(rect.right() - w * 0.15, rect.y)
                    .move_to(centre.0, rect.y).line_to(centre.0, rect.bottom())
                    .move_to(centre.0 - w * 0.17, rect.bottom()).line_to(centre.0 + w * 0.17, rect.bottom());
            } else {
                let radius = match style {
                    Square => 3.0 * scale,
                    Capsule => h / 2.0,
                    _ => 5.0 * scale,
                };
                path.rounded_rect(rect, radius);
                if style == Accent {
                    path.rounded_rect(Rect::new(rect.x + width, rect.y, w - width, h), radius);
                } else if style == Outline {
                    path.rounded_rect(rect.inset(4.0 * scale, 4.0 * scale), 2.0 * scale);
                }
            }
            p.stroke_path(&path, StrokeStyle::new(width).cap(LineCap::Round), color);
        }
        _ => paint_shape(p, style, rect, None, color, width, MindMapLinePattern::Solid),
    }
}

pub(super) fn underline(
    p: &mut Painter<'_>,
    style: MindMapStyle,
    rect: Rect,
    width: f32,
    ink: Color,
    pattern: MindMapLinePattern,
) {
    let y = rect.bottom() - width / 2.0;
    super::patterned_line(p, (rect.x, y), (rect.right(), y), width, ink, pattern);
    if style == DoubleUnderline {
        let y = y - 2.0 * width;
        super::patterned_line(p, (rect.x, y), (rect.right(), y), width, ink, pattern);
    }
}

pub(super) fn text_bounds(style: MindMapStyle, rect: Rect, zoom: f32) -> Rect {
    let (left, right, shift) = match style {
        Circle => (0.055, 0.055, 0.0),
        Diamond => (0.21, 0.21, 0.0),
        Parallelogram | Hexagon | Drop | DoubleAngleBrackets => (0.17, 0.17, 0.0),
        Heart => (0.17, 0.17, -0.04),
        Cloud => (0.12, 0.12, 0.14),
        Star => (0.26, 0.26, 0.04),
        Gem => (0.20, 0.20, -0.08),
        Shield => (0.14, 0.14, -0.03),
        LeftArrow => (0.21, 0.07, 0.0),
        RightArrow | Tag => (0.07, 0.21, 0.0),
        Ribbon => (0.26, 0.07, 0.0),
        Page => (0.08, 0.16, 0.0),
        Stack => (0.08, 0.15, -0.08),
        AngleBrackets | SquareBrackets => (0.12, 0.12, 0.0),
        _ => return rect.inset(11.0 * zoom, 0.0),
    };
    Rect::new(
        rect.x + left * rect.w,
        rect.y + shift * rect.h,
        rect.w * (1.0 - left - right),
        rect.h,
    )
}

fn curve(points: &mut Vec<Point>, a: Point, b: Point, end: Point) {
    let start = points[points.len() - 1];
    for step in 1..=16 {
        let t = step as f32 / 16.0;
        let s = 1.0 - t;
        let value = |x: f32, u: f32, v: f32, y: f32| {
            s * s * s * x + 3.0 * s * t * (s * u + t * v) + t * t * t * y
        };
        points.push((value(start.0, a.0, b.0, end.0), value(start.1, a.1, b.1, end.1)));
    }
}

pub(super) fn paint_shape(
    p: &mut Painter<'_>,
    style: MindMapStyle,
    rect: Rect,
    fill: Option<Color>,
    ink: Color,
    width: f32,
    pattern: MindMapLinePattern,
) {
    let preview = fill.is_none();
    let inset = if preview || pattern == MindMapLinePattern::None {
        0.0
    } else {
        width / 2.0
    };
    let rect = rect.inset(inset, inset);
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let point = |x: f32, y: f32| (rect.x + rect.w * x, rect.y + rect.h * y);
    let mut draw = |points: &[Point], closed: bool| {
        let mut path = Path::new();
        path.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            path.line_to(x, y);
        }
        if closed {
            path.close();
            if let Some(color) = fill {
                p.fill_path(&path, FillRule::NonZero, color);
            }
        }
        match pattern {
            MindMapLinePattern::None if closed => (),
            MindMapLinePattern::Solid | MindMapLinePattern::None => {
                p.stroke_path(
                    &path,
                    StrokeStyle::new(width).join(LineJoin::Round).cap(LineCap::Round),
                    ink,
                );
            }
            _ if closed => {
                let mut outline = points.to_vec();
                outline.push(points[0]);
                patterned_polyline(p, &outline, width, ink, pattern);
            }
            _ => patterned_polyline(p, points, width, ink, pattern),
        }
    };
    let mut points = Vec::new();
    match style {
        Circle | Ellipse => {
            for i in 0..64 {
                let angle = i as f32 * std::f32::consts::TAU / 64.0;
                points.push(point(0.5 + 0.5 * angle.cos(), 0.5 + 0.5 * angle.sin()));
            }
        }
        Diamond => points.extend([point(0.5, 0.0), point(1.0, 0.5), point(0.5, 1.0), point(0.0, 0.5)]),
        Parallelogram => points.extend([point(0.22, 0.0), point(1.0, 0.0), point(0.78, 1.0), point(0.0, 1.0)]),
        Hexagon => points.extend([
            point(0.24, 0.0), point(0.76, 0.0), point(1.0, 0.5),
            point(0.76, 1.0), point(0.24, 1.0), point(0.0, 0.5),
        ]),
        VerticalHexagon => points.extend([
            point(0.5, 0.0), point(1.0, 0.24), point(1.0, 0.76),
            point(0.5, 1.0), point(0.0, 0.76), point(0.0, 0.24),
        ]),
        Barrel => {
            points.push(point(0.0, 0.24));
            curve(&mut points, point(0.30, -0.08), point(0.70, -0.08), point(1.0, 0.24));
            points.push(point(1.0, 0.76));
            curve(&mut points, point(0.70, 1.08), point(0.30, 1.08), point(0.0, 0.76));
        }
        Heart => {
            points.push(point(0.5, 0.20));
            curve(&mut points, point(0.29, -0.18), point(0.0, 0.02), point(0.0, 0.32));
            curve(&mut points, point(0.0, 0.64), point(0.20, 0.85), point(0.5, 1.0));
            curve(&mut points, point(0.80, 0.85), point(1.0, 0.64), point(1.0, 0.32));
            curve(&mut points, point(1.0, 0.02), point(0.71, -0.18), point(0.5, 0.20));
        }
        Cloud => {
            points.push(point(0.28, 1.0));
            curve(&mut points, point(-0.1, 1.0), point(-0.1, 0.30), point(0.29, 0.30));
            curve(&mut points, point(0.35, -0.13), point(0.78, -0.12), point(0.79, 0.39));
            curve(&mut points, point(1.08, 0.41), point(1.08, 1.0), point(0.76, 1.0));
        }
        Star => points.extend([
            point(0.5, 0.0), point(0.66, 0.32), point(1.0, 0.37), point(0.76, 0.63),
            point(0.83, 1.0), point(0.5, 0.83), point(0.17, 1.0), point(0.24, 0.63),
            point(0.0, 0.37), point(0.34, 0.32),
        ]),
        Drop => {
            points.extend([point(1.0, 0.0), point(0.5, 0.0)]);
            curve(&mut points, point(-0.17, 0.0), point(-0.17, 1.0), point(0.5, 1.0));
            curve(&mut points, point(0.81, 1.0), point(1.0, 0.81), point(1.0, 0.5));
        }
        Gem => points.extend([
            point(0.25, 0.0), point(0.75, 0.0), point(1.0, 0.36),
            point(0.5, 1.0), point(0.0, 0.36),
        ]),
        Shield => {
            points.push(point(0.5, 0.0));
            curve(&mut points, point(0.64, 0.11), point(0.82, 0.18), point(1.0, 0.23));
            curve(&mut points, point(1.0, 0.63), point(0.80, 0.95), point(0.5, 1.0));
            curve(&mut points, point(0.20, 0.95), point(0.0, 0.63), point(0.0, 0.23));
            curve(&mut points, point(0.18, 0.18), point(0.36, 0.11), point(0.5, 0.0));
        }
        LeftArrow | RightArrow => {
            let arrow = |x: f32, y| point(if style == LeftArrow { 1.0 - x } else { x }, y);
            let tip = if preview { 0.54 } else { 0.78 };
            let edge = if preview { 0.28 } else { 0.18 };
            points.extend([
                arrow(0.0, edge), arrow(tip, edge), arrow(tip, 0.0), arrow(1.0, 0.5),
                arrow(tip, 1.0), arrow(tip, 1.0 - edge), arrow(0.0, 1.0 - edge),
            ]);
        }
        Tag => points.extend([
            point(0.0, 0.0), point(0.70, 0.0), point(1.0, 0.5), point(0.70, 1.0), point(0.0, 1.0),
        ]),
        Ribbon => points.extend([
            point(0.0, 0.0), point(1.0, 0.0), point(1.0, 1.0), point(0.0, 1.0), point(0.23, 0.5),
        ]),
        Page => {
            let fold = 1.0 - 0.4 * rect.h / rect.w;
            let rx = 0.14 * rect.h / rect.w;
            points.extend([point(rx, 0.0), point(fold, 0.0), point(1.0, 0.4), point(1.0, 0.86)]);
            curve(&mut points, point(1.0, 0.94), point(1.0, 1.0), point(1.0 - rx, 1.0));
            points.push(point(rx, 1.0));
            curve(&mut points, point(0.0, 1.0), point(0.0, 0.94), point(0.0, 0.86));
            points.push(point(0.0, 0.14));
            curve(&mut points, point(0.0, 0.06), point(0.0, 0.0), point(rx, 0.0));
            draw(&points, true);
            points.clear();
            points.extend([point(fold, 0.0), point(fold, 0.28)]);
            curve(&mut points, point(fold, 0.4), point(fold, 0.4), point(fold + rx, 0.4));
            points.push(point(1.0, 0.4));
            draw(&points, false);
            return;
        }
        Stack => {
            let dx = rect.h * 0.19 / rect.w;
            let dy = 0.19;
            let radius = 0.13;
            let rx = radius * rect.h / rect.w;
            let (r, b) = (1.0 - dx, 1.0 - dy);
            points.extend([point(r, dy), point(1.0 - rx, dy)]);
            curve(&mut points, point(1.0, dy), point(1.0, dy), point(1.0, dy + radius));
            points.push(point(1.0, 1.0 - radius));
            curve(&mut points, point(1.0, 1.0), point(1.0, 1.0), point(1.0 - rx, 1.0));
            points.push(point(dx + rx, 1.0));
            curve(&mut points, point(dx, 1.0), point(dx, 1.0), point(dx, 1.0 - radius));
            points.push(point(dx, b));
            draw(&points, false);
            points.clear();
            points.extend([point(rx, 0.0), point(r - rx, 0.0)]);
            curve(&mut points, point(r, 0.0), point(r, 0.0), point(r, radius));
            points.push(point(r, b - radius));
            curve(&mut points, point(r, b), point(r, b), point(r - rx, b));
            points.push(point(rx, b));
            curve(&mut points, point(0.0, b), point(0.0, b), point(0.0, b - radius));
            points.push(point(0.0, radius));
            curve(&mut points, point(0.0, 0.0), point(0.0, 0.0), point(rx, 0.0));
        }
        AngleBrackets | DoubleAngleBrackets | SquareBrackets => {
            for (x, direction) in [(0.0, 1.0), (1.0, -1.0)] {
                let depth = if preview { 0.24 } else { 0.09 };
                if style == SquareBrackets {
                    let end = x + direction * depth * 0.75;
                    draw(&[point(end, 0.0), point(x, 0.0), point(x, 1.0), point(end, 1.0)], false);
                } else {
                    let count = if style == DoubleAngleBrackets { 2 } else { 1 };
                    let step = depth / count as f32;
                    for i in 0..count {
                        let start = x + i as f32 * step * direction * 1.25;
                        let end = start + step * direction;
                        draw(&[point(end, 0.0), point(start, 0.5), point(end, 1.0)], false);
                    }
                }
            }
            return;
        }
        _ => return,
    }
    draw(&points, true);
}
