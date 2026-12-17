use crate::mindmap_theme::{MindMapPalette, MindMapStyle};
use crate::model::{
    Document, MindMapGroup, MindMapGroupKind, MindMapLayout, MindMapLineEnd, MindMapLinePattern,
    MindMapLineStyle, MindMapLineWidth, MindMapRelation, MindNode, MindNodeTextAlign,
};
use crate::palette;
use cpui::{Color, FillRule, Font, FontSet, FontSystem, Painter, Path, Rect, Theme};
use std::{cell::RefCell, collections::{BTreeMap, BTreeSet}, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

mod shapes;
pub use shapes::paint_shape_preview;

pub const ACCENT: Color = palette::BLUE;
pub const NODE_HALF_WIDTH: f32 = 60.0;
pub const NODE_HALF_HEIGHT: f32 = 20.0;
const NODE_MAX_WIDTH: f32 = 240.0;
const NODE_TEXT_PADDING: f32 = 8.0;
const NODE_CARET_SPACE: f32 = 2.0;

#[derive(Clone)]
struct NodeTextLayout {
    text: String,
    font: Font,
    shape: MindMapStyle,
    root: bool,
    half_size: (f32, f32),
    min_half_height: f32,
    editor_height: Option<f32>,
    lines: Vec<Range<usize>>,
    line_height: f32,
    advance: f32,
}

struct NodeLayoutCache {
    fonts: Option<FontSystem>,
    shape: MindMapStyle,
    layouts: BTreeMap<String, Rc<NodeTextLayout>>,
}

thread_local! {
    static NODE_LAYOUTS: RefCell<NodeLayoutCache> = RefCell::new(NodeLayoutCache {
        fonts: FontSystem::new(&FontSet::default()).ok(),
        shape: MindMapStyle::Rounded,
        layouts: BTreeMap::new(),
    });
}

pub fn set_node_layout_style(shape: MindMapStyle) {
    NODE_LAYOUTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.shape != shape {
            cache.shape = shape;
            cache.layouts.clear();
        }
    });
}

pub fn node_half_width(node: &MindNode) -> f32 {
    node_text_layout(node).half_size.0
}

pub fn node_half_height(node: &MindNode) -> f32 {
    node_text_layout(node).half_size.1
}

pub fn node_text_line_count(node: &MindNode) -> usize {
    node_text_layout(node).lines.len()
}

pub fn set_node_editor_height(node: &MindNode, height: f32) -> bool {
    let layout = node_text_layout(node);
    let half_height = layout.min_half_height.max((height + NODE_TEXT_PADDING * 2.0) / 2.0);
    let changed = (layout.half_size.1 - half_height).abs() > 0.01;
    NODE_LAYOUTS.with(|cache| {
        if let Some(layout) = cache.borrow_mut().layouts.get_mut(&node.id) {
            let layout = Rc::make_mut(layout);
            layout.half_size.1 = half_height;
            layout.editor_height = Some(height);
        }
    });
    changed
}

pub(crate) fn with_node_half_size(
    node: &MindNode,
    half_size: (f32, f32),
    action: impl FnOnce(),
) {
    let original = NODE_LAYOUTS.with(|cache| cache.borrow().layouts.get(&node.id).cloned());
    let mut layout = (*node_text_layout(node)).clone();
    layout.half_size = half_size;
    NODE_LAYOUTS.with(|cache| {
        cache.borrow_mut().layouts.insert(node.id.clone(), Rc::new(layout));
    });
    action();
    NODE_LAYOUTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(original) = original {
            cache.layouts.insert(node.id.clone(), original);
        } else {
            cache.layouts.remove(&node.id);
        }
    });
}

pub(crate) fn node_min_half_size(node: &MindNode) -> (f32, f32) {
    NODE_LAYOUTS.with(|cache| {
        node_base_half_size(node, node.shape.unwrap_or(cache.borrow().shape))
    })
}

fn node_base_half_size(node: &MindNode, shape: MindMapStyle) -> (f32, f32) {
    use MindMapStyle::*;
    let tall = matches!(
        shape,
        Circle | Diamond | Heart | Star | Gem | Shield | Drop | Cloud
    );
    let height = match (tall, node.parent.is_none()) {
        (true, true) => 40.0,
        (true, false) => 31.0,
        (false, true) => 26.0,
        (false, false) => NODE_HALF_HEIGHT,
    };
    let width = if shape == Circle {
        height
    } else if node.parent.is_none() {
        80.0
    } else {
        NODE_HALF_WIDTH
    };
    (width, height)
}

fn wrap_node_text(
    text: &str,
    width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut base = 0;
    for paragraph in text.split('\n') {
        let mut start = 0;
        let mut end = 0;
        for (at, word) in paragraph.split_word_bound_indices() {
            let word_end = at + word.len();
            if end > start && measure(paragraph[start..word_end].trim_end()) > width {
                let trimmed_end = start + paragraph[start..end].trim_end().len();
                lines.push(base + start..base + trimmed_end);
                start = at;
                end = at;
            }
            for (offset, grapheme) in word.grapheme_indices(true) {
                let next = at + offset + grapheme.len();
                if end > start && measure(paragraph[start..next].trim_end()) > width {
                    let trimmed_end = start + paragraph[start..end].trim_end().len();
                    lines.push(base + start..base + trimmed_end);
                    start = at + offset;
                }
                end = next;
            }
        }
        let trimmed_end = start + paragraph[start..].trim_end().len();
        lines.push(base + start..base + trimmed_end);
        base += paragraph.len() + 1;
    }
    lines
}

fn node_text_layout(node: &MindNode) -> Rc<NodeTextLayout> {
    NODE_LAYOUTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let font = node_font(node, 1.0);
        let shape = node.shape.unwrap_or(cache.shape);
        let root = node.parent.is_none();
        if let Some(layout) = cache.layouts.get(&node.id).filter(|layout| {
            layout.text == node.text
                && layout.font == font
                && layout.shape == shape
                && layout.root == root
        }) {
            return Rc::clone(layout);
        }
        let measure = |text: &str| {
            cache.fonts.as_ref().map_or_else(
                || text.graphemes(true).count() as f32 * font.size,
                |fonts| fonts.measure(font, text).max(fonts.measure(Font::ui(font.size), text)),
            )
        };
        let minimum = node_base_half_size(node, shape);
        let min_width = minimum.0 * 2.0;
        let text_width = |width| {
            shapes::text_bounds(shape, Rect::new(0.0, 0.0, width, minimum.1 * 2.0), 1.0).w
        };
        let min_text_width = text_width(min_width);
        let max_text_width = text_width(NODE_MAX_WIDTH);
        let natural_width = node.text.split('\n').map(|text| measure(text)).fold(0.0, f32::max)
            + NODE_CARET_SPACE;
        let width = (min_width
            + (natural_width - min_text_width).max(0.0)
                * (NODE_MAX_WIDTH - min_width) / (max_text_width - min_text_width))
            .ceil()
            .clamp(min_width, NODE_MAX_WIDTH);
        let lines = wrap_node_text(&node.text, text_width(width) - NODE_CARET_SPACE, measure);
        let line_height = cache.fonts.as_ref().map_or(font.size * 1.3, |fonts| {
            let metrics = fonts.metrics(font);
            (metrics.ascent + metrics.descent).ceil()
        });
        let advance = (font.size * 1.5).max(line_height).round();
        let height = (line_height + advance * lines.len().saturating_sub(1) as f32
            + NODE_TEXT_PADDING * 2.0)
            .ceil()
            .max(minimum.1 * 2.0)
            .max(if shape == MindMapStyle::Circle { width } else { 0.0 });
        let layout = Rc::new(NodeTextLayout {
            text: node.text.clone(),
            font,
            shape,
            root,
            half_size: (width / 2.0, height / 2.0),
            min_half_height: height / 2.0,
            editor_height: None,
            lines,
            line_height,
            advance,
        });
        if cache.layouts.len() >= 1024 {
            cache.layouts.clear();
        }
        cache.layouts.insert(node.id.clone(), Rc::clone(&layout));
        layout
    })
}

pub fn node_font(node: &MindNode, zoom: f32) -> Font {
    let mut font = node.text_style.font(zoom);
    if node.parent.is_none() {
        font.size *= 18.0 / 14.0;
        font = font.bold();
    }
    font
}

pub fn parse_map_color(value: Option<&str>, fallback: Color) -> Color {
    value
        .and_then(|value| {
            let value = value.strip_prefix('#').unwrap_or(value);
            u32::from_str_radix(value, 16).ok().map(|color| {
                if value.len() == 8 {
                    Color::hex(color >> 8).alpha((color & 0xff) as f32 / 255.0)
                } else {
                    Color::hex(color)
                }
            })
        })
        .unwrap_or(fallback)
}

pub fn map_text_color(background: Color) -> Color {
    let luminance = background.r * 0.299 + background.g * 0.587 + background.b * 0.114;
    if luminance > 0.55 {
        palette::INK
    } else {
        palette::SURFACE
    }
}

pub fn patterned_line(
    painter: &mut Painter<'_>,
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    color: Color,
    pattern: MindMapLinePattern,
) {
    patterned_polyline(painter, &[from, to], width, color, pattern);
}

pub(crate) fn patterned_polyline(
    painter: &mut Painter<'_>,
    points: &[(f32, f32)],
    width: f32,
    color: Color,
    pattern: MindMapLinePattern,
) {
    if pattern == MindMapLinePattern::None || width <= 0.0 {
        return;
    }
    if matches!(pattern, MindMapLinePattern::Solid) {
        for pair in points.windows(2) {
            painter.line(pair[0], pair[1], width, color);
        }
        return;
    }
    let lengths: Vec<f32> = points
        .windows(2)
        .map(|pair| {
            let dx = pair[1].0 - pair[0].0;
            let dy = pair[1].1 - pair[0].1;
            (dx * dx + dy * dy).sqrt()
        })
        .collect();
    let total: f32 = lengths.iter().sum();
    if total <= f32::EPSILON {
        return;
    }
    let step = match pattern {
        MindMapLinePattern::Dotted => width * 6.0,
        MindMapLinePattern::Dashed => width * 7.0,
        _ => total,
    };
    let on = match pattern {
        MindMapLinePattern::Dotted => width * 0.9,
        MindMapLinePattern::Dashed => width * 4.0,
        _ => total,
    };
    let mut offset = 0.0;
    let mut start = 0.0;
    for (pair, length) in points.windows(2).zip(&lengths) {
        if *length <= f32::EPSILON {
            continue;
        }
        let end = offset + length;
        let point_at = |distance: f32| {
            let t = ((distance - offset) / length).clamp(0.0, 1.0);
            (
                pair[0].0 + (pair[1].0 - pair[0].0) * t,
                pair[0].1 + (pair[1].1 - pair[0].1) * t,
            )
        };
        while start < end {
            if matches!(pattern, MindMapLinePattern::Dotted) {
                painter.circle(point_at(start), width * 0.75, width * 1.2, color);
            } else {
                if start + on > offset {
                    painter.line(
                        point_at(start.max(offset)),
                        point_at((start + on).min(end)),
                        width,
                        color,
                    );
                }
                if start + on > end {
                    break;
                }
            }
            start += step;
        }
        offset = end;
    }
}

pub fn paint_line_end(
    painter: &mut Painter<'_>,
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    color: Color,
    end: MindMapLineEnd,
) {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let length = dx.hypot(dy);
    if end == MindMapLineEnd::None || length <= f32::EPSILON || width <= 0.0 {
        return;
    }
    let point = |x: f32, y: f32| {
        (
            to.0 + (dx * x - dy * y) * width / length,
            to.1 + (dy * x + dx * y) * width / length,
        )
    };
    if end == MindMapLineEnd::ReverseArrow {
        for offset in [-0.5, -3.5, -6.5] {
            painter.line(point(offset, -4.0), point(offset - 3.0, 0.0), width, color);
            painter.line(point(offset - 3.0, 0.0), point(offset, 4.0), width, color);
        }
        return;
    }
    if end == MindMapLineEnd::Bar {
        painter.line(point(-0.5, -4.0), point(-0.5, 4.0), width, color);
        return;
    }
    let mut path = Path::new();
    if end == MindMapLineEnd::Circle {
        for step in 0..=32 {
            let angle = step as f32 * std::f32::consts::TAU / 32.0;
            let (x, y) = point(-2.5 + angle.cos() * 2.5, angle.sin() * 2.5);
            if step == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        path.close();
    } else {
        let vertices: &[(f32, f32)] = match end {
            MindMapLineEnd::Triangle | MindMapLineEnd::DoubleArrow => {
                &[(0.0, 0.0), (-5.5, -3.5), (-5.5, 3.5)]
            }
            MindMapLineEnd::Arrow => {
                &[(0.0, 0.0), (-7.0, -4.0), (-4.5, 0.0), (-7.0, 4.0)]
            }
            MindMapLineEnd::Square => {
                &[(-4.0, -2.0), (0.0, -2.0), (0.0, 2.0), (-4.0, 2.0)]
            }
            MindMapLineEnd::Diamond => {
                &[(0.0, 0.0), (-3.0, -3.0), (-6.0, 0.0), (-3.0, 3.0)]
            }
            MindMapLineEnd::ReverseTriangle => &[(0.0, -2.5), (-4.0, 0.0), (0.0, 2.5)],
            MindMapLineEnd::HalfArrow => &[(0.0, 0.0), (-7.0, -4.5), (-7.0, 0.0)],
            MindMapLineEnd::None
            | MindMapLineEnd::Circle
            | MindMapLineEnd::ReverseArrow
            | MindMapLineEnd::Bar => unreachable!(),
        };
        for (index, &(x, y)) in vertices.iter().enumerate() {
            let (x, y) = point(x, y);
            if index == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        path.close();
        if end == MindMapLineEnd::DoubleArrow {
            let (x, y) = point(-3.0, 0.0);
            path.move_to(x, y);
            for (x, y) in [(-7.0, -2.5), (-7.0, 2.5)] {
                let (x, y) = point(x, y);
                path.line_to(x, y);
            }
            path.close();
        }
    }
    painter.fill_path(&path, FillRule::NonZero, color);
}

pub fn paint_connection_with_pattern(
    painter: &mut Painter<'_>,
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    style: MindMapLineStyle,
    pattern: MindMapLinePattern,
    width: f32,
    color: Color,
) {
    paint_connection_with_end(
        painter,
        nodes,
        origin,
        zoom,
        layout,
        style,
        pattern,
        width,
        color,
        MindMapLineEnd::None,
    );
}

pub fn paint_connection_with_end(
    painter: &mut Painter<'_>,
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    style: MindMapLineStyle,
    pattern: MindMapLinePattern,
    width: f32,
    color: Color,
    end: MindMapLineEnd,
) {
    if pattern == MindMapLinePattern::None {
        return;
    }
    let (from, to) = connection_endpoints(nodes, origin, zoom, layout);
    let tangent = paint_branch_shape(painter, from, to, layout, style, width * zoom, pattern, color);
    paint_line_end(painter, tangent, to, width * zoom, color, end);
}

pub(crate) fn connection_endpoints(
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
) -> ((f32, f32), (f32, f32)) {
    let (parent, child) = nodes;
    let parent_half_width = node_half_width(parent) * zoom;
    let parent_half_height = node_half_height(parent) * zoom;
    let child_half_width = node_half_width(child) * zoom;
    let child_half_height = node_half_height(child) * zoom;
    let parent = (
        origin.0 + parent.pos[0] * zoom,
        origin.1 + parent.pos[1] * zoom,
    );
    let child = (
        origin.0 + child.pos[0] * zoom,
        origin.1 + child.pos[1] * zoom,
    );
    match layout {
        MindMapLayout::Down => (
            (parent.0, parent.1 + parent_half_height),
            (child.0, child.1 - child_half_height),
        ),
        MindMapLayout::Right => (
            (parent.0 + parent_half_width, parent.1),
            (child.0 - child_half_width, child.1),
        ),
        MindMapLayout::Left => (
            (parent.0 - parent_half_width, parent.1),
            (child.0 + child_half_width, child.1),
        ),
    }
}

pub fn paint_branch_shape(
    painter: &mut Painter<'_>,
    from: (f32, f32),
    to: (f32, f32),
    layout: MindMapLayout,
    style: MindMapLineStyle,
    width: f32,
    pattern: MindMapLinePattern,
    color: Color,
) -> (f32, f32) {
    if pattern == MindMapLinePattern::None {
        return to;
    }
    let points = branch_shape_points(from, to, layout, style, width);
    patterned_polyline(painter, &points, width, color, pattern);
    points
        .iter()
        .rev()
        .copied()
        .find(|&point| point != to)
        .unwrap_or(to)
}

pub fn branch_shape_points(
    from: (f32, f32),
    to: (f32, f32),
    layout: MindMapLayout,
    style: MindMapLineStyle,
    width: f32,
) -> Vec<(f32, f32)> {
    match style {
        MindMapLineStyle::Straight => vec![from, to],
        MindMapLineStyle::RightAngle => {
            let middle = match layout {
                MindMapLayout::Down => (from.0, (from.1 + to.1) / 2.0),
                MindMapLayout::Right | MindMapLayout::Left => ((from.0 + to.0) / 2.0, from.1),
            };
            let end = match layout {
                MindMapLayout::Down => (to.0, middle.1),
                MindMapLayout::Right | MindMapLayout::Left => (middle.0, to.1),
            };
            vec![from, middle, end, to]
        }
        MindMapLineStyle::Curve => {
            let middle = match layout {
                MindMapLayout::Down => (from.1 + to.1) / 2.0,
                MindMapLayout::Right | MindMapLayout::Left => (from.0 + to.0) / 2.0,
            };
            let mut points = Vec::with_capacity(21);
            for step in 0..=20 {
                let t = step as f32 / 20.0;
                let inverse = 1.0 - t;
                points.push(match layout {
                    MindMapLayout::Down => (
                        inverse.powi(3) * from.0
                            + 3.0 * inverse.powi(2) * t * from.0
                            + 3.0 * inverse * t.powi(2) * to.0
                            + t.powi(3) * to.0,
                        inverse.powi(3) * from.1
                            + 3.0 * inverse.powi(2) * t * middle
                            + 3.0 * inverse * t.powi(2) * middle
                            + t.powi(3) * to.1,
                    ),
                    MindMapLayout::Right | MindMapLayout::Left => (
                        inverse.powi(3) * from.0
                            + 3.0 * inverse.powi(2) * t * middle
                            + 3.0 * inverse * t.powi(2) * middle
                            + t.powi(3) * to.0,
                        inverse.powi(3) * from.1
                            + 3.0 * inverse.powi(2) * t * from.1
                            + 3.0 * inverse * t.powi(2) * to.1
                            + t.powi(3) * to.1,
                    ),
                });
            }
            points
        }
        MindMapLineStyle::Rounded
        | MindMapLineStyle::Brace
        | MindMapLineStyle::Angled
        | MindMapLineStyle::Arc => {
            let (along, across) = match layout {
                MindMapLayout::Down => (to.1 - from.1, to.0 - from.0),
                MindMapLayout::Right | MindMapLayout::Left => (to.0 - from.0, to.1 - from.1),
            };
            let point = |u: f32, v: f32| match layout {
                MindMapLayout::Down => (from.0 + across * v, from.1 + along * u),
                MindMapLayout::Right | MindMapLayout::Left => {
                    (from.0 + along * u, from.1 + across * v)
                }
            };
            let mut points = vec![from];
            match style {
                MindMapLineStyle::Rounded => {
                    let radius_along = (width * 8.0 / along.abs().max(f32::EPSILON)).min(0.25);
                    let radius_across = (width * 8.0 / across.abs().max(f32::EPSILON)).min(0.5);
                    points.push(point(0.5 - radius_along, 0.0));
                    for step in 1..=10 {
                        let t = step as f32 / 10.0;
                        points.push(point(
                            0.5 - radius_along * (1.0 - t).powi(2),
                            radius_across * t * t,
                        ));
                    }
                    points.push(point(0.5, 1.0 - radius_across));
                    for step in 1..=10 {
                        let t = step as f32 / 10.0;
                        points.push(point(
                            0.5 + radius_along * t * t,
                            1.0 - radius_across * (1.0 - t).powi(2),
                        ));
                    }
                }
                MindMapLineStyle::Brace => {
                    points.push(point(0.25, 0.0));
                    for step in 1..=20 {
                        let t = step as f32 / 20.0;
                        let inverse = 1.0 - t;
                        points.push(point(
                            inverse.powi(3) * 0.25
                                + 3.0 * inverse.powi(2) * t * 0.65
                                + 3.0 * inverse * t.powi(2) * 0.35
                                + t.powi(3) * 0.85,
                            3.0 * inverse * t.powi(2) + t.powi(3),
                        ));
                    }
                }
                MindMapLineStyle::Angled => {
                    points.extend([point(0.3, 0.0), point(0.75, 1.0)]);
                }
                MindMapLineStyle::Arc => {
                    points.push(point(0.2, 0.0));
                    for step in 1..=20 {
                        let angle = step as f32 / 20.0 * std::f32::consts::FRAC_PI_2;
                        points.push(point(0.2 + 0.65 * (1.0 - angle.cos()), angle.sin()));
                    }
                }
                _ => unreachable!(),
            }
            points.push(to);
            points
        }
    }
}

#[derive(Clone, Copy)]
pub struct NodeAppearance {
    pub fill: Color,
    pub ink: Color,
    pub text: Color,
    pub style: MindMapStyle,
    pub border_pattern: MindMapLinePattern,
    root: bool,
}

pub fn node_appearance(
    node: &MindNode,
    nodes: &[MindNode],
    palette: MindMapPalette,
    style: MindMapStyle,
    theme: Theme,
) -> NodeAppearance {
    styled_node_appearance(
        node,
        palette.node_color(node, nodes),
        style,
        theme,
        node.parent.is_none(),
    )
}

pub(crate) fn styled_node_appearance(
    node: &MindNode,
    palette_color: Option<Color>,
    style: MindMapStyle,
    theme: Theme,
    root: bool,
) -> NodeAppearance {
    let style = node.shape.unwrap_or(style);
    let fill = parse_map_color(
        node.color.as_deref(),
        palette_color.unwrap_or(if root { ACCENT } else { theme.surface }),
    );
    let ink = if palette_color.is_none() && node.color.is_none() {
        theme.border_strong
    } else {
        fill.mix(theme.foreground, if theme.is_dark() { 0.35 } else { 0.18 })
    };
    let fill = if node.no_fill && !root {
        theme.surface
    } else if node.color.is_none() && palette_color.is_some() {
        fill.mix(theme.surface, if theme.is_dark() { 0.70 } else { 0.20 })
    } else {
        fill
    };
    let default_border = if root && (style != MindMapStyle::Minimal || node.border_color.is_some()) {
        MindMapLinePattern::Solid
    } else {
        MindMapLinePattern::None
    };
    NodeAppearance {
        root,
        border_pattern: node.border_pattern.unwrap_or(default_border),
        fill,
        ink,
        text: parse_map_color(
            node.text_style.text_color.as_deref(),
            map_text_color(match style {
                _ if node.no_fill => theme.surface,
                _ if root && node.color.is_some() => theme.surface.mix(fill, fill.a),
                MindMapStyle::Minimal
                | MindMapStyle::Outline
                | MindMapStyle::Underline
                | MindMapStyle::DoubleUnderline
                | MindMapStyle::AngleBrackets
                | MindMapStyle::DoubleAngleBrackets
                | MindMapStyle::SquareBrackets
                | MindMapStyle::Accent => theme.surface,
                _ => fill,
            }),
        ),
        style,
    }
}

pub fn connection_color(
    node: &MindNode,
    nodes: &[MindNode],
    palette: MindMapPalette,
    custom: Option<&str>,
    theme: Theme,
) -> Color {
    connection_color_with_rainbow(node, nodes, palette, custom, theme, custom.is_none())
}

pub fn connection_color_with_rainbow(
    node: &MindNode,
    nodes: &[MindNode],
    palette: MindMapPalette,
    custom: Option<&str>,
    theme: Theme,
    rainbow: bool,
) -> Color {
    if rainbow {
        if let Some(color) = palette.branch_color(node, nodes) {
            return color;
        }
    }
    parse_map_color(custom, theme.border_strong)
}

impl Document {
    pub fn mind_node_appearance(&self, node: &MindNode, theme: Theme) -> NodeAppearance {
        node_appearance(
            node,
            &self.mind_nodes,
            self.mind_palette,
            self.mind_style,
            theme,
        )
    }

    pub fn mind_rainbow_branches(&self) -> bool {
        !self.mind_monochrome_branches
            && (self.mind_branch_palette.is_some() || self.mind_line_color.is_none())
    }

    pub fn mind_connection_color(&self, node: &MindNode, theme: Theme) -> Color {
        self.mind_connection_color_for_nodes(node, &self.mind_nodes, theme)
    }

    pub fn mind_connection_color_for_nodes(
        &self,
        node: &MindNode,
        nodes: &[MindNode],
        theme: Theme,
    ) -> Color {
        connection_color_with_rainbow(
            node,
            nodes,
            self.mind_branch_palette.unwrap_or_default(),
            self.mind_line_color.as_deref(),
            theme,
            self.mind_rainbow_branches(),
        )
    }
}

pub fn paint_connection(
    painter: &mut cpui::Painter<'_>,
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    style: MindMapLineStyle,
    color: Color,
) {
    paint_connection_with_pattern(
        painter,
        nodes,
        origin,
        zoom,
        layout,
        style,
        MindMapLinePattern::Solid,
        MindMapLineWidth::default().width(),
        color,
    );
}

pub fn group_member_ids(group: &MindMapGroup, nodes: &[MindNode]) -> BTreeSet<String> {
    let mut ids: BTreeSet<_> = group.node_ids.iter().cloned().collect();
    if group.kind == MindMapGroupKind::Summary {
        loop {
            let count = ids.len();
            for node in nodes {
                if node.parent.as_ref().is_some_and(|parent| ids.contains(parent)) {
                    ids.insert(node.id.clone());
                }
            }
            if ids.len() == count {
                break;
            }
        }
    }
    ids
}

fn group_member_bounds(group: &MindMapGroup, nodes: &[MindNode]) -> Option<Rect> {
    let ids = group_member_ids(group, nodes);
    let members = nodes
        .iter()
        .filter(|node| ids.contains(&node.id));
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for node in members {
        let next = (
            node.pos[0] - node_half_width(node),
            node.pos[1] - node_half_height(node),
            node.pos[0] + node_half_width(node),
            node.pos[1] + node_half_height(node),
        );
        bounds = Some(match bounds {
            Some((min_x, min_y, max_x, max_y)) => (
                min_x.min(next.0),
                min_y.min(next.1),
                max_x.max(next.2),
                max_y.max(next.3),
            ),
            None => next,
        });
    }
    let (min_x, min_y, max_x, max_y) = bounds?;
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

struct SummaryGeometry {
    bracket: Vec<(f32, f32)>,
    connector: [(f32, f32); 2],
    label: Rect,
}

fn summary_geometry(
    group: &MindMapGroup,
    nodes: &[MindNode],
    layout: MindMapLayout,
) -> Option<SummaryGeometry> {
    let members = group_member_bounds(group, nodes)?;
    let anchor_bounds = if group.kind == MindMapGroupKind::Summary {
        let mut anchor = group.clone();
        anchor.kind = MindMapGroupKind::Boundary;
        group_member_bounds(&anchor, nodes)?
    } else {
        members
    };
    let bracket_gap = 28.0;
    let bracket_depth = 20.0;
    let connector_length = 18.0;
    let label_width = 140.0;
    let label_height = 40.0;
    let center = (
        anchor_bounds.x + anchor_bounds.w / 2.0,
        anchor_bounds.y + anchor_bounds.h / 2.0,
    );
    let point = |depth: f32, across: f32| match layout {
        MindMapLayout::Right => (members.right() + bracket_gap + depth, center.1 + across),
        MindMapLayout::Left => (members.x - bracket_gap - depth, center.1 + across),
        MindMapLayout::Down => (center.0 + across, members.bottom() + bracket_gap + depth),
    };
    let half_span = if layout == MindMapLayout::Down {
        (center.0 - members.x).max(members.right() - center.0) + 12.0
    } else {
        (center.1 - members.y).max(members.bottom() - center.1) + 12.0
    };
    let bracket = (0..=40)
        .map(|step| {
            let angle = step as f32 / 40.0 * std::f32::consts::PI
                - std::f32::consts::FRAC_PI_2;
            point(bracket_depth * angle.cos(), half_span * angle.sin())
        })
        .collect();
    let label_edge = point(bracket_depth + connector_length, 0.0);
    let label = match layout {
        MindMapLayout::Right => Rect::new(
            label_edge.0, label_edge.1 - label_height / 2.0, label_width, label_height,
        ),
        MindMapLayout::Left => Rect::new(
            label_edge.0 - label_width, label_edge.1 - label_height / 2.0, label_width, label_height,
        ),
        MindMapLayout::Down => Rect::new(
            label_edge.0 - label_width / 2.0, label_edge.1, label_width, label_height,
        ),
    };
    Some(SummaryGeometry {
        bracket,
        connector: [point(bracket_depth, 0.0), label_edge],
        label,
    })
}

pub fn summary_node(
    group: &MindMapGroup,
    nodes: &[MindNode],
    layout: MindMapLayout,
) -> Option<MindNode> {
    if group.kind != MindMapGroupKind::Summary {
        return None;
    }
    let label = summary_geometry(group, nodes, layout)?.label;
    Some(MindNode {
        id: group.id.clone(),
        pos: [label.x + label.w / 2.0, label.y + label.h / 2.0],
        parent: Some(group.id.clone()),
        ..MindNode::default()
    })
}

pub fn group_bounds(
    group: &MindMapGroup,
    nodes: &[MindNode],
    layout: MindMapLayout,
) -> Option<Rect> {
    if group.kind == MindMapGroupKind::Summary {
        let geometry = summary_geometry(group, nodes, layout)?;
        let label = geometry.label;
        let (min_x, min_y, max_x, max_y) = geometry.bracket.iter().fold(
            (label.x, label.y, label.right(), label.bottom()),
            |(min_x, min_y, max_x, max_y), point| {
                (min_x.min(point.0), min_y.min(point.1), max_x.max(point.0), max_y.max(point.1))
            },
        );
        return Some(Rect::new(min_x - 2.0, min_y - 2.0, max_x - min_x + 4.0, max_y - min_y + 4.0));
    }
    Some(group_member_bounds(group, nodes)?.inset(-10.0, -10.0))
}

pub fn group_label_bounds(
    group: &MindMapGroup,
    nodes: &[MindNode],
    layout: MindMapLayout,
) -> Option<Rect> {
    if group.kind == MindMapGroupKind::Summary {
        return Some(summary_geometry(group, nodes, layout)?.label.inset(12.0, 11.0));
    }
    let bounds = group_bounds(group, nodes, layout)?;
    Some(Rect::new(bounds.x, bounds.y - 28.0, 170.0, 28.0))
}

pub fn group_hit_test(
    group: &MindMapGroup,
    nodes: &[MindNode],
    layout: MindMapLayout,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    if group.kind == MindMapGroupKind::Summary {
        let Some(geometry) = summary_geometry(group, nodes, layout) else {
            return false;
        };
        return geometry.label.inset(-tolerance, -tolerance).contains(point[0], point[1])
            || geometry.bracket.windows(2).chain(geometry.connector.windows(2)).any(|pair| {
                let dx = pair[1].0 - pair[0].0;
                let dy = pair[1].1 - pair[0].1;
                let t = (((point[0] - pair[0].0) * dx + (point[1] - pair[0].1) * dy)
                    / (dx * dx + dy * dy).max(f32::EPSILON)).clamp(0.0, 1.0);
                (point[0] - pair[0].0 - dx * t).hypot(point[1] - pair[0].1 - dy * t) <= tolerance
            });
    }
    let inside = |bounds: Rect| {
        point[0] >= bounds.x && point[0] <= bounds.right()
            && point[1] >= bounds.y && point[1] <= bounds.bottom()
    };
    group_label_bounds(group, nodes, layout).is_some_and(inside)
        || group_bounds(group, nodes, layout).is_some_and(|bounds| {
            inside(bounds)
                && [
                    (point[0] - bounds.x).abs(),
                    (point[0] - bounds.right()).abs(),
                    (point[1] - bounds.y).abs(),
                    (point[1] - bounds.bottom()).abs(),
                ].into_iter().any(|distance| distance < tolerance)
        })
}

const RELATION_GAP: f32 = 22.0;

fn relation_point_blocked(point: (f32, f32), obstacles: &[Rect]) -> bool {
    obstacles.iter().any(|bounds| {
        point.0 > bounds.x + 0.01 && point.0 < bounds.x + bounds.w - 0.01
            && point.1 > bounds.y + 0.01 && point.1 < bounds.y + bounds.h - 0.01
    })
}

fn relation_segment_clear(from: (f32, f32), to: (f32, f32), obstacles: &[Rect]) -> bool {
    obstacles.iter().all(|bounds| {
        if from.1 == to.1 {
            !(from.1 > bounds.y + 0.01 && from.1 < bounds.y + bounds.h - 0.01
                && from.0.min(to.0) < bounds.x + bounds.w && from.0.max(to.0) > bounds.x)
        } else {
            !(from.0 > bounds.x + 0.01 && from.0 < bounds.x + bounds.w - 0.01
                && from.1.min(to.1) < bounds.y + bounds.h && from.1.max(to.1) > bounds.y)
        }
    })
}

fn relation_obstacles(nodes: &[MindNode]) -> Vec<Rect> {
    nodes.iter().map(|node| Rect::new(
        node.pos[0] - node_half_width(node) - RELATION_GAP,
        node.pos[1] - node_half_height(node) - RELATION_GAP,
        (node_half_width(node) + RELATION_GAP) * 2.0,
        (node_half_height(node) + RELATION_GAP) * 2.0,
    )).collect()
}

fn compact_relation_path(points: impl IntoIterator<Item = (f32, f32)>) -> Vec<(f32, f32)> {
    let mut path: Vec<(f32, f32)> = Vec::new();
    for point in points {
        if path.last() == Some(&point) {
            continue;
        }
        while path.len() >= 2 {
            let a = path[path.len() - 2];
            let b = path[path.len() - 1];
            if (a.0 == b.0 && b.0 == point.0 && (b.1 - a.1) * (point.1 - b.1) >= 0.0)
                || (a.1 == b.1 && b.1 == point.1 && (b.0 - a.0) * (point.0 - b.0) >= 0.0)
            {
                path.pop();
            } else {
                break;
            }
        }
        path.push(point);
    }
    path
}

fn rounded_relation_path(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    let mut rounded = vec![first];
    for corner in points.windows(3) {
        let incoming = (corner[1].0 - corner[0].0, corner[1].1 - corner[0].1);
        let outgoing = (corner[2].0 - corner[1].0, corner[2].1 - corner[1].1);
        let incoming_length = incoming.0.hypot(incoming.1);
        let outgoing_length = outgoing.0.hypot(outgoing.1);
        if incoming_length <= f32::EPSILON
            || outgoing_length <= f32::EPSILON
            || (incoming.0 * outgoing.1 - incoming.1 * outgoing.0).abs() <= f32::EPSILON
        {
            rounded.push(corner[1]);
            continue;
        }
        let radius = (RELATION_GAP / 2.0)
            .min(incoming_length / 2.0)
            .min(outgoing_length / 2.0);
        let entry = (
            corner[1].0 - incoming.0 * radius / incoming_length,
            corner[1].1 - incoming.1 * radius / incoming_length,
        );
        let exit = (
            corner[1].0 + outgoing.0 * radius / outgoing_length,
            corner[1].1 + outgoing.1 * radius / outgoing_length,
        );
        rounded.push(entry);
        for sample in 1..=8 {
            let t = sample as f32 / 8.0;
            let inverse = 1.0 - t;
            rounded.push((
                inverse * inverse * entry.0
                    + 2.0 * inverse * t * corner[1].0
                    + t * t * exit.0,
                inverse * inverse * entry.1
                    + 2.0 * inverse * t * corner[1].1
                    + t * t * exit.1,
            ));
        }
    }
    if points.len() > 1 {
        rounded.push(points[points.len() - 1]);
    }
    rounded
}

pub fn relation_handle_position(relation: &MindMapRelation, nodes: &[MindNode]) -> Option<[f32; 2]> {
    let from = nodes.iter().find(|node| node.id == relation.from)?;
    let to = nodes.iter().find(|node| node.id == relation.to)?;
    let position = relation.waypoint.unwrap_or([
        (from.pos[0] + to.pos[0]) / 2.0,
        (from.pos[1] - node_half_height(from)).min(to.pos[1] - node_half_height(to))
            - RELATION_GAP - 36.0,
    ]);
    if !position[0].is_finite() || !position[1].is_finite() {
        return None;
    }
    let obstacles = relation_obstacles(nodes);
    if !relation_point_blocked((position[0], position[1]), &obstacles) {
        return Some(position);
    }
    obstacles.iter().flat_map(|bounds| [
        [position[0], bounds.y],
        [position[0], bounds.y + bounds.h],
        [bounds.x, position[1]],
        [bounds.x + bounds.w, position[1]],
    ]).filter(|point| !relation_point_blocked((point[0], point[1]), &obstacles))
        .min_by(|a, b| {
            let distance = |point: &[f32; 2]| {
                (point[0] - position[0]).powi(2) + (point[1] - position[1]).powi(2)
            };
            distance(a).total_cmp(&distance(b))
        })
}

#[derive(Default)]
struct RelationPathCache {
    node_geometry: Vec<(String, [f32; 2], f32, f32)>,
    paths: Vec<CachedRelationPath>,
}

struct CachedRelationPath {
    id: String,
    from: String,
    to: String,
    waypoint: Option<[f32; 2]>,
    points: Option<Vec<(f32, f32)>>,
}

thread_local! {
    static RELATION_PATH_CACHE: std::cell::RefCell<RelationPathCache> =
        std::cell::RefCell::new(RelationPathCache::default());
}

pub fn relation_path(relation: &MindMapRelation, nodes: &[MindNode]) -> Option<Vec<(f32, f32)>> {
    const CACHE_LIMIT: usize = 256;
    RELATION_PATH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.node_geometry.len() != nodes.len()
            || !cache.node_geometry.iter().zip(nodes).all(|((id, pos, width, height), node)| {
                id == &node.id && pos == &node.pos
                    && *width == node_half_width(node) && *height == node_half_height(node)
            })
        {
            cache.node_geometry = nodes.iter().map(|node| {
                (node.id.clone(), node.pos, node_half_width(node), node_half_height(node))
            }).collect();
            cache.paths.clear();
        }
        let index = cache.paths.iter().position(|cached| cached.id == relation.id);
        if let Some(cached) = index.and_then(|index| cache.paths.get(index)).filter(|cached| {
            cached.from == relation.from && cached.to == relation.to
                && cached.waypoint == relation.waypoint
        }) {
            return cached.points.clone();
        }
        let points = relation_path_uncached(relation, nodes)
            .map(|points| rounded_relation_path(&points));
        let cached = CachedRelationPath {
            id: relation.id.clone(),
            from: relation.from.clone(),
            to: relation.to.clone(),
            waypoint: relation.waypoint,
            points: points.clone(),
        };
        if let Some(index) = index {
            cache.paths[index] = cached;
        } else {
            if cache.paths.len() == CACHE_LIMIT {
                cache.paths.remove(0);
            }
            cache.paths.push(cached);
        }
        points
    })
}

fn relation_path_uncached(relation: &MindMapRelation, nodes: &[MindNode]) -> Option<Vec<(f32, f32)>> {
    const BEND_COST: f32 = 14.0;
    let from_index = nodes.iter().position(|node| node.id == relation.from)?;
    let to_index = nodes.iter().position(|node| node.id == relation.to)?;
    let handle = relation_handle_position(relation, nodes)?;
    let obstacles = relation_obstacles(nodes);
    let mut ports = Vec::new();
    for (node_index, source) in [(from_index, true), (to_index, false)] {
        let node = &nodes[node_index];
        let others: Vec<_> = obstacles.iter().enumerate()
            .filter(|(index, _)| *index != node_index).map(|(_, bounds)| *bounds).collect();
        for (dx, dy, axis) in [(0.0, -1.0, 1), (1.0, 0.0, 0), (0.0, 1.0, 1), (-1.0, 0.0, 0)] {
            let boundary = (node.pos[0] + dx * node_half_width(node), node.pos[1] + dy * node_half_height(node));
            let outside = (boundary.0 + dx * RELATION_GAP, boundary.1 + dy * RELATION_GAP);
            if !relation_point_blocked(outside, &obstacles)
                && relation_segment_clear(boundary, outside, &others)
            {
                ports.push((boundary, outside, axis, source));
            }
        }
    }
    let mut direct_from = None;
    let mut direct_to = None;
    for (boundary, outside, axis, source) in &ports {
        for corner in [(outside.0, handle[1]), (handle[0], outside.1)] {
            let points = [*boundary, *outside, corner, (handle[0], handle[1])];
            if points.windows(2).skip(1).all(|pair| {
                relation_segment_clear(pair[0], pair[1], &obstacles)
            }) {
                let points = compact_relation_path(points);
                let length: f32 = points.windows(2).map(|pair| {
                    (pair[1].0 - pair[0].0).abs() + (pair[1].1 - pair[0].1).abs()
                }).sum();
                let cost = length + points.len().saturating_sub(2) as f32 * BEND_COST
                    + if (*axis == 0 && outside.0 != corner.0)
                        || (*axis == 1 && outside.1 != corner.1) { 0.0 } else { BEND_COST };
                let best: &mut Option<(f32, Vec<(f32, f32)>)> =
                    if *source { &mut direct_from } else { &mut direct_to };
                if best.as_ref().is_none_or(|(best_cost, _)| cost < *best_cost) {
                    *best = Some((cost, points));
                }
            }
        }
    }
    if let (Some((_, from)), Some((_, to))) = (direct_from, direct_to) {
        return Some(compact_relation_path(
            from.into_iter().chain(to.into_iter().rev().skip(1)),
        ));
    }
    let mut xs = vec![handle[0]];
    let mut ys = vec![handle[1]];
    for bounds in &obstacles {
        xs.extend([bounds.x, bounds.x + bounds.w]);
        ys.extend([bounds.y, bounds.y + bounds.h]);
    }
    for (_, outside, _, _) in &ports {
        xs.push(outside.0);
        ys.push(outside.1);
    }
    xs.sort_by(f32::total_cmp);
    ys.sort_by(f32::total_cmp);
    xs.dedup();
    ys.dedup();
    let width = xs.len();
    let grid_index = |point: (f32, f32)| -> Option<usize> {
        Some(ys.binary_search_by(|y| y.total_cmp(&point.1)).ok()? * width
            + xs.binary_search_by(|x| x.total_cmp(&point.0)).ok()?)
    };
    let start = grid_index((handle[0], handle[1]))?;
    let port_indices: Vec<_> = ports.iter()
        .map(|(_, outside, _, _)| grid_index(*outside)).collect::<Option<_>>()?;
    let mut distances = vec![f32::INFINITY; xs.len() * ys.len() * 2];
    let mut previous = vec![None; distances.len()];
    let mut queue = std::collections::BinaryHeap::new();
    for axis in 0..2 {
        distances[start * 2 + axis] = 0.0;
        queue.push((std::cmp::Reverse(0_u32), start * 2 + axis));
    }
    let mut from_route: Option<(f32, usize, usize)> = None;
    let mut to_route: Option<(f32, usize, usize)> = None;
    while let Some((std::cmp::Reverse(bits), state)) = queue.pop() {
        let cost = f32::from_bits(bits);
        if cost > distances[state] {
            continue;
        }
        if from_route.as_ref().zip(to_route.as_ref())
            .is_some_and(|(from, to)| cost > from.0.max(to.0))
        {
            break;
        }
        let current = state / 2;
        let axis = state % 2;
        for (port_index, ((_, _, port_axis, source), index)) in ports.iter().zip(&port_indices).enumerate() {
            if *index == current {
                let total = cost + RELATION_GAP + if axis != *port_axis { BEND_COST } else { 0.0 };
                let route = if *source { &mut from_route } else { &mut to_route };
                if route.as_ref().is_none_or(|best| total < best.0) {
                    *route = Some((total, state, port_index));
                }
            }
        }
        let x = current % width;
        let y = current / width;
        for (nx, ny, next_axis) in [
            (x.wrapping_sub(1), y, 0), (x + 1, y, 0),
            (x, y.wrapping_sub(1), 1), (x, y + 1, 1),
        ] {
            if nx >= width || ny >= ys.len()
                || !relation_segment_clear((xs[x], ys[y]), (xs[nx], ys[ny]), &obstacles)
            {
                continue;
            }
            let next_state = (ny * width + nx) * 2 + next_axis;
            let next_cost = cost + (xs[nx] - xs[x]).abs() + (ys[ny] - ys[y]).abs()
                + if axis != next_axis { BEND_COST } else { 0.0 };
            if next_cost < distances[next_state] {
                distances[next_state] = next_cost;
                previous[next_state] = Some(state);
                queue.push((std::cmp::Reverse(next_cost.to_bits()), next_state));
            }
        }
    }
    let (_, from_state, from_port) = from_route?;
    let (_, to_state, to_port) = to_route?;
    let trace = |mut state: usize| {
        let mut points = Vec::new();
        loop {
            let index = state / 2;
            points.push((xs[index % width], ys[index / width]));
            if let Some(parent) = previous[state] {
                state = parent;
            } else {
                break;
            }
        }
        points
    };
    let mut points = vec![ports[from_port].0];
    points.extend(trace(from_state));
    points.extend(trace(to_state).into_iter().rev().skip(1));
    points.push(ports[to_port].0);
    Some(compact_relation_path(points))
}

pub fn relation_label_bounds(relation: &MindMapRelation, nodes: &[MindNode]) -> Option<Rect> {
    let handle = relation_handle_position(relation, nodes)?;
    let x = handle[0] - 85.0;
    let mut y = handle[1] - 48.0;
    loop {
        let next = nodes.iter().filter(|node| {
            x < node.pos[0] + node_half_width(node) + 8.0
                && x + 170.0 > node.pos[0] - node_half_width(node) - 8.0
                && y < node.pos[1] + node_half_height(node) + 8.0
                && y + 40.0 > node.pos[1] - node_half_height(node) - 8.0
        }).map(|node| node.pos[1] - node_half_height(node) - 48.0).min_by(f32::total_cmp);
        match next {
            Some(next_y) if next_y < y => y = next_y,
            _ => return Some(Rect::new(x, y, 170.0, 40.0)),
        }
    }
}

pub fn relation_bounds(relation: &MindMapRelation, nodes: &[MindNode]) -> Option<Rect> {
    let path = relation_path(relation, nodes)?;
    let label = relation_label_bounds(relation, nodes)?;
    let (min_x, min_y, max_x, max_y) = path.iter().fold(
        (label.x, label.y, label.x + label.w, label.y + label.h),
        |(min_x, min_y, max_x, max_y), point| {
            (min_x.min(point.0), min_y.min(point.1), max_x.max(point.0), max_y.max(point.1))
        },
    );
    Some(Rect::new(min_x - 8.0, min_y - 8.0, max_x - min_x + 16.0, max_y - min_y + 16.0))
}

pub fn relation_hit_test(
    relation: &MindMapRelation,
    nodes: &[MindNode],
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    if relation_label_bounds(relation, nodes).is_some_and(|bounds| {
        point[0] >= bounds.x - tolerance && point[0] <= bounds.x + bounds.w + tolerance
            && point[1] >= bounds.y - tolerance && point[1] <= bounds.y + bounds.h + tolerance
    }) || relation_handle_position(relation, nodes).is_some_and(|handle| {
        (point[0] - handle[0]).hypot(point[1] - handle[1]) <= tolerance
    }) {
        return true;
    }
    relation_path(relation, nodes).is_some_and(|path| {
        path.windows(2).any(|pair| {
            let dx = pair[1].0 - pair[0].0;
            let dy = pair[1].1 - pair[0].1;
            let t = (((point[0] - pair[0].0) * dx + (point[1] - pair[0].1) * dy)
                / (dx * dx + dy * dy).max(f32::EPSILON)).clamp(0.0, 1.0);
            (point[0] - pair[0].0 - dx * t).hypot(point[1] - pair[0].1 - dy * t) <= tolerance
        })
    })
}

pub fn paint_group(
    painter: &mut Painter<'_>,
    group: &MindMapGroup,
    nodes: &[MindNode],
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    pattern: MindMapLinePattern,
    color: Color,
    (selected, editing): (bool, bool),
) {
    if group.kind == MindMapGroupKind::Summary {
        let Some(geometry) = summary_geometry(group, nodes, layout) else {
            return;
        };
        let theme = *painter.theme();
        let border = if selected { theme.accent } else { color.alpha(0.75) };
        for points in [geometry.bracket.as_slice(), geometry.connector.as_slice()] {
            let points: Vec<_> = points.iter()
                .map(|point| (origin.0 + point.0 * zoom, origin.1 + point.1 * zoom))
                .collect();
            patterned_polyline(painter, &points, 1.6 * zoom, border, MindMapLinePattern::Solid);
        }
        let rect = Rect::new(
            origin.0 + geometry.label.x * zoom,
            origin.1 + geometry.label.y * zoom,
            geometry.label.w * zoom,
            geometry.label.h * zoom,
        );
        let radius = 10.0 * zoom;
        painter.rounded(rect, radius, theme.surface);
        let mut outline = Vec::new();
        for (cx, cy, corner) in [
            (rect.right() - radius, rect.y + radius, -1.0),
            (rect.right() - radius, rect.bottom() - radius, 0.0),
            (rect.x + radius, rect.bottom() - radius, 1.0),
            (rect.x + radius, rect.y + radius, 2.0),
        ] {
            for step in 0..=8 {
                let angle = (corner + step as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                outline.push((cx + radius * angle.cos(), cy + radius * angle.sin()));
            }
        }
        outline.push(outline[0]);
        patterned_polyline(painter, &outline, 1.6 * zoom, border, pattern);
        if !editing {
            let font = Font::ui(13.0 * zoom);
            let mut text = if group.text.is_empty() { "总结" } else { &group.text }.replace('\n', " ");
            let available_width = rect.w - 28.0 * zoom;
            if painter.measure(font, &text) > available_width {
                while !text.is_empty() && painter.measure(font, &format!("{text}…")) > available_width {
                    text.pop();
                }
                text.push('…');
            }
            painter.text(
                font,
                (rect.x + 14.0 * zoom, rect.y + 11.0 * zoom),
                text,
                theme.foreground,
            );
        }
        return;
    }
    let Some(world) = group_bounds(group, nodes, layout) else {
        return;
    };
    let rect = Rect::new(
        origin.0 + world.x * zoom,
        origin.1 + world.y * zoom,
        world.w * zoom,
        world.h * zoom,
    );
    let theme = *painter.theme();
    let fill = theme.border.alpha(0.08);
    painter.rounded(rect, 12.0 * zoom, fill);
    let border = if selected {
        theme.accent
    } else {
        color.alpha(0.75)
    };
    let points = [
        (rect.x, rect.y + 12.0 * zoom),
        (rect.x + 12.0 * zoom, rect.y),
        (rect.x + rect.w - 12.0 * zoom, rect.y),
        (rect.x + rect.w, rect.y + 12.0 * zoom),
        (rect.x + rect.w, rect.y + rect.h - 12.0 * zoom),
        (rect.x + rect.w - 12.0 * zoom, rect.y + rect.h),
        (rect.x + 12.0 * zoom, rect.y + rect.h),
        (rect.x, rect.y + rect.h - 12.0 * zoom),
        (rect.x, rect.y + 12.0 * zoom),
    ];
    patterned_polyline(painter, &points, 1.6 * zoom, border, pattern);
    if editing || group.text.is_empty() {
        return;
    }
    let Some(bounds) = group_label_bounds(group, nodes, layout) else {
        return;
    };
    painter.text(
        Font::ui(13.0 * zoom),
        (
            origin.0 + (bounds.x + 2.0) * zoom,
            origin.1 + bounds.y * zoom,
        ),
        &group.text,
        theme.foreground,
    );
}

pub fn paint_relation_line(
    painter: &mut Painter<'_>,
    from_node: &MindNode,
    origin: (f32, f32),
    to: (f32, f32),
    zoom: f32,
    pattern: MindMapLinePattern,
    color: Color,
    selected: bool,
) {
    if pattern == MindMapLinePattern::None {
        return;
    }
    let to = ((to.0 - origin.0) / zoom, (to.1 - origin.1) / zoom);
    let dx = to.0 - from_node.pos[0];
    let dy = to.1 - from_node.pos[1];
    if dx.abs() <= node_half_width(from_node) && dy.abs() <= node_half_height(from_node) {
        return;
    }
    let horizontal = dx.abs() * node_half_height(from_node)
        >= dy.abs() * node_half_width(from_node);
    let from = if horizontal {
        (from_node.pos[0] + dx.signum() * node_half_width(from_node), from_node.pos[1])
    } else {
        (from_node.pos[0], from_node.pos[1] + dy.signum() * node_half_height(from_node))
    };
    let middle = if horizontal {
        ((from.0 + to.0) / 2.0, from.1)
    } else {
        (from.0, (from.1 + to.1) / 2.0)
    };
    let end = if horizontal { (middle.0, to.1) } else { (to.0, middle.1) };
    paint_relation_path(
        painter,
        &rounded_relation_path(&compact_relation_path([from, middle, end, to])),
        origin,
        zoom,
        pattern,
        color,
        selected,
    );
}

pub fn paint_relation_path(
    painter: &mut Painter<'_>,
    points: &[(f32, f32)],
    origin: (f32, f32),
    zoom: f32,
    pattern: MindMapLinePattern,
    color: Color,
    selected: bool,
) {
    if pattern == MindMapLinePattern::None {
        return;
    }
    let points: Vec<_> = points.iter()
        .map(|point| (origin.0 + point.0 * zoom, origin.1 + point.1 * zoom)).collect();
    patterned_polyline(
        painter, &points, 1.6 * zoom,
        if selected { color } else { color.alpha(0.75) }, pattern,
    );
    if points.len() >= 2 {
        let tip = points[points.len() - 1];
        let previous = points[points.len() - 2];
        let angle = (tip.1 - previous.1).atan2(tip.0 - previous.0);
        for offset in [-0.5, 0.5] {
            painter.line(
                tip,
                (tip.0 - 7.0 * zoom * (angle + offset).cos(),
                    tip.1 - 7.0 * zoom * (angle + offset).sin()),
                1.6 * zoom, color,
            );
        }
    }
}

pub fn paint_relation(
    painter: &mut Painter<'_>,
    relation: &MindMapRelation,
    nodes: &[MindNode],
    origin: (f32, f32),
    zoom: f32,
    pattern: MindMapLinePattern,
    color: Color,
    (selected, editing): (bool, bool),
) {
    let Some(path) = relation_path(relation, nodes) else {
        return;
    };
    let color = if selected { painter.theme().accent } else { color };
    paint_relation_path(painter, &path, origin, zoom, pattern, color, selected);
    let label = if relation.text.is_empty() {
        "关联关系"
    } else {
        &relation.text
    };
    if let Some(bounds) = relation_label_bounds(relation, nodes) {
        let x = origin.0 + bounds.x * zoom;
        let y = origin.1 + bounds.y * zoom;
        if !editing {
            painter.text(
                Font::ui(12.0 * zoom),
                (x + 8.0 * zoom, y + 12.0 * zoom),
                label,
                color,
            );
        }
    }
    if selected {
        if let Some(handle) = relation_handle_position(relation, nodes) {
            let center = (origin.0 + handle[0] * zoom, origin.1 + handle[1] * zoom);
            let radius = (4.5 * zoom).clamp(3.5, 6.0);
            painter.rounded(
                Rect::new(center.0 - radius, center.1 - radius, radius * 2.0, radius * 2.0),
                radius, painter.theme().surface,
            );
            painter.circle(center, radius, 1.5, color);
        }
    }
}

pub fn paint_node(
    p: &mut Painter<'_>,
    node: &MindNode,
    rect: Rect,
    zoom: f32,
    selected: bool,
    editing: bool,
) -> Rect {
    paint_node_with_style(
        p,
        node,
        rect,
        zoom,
        (selected, editing),
        node_appearance(
            node,
            &[],
            MindMapPalette::Default,
            MindMapStyle::Rounded,
            *p.theme(),
        ),
    )
}

/// Paints a node border inside its bounds using the selected line pattern.
pub fn paint_node_border(
    p: &mut Painter<'_>,
    rect: Rect,
    radius: f32,
    width: f32,
    color: Color,
    pattern: MindMapLinePattern,
    ellipse: bool,
) {
    if pattern == MindMapLinePattern::None || width <= 0.0 {
        return;
    }
    let inset = width / 2.0;
    let rect = Rect::new(
        rect.x + inset,
        rect.y + inset,
        (rect.w - width).max(0.0),
        (rect.h - width).max(0.0),
    );
    let mut points = Vec::new();
    if ellipse {
        for step in 0..=64 {
            let angle = step as f32 * std::f32::consts::TAU / 64.0;
            points.push((
                rect.x + rect.w / 2.0 + rect.w / 2.0 * angle.cos(),
                rect.y + rect.h / 2.0 + rect.h / 2.0 * angle.sin(),
            ));
        }
    } else {
        let radius = (radius - inset).max(0.0).min(rect.w / 2.0).min(rect.h / 2.0);
        for (corner, (x, y)) in [
            (rect.x + rect.w - radius, rect.y + radius),
            (rect.x + rect.w - radius, rect.y + rect.h - radius),
            (rect.x + radius, rect.y + rect.h - radius),
            (rect.x + radius, rect.y + radius),
        ]
        .into_iter()
        .enumerate()
        {
            for step in 0..=8 {
                let angle = (corner as f32 - 1.0 + step as f32 / 8.0)
                    * std::f32::consts::FRAC_PI_2;
                points.push((x + radius * angle.cos(), y + radius * angle.sin()));
            }
        }
        points.push(points[0]);
    }
    patterned_polyline(p, &points, width, color, pattern);
}

pub fn paint_node_with_style(
    p: &mut Painter<'_>,
    node: &MindNode,
    rect: Rect,
    zoom: f32,
    state: (bool, bool),
    appearance: NodeAppearance,
) -> Rect {
    let (selected, editing) = state;
    let theme = *p.theme();
    let radius = match appearance.style {
        MindMapStyle::Capsule => rect.h / 2.0,
        MindMapStyle::Square => 0.0,
        _ => 10.0 * zoom,
    };
    if selected && appearance.root {
        let outset = 4.0;
        paint_node_border(
            p,
            rect.inset(-outset, -outset),
            radius + outset,
            1.5,
            theme.accent,
            MindMapLinePattern::Solid,
            matches!(appearance.style, MindMapStyle::Circle | MindMapStyle::Ellipse),
        );
    }
    let highlight = selected && !appearance.root;
    let (border, pattern) = if highlight {
        (theme.accent, MindMapLinePattern::Solid)
    } else {
        (
            parse_map_color(node.border_color.as_deref(), theme.border_strong),
            appearance.border_pattern,
        )
    };
    let fill = if appearance.root && node.no_fill {
        appearance.fill.alpha(0.0)
    } else {
        appearance.fill
    };
    let custom_fill = appearance.root && node.color.is_some() && !node.no_fill;
    match appearance.style {
        MindMapStyle::Minimal | MindMapStyle::Underline | MindMapStyle::DoubleUnderline => {
            if custom_fill {
                p.rounded(rect, radius, fill);
            } else if highlight {
                p.rounded(rect, radius, theme.accent.alpha(0.12));
            }
            if appearance.root && appearance.style == MindMapStyle::Minimal {
                paint_node_border(p, rect, radius, 1.5 * zoom, border, pattern, false);
            } else if appearance.style != MindMapStyle::Minimal || highlight {
                shapes::underline(
                    p,
                    appearance.style,
                    rect,
                    2.0 * zoom,
                    border,
                    if appearance.root { pattern } else { MindMapLinePattern::Solid },
                );
            }
        }
        MindMapStyle::Rounded
        | MindMapStyle::Square
        | MindMapStyle::Capsule
        | MindMapStyle::Outline
        | MindMapStyle::Accent => {
            p.rounded(
                rect,
                radius,
                match appearance.style {
                    MindMapStyle::Outline | MindMapStyle::Accent if !custom_fill && !node.no_fill => {
                        theme.surface
                    }
                    _ => fill,
                },
            );
            if appearance.style == MindMapStyle::Accent {
                p.rounded(
                    Rect::new(
                        rect.x + 4.0 * zoom,
                        rect.y + 8.0 * zoom,
                        4.0 * zoom,
                        rect.h - 16.0 * zoom,
                    ),
                    2.0 * zoom,
                    if custom_fill { appearance.ink } else { fill },
                );
            }
            let width = if appearance.style == MindMapStyle::Rounded {
                1.5
            } else {
                1.5 * zoom
            };
            paint_node_border(p, rect, radius, width, border, pattern, false);
        }
        style => {
            let brackets = appearance.root
                && matches!(
                    style,
                    MindMapStyle::AngleBrackets
                        | MindMapStyle::DoubleAngleBrackets
                        | MindMapStyle::SquareBrackets
                );
            if brackets && custom_fill {
                p.rounded(rect, radius, fill);
            }
            if !brackets || pattern != MindMapLinePattern::None {
                shapes::paint_shape(p, style, rect, Some(fill), border, 1.5 * zoom, pattern);
            }
        }
    }
    let font = node_font(node, zoom);
    let layout = node_text_layout(node);
    let rect = shapes::text_bounds(appearance.style, rect, zoom);
    let rect = Rect::new(
        rect.x,
        rect.y,
        (rect.w - NODE_CARET_SPACE * zoom).max(1.0),
        rect.h,
    );
    let wrapped;
    let lines = if appearance.style == layout.shape {
        &layout.lines
    } else {
        wrapped = wrap_node_text(&node.text, rect.w / zoom, |text| {
            p.measure(layout.font, text)
                .max(p.measure(Font::ui(layout.font.size), text))
        });
        &wrapped
    };
    let text_height = (layout.line_height
        + layout.advance * lines.len().saturating_sub(1) as f32) * zoom;
    let top = rect.y + (rect.h - text_height) / 2.0;
    let mut editor_x = rect.x;
    for (index, range) in lines.iter().enumerate() {
        let text = &node.text[range.clone()];
        let text_width = p.measure(font, text);
        let text_origin = (
            match node.text_style.align {
                MindNodeTextAlign::Left => rect.x,
                MindNodeTextAlign::Center => rect.x + (rect.w - text_width) / 2.0,
                MindNodeTextAlign::Right => rect.right() - text_width,
            },
            top + index as f32 * layout.advance * zoom,
        );
        if lines.len() == 1 {
            editor_x = text_origin.0;
        }
        if !editing {
            p.text(font, text_origin, text, appearance.text);
            for (enabled, offset) in [
                (node.text_style.underline, font.size * 1.15),
                (node.text_style.strikethrough, font.size * 0.65),
            ] {
                if enabled {
                    p.line(
                        (text_origin.0, text_origin.1 + offset),
                        (text_origin.0 + text_width, text_origin.1 + offset),
                        zoom.max(font.size / 14.0),
                        appearance.text,
                    );
                }
            }
        }
    }
    let (editor_advance, editor_line) = NODE_LAYOUTS.with(|cache| {
        let cache = cache.borrow();
        let line = cache.fonts.as_ref().map_or(font.size * 1.3, |fonts| {
            let metrics = fonts.metrics(Font::ui(font.size));
            (metrics.ascent + metrics.descent).ceil()
        });
        ((font.size * 1.5).max(line).round(), line)
    });
    let editor_height = (editor_advance * lines.len() as f32 + 2.0)
        .max(layout.editor_height.unwrap_or(0.0) * zoom);
    let editor_top = rect.y
        + (rect.h - editor_height + editor_advance - editor_line + 2.0) / 2.0;
    let editor_width = if lines.len() == 1 {
        (rect.right() - editor_x).max(p.measure(Font::ui(font.size), &node.text))
    } else {
        rect.right() - editor_x
    } + NODE_CARET_SPACE;
    Rect::new(
        editor_x,
        editor_top,
        editor_width.max(NODE_CARET_SPACE),
        editor_height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_bracket_and_title_are_outside_the_grouped_nodes() {
        let nodes = [
            MindNode {
                id: "first".into(),
                pos: [-200.0, 30.0],
                ..MindNode::default()
            },
            MindNode {
                id: "second".into(),
                pos: [210.0, -40.0],
                ..MindNode::default()
            },
        ];
        let group = MindMapGroup {
            id: "summary".into(),
            node_ids: vec!["first".into(), "second".into()],
            text: "Summary".into(),
            kind: MindMapGroupKind::Summary,
            pattern: MindMapLinePattern::Dashed,
        };
        let bounds = group_bounds(&group, &nodes, MindMapLayout::Right).unwrap();
        let label = group_label_bounds(&group, &nodes, MindMapLayout::Right).unwrap();
        assert!(bounds.x > 290.0);
        assert!(label.x >= bounds.x && label.y >= bounds.y);
        assert!(label.right() <= bounds.right() && label.bottom() <= bounds.bottom());
    }

    #[test]
    fn relation_label_is_above_the_connected_nodes() {
        let nodes = [
            MindNode {
                id: "first".into(),
                pos: [-200.0, 30.0],
                ..MindNode::default()
            },
            MindNode {
                id: "second".into(),
                pos: [210.0, -40.0],
                ..MindNode::default()
            },
        ];
        let relation = MindMapRelation {
            id: "related".into(),
            from: "first".into(),
            to: "second".into(),
            text: "Related".into(),
            pattern: MindMapLinePattern::Dashed,
            ..MindMapRelation::default()
        };
        let label = relation_label_bounds(&relation, &nodes).unwrap();
        assert_eq!((label.w, label.h), (170.0, 40.0));
        assert!(label.y + label.h < nodes[0].pos[1].min(nodes[1].pos[1]));
    }
}
