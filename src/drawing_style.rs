use crate::style_color::{format_color, format_rgba, style_color};
use cpui::{Color, CursorIcon, IconName, Key, Rect, Sizing, Ui};
use giorgio_workbench::mindmap_render::parse_map_color;
use giorgio_workbench::mindmap_theme::{MindMapPalette, MindMapStyle};
use giorgio_workbench::model::{
    MindMapLineEnd, MindMapLinePattern, MindMapLineStyle, MindMapLineWidth, MindNodeTextAlign,
};
use giorgio_workbench::obsidian_canvas::{
    paint_canvas_connection, CanvasEdgeStyle, CanvasNode, CanvasNodeStyle, CanvasPenStyle, CanvasStyle,
};

fn property(ui: &mut Ui<'_>, label: &str, controls: impl FnOnce(&mut Ui<'_>)) {
    ui.row().w_fill().gap(10).items_center().children(|ui| {
        ui.text(label).w(48);
        controls(ui);
    });
}

fn canvas_alignment(ui: &mut Ui<'_>, align: &mut Option<MindNodeTextAlign>) -> bool {
    let mut changed = false;
    let border = ui.theme().border;
    ui.row()
        .w_fill()
        .gap(1)
        .rounded(6)
        .bg(border)
        .children(|ui| {
            for option in [
                MindNodeTextAlign::Left,
                MindNodeTextAlign::Center,
                MindNodeTextAlign::Right,
            ] {
                let response = ui
                    .canvas(Sizing::FILL, 30)
                    .rounded(5)
                    .aria_role(cpui::accesskit::Role::RadioButton)
                    .aria_label(match option {
                        MindNodeTextAlign::Left => "左对齐",
                        MindNodeTextAlign::Center => "居中",
                        MindNodeTextAlign::Right => "右对齐",
                    })
                    .aria_value(if *align == Some(option) {
                        "已选择"
                    } else {
                        "未选择"
                    })
                    .keys(&[Key::Space, Key::Enter])
                    .paint(|p| {
                        let (w, h) = p.size();
                        let theme = *p.theme();
                        if *align == Some(option) {
                            p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.secondary);
                        }
                        for (index, length) in [16.0, 12.0, 16.0].into_iter().enumerate() {
                            let x = match option {
                                MindNodeTextAlign::Left => 8.0,
                                MindNodeTextAlign::Center => (w - length) / 2.0,
                                MindNodeTextAlign::Right => w - length - 8.0,
                            };
                            let y = 8.0 + index as f32 * 7.0;
                            p.line((x, y), (x + length, y), 1.8, theme.foreground);
                        }
                    });
                if response.clicked()
                    || ui.key_pressed_on(&response, Key::Space)
                    || ui.key_pressed_on(&response, Key::Enter)
                {
                    *align = Some(option);
                    changed = true;
                }
            }
        });
    changed
}

enum NodeChange {
    Shape(MindMapStyle),
    Fill(bool),
    Color(Option<String>),
    Border(Option<String>),
    FontSize(f32),
    TextColor(Option<String>),
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strikethrough(bool),
    Align(MindNodeTextAlign),
}

impl NodeChange {
    fn apply(&self, style: &mut CanvasNodeStyle) {
        match self {
            Self::Shape(value) => style.shape = Some(*value),
            Self::Fill(value) => style.no_fill = *value,
            Self::Color(value) => style.color = value.clone(),
            Self::Border(value) => style.border_color = value.clone(),
            Self::FontSize(value) => style.text_style.font_size = *value,
            Self::TextColor(value) => style.text_style.text_color = value.clone(),
            Self::Bold(value) => style.text_style.bold = *value,
            Self::Italic(value) => style.text_style.italic = *value,
            Self::Underline(value) => style.text_style.underline = *value,
            Self::Strikethrough(value) => style.text_style.strikethrough = *value,
            Self::Align(value) => style.text_style.align = *value,
        }
    }
}

fn node_controls(
    ui: &mut Ui<'_>,
    nodes: &[CanvasNode],
    canvas_style: &CanvasStyle,
    show_shape: bool,
    show_text: bool,
    recent: &mut Vec<Color>,
) -> Vec<NodeChange> {
    let Some(node) = nodes.first() else {
        return Vec::new();
    };
    let theme = ui.theme();
    let styles: Vec<_> = nodes.iter().map(|node| node.style(canvas_style)).collect();
    let mut style = node.style(canvas_style);
    let appearance = node.appearance(canvas_style, theme);
    let mut changes = Vec::new();
    ui.column().w_fill().gap(12).children(|ui| {
        if show_shape {
            property(ui, "外形", |ui| {
                let mut shape = styles.iter().all(|other| other.shape.unwrap_or_default() == style.shape.unwrap_or_default())
                    .then_some(style.shape.unwrap_or_default());
                let mut options = vec![
                    (None, "混合"),
                    (Some(MindMapStyle::Rounded), "圆角卡片"),
                    (Some(MindMapStyle::Square), "直角卡片"),
                    (Some(MindMapStyle::Minimal), "纯文本"),
                ];
                if let Some(current) = shape.filter(|current| !matches!(current,
                    MindMapStyle::Rounded | MindMapStyle::Square | MindMapStyle::Minimal)) {
                    options.push((Some(current), current.label()));
                }
                if ui.select(&mut shape, &options)
                .disabled_options(&[None])
                .w(Sizing::FILL)
                .small()
                .aria_label("卡片外形")
                .changed() {
                    if let Some(shape) = shape {
                        style.shape = Some(shape);
                        changes.push(NodeChange::Shape(shape));
                    }
                }
            });
        }
        if !show_shape || !styles.iter().all(|other| other.shape == Some(MindMapStyle::Minimal))
            || changes.iter().any(|change| matches!(change, NodeChange::Shape(shape) if *shape != MindMapStyle::Minimal)) {
            property(ui, "填充", |ui| {
                let mut no_fill = styles.iter().all(|other| other.no_fill == style.no_fill).then_some(style.no_fill);
                if ui.select(&mut no_fill, &[(None, "混合"), (Some(false), "颜色"), (Some(true), "无")])
                    .disabled_options(&[None]).w(80).small().aria_label("填充方式").changed() {
                    if let Some(no_fill) = no_fill {
                        changes.push(NodeChange::Fill(no_fill));
                    }
                }
                let mut color = appearance.fill;
                let mixed = nodes.iter().any(|other| other.appearance(canvas_style, theme).fill != appearance.fill);
                let (changed, reset) = style_color(
                    ui, ("填充颜色", "填充不透明度"), &mut color, no_fill == Some(true), mixed,
                    canvas_style.palette, recent,
                );
                if changed || reset {
                    changes.push(NodeChange::Color((!reset).then(|| {
                        if nodes.iter().any(|node| node.node_type == "group") {
                            format_rgba(color)
                        } else {
                            format_color(color)
                        }
                    })));
                }
            });
            property(ui, "边框", |ui| {
                let mut color = parse_map_color(style.border_color.as_deref(), appearance.ink);
                let mixed = styles.iter().any(|other| other.border_color != style.border_color);
                let (changed, reset) = style_color(
                    ui, ("边框颜色", "边框不透明度"), &mut color, false, mixed,
                    canvas_style.palette, recent,
                );
                if changed || reset {
                    changes.push(NodeChange::Border((!reset).then(|| format_color(color))));
                }
            });
        }
        if show_text {
            ui.separator();
            property(ui, "字号", |ui| {
                let mut size = f64::from(style.text_style.font_size);
                if styles.iter().any(|other| other.text_style.font_size != style.text_style.font_size) {
                    let mut choice = None;
                    let mut options = vec![(None, "混合".to_owned())];
                    options.extend((8..=30).map(|size| (Some(size), size.to_string())));
                    if ui.select(&mut choice, &options).disabled_options(&[None])
                        .w(76).small().aria_label("文字字号").changed() {
                        if let Some(size) = choice {
                            changes.push(NodeChange::FontSize(size as f32));
                        }
                    }
                } else if ui.number_input(&mut size, 8.0..=30.0)
                    .step(1.0).decimals(0).w(64).small().aria_label("文字字号").changed() {
                    changes.push(NodeChange::FontSize(size as f32));
                }
                let mut color = appearance.text;
                let mixed = nodes.iter().any(|other| other.appearance(canvas_style, theme).text != appearance.text);
                let (changed, reset) = style_color(
                    ui, ("文字颜色", "文字不透明度"), &mut color, false, mixed,
                    canvas_style.palette, recent,
                );
                if changed || reset {
                    changes.push(NodeChange::TextColor((!reset).then(|| format_color(color))));
                }
            });
            style.text_style.bold = styles.iter().all(|other| other.text_style.bold);
            style.text_style.italic = styles.iter().all(|other| other.text_style.italic);
            style.text_style.strikethrough = styles.iter().all(|other| other.text_style.strikethrough);
            style.text_style.underline = styles.iter().all(|other| other.text_style.underline);
            ui.row().w_fill().gap(2).rounded(6).border(1, theme.border).children(|ui| {
                for (label, glyph, active) in [
                    ("加粗", "B", &mut style.text_style.bold),
                    ("斜体", "I", &mut style.text_style.italic),
                    ("删除线", "S̶", &mut style.text_style.strikethrough),
                    ("下划线", "U̲", &mut style.text_style.underline),
                ] {
                    if ui.button(glyph).w_fill().small().aria_label(label).tooltip(label)
                        .when(*active, |button| button.variant(cpui::ButtonVariant::Secondary))
                        .when(!*active, |button| button.ghost()).clicked() {
                        *active = !*active;
                        changes.push(match label {
                            "加粗" => NodeChange::Bold(*active),
                            "斜体" => NodeChange::Italic(*active),
                            "删除线" => NodeChange::Strikethrough(*active),
                            _ => NodeChange::Underline(*active),
                        });
                    }
                }
            });
            let mut align = styles.iter().all(|other| other.text_style.align == style.text_style.align)
                .then_some(style.text_style.align);
            if canvas_alignment(ui, &mut align) {
                if let Some(align) = align {
                    changes.push(NodeChange::Align(align));
                }
            }
        }
    });
    changes
}

fn connection_preview(p: &mut cpui::Painter<'_>, line_style: MindMapLineStyle) {
    let (w, h) = p.size();
    let color = p.theme().foreground;
    let style = CanvasStyle {
        line_style,
        ..CanvasStyle::default()
    };
    paint_canvas_connection(
        p,
        (Rect::new(8.0, h * 0.25 - 3.0, 6.0, 6.0), "right"),
        (Rect::new(w - 14.0, h * 0.75 - 3.0, 6.0, 6.0), "left"),
        1.0,
        color,
        &style,
        true,
    );
}

fn connection_controls(
    ui: &mut Ui<'_>,
    style: &mut CanvasEdgeStyle,
    palette: MindMapPalette,
    recent: &mut Vec<Color>,
) {
    ui.column().w_fill().gap(12).children(|ui| {
        property(ui, "路径", |ui| {
            let trigger = ui
                .button(match style.line_style {
                    MindMapLineStyle::Curve => "曲线",
                    MindMapLineStyle::RightAngle => "折线",
                    _ => style.line_style.label(),
                })
                .outline()
                .small()
                .w_fill()
                .icon_end(IconName::ChevronDown)
                .aria_label("连线路径")
                .response();
            ui.popover(&trigger).w(260).children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    for (option, label) in [
                        (MindMapLineStyle::Curve, "曲线"),
                        (MindMapLineStyle::Straight, "直线"),
                        (MindMapLineStyle::RightAngle, "折线"),
                    ] {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            let preview = ui
                                .canvas(112, 44)
                                .rounded(6)
                                .aria_role(cpui::accesskit::Role::RadioButton)
                                .aria_label(label)
                                .aria_value(if style.line_style == option {
                                    "已选择"
                                } else {
                                    "未选择"
                                })
                                .keys(&[Key::Space, Key::Enter])
                                .paint(|p| {
                                    let (w, h) = p.size();
                                    if style.line_style == option || p.response().hovered() {
                                        let background = p.theme().secondary;
                                        p.rounded(Rect::new(0.0, 0.0, w, h), 6.0, background);
                                    }
                                    connection_preview(p, option);
                                });
                            ui.text(label);
                            if preview.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if preview.clicked()
                                || ui.key_pressed_on(&preview, Key::Space)
                                || ui.key_pressed_on(&preview, Key::Enter)
                            {
                                style.line_style = option;
                                ui.close_popover();
                            }
                        });
                    }
                });
            });
        });
        property(ui, "粗细", |ui| {
            ui.select(
                &mut style.line_width,
                &MindMapLineWidth::ALL.map(|option| (option, option.label())),
            )
            .w(Sizing::FILL)
            .small()
            .aria_label("连线粗细");
        });
        property(ui, "线型", |ui| {
            ui.select(
                &mut style.line_pattern,
                &[
                    (MindMapLinePattern::None, "无"),
                    (MindMapLinePattern::Solid, "实线"),
                    (MindMapLinePattern::Dashed, "虚线"),
                    (MindMapLinePattern::Dotted, "点线"),
                ],
            )
            .w(Sizing::FILL)
            .small()
            .aria_label("连线线型");
        });
        property(ui, "终点", |ui| {
            ui.select(
                &mut style.line_end,
                &MindMapLineEnd::ALL.map(|option| (option, option.label())),
            )
            .w(Sizing::FILL)
            .small()
            .aria_label("连线终点");
        });
        property(ui, "颜色", |ui| {
            let mut color = parse_map_color(style.line_color.as_deref(), ui.theme().border_strong);
            let (changed, reset) = style_color(
                ui, ("连线颜色", "连线不透明度"), &mut color, false, false, palette, recent,
            );
            if changed || reset {
                style.line_color = (!reset).then(|| format_color(color));
            }
        });
    });
}

impl crate::App {
    pub(crate) fn drawing_style_panel(&mut self, ui: &mut Ui<'_>, pen: bool) -> bool {
        if !self.view.drawing.style_open {
            return false;
        }
        let theme = ui.theme();
        let mut style = self.document.canvas_style.clone();
        let mut brush = CanvasPenStyle {
            width: style.pen_width(),
            color: style.pen_color().map(str::to_owned),
        };
        let recent = &mut self.view.drawing.recent_colors;
        let canvas = self.document.obsidian_canvas.as_ref().filter(|_| !pen);
        let nodes: Vec<_> = canvas
            .into_iter()
            .flat_map(|canvas| &canvas.nodes)
            .filter(|node| {
                self.selected_nodes.contains(&node.id)
                    || self.selected_node.as_ref() == Some(&node.id)
            })
            .cloned()
            .collect();
        let edge = canvas.and_then(|canvas| {
            canvas
                .edges
                .iter()
                .find(|edge| self.view.drawing.selected_edge.as_ref() == Some(&edge.id))
                .cloned()
        });
        let target: Vec<_> = nodes
            .iter()
            .map(|node| format!("node:{}", node.id))
            .chain(edge.iter().map(|edge| format!("edge:{}", edge.id)))
            .chain(pen.then(|| "pen".to_owned()))
            .collect();
        if target.is_empty() || target != self.view.drawing.style_target {
            self.view.drawing.canvas_tab = target.is_empty();
            self.view.drawing.style_target = target;
        }
        let mut changed = false;
        ui.column()
            .w(320)
            .h_fill()
            .rounded(theme.radius_lg)
            .bg(theme.surface)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .px(16)
                    .pt(8)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let label = if pen {
                            "画笔".to_owned()
                        } else if edge.is_some() {
                            "连线".to_owned()
                        } else if nodes.len() > 1 {
                            format!("多选 · {}", nodes.len())
                        } else if nodes.first().is_some_and(|node| node.node_type == "group") {
                            "分组".to_owned()
                        } else {
                            "卡片".to_owned()
                        };
                        if !self.view.drawing.style_target.is_empty() {
                            ui.tabs(
                                &mut self.view.drawing.canvas_tab,
                                &[(false, label.as_str()), (true, "画布")],
                            )
                            .line()
                            .aria_label("画板样式面板");
                        } else {
                            ui.tabs(&mut self.view.drawing.canvas_tab, &[(true, "画布")])
                                .line()
                                .aria_label("画板样式面板");
                        }
                    });
                ui.scroll()
                    .fill()
                    .px(20)
                    .pt(12)
                    .pb(18)
                    .gap(16)
                    .children(|ui| {
                        if self.view.drawing.canvas_tab {
                            ui.collapsible("显示").default_open(true).children(|ui| {
                                let mut show_grid = !style.hide_grid;
                                ui.switch(&mut show_grid, "点阵网格");
                                style.hide_grid = !show_grid;
                            });
                            for (node_type, label) in
                                [("text", "默认卡片"), ("group", "默认分组")]
                            {
                                ui.separator();
                                ui.collapsible(label).default_open(false).children(|ui| {
                                    let node = CanvasNode {
                                        node_type: node_type.into(),
                                        ..CanvasNode::default()
                                    };
                                    let changes = node_controls(
                                        ui,
                                        std::slice::from_ref(&node),
                                        &style,
                                        node_type == "text",
                                        true,
                                        recent,
                                    );
                                    let target = if node_type == "group" {
                                        &mut style.group
                                    } else {
                                        &mut style.node
                                    };
                                    for change in changes {
                                        change.apply(target);
                                    }
                                });
                            }
                            ui.separator();
                            ui.collapsible("默认连线")
                                .default_open(false)
                                .children(|ui| {
                                    let mut connection = CanvasEdgeStyle {
                                        line_style: style.line_style,
                                        line_pattern: style.line_pattern,
                                        line_width: style.line_width,
                                        line_end: style.line_end,
                                        line_color: style.line_color.clone(),
                                    };
                                    connection_controls(
                                        ui, &mut connection, style.palette, recent,
                                    );
                                    style.line_style = connection.line_style;
                                    style.line_pattern = connection.line_pattern;
                                    style.line_width = connection.line_width;
                                    style.line_end = connection.line_end;
                                    style.line_color = connection.line_color;
                                });
                            ui.separator();
                            if ui
                                .button("重设画布样式")
                                .outline()
                                .w_fill()
                                .small()
                                .clicked()
                            {
                                style = CanvasStyle::default();
                            }
                        } else if let Some(edge) = &edge {
                            let mut connection = edge.style(&style);
                            connection_controls(ui, &mut connection, style.palette, recent);
                            let mut from_side =
                                edge.from_side.as_deref().unwrap_or("right").to_owned();
                            let mut to_side = edge.to_side.as_deref().unwrap_or("left").to_owned();
                            ui.separator();
                            for (label, side) in
                                [("起点侧", &mut from_side), ("终点侧", &mut to_side)]
                            {
                                property(ui, label, |ui| {
                                    ui.select(
                                        side,
                                        &[
                                            ("top".to_owned(), "上"),
                                            ("right".to_owned(), "右"),
                                            ("bottom".to_owned(), "下"),
                                            ("left".to_owned(), "左"),
                                        ],
                                    )
                                    .w(Sizing::FILL)
                                    .small()
                                    .aria_label(label);
                                });
                            }
                            ui.separator();
                            let reset = ui
                                .button("重设连线样式")
                                .outline()
                                .w_fill()
                                .small()
                                .clicked();
                            if let Some(target) =
                                self.document.obsidian_canvas.as_mut().and_then(|canvas| {
                                    canvas.edges.iter_mut().find(|target| target.id == edge.id)
                                })
                            {
                                if reset {
                                    changed |= target.extra.remove("workbenchStyle").is_some();
                                } else if connection != edge.style(&style) {
                                    target.set_style(&connection);
                                    changed = true;
                                }
                                if from_side != edge.from_side.as_deref().unwrap_or("right") {
                                    target.from_side = Some(from_side);
                                    changed = true;
                                }
                                if to_side != edge.to_side.as_deref().unwrap_or("left") {
                                    target.to_side = Some(to_side);
                                    changed = true;
                                }
                            }
                        } else if let Some(node) = nodes.first() {
                            let show_shape = nodes.iter().all(|node| node.node_type != "group");
                            let show_text = nodes
                                .iter()
                                .all(|node| matches!(node.node_type.as_str(), "text" | "group"));
                            let changes = node_controls(
                                ui, &nodes, &style, show_shape, show_text, recent,
                            );
                            let mut size = (node.width, node.height);
                            if nodes.len() == 1 {
                                ui.separator();
                                ui.collapsible("尺寸").default_open(true).children(|ui| {
                                    for (label, value) in
                                        [("宽度", &mut size.0), ("高度", &mut size.1)]
                                    {
                                        property(ui, label, |ui| {
                                            ui.number_input(value, 1.0..=f64::MAX)
                                                .step(8.0)
                                                .decimals(0)
                                                .w(Sizing::FILL)
                                                .small()
                                                .aria_label(label);
                                        });
                                    }
                                });
                            }
                            ui.separator();
                            let reset = ui
                                .button("重设选中样式")
                                .outline()
                                .w_fill()
                                .small()
                                .clicked();
                            if let Some(canvas) = self.document.obsidian_canvas.as_mut() {
                                for target in canvas
                                    .nodes
                                    .iter_mut()
                                    .filter(|target| nodes.iter().any(|node| node.id == target.id))
                                {
                                    if reset {
                                        changed |= target.extra.remove("workbenchStyle").is_some();
                                    } else if !changes.is_empty() {
                                        let mut node_style = target.style(&style);
                                        for change in &changes {
                                            change.apply(&mut node_style);
                                        }
                                        if node_style != target.style(&style) {
                                            target.set_style(&node_style);
                                            changed = true;
                                        }
                                    }
                                    if nodes.len() == 1 && (target.width, target.height) != size {
                                        target.width = size.0;
                                        target.height = size.1;
                                        changed = true;
                                    }
                                }
                            }
                        } else if pen {
                            ui.column().w_fill().gap(12).children(|ui| {
                                property(ui, "粗细", |ui| {
                                    ui.select(
                                        &mut brush.width,
                                        &MindMapLineWidth::ALL
                                            .map(|option| (option, option.label())),
                                    )
                                    .w(Sizing::FILL)
                                    .small()
                                    .aria_label("画笔粗细");
                                });
                                property(ui, "颜色", |ui| {
                                    let mut color = parse_map_color(
                                        brush.color.as_deref(),
                                        theme.foreground,
                                    );
                                    let (changed, reset) = style_color(
                                        ui,
                                        ("画笔颜色", "画笔不透明度"),
                                        &mut color,
                                        false,
                                        false,
                                        style.palette,
                                        recent,
                                    );
                                    if changed || reset {
                                        brush.color = (!reset).then(|| format_color(color));
                                    }
                                });
                            });
                            ui.separator();
                            if ui.button("重设画笔").outline().w_fill().small().clicked() {
                                brush = CanvasPenStyle::default();
                            }
                        }
                    });
            });
        if brush.width != style.pen_width() || brush.color.as_deref() != style.pen_color() {
            style.pen = Some(brush);
        }
        if style != self.document.canvas_style {
            self.document.canvas_style = style.clone();
            if let Some(canvas) = self.document.obsidian_canvas.as_mut() {
                canvas.set_style(&style);
            }
            changed = true;
        }
        changed
    }
}
