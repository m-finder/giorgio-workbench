use crate::mindmap_layout::{paint_structure_connection_with_end, paint_structure_grid};
#[cfg(test)]
use crate::mindmap_render::node_appearance;
use crate::mindmap_render::{
    group_bounds, node_half_height, node_half_width, paint_group, paint_node_with_style,
    paint_relation, parse_map_color, relation_bounds,
};
use crate::model::{Document, MindMapLayout, MindMapLineStyle, MindNode, MindNodeTextAlign};
use crate::obsidian_canvas::{
    paint_canvas_edge_connection, paint_canvas_group, paint_canvas_node, paint_canvas_strokes,
    CanvasStyle, ObsidianCanvas,
};
use cpui::{Color, Context, Offscreen, Rect, Sizing, Theme, Ui};
use std::{io, path::Path};

const PADDING: f32 = 32.0;
const MAX_EXPORT_PIXELS: u64 = 16 * 1024 * 1024;

/// Writes the strokes as a PNG with a transparent background.
pub fn export_canvas_png(path: impl AsRef<Path>, strokes: &[Vec<[f32; 2]>]) -> io::Result<()> {
    export_strokes_png(path, strokes, 2.0, crate::palette::INK)
}

/// Writes strokes using the Canvas line colour and width as a transparent PNG.
pub fn export_canvas_png_with_style(
    path: impl AsRef<Path>,
    strokes: &[Vec<[f32; 2]>],
    style: &CanvasStyle,
    theme: Theme,
) -> io::Result<()> {
    export_strokes_png(
        path,
        strokes,
        style.pen_width().width(),
        parse_map_color(style.pen_color(), theme.foreground),
    )
}

fn export_strokes_png(
    path: impl AsRef<Path>,
    strokes: &[Vec<[f32; 2]>],
    stroke_width: f32,
    color: Color,
) -> io::Result<()> {
    let color_hex = format!(
        "#{:02x}{:02x}{:02x}",
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
    );
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for point in strokes.iter().flatten() {
        if !point.iter().all(|value| value.is_finite()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid stroke coordinates",
            ));
        }
        bounds = Some(match bounds {
            Some((min_x, min_y, max_x, max_y)) => (
                min_x.min(point[0]),
                min_y.min(point[1]),
                max_x.max(point[0]),
                max_y.max(point[1]),
            ),
            None => (point[0], point[1], point[0], point[1]),
        });
    }
    let (min_x, min_y, max_x, max_y) = bounds.unwrap_or((0.0, 0.0, 1.0, 1.0));
    let width = (max_x - min_x + PADDING * 2.0).max(1.0).ceil() as u32;
    let height = (max_y - min_y + PADDING * 2.0).max(1.0).ceil() as u32;
    let mut body = String::new();
    for stroke in strokes {
        if let Some((first, rest)) = stroke.split_first() {
            if rest.is_empty() {
                body.push_str(&format!(
                    "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{}\" fill=\"{color_hex}\" fill-opacity=\"{}\"/>",
                    first[0] - min_x + PADDING,
                    first[1] - min_y + PADDING,
                    stroke_width / 2.0,
                    color.a,
                ));
                continue;
            }
            body.push_str(&format!(
                "<polyline fill=\"none\" stroke=\"{color_hex}\" stroke-opacity=\"{}\" stroke-width=\"{stroke_width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" points=\"{:.2},{:.2}",
                color.a,
                first[0] - min_x + PADDING,
                first[1] - min_y + PADDING,
            ));
            for point in rest {
                body.push_str(&format!(
                    " {:.2},{:.2}",
                    point[0] - min_x + PADDING,
                    point[1] - min_y + PADDING
                ));
            }
            body.push_str("\"/>");
        }
    }
    render_svg(path, width, height, &body)
}

/// Writes mind-map nodes and their parent links as a transparent PNG.
pub fn export_mindmap_png(path: impl AsRef<Path>, nodes: &[MindNode]) -> io::Result<()> {
    export_mindmap_png_with_theme(
        path,
        nodes,
        MindMapLayout::Right,
        MindMapLineStyle::Curve,
        None,
        Theme::light(),
    )
}

/// Writes mind-map nodes and links with their selected style as a transparent PNG.
pub fn export_mindmap_png_with_style(
    path: impl AsRef<Path>,
    nodes: &[MindNode],
    layout: MindMapLayout,
    line_style: MindMapLineStyle,
    line_color: &str,
) -> io::Result<()> {
    export_mindmap_png_with_theme(
        path,
        nodes,
        layout,
        line_style,
        Some(line_color),
        Theme::light(),
    )
}

pub fn export_mindmap_png_with_theme(
    path: impl AsRef<Path>,
    nodes: &[MindNode],
    layout: MindMapLayout,
    line_style: MindMapLineStyle,
    line_color: Option<&str>,
    theme: Theme,
) -> io::Result<()> {
    export_mindmap_document_png(
        path,
        &Document {
            mind_nodes: nodes.to_vec(),
            mind_layout: layout,
            mind_line_style: line_style,
            mind_line_color: line_color.map(str::to_owned),
            ..Document::default()
        },
        theme,
    )
}

/// Writes a mind map with its palette, node style and structure as a transparent PNG.
pub fn export_mindmap_document_png(
    path: impl AsRef<Path>,
    document: &Document,
    theme: Theme,
) -> io::Result<()> {
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for node in &document.mind_nodes {
        let [x, y] = node.pos;
        if !x.is_finite() || !y.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid node coordinates",
            ));
        }
        let (half_width, half_height) = document.mind_structure.half_size(node);
        bounds = Some(match bounds {
            Some((min_x, min_y, max_x, max_y)) => (
                min_x.min(x - half_width),
                min_y.min(y - half_height),
                max_x.max(x + half_width),
                max_y.max(y + half_height),
            ),
            None => (x - half_width, y - half_height, x + half_width, y + half_height),
        });
    }
    for group in &document.mind_groups {
        if let Some(rect) = group_bounds(group, &document.mind_nodes, document.mind_layout) {
            bounds = Some(match bounds {
                Some((min_x, min_y, max_x, max_y)) => (
                    min_x.min(rect.x),
                    min_y.min(rect.y),
                    max_x.max(rect.x + rect.w),
                    max_y.max(rect.y + rect.h),
                ),
                None => (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h),
            });
        }
    }
    for relation in &document.mind_relations {
        if let Some(rect) = relation_bounds(relation, &document.mind_nodes) {
            bounds = Some(match bounds {
                Some((min_x, min_y, max_x, max_y)) => (
                    min_x.min(rect.x),
                    min_y.min(rect.y),
                    max_x.max(rect.x + rect.w),
                    max_y.max(rect.y + rect.h),
                ),
                None => (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h),
            });
        }
    }
    let (min_x, min_y, max_x, max_y) = bounds.unwrap_or((0.0, 0.0, 1.0, 1.0));
    let width = (max_x - min_x + PADDING * 2.0).ceil();
    let height = (max_y - min_y + PADDING * 2.0).ceil();
    let scale = [4.0_f32, 3.0, 2.0]
        .into_iter()
        .find(|scale| {
            width.is_finite()
                && height.is_finite()
                && width * *scale <= 8192.0
                && height * *scale <= 8192.0
                && f64::from(width) * f64::from(height) * f64::from(*scale).powi(2)
                    <= MAX_EXPORT_PIXELS as f64
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "PNG exceeds the 16 megapixel export limit",
            )
        })?;
    let mut target = Offscreen::new_transparent(width, height, scale)
        .map_err(|error| io::Error::other(error.to_string()))?;
    let mut document = MindMapExport {
        document: document.clone(),
        origin: (PADDING - min_x, PADDING - min_y),
    };
    let mut context = Context::new(theme);
    context.frame(&mut target, &mut document);
    context.frame(&mut target, &mut document);
    let snapshot = target.snapshot();
    image::save_buffer_with_format(
        path,
        &snapshot
            .pixels
            .iter()
            .flat_map(|pixel| {
                let alpha = pixel >> 24;
                let channel = |shift: u32| {
                    (((pixel >> shift) & 0xff) * 255 + alpha / 2)
                        .checked_div(alpha)
                        .unwrap_or(0)
                        .min(255) as u8
                };
                [channel(16), channel(8), channel(0), alpha as u8]
            })
            .collect::<Vec<_>>(),
        snapshot.width,
        snapshot.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| io::Error::other(error.to_string()))
}

struct MindMapExport {
    document: Document,
    origin: (f32, f32),
}

impl cpui::App for MindMapExport {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
            paint_structure_grid(
                p,
                &self.document.mind_nodes,
                self.origin,
                1.0,
                self.document.mind_layout,
                self.document.mind_structure,
                self.document.mind_table_style,
                p.theme().border_strong,
            );
            for group in &self.document.mind_groups {
                paint_group(
                    p,
                    group,
                    &self.document.mind_nodes,
                    self.origin,
                    1.0,
                    self.document.mind_layout,
                    group.pattern,
                    p.theme().border_strong,
                    (false, false),
                );
            }
            for relation in &self.document.mind_relations {
                paint_relation(
                    p,
                    relation,
                    &self.document.mind_nodes,
                    self.origin,
                    1.0,
                    relation.pattern,
                    p.theme().border_strong,
                    (false, false),
                );
            }
            for node in &self.document.mind_nodes {
                if let Some(parent) = node
                    .parent
                    .as_ref()
                    .and_then(|id| self.document.mind_nodes.iter().find(|node| &node.id == id))
                {
                    paint_structure_connection_with_end(
                        p,
                        (parent, node),
                        self.origin,
                        1.0,
                        self.document.mind_layout,
                        self.document.mind_structure,
                        self.document.mind_line_style,
                        self.document.mind_line_pattern,
                        self.document.mind_line_width.width(),
                        self.document.mind_connection_color(node, *p.theme()),
                        self.document.mind_line_end,
                    );
                }
            }
            for node in &self.document.mind_nodes {
                paint_node_with_style(
                    p,
                    node,
                    Rect::new(
                        self.origin.0 + node.pos[0] - node_half_width(node),
                        self.origin.1 + node.pos[1] - node_half_height(node),
                        node_half_width(node) * 2.0,
                        node_half_height(node) * 2.0,
                    ),
                    1.0,
                    (false, false),
                    self.document.mind_node_appearance(node, *p.theme()),
                );
            }
        });
    }
}

/// Writes Canvas groups, text nodes and connections as a transparent PNG.
pub fn export_obsidian_canvas_png(
    path: impl AsRef<Path>,
    canvas: &ObsidianCanvas,
) -> io::Result<()> {
    export_obsidian_canvas_png_with_theme(path, canvas, Theme::light())
}

/// Writes a Canvas with its selected styles and theme as a transparent PNG.
pub fn export_obsidian_canvas_png_with_theme(
    path: impl AsRef<Path>,
    canvas: &ObsidianCanvas,
    theme: Theme,
) -> io::Result<()> {
    export_canvas_layers_png(path, canvas, &[], canvas.style(), theme)
}

pub fn export_canvas_document_png(
    path: impl AsRef<Path>,
    document: &Document,
    theme: Theme,
) -> io::Result<()> {
    match &document.obsidian_canvas {
        Some(canvas) if !canvas.nodes.is_empty() => export_canvas_layers_png(
            path,
            canvas,
            &document.strokes,
            document.canvas_style.clone(),
            theme,
        ),
        _ => export_canvas_png_with_style(path, &document.strokes, &document.canvas_style, theme),
    }
}

fn export_canvas_layers_png(
    path: impl AsRef<Path>,
    canvas: &ObsidianCanvas,
    strokes: &[Vec<[f32; 2]>],
    style: CanvasStyle,
    theme: Theme,
) -> io::Result<()> {
    if strokes.iter().flatten().flatten().any(|v| !v.is_finite()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid stroke coordinates",
        ));
    }
    if canvas.nodes.iter().any(|node| {
        ![node.x, node.y, node.width, node.height]
            .iter()
            .all(|value| value.is_finite())
            || node.width <= 0.0
            || node.height <= 0.0
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Canvas node dimensions",
        ));
    }
    let [min_x, min_y, max_x, max_y] = canvas
        .bounds_with_strokes(strokes)
        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let width = (max_x - min_x + PADDING * 2.0).max(1.0).ceil();
    let height = (max_y - min_y + PADDING * 2.0).max(1.0).ceil();
    if !width.is_finite()
        || !height.is_finite()
        || width > 8192.0
        || height > 8192.0
        || f64::from(width) * f64::from(height) > MAX_EXPORT_PIXELS as f64
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PNG exceeds the 16 megapixel export limit",
        ));
    }
    let mut target = Offscreen::new_transparent(width, height, 1.0)
        .map_err(|error| io::Error::other(error.to_string()))?;
    let mut canvas = CanvasExport {
        canvas: canvas.clone(),
        strokes: strokes.to_vec(),
        style,
        origin: [PADDING - min_x, PADDING - min_y],
    };
    let mut context = Context::new(theme);
    context.frame(&mut target, &mut canvas);
    context.frame(&mut target, &mut canvas);
    let snapshot = target.snapshot();
    image::save_buffer_with_format(
        path,
        &snapshot
            .pixels
            .iter()
            .flat_map(|pixel| {
                let alpha = pixel >> 24;
                let channel = |shift: u32| {
                    (((pixel >> shift) & 0xff) * 255 + alpha / 2)
                        .checked_div(alpha)
                        .unwrap_or(0)
                        .min(255) as u8
                };
                [channel(16), channel(8), channel(0), alpha as u8]
            })
            .collect::<Vec<_>>(),
        snapshot.width,
        snapshot.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| io::Error::other(error.to_string()))
}

struct CanvasExport {
    canvas: ObsidianCanvas,
    strokes: Vec<Vec<[f32; 2]>>,
    style: CanvasStyle,
    origin: [f32; 2],
}

impl cpui::App for CanvasExport {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let nodes: Vec<_> = self
            .canvas
            .nodes
            .iter()
            .map(|node| node.styled_node(&self.style))
            .collect();
        let text_metrics: Vec<_> = nodes
            .iter()
            .map(|node| {
                let font = node.text_style.font(theme.text_scale);
                let metrics = ui.font_system().metrics(font);
                let height = (metrics.ascent + metrics.descent).ceil();
                (font, height, (font.size * 1.5).max(height).round())
            })
            .collect();
        ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
            for group in [true, false] {
                if !group {
                    for edge in &self.canvas.edges {
                        let Some(from_node) = self
                            .canvas
                            .nodes
                            .iter()
                            .find(|node| node.id == edge.from_node)
                        else {
                            continue;
                        };
                        let Some(to_node) = self
                            .canvas
                            .nodes
                            .iter()
                            .find(|node| node.id == edge.to_node)
                        else {
                            continue;
                        };
                        let from_side = edge.from_side.as_deref().unwrap_or("right");
                        let edge_style = edge.canvas_style(&self.style);
                        let color =
                            parse_map_color(edge_style.line_color.as_deref(), theme.border_strong);
                        paint_canvas_edge_connection(
                            p,
                            (from_node.rect(self.origin, 1.0), from_side),
                            (
                                to_node.rect(self.origin, 1.0),
                                edge.to_side.as_deref().unwrap_or("left"),
                            ),
                            1.0,
                            color,
                            &edge_style,
                            edge,
                        );
                    }
                }
                for ((canvas_node, node), &(font, line_height, line_advance)) in
                    self.canvas.nodes.iter().zip(&nodes).zip(&text_metrics)
                {
                    if (canvas_node.node_type == "group") != group {
                        continue;
                    }
                    let rect = canvas_node.rect(self.origin, 1.0);
                    let appearance = canvas_node.appearance(&self.style, theme);
                    let text_rect = if group {
                        paint_canvas_group(p, node, rect, 1.0, false, appearance);
                        Rect::new(rect.x, rect.y - 24.0, rect.w, 24.0)
                    } else {
                        paint_canvas_node(p, node, rect, 1.0, false, appearance);
                        Rect::new(
                            rect.x + 8.0,
                            rect.y + 4.0,
                            (rect.w - 16.0).max(0.0),
                            (rect.h - 8.0).max(0.0),
                        )
                    };
                    let mut lines = Vec::new();
                    for paragraph in node.text.split('\n') {
                        let mut line = String::new();
                        for character in paragraph.chars() {
                            if !line.is_empty()
                                && p.measure(font, &format!("{line}{character}")) > text_rect.w
                            {
                                lines.push(std::mem::take(&mut line));
                            }
                            line.push(character);
                        }
                        lines.push(line);
                    }
                    let mut y = text_rect.y
                        + if group {
                            0.0
                        } else {
                            ((text_rect.h - (lines.len() - 1) as f32 * line_advance - line_height)
                                / 2.0)
                                .max(0.0)
                        };
                    for line in lines {
                        if y + line_height > text_rect.y + text_rect.h {
                            break;
                        }
                        let text_width = p.measure(font, &line);
                        let x = text_rect.x
                            + match node.text_style.align {
                                MindNodeTextAlign::Left => 0.0,
                                MindNodeTextAlign::Center => (text_rect.w - text_width) / 2.0,
                                MindNodeTextAlign::Right => text_rect.w - text_width,
                            };
                        p.text(font, (x, y), &line, appearance.text);
                        for (enabled, offset) in [
                            (node.text_style.underline, font.size * 1.15),
                            (node.text_style.strikethrough, font.size * 0.65),
                        ] {
                            if enabled {
                                p.line(
                                    (x, y + offset),
                                    (x + text_width, y + offset),
                                    (font.size / 14.0).max(1.0),
                                    appearance.text,
                                );
                            }
                        }
                        y += line_advance;
                    }
                }
            }
            paint_canvas_strokes(
                p,
                &self.strokes,
                self.origin,
                1.0,
                &self.style,
                &Default::default(),
                None,
            );
        });
    }
}

fn render_svg(path: impl AsRef<Path>, width: u32, height: u32, body: &str) -> io::Result<()> {
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || u64::from(width) * u64::from(height) > MAX_EXPORT_PIXELS
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PNG exceeds the 16 megapixel export limit",
        ));
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">{body}</svg>"
    );
    let mut options = resvg::usvg::Options::default();
    if body.contains("<text") {
        options.fontdb_mut().load_system_fonts();
    }
    let tree = resvg::usvg::Tree::from_str(&svg, &options)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid PNG dimensions"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::default(),
        &mut pixmap.as_mut(),
    );
    pixmap
        .save_png(path)
        .map_err(|error| io::Error::other(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_FILE: AtomicUsize = AtomicUsize::new(0);

    fn output_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "markdown-workbench-export-{}-{}-{name}.png",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn canvas_png_is_transparent_and_non_empty() {
        let path = output_path("canvas");
        export_canvas_png(&path, &[vec![[5.0, 5.0], [45.0, 35.0]]]).unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (104, 94));
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        assert!(image.pixels().any(|pixel| pixel[3] == 0));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn single_point_produces_visible_dot() {
        let path = output_path("dot");
        export_canvas_png(&path, &[vec![[100.0, 200.0]]]).unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (64, 64));
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn oversized_images_are_rejected_before_allocation() {
        let path = output_path("oversized");
        let error =
            export_canvas_png(&path, &[vec![[0.0, 0.0], [100_000.0, 100_000.0]]]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(!path.exists());
    }

    #[test]
    fn obsidian_canvas_exports_groups_text_and_edges_with_transparent_margin() {
        let path = output_path("obsidian");
        let canvas = serde_json::from_str(
            r#"{
                "nodes":[
                    {"id":"group","type":"group","x":-60,"y":-160,"width":610,"height":200,"label":"银行账户"},
                    {"id":"old","type":"text","text":"旧表 <allin>\n多行文字测试","x":-40,"y":-40,"width":250,"height":60},
                    {"id":"new","type":"text","text":"bank_accounts:type:allin","x":280,"y":-40,"width":250,"height":60}
                ],
                "edges":[{"id":"link","fromNode":"old","fromSide":"right","toNode":"new","toSide":"left"}]
            }"#,
        ).unwrap();
        export_obsidian_canvas_png(&path, &canvas).unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (674, 292));
        assert_eq!(image.get_pixel(0, 0)[3], 0);
        assert!(image.get_pixel(337, 210)[3] > 0);
        assert!(image.pixels().any(|pixel| pixel[3] == 255));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn obsidian_canvas_card_text_centres_wrapped_lines_and_keeps_overflow_at_the_top() {
        for (text, width, height, expected_lines, centred) in [
            ("H", 112.0, 28.0, 1, true),
            ("H", 112.0, 80.0, 1, true),
            ("H\nH", 112.0, 80.0, 2, true),
            ("HHHHHHHH", 42.0, 80.0, 2, true),
            ("H\nH\nH\nH", 112.0, 28.0, 1, false),
        ] {
            let path = output_path("obsidian-text");
            let canvas = ObsidianCanvas {
                nodes: vec![crate::obsidian_canvas::CanvasNode {
                    node_type: "text".into(),
                    width,
                    height,
                    text: Some(text.into()),
                    ..Default::default()
                }],
                ..Default::default()
            };
            export_obsidian_canvas_png(&path, &canvas).unwrap();
            let image = image::open(&path).unwrap().to_rgba8();
            let rows: Vec<_> = (1..height as u32)
                .filter(|y| {
                    (1..width as u32).any(|x| {
                        let pixel = image.get_pixel(x + PADDING as u32, y + PADDING as u32);
                        pixel[3] > 200 && pixel.0[..3].iter().all(|channel| *channel < 150)
                    })
                })
                .collect();
            let lines = rows
                .iter()
                .enumerate()
                .filter(|(index, y)| *index == 0 || **y > rows[index - 1] + 1)
                .count();
            let aligned = if centred {
                ((rows[0] + rows[rows.len() - 1]) as f64 / 2.0 - height / 2.0).abs() <= 2.0
            } else {
                rows[0] <= 14
            };
            assert_eq!((lines, aligned), (expected_lines, true), "{text:?}");
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn mindmap_transparent_edges_keep_their_unassociated_colors() {
        let path = output_path("mindmap-alpha");
        export_mindmap_png_with_theme(
            &path,
            &[MindNode {
                color: Some("#123456".into()),
                ..MindNode::default()
            }],
            MindMapLayout::Right,
            MindMapLineStyle::Curve,
            None,
            Theme {
                border: cpui::Color::hex(0x123456),
                ..Theme::light()
            },
        )
        .unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        let edges: Vec<_> = image
            .pixels()
            .filter(|pixel| (64..255).contains(&pixel[3]))
            .collect();
        assert!(
            !edges.is_empty()
                && edges.iter().all(|pixel| {
                    pixel.0[..3]
                        .iter()
                        .zip([0x12u8, 0x34, 0x56])
                        .all(|(actual, expected)| actual.abs_diff(expected) <= 2)
                })
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mindmap_export_renders_node_text_formatting_and_alignment() {
        let render = |text_style: serde_json::Value| {
            let node = serde_json::from_value(serde_json::json!({
                "id": "root", "text": "Formatting", "pos": [0.0, 0.0],
                "parent": null, "text_style": text_style,
            }))
            .unwrap();
            let path = output_path("mindmap-text-style");
            export_mindmap_document_png(
                &path,
                &Document {
                    mind_nodes: vec![node],
                    mind_style: crate::mindmap_theme::MindMapStyle::Minimal,
                    ..Document::default()
                },
                Theme::light(),
            )
            .unwrap();
            let image = image::open(&path).unwrap().to_rgba8();
            std::fs::remove_file(path).unwrap();
            image
        };
        let plain = render(serde_json::json!({}));
        for property in ["bold", "italic", "underline", "strikethrough"] {
            let mut style = serde_json::json!({});
            style[property] = true.into();
            assert!(render(style) != plain, "{property}");
        }
        let left = render(serde_json::json!({"align": "left", "text_color": "#e02a63"}));
        let right = render(serde_json::json!({"align": "right", "text_color": "#e02a63"}));
        let first_ink = |image: &image::RgbaImage| {
            image
                .enumerate_pixels()
                .filter(|(_, _, pixel)| pixel[3] > 240)
                .map(|(x, _, pixel)| (x, [pixel[0], pixel[1], pixel[2]]))
                .min_by_key(|(x, _)| *x)
                .unwrap()
        };
        assert!(first_ink(&left).0 < first_ink(&right).0);
        assert_eq!(first_ink(&left).1, [0xe0, 0x2a, 0x63]);
        assert!(render(serde_json::json!({"font_size": 22.0})) != plain);
    }

    #[test]
    fn mindmap_export_keeps_individual_shapes_fill_and_border() {
        let render = |shape| {
            let path = output_path("mindmap-node-shape");
            export_mindmap_document_png(
                &path,
                &Document {
                    mind_nodes: vec![MindNode {
                        color: Some("#ff666b".into()),
                        shape: Some(shape),
                        no_fill: true,
                        border_color: Some("#123456".into()),
                        ..MindNode::default()
                    }],
                    ..Document::default()
                },
                Theme::light(),
            )
            .unwrap();
            let image = image::open(&path).unwrap().to_rgba8();
            std::fs::remove_file(path).unwrap();
            image
        };
        let capsule = render(crate::mindmap_theme::MindMapStyle::Capsule);
        assert!(capsule != render(crate::mindmap_theme::MindMapStyle::Square));
        assert!(capsule
            .pixels()
            .any(|pixel| pixel.0 == [0x12, 0x34, 0x56, 255]));
        assert!(!capsule
            .pixels()
            .any(|pixel| pixel.0 == [0xff, 0x66, 0x6b, 255]));
    }

    #[test]
    fn mindmap_export_checks_physical_pixel_limits_before_allocation() {
        for position in [
            [4000.0, 0.0],
            [2100.0, 2100.0],
            [f32::NAN, 0.0],
            [f32::MAX, f32::MAX],
        ] {
            let path = output_path("mindmap-oversized");
            let error = export_mindmap_png(
                &path,
                &[
                    MindNode {
                        ..MindNode::default()
                    },
                    MindNode {
                        pos: position,
                        ..MindNode::default()
                    },
                ],
            )
            .unwrap_err();
            assert!(error.kind() == io::ErrorKind::InvalidInput && !path.exists());
        }
    }

    #[test]
    fn mindmap_png_contains_text_with_transparent_margin() {
        let path = output_path("mindmap");
        export_mindmap_png(
            &path,
            &[MindNode {
                id: "root".into(),
                text: "项目计划".into(),
                pos: [0.0, 0.0],
                parent: None,
                color: None,
                ..MindNode::default()
            }],
        )
        .unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (896, 464));
        assert_eq!(image.get_pixel(0, 0)[3], 0);
        assert!(image
            .pixels()
            .any(|pixel| pixel[0] > 248 && pixel[1] > 248 && pixel[2] > 248 && pixel[3] > 200));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mindmap_links_join_actual_node_positions() {
        let path = output_path("links");
        export_mindmap_png(
            &path,
            &[
                MindNode {
                    id: "root".into(),
                    pos: [-200.0, 0.0],
                    ..MindNode::default()
                },
                MindNode {
                    id: "child".into(),
                    pos: [200.0, 0.0],
                    parent: Some("root".into()),
                    ..MindNode::default()
                },
            ],
        )
        .unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (2416, 464));
        let color = Theme::light().border_strong;
        assert_eq!(
            image.get_pixel(1248, 232).0,
            [
                (color.r * 255.0).round() as u8,
                (color.g * 255.0).round() as u8,
                (color.b * 255.0).round() as u8,
                255,
            ],
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mindmap_presets_export_the_same_node_styles_and_branch_colours() {
        use crate::mindmap_layout::{arrange_mindmap, MindMapStructure};
        use crate::mindmap_theme::{MindMapPalette, MindMapStyle};

        for (structure, style) in MindMapStructure::ALL
            .into_iter()
            .zip(MindMapStyle::ALL.into_iter().cycle())
        {
            let mut document = Document {
                mind_nodes: [
                    ("root", None),
                    ("first", Some("root")),
                    ("second", Some("root")),
                    ("leaf", Some("first")),
                ]
                .into_iter()
                .map(|(id, parent)| MindNode {
                    id: id.into(),
                    text: id.into(),
                    parent: parent.map(str::to_owned),
                    ..MindNode::default()
                })
                .collect(),
                mind_palette: MindMapPalette::Dawn,
                mind_style: style,
                mind_structure: structure,
                mind_layout: structure.default_layout(),
                ..Document::default()
            };
            arrange_mindmap(
                &mut document.mind_nodes,
                document.mind_layout,
                document.mind_structure,
            );
            let path = output_path("mindmap-preset");
            export_mindmap_document_png(&path, &document, Theme::light()).unwrap();
            let exported = image::open(&path).unwrap().to_rgba8();
            let expected = node_appearance(
                &document.mind_nodes[0],
                &document.mind_nodes,
                document.mind_palette,
                style,
                Theme::light(),
            );
            let color = if matches!(
                style,
                MindMapStyle::Minimal | MindMapStyle::Outline | MindMapStyle::Underline
            ) {
                expected.ink
            } else {
                expected.fill
            };
            let rgb = [
                (color.r * 255.0).round() as u8,
                (color.g * 255.0).round() as u8,
                (color.b * 255.0).round() as u8,
            ];
            assert!(
                exported.pixels().any(|pixel| {
                    pixel.0[..3]
                        .iter()
                        .zip(rgb)
                        .all(|(actual, expected)| actual.abs_diff(expected) <= 1)
                        && pixel[3] > 250
                }),
                "{style:?}"
            );
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn mindmap_export_keeps_node_and_connection_styles() {
        for line_style in [
            MindMapLineStyle::Curve,
            MindMapLineStyle::Straight,
            MindMapLineStyle::RightAngle,
        ] {
            let path = output_path("styled-mindmap");
            export_mindmap_png_with_style(
                &path,
                &[
                    MindNode {
                        id: "root".into(),
                        pos: [-200.0, 0.0],
                        color: Some("#123456".into()),
                        ..MindNode::default()
                    },
                    MindNode {
                        id: "child".into(),
                        pos: [200.0, 120.0],
                        parent: Some("root".into()),
                        color: Some("#abcdef".into()),
                        ..MindNode::default()
                    },
                ],
                MindMapLayout::Down,
                line_style,
                "#00ff00",
            )
            .unwrap();
            let image = image::open(&path).unwrap().to_rgba8();
            assert_eq!(image.get_pixel(448, 232).0, [0x12, 0x34, 0x56, 255]);
            assert_eq!(image.get_pixel(2048, 712).0, [0xab, 0xcd, 0xef, 255]);
            assert!(image
                .pixels()
                .any(|pixel| pixel[0] < 20 && pixel[1] > 240 && pixel[2] < 20));
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn mindmap_document_export_includes_annotations_and_relations() {
        let path = output_path("mindmap-annotations");
        let document = Document {
            mind_nodes: vec![
                MindNode {
                    id: "left".into(),
                    pos: [-200.0, 0.0],
                    ..MindNode::default()
                },
                MindNode {
                    id: "right".into(),
                    pos: [200.0, 0.0],
                    ..MindNode::default()
                },
            ],
            mind_groups: vec![crate::model::MindMapGroup {
                id: "boundary".into(),
                node_ids: vec!["left".into(), "right".into()],
                text: "外框".into(),
                kind: crate::model::MindMapGroupKind::Boundary,
                pattern: crate::model::MindMapLinePattern::Dashed,
            }],
            mind_relations: vec![crate::model::MindMapRelation {
                id: "relation".into(),
                from: "left".into(),
                to: "right".into(),
                text: "关联关系".into(),
                pattern: crate::model::MindMapLinePattern::Dashed,
                ..crate::model::MindMapRelation::default()
            }],
            ..Document::default()
        };
        export_mindmap_document_png(&path, &document, Theme::light()).unwrap();
        let image = image::open(&path).unwrap().to_rgba8();
        assert!(image.height() > 208);
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        std::fs::remove_file(path).unwrap();
    }
}
