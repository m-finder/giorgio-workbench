use crate::mindmap_render::{
    branch_shape_points, paint_line_end, paint_node_with_style, parse_map_color, patterned_polyline,
    styled_node_appearance, NodeAppearance,
};
use crate::mindmap_theme::{MindMapPalette, MindMapStyle};
use crate::model::{
    MindMapLayout, MindMapLineEnd, MindMapLinePattern, MindMapLineStyle, MindMapLineWidth,
    MindNode, MindNodeTextAlign, MindNodeTextStyle,
};
use cpui::{Color, FillRule, LineCap, LineJoin, Painter, Path, Rect, StrokeStyle, Theme};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct CanvasNodeStyle {
    pub shape: Option<MindMapStyle>,
    pub color: Option<String>,
    pub no_fill: bool,
    pub border_color: Option<String>,
    pub text_style: MindNodeTextStyle,
}

impl Default for CanvasNodeStyle {
    fn default() -> Self {
        Self {
            shape: None,
            color: None,
            no_fill: false,
            border_color: None,
            text_style: MindNodeTextStyle {
                font_size: 13.0,
                align: MindNodeTextAlign::Left,
                ..MindNodeTextStyle::default()
            },
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CanvasPenStyle {
    pub width: MindMapLineWidth,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct CanvasStyle {
    pub palette: MindMapPalette,
    pub node: CanvasNodeStyle,
    pub group: CanvasNodeStyle,
    pub line_style: MindMapLineStyle,
    #[serde(skip)]
    pub force_straight: bool,
    pub line_pattern: MindMapLinePattern,
    pub line_width: MindMapLineWidth,
    pub line_end: MindMapLineEnd,
    pub line_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pen: Option<CanvasPenStyle>,
    pub hide_grid: bool,
}

impl Default for CanvasStyle {
    fn default() -> Self {
        Self {
            palette: MindMapPalette::default(),
            node: CanvasNodeStyle::default(),
            group: CanvasNodeStyle::default(),
            line_style: MindMapLineStyle::default(),
            force_straight: false,
            line_pattern: MindMapLinePattern::default(),
            line_width: MindMapLineWidth::default(),
            line_end: MindMapLineEnd::Arrow,
            line_color: None,
            pen: None,
            hide_grid: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct CanvasEdgeStyle {
    pub line_style: MindMapLineStyle,
    pub line_pattern: MindMapLinePattern,
    pub line_width: MindMapLineWidth,
    pub line_end: MindMapLineEnd,
    pub line_color: Option<String>,
}

impl Default for CanvasEdgeStyle {
    fn default() -> Self {
        Self {
            line_style: MindMapLineStyle::default(),
            line_pattern: MindMapLinePattern::default(),
            line_width: MindMapLineWidth::default(),
            line_end: MindMapLineEnd::Arrow,
            line_color: None,
        }
    }
}

pub fn visible_segment(from: (f32, f32), to: (f32, f32), w: f32, h: f32) -> bool {
    from.0.max(to.0) >= 0.0
        && from.1.max(to.1) >= 0.0
        && from.0.min(to.0) <= w
        && from.1.min(to.1) <= h
}

pub fn paint_canvas_strokes(
    p: &mut Painter<'_>,
    strokes: &[Vec<[f32; 2]>],
    origin: [f32; 2],
    zoom: f32,
    style: &CanvasStyle,
    selected: &BTreeSet<usize>,
    preview: Option<(usize, [f32; 2])>,
) {
    let (w, h) = p.size();
    let color = parse_map_color(style.pen_color(), p.theme().foreground);
    let width = style.pen_width().width() * zoom;
    for (index, stroke) in strokes.iter().enumerate() {
        let selected = selected.contains(&index);
        let position = |i: usize| {
            let [x, y] = preview
                .filter(|(index, _)| selected && *index == i)
                .map_or(stroke[i], |(_, point)| point);
            (origin[0] + x * zoom, origin[1] + y * zoom)
        };
        let color = if selected { p.theme().accent } else { color };
        let width = if selected { (width + 2.0).max(3.0) } else { width };
        if stroke.len() == 1 {
            let (x, y) = position(0);
            p.rounded(
                Rect::new(x - width / 2.0, y - width / 2.0, width, width),
                width / 2.0,
                color,
            );
        }
        for i in 1..stroke.len() {
            let (from, to) = (position(i - 1), position(i));
            if visible_segment(from, to, w, h) {
                p.line(from, to, width, color);
            }
        }
    }
}

pub fn paint_canvas_group(
    painter: &mut Painter<'_>,
    node: &MindNode,
    rect: Rect,
    zoom: f32,
    selected: bool,
    appearance: NodeAppearance,
) {
    let mut path = Path::new();
    path.rounded_rect(rect, 8.0 * zoom);
    if !node.no_fill {
        painter.fill_path(&path, FillRule::NonZero, appearance.fill);
    }
    let border = if selected {
        painter.theme().accent
    } else {
        parse_map_color(node.border_color.as_deref(), appearance.ink)
    };
    painter.stroke_path(&path, StrokeStyle::new(1.0), border);
}

/// Paints a card without filling its background when its fill is disabled.
pub fn paint_canvas_node(
    painter: &mut Painter<'_>,
    node: &MindNode,
    rect: Rect,
    zoom: f32,
    selected: bool,
    appearance: NodeAppearance,
) {
    if !node.no_fill
        || !matches!(
            appearance.style,
            MindMapStyle::Rounded | MindMapStyle::Square
        )
    {
        paint_node_with_style(painter, node, rect, zoom, (selected, true), appearance);
        return;
    }
    let width = if appearance.style == MindMapStyle::Rounded {
        1.5
    } else {
        1.5 * zoom
    };
    let inset = width / 2.0;
    let rect = Rect::new(
        rect.x + inset,
        rect.y + inset,
        rect.w - width,
        rect.h - width,
    );
    let radius = if appearance.style == MindMapStyle::Rounded {
        (10.0 * zoom - inset)
            .max(0.0)
            .min(rect.w / 2.0)
            .min(rect.h / 2.0)
    } else {
        0.0
    };
    let mut path = Path::new();
    path.move_to(rect.x + radius, rect.y)
        .line_to(rect.x + rect.w - radius, rect.y)
        .quad_to(rect.x + rect.w, rect.y, rect.x + rect.w, rect.y + radius)
        .line_to(rect.x + rect.w, rect.y + rect.h - radius)
        .quad_to(
            rect.x + rect.w,
            rect.y + rect.h,
            rect.x + rect.w - radius,
            rect.y + rect.h,
        )
        .line_to(rect.x + radius, rect.y + rect.h)
        .quad_to(rect.x, rect.y + rect.h, rect.x, rect.y + rect.h - radius)
        .line_to(rect.x, rect.y + radius)
        .quad_to(rect.x, rect.y, rect.x + radius, rect.y)
        .close();
    painter.stroke_path(
        &path,
        StrokeStyle::new(width),
        if selected {
            painter.theme().accent
        } else {
            parse_map_color(node.border_color.as_deref(), appearance.ink)
        },
    );
}

pub fn paint_canvas_connection(
    painter: &mut Painter<'_>,
    from: (Rect, &str),
    to: (Rect, &str),
    zoom: f32,
    color: Color,
    style: &CanvasStyle,
    arrow: bool,
) {
    if style.line_pattern == MindMapLinePattern::None {
        return;
    }
    let width = style.line_width.width() * zoom;
    let points = canvas_connection_points(from, to, zoom, style);
    if style.line_pattern == MindMapLinePattern::Solid {
        let mut path = Path::new();
        for (index, &(x, y)) in points.iter().enumerate() {
            if index == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        painter.stroke_path(
            &path,
            StrokeStyle::new(width)
                .cap(LineCap::Round)
                .join(LineJoin::Round),
            color,
        );
    } else {
        patterned_polyline(painter, &points, width, color, style.line_pattern);
    }
    if arrow {
        if let Some(&end) = points.last() {
            if let Some(&before) = points.iter().rev().find(|&&point| point != end) {
                paint_line_end(painter, before, end, width, color, style.line_end);
            }
        }
    }
}

/// Paints an edge with its native start arrow and resolved connection style.
pub fn paint_canvas_edge_connection(
    painter: &mut Painter<'_>,
    from: (Rect, &str),
    to: (Rect, &str),
    zoom: f32,
    color: Color,
    style: &CanvasStyle,
    edge: &CanvasEdge,
) {
    paint_canvas_connection(painter, from, to, zoom, color, style, true);
    if style.line_pattern != MindMapLinePattern::None
        && edge.extra.get("fromEnd").and_then(Value::as_str) == Some("arrow")
    {
        let points = canvas_connection_points(from, to, zoom, style);
        if let Some(&start) = points.first() {
            if let Some(&after) = points.iter().find(|&&point| point != start) {
                paint_line_end(
                    painter,
                    after,
                    start,
                    style.line_width.width() * zoom,
                    color,
                    MindMapLineEnd::Arrow,
                );
            }
        }
    }
}

pub fn canvas_connection_points(
    from: (Rect, &str),
    to: (Rect, &str),
    zoom: f32,
    style: &CanvasStyle,
) -> Vec<(f32, f32)> {
    let (start, start_normal) = canvas_endpoint(from);
    let (end, end_normal) = canvas_endpoint(to);
    if start == end {
        return vec![start];
    }
    if style.force_straight {
        return vec![start, end];
    }
    let facing = match (from.1, to.1) {
        ("right", "left") => end.0 > start.0,
        ("left", "right") => end.0 < start.0,
        ("bottom", "top") => end.1 > start.1,
        ("top", "bottom") => end.1 < start.1,
        _ => false,
    };
    let start_run = (end.0 - start.0) * start_normal.0 + (end.1 - start.1) * start_normal.1;
    let end_run = (start.0 - end.0) * end_normal.0 + (start.1 - end.1) * end_normal.1;
    let can_connect_directly = start_run > 0.0 && end_run > 0.0;
    if facing || (style.line_style == MindMapLineStyle::Straight && can_connect_directly) {
        return branch_shape_points(
            start,
            end,
            match from.1 {
                "top" | "bottom" => MindMapLayout::Down,
                "left" => MindMapLayout::Left,
                _ => MindMapLayout::Right,
            },
            style.line_style,
            style.line_width.width() * zoom,
        );
    }
    if style.line_style == MindMapLineStyle::Curve && can_connect_directly {
        let first = (
            start.0 + start_normal.0 * start_run / 2.0,
            start.1 + start_normal.1 * start_run / 2.0,
        );
        let second = (
            end.0 + end_normal.0 * end_run / 2.0,
            end.1 + end_normal.1 * end_run / 2.0,
        );
        return (0..=32)
            .map(|sample| {
                let t = sample as f32 / 32.0;
                let inverse = 1.0 - t;
                (
                    inverse.powi(3) * start.0
                        + 3.0 * inverse.powi(2) * t * first.0
                        + 3.0 * inverse * t * t * second.0
                        + t.powi(3) * end.0,
                    inverse.powi(3) * start.1
                        + 3.0 * inverse.powi(2) * t * first.1
                        + 3.0 * inverse * t * t * second.1
                        + t.powi(3) * end.1,
                )
            })
            .collect();
    }
    let points = canvas_connection_path(from, to, 24.0 * zoom);
    if matches!(
        style.line_style,
        MindMapLineStyle::Straight | MindMapLineStyle::RightAngle
    ) {
        return points;
    }
    let radius = match style.line_style {
        MindMapLineStyle::Curve | MindMapLineStyle::Arc => 12.0 * zoom,
        MindMapLineStyle::Angled => 24.0 * zoom,
        _ => style.line_width.width() * zoom * 8.0,
    };
    let samples = if style.line_style == MindMapLineStyle::Angled {
        1
    } else {
        12
    };
    let mut rounded = vec![start];
    for corner in points.windows(3) {
        let incoming = (corner[1].0 - corner[0].0, corner[1].1 - corner[0].1);
        let outgoing = (corner[2].0 - corner[1].0, corner[2].1 - corner[1].1);
        let incoming_length = incoming.0.hypot(incoming.1);
        let outgoing_length = outgoing.0.hypot(outgoing.1);
        if incoming_length <= f32::EPSILON || outgoing_length <= f32::EPSILON {
            continue;
        }
        let radius = [from.0, to.0]
            .into_iter()
            .filter(|rect| rect.w > 0.0 && rect.h > 0.0)
            .fold(
                radius
                    .min(12.0 * zoom)
                    .min(incoming_length / 2.0)
                    .min(outgoing_length / 2.0),
                |radius, rect| {
                    radius.min(
                        (corner[1].0 - corner[1].0.clamp(rect.x, rect.x + rect.w))
                            .hypot(corner[1].1 - corner[1].1.clamp(rect.y, rect.y + rect.h)),
                    )
                },
            );
        if radius <= f32::EPSILON {
            rounded.push(corner[1]);
            continue;
        }
        let entry = (
            corner[1].0 - incoming.0 * radius / incoming_length,
            corner[1].1 - incoming.1 * radius / incoming_length,
        );
        let exit = (
            corner[1].0 + outgoing.0 * radius / outgoing_length,
            corner[1].1 + outgoing.1 * radius / outgoing_length,
        );
        rounded.push(entry);
        for sample in 1..=samples {
            let t = sample as f32 / samples as f32;
            let inverse = 1.0 - t;
            rounded.push((
                inverse * inverse * entry.0 + 2.0 * inverse * t * corner[1].0 + t * t * exit.0,
                inverse * inverse * entry.1 + 2.0 * inverse * t * corner[1].1 + t * t * exit.1,
            ));
        }
    }
    rounded.push(end);
    rounded
}

impl CanvasStyle {
    pub fn pen_width(&self) -> MindMapLineWidth {
        self.pen.as_ref().map_or(self.line_width, |pen| pen.width)
    }

    pub fn pen_color(&self) -> Option<&str> {
        self.pen.as_ref().map_or(self.line_color.as_deref(), |pen| pen.color.as_deref())
    }

    pub(crate) fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ObsidianCanvas {
    pub nodes: Vec<CanvasNode>,
    #[serde(default)]
    pub edges: Vec<CanvasEdge>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CanvasNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasEdge {
    pub id: String,
    pub from_node: String,
    pub to_node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_side: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl CanvasEdge {
    /// Resolves an edge's own style, falling back to the canvas defaults.
    pub fn style(&self, canvas_style: &CanvasStyle) -> CanvasEdgeStyle {
        let mut style = self
            .extra
            .get("workbenchStyle")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_else(|| CanvasEdgeStyle {
                line_style: canvas_style.line_style,
                line_pattern: canvas_style.line_pattern,
                line_width: canvas_style.line_width,
                line_end: match self.extra.get("toEnd").and_then(Value::as_str) {
                    Some("none") => MindMapLineEnd::None,
                    Some("arrow") => MindMapLineEnd::Arrow,
                    _ => canvas_style.line_end,
                },
                line_color: canvas_style.line_color.clone(),
            });
        if let Some(color) = canvas_color(&self.extra) {
            if style.line_color.is_none() || !self.extra.contains_key("workbenchStyle") {
                style.line_color = Some(color);
            }
        }
        style
    }

    /// Stores an edge's style alongside its native Canvas properties.
    pub fn set_style(&mut self, style: &CanvasEdgeStyle) {
        if let Ok(value) = serde_json::to_value(style) {
            self.extra.insert("workbenchStyle".into(), value);
        }
    }

    /// Combines this edge's attributes with the canvas defaults for rendering.
    pub fn canvas_style(&self, canvas_style: &CanvasStyle) -> CanvasStyle {
        let style = self.style(canvas_style);
        CanvasStyle {
            line_style: style.line_style,
            line_pattern: style.line_pattern,
            line_width: style.line_width,
            line_end: style.line_end,
            line_color: style.line_color,
            ..canvas_style.clone()
        }
    }
}

fn canvas_color(extra: &Map<String, Value>) -> Option<String> {
    let color = extra.get("color")?.as_str()?;
    if color.starts_with('#') {
        Some(color.to_owned())
    } else {
        color
            .parse::<usize>()
            .ok()
            .filter(|index| (1..=6).contains(index))
            .map(|index| format!("#{:06x}", MindMapPalette::Default.colors()[index - 1]))
    }
}

fn canvas_endpoint((rect, side): (Rect, &str)) -> ((f32, f32), (f32, f32)) {
    match side {
        "left" => ((rect.x, rect.y + rect.h / 2.0), (-1.0, 0.0)),
        "top" => ((rect.x + rect.w / 2.0, rect.y), (0.0, -1.0)),
        "bottom" => ((rect.x + rect.w / 2.0, rect.y + rect.h), (0.0, 1.0)),
        _ => ((rect.x + rect.w, rect.y + rect.h / 2.0), (1.0, 0.0)),
    }
}

fn canvas_connection_path(
    (from, from_side): (Rect, &str),
    (to, to_side): (Rect, &str),
    clearance: f32,
) -> Vec<(f32, f32)> {
    let clearance = clearance.max(f32::EPSILON);
    let escape = |point: (f32, f32), normal: (f32, f32), obstacle: Rect| {
        let gap = if obstacle.w <= 0.0 || obstacle.h <= 0.0 {
            f32::INFINITY
        } else if normal.0 != 0.0 {
            if normal.0 > 0.0 {
                obstacle.x - point.0
            } else {
                point.0 - obstacle.x - obstacle.w
            }
        } else if normal.1 != 0.0 {
            if normal.1 > 0.0 {
                obstacle.y - point.1
            } else {
                point.1 - obstacle.y - obstacle.h
            }
        } else {
            f32::INFINITY
        };
        let distance = if gap > 0.0 {
            clearance.min(gap / 2.0)
        } else {
            clearance
        };
        (point.0 + normal.0 * distance, point.1 + normal.1 * distance)
    };
    let (start, start_normal) = canvas_endpoint((from, from_side));
    let (end, end_normal) = canvas_endpoint((to, to_side));
    let a = escape(start, start_normal, to);
    let b = escape(end, end_normal, from);
    let mut candidates = vec![vec![a, (b.0, a.1), b], vec![a, (a.0, b.1), b]];
    for x in [
        (a.0 + b.0) / 2.0,
        ((from.x + from.w).min(to.x + to.w) + from.x.max(to.x)) / 2.0,
        from.x.min(to.x) - clearance,
        (from.x + from.w).max(to.x + to.w) + clearance,
    ] {
        candidates.push(vec![a, (x, a.1), (x, b.1), b]);
    }
    for y in [
        (a.1 + b.1) / 2.0,
        ((from.y + from.h).min(to.y + to.h) + from.y.max(to.y)) / 2.0,
        from.y.min(to.y) - clearance,
        (from.y + from.h).max(to.y + to.h) + clearance,
    ] {
        candidates.push(vec![a, (a.0, y), (b.0, y), b]);
    }
    candidates
        .into_iter()
        .map(|points| {
            let mut path: Vec<(f32, f32)> = Vec::new();
            for point in std::iter::once(start)
                .chain(points)
                .chain(std::iter::once(end))
            {
                if path.last() == Some(&point) {
                    continue;
                }
                while path.len() >= 2 {
                    let previous = path[path.len() - 2];
                    let last = path[path.len() - 1];
                    if ((previous.0 == last.0 && last.0 == point.0)
                        || (previous.1 == last.1 && last.1 == point.1))
                        && (last.0 - previous.0) * (point.0 - last.0)
                            + (last.1 - previous.1) * (point.1 - last.1)
                            >= 0.0
                    {
                        path.pop();
                    } else {
                        break;
                    }
                }
                path.push(point);
            }
            path
        })
        .min_by_key(|path| {
            let reversals = path
                .windows(3)
                .filter(|points| {
                    (points[1].0 - points[0].0) * (points[2].0 - points[1].0)
                        + (points[1].1 - points[0].1) * (points[2].1 - points[1].1)
                        < 0.0
                })
                .count();
            let mut crossings = 0;
            let mut length = 0.0;
            for points in path.windows(2) {
                length += (points[1].0 - points[0].0).abs() + (points[1].1 - points[0].1).abs();
                for rect in [from, to] {
                    if rect.w > 0.0
                        && rect.h > 0.0
                        && if points[0].1 == points[1].1 {
                            points[0].1 > rect.y
                                && points[0].1 < rect.y + rect.h
                                && points[0].0.max(points[1].0) > rect.x
                                && points[0].0.min(points[1].0) < rect.x + rect.w
                        } else {
                            points[0].0 > rect.x
                                && points[0].0 < rect.x + rect.w
                                && points[0].1.max(points[1].1) > rect.y
                                && points[0].1.min(points[1].1) < rect.y + rect.h
                        }
                    {
                        crossings += 1;
                    }
                }
            }
            (
                reversals,
                crossings,
                (length + path.len().saturating_sub(2) as f32 * clearance * 0.25).to_bits(),
            )
        })
        .unwrap_or_else(|| vec![start, end])
}

impl ObsidianCanvas {
    pub fn style(&self) -> CanvasStyle {
        let Some(value) = self.extra.get("workbenchStyle") else {
            return CanvasStyle::default();
        };
        let mut style: CanvasStyle = serde_json::from_value(value.clone()).unwrap_or_default();
        if value.get("group").is_none() {
            style.group = style.node.clone();
        }
        style
    }

    pub fn set_style(&mut self, style: &CanvasStyle) {
        if let Ok(value) = serde_json::to_value(style) {
            self.extra.insert("workbenchStyle".into(), value);
        }
    }

    pub fn add_text_node(&mut self, x: f64, y: f64) -> String {
        let id = self.next_node_id();
        self.nodes.push(CanvasNode {
            id: id.clone(),
            node_type: "text".into(),
            x: x - 56.0,
            y: y - 14.0,
            width: 112.0,
            height: 28.0,
            text: Some(String::new()),
            ..CanvasNode::default()
        });
        id
    }

    pub fn add_group(&mut self, x: f64, y: f64) -> String {
        let id = self.next_node_id();
        self.nodes.push(CanvasNode {
            id: id.clone(),
            node_type: "group".into(),
            x: x - 140.0,
            y: y - 90.0,
            width: 280.0,
            height: 180.0,
            label: Some("新分组".into()),
            ..CanvasNode::default()
        });
        id
    }

    pub fn can_add_edge(
        &self,
        from_node: &str,
        from_side: &str,
        to_node: &str,
        to_side: &str,
    ) -> bool {
        from_node != to_node
            && self.nodes.iter().any(|node| node.id == from_node)
            && self.nodes.iter().any(|node| node.id == to_node)
            && !self.edges.iter().any(|edge| {
                edge.from_node == from_node
                    && edge.to_node == to_node
                    && edge.from_side.as_deref().unwrap_or("right") == from_side
                    && edge.to_side.as_deref().unwrap_or("left") == to_side
            })
    }

    pub fn add_edge(
        &mut self,
        from_node: &str,
        from_side: &str,
        to_node: &str,
        to_side: &str,
    ) -> bool {
        if !self.can_add_edge(from_node, from_side, to_node, to_side) {
            return false;
        }
        let mut number = 1;
        let id = loop {
            let id = format!("workbench-edge-{number}");
            if !self.nodes.iter().any(|node| node.id == id)
                && !self.edges.iter().any(|edge| edge.id == id)
            {
                break id;
            }
            number += 1;
        };
        self.edges.push(CanvasEdge {
            id,
            from_node: from_node.into(),
            to_node: to_node.into(),
            from_side: Some(from_side.into()),
            to_side: Some(to_side.into()),
            ..CanvasEdge::default()
        });
        true
    }

    pub fn remove_node(&mut self, id: &str) -> bool {
        let count = self.nodes.len();
        self.nodes.retain(|node| node.id != id);
        if self.nodes.len() == count {
            return false;
        }
        self.edges
            .retain(|edge| edge.from_node != id && edge.to_node != id);
        true
    }

    fn next_node_id(&self) -> String {
        let mut number = 1;
        loop {
            let id = format!("workbench-{number}");
            if !self.nodes.iter().any(|node| node.id == id) {
                return id;
            }
            number += 1;
        }
    }

    pub fn bounds(&self) -> Option<[f32; 4]> {
        self.nodes.iter().fold(None, |bounds, node| {
            let [left, top, right, bottom] = [
                node.x as f32,
                node.y as f32 - if node.node_type == "group" { 28.0 } else { 0.0 },
                (node.x + node.width) as f32,
                (node.y + node.height) as f32,
            ];
            Some(match bounds {
                Some([min_x, min_y, max_x, max_y]) => [
                    min_x.min(left),
                    min_y.min(top),
                    max_x.max(right),
                    max_y.max(bottom),
                ],
                None => [left, top, right, bottom],
            })
        })
    }

    pub fn bounds_with_strokes(&self, strokes: &[Vec<[f32; 2]>]) -> Option<[f32; 4]> {
        strokes.iter().flatten().fold(self.bounds(), |bounds, &[x, y]| {
            Some(match bounds {
                Some([left, top, right, bottom]) =>
                    [left.min(x), top.min(y), right.max(x), bottom.max(y)],
                None => [x, y, x, y],
            })
        })
    }

    pub fn initial_view(&self, width: f32, height: f32) -> ([f32; 2], f32) {
        self.initial_view_with_strokes(width, height, &[])
    }

    pub fn initial_view_with_strokes(
        &self,
        width: f32,
        height: f32,
        strokes: &[Vec<[f32; 2]>],
    ) -> ([f32; 2], f32) {
        let Some([left, top, right, bottom]) = self.bounds_with_strokes(strokes) else {
            return ([0.0, 0.0], 1.0);
        };
        let zoom = ((width - 64.0).max(1.0) / (right - left).max(1.0))
            .min((height - 64.0).max(1.0) / (bottom - top).max(1.0))
            .clamp(0.05, 1.0);
        (
            [-(left + right) * 0.5 * zoom, -(top + bottom) * 0.5 * zoom],
            zoom,
        )
    }

    pub fn move_node(&mut self, id: &str, delta: [f64; 2]) -> bool {
        if delta == [0.0, 0.0] || !delta.iter().all(|value| value.is_finite()) {
            return false;
        }
        let Some(node) = self.nodes.iter().find(|node| node.id == id) else {
            return false;
        };
        let group = (node.node_type == "group").then_some([
            node.x,
            node.y,
            node.x + node.width,
            node.y + node.height,
        ]);
        for node in &mut self.nodes {
            if node.id == id
                || group.is_some_and(|[left, top, right, bottom]| {
                    node.x >= left
                        && node.y >= top
                        && node.x + node.width <= right
                        && node.y + node.height <= bottom
                })
            {
                node.x += delta[0];
                node.y += delta[1];
            }
        }
        true
    }
}

impl CanvasNode {
    pub fn rect(&self, origin: [f32; 2], zoom: f32) -> Rect {
        Rect::new(
            origin[0] + self.x as f32 * zoom,
            origin[1] + self.y as f32 * zoom,
            self.width as f32 * zoom,
            self.height as f32 * zoom,
        )
    }

    pub fn style(&self, canvas_style: &CanvasStyle) -> CanvasNodeStyle {
        self.extra
            .get("workbenchStyle")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_else(|| {
                if self.node_type == "group" {
                    canvas_style.group.clone()
                } else {
                    canvas_style.node.clone()
                }
            })
    }

    pub fn set_style(&mut self, style: &CanvasNodeStyle) {
        if let Ok(value) = serde_json::to_value(style) {
            self.extra.insert("workbenchStyle".into(), value);
        }
    }

    pub fn styled_node(&self, canvas_style: &CanvasStyle) -> MindNode {
        let style = self.style(canvas_style);
        let color = style.color.or_else(|| canvas_color(&self.extra));
        MindNode {
            id: self.id.clone(),
            text: if self.node_type == "group" {
                self.label.clone().unwrap_or_default()
            } else {
                self.text.clone().unwrap_or_default()
            },
            pos: [
                (self.x + self.width / 2.0) as f32,
                (self.y + self.height / 2.0) as f32,
            ],
            parent: (color.is_some()
                || style.border_color.is_some()
                || canvas_style.palette != MindMapPalette::Default)
                .then(String::new),
            color,
            text_style: style.text_style,
            shape: style.shape,
            no_fill: style.no_fill,
            border_color: style.border_color,
            border_pattern: Some(MindMapLinePattern::Solid),
            ..MindNode::default()
        }
    }

    pub fn appearance(&self, canvas_style: &CanvasStyle, theme: Theme) -> NodeAppearance {
        let mut node = self.styled_node(canvas_style);
        if canvas_style.palette == MindMapPalette::Default && node.color.is_none() {
            node.parent = None;
        }
        let mut appearance = styled_node_appearance(
            &node,
            canvas_style.palette.node_color(&node, &[]),
            MindMapStyle::Rounded,
            theme,
            false,
        );
        let explicit_opacity = node
            .color
            .as_deref()
            .is_some_and(|color| color.trim_start_matches('#').len() == 8);
        if self.node_type == "group" && !explicit_opacity {
            appearance.fill.a = 0.25;
        }
        appearance
    }

    pub fn nearest_side(&self, point: [f32; 2]) -> &'static str {
        let mut nearest = "left";
        let mut distance = f32::INFINITY;
        for side in ["left", "right", "top", "bottom"] {
            let anchor = self.anchor(side);
            let candidate = (point[0] - anchor[0]).hypot(point[1] - anchor[1]);
            if candidate < distance {
                nearest = side;
                distance = candidate;
            }
        }
        nearest
    }

    pub fn anchor(&self, side: &str) -> [f32; 2] {
        let (x, y) = match side {
            "left" => (self.x, self.y + self.height * 0.5),
            "right" => (self.x + self.width, self.y + self.height * 0.5),
            "top" => (self.x + self.width * 0.5, self.y),
            "bottom" => (self.x + self.width * 0.5, self.y + self.height),
            _ => (self.x + self.width * 0.5, self.y + self.height * 0.5),
        };
        [x as f32, y as f32]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r##"{
        "nodes": [
            {"id":"group","type":"group","x":-60,"y":-160,"width":610,"height":200,"label":"第四组-银行账户","color":"#abcdef","backgroundStyle":"cover"},
            {"id":"old","type":"text","text":"allin_account","x":-40,"y":-40,"width":250,"height":60},
            {"id":"new","type":"text","text":"bank_accounts:type:allin","x":280,"y":-40,"width":250,"height":60}
        ],
        "edges":[{"id":"link","fromNode":"old","fromSide":"right","toNode":"new","toSide":"left","toEnd":"arrow","label":"迁移","color":"2"}],
        "custom":{"version":1}
    }"##;

    #[test]
    fn text_groups_edges_and_unknown_fields_survive_round_trip() {
        let canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        let saved = serde_json::to_string(&canvas).unwrap();
        assert_eq!(
            serde_json::from_str::<ObsidianCanvas>(&saved).unwrap(),
            canvas
        );
        let value: Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(value["nodes"][0]["backgroundStyle"], "cover");
        assert_eq!(value["edges"][0]["toEnd"], "arrow");
        assert_eq!(value["custom"]["version"], 1);
        assert!(value["nodes"][0].get("text").is_none());
    }

    #[test]
    fn moving_a_group_moves_its_nodes_and_keeps_edges() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        let edges = canvas.edges.clone();
        assert!(canvas.move_node("group", [20.0, 30.0]));
        assert_eq!(canvas.nodes[1].anchor("left"), [-20.0, 20.0]);
        assert_eq!(canvas.nodes[2].anchor("right"), [550.0, 20.0]);
        assert_eq!(canvas.edges, edges);
    }

    #[test]
    fn initial_view_fits_and_centres_negative_coordinates() {
        let canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        let ([x, y], zoom) = canvas.initial_view(800.0, 600.0);
        assert_eq!([x, y, zoom], [-245.0, 74.0, 1.0]);
    }

    #[test]
    fn new_nodes_have_unique_ids_and_compact_sizes() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        let text = canvas.add_text_node(10.0, 20.0);
        let group = canvas.add_group(30.0, 40.0);
        assert_eq!(
            (text.as_str(), group.as_str()),
            ("workbench-1", "workbench-2")
        );
        assert_eq!(
            (
                canvas.nodes[3].x,
                canvas.nodes[3].y,
                canvas.nodes[3].width,
                canvas.nodes[3].height
            ),
            (-46.0, 6.0, 112.0, 28.0)
        );
        assert_eq!(canvas.nodes[4].label.as_deref(), Some("新分组"));
        assert_eq!(
            (
                canvas.nodes[4].x,
                canvas.nodes[4].y,
                canvas.nodes[4].width,
                canvas.nodes[4].height
            ),
            (-110.0, -50.0, 280.0, 180.0)
        );
    }

    #[test]
    fn removing_a_node_also_removes_its_edges() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        assert!(canvas.remove_node("old"));
        assert!(canvas.nodes.iter().all(|node| node.id != "old"));
        assert!(canvas.edges.is_empty());
        assert!(!canvas.remove_node("missing"));
    }

    #[test]
    fn new_edges_preserve_their_endpoints_when_serialized() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        canvas.edges.clear();
        let added = canvas.add_edge("old", "bottom", "new", "top");
        let saved = serde_json::to_string(&canvas).unwrap();
        let loaded: ObsidianCanvas = serde_json::from_str(&saved).unwrap();
        let value: Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            (added, value["edges"].clone(), loaded.edges == canvas.edges),
            (
                true,
                serde_json::json!([{
                    "id": "workbench-edge-1",
                    "fromNode": "old",
                    "fromSide": "bottom",
                    "toNode": "new",
                    "toSide": "top"
                }]),
                true
            )
        );
    }

    #[test]
    fn new_edge_ids_avoid_existing_node_and_edge_ids() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        canvas.nodes[0].id = "workbench-edge-1".into();
        canvas.edges[0].id = "workbench-edge-2".into();
        let added = canvas.add_edge("old", "bottom", "new", "top");
        assert_eq!(
            (added, canvas.edges.last().map(|edge| edge.id.as_str())),
            (true, Some("workbench-edge-3"))
        );
    }

    #[test]
    fn invalid_and_duplicate_edges_leave_the_canvas_unchanged() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        let edges = canvas.edges.clone();
        let added = [
            canvas.add_edge("old", "right", "old", "left"),
            canvas.add_edge("missing", "right", "new", "left"),
            canvas.add_edge("old", "right", "missing", "left"),
            canvas.add_edge("old", "right", "new", "left"),
        ];
        assert_eq!((added, canvas.edges), ([false; 4], edges));
    }

    #[test]
    fn reversed_edges_and_different_sides_are_distinct() {
        let mut canvas: ObsidianCanvas = serde_json::from_str(SOURCE).unwrap();
        let added = [
            canvas.add_edge("new", "left", "old", "right"),
            canvas.add_edge("old", "bottom", "new", "top"),
            canvas.add_edge("new", "left", "old", "right"),
        ];
        assert_eq!((added, canvas.edges.len()), ([true, true, false], 3));
    }

    #[test]
    fn nearest_sides_use_the_closest_edge_midpoint() {
        let node = CanvasNode {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 80.0,
            ..CanvasNode::default()
        };
        assert_eq!(
            [[9.0, 60.0], [111.0, 60.0], [60.0, 19.0], [60.0, 101.0]]
                .map(|point| node.nearest_side(point)),
            ["left", "right", "top", "bottom"]
        );
    }
}
