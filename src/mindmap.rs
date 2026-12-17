use crate::drawing::{paint_selection, world_point};
use crate::style_color::{format_color, style_color};
use crate::*;
use cpui::{Color, CursorIcon, IconName, Key, Rect, Sizing, Ui};
use giorgio_workbench::mindmap_layout::{
    arrange_mindmap_with_groups, arrange_mindmap_with_options, arrange_summary_branches,
    paint_mindmap_connections, paint_structure_connection_with_end,
    paint_structure_grid, resize_mindmap_node, MindMapLayoutOptions, MindMapStructure, MindMapTableStyle,
    DEFAULT_LEVEL_SPACING,
};
use giorgio_workbench::mindmap_render::{
    group_hit_test, group_label_bounds, node_font, summary_node,
    node_half_height, node_half_width, node_text_line_count, paint_branch_shape, paint_group, paint_line_end,
    paint_node_border, paint_node_with_style, paint_relation, paint_relation_line,
    paint_relation_path, paint_shape_preview, relation_handle_position, relation_hit_test,
    relation_label_bounds, relation_path, set_node_editor_height, set_node_layout_style,
    NODE_HALF_HEIGHT, NODE_HALF_WIDTH,
};
use giorgio_workbench::mindmap_theme::{MindMapPalette, MindMapStyle};
use giorgio_workbench::model::{
    MindMapLineEnd, MindMapLineWidth, MindNodeTextAlign, MindNodeTextStyle,
};

const NODE_ALIGNMENT_SNAP_DISTANCE: f32 = 12.0;
const NODE_ALIGNMENT_RELEASE_DISTANCE: f32 = 18.0;
const STYLE_CONTROL_WIDTH: f32 = 92.0;
const HISTORY_LIMIT: usize = 100;

#[cfg(test)]
fn arrange_mindmap(nodes: &mut [MindNode], layout: MindMapLayout) {
    giorgio_workbench::mindmap_layout::arrange_mindmap(nodes, layout, MindMapStructure::Logic);
}

fn mindmap_branch(nodes: &[MindNode], roots: &BTreeSet<String>) -> BTreeSet<String> {
    let mut branch = roots.clone();
    loop {
        let children: Vec<_> = nodes
            .iter()
            .filter(|node| {
                !branch.contains(&node.id)
                    && node.parent.as_ref().is_some_and(|id| branch.contains(id))
            })
            .map(|node| node.id.clone())
            .collect();
        if children.is_empty() {
            return branch;
        }
        branch.extend(children);
    }
}

fn map_property<R>(ui: &mut Ui<'_>, label: &str, controls: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row().w_fill().gap(10).items_center().children(|ui| {
        ui.text(label).w(48);
        controls(ui)
    })
}

fn map_select(ui: &mut Ui<'_>, label: &str, value: &str) -> cpui::Response {
    map_property(
        ui,
        match label {
            "配色方案" => "配色",
            "排版方向" => "方向",
            "连线样式" => "连线",
            _ => label,
        },
        |ui| {
            ui.button(value)
                .outline()
                .small()
                .w_fill()
                .icon_end(IconName::ChevronDown)
                .aria_label(label)
                .response()
        },
    )
}

fn map_color(ui: &mut Ui<'_>, label: &str, color: &mut Color, disabled: bool) -> (bool, bool) {
    let mut changed = false;
    let mut reset = false;
    let trigger = ui
        .canvas(Sizing::FILL, 28)
        .rounded(5)
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .keys(&[Key::Space, Key::Enter])
        .paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
            p.rounded(
                Rect::new(1.0, 1.0, w - 2.0, h - 2.0),
                4.0,
                if disabled { theme.secondary } else { *color },
            );
        });
    if !disabled {
        ui.popover(&trigger).w(300).children(|ui| {
            if let Some(preset) = crate::ui::color_presets(ui, *color, false) {
                *color = preset;
                changed = true;
            }
            ui.separator();
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                changed |= ui
                    .color_picker(color)
                    .presets(&crate::ui::COLORS)
                    .aria_label(format!("自定义{label}"))
                    .changed();
                ui.spacer();
                reset = ui.button("恢复").ghost().small().clicked();
            });
        });
    }
    (changed, reset)
}

fn map_shape_picker(ui: &mut Ui<'_>, shape: &mut MindMapStyle) -> bool {
    let theme = ui.theme();
    let trigger = ui.stack().h(theme.row_height).items_center().children(|ui| {
        let response = ui
            .button("")
            .outline()
            .small()
            .w(72)
            .aria_label("节点形状")
            .aria_value(shape.label())
            .response();
        ui.canvas(72, 24).pointer_events_none().paint(|p| {
            paint_shape_preview(p, *shape, (28.0, 12.0), 0.5);
            p.icon(IconName::ChevronDown, Rect::new(55.0, 6.0, 12.0, 12.0), theme.foreground);
        });
        response
    });
    let anchor = trigger.rect();
    let below = ui.window_size().1 - anchor.bottom();
    let above = below < anchor.y;
    let height = (below.max(anchor.y) - 22.0).clamp(96.0, 550.0);
    let surface = theme.surface.mix(theme.muted, 0.55);
    let before = *shape;
    let popover_theme = cpui::Theme {
        spacing: 0.0,
        surface: surface.alpha(0.0),
        border: theme.border.alpha(0.0),
        shadow: theme.shadow.alpha(if theme.is_dark() { 0.32 } else { 0.14 }),
        ..theme
    };
    ui.with_theme(popover_theme, |ui| {
        ui.popover(&trigger)
            .align(cpui::Align::End)
            .side(if above { cpui::Side::Top } else { cpui::Side::Bottom })
            .w(242)
            .children(|ui| {
                let pointer = |ui: &mut Ui<'_>| {
                    ui.canvas(Sizing::FILL, 11).pointer_events_none().paint(|p| {
                        let x = p.size().0 - anchor.w / 2.0 + 1.0;
                        let (base, tip) = if above { (0.0, 11.0) } else { (11.0, 0.0) };
                        let mut path = cpui::Path::new();
                        path.move_to(x - 13.0, base)
                            .line_to(x - 3.0, tip + (base - tip) * 0.18)
                            .quad_to(x, tip, x + 3.0, tip + (base - tip) * 0.18)
                            .line_to(x + 13.0, base)
                            .close();
                        p.fill_path(&path, cpui::FillRule::NonZero, surface);
                    });
                };
                if !above {
                    pointer(ui);
                }
                ui.scroll()
                    .w_fill()
                    .h(height)
                    .bg(surface)
                    .rounded(12)
                    .scrollbar(cpui::Scrollbar::Auto)
                    .px(12)
                    .pt(15)
                    .pb(10)
                    .gap(1)
                    .children(|ui| {
                        for (title, options) in MindMapStyle::SHAPE_GROUPS {
                            ui.text(title).font_semibold().text_size(13).line_height(18).ml(4);
                            ui.grid_cols(3).w_fill().gap(0).children(|ui| {
                                for &option in options {
                                    let selected = *shape == option;
                                    let tile = ui
                                        .canvas(Sizing::FILL, 48)
                                        .rounded(7)
                                        .aria_role(cpui::accesskit::Role::RadioButton)
                                        .aria_label(option.label())
                                        .aria_value(if selected { "已选择" } else { "未选择" })
                                        .keys(&[Key::Space, Key::Enter])
                                        .paint(|p| {
                                            let (w, h) = p.size();
                                            if selected || p.response().hovered() {
                                                p.rounded(
                                                    Rect::new(3.0, 2.0, w - 6.0, h - 4.0),
                                                    7.0,
                                                    if selected {
                                                        theme.accent.alpha(0.12)
                                                    } else {
                                                        theme.secondary
                                                    },
                                                );
                                            }
                                            paint_shape_preview(p, option, (w / 2.0, h / 2.0), 1.0);
                                        });
                                    ui.tooltip(&tile, option.label());
                                    if tile.hovered() {
                                        ui.set_cursor(CursorIcon::Pointer);
                                    }
                                    if tile.clicked()
                                        || ui.key_pressed_on(&tile, Key::Space)
                                        || ui.key_pressed_on(&tile, Key::Enter)
                                    {
                                        *shape = option;
                                        ui.close_popover();
                                        ui.focus(&trigger);
                                    }
                                }
                            });
                        }
                    });
                if above {
                    pointer(ui);
                }
            });
    });
    *shape != before
}

fn map_border_style(ui: &mut Ui<'_>, pattern: &mut MindMapLinePattern) -> bool {
    let mut changed = false;
    let trigger = ui
        .canvas(STYLE_CONTROL_WIDTH, 28)
        .rounded(5)
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label("边框样式")
        .aria_value(if *pattern == MindMapLinePattern::None {
            "无边框"
        } else {
            pattern.label()
        })
        .keys(&[Key::Space, Key::Enter])
        .paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
            p.rounded(
                Rect::new(1.0, 1.0, w - 2.0, h - 2.0),
                4.0,
                if p.response().hovered() {
                    theme.secondary
                } else {
                    theme.surface
                },
            );
            if *pattern == MindMapLinePattern::None {
                p.text(
                    cpui::Font::ui(12.0),
                    (12.0, h / 2.0 - 8.0),
                    "无边框",
                    theme.foreground,
                );
            } else {
                paint_node_border(
                    p,
                    Rect::new(25.0, 8.0, 24.0, 13.0),
                    4.0,
                    1.5,
                    theme.foreground,
                    *pattern,
                    false,
                );
            }
            p.line(
                (w - 17.0, h / 2.0 - 2.0),
                (w - 13.0, h / 2.0 + 2.0),
                1.4,
                theme.foreground,
            );
            p.line(
                (w - 13.0, h / 2.0 + 2.0),
                (w - 9.0, h / 2.0 - 2.0),
                1.4,
                theme.foreground,
            );
        });
    if trigger.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    ui.popover(&trigger).w(208).children(|ui| {
        ui.grid_cols(2).w_fill().gap(6).children(|ui| {
            for option in [MindMapLinePattern::Solid, MindMapLinePattern::Dashed] {
                let response = ui
                    .canvas(Sizing::FILL, 52)
                    .rounded(6)
                    .aria_role(cpui::accesskit::Role::RadioButton)
                    .aria_label(format!("{}边框", option.label()))
                    .aria_value(if *pattern == option {
                        "已选择"
                    } else {
                        "未选择"
                    })
                    .keys(&[Key::Space, Key::Enter])
                    .paint(|p| {
                        let (w, h) = p.size();
                        let theme = *p.theme();
                        if *pattern == option || p.response().hovered() {
                            p.rounded(
                                Rect::new(0.0, 0.0, w, h),
                                6.0,
                                if *pattern == option {
                                    theme.accent.alpha(0.12)
                                } else {
                                    theme.secondary
                                },
                            );
                        }
                        paint_node_border(
                            p,
                            Rect::new(w / 2.0 - 19.0, h / 2.0 - 11.0, 38.0, 22.0),
                            6.0,
                            1.8,
                            theme.foreground,
                            option,
                            false,
                        );
                    });
                ui.tooltip(&response, option.label());
                if response.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if response.clicked()
                    || ui.key_pressed_on(&response, Key::Space)
                    || ui.key_pressed_on(&response, Key::Enter)
                {
                    changed = *pattern != option;
                    *pattern = option;
                    ui.close_popover();
                }
            }
        });
        if ui
            .button("无边框")
            .outline()
            .w_fill()
            .when(*pattern == MindMapLinePattern::None, |button| {
                button.variant(cpui::ButtonVariant::Secondary)
            })
            .clicked()
        {
            changed = *pattern != MindMapLinePattern::None;
            *pattern = MindMapLinePattern::None;
            ui.close_popover();
        }
    });
    changed
}

fn paint_branch_preview(p: &mut cpui::Painter<'_>, style: MindMapLineStyle, dropdown: bool) {
    let (w, h) = p.size();
    let color = p.theme().foreground;
    let x = (w - if dropdown { 20.0 } else { 0.0 }) / 2.0;
    let y = h / 2.0;
    let height = if dropdown { 9.0 } else { 14.0 };
    p.line((x - 18.0, y), (x - 6.0, y), 1.8, color);
    for end_y in [y - height, y + height] {
        paint_branch_shape(
            p,
            (x - 6.0, y),
            (x + 14.0, end_y),
            MindMapLayout::Right,
            style,
            1.8,
            MindMapLinePattern::Solid,
            color,
        );
    }
    if dropdown {
        p.line((w - 17.0, y - 2.0), (w - 13.0, y + 2.0), 1.4, color);
        p.line((w - 13.0, y + 2.0), (w - 9.0, y - 2.0), 1.4, color);
    }
}

fn map_branch_style(ui: &mut Ui<'_>, style: &mut MindMapLineStyle) -> bool {
    let mut changed = false;
    map_property(ui, "连线", |ui| {
        let trigger = ui
            .canvas(Sizing::FILL, 30)
            .rounded(5)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label("连线样式")
            .aria_value(style.label())
            .keys(&[Key::Space, Key::Enter])
            .paint(|p| {
                let (w, h) = p.size();
                let theme = *p.theme();
                p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
                p.rounded(
                    Rect::new(1.0, 1.0, w - 2.0, h - 2.0),
                    4.0,
                    if p.response().hovered() {
                        theme.secondary
                    } else {
                        theme.surface
                    },
                );
                paint_branch_preview(p, *style, true);
            });
        ui.tooltip(&trigger, style.label());
        if trigger.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        ui.popover(&trigger).w(208).children(|ui| {
            ui.grid_cols(2).w_fill().gap(4).children(|ui| {
                for option in MindMapLineStyle::ALL {
                    let response = ui
                        .canvas(Sizing::FILL, 56)
                        .rounded(6)
                        .aria_role(cpui::accesskit::Role::RadioButton)
                        .aria_label(option.label())
                        .aria_value(if *style == option { "已选择" } else { "未选择" })
                        .keys(&[Key::Space, Key::Enter])
                        .paint(|p| {
                            let (w, h) = p.size();
                            let theme = *p.theme();
                            if *style == option || p.response().hovered() {
                                p.rounded(
                                    Rect::new(0.0, 0.0, w, h),
                                    6.0,
                                    if *style == option {
                                        theme.accent.alpha(0.12)
                                    } else {
                                        theme.secondary
                                    },
                                );
                            }
                            paint_branch_preview(p, option, false);
                        });
                    ui.tooltip(&response, option.label());
                    if response.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if response.clicked()
                        || ui.key_pressed_on(&response, Key::Space)
                        || ui.key_pressed_on(&response, Key::Enter)
                    {
                        changed = *style != option;
                        *style = option;
                        ui.close_popover();
                    }
                }
            });
        });
    });
    changed
}

fn paint_line_end_preview(p: &mut cpui::Painter<'_>, end: MindMapLineEnd, dropdown: bool) {
    let (w, h) = p.size();
    let x = (w - if dropdown { 20.0 } else { 0.0 }) / 2.0;
    let y = h / 2.0;
    let color = p.theme().foreground;
    let from = (x - 28.0, y);
    let to = (x + 28.0, y);
    p.line(from, to, 2.0, color);
    paint_line_end(p, from, to, 2.0, color, end);
    if dropdown {
        p.line((w - 17.0, y - 2.0), (w - 13.0, y + 2.0), 1.4, color);
        p.line((w - 13.0, y + 2.0), (w - 9.0, y - 2.0), 1.4, color);
    }
}

fn paint_line_pattern_preview(
    p: &mut cpui::Painter<'_>,
    pattern: MindMapLinePattern,
    dropdown: bool,
) {
    let (w, h) = p.size();
    let color = p.theme().foreground;
    let start = if dropdown { 12.0 } else { 44.0 };
    if pattern == MindMapLinePattern::None {
        p.text(cpui::Font::ui(13.0), (start, h / 2.0 - 9.0), "无", color);
    } else {
        giorgio_workbench::mindmap_render::patterned_line(
            p,
            (start, h / 2.0),
            (w - if dropdown { 32.0 } else { 12.0 }, h / 2.0),
            1.8,
            color,
            pattern,
        );
    }
    if dropdown {
        p.line((w - 17.0, h / 2.0 - 2.0), (w - 13.0, h / 2.0 + 2.0), 1.4, color);
        p.line((w - 13.0, h / 2.0 + 2.0), (w - 9.0, h / 2.0 - 2.0), 1.4, color);
    }
}

fn map_alignment(ui: &mut Ui<'_>, align: &mut MindNodeTextAlign) -> bool {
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
                    .aria_value(if *align == option {
                        "已选择"
                    } else {
                        "未选择"
                    })
                    .paint(|p| {
                        let (w, h) = p.size();
                        let theme = *p.theme();
                        if *align == option {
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
                if response.clicked() {
                    *align = option;
                    changed = true;
                }
            }
        });
    changed
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MapPreset {
    structure: MindMapStructure,
    layout: MindMapLayout,
    options: MindMapLayoutOptions,
    style: MindMapLineStyle,
    pattern: MindMapLinePattern,
    width: MindMapLineWidth,
    end: MindMapLineEnd,
    table_style: MindMapTableStyle,
}

impl MapPreset {
    fn current(document: &Document) -> Self {
        Self {
            structure: document.mind_structure,
            layout: document.mind_layout,
            options: document.mind_layout_options,
            style: document.mind_line_style,
            pattern: document.mind_line_pattern,
            width: document.mind_line_width,
            end: document.mind_line_end,
            table_style: document.mind_table_style,
        }
    }

    fn variants(self, structure: MindMapStructure) -> Vec<(&'static str, Self)> {
        use MindMapLineEnd as End;
        use MindMapLinePattern::{Dashed, Dotted, Solid};
        use MindMapLineStyle::{Angled, Arc, Brace, Curve, RightAngle, Rounded, Straight};
        use MindMapLineWidth::{Medium, Thick, Thin};

        let base = Self {
            structure,
            layout: if structure.supports_layout(self.layout) {
                self.layout
            } else {
                structure.default_layout()
            },
            ..self
        };
        if structure.is_table() {
            return MindMapTableStyle::ALL
                .into_iter()
                .map(|table_style| (table_style.label(), Self { table_style, ..base }))
                .collect();
        }
        let branch = |style, pattern, width, end, compact| Self {
            style,
            pattern,
            width,
            end,
            options: MindMapLayoutOptions { compact, ..base.options },
            ..base
        };
        let mut variants = vec![("经典", branch(Curve, Solid, Thin, End::None, false))];
        match structure {
            MindMapStructure::MindMap | MindMapStructure::Logic => variants.extend([
                ("弧线", branch(Arc, Solid, Thin, End::None, false)),
                ("圆角", branch(Rounded, Solid, Medium, End::None, false)),
                ("折线", branch(Angled, Solid, Thick, End::None, false)),
                ("直角", branch(RightAngle, Solid, Thin, End::None, false)),
                ("箭头", branch(RightAngle, Solid, Thin, End::Arrow, false)),
                ("圆点", branch(Straight, Solid, Medium, End::Circle, false)),
                ("紧凑", branch(Rounded, Solid, Medium, End::None, true)),
                ("虚线", branch(Curve, Dashed, Medium, End::None, false)),
            ]),
            _ => {
                let accent = match structure {
                    MindMapStructure::Bracket => Brace,
                    MindMapStructure::Organisation | MindMapStructure::Tree => Rounded,
                    _ => Curve,
                };
                variants.extend([
                    ("加粗", branch(accent, Solid, Thick, End::None, false)),
                    ("紧凑", branch(Curve, Solid, Thin, End::None, true)),
                    ("箭头", branch(Curve, Solid, Thin, End::Arrow, false)),
                    ("圆点", branch(accent, Solid, Medium, End::Circle, false)),
                    ("菱形", branch(Curve, Solid, Thin, End::Diamond, false)),
                    ("虚线", branch(Curve, Dashed, Medium, End::None, false)),
                    ("点线", branch(accent, Dotted, Medium, End::None, true)),
                ]);
            }
        }
        variants
    }

    fn apply(self, document: &mut Document) {
        document.mind_structure = self.structure;
        document.mind_layout = self.layout;
        document.mind_layout_options = self.options;
        document.mind_line_style = self.style;
        document.mind_line_pattern = self.pattern;
        document.mind_line_width = self.width;
        document.mind_line_end = self.end;
        document.mind_table_style = self.table_style;
        arrange_mindmap_with_groups(
            &mut document.mind_nodes,
            &document.mind_groups,
            self.layout,
            self.structure,
            self.options,
        );
    }
}

fn preset_tile(
    ui: &mut Ui<'_>,
    label: &str,
    selected: bool,
    show_label: bool,
    preview: impl FnOnce(&mut cpui::Painter<'_>),
) -> cpui::Response {
    let response = ui
        .canvas(Sizing::FILL, 70)
        .rounded(8)
        .keys(&[Key::Space, Key::Enter])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .aria_value(if selected { "已选择" } else { "未选择" })
        .paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            p.rounded(
                Rect::new(0.0, 0.0, w, h),
                8.0,
                if selected {
                    theme.accent
                } else if p.response().hovered() {
                    theme.border_strong
                } else {
                    theme.border
                },
            );
            let inset = if selected { 2.0 } else { 1.0 };
            p.rounded(
                Rect::new(inset, inset, w - inset * 2.0, h - inset * 2.0),
                7.0,
                if selected {
                    theme.surface.mix(theme.accent, 0.05)
                } else {
                    theme.surface
                },
            );
            preview(p);
            if show_label {
                let font = cpui::Font::ui(12.0);
                p.text(
                    font,
                    ((w - p.measure(font, label)) / 2.0, h - 24.0),
                    label,
                    theme.foreground,
                );
            }
        });
    if !show_label {
        ui.tooltip(&response, label);
    }
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    response
}

fn preset_clicked(ui: &Ui<'_>, response: &cpui::Response) -> bool {
    response.clicked()
        || ui.key_pressed_on(response, Key::Space)
        || ui.key_pressed_on(response, Key::Enter)
}

fn map_preset_picker(ui: &mut Ui<'_>, current: MapPreset) -> Option<MapPreset> {
    let trigger = map_property(ui, "风格", |ui| {
        ui.stack().w_fill().items_center().children(|ui| {
            let response = ui
                .button("")
                .outline()
                .large()
                .w_fill()
                .aria_label("风格方案")
                .aria_value(current.structure.label())
                .response();
            let theme = ui.theme();
            ui.canvas(Sizing::FILL, theme.control_height_lg)
                .pointer_events_none()
                .paint(|p| {
                    let (w, h) = p.size();
                    paint_preset_preview(p, current, 72.0, h);
                    let font = cpui::Font::ui(theme.font_size);
                    p.text(
                        font,
                        (76.0, (h - font.size) / 2.0),
                        current.structure.label(),
                        theme.foreground,
                    );
                    p.icon(
                        IconName::ChevronDown,
                        Rect::new(w - 25.0, (h - 14.0) / 2.0, 14.0, 14.0),
                        theme.foreground,
                    );
                });
            response
        })
    });
    let height = (ui.window_size().1 - 60.0).clamp(140.0, 460.0);
    let mut picked = None;
    ui.popover(&trigger).side(cpui::Side::Left).w(420).children(|ui| {
        ui.scroll()
            .w_fill()
            .h(height)
            .gap(6)
            .scrollbar(cpui::Scrollbar::Auto)
            .scrollbar_gutter()
            .children(|ui| {
                for structure in MindMapStructure::ALL {
                    let title = structure.label();
                    ui.key(title, |ui| {
                        ui.collapsible(title)
                            .default_open(structure == current.structure)
                            .children(|ui| {
                                ui.grid_cols(3).w_fill().gap(8).children(|ui| {
                                    for (name, preset) in current.variants(structure) {
                                        let tile = preset_tile(
                                            ui,
                                            &format!("{title} · {name}"),
                                            current == preset,
                                            false,
                                            |p| {
                                                let (w, h) = p.size();
                                                paint_preset_preview(p, preset, w, h);
                                            },
                                        );
                                        if trigger.clicked() && current == preset {
                                            ui.scroll_into_view(&tile);
                                        }
                                        if preset_clicked(ui, &tile) {
                                            picked = Some(preset);
                                            ui.close_popover();
                                        }
                                    }
                                });
                            });
                    });
                }
            });
    });
    picked
}

fn paint_preset_preview(p: &mut cpui::Painter<'_>, preset: MapPreset, w: f32, h: f32) {
    let MapPreset { structure, layout, .. } = preset;
    let preview_width = w - 16.0;
    let preview_height = h - 14.0;
    if preview_width <= 0.0 || preview_height <= 0.0 {
        return;
    }
    let parents: &[usize] = match structure {
        MindMapStructure::MindMap => &[0; 6],
        MindMapStructure::Timeline | MindMapStructure::Fishbone => &[0, 0, 0, 1, 2, 3],
        MindMapStructure::Grid | MindMapStructure::Matrix => &[0, 0, 0, 1, 1, 2, 2, 3, 3],
        _ => &[0, 0, 1, 1, 2, 2],
    };
    let mut nodes: Vec<_> = std::iter::once(None)
        .chain(parents.iter().copied().map(Some))
        .enumerate()
        .map(|(index, parent)| MindNode {
            id: index.to_string(),
            parent: parent.map(|id| id.to_string()),
            shape: Some(MindMapStyle::Rounded),
            ..MindNode::default()
        })
        .collect();
    arrange_mindmap_with_options(&mut nodes, layout, structure, preset.options);
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for node in &nodes {
        let (half_width, half_height) = structure.half_size(node, &nodes);
        let [x, y] = node.pos;
        min_x = min_x.min(x - half_width);
        max_x = max_x.max(x + half_width);
        min_y = min_y.min(y - half_height);
        max_y = max_y.max(y + half_height);
    }
    let zoom = (preview_width / (max_x - min_x))
        .min(preview_height / (max_y - min_y))
        .min(0.35);
    let origin = (
        (w - (min_x + max_x) * zoom) / 2.0,
        (h - (min_y + max_y) * zoom) / 2.0,
    );
    let theme = *p.theme();
    let ink = theme.surface.mix(theme.foreground, 0.8);
    paint_structure_grid(p, &nodes, origin, zoom, layout, structure, preset.table_style, ink);
    for (node, &parent) in nodes[1..].iter().zip(parents) {
        paint_structure_connection_with_end(
            p,
            (&nodes[parent], node),
            origin,
            zoom,
            layout,
            structure,
            preset.style,
            preset.pattern,
            preset.width.width() * (0.45 / zoom).min(5.0),
            ink,
            preset.end,
        );
    }
    for node in &nodes {
        let root = node.parent.is_none();
        p.rounded(
            Rect::new(
                origin.0 + (node.pos[0] - node_half_width(node)) * zoom,
                origin.1 + (node.pos[1] - node_half_height(node)) * zoom,
                node_half_width(node) * 2.0 * zoom,
                node_half_height(node) * 2.0 * zoom,
            ),
            1.8,
            theme.surface.mix(theme.foreground, if root { 0.32 } else { 0.16 }),
        );
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum MindMapTool {
    #[default]
    Select,
    Pan,
}

struct Snapshot {
    document: Document,
    selected_node: Option<String>,
    selected_nodes: BTreeSet<String>,
    selected_group: Option<String>,
    selected_relation: Option<String>,
}

#[derive(PartialEq)]
enum HistoryEdit {
    Text(String),
    Annotation(String),
    Move(String),
    MoveRelation(String),
}

#[derive(Default)]
pub(crate) struct MindMapState {
    pub(crate) style_open: bool,
    tool: MindMapTool,
    selection_initialized: bool,
    canvas_tab: bool,
    last_pointer: Option<(f32, f32)>,
    drag_node: Option<String>,
    drag_relation: Option<String>,
    drag_position: Option<[f32; 2]>,
    drag_alignment: [Option<f32>; 2],
    selection_start: Option<[f32; 2]>,
    editing_node: Option<String>,
    node_editor: Option<cpui::Response>,
    node_editor_layout: Option<(String, String, cpui::Font, f32)>,
    editing_annotation: Option<String>,
    context_node: Option<String>,
    selected_group: Option<String>,
    selected_relation: Option<String>,
    relation_from: Option<String>,
    relation_dragging: bool,
    focus_editor: bool,
    select_new_node_text: bool,
    panning: bool,
    moved: bool,
    classic_palette: bool,
    recent_shape_colors: Vec<Color>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    history_edit: Option<HistoryEdit>,
}

impl MindMapState {
    pub(crate) fn stop_editing(&mut self) {
        self.editing_node = None;
        self.node_editor = None;
        self.node_editor_layout = None;
        self.editing_annotation = None;
        self.focus_editor = false;
        self.select_new_node_text = false;
    }

    fn reset(&mut self) {
        self.last_pointer = None;
        self.drag_node = None;
        self.drag_relation = None;
        self.drag_position = None;
        self.drag_alignment = [None; 2];
        self.selection_start = None;
        self.relation_dragging = false;
        self.panning = false;
        self.moved = false;
    }
}

impl App {
    fn mindmap_snapshot(&self) -> Snapshot {
        Snapshot {
            document: self.document.clone(),
            selected_node: self.selected_node.clone(),
            selected_nodes: self.selected_nodes.clone(),
            selected_group: self.view.mindmap.selected_group.clone(),
            selected_relation: self.view.mindmap.selected_relation.clone(),
        }
    }

    pub(crate) fn mindmap(&mut self, ui: &mut Ui<'_>) {
        set_node_layout_style(self.document.mind_style);
        if !self.view.mindmap.selection_initialized {
            if self.selected_node.is_none() {
                if let Some(root) = self
                    .document
                    .mind_nodes
                    .iter()
                    .find(|node| node.parent.is_none())
                    .or_else(|| self.document.mind_nodes.first())
                {
                    self.selected_node = Some(root.id.clone());
                    self.selected_nodes.insert(root.id.clone());
                }
            }
            self.view.mindmap.selection_initialized = true;
        }
        if ui.input().cancel || ui.key_pressed(Key::Escape) {
            self.view.mindmap.reset();
            self.view.mindmap.relation_from = None;
            if self.view.mindmap.editing_annotation.is_some() {
                self.view.mindmap.stop_editing();
                ui.clear_focus();
            }
        }
        if ui.input().pressed
            || (ui.input().released
                && !(self.view.mindmap.moved
                    && (self.view.mindmap.drag_node.is_some()
                        || self.view.mindmap.drag_relation.is_some())))
            || ui.input().secondary
            || ui.input().cancel
            || ui
                .input()
                .keys
                .iter()
                .any(|key| matches!(key, Key::Enter | Key::Tab | Key::Escape))
        {
            self.view.mindmap.history_edit = None;
        }
        let before = self.mindmap_snapshot();
        let mut history_edit = None;
        let mut history_action = None;
        ui.column().fill().gap(12).children(|ui| {
            let theme = ui.theme();
            let mut layout = self.document.mind_layout;
            let mut layout_options = self.document.mind_layout_options;
            let mut rainbow_branches = self.document.mind_rainbow_branches();
            let mut branch_palette = self.document.mind_branch_palette.unwrap_or_default();
            let mut line_style = self.document.mind_line_style;
            let mut line_width = self.document.mind_line_width;
            let mut line_end = self.document.mind_line_end;
            let mut palette = self.document.mind_palette;
            let structure = self.document.mind_structure;
            let selected_group = self.view.mindmap.selected_group.clone();
            let selected_relation = self.view.mindmap.selected_relation.clone();
            let mut line_pattern = self.document.mind_line_pattern;
            let mut line_color = giorgio_workbench::mindmap_render::parse_map_color(
                self.document.mind_line_color.as_deref(),
                theme.border_strong,
            );
            let map_node = MindNode {
                color: self.document.mind_node_color.clone(),
                text_style: self.document.mind_text_style.clone(),
                no_fill: self.document.mind_no_fill,
                border_color: self.document.mind_border_color.clone(),
                border_pattern: self.document.mind_border_pattern,
                ..MindNode::default()
            };
            let appearance = self.document.mind_node_appearance(&map_node, theme);
            let mut node_color = appearance.fill;
            let mut layout_changed = false;
            let mut selected_preset = None;
            let mut line_style_changed = false;
            let mut line_pattern_changed = false;
            let mut line_color_changed = false;
            let mut reset_line_color = false;
            let mut node_color_changed = false;
            let mut reset_node_color = false;
            crate::ui::module_toolbar(ui, |ui| {
                self.document_actions(ui);
                crate::ui::toolbar_group(ui, |ui| {
                    for (tool, label, icon, shortcut) in [
                        (MindMapTool::Select, "选择", IconName::Navigation, 'a'),
                        (MindMapTool::Pan, "平移", IconName::Move, 'm'),
                    ] {
                        if ui
                            .button(label)
                            .icon(icon)
                            .icon_only()
                            .tooltip(label)
                            .when(self.view.mindmap.tool == tool, |button| button.outline())
                            .when(self.view.mindmap.tool != tool, |button| button.ghost())
                            .clicked()
                            || ui.shortcut_pressed(Shortcut::new(shortcut))
                        {
                            self.view.mindmap.reset();
                            self.view.mindmap.stop_editing();
                            self.view.mindmap.relation_from = None;
                            self.view.mindmap.tool = tool;
                        }
                    }
                });
                crate::ui::toolbar_group(ui, |ui| {
                    for (label, icon, redo) in [
                        ("撤销", IconName::Undo, false),
                        ("重做", IconName::Redo, true),
                    ] {
                        if ui
                            .button(label)
                            .icon(icon)
                            .icon_only()
                            .ghost()
                            .tooltip(label)
                            .disabled(if redo {
                                self.view.mindmap.redo.is_empty()
                            } else {
                                self.view.mindmap.undo.is_empty()
                            })
                            .clicked()
                        {
                            history_action = Some(redo);
                        }
                    }
                });
                crate::ui::toolbar_group(ui, |ui| {
                    let child_parent = match selected_group.as_ref() {
                        Some(group_id) => self
                            .document
                            .mind_groups
                            .iter()
                            .find(|group| {
                                group.id == *group_id
                                    && group.kind == MindMapGroupKind::Summary
                            })
                            .map(|group| group.id.clone()),
                        None => self.selected_node.clone(),
                    };
                    if ui
                        .button("子节点")
                        .icon(IconName::GitBranch)
                        .icon_only()
                        .ghost()
                        .tooltip("添加子节点")
                        .disabled(child_parent.is_none())
                        .clicked()
                    {
                        self.add_node(child_parent);
                    }
                    if ui
                        .button("根节点")
                        .icon(IconName::PlusCircle)
                        .icon_only()
                        .ghost()
                        .tooltip("添加根节点")
                        .clicked()
                    {
                        self.add_node(None);
                    }
                    if ui
                        .button("删除")
                        .icon(IconName::Trash)
                        .icon_only()
                        .ghost()
                        .tooltip("删除选中")
                        .disabled(
                            self.selected_node.is_none()
                                && selected_group.is_none()
                                && selected_relation.is_none(),
                        )
                        .clicked()
                    {
                        if self.view.mindmap.selected_group.is_some() {
                            self.remove_group();
                        } else if self.view.mindmap.selected_relation.is_some() {
                            self.remove_relation();
                        } else {
                            self.remove_node();
                        }
                        ui.clear_focus();
                    }
                });
                crate::ui::toolbar_group(ui, |ui| {
                    for (label, icon, kind) in [
                        ("外框", IconName::Brackets, MindMapGroupKind::Boundary),
                        ("总结", IconName::Braces, MindMapGroupKind::Summary),
                    ] {
                        if ui
                            .button(label)
                            .icon(icon)
                            .icon_only()
                            .ghost()
                            .tooltip(label)
                            .disabled(self.selected_nodes.is_empty())
                            .clicked()
                        {
                            self.add_group(kind);
                        }
                    }
                    if ui
                        .button("关联")
                        .icon(IconName::Link)
                        .icon_only()
                        .when(self.view.mindmap.relation_from.is_some(), |button| {
                            button.outline()
                        })
                        .when(self.view.mindmap.relation_from.is_none(), |button| {
                            button.ghost()
                        })
                        .tooltip("从起点拖至目标节点，松开连接，空白处松开或按 Esc 取消")
                        .disabled(self.selected_node.is_none())
                        .clicked()
                    {
                        self.view.mindmap.tool = MindMapTool::Select;
                        self.view.mindmap.stop_editing();
                        if self.view.mindmap.relation_from.take().is_none() {
                            if let Some(from) = self.selected_node.clone() {
                                if self.selected_nodes.len() == 2 {
                                    if let Some(to) =
                                        self.selected_nodes.iter().find(|id| **id != from).cloned()
                                    {
                                        self.add_relation(from, to);
                                    }
                                } else {
                                    self.view.mindmap.relation_from = Some(from);
                                }
                            }
                        }
                    }
                });
                self.document_export_actions(ui);
            });
            let mut text_style = self.document.mind_text_style.clone();
            let mut shape = self.document.mind_style;
            let mut no_fill = self.document.mind_no_fill;
            let mut border_pattern = self.document.mind_border_pattern
                .unwrap_or(MindMapLinePattern::None);
            let mut border_color = giorgio_workbench::mindmap_render::parse_map_color(
                self.document.mind_border_color.as_deref(),
                theme.border_strong,
            );
            let mut text_color = appearance.text;
            let mut node_style_changed = false;
            let mut shape_changed = false;
            let mut fill_changed = false;
            let mut border_changed = false;
            let mut border_pattern_changed = false;
            let mut reset_border = false;
            let mut text_color_changed = false;
            let mut reset_text_color = false;
            let mut reset_style = false;
            let mut style_node_id = None;
            ui.row().fill().gap(12).items_stretch().children(|ui| {
                ui.stack().fill().children(|ui| {
                    let input = ui.input();
                    let pointer = input.pointer;
                    let pressed = input.pressed;
                    let secondary = input.secondary;
                    let released = input.released;
                    let command = input.command;
                    let middle_pressed = input.middle_pressed;
                    let down = input.down;
                    let middle_down = input.middle_down;
                    let space = input.keys.contains(&Key::Space);
                    #[cfg(target_os = "macos")]
                    let space = space || crate::macos::space_down(ui);
                    let editor_key = self.view.mindmap.node_editor.as_ref()
                        .filter(|_| {
                            self.view.mindmap.editing_node.is_some()
                                && self.view.mindmap.editing_annotation.is_none()
                                && ui.input().preedit.is_empty()
                        })
                        .and_then(|editor| {
                            [Key::Enter, Key::Tab].into_iter()
                                .find(|&key| ui.key_pressed_on(editor, key))
                        });
                    if let Some(key) = editor_key {
                        ui.take_key(key);
                    }
                    if let (Some(id), Some(editor), Some((previous_id, text, font, zoom))) = (
                        self.view.mindmap.editing_node.as_ref(),
                        self.view.mindmap.node_editor.as_ref(),
                        self.view.mindmap.node_editor_layout.as_ref(),
                    ) {
                        if let Some(node) = self.document.mind_nodes.iter().find(|node| {
                            &node.id == id && id == previous_id && &node.text == text
                                && node_font(node, self.zoom) == *font && self.zoom == *zoom
                        }) {
                            if let Some(metrics) = ui.scroll_metrics(editor) {
                                let previous_node = node.clone();
                                let previous_size = (node_half_width(node), node_half_height(node));
                                let editor_layout_changed = set_node_editor_height(
                                    node, (metrics.extent + 2.0) / self.zoom,
                                );
                                if editor_layout_changed {
                                    if layout_options
                                        .requires_rearrangement(self.document.mind_structure)
                                    {
                                        resize_mindmap_node(
                                            &mut self.document.mind_nodes,
                                            &previous_node,
                                            previous_size,
                                            self.document.mind_layout,
                                            self.document.mind_structure,
                                            layout_options,
                                        );
                                    }
                                    ui.request_repaint();
                                }
                            }
                        }
                    }
                    let mut moved = false;
                    let mut editor_rect = None;
                    let response = ui
                        .canvas(Sizing::FILL, Sizing::FILL)
                        .aria_label("导图画布")
                        .keys(&[Key::Delete, Key::Backspace, Key::Enter, Key::Tab])
                        .rounded(theme.radius_lg)
                        .paint(|p| {
                            let response = p.response();
                            let rect = response.rect();
                            let pointer_node = pointer
                                .filter(|_| response.hovered())
                                .and_then(|point| {
                                    let world = world_point(point, rect, self.pan, self.zoom);
                                    self.document
                                        .mind_nodes
                                        .iter()
                                        .rev()
                                        .find(|node| {
                                            (world[0] - node.pos[0]).abs() <= node_half_width(node)
                                                && (world[1] - node.pos[1]).abs()
                                                    <= node_half_height(node)
                                        })
                                        .map(|node| node.id.clone())
                                });
                            if response.hovered() && (pressed || middle_pressed) {
                                self.view.mindmap.reset();
                                self.view.mindmap.last_pointer = pointer;
                                self.view.mindmap.panning = middle_pressed
                                    || space
                                    || self.view.mindmap.tool == MindMapTool::Pan;
                                if self.view.mindmap.panning {
                                    self.view.mindmap.stop_editing();
                                }
                            }
                            if response.hovered() && pressed && !self.view.mindmap.panning {
                                self.view.mindmap.editing_annotation = None;
                                let world = pointer
                                    .map(|point| world_point(point, rect, self.pan, self.zoom));
                                let clicked_node = pointer_node.clone();
                                let group = if clicked_node.is_none() {
                                    world.and_then(|point| {
                                        self.document
                                            .mind_groups
                                            .iter()
                                            .rev()
                                            .find(|group| {
                                                group_hit_test(
                                                    group,
                                                    &self.document.mind_nodes,
                                                    self.document.mind_layout,
                                                    point,
                                                    6.0,
                                                )
                                            })
                                            .map(|group| group.id.clone())
                                    })
                                } else {
                                    None
                                };
                                let relation = if clicked_node.is_none() {
                                    world.and_then(|point| {
                                        self.document
                                            .mind_relations
                                            .iter()
                                            .rev()
                                            .find(|relation| {
                                                relation_hit_test(
                                                    relation,
                                                    &self.document.mind_nodes,
                                                    point,
                                                    8.0 / self.zoom,
                                                )
                                            })
                                            .map(|relation| relation.id.clone())
                                    })
                                } else {
                                    None
                                };
                                self.view.mindmap.selected_group =
                                    if relation.is_some() { None } else { group };
                                self.view.mindmap.selected_relation = relation;
                                if self.view.mindmap.relation_from.is_some() {
                                    self.view.mindmap.last_pointer = None;
                                    self.view.mindmap.drag_node = None;
                                    self.view.mindmap.relation_dragging = true;
                                } else if let Some(id) = clicked_node {
                                    if command {
                                        if !self.selected_nodes.remove(&id) {
                                            self.selected_nodes.insert(id.clone());
                                        }
                                        self.selected_node =
                                            self.selected_nodes.iter().next_back().cloned();
                                    } else {
                                        if !self.selected_nodes.contains(&id)
                                            || self.selected_nodes.len() < 2
                                        {
                                            self.selected_nodes.clear();
                                            self.selected_nodes.insert(id.clone());
                                        }
                                        self.selected_node = Some(id.clone());
                                    }
                                    self.view.mindmap.drag_node =
                                        self.selected_nodes.contains(&id).then(|| id.clone());
                                    if command
                                        || self.view.mindmap.editing_node.as_ref() != Some(&id)
                                    {
                                        self.view.mindmap.editing_node = None;
                                        self.view.mindmap.focus_editor = false;
                                    }
                                    self.view.mindmap.selected_group = None;
                                    self.view.mindmap.selected_relation = None;
                                } else if let Some(id) =
                                    self.view.mindmap.selected_relation.clone()
                                {
                                    self.view.mindmap.drag_position = self
                                        .document
                                        .mind_relations
                                        .iter()
                                        .find(|relation| relation.id == id)
                                        .and_then(|relation| {
                                            relation_handle_position(
                                                relation,
                                                &self.document.mind_nodes,
                                            )
                                        });
                                    self.view.mindmap.drag_relation = Some(id);
                                    self.selected_node = None;
                                    self.selected_nodes.clear();
                                    self.view.mindmap.stop_editing();
                                } else if self.view.mindmap.selected_group.is_some() {
                                    self.view.mindmap.drag_node = None;
                                    self.selected_node = None;
                                    self.selected_nodes.clear();
                                    self.view.mindmap.editing_node = None;
                                    self.view.mindmap.focus_editor = false;
                                } else {
                                    self.view.mindmap.drag_node = None;
                                    self.view.mindmap.selection_start = world;
                                    self.view.mindmap.editing_node = None;
                                    self.view.mindmap.focus_editor = false;
                                }
                            }
                            if response.double_clicked()
                                && !self.view.mindmap.panning
                                && self.view.mindmap.relation_from.is_none()
                            {
                                if let Some(relation) = self
                                    .document
                                    .mind_relations
                                    .iter_mut()
                                    .find(|relation| {
                                        Some(&relation.id)
                                            == self.view.mindmap.selected_relation.as_ref()
                                    })
                                {
                                    if relation.waypoint.take().is_some() {
                                        self.changed();
                                    }
                                }
                                self.view.mindmap.drag_relation = None;
                            }
                            if secondary && response.hovered() {
                                self.view.mindmap.reset();
                                self.view.mindmap.context_node = pointer.and_then(|point| {
                                    let world = world_point(point, rect, self.pan, self.zoom);
                                    self.document
                                        .mind_nodes
                                        .iter()
                                        .rev()
                                        .find(|node| {
                                            (world[0] - node.pos[0]).abs() <= node_half_width(node)
                                                && (world[1] - node.pos[1]).abs()
                                                    <= node_half_height(node)
                                        })
                                        .map(|node| node.id.clone())
                                });
                                if let Some(id) = &self.view.mindmap.context_node {
                                    self.selected_node = Some(id.clone());
                                    self.selected_nodes.clear();
                                    self.selected_nodes.insert(id.clone());
                                }
                            }
                            if down || middle_down {
                                if let (Some((x, y)), Some((last_x, last_y))) =
                                    (pointer, self.view.mindmap.last_pointer)
                                {
                                    let (dx, dy) = (x - last_x, y - last_y);
                                    if let Some(id) = &self.view.mindmap.drag_node {
                                        if let Some(dragged) = self
                                            .document
                                            .mind_nodes
                                            .iter()
                                            .find(|node| &node.id == id)
                                            .filter(|_| dx != 0.0 || dy != 0.0)
                                        {
                                            let raw = self
                                                .view
                                                .mindmap
                                                .drag_position
                                                .get_or_insert(dragged.pos);
                                            raw[0] += dx / self.zoom;
                                            raw[1] += dy / self.zoom;
                                            let mut pos = *raw;
                                            let mut moving = self.selected_nodes.clone();
                                            moving.insert(id.clone());
                                            if self.document.mind_layout_options.free_branches
                                                || (self.document.mind_layout_options
                                                    .flexible_floating
                                                    && dragged.parent.is_none())
                                            {
                                                moving = mindmap_branch(
                                                    &self.document.mind_nodes,
                                                    &moving,
                                                );
                                            }
                                            for axis in 0..2 {
                                                let alignment =
                                                    &mut self.view.mindmap.drag_alignment[axis];
                                                if alignment.is_some_and(|coordinate| {
                                                    (coordinate - pos[axis]).abs() * self.zoom
                                                        > NODE_ALIGNMENT_RELEASE_DISTANCE
                                                }) {
                                                    *alignment = None;
                                                }
                                                if alignment.is_none() {
                                                    *alignment = self
                                                        .document
                                                        .mind_nodes
                                                        .iter()
                                                        .filter(|node| !moving.contains(&node.id))
                                                        .map(|node| node.pos[axis])
                                                        .filter(|coordinate| {
                                                            (coordinate - pos[axis]).abs() * self.zoom
                                                                <= NODE_ALIGNMENT_SNAP_DISTANCE
                                                        })
                                                        .min_by(|a, b| {
                                                            (a - pos[axis])
                                                                .abs()
                                                                .total_cmp(&(b - pos[axis]).abs())
                                                        });
                                                }
                                                if let Some(coordinate) = *alignment {
                                                    pos[axis] = coordinate;
                                                }
                                            }
                                            let delta =
                                                [pos[0] - dragged.pos[0], pos[1] - dragged.pos[1]];
                                            for node in self.document.mind_nodes
                                                .iter_mut()
                                                .filter(|node| moving.contains(&node.id))
                                            {
                                                node.pos[0] += delta[0];
                                                node.pos[1] += delta[1];
                                                if self.document.mind_layout_options.free_branches
                                                    && !node.parent.as_ref()
                                                        .is_some_and(|parent| moving.contains(parent))
                                                {
                                                    let offset = node.layout_offset
                                                        .get_or_insert([0.0; 2]);
                                                    offset[0] += delta[0];
                                                    offset[1] += delta[1];
                                                }
                                            }
                                            moved = true;
                                            self.view.mindmap.moved = true;
                                        }
                                    } else if let Some(id) = &self.view.mindmap.drag_relation {
                                        if let (Some(relation), Some(pos)) = (
                                            self.document
                                                .mind_relations
                                                .iter_mut()
                                                .find(|relation| &relation.id == id),
                                            self.view.mindmap.drag_position.as_mut(),
                                        ) {
                                            if dx != 0.0 || dy != 0.0 {
                                                pos[0] += dx / self.zoom;
                                                pos[1] += dy / self.zoom;
                                                relation.waypoint = Some(*pos);
                                                moved = true;
                                                self.view.mindmap.moved = true;
                                            }
                                        }
                                    } else if self.view.mindmap.panning {
                                        self.pan[0] += dx;
                                        self.pan[1] += dy;
                                    }
                                }
                                if self.view.mindmap.last_pointer.is_some() {
                                    self.view.mindmap.last_pointer = pointer;
                                }
                            }
                            let dragged_nodes = if self.view.mindmap.drag_node.is_some() {
                                mindmap_branch(&self.document.mind_nodes, &self.selected_nodes)
                            } else {
                                BTreeSet::new()
                            };
                            let drop_target = pointer
                                .filter(|_| {
                                    response.hovered()
                                        && self.view.mindmap.moved
                                        && !dragged_nodes.is_empty()
                                })
                                .and_then(|point| {
                                    let world = world_point(point, rect, self.pan, self.zoom);
                                    self.document
                                        .mind_nodes
                                        .iter()
                                        .rev()
                                        .find(|node| {
                                            !dragged_nodes.contains(&node.id)
                                                && (world[0] - node.pos[0]).abs() <= node_half_width(node)
                                                && (world[1] - node.pos[1]).abs() <= node_half_height(node)
                                        })
                                        .map(|node| (node.id.clone(), node.pos))
                                });
                            if !down && !middle_down {
                                if released {
                                    if let Some((id, target_pos)) = &drop_target {
                                        for node in
                                            self.document.mind_nodes.iter_mut().filter(|node| {
                                                self.selected_nodes.contains(&node.id)
                                                    && !node.parent.as_ref().is_some_and(|parent| {
                                                        dragged_nodes.contains(parent)
                                                    })
                                            })
                                        {
                                            node.parent = Some(id.clone());
                                            node.layout_offset = None;
                                        }
                                        if self.document.mind_structure == MindMapStructure::Logic {
                                            let branch_ids = mindmap_branch(
                                                &self.document.mind_nodes,
                                                &BTreeSet::from([id.clone()]),
                                            );
                                            let mut branch: Vec<_> = self
                                                .document
                                                .mind_nodes
                                                .iter()
                                                .filter(|node| branch_ids.contains(&node.id))
                                                .cloned()
                                                .collect();
                                            arrange_mindmap_with_options(
                                                &mut branch,
                                                self.document.mind_layout,
                                                self.document.mind_structure,
                                                self.document.mind_layout_options,
                                            );
                                            if let Some(anchor) =
                                                branch.iter().find(|node| &node.id == id)
                                            {
                                                let delta = [
                                                    target_pos[0] - anchor.pos[0],
                                                    target_pos[1] - anchor.pos[1],
                                                ];
                                                for arranged in branch {
                                                    if let Some(node) = self
                                                        .document
                                                        .mind_nodes
                                                        .iter_mut()
                                                        .find(|node| node.id == arranged.id)
                                                    {
                                                        node.pos = [
                                                            arranged.pos[0] + delta[0],
                                                            arranged.pos[1] + delta[1],
                                                        ];
                                                    }
                                                }
                                            }
                                        } else {
                                            arrange_mindmap_with_groups(
                                                &mut self.document.mind_nodes,
                                                &self.document.mind_groups,
                                                self.document.mind_layout,
                                                self.document.mind_structure,
                                                self.document.mind_layout_options,
                                            );
                                        }
                                        history_edit = self
                                            .view
                                            .mindmap
                                            .drag_node
                                            .clone()
                                            .map(HistoryEdit::Move);
                                        self.changed();
                                    }
                                    if self.view.mindmap.relation_dragging {
                                        if let Some(from) = self.view.mindmap.relation_from.take() {
                                            if let Some(to) =
                                                pointer_node.clone().filter(|id| id != &from)
                                            {
                                                self.add_relation(from, to);
                                            }
                                        }
                                    }
                                    if let (Some(start), Some(point)) =
                                        (self.view.mindmap.selection_start, pointer)
                                    {
                                        let end = world_point(point, rect, self.pan, self.zoom);
                                        self.selected_nodes.clear();
                                        if start != end {
                                            self.selected_nodes.extend(
                                                self.document
                                                    .mind_nodes
                                                    .iter()
                                                    .filter(|node| {
                                                        node.pos[0] - node_half_width(node)
                                                            <= start[0].max(end[0])
                                                            && node.pos[0] + node_half_width(node)
                                                                >= start[0].min(end[0])
                                                            && node.pos[1] - node_half_height(node)
                                                                <= start[1].max(end[1])
                                                            && node.pos[1] + node_half_height(node)
                                                                >= start[1].min(end[1])
                                                    })
                                                    .map(|node| node.id.clone()),
                                            );
                                        }
                                        self.selected_node =
                                            self.selected_nodes.iter().next().cloned();
                                    }
                                }
                                if released
                                    && response.double_clicked()
                                    && !self.view.mindmap.moved
                                    && self.view.mindmap.drag_node.is_some()
                                {
                                    self.view.mindmap.editing_node =
                                        self.view.mindmap.drag_node.clone();
                                    self.selected_node = self.view.mindmap.editing_node.clone();
                                    self.selected_nodes.clear();
                                    self.selected_nodes.extend(self.selected_node.iter().cloned());
                                    self.view.mindmap.focus_editor = true;
                                    self.view.mindmap.select_new_node_text = false;
                                }
                                if released
                                    && !self.view.mindmap.moved
                                    && !self.view.mindmap.panning
                                    && self.view.mindmap.tool == MindMapTool::Select
                                    && self.view.mindmap.relation_from.is_none()
                                {
                                    let annotation = self
                                        .view
                                        .mindmap
                                        .selected_group
                                        .as_ref()
                                        .filter(|_| response.double_clicked())
                                        .and_then(|id| {
                                            self.document
                                                .mind_groups
                                                .iter()
                                                .find(|group| &group.id == id)
                                                .and_then(|group| {
                                                    group_label_bounds(
                                                        group,
                                                        &self.document.mind_nodes,
                                                        self.document.mind_layout,
                                                    )
                                                    .map(|bounds| (id.clone(), bounds, true))
                                                })
                                        })
                                        .or_else(|| {
                                            self.view.mindmap.selected_relation.as_ref().and_then(|id| {
                                                self.document
                                                    .mind_relations
                                                    .iter()
                                                    .find(|relation| &relation.id == id)
                                                    .and_then(|relation| {
                                                        relation_label_bounds(relation, &self.document.mind_nodes)
                                                    })
                                                    .map(|bounds| (id.clone(), bounds, false))
                                            })
                                        });
                                    if let (Some((id, bounds, edit_from_border)), Some(point)) = (annotation, pointer) {
                                        let world = world_point(point, rect, self.pan, self.zoom);
                                        if edit_from_border
                                            || (world[0] >= bounds.x
                                                && world[0] <= bounds.x + bounds.w
                                                && world[1] >= bounds.y
                                                && world[1] <= bounds.y + bounds.h)
                                        {
                                            self.view.mindmap.editing_annotation = Some(id);
                                            self.view.mindmap.editing_node = None;
                                            self.view.mindmap.focus_editor = true;
                                        }
                                    }
                                }
                                self.view.mindmap.reset();
                            }
                            arrange_summary_branches(
                                &mut self.document.mind_nodes, &self.document.mind_groups,
                                self.document.mind_layout, self.document.mind_layout_options,
                            );
                            self.paint_surface(p);
                            let theme = *p.theme();
                            let (w, h) = p.size();
                            let origin = (w / 2.0 + self.pan[0], h / 2.0 + self.pan[1]);
                            paint_structure_grid(
                                p,
                                &self.document.mind_nodes,
                                origin,
                                self.zoom,
                                self.document.mind_layout,
                                self.document.mind_structure,
                                self.document.mind_table_style,
                                theme.border_strong,
                            );
                            for group in &self.document.mind_groups {
                                paint_group(
                                    p,
                                    group,
                                    &self.document.mind_nodes,
                                    origin,
                                    self.zoom,
                                    self.document.mind_layout,
                                    group.pattern,
                                    theme.border_strong,
                                    (
                                        self.view.mindmap.selected_group.as_ref() == Some(&group.id),
                                        self.view.mindmap.editing_annotation.as_ref() == Some(&group.id),
                                    ),
                                );
                            }
                            paint_mindmap_connections(p, &self.document, origin, self.zoom);
                            for relation in &self.document.mind_relations {
                                paint_relation(
                                    p,
                                    relation,
                                    &self.document.mind_nodes,
                                    origin,
                                    self.zoom,
                                    relation.pattern,
                                    theme.border_strong,
                                    (
                                        self.view.mindmap.selected_relation.as_ref() == Some(&relation.id),
                                        self.view.mindmap.editing_annotation.as_ref() == Some(&relation.id),
                                    ),
                                );
                            }
                            if let (Some(from), Some(point)) = (
                                self.view.mindmap.relation_from.as_ref().and_then(|id| {
                                    self.document.mind_nodes.iter().find(|node| &node.id == id)
                                }),
                                pointer.filter(|_| {
                                    response.hovered() || self.view.mindmap.relation_dragging
                                }),
                            ) {
                                let target = pointer_node
                                    .as_ref()
                                    .filter(|id| id.as_str() != from.id.as_str())
                                    .and_then(|id| {
                                        self.document.mind_nodes.iter().find(|node| &node.id == id)
                                    });
                                if let Some(target) = target {
                                    if let Some(points) = relation_path(
                                        &MindMapRelation {
                                            from: from.id.clone(),
                                            to: target.id.clone(),
                                            ..MindMapRelation::default()
                                        },
                                        &self.document.mind_nodes,
                                    ) {
                                        paint_relation_path(
                                            p,
                                            &points,
                                            origin,
                                            self.zoom,
                                            MindMapLinePattern::Dashed,
                                            theme.border_strong,
                                            true,
                                        );
                                    }
                                } else {
                                    paint_relation_line(
                                        p,
                                        from,
                                        origin,
                                        (point.0 - rect.x, point.1 - rect.y),
                                        self.zoom,
                                        MindMapLinePattern::Dashed,
                                        theme.border_strong,
                                        true,
                                    );
                                }
                            }
                            for node in &self.document.mind_nodes {
                                let center = (
                                    origin.0 + node.pos[0] * self.zoom,
                                    origin.1 + node.pos[1] * self.zoom,
                                );
                                let rect = Rect::new(
                                    center.0 - node_half_width(node) * self.zoom,
                                    center.1 - node_half_height(node) * self.zoom,
                                    node_half_width(node) * 2.0 * self.zoom,
                                    node_half_height(node) * 2.0 * self.zoom,
                                );
                                if rect.x + rect.w < 0.0
                                    || rect.y + rect.h < 0.0
                                    || rect.x > w
                                    || rect.y > h
                                {
                                    continue;
                                }
                                let editing =
                                    self.view.mindmap.editing_node.as_ref() == Some(&node.id);
                                let text_rect = paint_node_with_style(
                                    p,
                                    node,
                                    rect,
                                    self.zoom,
                                    (self.selected_nodes.contains(&node.id), editing),
                                    self.document.mind_node_appearance(node, theme),
                                );
                                if editing {
                                    editor_rect = Some(text_rect);
                                }
                            }
                            if let Some((_, pos)) = drop_target.as_ref().filter(|_| down) {
                                paint_selection(
                                    p,
                                    Rect::new(
                                        origin.0 + (pos[0] - NODE_HALF_WIDTH) * self.zoom,
                                        origin.1 + (pos[1] - NODE_HALF_HEIGHT) * self.zoom,
                                        NODE_HALF_WIDTH * 2.0 * self.zoom,
                                        NODE_HALF_HEIGHT * 2.0 * self.zoom,
                                    ),
                                );
                            }
                            if let (Some(start), Some(point)) =
                                (self.view.mindmap.selection_start, pointer)
                            {
                                let end = world_point(point, rect, self.pan, self.zoom);
                                paint_selection(
                                    p,
                                    Rect::new(
                                        origin.0 + start[0].min(end[0]) * self.zoom,
                                        origin.1 + start[1].min(end[1]) * self.zoom,
                                        (end[0] - start[0]).abs() * self.zoom,
                                        (end[1] - start[1]).abs() * self.zoom,
                                    ),
                                );
                            }
                        });
                    let mut text_changed = false;
                    let mut resized_node = None;
                    let mut node_input = response;
                    let mut summary_editor_tab = false;
                    let mut remove_requested = false;
                    let mut editor_hovered = false;
                    let mut pan_from_editor = false;
                    let mut node_editor_focused = false;
                    if let (Some(id), Some(editor_rect)) =
                        (self.view.mindmap.editing_node.clone(), editor_rect)
                    {
                        let foreground = self
                            .document
                            .mind_nodes
                            .iter()
                            .find(|node| node.id == id)
                            .map(|node| self.document.mind_node_appearance(node, theme).text)
                            .unwrap_or(theme.foreground);
                        if let Some(node) = self
                            .document
                            .mind_nodes
                            .iter_mut()
                            .find(|node| node.id == id)
                        {
                            let editor_theme = cpui::Theme {
                                foreground,
                                control_height: 24.0 * self.zoom,
                                ..theme.with_font_size(node_font(node, self.zoom).size)
                            };
                            ui.column()
                                .absolute()
                                .left(editor_rect.x)
                                .top(editor_rect.y)
                                .w(editor_rect.w)
                                .h(editor_rect.h)
                                .overflow_hidden()
                                .children(|ui| {
                                    ui.with_theme(editor_theme, |ui| {
                                        ui.key(&id, |ui| {
                                            let text_before_pan =
                                                ((space && pressed) || middle_pressed)
                                                .then(|| node.text.clone());
                                            let node_before = node.clone();
                                            let size_before =
                                                (node_half_width(node), node_half_height(node));
                                            let single_line = node_text_line_count(node) == 1;
                                            let editor = ui
                                                .text_input(&mut node.text)
                                                .multiline(1)
                                                .w_fill()
                                                .h_fill()
                                                .unframed()
                                                .autofocus()
                                                .aria_label("节点文字");
                                            let editor = if single_line {
                                                editor.no_wrap()
                                            } else {
                                                editor
                                            }.response();
                                            let editor_will_focus =
                                                editor.focused() || self.view.mindmap.focus_editor;
                                            node_editor_focused = editor_will_focus;
                                            let exit_editor = editor_will_focus
                                                && ui.input().keys.contains(&Key::Escape);
                                            ui.set_scroll_offset(&editor, 0.0);
                                            editor_hovered = editor.hovered();
                                            pan_from_editor = editor_hovered
                                                && ((space && pressed) || middle_pressed);
                                            if pan_from_editor {
                                                if let Some(text) = text_before_pan {
                                                    node.text = text;
                                                }
                                            }
                                            if self.view.mindmap.focus_editor {
                                                ui.focus(&editor);
                                                if self.view.mindmap.select_new_node_text {
                                                    ui.select_text(&editor, 0..node.text.len());
                                                    self.view.mindmap.select_new_node_text = false;
                                                }
                                                self.view.mindmap.focus_editor = false;
                                            }
                                            let changed = editor.changed() && !pan_from_editor;
                                            text_changed |= changed;
                                            if changed && size_before != (node_half_width(node), node_half_height(node)) {
                                                resized_node = Some((node_before, size_before));
                                            }
                                            if ui
                                                .context_menu(&editor)
                                                .children(|ui| {
                                                    self.view
                                                        .mindmap
                                                        .context_node
                                                        .as_ref()
                                                        .is_some_and(|_| {
                                                            ui.menu_item("删除")
                                                                .icon(IconName::Trash)
                                                                .danger()
                                                                .clicked()
                                                        })
                                                })
                                                .unwrap_or(false)
                                            {
                                                remove_requested = true;
                                            }
                                            self.view.mindmap.node_editor = Some(editor);
                                            self.view.mindmap.node_editor_layout = Some((
                                                id.clone(), node.text.clone(),
                                                node_font(node, self.zoom), self.zoom,
                                            ));
                                            node_input = editor;
                                            if exit_editor {
                                                self.view.mindmap.stop_editing();
                                                ui.clear_focus();
                                                ui.request_repaint();
                                            }
                                        });
                                    });
                                });
                        }
                    }
                    if let Some(id) = self.view.mindmap.editing_annotation.clone() {
                        let annotation = if let Some(group) = self
                            .document
                            .mind_groups
                            .iter()
                            .find(|group| group.id == id)
                        {
                            group_label_bounds(group, &self.document.mind_nodes, self.document.mind_layout)
                                .map(|bounds| (bounds, (2.0, 0.0), 13.0, theme.foreground))
                        } else {
                            self.document
                                .mind_relations
                                .iter()
                                .find(|relation| relation.id == id)
                                .and_then(|relation| relation_label_bounds(relation, &self.document.mind_nodes))
                                .map(|bounds| (bounds, (8.0, 12.0), 12.0, theme.accent))
                        };
                        if let Some((bounds, inset, font_size, foreground)) = annotation {
                            let is_summary_annotation = self.document.mind_groups.iter().any(|group| {
                                group.id == id && group.kind == MindMapGroupKind::Summary
                            });
                            let text = if self.view.mindmap.selected_group.as_ref() == Some(&id) {
                                self.document
                                    .mind_groups
                                    .iter_mut()
                                    .find(|group| group.id == id)
                                    .map(|group| &mut group.text)
                            } else {
                                self.document
                                    .mind_relations
                                    .iter_mut()
                                    .find(|relation| relation.id == id)
                                    .map(|relation| &mut relation.text)
                            };
                            if let Some(text) = text {
                                let canvas = response.rect();
                                let mut changed = false;
                                ui.column()
                                    .absolute()
                                    .left(canvas.w / 2.0 + self.pan[0] + (bounds.x + inset.0) * self.zoom)
                                    .top(canvas.h / 2.0 + self.pan[1] + (bounds.y + inset.1) * self.zoom)
                                    .w((bounds.w - inset.0 * 2.0) * self.zoom)
                                    .h((bounds.h - inset.1) * self.zoom)
                                    .overflow_hidden()
                                    .children(|ui| {
                                        ui.with_theme(
                                            cpui::Theme {
                                                foreground,
                                                ..theme.with_font_size(font_size * self.zoom)
                                            },
                                            |ui| {
                                                ui.key(&id, |ui| {
                                                    let text_before_pan = ((space && pressed) || middle_pressed)
                                                        .then(|| text.clone());
                                                    let editor = ui
                                                        .text_input(text)
                                                        .w_fill()
                                                        .h_fill()
                                                        .unframed()
                                                        .autofocus()
                                                        .aria_label("外框或关联文字")
                                                        .response();
                                                    editor_hovered = editor.hovered();
                                                    pan_from_editor =
                                                        editor_hovered && ((space && pressed) || middle_pressed);
                                                    if pan_from_editor {
                                                        if let Some(previous) = text_before_pan {
                                                            *text = previous;
                                                        }
                                                    }
                                                    if self.view.mindmap.focus_editor {
                                                        ui.focus(&editor);
                                                        self.view.mindmap.focus_editor = false;
                                                    }
                                                    changed = editor.changed() && !pan_from_editor;
                                                    summary_editor_tab = ui.input().preedit.is_empty()
                                                        && ui.key_pressed_on(&editor, Key::Tab)
                                                        && is_summary_annotation;
                                                    if editor.submitted() && ui.input().preedit.is_empty() {
                                                        self.view.mindmap.stop_editing();
                                                        ui.focus(&response);
                                                        ui.request_repaint();
                                                    }
                                                });
                                            },
                                        );
                                    });
                                if changed {
                                    history_edit = Some(HistoryEdit::Annotation(id));
                                    self.changed();
                                }
                            }
                        }
                    }
                    if pan_from_editor {
                        self.view.mindmap.reset();
                        self.view.mindmap.stop_editing();
                        self.view.mindmap.last_pointer = pointer;
                        self.view.mindmap.panning = true;
                        ui.request_repaint();
                    } else if pressed && !response.hovered() && !editor_hovered {
                        self.view.mindmap.stop_editing();
                    }
                    if ui
                        .context_menu(&response)
                        .children(|ui| {
                            self.view.mindmap.context_node.as_ref().is_some_and(|_| {
                                ui.menu_item("删除")
                                    .icon(IconName::Trash)
                                    .danger()
                                    .clicked()
                            })
                        })
                        .unwrap_or(false)
                    {
                        remove_requested = true;
                    }
                    if (self.selected_node.is_some()
                        || self.view.mindmap.selected_relation.is_some())
                        && !node_editor_focused
                        && self.view.mindmap.editing_annotation.is_none()
                        && (ui.key_pressed_on(&response, Key::Delete)
                            || ui.key_pressed_on(&response, Key::Backspace))
                    {
                        ui.take_key(Key::Delete);
                        ui.take_key(Key::Backspace);
                        if self.view.mindmap.selected_relation.is_some() {
                            self.remove_relation();
                        } else {
                            remove_requested = true;
                        }
                        ui.clear_focus();
                        ui.request_repaint();
                    }
                    if remove_requested {
                        self.remove_node();
                        self.view.mindmap.context_node = None;
                        ui.clear_focus();
                        ui.request_repaint();
                    }
                    let summary_id = self.view.mindmap.selected_group.as_ref().filter(|id| {
                        self.document.mind_groups.iter().any(|group| {
                            &group.id == *id && group.kind == MindMapGroupKind::Summary
                        })
                    }).cloned();
                    let node_id = self.view.mindmap.editing_node.as_ref()
                        .or(self.selected_node.as_ref()).or(summary_id.as_ref());
                    let add_key = summary_editor_tab.then_some(Key::Tab)
                        .or(editor_key.filter(|&key| key != Key::Enter)).or_else(|| {
                        [Key::Enter, Key::Tab].into_iter().find(|&key| {
                            self.view.mindmap.editing_annotation.is_none()
                                && ui.input().preedit.is_empty()
                                && ui.key_pressed_on(&node_input, key)
                        })
                    });
                    if let (Some(id), Some(key)) = (node_id, add_key) {
                        ui.take_key(key);
                        let parent = if key == Key::Tab || summary_id.as_ref() == Some(id) {
                            Some(id.clone())
                        } else {
                            self.document
                                .mind_nodes
                                .iter()
                                .find(|node| &node.id == id)
                                .and_then(|node| node.parent.clone())
                        };
                        if parent.is_some() || layout_options.free_branches {
                            self.add_node(parent);
                            ui.request_repaint();
                        }
                    } else if text_changed {
                        if let Some((previous_node, previous_size)) = resized_node.as_ref().filter(|_| {
                            layout_options.requires_rearrangement(self.document.mind_structure)
                        }) {
                            resize_mindmap_node(
                                &mut self.document.mind_nodes,
                                previous_node,
                                *previous_size,
                                self.document.mind_layout,
                                self.document.mind_structure,
                                layout_options,
                            );
                        }
                        if !remove_requested {
                            history_edit = self
                                .view
                                .mindmap
                                .editing_node
                                .clone()
                                .map(HistoryEdit::Text);
                        }
                        self.changed();
                        ui.request_repaint();
                    }
                    if editor_key == Some(Key::Enter) {
                        self.view.mindmap.stop_editing();
                        ui.focus(&response);
                        ui.request_repaint();
                    }
                    self.surface_navigation(ui, &response);
                    if self.view.mindmap.relation_from.is_some()
                        && (response.hovered() || self.view.mindmap.relation_dragging)
                    {
                        ui.request_repaint();
                    }
                    if response.hovered()
                        || (space && editor_hovered)
                        || self.view.mindmap.panning
                    {
                        ui.set_cursor(if space
                            || self.view.mindmap.tool == MindMapTool::Pan
                            || self.view.mindmap.panning
                        {
                            CursorIcon::Grab
                        } else if self.view.mindmap.relation_from.is_some() {
                            CursorIcon::Crosshair
                        } else if self.view.mindmap.drag_relation.is_some()
                            || pointer.is_some_and(|point| {
                                let world = world_point(point, response.rect(), self.pan, self.zoom);
                                !self.document.mind_nodes.iter().any(|node| {
                                    (world[0] - node.pos[0]).abs() <= node_half_width(node)
                                        && (world[1] - node.pos[1]).abs() <= node_half_height(node)
                                }) && self.document.mind_relations.iter().any(|relation| {
                                    relation_hit_test(
                                        relation,
                                        &self.document.mind_nodes,
                                        world,
                                        8.0 / self.zoom,
                                    )
                                })
                            })
                        {
                            CursorIcon::Grab
                        } else {
                            CursorIcon::Default
                        });
                    }
                    if moved {
                        history_edit = self
                            .view
                            .mindmap
                            .drag_node
                            .clone()
                            .map(HistoryEdit::Move)
                            .or_else(|| {
                                self.view
                                    .mindmap
                                    .drag_relation
                                    .clone()
                                    .map(HistoryEdit::MoveRelation)
                            });
                        self.changed();
                    }
                    ui.key("mindmap-zoom-controls", |ui| self.surface_zoom_controls(ui));
                });

                if self.view.mindmap.style_open {
                    let selected_style_node = if self.selected_nodes.len() == 1 {
                        self.document
                            .mind_nodes
                            .iter()
                            .find(|node| self.selected_nodes.contains(&node.id))
                            .cloned()
                    } else {
                        None
                    };
                    let root_selected = selected_style_node.as_ref()
                        .is_some_and(|node| node.parent.is_none());
                    if selected_style_node.is_none() {
                        self.view.mindmap.canvas_tab = true;
                    } else if root_selected && self.selected_nodes != before.selected_nodes {
                        self.view.mindmap.canvas_tab = false;
                    }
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
                                    ui.tabs(
                                        &mut self.view.mindmap.canvas_tab,
                                        &[(false, "样式"), (true, "画布")],
                                    )
                                    .line()
                                    .disabled_tabs(if selected_style_node.is_some() {
                                        &[]
                                    } else {
                                        &[false]
                                    })
                                    .aria_label("导图样式面板");
                                });
                            if !self.view.mindmap.canvas_tab {
                                if let Some(node) = &selected_style_node {
                                    let appearance = self.document.mind_node_appearance(node, theme);
                                    style_node_id = Some(node.id.clone());
                                    node_color = appearance.fill;
                                    text_color = appearance.text;
                                    shape = appearance.style;
                                    text_style = node.text_style.clone();
                                    no_fill = node.no_fill;
                                    border_pattern = appearance.border_pattern;
                                    border_color = giorgio_workbench::mindmap_render::parse_map_color(
                                        node.border_color.as_deref(),
                                        theme.border_strong,
                                    );
                                }
                            }
                            ui.scroll().fill().px(20).pt(12).pb(18).gap(16).children(|ui| {
                                if self.view.mindmap.canvas_tab {
                                    ui.collapsible("主题").default_open(true).children(|ui| {
                                        ui.column().w_fill().gap(12).children(|ui| {
                                            let palette_settings =
                                                map_select(ui, "配色方案", palette.label());
                                            ui.popover(&palette_settings).w(396).children(|ui| {
                                                ui.tabs(
                                                    &mut self.view.mindmap.classic_palette,
                                                    &[(false, "缤纷"), (true, "经典")],
                                                )
                                                .line();
                                                let options = if self.view.mindmap.classic_palette {
                                                    &MindMapPalette::CLASSIC[..]
                                                } else {
                                                    &MindMapPalette::COLOURFUL[..]
                                                };
                                                ui.scroll().w_fill().h(390).children(|ui| {
                                                    ui.grid_cols(2).w_fill().gap(8).children(
                                                        |ui| {
                                                            for &option in options {
                                                                let tile = preset_tile(
                                                                    ui,
                                                                    option.label(),
                                                                    palette == option,
                                                                    true,
                                                                    |p| {
                                                                        let (w, _) = p.size();
                                                                        for (index, color) in option
                                                                            .colors()
                                                                            .into_iter()
                                                                            .enumerate()
                                                                        {
                                                                            let width =
                                                                                (w - 20.0) / 6.0;
                                                                            p.rect(
                                                                                Rect::new(
                                                                                    10.0 + index
                                                                                        as f32
                                                                                        * width,
                                                                                    12.0,
                                                                                    width + 0.5,
                                                                                    24.0,
                                                                                ),
                                                                                Color::hex(color),
                                                                            );
                                                                        }
                                                                    },
                                                                );
                                                                if preset_clicked(ui, &tile) {
                                                                    palette = option;
                                                                    ui.close_popover();
                                                                }
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                            selected_preset = map_preset_picker(
                                                ui, MapPreset::current(&self.document),
                                            );
                                        });
                                    });
                                    ui.separator();
                                    ui.collapsible("显示").default_open(true).children(|ui| {
                                        let mut show_grid = !self.view.hide_surface_grid;
                                        ui.switch(&mut show_grid, "点阵网格");
                                        self.view.hide_surface_grid = !show_grid;
                                    });
                                } else {
                                    ui.stack().w_fill().justify_end().children(|ui| {
                                        ui.column().w_fill().gap(12).children(|ui| {
                                            ui.collapsible("形状").default_open(true).children(|ui| {
                                                map_property(ui, "填充", |ui| {
                                                    fill_changed |= ui
                                                        .select(
                                                            &mut no_fill,
                                                            &[(false, "颜色"), (true, "无")],
                                                        )
                                                        .w(92)
                                                        .small()
                                                        .aria_label("节点填充")
                                                        .changed();
                                                    (node_color_changed, reset_node_color) = style_color(
                                                        ui,
                                                        ("节点颜色", "填充不透明度"),
                                                        &mut node_color,
                                                        no_fill && !root_selected,
                                                        false,
                                                        palette,
                                                        &mut self.view.mindmap.recent_shape_colors,
                                                    );
                                                });
                                                map_property(ui, "边框", |ui| {
                                                    border_pattern_changed =
                                                        map_border_style(ui, &mut border_pattern);
                                                    (border_changed, reset_border) = style_color(
                                                        ui,
                                                        ("边框颜色", "边框不透明度"),
                                                        &mut border_color,
                                                        false,
                                                        false,
                                                        palette,
                                                        &mut self.view.mindmap.recent_shape_colors,
                                                    );
                                                });
                                            });
                                        });
                                        shape_changed |= map_shape_picker(ui, &mut shape);
                                    });
                                    ui.separator();
                                    ui.collapsible("文本").default_open(true).children(|ui| {
                                        ui.column()
                                            .w_fill()
                                            .gap(10)
                                            .children(|ui| {
                                                map_property(ui, "字号", |ui| {
                                                    ui.row().w(STYLE_CONTROL_WIDTH).children(|ui| {
                                                        let mut size = f64::from(text_style.font_size);
                                                        if ui
                                                            .number_input(&mut size, 8.0..=30.0)
                                                            .step(1.0)
                                                            .decimals(0)
                                                            .small()
                                                            .aria_label("节点字号")
                                                            .changed()
                                                        {
                                                            text_style.font_size = size as f32;
                                                            node_style_changed = true;
                                                        }
                                                    });
                                                    (text_color_changed, reset_text_color) = style_color(
                                                        ui,
                                                        ("文字颜色", "文字不透明度"),
                                                        &mut text_color,
                                                        false,
                                                        false,
                                                        palette,
                                                        &mut self.view.mindmap.recent_shape_colors,
                                                    );
                                                });
                                                ui.row()
                                                    .w_fill()
                                                    .gap(2)
                                                    .rounded(6)
                                                    .bg(theme.surface)
                                                    .border(1, theme.border)
                                                    .children(|ui| {
                                                        for (label, glyph, active) in [
                                                            ("加粗", "B", &mut text_style.bold),
                                                            ("斜体", "I", &mut text_style.italic),
                                                            (
                                                                "删除线",
                                                                "S̶",
                                                                &mut text_style.strikethrough,
                                                            ),
                                                            ("下划线", "U̲", &mut text_style.underline),
                                                        ] {
                                                            if ui
                                                                .button(glyph)
                                                                .w_fill()
                                                                .small()
                                                                .aria_label(label)
                                                                .tooltip(label)
                                                                .when(*active, |button| {
                                                                    button.variant(
                                                                        cpui::ButtonVariant::Secondary,
                                                                    )
                                                                })
                                                                .when(!*active, |button| button.ghost())
                                                                .clicked()
                                                            {
                                                                *active = !*active;
                                                                node_style_changed = true;
                                                            }
                                                        }
                                                    });
                                                node_style_changed |=
                                                    map_alignment(ui, &mut text_style.align);
                                            });
                                    });
                                    ui.separator();
                                    reset_style =
                                        ui.button("重设样式").outline().w_fill().small().clicked();
                                    return;
                                }
                                ui.separator();
                                ui.collapsible("结构").default_open(true).children(|ui| {
                                    ui.column().w_fill().gap(12).children(|ui| {
                                        let direction_label = |direction| match direction {
                                            MindMapLayout::Down => "向下",
                                            MindMapLayout::Right if structure == MindMapStructure::MindMap => "右侧优先",
                                            MindMapLayout::Left if structure == MindMapStructure::MindMap => "左侧优先",
                                            MindMapLayout::Right => "向右",
                                            MindMapLayout::Left => "向左",
                                        };
                                        let layout_settings = map_select(
                                            ui,
                                            "排版方向",
                                            direction_label(layout),
                                        );
                                        ui.popover(&layout_settings).w(180).children(|ui| {
                                            ui.column().w_fill().gap(2).children(|ui| {
                                                for (option, icon) in [
                                                    (MindMapLayout::Down, IconName::ArrowDown),
                                                    (MindMapLayout::Right, IconName::ArrowRight),
                                                    (MindMapLayout::Left, IconName::ArrowLeft),
                                                ] {
                                                    if ui
                                                        .menu_item(direction_label(option))
                                                        .icon(icon)
                                                        .checked(layout == option)
                                                        .disabled(
                                                            !structure.supports_layout(option),
                                                        )
                                                        .clicked()
                                                    {
                                                        layout = option;
                                                        layout_changed = true;
                                                        ui.close_popover();
                                                    }
                                                }
                                            });
                                        });
                                    });
                                });
                                ui.separator();
                                ui.collapsible("分支").default_open(true).children(|ui| {
                                    ui.column().w_fill().gap(12).children(|ui| {
                                        line_style_changed |= map_branch_style(ui, &mut line_style);
                                        let line_width_settings =
                                            map_select(ui, "粗细", line_width.label());
                                        ui.popover(&line_width_settings).w(150).children(|ui| {
                                            ui.column().w_fill().gap(2).children(|ui| {
                                                for option in MindMapLineWidth::ALL {
                                                    if ui
                                                        .menu_item(option.label())
                                                        .checked(line_width == option)
                                                        .clicked()
                                                    {
                                                        line_width = option;
                                                        ui.close_popover();
                                                    }
                                                }
                                            });
                                        });
                                        map_property(ui, "线条", |ui| {
                                            let trigger = ui
                                                .canvas(Sizing::FILL, 30)
                                                .rounded(5)
                                                .aria_role(cpui::accesskit::Role::Button)
                                                .aria_label("线条")
                                                .aria_value(line_pattern.label())
                                                .keys(&[Key::Space, Key::Enter])
                                                .paint(|p| {
                                                    let (w, h) = p.size();
                                                    let theme = *p.theme();
                                                    p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
                                                    p.rounded(
                                                        Rect::new(1.0, 1.0, w - 2.0, h - 2.0),
                                                        4.0,
                                                        if p.response().hovered() { theme.secondary } else { theme.surface },
                                                    );
                                                    paint_line_pattern_preview(p, line_pattern, true);
                                                });
                                            ui.tooltip(&trigger, line_pattern.label());
                                            if trigger.hovered() {
                                                ui.set_cursor(CursorIcon::Pointer);
                                            }
                                            ui.popover(&trigger).w(260).children(|ui| {
                                                ui.column().w_fill().gap(2).children(|ui| {
                                                    for option in [
                                                        MindMapLinePattern::None,
                                                        MindMapLinePattern::Solid,
                                                        MindMapLinePattern::Dashed,
                                                        MindMapLinePattern::Dotted,
                                                    ] {
                                                        if option == MindMapLinePattern::Solid {
                                                            ui.separator();
                                                        }
                                                        let response = ui
                                                            .canvas(Sizing::FILL, 44)
                                                            .rounded(6)
                                                            .aria_role(cpui::accesskit::Role::RadioButton)
                                                            .aria_label(option.label())
                                                            .aria_value(if line_pattern == option { "已选择" } else { "未选择" })
                                                            .keys(&[Key::Space, Key::Enter])
                                                            .paint(|p| {
                                                                let (w, h) = p.size();
                                                                let theme = *p.theme();
                                                                if p.response().hovered() {
                                                                    p.rounded(Rect::new(0.0, 0.0, w, h), 6.0, theme.secondary);
                                                                }
                                                                if line_pattern == option {
                                                                    p.icon(
                                                                        IconName::Check,
                                                                        Rect::new(12.0, (h - 16.0) / 2.0, 16.0, 16.0),
                                                                        theme.foreground,
                                                                    );
                                                                }
                                                                paint_line_pattern_preview(p, option, false);
                                                            });
                                                        ui.tooltip(&response, option.label());
                                                        if response.hovered() {
                                                            ui.set_cursor(CursorIcon::Pointer);
                                                        }
                                                        if response.clicked()
                                                            || ui.key_pressed_on(&response, Key::Space)
                                                            || ui.key_pressed_on(&response, Key::Enter)
                                                        {
                                                            line_pattern_changed = true;
                                                            line_pattern = option;
                                                            ui.close_popover();
                                                        }
                                                    }
                                                });
                                            });
                                        });

                                        map_property(ui, "终点", |ui| {
                                            let trigger = ui
                                                .canvas(Sizing::FILL, 30)
                                                .rounded(5)
                                                .aria_role(cpui::accesskit::Role::Button)
                                                .aria_label("终点")
                                                .aria_value(line_end.label())
                                                .keys(&[Key::Space, Key::Enter])
                                                .paint(|p| {
                                                    let (w, h) = p.size();
                                                    let theme = *p.theme();
                                                    p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
                                                    p.rounded(
                                                        Rect::new(1.0, 1.0, w - 2.0, h - 2.0),
                                                        4.0,
                                                        if p.response().hovered() {
                                                            theme.secondary
                                                        } else {
                                                            theme.surface
                                                        },
                                                    );
                                                    paint_line_end_preview(p, line_end, true);
                                                });
                                            ui.tooltip(&trigger, line_end.label());
                                            if trigger.hovered() {
                                                ui.set_cursor(CursorIcon::Pointer);
                                            }
                                            ui.popover(&trigger).w(280).children(|ui| {
                                                ui.grid_cols(2).w_fill().gap(4).children(|ui| {
                                                    for option in MindMapLineEnd::ALL {
                                                        let response = ui
                                                            .canvas(Sizing::FILL, 60)
                                                            .rounded(6)
                                                            .aria_role(cpui::accesskit::Role::RadioButton)
                                                            .aria_label(option.label())
                                                            .aria_value(if line_end == option { "已选择" } else { "未选择" })
                                                            .keys(&[Key::Space, Key::Enter])
                                                            .paint(|p| {
                                                                let (w, h) = p.size();
                                                                let theme = *p.theme();
                                                                if line_end == option || p.response().hovered() {
                                                                    p.rounded(
                                                                        Rect::new(0.0, 0.0, w, h),
                                                                        6.0,
                                                                        if line_end == option {
                                                                            theme.accent.alpha(0.12)
                                                                        } else {
                                                                            theme.secondary
                                                                        },
                                                                    );
                                                                }
                                                                paint_line_end_preview(p, option, false);
                                                            });
                                                        ui.tooltip(&response, option.label());
                                                        if response.hovered() {
                                                            ui.set_cursor(CursorIcon::Pointer);
                                                        }
                                                        if response.clicked()
                                                            || ui.key_pressed_on(&response, Key::Space)
                                                            || ui.key_pressed_on(&response, Key::Enter)
                                                        {
                                                            line_end = option;
                                                            ui.close_popover();
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                        map_property(ui, "颜色", |ui| {
                                            (line_color_changed, reset_line_color) =
                                                map_color(ui, "连线颜色", &mut line_color, false);
                                            if line_color_changed && !reset_line_color {
                                                rainbow_branches = false;
                                            }
                                        });
                                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                                            ui.row().w_fill().children(|ui| {
                                                ui.checkbox(&mut rainbow_branches, "彩虹分支");
                                            });
                                            let palette_settings = ui
                                                .canvas(80, 30)
                                                .aria_role(cpui::accesskit::Role::Button)
                                                .aria_label("彩虹分支配色")
                                                .keys(&[Key::Space, Key::Enter])
                                                .paint(|p| {
                                                    let (w, h) = p.size();
                                                    p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
                                                    p.rounded(Rect::new(1.0, 1.0, w - 2.0, h - 2.0), 4.0, theme.surface);
                                                    let colors = branch_palette.colors();
                                                    for step in 0..60 {
                                                        let angle = step as f32 * std::f32::consts::TAU / 60.0;
                                                        p.line(
                                                            (27.0 + angle.cos() * 5.0, h / 2.0 + angle.sin() * 5.0),
                                                            (27.0 + angle.cos() * 10.0, h / 2.0 + angle.sin() * 10.0),
                                                            1.2,
                                                            Color::hex(colors[step / 10]),
                                                        );
                                                    }
                                                    p.line((60.0, h / 2.0 - 2.0), (64.0, h / 2.0 + 2.0), 1.4, theme.foreground);
                                                    p.line((64.0, h / 2.0 + 2.0), (68.0, h / 2.0 - 2.0), 1.4, theme.foreground);
                                                });
                                            ui.tooltip(&palette_settings, branch_palette.label());
                                            if palette_settings.hovered() {
                                                ui.set_cursor(CursorIcon::Pointer);
                                            }
                                            ui.popover(&palette_settings).w(300).children(|ui| {
                                                ui.grid_cols(2).w_fill().gap(4).children(|ui| {
                                                    for option in MindMapPalette::COLOURFUL
                                                        .into_iter()
                                                        .chain(MindMapPalette::CLASSIC)
                                                    {
                                                        if ui.menu_item(option.label())
                                                            .checked(branch_palette == option)
                                                            .clicked()
                                                        {
                                                            branch_palette = option;
                                                            rainbow_branches = true;
                                                            ui.close_popover();
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                    });
                                });
                                ui.separator();
                                ui.collapsible("导图样式").default_open(true).children(|ui| {
                                    ui.column().w_fill().gap(14).children(|ui| {
                                        ui.checkbox(&mut layout_options.auto_balance, "自动平衡布局");
                                        ui.checkbox(&mut layout_options.compact, "紧凑型布局");
                                        ui.checkbox(&mut layout_options.align_siblings, "同级主题对齐");
                                    });
                                });
                                ui.separator();
                                ui.collapsible("高级布局").default_open(true).children(|ui| {
                                    ui.column().w_fill().gap(14).children(|ui| {
                                        ui.checkbox(&mut layout_options.free_branches, "分支自由布局");
                                        ui.checkbox(&mut layout_options.flexible_floating, "灵活自由主题");
                                    });
                                });
                                ui.separator();
                                reset_style =
                                    ui.button("重设样式").outline().w_fill().small().clicked();
                            });
                        });
                }
            });
            let mut style_changed = false;
            if layout_options.free_branches && !self.document.mind_layout_options.free_branches {
                let mut arranged = self.document.mind_nodes.clone();
                arrange_mindmap_with_options(
                    &mut arranged,
                    layout,
                    structure,
                    MindMapLayoutOptions {
                        free_branches: false,
                        ..layout_options
                    },
                );
                let offsets: BTreeMap<_, _> = self.document.mind_nodes
                    .iter()
                    .zip(&arranged)
                    .map(|(node, arranged)| {
                        (
                            node.id.clone(),
                            [node.pos[0] - arranged.pos[0], node.pos[1] - arranged.pos[1]],
                        )
                    })
                    .collect();
                for node in &mut self.document.mind_nodes {
                    if let Some(offset) = offsets.get(&node.id) {
                        let parent_offset = node.parent
                            .as_ref()
                            .and_then(|parent| offsets.get(parent))
                            .copied()
                            .unwrap_or([0.0; 2]);
                        node.layout_offset = Some([
                            offset[0] - parent_offset[0],
                            offset[1] - parent_offset[1],
                        ]);
                    }
                }
            }
            if self.document.mind_rainbow_branches() != rainbow_branches
                || self.document.mind_branch_palette.unwrap_or_default() != branch_palette
            {
                self.document.mind_monochrome_branches = !rainbow_branches;
                self.document.mind_branch_palette = Some(branch_palette);
                style_changed = true;
            }
            if self.document.mind_palette != palette {
                self.document.mind_palette = palette;
                style_changed = true;
            }
            if line_style_changed && self.document.mind_line_style != line_style {
                self.document.mind_line_style = line_style;
                style_changed = true;
            }
            if self.view.mindmap.canvas_tab
                && self.document.mind_line_width != line_width
            {
                self.document.mind_line_width = line_width;
                style_changed = true;
            }
            if line_pattern_changed {
                self.document.mind_line_pattern = line_pattern;
                for group in &mut self.document.mind_groups {
                    group.pattern = line_pattern;
                }
                for relation in &mut self.document.mind_relations {
                    relation.pattern = line_pattern;
                }
                style_changed = true;
            }
            if self.view.mindmap.canvas_tab && self.document.mind_line_end != line_end {
                self.document.mind_line_end = line_end;
                style_changed = true;
            }
            if (layout_changed && self.document.mind_layout != layout)
                || self.document.mind_layout_options != layout_options
            {
                selected_preset = Some(MapPreset {
                    layout,
                    options: layout_options,
                    ..MapPreset::current(&self.document)
                });
            }
            if let Some(preset) = selected_preset {
                preset.apply(&mut self.document);
                style_changed = true;
            }
            if line_color_changed || reset_line_color {
                self.document.mind_line_color = if reset_line_color {
                    None
                } else {
                    Some(format_color(line_color))
                };
                style_changed = true;
            }
            if self.view.mindmap.canvas_tab && (node_color_changed || reset_node_color) {
                self.document.mind_node_color = if reset_node_color {
                    None
                } else {
                    Some(format_color(node_color))
                };
                for node in &mut self.document.mind_nodes {
                    node.color = self.document.mind_node_color.clone();
                }
                style_changed = true;
            }
            if reset_style && self.view.mindmap.canvas_tab {
                self.document.mind_style = MindMapStyle::default();
                self.document.mind_table_style = MindMapTableStyle::default();
                self.document.mind_palette = MindMapPalette::default();
                self.document.mind_branch_palette = None;
                self.document.mind_monochrome_branches = false;
                self.document.mind_layout_options = MindMapLayoutOptions::default();
                self.document.mind_line_style = MindMapLineStyle::default();
                self.document.mind_line_width = MindMapLineWidth::default();
                self.document.mind_line_pattern = MindMapLinePattern::default();
                self.document.mind_line_end = MindMapLineEnd::default();
                self.document.mind_line_color = None;
                self.document.mind_node_color = None;
                self.document.mind_no_fill = false;
                self.document.mind_border_color = None;
                self.document.mind_border_pattern = None;
                self.document.mind_text_style = MindNodeTextStyle::default();
                for node in &mut self.document.mind_nodes {
                    node.color = None;
                    node.layout_offset = None;
                    node.shape = None;
                    node.no_fill = false;
                    node.border_color = None;
                    node.border_pattern = None;
                    node.text_style = MindNodeTextStyle::default();
                }
                arrange_mindmap_with_groups(
                    &mut self.document.mind_nodes,
                    &self.document.mind_groups,
                    self.document.mind_layout,
                    self.document.mind_structure,
                    self.document.mind_layout_options,
                );
                style_changed = true;
            }
            if node_style_changed
                || shape_changed
                || fill_changed
                || border_changed
                || border_pattern_changed
                || reset_border
                || text_color_changed
                || reset_text_color
                || (style_node_id.is_some()
                    && (node_color_changed || reset_node_color || reset_style))
            {
                if let Some(id) = style_node_id.as_deref() {
                    if let Some(node) = self
                        .document
                        .mind_nodes
                        .iter_mut()
                        .find(|node| node.id == id)
                    {
                        if reset_style {
                            node.color = self.document.mind_node_color.clone();
                            node.shape = None;
                            node.no_fill = self.document.mind_no_fill;
                            node.border_color = self.document.mind_border_color.clone();
                            node.border_pattern = self.document.mind_border_pattern;
                            node.text_style = self.document.mind_text_style.clone();
                        } else {
                            if node_color_changed || reset_node_color {
                                node.color = if reset_node_color {
                                    self.document.mind_node_color.clone()
                                } else {
                                    Some(format_color(node_color))
                                };
                            }
                            if shape_changed {
                                node.shape = Some(shape);
                            }
                            if fill_changed {
                                node.no_fill = no_fill;
                            } else if node.parent.is_none() && node_color_changed && !reset_node_color {
                                node.no_fill = false;
                            }
                            if border_pattern_changed {
                                node.border_pattern = (node.parent.is_none()
                                    || border_pattern != MindMapLinePattern::None)
                                    .then_some(border_pattern);
                            } else if node.parent.is_none()
                                && border_changed
                                && !reset_border
                                && border_pattern == MindMapLinePattern::None
                            {
                                node.border_pattern = Some(MindMapLinePattern::Solid);
                            }
                            if text_color_changed || reset_text_color {
                                text_style.text_color = if reset_text_color {
                                    self.document.mind_text_style.text_color.clone()
                                } else {
                                    Some(format_color(text_color))
                                };
                            }
                            if node_style_changed || text_color_changed || reset_text_color {
                                node.text_style = text_style.clone();
                            }
                            if border_changed || reset_border {
                                node.border_color = if reset_border {
                                    self.document.mind_border_color.clone()
                                } else {
                                    Some(format_color(border_color))
                                };
                            }
                        }
                    }
                } else if self.view.mindmap.canvas_tab {
                    if shape_changed {
                        self.document.mind_style = shape;
                    }
                    if fill_changed {
                        self.document.mind_no_fill = no_fill;
                    }
                    if border_pattern_changed {
                        self.document.mind_border_pattern = (border_pattern != MindMapLinePattern::None)
                            .then_some(border_pattern);
                    }
                    if border_changed || reset_border {
                        self.document.mind_border_color = if reset_border {
                            None
                        } else {
                            Some(format_color(border_color))
                        };
                    }
                    if text_color_changed || reset_text_color {
                        text_style.text_color = if reset_text_color {
                            None
                        } else {
                            Some(format_color(text_color))
                        };
                    }
                    for node in &mut self.document.mind_nodes {
                        if shape_changed {
                            node.shape = None;
                        }
                        if fill_changed {
                            node.no_fill = no_fill;
                        }
                        if border_pattern_changed {
                            node.border_pattern = self.document.mind_border_pattern;
                        }
                        if node_style_changed {
                            let original = &self.document.mind_text_style;
                            if original.font_size != text_style.font_size {
                                node.text_style.font_size = text_style.font_size;
                            }
                            if original.bold != text_style.bold {
                                node.text_style.bold = text_style.bold;
                            }
                            if original.italic != text_style.italic {
                                node.text_style.italic = text_style.italic;
                            }
                            if original.underline != text_style.underline {
                                node.text_style.underline = text_style.underline;
                            }
                            if original.strikethrough != text_style.strikethrough {
                                node.text_style.strikethrough = text_style.strikethrough;
                            }
                            if original.align != text_style.align {
                                node.text_style.align = text_style.align;
                            }
                        }
                        if text_color_changed || reset_text_color {
                            node.text_style.text_color = text_style.text_color.clone();
                        }
                        if border_changed || reset_border {
                            node.border_color = self.document.mind_border_color.clone();
                        }
                    }
                    self.document.mind_text_style = text_style;
                }
                style_changed = true;
                self.view.mindmap.editing_node = None;
                self.view.mindmap.focus_editor = false;
            }
            if style_changed {
                if (node_style_changed || shape_changed || reset_style)
                    && self
                        .document
                        .mind_layout_options
                        .requires_rearrangement(self.document.mind_structure)
                {
                    set_node_layout_style(self.document.mind_style);
                    arrange_mindmap_with_groups(
                        &mut self.document.mind_nodes,
                        &self.document.mind_groups,
                        self.document.mind_layout,
                        self.document.mind_structure,
                        self.document.mind_layout_options,
                    );
                }
                self.changed();
                ui.request_repaint();
            }
        });
        if self.document != before.document {
            arrange_summary_branches(
                &mut self.document.mind_nodes, &self.document.mind_groups,
                self.document.mind_layout, self.document.mind_layout_options,
            );
            if history_edit.is_none() || self.view.mindmap.history_edit != history_edit {
                if self.view.mindmap.undo.len() == HISTORY_LIMIT {
                    self.view.mindmap.undo.remove(0);
                }
                self.view.mindmap.undo.push(before);
            } else if self
                .view
                .mindmap
                .undo
                .last()
                .is_some_and(|snapshot| snapshot.document == self.document)
            {
                self.view.mindmap.undo.pop();
                history_edit = None;
            }
            self.view.mindmap.redo.clear();
            self.view.mindmap.history_edit = history_edit;
        }
        if ui.key_pressed(Key::Undo) {
            ui.take_key(Key::Undo);
            history_action = Some(false);
        } else if ui.key_pressed(Key::Redo) {
            ui.take_key(Key::Redo);
            history_action = Some(true);
        }
        if let Some(redo) = history_action {
            let history = if redo {
                &mut self.view.mindmap.redo
            } else {
                &mut self.view.mindmap.undo
            };
            if let Some(snapshot) = history.pop() {
                let current = self.mindmap_snapshot();
                if redo {
                    self.view.mindmap.undo.push(current);
                } else {
                    self.view.mindmap.redo.push(current);
                }
                self.document = Document {
                    title: std::mem::take(&mut self.document.title),
                    kind: self.document.kind,
                    markdown: std::mem::take(&mut self.document.markdown),
                    columns: std::mem::take(&mut self.document.columns),
                    cards: std::mem::take(&mut self.document.cards),
                    strokes: std::mem::take(&mut self.document.strokes),
                    obsidian_canvas: self.document.obsidian_canvas.take(),
                    ..snapshot.document
                };
                self.selected_node = snapshot.selected_node;
                self.selected_nodes = snapshot.selected_nodes;
                self.view.mindmap.reset();
                self.view.mindmap.stop_editing();
                self.view.mindmap.context_node = None;
                self.view.mindmap.relation_from = None;
                self.view.mindmap.selected_group = snapshot.selected_group;
                self.view.mindmap.selected_relation = snapshot.selected_relation;
                self.view.mindmap.history_edit = None;
                self.changed();
                ui.clear_focus();
                ui.request_repaint();
            }
        }
    }

    fn add_node(&mut self, parent: Option<String>) {
        self.view.mindmap.tool = MindMapTool::Select;
        self.view.mindmap.relation_from = None;
        self.view.mindmap.editing_annotation = None;
        self.view.mindmap.selected_group = None;
        self.view.mindmap.selected_relation = None;
        let summary_anchor = parent.as_ref().and_then(|id| {
            self.document.mind_groups.iter().find(|group| &group.id == id)
                .and_then(|group| summary_node(group, &self.document.mind_nodes, self.document.mind_layout))
        });
        let anchor = parent
            .as_ref()
            .and_then(|id| self.document.mind_nodes.iter().find(|node| &node.id == id))
            .or(summary_anchor.as_ref());
        let sibling = self
            .document
            .mind_nodes
            .iter()
            .filter(|node| node.parent == parent)
            .count();
        let offset = (sibling as f32 - 1.0) * 78.0;
        let pos = anchor
            .map(|node| match self.document.mind_layout {
                MindMapLayout::Down => [node.pos[0] + offset, node.pos[1] + 160.0],
                MindMapLayout::Right => [node.pos[0] + DEFAULT_LEVEL_SPACING, node.pos[1] + offset],
                MindMapLayout::Left => [node.pos[0] - DEFAULT_LEVEL_SPACING, node.pos[1] + offset],
            })
            .unwrap_or(match self.document.mind_layout {
                MindMapLayout::Down => [offset, 0.0],
                MindMapLayout::Right | MindMapLayout::Left => [0.0, offset],
            });
        let mut number = self.document.mind_nodes.len();
        while self
            .document
            .mind_nodes
            .iter()
            .any(|node| node.id == format!("node-{number}"))
        {
            number += 1;
        }
        let id = format!("node-{number}");
        self.selected_node = Some(id.clone());
        self.selected_nodes.clear();
        self.selected_nodes.insert(id.clone());
        self.view.mindmap.editing_node = Some(id.clone());
        self.view.mindmap.focus_editor = true;
        self.view.mindmap.select_new_node_text = true;
        self.document.mind_nodes.push(MindNode {
            id: id.clone(),
            text: "新想法".into(),
            pos,
            parent,
            color: self.document.mind_node_color.clone(),
            text_style: self.document.mind_text_style.clone(),
            no_fill: self.document.mind_no_fill,
            border_color: self.document.mind_border_color.clone(),
            border_pattern: self.document.mind_border_pattern,
            ..MindNode::default()
        });
        if self
            .document
            .mind_layout_options
            .requires_rearrangement(self.document.mind_structure)
        {
            let main_node_position = self
                .document
                .mind_nodes
                .iter()
                .find(|node| node.parent.is_none())
                .map(|node| node.pos);
            arrange_mindmap_with_groups(
                &mut self.document.mind_nodes,
                &self.document.mind_groups,
                self.document.mind_layout,
                self.document.mind_structure,
                self.document.mind_layout_options,
            );
            if let (Some(position), Some(main_node)) = (
                main_node_position,
                self.document
                    .mind_nodes
                    .iter()
                    .find(|node| node.parent.is_none()),
            ) {
                let offset = [
                    position[0] - main_node.pos[0],
                    position[1] - main_node.pos[1],
                ];
                for node in &mut self.document.mind_nodes {
                    node.pos[0] += offset[0];
                    node.pos[1] += offset[1];
                }
            }
        }
        arrange_summary_branches(
            &mut self.document.mind_nodes, &self.document.mind_groups,
            self.document.mind_layout, self.document.mind_layout_options,
        );
        self.changed();
    }

    fn add_group(&mut self, kind: MindMapGroupKind) {
        if self.selected_nodes.is_empty() {
            return;
        }
        let mut number = self.document.mind_groups.len();
        while self
            .document
            .mind_groups
            .iter()
            .any(|group| group.id == format!("group-{number}"))
        {
            number += 1;
        }
        let id = format!("group-{number}");
        self.document.mind_groups.push(MindMapGroup {
            id: id.clone(),
            node_ids: self.selected_nodes.iter().cloned().collect(),
            text: if kind == MindMapGroupKind::Boundary {
                ""
            } else {
                "总结"
            }
            .into(),
            kind,
            pattern: MindMapLinePattern::Dashed,
        });
        self.view.mindmap.selected_group = Some(id.clone());
        self.view.mindmap.selected_relation = None;
        self.view.mindmap.relation_from = None;
        self.view.mindmap.editing_node = None;
        self.view.mindmap.editing_annotation = (kind == MindMapGroupKind::Summary).then_some(id);
        self.view.mindmap.focus_editor = kind == MindMapGroupKind::Summary;
        self.changed();
    }

    fn add_relation(&mut self, from: String, to: String) {
        let mut number = self.document.mind_relations.len();
        while self
            .document
            .mind_relations
            .iter()
            .any(|relation| relation.id == format!("relation-{number}"))
        {
            number += 1;
        }
        let id = format!("relation-{number}");
        self.document.mind_relations.push(MindMapRelation {
            id: id.clone(),
            from,
            to,
            text: "关联关系".into(),
            pattern: MindMapLinePattern::Dashed,
            ..MindMapRelation::default()
        });
        self.view.mindmap.selected_relation = Some(id.clone());
        self.view.mindmap.selected_group = None;
        self.view.mindmap.relation_from = None;
        self.view.mindmap.editing_node = None;
        self.view.mindmap.editing_annotation = Some(id);
        self.view.mindmap.focus_editor = true;
        self.changed();
    }

    fn remove_group(&mut self) {
        if let Some(id) = self.view.mindmap.selected_group.take() {
            self.view.mindmap.stop_editing();
            self.document.mind_groups.retain(|group| group.id != id);
            self.changed();
        }
    }

    fn remove_relation(&mut self) {
        if let Some(id) = self.view.mindmap.selected_relation.take() {
            self.view.mindmap.stop_editing();
            self.document
                .mind_relations
                .retain(|relation| relation.id != id);
            self.changed();
        }
    }

    fn remove_node(&mut self) {
        if let Some(id) = self.selected_node.take() {
            self.view.mindmap.relation_from = None;
            self.view.mindmap.editing_node = None;
            self.view.mindmap.focus_editor = false;
            let mut removed: Vec<_> = self.selected_nodes.iter().cloned().collect();
            if !removed.contains(&id) {
                removed.push(id);
            }
            loop {
                let children: Vec<String> = self
                    .document
                    .mind_nodes
                    .iter()
                    .filter(|node| {
                        !removed.contains(&node.id)
                            && node
                                .parent
                                .as_ref()
                                .is_some_and(|parent| removed.contains(parent))
                    })
                    .map(|node| node.id.clone())
                    .collect();
                if children.is_empty() {
                    break;
                }
                removed.extend(children);
            }
            self.document
                .mind_nodes
                .retain(|node| !removed.contains(&node.id));
            for group in &mut self.document.mind_groups {
                group.node_ids.retain(|id| !removed.contains(id));
            }
            self.document
                .mind_groups
                .retain(|group| !group.node_ids.is_empty());
            self.document.mind_relations.retain(|relation| {
                !removed.contains(&relation.from) && !removed.contains(&relation.to)
            });
            if self
                .document
                .mind_layout_options
                .requires_rearrangement(self.document.mind_structure)
            {
                arrange_mindmap_with_groups(
                    &mut self.document.mind_nodes,
                    &self.document.mind_groups,
                    self.document.mind_layout,
                    self.document.mind_structure,
                    self.document.mind_layout_options,
                );
            }
            self.selected_nodes.clear();
            self.view.mindmap.selected_group = None;
            self.view.mindmap.selected_relation = None;
            self.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Key, Offscreen};
    use giorgio_workbench::mindmap_render::{map_text_color, parse_map_color};

    struct Session {
        app: App,
        context: Context,
        target: Offscreen,
    }

    impl Session {
        fn new() -> Self {
            let mut app = crate::tests::app();
            app.document = new_document("导图", DocumentKind::MindMap);
            let mut session = Self {
                app,
                context: Context::new(cpui::Theme {
                    motion: 0.0,
                    ..theme(false)
                }),
                target: Offscreen::new(1260.0, 820.0, 1.0).unwrap(),
            };
            session.frame();
            session.frame();
            session.double_click(session.center());
            session
        }

        fn with_style_panel() -> Self {
            let mut session = Self::new();
            if !session.context.accessibility().nodes.iter().any(|(_, node)| {
                node.label() == Some("导图样式面板")
            }) {
                session.click_label("样式");
                session.frame();
                session.double_click(session.center());
            }
            session
        }

        fn frame(&mut self) {
            self.context.frame(&mut self.target, &mut self.app);
        }

        fn key(&mut self, key: Key) {
            self.context.input.keys.push(key);
            self.frame();
        }

        fn center(&self) -> (f32, f32) {
            let bounds = self
                .context
                .accessibility()
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some("导图画布"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            (
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            )
        }

        fn click(&mut self, point: (f32, f32)) {
            self.context.input.pointer = Some(point);
            self.context.input.pressed = true;
            self.context.input.down = true;
            self.frame();
            self.context.input.released = true;
            self.context.input.down = false;
            self.frame();
        }

        fn double_click(&mut self, point: (f32, f32)) {
            let time = Instant::now();
            self.context.input.time = Some(time);
            self.click(point);
            self.context.input.time = Some(time + Duration::from_millis(100));
            self.click(point);
            self.frame();
        }

        fn command_click(&mut self, point: (f32, f32)) {
            self.context.input.command = true;
            self.click(point);
            self.context.input.command = false;
            self.frame();
        }

        fn click_label(&mut self, label: &str) {
            for _ in 0..6 {
                let nodes = self.context.accessibility().nodes;
                let bounds = nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .unwrap_or_else(|| panic!("missing control: {label}"))
                    .1
                    .bounds()
                    .unwrap();
                let Some(panel) = nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some("导图样式面板"))
                    .and_then(|(_, node)| node.bounds())
                else {
                    break;
                };
                let bottom = f64::from(self.target.snapshot().height) - 32.0;
                if bounds.x0 < panel.x0
                    || (bounds.y0 >= panel.y1 + 8.0 && bounds.y1 <= bottom)
                    || bounds.y0 <= panel.y0
                {
                    break;
                }
                self.context.input.pointer =
                    Some(((panel.x0 + 30.0) as f32, (bottom - 80.0) as f32));
                self.context.input.scroll = if bounds.y1 > bottom { 180.0 } else { -180.0 };
                self.frame();
                self.frame();
            }
            let bounds = self
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing control: {label}"))
                .1
                .bounds()
                .unwrap();
            self.click((
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            ));
        }

        fn delete_from_context_menu(&mut self, point: (f32, f32)) {
            self.context.input.pointer = Some(point);
            self.context.input.secondary = true;
            self.frame();
            self.frame();
            let bounds = self
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("删除") && node.bounds().is_some())
                .unwrap()
                .1
                .bounds()
                .unwrap();
            self.click((
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            ));
            self.frame();
        }
    }

    #[test]
    fn delete_keys_remove_the_clicked_node_and_its_descendants() {
        for key in [Key::Delete, Key::Backspace] {
            let mut session = Session::new();
            session.key(Key::Tab);
            session.key(Key::Tab);
            session.click(session.center());
            session.key(key);
            assert_eq!(
                (
                    session.app.document.mind_nodes.len(),
                    session.app.selected_node.as_deref(),
                    session.app.view.mindmap.editing_node.as_deref(),
                    session.app.dirty,
                ),
                (0, None, None, true),
                "{key:?}"
            );
        }
    }

    #[test]
    fn delete_keys_still_edit_node_text_after_typing() {
        let mut session = Session::new();
        session.context.input.push_key(Key::SelectAll);
        session.context.input.text = "abc".into();
        session.frame();
        session.key(Key::End);
        session.key(Key::Backspace);
        session.key(Key::Home);
        session.key(Key::Delete);
        assert_eq!(
            session
                .app
                .document
                .mind_nodes
                .iter()
                .map(|node| node.text.as_str())
                .collect::<Vec<_>>(),
            vec!["b"]
        );
    }

    #[test]
    fn node_context_menu_deletes_the_right_clicked_node() {
        let mut session = Session::new();
        session.key(Key::Tab);
        session.key(Key::Enter);
        let center = session.center();
        let pos = session.app.document.mind_nodes[1].pos;
        session.click(center);
        session.delete_from_context_menu((center.0 + pos[0], center.1 + pos[1]));
        assert_eq!(
            session
                .app
                .document
                .mind_nodes
                .iter()
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>(),
            vec!["root", "node-2"]
        );
    }

    #[test]
    fn node_context_menu_deletes_from_the_inline_editor() {
        let mut session = Session::new();
        session.delete_from_context_menu(session.center());
        assert!(session.app.document.mind_nodes.is_empty());
    }

    #[test]
    fn right_clicking_empty_space_has_no_node_delete_menu() {
        let mut session = Session::new();
        let center = session.center();
        session.context.input.pointer = Some((center.0 - 200.0, center.1 + 100.0));
        session.context.input.secondary = true;
        session.frame();
        session.frame();
        assert!(!session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("删除")
                && node.role() == cpui::accesskit::Role::MenuItem));
    }

    #[test]
    fn double_clicking_a_node_opens_its_inline_editor() {
        let session = Session::new();
        assert_eq!(
            session.app.view.mindmap.editing_node.as_deref(),
            Some("root")
        );
    }

    #[test]
    fn clicking_below_a_node_clears_its_inline_editor() {
        for zoom in [0.5, 1.0, 1.5] {
            let mut session = Session::new();
            session.app.zoom = zoom;
            session.frame();
            session.frame();
            let center = session.center();
            session.click((center.0, center.1 + 25.0 * zoom));
            assert_eq!(session.app.view.mindmap.editing_node, None);
        }
    }

    #[test]
    fn layout_modes_rearrange_existing_nodes_in_the_selected_direction() {
        let nodes = || {
            vec![
                MindNode {
                    id: "root".into(),
                    ..MindNode::default()
                },
                MindNode {
                    id: "first".into(),
                    parent: Some("root".into()),
                    ..MindNode::default()
                },
                MindNode {
                    id: "second".into(),
                    parent: Some("root".into()),
                    ..MindNode::default()
                },
                MindNode {
                    id: "leaf".into(),
                    parent: Some("first".into()),
                    ..MindNode::default()
                },
            ]
        };
        let mut right = nodes();
        arrange_mindmap(&mut right, MindMapLayout::Right);
        assert!(right[1].pos[0] > right[0].pos[0]);

        let mut down = nodes();
        arrange_mindmap(&mut down, MindMapLayout::Down);
        assert!(down[1].pos[1] > down[0].pos[1]);
        assert_ne!(down[1].pos[0], down[2].pos[0]);

        let mut left = nodes();
        arrange_mindmap(&mut left, MindMapLayout::Left);
        assert!(left[1].pos[0] < left[0].pos[0]);
        assert_eq!(left[3].parent.as_deref(), Some("first"));
    }

    #[test]
    fn style_panel_is_closed_when_opening_a_map() {
        let session = Session::new();
        assert!(!session.context.accessibility().nodes.iter().any(|(_, node)| {
            node.label() == Some("导图样式面板")
        }));
    }

    #[test]
    fn canvas_node_styles_apply_to_the_whole_map() {
        for selected in [false, true] {
            let mut session = Session::with_style_panel();
            session.app.add_node(Some("root".into()));
            session.app.view.mindmap.stop_editing();
            if !selected {
                session.app.selected_node = None;
                session.app.selected_nodes.clear();
            }
            session.frame();
            session.click_label("画布");
            session.click_label("加粗");
            assert!(session.app.document.mind_nodes.iter().all(|node| node.text_style.bold));
            session.click_label("节点形状");
            session.click_label("胶囊");
            session.click_label("节点颜色");
            session.click_label("#ff9f69");
            session.app.document = serde_json::from_str(
                &serde_json::to_string(&session.app.document).unwrap(),
            ).unwrap();
            session.app.add_node(None);
            assert!(session.app.document.mind_nodes.iter().all(|node| {
                node.text_style.bold
                    && node.color.as_deref() == Some("#ff9f69")
                    && node.shape.unwrap_or(session.app.document.mind_style) == MindMapStyle::Capsule
            }));
            assert!(!session.context.accessibility().nodes.iter().any(|(_, node)| {
                node.label() == Some("选择节点")
            }));
        }
    }

    #[test]
    fn node_styles_apply_only_to_the_selected_node() {
        let mut session = Session::with_style_panel();
        session.app.add_node(Some("root".into()));
        session.app.view.mindmap.stop_editing();
        session.app.document.mind_nodes[1].text_style.italic = true;
        let mut expected = session.app.document.clone();
        expected.mind_nodes[1].text_style.bold = true;
        expected.mind_nodes[1].text_style.text_color = Some("#ff9f69".into());
        expected.mind_nodes[1].shape = Some(MindMapStyle::Capsule);
        expected.mind_nodes[1].color = Some("#ff9f69".into());
        expected.mind_nodes[1].border_color = Some("#ff9f69".into());
        expected.mind_nodes[1].no_fill = true;
        session.app.view.mindmap.canvas_tab = false;
        session.frame();
        session.click_label("加粗");
        session.click_label("节点形状");
        session.click_label("胶囊");
        for label in ["节点颜色", "边框颜色", "文字颜色"] {
            session.click_label(label);
            session.click_label("#ff9f69");
        }
        session.click_label("节点填充");
        session.click_label("无");
        assert_eq!(
            serde_json::from_str::<Document>(
                &serde_json::to_string(&session.app.document).unwrap(),
            )
            .unwrap(),
            expected,
        );
    }

    #[test]
    fn node_style_controls_follow_the_selected_node_and_tab() {
        let mut session = Session::with_style_panel();
        session.app.add_node(Some("root".into()));
        session.app.view.mindmap.stop_editing();
        session.app.document.mind_text_style.font_size = 14.0;
        session.app.document.mind_nodes[0].text_style.font_size = 18.0;
        session.app.document.mind_nodes[1].text_style.font_size = 22.0;
        let document = session.app.document.clone();
        let mut values = Vec::new();
        for (canvas_tab, node) in [(false, 0), (false, 1), (true, 1), (false, 1), (false, 0)] {
            let id = session.app.document.mind_nodes[node].id.clone();
            session.app.selected_node = Some(id.clone());
            session.app.selected_nodes = [id].into_iter().collect();
            session.app.view.mindmap.canvas_tab = canvas_tab;
            session.frame();
            session.frame();
            values.push(
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some("节点字号"))
                    .unwrap()
                    .1
                    .numeric_value(),
            );
        }
        assert_eq!(
            (values, session.app.document),
            (
                vec![Some(18.0), Some(22.0), Some(14.0), Some(22.0), Some(18.0)],
                document,
            ),
        );
    }

    #[test]
    fn node_style_undo_and_redo_preserve_canvas_styles() {
        let mut session = Session::with_style_panel();
        session.app.document.mind_palette = MindMapPalette::Blue;
        session.app.document.mind_style = MindMapStyle::Capsule;
        session.app.document.mind_text_style.font_size = 18.0;
        session.app.add_node(Some("root".into()));
        session.app.view.mindmap.stop_editing();
        let before = session.app.document.clone();
        let mut expected = before.clone();
        expected.mind_nodes[1].text_style.bold = true;
        session.app.view.mindmap.canvas_tab = false;
        session.frame();
        session.click_label("加粗");
        let edited = session.app.document.clone();
        session.click_label("撤销");
        let undone = session.app.document.clone();
        session.click_label("重做");
        assert_eq!(
            (edited, undone, session.app.document),
            (expected.clone(), before, expected),
        );
    }

    #[test]
    fn node_style_tab_requires_a_single_selected_node() {
        for multiple in [false, true] {
            let mut session = Session::with_style_panel();
            session.app.add_node(Some("root".into()));
            session.app.view.mindmap.stop_editing();
            if multiple {
                session.app.selected_nodes.insert("root".into());
            } else {
                session.app.selected_node = None;
                session.app.selected_nodes.clear();
            }
            let document = session.app.document.clone();
            session.app.view.mindmap.canvas_tab = false;
            session.frame();
            let nodes = session.context.accessibility().nodes;
            let tab = &nodes
                .iter()
                .find(|(_, node)| {
                    node.label() == Some("样式")
                        && node.role() == cpui::accesskit::Role::Tab
                })
                .unwrap()
                .1;
            let disabled = tab.is_disabled();
            let bounds = tab.bounds().unwrap();
            session.click((
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            ));
            assert_eq!(
                (
                    disabled,
                    session.app.view.mindmap.canvas_tab,
                    &session.app.document,
                ),
                (true, true, &document),
            );
        }
    }

    #[test]
    fn resetting_node_styles_preserves_other_nodes_and_canvas_styles() {
        let mut session = Session::with_style_panel();
        session.app.document.mind_style = MindMapStyle::Capsule;
        session.app.document.mind_palette = MindMapPalette::Blue;
        session.app.document.mind_node_color = Some("#123456".into());
        session.app.document.mind_no_fill = true;
        session.app.document.mind_border_color = Some("#654321".into());
        session.app.document.mind_text_style.bold = true;
        session.app.add_node(Some("root".into()));
        session.app.view.mindmap.stop_editing();
        let mut expected = session.app.document.clone();
        session.app.document.mind_nodes[1].shape = Some(MindMapStyle::Ellipse);
        session.app.document.mind_nodes[1].color = Some("#ff9f69".into());
        session.app.document.mind_nodes[1].no_fill = false;
        session.app.document.mind_nodes[1].border_color = None;
        session.app.document.mind_nodes[1].text_style = MindNodeTextStyle::default();
        expected.mind_nodes[1].layout_offset = Some([20.0, 10.0]);
        session.app.document.mind_nodes[1].layout_offset = Some([20.0, 10.0]);
        session.app.view.mindmap.canvas_tab = false;
        session.frame();
        session.click_label("重设样式");
        assert_eq!(session.app.document, expected);
    }

    #[test]
    fn style_panel_sits_beside_the_canvas_without_blocking_it() {
        let session = Session::with_style_panel();
        let nodes = session.context.accessibility().nodes;
        let canvas = nodes
            .iter()
            .find(|(_, node)| node.label() == Some("导图画布"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let panel = nodes
            .iter()
            .find(|(_, node)| node.label() == Some("导图样式面板"))
            .expect("style panel should be visible after opening it")
            .1
            .bounds()
            .unwrap();
        assert!(
            panel.x0 > canvas.x1
                && panel.y0 >= canvas.y0
                && panel.y0 < canvas.y0 + 40.0
                && !nodes
                    .iter()
                    .any(|(_, node)| node.role() == cpui::accesskit::Role::Dialog)
        );
    }

    #[test]
    fn style_panel_can_be_hidden_and_reopened_without_changing_the_document() {
        let mut session = Session::with_style_panel();
        let document = session.app.document.clone();
        let dirty = session.app.dirty;
        session.click_label("样式");
        session.frame();
        let hidden = !session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("导图样式面板"));
        session.click_label("样式");
        session.frame();
        assert_eq!(
            (
                hidden,
                &session.app.document,
                session.app.dirty,
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("导图样式面板"))
            ),
            (true, &document, dirty, true)
        );
    }

    #[test]
    fn style_panel_keeps_delete_keys_away_from_selected_nodes() {
        for key in [Key::Delete, Key::Backspace] {
            let mut session = Session::with_style_panel();
            let document = serde_json::to_value(&session.app.document).unwrap();
            let dirty = session.app.dirty;
            session.app.view.mindmap.stop_editing();
            session.frame();
            session.click_label("节点形状");
            session.key(key);
            assert_eq!(
                (
                    serde_json::to_value(&session.app.document).unwrap(),
                    session.app.selected_node.as_deref(),
                    session.app.dirty,
                ),
                (document, Some("root"), dirty),
                "{key:?}",
            );
        }
    }

    #[test]
    fn style_panel_keeps_node_creation_shortcuts_away_from_the_canvas() {
        for key in [Key::Enter, Key::Tab] {
            let mut session = Session::with_style_panel();
            let document = serde_json::to_value(&session.app.document).unwrap();
            let dirty = session.app.dirty;
            session.app.view.mindmap.stop_editing();
            session.frame();
            session.click_label("节点形状");
            session.key(key);
            assert_eq!(
                (
                    serde_json::to_value(&session.app.document).unwrap(),
                    session.app.selected_node.as_deref(),
                    session.app.dirty,
                ),
                (document, Some("root"), dirty),
                "{key:?}",
            );
        }
    }

    #[test]
    fn palette_and_structure_presets_are_available() {
        let mut session = Session::with_style_panel();
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        for (control, preset) in [("配色方案", "晨曦"), ("风格方案", "鱼骨图 · 箭头")] {
            session.click_label(control);
            session.frame();
            if let Ok(directory) = std::env::var("WORKBENCH_PREVIEW_DIR") {
                fs::create_dir_all(&directory).unwrap();
                let snapshot = session.target.snapshot();
                image::save_buffer(
                    Path::new(&directory).join(format!("{control}.png")),
                    &snapshot
                        .pixels
                        .iter()
                        .flat_map(|pixel| {
                            [
                                (pixel >> 16) as u8,
                                (pixel >> 8) as u8,
                                *pixel as u8,
                                (pixel >> 24) as u8,
                            ]
                        })
                        .collect::<Vec<_>>(),
                    snapshot.width,
                    snapshot.height,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            if control == "风格方案" {
                session.click_label("逻辑图");
                session.click_label("鱼骨图");
                assert_eq!(session.app.document.mind_structure, MindMapStructure::Logic);
            }
            session.click_label(preset);
            session.frame();
        }
        let document = serde_json::to_value(&session.app.document).unwrap();
        assert_eq!(
            (
                document["mind_palette"].as_str(),
                document["mind_style"].as_str(),
                document["mind_structure"].as_str(),
                session.app.document.mind_line_end,
                session.app.dirty,
            ),
            (Some("dawn"), Some("rounded"), Some("fishbone"), MindMapLineEnd::Arrow, true),
        );
    }

    #[test]
    fn preset_controls_fit_beside_the_canvas_in_a_narrow_window() {
        let mut session = Session::with_style_panel();
        session.target = Offscreen::new(920.0, 820.0, 1.0).unwrap();
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.frame();
        for canvas_tab in [false, true] {
            session.app.view.mindmap.canvas_tab = canvas_tab;
            session.frame();
            session.frame();
            let nodes = session.context.accessibility().nodes;
            let canvas = nodes
                .iter()
                .find(|(_, node)| node.label() == Some("导图画布"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let panel = nodes
                .iter()
                .find(|(_, node)| node.label() == Some("导图样式面板"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            assert!(canvas.x1 < panel.x0 && canvas.x1 - canvas.x0 > 200.0);
            for label in if canvas_tab {
                &["配色方案", "风格方案"][..]
            } else {
                &["节点形状", "节点填充", "节点字号"][..]
            } {
                let bounds = session
                    .context
                    .accessibility()
                    .nodes
                    .into_iter()
                    .find(|(_, node)| node.label() == Some(*label))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    bounds.x0 > canvas.x1
                        && bounds.x1 <= 920.0
                        && bounds.y0 >= panel.y0
                        && bounds.y1 <= 820.0,
                    "{label}: {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn map_presets_preserve_custom_colors_shapes_and_line_style() {
        let mut session = Session::with_style_panel();
        session.app.document.mind_style = MindMapStyle::Square;
        session.app.document.mind_nodes[0].shape = Some(MindMapStyle::Capsule);
        session.app.document.mind_nodes[0].color = Some("#123456".into());
        session.app.document.mind_line_style = MindMapLineStyle::Arc;
        session.app.document.mind_line_color = Some("#654321".into());
        let nodes = session.app.document.mind_nodes.clone();
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        session.click_label("配色方案");
        session.click_label("经典");
        session.click_label("商务蓝");
        session.click_label("风格方案");
        session.click_label("思维导图");
        session.click_label("思维导图 · 弧线");
        assert_eq!(
            (
                session.app.document.mind_structure,
                session.app.document.mind_palette,
                session.app.document.mind_style,
                session.app.document.mind_line_style,
                session.app.document.mind_line_color.as_deref(),
                &session.app.document.mind_nodes,
            ),
            (
                MindMapStructure::MindMap,
                MindMapPalette::Blue,
                MindMapStyle::Square,
                MindMapLineStyle::Arc,
                Some("#654321"),
                &nodes
            ),
        );
    }

    #[test]
    fn reselecting_a_structure_restores_its_layout_and_disables_other_directions() {
        let mut session = Session::with_style_panel();
        session.key(Key::Tab);
        session.key(Key::Enter);
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        session.click_label("风格方案");
        session.click_label("逻辑图");
        session.click_label("组织结构图");
        session.click_label("组织结构图 · 经典");
        let arranged: Vec<_> = session
            .app
            .document
            .mind_nodes
            .iter()
            .map(|node| node.pos)
            .collect();
        session.app.document.mind_nodes[1].pos = [800.0, -300.0];
        session.click_label("风格方案");
        session.click_label("组织结构图 · 经典");
        session.click_label("排版方向");
        let disabled = session
            .context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("向右"))
            .unwrap()
            .1
            .is_disabled();
        assert_eq!(
            (
                session.app.document.mind_layout,
                session
                    .app
                    .document
                    .mind_nodes
                    .iter()
                    .map(|node| node.pos)
                    .collect::<Vec<_>>(),
                disabled
            ),
            (MindMapLayout::Down, arranged, true),
        );
    }

    #[test]
    fn structure_presets_rearrange_nodes_without_changing_their_content() {
        let mut session = Session::with_style_panel();
        session.key(Key::Tab);
        session.key(Key::Enter);
        let original: Vec<_> = session
            .app
            .document
            .mind_nodes
            .iter()
            .map(|node| {
                (
                    node.id.clone(),
                    node.text.clone(),
                    node.parent.clone(),
                    node.color.clone(),
                )
            })
            .collect();
        for structure in MindMapStructure::ALL {
            let presets = MapPreset::current(&session.app.document).variants(structure);
            assert!(presets.len() >= 6);
            for (index, &(name, preset)) in presets.iter().enumerate() {
                assert!(presets[..index].iter().all(|(_, other)| *other != preset));
                preset.apply(&mut session.app.document);
                assert_eq!(MapPreset::current(&session.app.document), preset, "{name}");
                assert!(structure.supports_layout(preset.layout));
            }
            let current: Vec<_> = session
                .app
                .document
                .mind_nodes
                .iter()
                .map(|node| {
                    (
                        node.id.clone(),
                        node.text.clone(),
                        node.parent.clone(),
                        node.color.clone(),
                    )
                })
                .collect();
            assert_eq!(
                (current, session.app.document.mind_structure),
                (original.clone(), structure)
            );
        }
    }

    #[test]
    fn layout_and_line_styles_are_available_from_the_canvas_tab() {
        let mut session = Session::with_style_panel();
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        for label in ["排版方向", "连线样式", "连线颜色", "节点颜色"] {
            assert!(session
                .context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label)));
        }
        session.click_label("排版方向");
        assert!(session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("向下")));
        session.click_label("向右");
        session.click_label("连线样式");
        assert!(session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("柔和曲线")));
        session.click_label("连线颜色");
        assert!(session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("连线颜色")));
    }

    #[test]
    fn zoom_controls_stay_in_the_bottom_right_and_reset_the_view() {
        let mut session = Session::new();
        let control_bounds = |session: &Session, label| {
            session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap()
                .1
                .bounds()
                .unwrap()
        };
        let initial = control_bounds(&session, "缩小");
        let canvas = control_bounds(&session, "导图画布");
        assert!(
            initial.x0 > (canvas.x0 + canvas.x1) / 2.0
                && initial.y0 > (canvas.y0 + canvas.y1) / 2.0
                && initial.x1 <= canvas.x1
                && initial.y1 <= canvas.y1
        );
        for zoom in [0.2, 0.83, 4.0] {
            session.app.zoom = zoom;
            session.app.pan = [40.0, -30.0];
            session.frame();
            session.frame();
            assert_eq!(control_bounds(&session, "缩小"), initial);
        }
        session.app.zoom = 1.5;
        session.app.pan = [40.0, -30.0];
        session.frame();
        session.frame();
        assert_eq!(control_bounds(&session, "缩小"), initial);
        let selected_node = session.app.selected_node.clone();
        let zoom_in = control_bounds(&session, "放大");
        session.click((
            ((zoom_in.x0 + zoom_in.x1) / 2.0) as f32,
            ((zoom_in.y0 + zoom_in.y1) / 2.0) as f32,
        ));
        assert!(session.app.zoom > 1.5, "zoom remains {}", session.app.zoom);
        assert_eq!(session.app.pan, [40.0, -30.0]);
        assert_eq!(session.app.selected_node, selected_node);
        session.click_label("复位");
        assert_eq!((session.app.zoom, session.app.pan), (1.0, [0.0, 0.0]));
    }

    #[test]
    fn choosing_a_layout_repositions_existing_nodes_and_marks_the_document_dirty() {
        let mut session = Session::with_style_panel();
        session.key(Key::Tab);
        let before = session.app.document.mind_nodes[1].pos;
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        session.click_label("排版方向");
        session.click_label("向下");
        assert_eq!(session.app.document.mind_layout, MindMapLayout::Down);
        assert!(
            session.app.document.mind_nodes[1].pos[1] > session.app.document.mind_nodes[0].pos[1]
        );
        assert_ne!(session.app.document.mind_nodes[1].pos, before);
        assert!(session.app.dirty);
    }

    #[test]
    fn line_styles_can_be_selected_directly_from_the_popover() {
        let mut session = Session::with_style_panel();
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        for (label, style) in [
            ("直线", MindMapLineStyle::Straight),
            ("直角", MindMapLineStyle::RightAngle),
            ("柔和曲线", MindMapLineStyle::Curve),
        ] {
            session.app.dirty = false;
            session.click_label("连线样式");
            session.click_label(label);
            session.frame();
            assert_eq!(
                (
                    session.app.document.mind_line_style,
                    session.app.dirty,
                    session
                        .context
                        .accessibility()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("柔和曲线")),
                ),
                (style, true, false),
            );
        }
    }

    #[test]
    fn annotation_buttons_apply_to_a_single_selected_node() {
        for (label, kind, text) in [
            ("外框", MindMapGroupKind::Boundary, ""),
            ("总结", MindMapGroupKind::Summary, "总结"),
        ] {
            let mut session = Session::new();
            session.click_label(label);
            assert_eq!(
                (
                    session.app.document.mind_groups.as_slice(),
                    session.app.view.mindmap.editing_node.as_deref(),
                    session.app.dirty,
                ),
                (
                    [MindMapGroup {
                        id: "group-0".into(),
                        node_ids: vec!["root".into()],
                        text: text.into(),
                        kind,
                        pattern: MindMapLinePattern::Dashed,
                    }]
                    .as_slice(),
                    None,
                    true,
                ),
            );
        }
    }

    #[test]
    fn deleting_a_node_keeps_annotations_on_remaining_nodes() {
        for label in ["外框", "总结"] {
            let mut session = Session::new();
            session.key(Key::Tab);
            let center = session.center();
            let pos = session.app.document.mind_nodes[1].pos;
            session.click(center);
            session.click_label(label);
            let group = session.app.document.mind_groups[0].clone();
            session.click((center.0 + pos[0], center.1 + pos[1]));
            session.click_label("删除");
            assert_eq!(session.app.document.mind_groups, vec![group]);
            session.click(center);
            session.click_label("删除");
            assert!(session.app.document.mind_groups.is_empty());
        }
    }

    #[test]
    fn multiple_nodes_can_be_grouped_and_the_annotation_pattern_changed() {
        let mut session = Session::with_style_panel();
        session.key(Key::Tab);
        let center = session.center();
        session.command_click(center);
        assert_eq!(session.app.selected_nodes.len(), 2);
        session.click_label("外框");
        assert_eq!(session.app.document.mind_groups[0].node_ids.len(), 2);
        assert_eq!(
            session.app.document.mind_groups[0].kind,
            MindMapGroupKind::Boundary
        );
        assert_eq!(
            session.app.document.mind_groups[0].pattern,
            MindMapLinePattern::Dashed
        );
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        session.click_label("线条");
        session.click_label("点虚线");
        assert_eq!(
            session.app.document.mind_groups[0].pattern,
            MindMapLinePattern::Dotted
        );
        session.click_label("样式");
        session.click_label("总结");
        assert_eq!(
            session.app.document.mind_groups[1].kind,
            MindMapGroupKind::Summary
        );
        assert!(session.app.dirty);
    }

    #[test]
    fn parent_connections_support_solid_dotted_and_dashed_patterns() {
        let mut session = Session::with_style_panel();
        session.app.view.mindmap.stop_editing();
        session.frame();
        session.click_label("画布");
        for (label, pattern) in [
            ("实线", MindMapLinePattern::Solid),
            ("点虚线", MindMapLinePattern::Dotted),
            ("段虚线", MindMapLinePattern::Dashed),
        ] {
            session.click_label("线条");
            session.click_label(label);
            assert_eq!(session.app.document.mind_line_pattern, pattern);
        }
    }

    #[test]
    fn selected_nodes_can_be_connected_with_a_dashed_relation() {
        let mut session = Session::new();
        session.key(Key::Tab);
        let center = session.center();
        session.command_click(center);
        session.click_label("关联");
        let relation = &session.app.document.mind_relations[0];
        assert_ne!(relation.from, relation.to);
        assert_eq!(relation.pattern, MindMapLinePattern::Dashed);
    }

    #[test]
    fn a_relation_can_be_created_by_clicking_its_target_node() {
        let mut session = Session::new();
        session.key(Key::Tab);
        let from = session.app.selected_node.clone().unwrap();
        let positions: Vec<_> = session
            .app
            .document
            .mind_nodes
            .iter()
            .map(|node| node.pos)
            .collect();
        session.app.dirty = false;
        session.click_label("关联");
        session.frame();
        session.click(session.center());
        assert_eq!(
            (
                session.app.document.mind_relations.as_slice(),
                session
                    .app
                    .document
                    .mind_nodes
                    .iter()
                    .map(|node| node.pos)
                    .collect::<Vec<_>>(),
                session.app.view.mindmap.editing_node.as_deref(),
                session.app.dirty,
            ),
            (
                [MindMapRelation {
                    id: "relation-0".into(),
                    from,
                    to: "root".into(),
                    text: "关联关系".into(),
                    pattern: MindMapLinePattern::Dashed,
                    ..MindMapRelation::default()
                }]
                .as_slice(),
                positions,
                None,
                true,
            ),
        );
        session.click(session.center());
        assert_eq!(session.app.document.mind_relations.len(), 1);
    }

    #[test]
    fn releasing_on_the_relation_source_cancels_the_relation() {
        let mut session = Session::new();
        session.key(Key::Tab);
        session.click_label("关联");
        let center = session.center();
        let pos = session.app.document.mind_nodes[1].pos;
        session.click((center.0 + pos[0], center.1 + pos[1]));
        assert!(session.app.document.mind_relations.is_empty());
        session.click(center);
        assert!(session.app.document.mind_relations.is_empty());
    }

    #[test]
    fn a_pending_relation_can_be_cancelled() {
        for cancel in [
            "escape",
            "button",
            "empty",
            "外框",
            "总结",
            "子节点",
            "根节点",
            "删除",
        ] {
            let mut session = Session::new();
            session.key(Key::Tab);
            session.click_label("关联");
            match cancel {
                "escape" => session.key(Key::Escape),
                "button" => session.click_label("关联"),
                "empty" => {
                    let center = session.center();
                    session.click((center.0 - 200.0, center.1 + 100.0));
                }
                label => session.click_label(label),
            }
            session.click(session.center());
            assert!(session.app.document.mind_relations.is_empty(), "{cancel}");
        }
    }

    #[test]
    fn mindmap_color_presets_apply_directly_and_can_be_reset() {
        for label in ["连线颜色", "节点颜色"] {
            let mut session = Session::with_style_panel();
            session.app.view.mindmap.stop_editing();
            session.frame();
            if label == "连线颜色" {
                session.click_label("画布");
            }
            session.click_label(label);
            let presets = session
                .context
                .accessibility()
                .nodes
                .iter()
                .filter(|(_, node)| {
                    node.role() == cpui::accesskit::Role::Button
                        && node
                            .label()
                            .is_some_and(|label| label.starts_with('#') && label.len() == 7)
                })
                .count();
            assert_eq!(presets, if label == "连线颜色" { 6 } else { 45 + 6 });
            session.click_label("#ff9f69");
            session.frame();
            assert_eq!(
                (
                    if label == "连线颜色" {
                        session.app.document.mind_line_color.as_deref()
                    } else {
                        session.app.document.mind_nodes[0].color.as_deref()
                    },
                    session.app.selected_node.as_deref(),
                    session.app.dirty,
                ),
                (Some("#ff9f69"), Some("root"), true),
            );
            session.click_label("恢复");
            assert_eq!(
                if label == "连线颜色" {
                    &session.app.document.mind_line_color
                } else {
                    &session.app.document.mind_nodes[0].color
                },
                &None,
            );
        }
    }

    #[test]
    fn custom_node_colors_choose_a_readable_text_color() {
        assert_eq!(
            map_text_color(parse_map_color(Some("#f0c040"), Color::hex(0))),
            giorgio_workbench::palette::INK
        );
        assert_eq!(
            map_text_color(parse_map_color(Some("#302050"), Color::hex(0xffffff))),
            giorgio_workbench::palette::SURFACE
        );
    }

    #[test]
    fn inline_editors_stay_inside_nodes_after_zooming_and_panning() {
        for child in [false, true] {
            for (zoom, pan) in [
                (0.5, [40.0, -30.0]),
                (1.0, [0.0, 0.0]),
                (1.5, [-120.0, 50.0]),
            ] {
                let mut session = Session::new();
                if child {
                    session.key(Key::Tab);
                }
                session.app.zoom = zoom;
                session.app.pan = pan;
                session.frame();
                session.frame();
                let node = session.app.document.mind_nodes.last().unwrap();
                let canvas = session.center();
                let center = (
                    (canvas.0 + pan[0] + node.pos[0] * zoom) as f64,
                    (canvas.1 + pan[1] + node.pos[1] * zoom) as f64,
                );
                let bounds = session
                    .context
                    .accessibility()
                    .nodes
                    .into_iter()
                    .find(|(_, node)| node.label() == Some("节点文字"))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    bounds.x0 >= center.0 - 85.0 * zoom as f64
                        && bounds.x1 <= center.0 + 85.0 * zoom as f64
                        && bounds.y0 >= center.1 - 20.0 * zoom as f64
                        && bounds.y1 <= center.1 + 20.0 * zoom as f64,
                    "editor {bounds:?} outside node at {center:?}, zoom {zoom}"
                );
            }
        }
    }

    #[test]
    fn double_clicking_a_node_keeps_its_text_in_place() {
        let mut session = Session::new();
        session.key(Key::Tab);
        let canvas = session.center();
        let pos = session.app.document.mind_nodes[1].pos;
        let center = (canvas.0 + pos[0], canvas.1 + pos[1]);
        session.click((canvas.0 - 150.0, canvas.1 + 150.0));
        let text_origin = |target: &Offscreen| {
            let snapshot = target.snapshot();
            snapshot
                .pixels
                .iter()
                .enumerate()
                .filter_map(|(i, pixel)| {
                    let (x, y) = (i as u32 % snapshot.width, i as u32 / snapshot.width);
                    ((x as f32) > center.0 - 80.0
                        && (x as f32) < center.0 + 80.0
                        && (y as f32) > center.1 - 18.0
                        && (y as f32) < center.1 + 18.0
                        && (pixel >> 16) & 0xff < 128
                        && (pixel >> 8) & 0xff < 128
                        && pixel & 0xff < 128)
                        .then_some((x, y))
                })
                .reduce(|(left, top), (x, y)| (left.min(x), top.min(y)))
        };
        let before = text_origin(&session.target).unwrap();
        session.double_click(center);
        let after = text_origin(&session.target).unwrap();
        assert_eq!(after.0, before.0);
        assert!((after.1 as i32 - before.1 as i32).abs() <= 2);
    }

    #[test]
    fn double_clicking_a_node_again_restores_its_text_focus() {
        let mut session = Session::new();
        let center = session.center();
        session.click((center.0 - 150.0, center.1 + 150.0));
        session.double_click(center);
        session.key(Key::Tab);
        assert_eq!(
            session.app.document.mind_nodes[1].parent.as_deref(),
            Some("root")
        );
    }

    #[test]
    fn single_click_enables_node_creation_shortcuts() {
        for (key, parent) in [(Key::Tab, Some("root")), (Key::Enter, None)] {
            let mut session = Session::new();
            let center = session.center();
            session.click((center.0 - 150.0, center.1 + 150.0));
            session.click(center);
            if key == Key::Enter {
                session.key(Key::Enter);
                assert_eq!(session.app.document.mind_nodes.len(), 1);
                session.app.document.mind_layout_options.free_branches = true;
            }
            session.key(key);
            assert_eq!(
                session.app.document.mind_nodes[1].parent.as_deref(),
                parent,
                "{key:?}"
            );
        }
    }

    #[test]
    fn tab_adds_a_child_and_enter_adds_a_sibling() {
        let mut session = Session::new();
        session.context.input.push_key(Key::SelectAll);
        session.context.input.text = "子主题".into();
        session.frame();
        session.key(Key::Tab);
        session.key(Key::Enter);
        assert_eq!(session.app.document.mind_nodes.len(), 2);
        assert!(session.app.view.mindmap.editing_node.is_none());
        assert_eq!(session.app.selected_node.as_deref(), Some("node-1"));
        session.key(Key::Enter);
        assert_eq!(
            session
                .app
                .document
                .mind_nodes
                .iter()
                .map(|node| (node.text.as_str(), node.parent.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                ("子主题", None),
                ("新想法", Some("root")),
                ("新想法", Some("root"))
            ]
        );
    }

    #[test]
    fn new_nodes_open_their_inline_editor() {
        let mut session = Session::new();
        session.key(Key::Tab);
        assert_eq!(
            session.app.view.mindmap.editing_node,
            session.app.selected_node
        );
    }

    #[test]
    fn dragging_a_node_from_its_border_still_moves_it() {
        let mut session = Session::new();
        let center = session.center();
        session.context.input.pointer = Some((center.0, center.1 - 19.0));
        session.context.input.pressed = true;
        session.context.input.down = true;
        session.frame();
        session.context.input.pointer = Some((center.0 + 60.0, center.1 + 21.0));
        session.frame();
        session.context.input.down = false;
        session.context.input.released = true;
        session.frame();
        assert_eq!(session.app.document.mind_nodes[0].pos, [60.0, 40.0]);
    }

    #[test]
    fn straight_line_dragging_snaps_and_can_leave_alignment() {
        let mut session = Session::new();
        for layout in [
            MindMapLayout::Right,
            MindMapLayout::Left,
            MindMapLayout::Down,
        ] {
            for zoom in [0.5, 1.0, 2.0] {
                let cross_axis = usize::from(layout != MindMapLayout::Down);
                let main_axis = 1 - cross_axis;
                let mut pos = [0.0; 2];
                pos[cross_axis] = 30.0 / zoom;
                pos[main_axis] = if layout == MindMapLayout::Left {
                    -180.0
                } else {
                    180.0
                } / zoom;
                session.app.document.mind_nodes = vec![
                    MindNode {
                        id: "root".into(),
                        ..MindNode::default()
                    },
                    MindNode {
                        id: "child".into(),
                        parent: Some("root".into()),
                        pos,
                        ..MindNode::default()
                    },
                ];
                session.app.document.mind_layout = layout;
                session.app.document.mind_line_style = MindMapLineStyle::Straight;
                session.app.zoom = zoom;
                session.app.view.mindmap.stop_editing();
                session.frame();
                let center = session.center();
                let start = [center.0 + pos[0] * zoom, center.1 + pos[1] * zoom];
                session.context.input.pointer = Some((start[0], start[1]));
                session.context.input.pressed = true;
                session.context.input.down = true;
                session.frame();
                for (cross, snapped) in [
                    (13.0, false),
                    (12.0, true),
                    (17.0, true),
                    (18.0, true),
                    (19.0, false),
                    (17.0, false),
                    (12.0, true),
                    (6.0, true),
                    (-18.0, true),
                    (-19.0, false),
                ] {
                    let mut pointer = start;
                    pointer[cross_axis] += cross - 30.0;
                    pointer[main_axis] += 20.0;
                    session.context.input.pointer = Some((pointer[0], pointer[1]));
                    session.frame();
                    let mut expected = pos;
                    expected[cross_axis] = if snapped { 0.0 } else { cross / zoom };
                    expected[main_axis] += 20.0 / zoom;
                    assert_eq!(
                        session.app.document.mind_nodes[1].pos, expected,
                        "{layout:?}, {zoom}, {cross}"
                    );
                }
                session.context.input.down = false;
                session.context.input.released = true;
                session.frame();
            }
        }
    }

    #[test]
    fn straight_line_dragging_snaps_a_root_to_its_child_without_changing_the_selection_spacing() {
        let mut session = Session::new();
        session.app.document.mind_line_style = MindMapLineStyle::Straight;
        session.app.document.mind_nodes = vec![
            MindNode {
                id: "root".into(),
                pos: [0.0, 30.0],
                ..MindNode::default()
            },
            MindNode {
                id: "child".into(),
                parent: Some("root".into()),
                pos: [240.0, 0.0],
                ..MindNode::default()
            },
            MindNode {
                id: "selected".into(),
                pos: [0.0, 100.0],
                ..MindNode::default()
            },
        ];
        session.app.selected_nodes = ["root".into(), "selected".into()].into_iter().collect();
        session.app.view.mindmap.stop_editing();
        session.frame();
        let center = session.center();
        session.context.input.pointer = Some((center.0, center.1 + 30.0));
        session.context.input.pressed = true;
        session.context.input.down = true;
        session.frame();
        session.context.input.pointer = Some((center.0 + 20.0, center.1 + 6.0));
        session.frame();
        session.context.input.down = false;
        session.context.input.released = true;
        session.frame();
        assert_eq!(
            session
                .app
                .document
                .mind_nodes
                .iter()
                .map(|node| node.pos)
                .collect::<Vec<_>>(),
            [[20.0, 0.0], [240.0, 0.0], [20.0, 70.0]],
        );
    }

    #[test]
    fn dragging_snaps_to_stationary_nodes_only() {
        let mut session = Session::new();
        for (style, structure, selected_parent, parent) in [
            (
                MindMapLineStyle::Curve,
                MindMapStructure::Logic,
                false,
                Some("root"),
            ),
            (
                MindMapLineStyle::RightAngle,
                MindMapStructure::Logic,
                false,
                Some("root"),
            ),
            (
                MindMapLineStyle::Straight,
                MindMapStructure::Logic,
                true,
                Some("root"),
            ),
            (
                MindMapLineStyle::Straight,
                MindMapStructure::Logic,
                false,
                None,
            ),
            (
                MindMapLineStyle::Straight,
                MindMapStructure::TreeTable,
                false,
                Some("root"),
            ),
            (
                MindMapLineStyle::Straight,
                MindMapStructure::Matrix,
                false,
                Some("root"),
            ),
        ] {
            session.app.document.mind_line_style = style;
            session.app.document.mind_structure = structure;
            session.app.document.mind_nodes = vec![
                MindNode {
                    id: "root".into(),
                    ..MindNode::default()
                },
                MindNode {
                    id: "child".into(),
                    parent: parent.map(str::to_owned),
                    pos: [180.0, 30.0],
                    ..MindNode::default()
                },
            ];
            session.app.selected_nodes = if selected_parent {
                ["root".into(), "child".into()].into_iter().collect()
            } else {
                Default::default()
            };
            session.app.view.mindmap.stop_editing();
            session.frame();
            let center = session.center();
            session.context.input.pointer = Some((center.0 + 180.0, center.1 + 30.0));
            session.context.input.pressed = true;
            session.context.input.down = true;
            session.frame();
            session.context.input.pointer = Some((center.0 + 200.0, center.1 + 6.0));
            session.frame();
            session.context.input.down = false;
            session.context.input.released = true;
            session.frame();
            assert_eq!(
                session.app.document.mind_nodes[1].pos,
                [200.0, if selected_parent { 6.0 } else { 0.0 }]
            );
        }
    }
}
