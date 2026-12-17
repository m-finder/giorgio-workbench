use crate::*;
use cpui::{Color, CursorIcon, Font, IconName, Painter, Rect, Response, Sizing, Ui};
use giorgio_workbench::mindmap_render::parse_map_color;
use giorgio_workbench::mindmap_theme::MindMapStyle;
use giorgio_workbench::model::{MindNodeTextAlign, MindNodeTextStyle};
use giorgio_workbench::obsidian_canvas::{
    canvas_connection_points, paint_canvas_connection as canvas_connection,
    paint_canvas_edge_connection, paint_canvas_group, paint_canvas_node, paint_canvas_strokes,
    CanvasEdge, CanvasNode, CanvasStyle, ObsidianCanvas,
};

const LINE_SNAP_PX: f32 = 16.0;
const LINE_RELEASE_PX: f32 = 22.0;
const ANCHOR_SNAP_PX: f32 = 24.0;

fn snaps_line(style: MindMapLineStyle) -> bool {
    matches!(style, MindMapLineStyle::Straight | MindMapLineStyle::Curve)
}

fn opposite_side(side: &str) -> (&'static str, usize) {
    match side {
        "left" => ("right", 1),
        "right" => ("left", 1),
        "top" => ("bottom", 0),
        _ => ("top", 0),
    }
}

#[derive(Default)]
pub(crate) struct DrawingState {
    last_pointer: Option<(f32, f32)>,
    drag_node: Option<String>,
    dragged_nodes: Option<NodeDrag>,
    drag_endpoint: Option<Endpoint>,
    editing_node: Option<String>,
    context_item: Option<CanvasItem>,
    pub(crate) selected_edge: Option<String>,
    pub(crate) selected_strokes: BTreeSet<usize>,
    #[cfg(target_os = "macos")]
    pub(crate) pen_hovered: bool,
    drawing: bool,
    panning: bool,
    tool: Option<CanvasMode>,
    connecting: Option<(String, &'static str)>,
    resizing: bool,
    moved_node: bool,
    selection_start: Option<[f32; 2]>,
    pub(crate) fit_canvas: bool,
    pub(crate) style_open: bool,
    pub(crate) canvas_tab: bool,
    pub(crate) style_target: Vec<String>,
    pub(crate) recent_colors: Vec<Color>,
    compact_cards: bool,
}

impl DrawingState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn stop_editing(&mut self) {
        self.end_interaction();
        self.editing_node = None;
        self.context_item = None;
    }

    pub(crate) fn fit_canvas(&mut self) {
        self.stop_editing();
        self.fit_canvas = true;
    }

    fn end_interaction(&mut self) {
        self.last_pointer = None;
        self.drag_node = None;
        self.dragged_nodes = None;
        self.drag_endpoint = None;
        self.connecting = None;
        self.drawing = false;
        self.panning = false;
        self.resizing = false;
        self.moved_node = false;
        self.selection_start = None;
    }
}

#[derive(Default)]
struct NodeDrag {
    positions: BTreeMap<String, [f64; 2]>,
    targets: [Vec<f64>; 2],
    offset: [f64; 2],
    snapped: [Option<f64>; 2],
}

impl NodeDrag {
    fn new(canvas: &ObsidianCanvas, selected: &BTreeSet<String>, style: &CanvasStyle) -> Self {
        let groups: Vec<_> = canvas
            .nodes
            .iter()
            .filter(|node| node.node_type == "group" && selected.contains(&node.id))
            .collect();
        let mut drag = Self::default();
        for node in &canvas.nodes {
            if selected.contains(&node.id)
                || groups.iter().any(|group| {
                    node.x >= group.x
                        && node.y >= group.y
                        && node.x + node.width <= group.x + group.width
                        && node.y + node.height <= group.y + group.height
                })
            {
                drag.positions.insert(node.id.clone(), [node.x, node.y]);
            }
        }
        for edge in &canvas.edges {
            let from_moves = drag.positions.contains_key(&edge.from_node);
            if from_moves == drag.positions.contains_key(&edge.to_node) {
                continue;
            }
            let line = edge.style(style);
            if !snaps_line(line.line_style) || line.line_pattern == MindMapLinePattern::None {
                continue;
            }
            let Some([(from, start), (to, end)]) = canvas_edge_ends(canvas, edge) else {
                continue;
            };
            let (opposite, axis) = opposite_side(start);
            if end != opposite {
                continue;
            }
            let gap = f64::from(to.anchor(end)[axis]) - f64::from(from.anchor(start)[axis]);
            drag.targets[axis].push(if from_moves { gap } else { -gap });
        }
        drag
    }

    fn touches_edge(&self, edge: &CanvasEdge) -> bool {
        self.positions.contains_key(&edge.from_node) || self.positions.contains_key(&edge.to_node)
    }

    fn move_by(&mut self, canvas: &mut ObsidianCanvas, delta: [f32; 2], zoom: f32) -> bool {
        let zoom = f64::from(zoom);
        let mut offset = [0.0; 2];
        for axis in 0..2 {
            self.offset[axis] += f64::from(delta[axis]) / zoom;
            let raw = self.offset[axis];
            let distance = |target: &f64| (target - raw).abs() * zoom;
            self.snapped[axis] = self.snapped[axis]
                .filter(|target| distance(target) <= f64::from(LINE_RELEASE_PX))
                .or_else(|| {
                    self.targets[axis]
                        .iter()
                        .copied()
                        .filter(|target| distance(target) <= f64::from(LINE_SNAP_PX))
                        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                });
            offset[axis] = self.snapped[axis].unwrap_or(raw);
        }
        let mut changed = false;
        for node in &mut canvas.nodes {
            if let Some(&[x, y]) = self.positions.get(&node.id) {
                let position = [x + offset[0], y + offset[1]];
                changed |= [node.x, node.y] != position;
                [node.x, node.y] = position;
            }
        }
        changed
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CanvasMode {
    Select,
    Pen,
    Pan,
    Connect,
}

#[derive(Clone, Copy)]
enum CanvasInsert {
    Text,
    Group,
}

#[derive(Clone)]
enum CanvasItem {
    Node(String),
    Edge(String),
    Stroke(usize),
}

#[derive(Clone, Copy)]
enum Endpoint {
    Start,
    End,
}

impl Endpoint {
    fn hit([start, end]: [[f32; 2]; 2], world: [f32; 2], zoom: f32) -> Option<Self> {
        let distance = |[x, y]: [f32; 2]| (world[0] - x).hypot(world[1] - y);
        let (start, end) = (distance(start), distance(end));
        (start.min(end) <= 10.0 / zoom).then_some(if start < end {
            Self::Start
        } else {
            Self::End
        })
    }

    fn on_stroke(stroke: &[[f32; 2]], world: [f32; 2], zoom: f32) -> Option<Self> {
        let [start, .., end] = stroke else {
            return None;
        };
        Self::hit([*start, *end], world, zoom)
    }

    fn fixed_node(self, edge: &CanvasEdge) -> &str {
        match self {
            Self::Start => &edge.to_node,
            Self::End => &edge.from_node,
        }
    }

    fn reconnect(
        self,
        canvas: &mut ObsidianCanvas,
        id: &str,
        world: [f32; 2],
        zoom: f32,
        style: &CanvasStyle,
    ) -> bool {
        let Some(index) = canvas.edges.iter().position(|edge| edge.id == id) else {
            return false;
        };
        let edge = &canvas.edges[index];
        let fixed = (self.fixed_node(edge), edge.style(style).line_style);
        let Some((target, side)) = canvas_connection_at(canvas, world, zoom, Some(fixed)) else {
            return false;
        };
        let valid = match self {
            Self::Start => canvas.can_add_edge(
                &target.id,
                side,
                &edge.to_node,
                edge.to_side.as_deref().unwrap_or("left"),
            ),
            Self::End => canvas.can_add_edge(
                &edge.from_node,
                edge.from_side.as_deref().unwrap_or("right"),
                &target.id,
                side,
            ),
        };
        if !valid {
            return false;
        }
        let target = target.id.clone();
        let edge = &mut canvas.edges[index];
        let (node, anchor) = match self {
            Self::Start => (&mut edge.from_node, &mut edge.from_side),
            Self::End => (&mut edge.to_node, &mut edge.to_side),
        };
        *node = target;
        *anchor = Some(side.into());
        true
    }
}

impl App {
    fn canvas_mode(&self) -> CanvasMode {
        match self.view.drawing.tool {
            Some(tool) => tool,
            None if self.document.obsidian_canvas.is_some() => CanvasMode::Select,
            None => CanvasMode::Pen,
        }
    }

    fn clear_canvas_selection(&mut self) {
        self.selected_node = None;
        self.selected_nodes.clear();
        self.view.drawing.selected_edge = None;
        self.view.drawing.selected_strokes.clear();
    }

    fn single_selected_stroke(&self) -> Option<usize> {
        let strokes = &self.view.drawing.selected_strokes;
        strokes.first().copied().filter(|_| {
            strokes.len() == 1 && self.selected_nodes.is_empty() && self.selected_node.is_none()
        })
    }

    pub(crate) fn canvas(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let canvas_style = self.document.canvas_style.clone();
        let editing_node = self.view.drawing.editing_node.clone();
        let selected_cards: BTreeSet<_> = self
            .document
            .obsidian_canvas
            .iter()
            .flat_map(|canvas| &canvas.nodes)
            .filter(|node| {
                node.node_type == "text"
                    && (self.selected_nodes.contains(&node.id)
                        || self.selected_node.as_ref() == Some(&node.id))
            })
            .map(|node| node.id.clone())
            .collect();
        let fonts: BTreeMap<_, _> = self
            .document
            .obsidian_canvas
            .iter()
            .flat_map(|canvas| &canvas.nodes)
            .map(|node| {
                let font = node.style(&canvas_style).text_style.font(theme.text_scale);
                let metrics = ui.font_system().metrics(font);
                (node.id.clone(), (font, metrics.ascent + metrics.descent))
            })
            .collect();
        let text_metrics = |node: &CanvasNode, zoom: f32| {
            let (mut font, font_height) = fonts
                .get(&node.id)
                .copied()
                .unwrap_or((Font::ui(13.0 * theme.text_scale), 17.0 * theme.text_scale));
            font.size *= zoom;
            let line_height = (font_height * zoom).ceil();
            (
                font,
                line_height,
                (font.size * 1.5).max(line_height).round(),
            )
        };
        ui.column().fill().gap(12).children(|ui| {
            let mut changed = false;
            let mut insert = None;
            let mut delete_item = None;
            let mut delete_selected = false;
            let mut unify_card_sizes = false;
            crate::ui::module_toolbar(ui, |ui| {
                self.document_actions(ui);
                crate::ui::toolbar_group(ui, |ui| {
                    for (tool, label, icon, shortcut) in [
                        (CanvasMode::Select, "选择", IconName::Navigation, Some('a')),
                        (CanvasMode::Pen, "画笔", IconName::Edit, None),
                        (CanvasMode::Pan, "平移", IconName::Move, Some('m')),
                        (CanvasMode::Connect, "连接", IconName::ArrowUpRight, None),
                    ] {
                        if ui
                            .button(label)
                            .icon(icon)
                            .icon_only()
                            .tooltip(label)
                            .when(self.canvas_mode() == tool, |button| button.outline())
                            .when(self.canvas_mode() != tool, |button| button.ghost())
                            .clicked()
                            || shortcut.is_some_and(|key| ui.shortcut_pressed(Shortcut::new(key)))
                        {
                            self.view.drawing.stop_editing();
                            self.view.drawing.tool = Some(tool);
                            if tool == CanvasMode::Pen {
                                self.clear_canvas_selection();
                            }
                        }
                    }
                });
                crate::ui::toolbar_group(ui, |ui| {
                    let text = ui
                        .button("卡片")
                        .icon(IconName::FileText)
                        .icon_only()
                        .ghost()
                        .tooltip("点击添加文本卡片，或拖入画板")
                        .response();
                    if text.clicked() {
                        insert = Some(CanvasInsert::Text);
                    }
                    ui.drag_source(&text, || CanvasInsert::Text);
                    let group = ui
                        .button("分组")
                        .icon(IconName::Layers)
                        .icon_only()
                        .ghost()
                        .tooltip("点击添加分组，或拖入画板")
                        .response();
                    if group.clicked() {
                        insert = Some(CanvasInsert::Group);
                    }
                    ui.drag_source(&group, || CanvasInsert::Group);
                });
                crate::ui::toolbar_group(ui, |ui| {
                    if ui
                        .button("紧凑卡片")
                        .icon(IconName::Shrink)
                        .icon_only()
                        .tooltip("按文字收紧所有卡片")
                        .ghost()
                        .clicked()
                    {
                        self.view.drawing.editing_node = None;
                        self.view.drawing.compact_cards = true;
                        ui.request_repaint();
                    }
                    if ui
                        .button("统一选中卡片大小")
                        .icon(IconName::Copy)
                        .icon_only()
                        .tooltip("统一选中卡片大小")
                        .ghost()
                        .disabled(selected_cards.len() < 2)
                        .clicked()
                    {
                        self.view.drawing.stop_editing();
                        ui.clear_focus();
                        unify_card_sizes = true;
                    }
                    if ui
                        .button("适应画布")
                        .icon(IconName::Expand)
                        .icon_only()
                        .tooltip("适应画布")
                        .ghost()
                        .clicked()
                    {
                        self.view.drawing.fit_canvas();
                    }
                    if ui
                        .button("删除选中")
                        .icon(IconName::Trash)
                        .icon_only()
                        .tooltip("删除选中")
                        .ghost()
                        .disabled(
                            self.selected_node.is_none()
                                && self.selected_nodes.is_empty()
                                && self.view.drawing.selected_edge.is_none()
                                && self.view.drawing.selected_strokes.is_empty(),
                        )
                        .clicked()
                    {
                        delete_selected = true;
                    }
                });
                self.document_export_actions(ui);
            });
            let mode = self.canvas_mode();
            let input = ui.input();
            let pointer = input.pointer;
            let pressed = input.pressed;
            let middle_pressed = input.middle_pressed;
            let down = input.down;
            let released = input.released;
            let middle_down = input.middle_down;
            let secondary = input.secondary;
            let shift = input.shift;
            let space = input.keys.contains(&cpui::Key::Space);
            #[cfg(target_os = "macos")]
            let space = space || crate::macos::space_down(ui);
            if input.cancel || ui.key_pressed(cpui::Key::Escape) {
                self.view.drawing.end_interaction();
                self.view.drawing.editing_node = None;
            }
            ui.row().fill().gap(12).children(|ui| {
                ui.stack().fill().overflow_hidden().children(|ui| {
                    let mut connection_handle_hovered = false;
                    let mut endpoint_hovered = None;
                    let dragged_insert = ui.drag_payload::<CanvasInsert>().copied();
                    let response =
                        ui.canvas(Sizing::FILL, Sizing::FILL)
                            .rounded(theme.radius_lg)
                            .aria_label("画板区域")
                            .keys(&[cpui::Key::Delete, cpui::Key::Backspace])
                            .paint(|p| {
                                let (w, h) = p.size();
                                if w <= 0.0 || h <= 0.0 {
                                    return;
                                }
                                let response = p.response();
                                let rect = response.rect();
                                if std::mem::take(&mut self.view.drawing.compact_cards) {
                                    if let Some(canvas) = self.document.obsidian_canvas.as_mut() {
                                        for node in canvas
                                            .nodes
                                            .iter_mut()
                                            .filter(|node| node.node_type == "text")
                                        {
                                            let (font, _, line_advance) = text_metrics(node, 1.0);
                                            let [width, height] = canvas_text_card_size(
                                                node.text.as_deref().unwrap_or_default(),
                                                line_advance,
                                                |line| p.measure(font, line),
                                            );
                                            changed |= node.width != width || node.height != height;
                                            node.width = width;
                                            node.height = height;
                                        }
                                    }
                                }
                                let mut empty_canvas = ObsidianCanvas::default();
                                let canvas = self.document.obsidian_canvas.as_ref()
                                    .unwrap_or(&empty_canvas);
                                if self.view.drawing.fit_canvas {
                                    (self.pan, self.zoom) = canvas.initial_view_with_strokes(
                                        w, h, &self.document.strokes,
                                    );
                                    self.view.drawing.fit_canvas = false;
                                }
                                let world = pointer.map(|point| {
                                    world_point(point, rect, self.pan, self.zoom)
                                });
                                let item_at = |point| {
                                    canvas_item_at(
                                        canvas,
                                        &self.document.strokes,
                                        point,
                                        self.zoom,
                                        &canvas_style,
                                    )
                                };
                                if secondary && response.hovered() {
                                    self.view.drawing.end_interaction();
                                    self.view.drawing.context_item = world.and_then(item_at);
                                    if let Some(item) = &self.view.drawing.context_item {
                                        self.selected_nodes.clear();
                                        self.selected_node = None;
                                        self.view.drawing.selected_edge = None;
                                        self.view.drawing.selected_strokes.clear();
                                        match item {
                                            CanvasItem::Node(id) => {
                                                self.selected_node = Some(id.clone());
                                                self.selected_nodes.insert(id.clone());
                                            }
                                            CanvasItem::Edge(id) => {
                                                self.view.drawing.selected_edge = Some(id.clone());
                                                self.view.drawing.editing_node = None;
                                            }
                                            CanvasItem::Stroke(index) => {
                                                self.view.drawing.selected_strokes.insert(*index);
                                                self.view.drawing.editing_node = None;
                                            }
                                        }
                                    }
                                }
                                if response.hovered() && mode == CanvasMode::Select {
                                    endpoint_hovered = world.and_then(|point| {
                                        if let Some(index) = self.single_selected_stroke() {
                                            return Endpoint::on_stroke(
                                                self.document.strokes.get(index)?, point, self.zoom,
                                            );
                                        }
                                        let id = self.view.drawing.selected_edge.as_ref()?;
                                        let edge = canvas.edges.iter().find(|edge| &edge.id == id)?;
                                        if edge.style(&canvas_style).line_pattern
                                            == MindMapLinePattern::None
                                        {
                                            return None;
                                        }
                                        Endpoint::hit(
                                            canvas_edge_ends(canvas, edge)?
                                                .map(|(node, side)| node.anchor(side)),
                                            point,
                                            self.zoom,
                                        )
                                    });
                                }
                                if response.hovered() && (pressed || middle_pressed) {
                                    self.view.drawing.end_interaction();
                                    self.view.drawing.last_pointer = pointer;
                                    self.view.drawing.panning = middle_pressed
                                        || space
                                        || mode == CanvasMode::Pan;
                                    if !self.view.drawing.panning {
                                        self.view.drawing.drag_endpoint = endpoint_hovered;
                                    }
                                    let pick_item = !self.view.drawing.panning
                                        && mode != CanvasMode::Pen
                                        && self.view.drawing.drag_endpoint.is_none();
                                    let item = world
                                        .filter(|_| pick_item && mode == CanvasMode::Select)
                                        .and_then(item_at);
                                    self.view.drawing.connecting = world
                                        .filter(|_| {
                                            pick_item && !matches!(item, Some(CanvasItem::Stroke(_)))
                                        })
                                        .and_then(|point| {
                                            if mode == CanvasMode::Connect {
                                                canvas_connection_at(canvas, point, self.zoom, None)
                                            } else {
                                                canvas_connection_handle_at(canvas, point, self.zoom)
                                            }
                                        })
                                        .map(|(node, side)| (node.id.clone(), side));
                                    if mode == CanvasMode::Pen && !self.view.drawing.panning {
                                        self.clear_canvas_selection();
                                        if let Some(point) = world {
                                            self.view.drawing.drawing = true;
                                            self.document.strokes.push(vec![point]);
                                            changed = true;
                                        }
                                    }
                                    self.view.drawing.drag_node = if pick_item
                                        && mode == CanvasMode::Select
                                        && self.view.drawing.connecting.is_none()
                                    {
                                        match &item {
                                            Some(CanvasItem::Node(id)) => Some(id.clone()),
                                            _ => None,
                                        }
                                    } else {
                                        None
                                    };
                                    self.view.drawing.resizing = self.selected_nodes.len() <= 1
                                        && pointer.is_some_and(|(x, y)| {
                                            self.document
                                                .obsidian_canvas
                                                .as_ref()
                                                .and_then(|canvas| {
                                                    canvas.nodes.iter().find(|node| {
                                                        Some(&node.id)
                                                            == self.selected_node.as_ref()
                                                    })
                                                })
                                                .is_some_and(|node| {
                                                    self.view.drawing.drag_node.as_ref()
                                                        == Some(&node.id)
                                                        && (x
                                                            - (rect.x
                                                                + rect.w / 2.0
                                                                + self.pan[0]
                                                                + (node.x + node.width) as f32
                                                                    * self.zoom))
                                                            .abs()
                                                            <= 10.0
                                                        && (y
                                                            - (rect.y
                                                                + rect.h / 2.0
                                                                + self.pan[1]
                                                                + (node.y + node.height) as f32
                                                                    * self.zoom))
                                                            .abs()
                                                            <= 10.0
                                                })
                                        });
                                    if pick_item {
                                        self.view.drawing.editing_node = None;
                                        self.view.drawing.selected_edge = None;
                                        if let Some(id) =
                                            self.view.drawing.drag_node.clone().or_else(|| {
                                                self.view
                                                    .drawing
                                                    .connecting
                                                    .as_ref()
                                                    .map(|(id, _)| id.clone())
                                            })
                                        {
                                            self.view.drawing.selected_strokes.clear();
                                            if !self.selected_nodes.contains(&id) {
                                                self.selected_nodes.clear();
                                                self.selected_nodes.insert(id.clone());
                                            }
                                            self.selected_node = Some(id);
                                        } else if mode == CanvasMode::Select {
                                            match item {
                                                Some(CanvasItem::Stroke(index)) => {
                                                    self.clear_canvas_selection();
                                                    self.view.drawing.selected_strokes.insert(index);
                                                    self.view.drawing.drag_endpoint = world.and_then(|point| {
                                                        Endpoint::on_stroke(
                                                            &self.document.strokes[index], point, self.zoom,
                                                        )
                                                    });
                                                }
                                                Some(CanvasItem::Edge(id)) => {
                                                    self.clear_canvas_selection();
                                                    self.view.drawing.selected_edge = Some(id);
                                                }
                                                _ => self.view.drawing.selection_start = world,
                                            }
                                        }
                                    }
                                }
                                let moving_endpoint = self.view.drawing.drag_endpoint
                                    .filter(|_| pointer != self.view.drawing.last_pointer);
                                let mut stroke_preview = None;
                                if down || (released && response.hovered()) {
                                    if self.view.drawing.drawing {
                                        if let (Some(point), Some(stroke)) =
                                            (world, self.document.strokes.last_mut())
                                        {
                                            if stroke.last().is_none_or(|last| {
                                                (point[0] - last[0]).hypot(point[1] - last[1])
                                                    >= 0.8 / self.zoom
                                            }) {
                                                stroke.push(point);
                                                changed = true;
                                            }
                                        }
                                    } else if let (
                                        Some(endpoint), Some((x, y)), Some((px, py)), Some(stroke),
                                    ) = (
                                        moving_endpoint,
                                        pointer,
                                        self.view.drawing.last_pointer,
                                        self.single_selected_stroke()
                                            .and_then(|i| self.document.strokes.get_mut(i))
                                            .filter(|stroke| stroke.len() >= 2),
                                    ) {
                                        let index = match endpoint {
                                            Endpoint::Start => 0,
                                            Endpoint::End => stroke.len() - 1,
                                        };
                                        let point = [
                                            stroke[index][0] + (x - px) / self.zoom,
                                            stroke[index][1] + (y - py) / self.zoom,
                                        ];
                                        if released {
                                            stroke[index] = point;
                                            changed = true;
                                        } else {
                                            stroke_preview = Some((index, point));
                                        }
                                    }
                                }
                                let finishing_drag = released && response.hovered()
                                    && self.view.drawing.drag_node.is_some()
                                    && !self.view.drawing.resizing;
                                if down || middle_down || finishing_drag {
                                    if let (Some((x, y)), Some((last_x, last_y))) =
                                        (pointer, self.view.drawing.last_pointer)
                                    {
                                        let (dx, dy) = (x - last_x, y - last_y);
                                        if let Some(id) = &self.view.drawing.drag_node {
                                            if let Some(canvas) =
                                                self.document.obsidian_canvas.as_mut()
                                            {
                                                if self.view.drawing.resizing {
                                                    if let Some(node) = canvas
                                                        .nodes
                                                        .iter_mut()
                                                        .find(|node| &node.id == id)
                                                    {
                                                        let (min_width, min_height) =
                                                            if node.node_type == "group" {
                                                                (120.0, 80.0)
                                                            } else {
                                                                (100.0, 28.0)
                                                            };
                                                        let width = (node.width
                                                            + (dx / self.zoom) as f64)
                                                            .max(min_width);
                                                        let height = (node.height
                                                            + (dy / self.zoom) as f64)
                                                            .max(min_height);
                                                        changed |= node.width != width
                                                            || node.height != height;
                                                        node.width = width;
                                                        node.height = height;
                                                    }
                                                } else if dx != 0.0 || dy != 0.0 {
                                                    let drag = self.view.drawing.dragged_nodes
                                                        .get_or_insert_with(|| {
                                                            NodeDrag::new(
                                                                canvas,
                                                                &self.selected_nodes,
                                                                &canvas_style,
                                                            )
                                                        });
                                                    changed |= drag.move_by(canvas, [dx, dy], self.zoom);
                                                }
                                                self.view.drawing.moved_node |=
                                                    dx != 0.0 || dy != 0.0;
                                            }
                                        } else if self.view.drawing.panning {
                                            self.pan[0] += dx;
                                            self.pan[1] += dy;
                                        }
                                    }
                                    if self.view.drawing.last_pointer.is_some()
                                        && self.view.drawing.drag_endpoint.is_none()
                                    {
                                        self.view.drawing.last_pointer = pointer;
                                    }
                                }
                                if !down && !middle_down {
                                    if released && response.hovered() {
                                        if let (
                                            Some(endpoint),
                                            Some(id),
                                            Some(point),
                                            Some(canvas),
                                        ) = (
                                            moving_endpoint,
                                            &self.view.drawing.selected_edge,
                                            pointer,
                                            self.document.obsidian_canvas.as_mut(),
                                        ) {
                                            changed |= endpoint.reconnect(
                                                canvas,
                                                id,
                                                world_point(point, rect, self.pan, self.zoom),
                                                self.zoom,
                                                &canvas_style,
                                            );
                                        } else if let (
                                            Some((from_id, from_side)),
                                            Some(point),
                                            Some(canvas),
                                        ) = (
                                            self.view.drawing.connecting.take(),
                                            pointer,
                                            self.document.obsidian_canvas.as_mut(),
                                        ) {
                                            let world =
                                                world_point(point, rect, self.pan, self.zoom);
                                            if let Some((to_id, to_side)) = canvas_connection_at(
                                                canvas,
                                                world,
                                                self.zoom,
                                                Some((&from_id, canvas_style.line_style)),
                                            )
                                            .map(|(node, side)| (node.id.clone(), side))
                                            {
                                                if canvas
                                                    .add_edge(&from_id, from_side, &to_id, to_side)
                                                {
                                                    self.selected_node = Some(to_id);
                                                    self.selected_nodes.clear();
                                                    self.selected_nodes
                                                        .extend(self.selected_node.iter().cloned());
                                                    changed = true;
                                                }
                                            }
                                        }
                                    }
                                    if released {
                                        if let (Some(start), Some(end)) =
                                            (self.view.drawing.selection_start, world)
                                        {
                                            self.clear_canvas_selection();
                                            if start != end {
                                                let min = [start[0].min(end[0]), start[1].min(end[1])];
                                                let max = [start[0].max(end[0]), start[1].max(end[1])];
                                                self.selected_nodes.extend(
                                                    self.document.obsidian_canvas
                                                        .iter()
                                                        .flat_map(|canvas| &canvas.nodes)
                                                        .filter(|node| {
                                                            node.x as f32 <= max[0]
                                                                && (node.x + node.width) as f32
                                                                    >= min[0]
                                                                && node.y as f32
                                                                    - if node.node_type == "group" {
                                                                        28.0
                                                                    } else {
                                                                        0.0
                                                                    }
                                                                    <= max[1]
                                                                && (node.y + node.height) as f32
                                                                    >= min[1]
                                                        })
                                                        .map(|node| node.id.clone()),
                                                );
                                                let radius = canvas_style.pen_width().width() / 2.0;
                                                let min = min.map(|value| value - radius);
                                                let max = max.map(|value| value + radius);
                                                self.view.drawing.selected_strokes.extend(
                                                    self.document.strokes.iter().enumerate()
                                                        .filter_map(|(index, stroke)| {
                                                            stroke_intersects_rect(stroke, min, max)
                                                                .then_some(index)
                                                        }),
                                                );
                                            }
                                            self.selected_node =
                                                self.selected_nodes.iter().next().cloned();
                                        }
                                    }
                                    if released
                                        && response.double_clicked()
                                        && !self.view.drawing.moved_node
                                    {
                                        if let (Some(id), Some(point), Some(canvas)) = (
                                            &self.view.drawing.drag_node,
                                            pointer,
                                            &self.document.obsidian_canvas,
                                        ) {
                                            let world =
                                                world_point(point, rect, self.pan, self.zoom);
                                            if canvas_node_at(canvas, world).is_some_and(|node| {
                                                &node.id == id
                                                    && (node.node_type != "group"
                                                        || (world[1] >= node.y as f32 - 24.0
                                                            && world[1] < node.y as f32))
                                            }) {
                                                self.view.drawing.editing_node = Some(id.clone());
                                                self.selected_node = Some(id.clone());
                                                self.selected_nodes.clear();
                                                self.selected_nodes.insert(id.clone());
                                            }
                                        }
                                    }
                                    self.view.drawing.end_interaction();
                                }
                                self.paint_surface(p);
                                let theme = *p.theme();
                                let origin = [w / 2.0 + self.pan[0], h / 2.0 + self.pan[1]];
                                let single_stroke = self.single_selected_stroke();
                                let canvas = self.document.obsidian_canvas.as_mut()
                                    .unwrap_or(&mut empty_canvas);
                                for node in canvas
                                    .nodes
                                    .iter_mut()
                                    .filter(|node| node.node_type == "text")
                                {
                                    let (font, _, line_advance) = text_metrics(node, self.zoom);
                                    let height = (canvas_text_lines(
                                        node.text.as_deref().unwrap_or_default(),
                                        (node.width as f32 - 16.0) * self.zoom,
                                        |line| p.measure(font, line),
                                    )
                                    .len() as f32
                                        * line_advance
                                        / self.zoom
                                        + 8.0)
                                        .max(28.0)
                                        as f64;
                                    if node.height < height {
                                        node.height = height;
                                        changed = true;
                                    }
                                }
                                let mut hovered_node = pointer
                                    .filter(|_| {
                                        response.hovered()
                                            && !space
                                            && !middle_down
                                            && !self.view.drawing.panning
                                            && matches!(mode, CanvasMode::Select | CanvasMode::Connect)
                                            && self.view.drawing.drag_node.is_none()
                                            && self.view.drawing.selection_start.is_none()
                                    })
                                    .and_then(|point| {
                                        let world = world_point(point, rect, self.pan, self.zoom);
                                        let handle =
                                            canvas_connection_handle_at(canvas, world, self.zoom);
                                        connection_handle_hovered = handle.is_some();
                                        if let Some((from_id, _)) = &self.view.drawing.connecting {
                                            canvas_connection_at(
                                                canvas,
                                                world,
                                                self.zoom,
                                                Some((from_id, canvas_style.line_style)),
                                            )
                                            .map(|(node, _)| node)
                                        } else {
                                            handle
                                                .map(|(node, _)| node)
                                                .or_else(|| canvas_node_at(canvas, world))
                                        }
                                    });
                                let mut edge_handles = None;
                                for group in [true, false] {
                                    if !group {
                                        for edge in &canvas.edges {
                                            let Some(ends) = canvas_edge_ends(canvas, edge) else {
                                                continue;
                                            };
                                            let [mut from, mut to] = ends.map(|(node, side)| {
                                                (node.rect(origin, self.zoom), side)
                                            });
                                            let selected = self.view.drawing.selected_edge.as_ref()
                                                == Some(&edge.id);
                                            let mut edge_style = edge.canvas_style(&canvas_style);
                                            if shift && self.view.drawing.dragged_nodes.as_ref()
                                                .is_some_and(|drag| drag.touches_edge(edge))
                                            {
                                                edge_style.force_straight = true;
                                            }
                                            if selected
                                                && edge_style.line_pattern
                                                    != MindMapLinePattern::None
                                            {
                                                if let (Some(endpoint), Some(point)) =
                                                    (moving_endpoint.filter(|_| down), pointer)
                                                {
                                                    edge_style.force_straight = shift;
                                                    let world = world_point(
                                                        point, rect, self.pan, self.zoom,
                                                    );
                                                    let target = canvas_connection_at(
                                                        canvas,
                                                        world,
                                                        self.zoom,
                                                        Some((
                                                            endpoint.fixed_node(edge),
                                                            edge_style.line_style,
                                                        )),
                                                    );
                                                    hovered_node = target.map(|(node, _)| node);
                                                    let (moving, fixed) = match endpoint {
                                                        Endpoint::Start => (&mut from, ends[1]),
                                                        Endpoint::End => (&mut to, ends[0]),
                                                    };
                                                    if let Some((node, side)) = target {
                                                        *moving = (node.rect(origin, self.zoom), side);
                                                    } else {
                                                        *moving = free_canvas_endpoint(
                                                            fixed, Some(moving.1), world, origin,
                                                            self.zoom, edge_style.line_style,
                                                        );
                                                    }
                                                }
                                                let points = canvas_connection_points(
                                                    from, to, self.zoom, &edge_style,
                                                );
                                                if mode == CanvasMode::Select {
                                                    edge_handles = points
                                                        .first()
                                                        .zip(points.last())
                                                        .map(|(&start, &end)| [start, end]);
                                                }
                                                let mut path = cpui::Path::new();
                                                for (index, (x, y)) in points.into_iter().enumerate()
                                                {
                                                    if index == 0 {
                                                        path.move_to(x, y);
                                                    } else {
                                                        path.line_to(x, y);
                                                    }
                                                }
                                                p.stroke_path(
                                                    &path,
                                                    cpui::StrokeStyle::new(
                                                        edge_style.line_width.width() * self.zoom
                                                            + 4.0,
                                                    ),
                                                    theme.accent.alpha(0.22),
                                                );
                                            }
                                            paint_canvas_edge_connection(
                                                p,
                                                from,
                                                to,
                                                self.zoom,
                                                if selected {
                                                    theme.accent
                                                } else {
                                                    parse_map_color(
                                                        edge_style.line_color.as_deref(),
                                                        theme.border_strong,
                                                    )
                                                },
                                                &edge_style,
                                                edge,
                                            );
                                        }
                                    }
                                    for node in canvas
                                        .nodes
                                        .iter()
                                        .filter(|node| (node.node_type == "group") == group)
                                    {
                                        let rect = Rect::new(
                                            origin[0] + node.x as f32 * self.zoom,
                                            origin[1] + node.y as f32 * self.zoom,
                                            node.width as f32 * self.zoom,
                                            node.height as f32 * self.zoom,
                                        );
                                        if rect.x + rect.w < 0.0
                                            || rect.y + rect.h < 0.0
                                            || rect.x > w
                                            || rect.y > h
                                        {
                                            continue;
                                        }
                                        let selected = self.selected_node.as_ref()
                                            == Some(&node.id)
                                            || self.selected_nodes.contains(&node.id);
                                        let styled = node.styled_node(&canvas_style);
                                        let appearance = node.appearance(&canvas_style, theme);
                                        let (font, line_height, line_advance) =
                                            text_metrics(node, self.zoom);
                                        if group {
                                            paint_canvas_group(
                                                p, &styled, rect, self.zoom, selected, appearance,
                                            );
                                            canvas_text(
                                                p,
                                                Rect::new(
                                                    rect.x,
                                                    rect.y - 24.0 * self.zoom,
                                                    rect.w,
                                                    24.0 * self.zoom,
                                                ),
                                                if self.view.drawing.editing_node.as_ref()
                                                    == Some(&node.id)
                                                {
                                                    ""
                                                } else {
                                                    node.label.as_deref().unwrap_or_default()
                                                },
                                                (font, line_height, line_advance),
                                                appearance.text,
                                                false,
                                                &styled.text_style,
                                            );
                                        } else {
                                            paint_canvas_node(
                                                p, &styled, rect, self.zoom, selected, appearance,
                                            );
                                            if self.view.drawing.editing_node.as_ref()
                                                != Some(&node.id)
                                            {
                                                canvas_text(
                                                    p,
                                                    Rect::new(
                                                        rect.x + 8.0 * self.zoom,
                                                        rect.y + 4.0 * self.zoom,
                                                        rect.w - 16.0 * self.zoom,
                                                        rect.h - 8.0 * self.zoom,
                                                    ),
                                                    node.text.as_deref().unwrap_or_default(),
                                                    (font, line_height, line_advance),
                                                    appearance.text,
                                                    true,
                                                    &styled.text_style,
                                                );
                                            }
                                        }
                                        if selected && self.selected_nodes.len() <= 1 {
                                            p.rounded(
                                                Rect::new(
                                                    rect.x + rect.w - 5.0,
                                                    rect.y + rect.h - 5.0,
                                                    5.0,
                                                    5.0,
                                                ),
                                                1.5,
                                                theme.accent,
                                            );
                                        }
                                    }
                                }
                                paint_canvas_strokes(
                                    p,
                                    &self.document.strokes,
                                    origin,
                                    self.zoom,
                                    &canvas_style,
                                    &self.view.drawing.selected_strokes,
                                    stroke_preview,
                                );
                                if mode == CanvasMode::Select {
                                    if let Some(stroke) = single_stroke
                                        .and_then(|index| self.document.strokes.get(index))
                                        .filter(|stroke| stroke.len() >= 2)
                                    {
                                        edge_handles = Some([0, stroke.len() - 1].map(|index| {
                                            let [x, y] = stroke_preview
                                                .filter(|(i, _)| *i == index)
                                                .map_or(stroke[index], |(_, point)| point);
                                            (origin[0] + x * self.zoom, origin[1] + y * self.zoom)
                                        }));
                                    }
                                }
                                if let Some((x, y)) = pointer.filter(|_| {
                                    down
                                        && response.hovered()
                                        && matches!(dragged_insert, Some(CanvasInsert::Text))
                                }) {
                                    let preview = CanvasNode {
                                        node_type: "text".into(),
                                        width: 112.0,
                                        height: 28.0,
                                        ..CanvasNode::default()
                                    };
                                    let rect = Rect::new(
                                        x - rect.x - 56.0 * self.zoom,
                                        y - rect.y - 14.0 * self.zoom,
                                        112.0 * self.zoom,
                                        28.0 * self.zoom,
                                    );
                                    paint_canvas_node(
                                        p,
                                        &preview.styled_node(&canvas_style),
                                        rect,
                                        self.zoom,
                                        true,
                                        preview.appearance(&canvas_style, theme),
                                    );
                                }
                                if let (Some((from_id, from_side)), Some(point)) =
                                    (&self.view.drawing.connecting, pointer)
                                {
                                    if let Some(from_node) =
                                        canvas.nodes.iter().find(|node| &node.id == from_id)
                                    {
                                        let world = world_point(point, rect, self.pan, self.zoom);
                                        let target = canvas_connection_at(
                                            canvas,
                                            world,
                                            self.zoom,
                                            Some((from_id, canvas_style.line_style)),
                                        );
                                        let (to, to_side) = target.map_or_else(
                                            || free_canvas_endpoint(
                                                (from_node, from_side), None, world, origin,
                                                self.zoom, canvas_style.line_style,
                                            ),
                                            |(node, side)| (node.rect(origin, self.zoom), side),
                                        );
                                        canvas_connection(
                                            p,
                                            (from_node.rect(origin, self.zoom), from_side),
                                            (to, to_side),
                                            self.zoom,
                                            theme.accent,
                                            &canvas_style,
                                            true,
                                        );
                                    }
                                }
                                for node in canvas.nodes.iter().filter(|node| {
                                    node.node_type != "group"
                                        && (hovered_node
                                            .is_some_and(|hovered| hovered.id == node.id)
                                            || self
                                                .view
                                                .drawing
                                                .connecting
                                                .as_ref()
                                                .is_some_and(|(id, _)| id == &node.id))
                                }) {
                                    for side in ["left", "right", "top", "bottom"] {
                                        let anchor = node.anchor(side);
                                        let center = (
                                            origin[0] + anchor[0] * self.zoom,
                                            origin[1] + anchor[1] * self.zoom,
                                        );
                                        paint_canvas_handle(p, center, 4.0);
                                    }
                                }
                                if let Some(handles) = edge_handles {
                                    for center in handles {
                                        paint_canvas_handle(p, center, 5.0);
                                    }
                                }
                                if let (Some(start), Some(point)) =
                                    (self.view.drawing.selection_start, pointer)
                                {
                                    let end = world_point(point, rect, self.pan, self.zoom);
                                    let selection = Rect::new(
                                        origin[0] + start[0].min(end[0]) * self.zoom,
                                        origin[1] + start[1].min(end[1]) * self.zoom,
                                        (end[0] - start[0]).abs() * self.zoom,
                                        (end[1] - start[1]).abs() * self.zoom,
                                    );
                                    paint_selection(p, selection);
                                }
                                #[cfg(not(target_os = "macos"))]
                                if mode == CanvasMode::Pen && response.hovered()
                                    && !space && !self.view.drawing.panning
                                {
                                    if let Some((x, y)) = pointer {
                                        let radius = (canvas_style.pen_width().width() * self.zoom / 2.0).max(2.0);
                                        let center = (x - rect.x, y - rect.y);
                                        let color = parse_map_color(canvas_style.pen_color(), theme.foreground);
                                        p.circle(center, radius + 0.5, 2.0, theme.surface);
                                        p.circle(center, radius, 1.0, color);
                                    }
                                }
                            });
                    let (hovered, drop_position, dropped) = {
                        let mut target = ui.drop_target::<CanvasInsert>(&response);
                        let hovered = target.hovered();
                        let drop_position = target.pointer_relative();
                        let dropped = target.drop();
                        (hovered, drop_position, dropped)
                    };
                    if let Some(item) = dropped {
                        let (x, y) = drop_position.unwrap_or((0.5, 0.5));
                        let rect = response.rect();
                        self.insert_canvas_item(
                            item,
                            world_point(
                                (rect.x + x * rect.w, rect.y + y * rect.h),
                                rect,
                                self.pan,
                                self.zoom,
                            ),
                            false,
                        );
                        changed = true;
                    }
                    if let Some(item) = insert {
                        let rect = response.rect();
                        self.insert_canvas_item(
                            item,
                            world_point(
                                (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0),
                                rect,
                                self.pan,
                                self.zoom,
                            ),
                            true,
                        );
                        changed = true;
                    }
                    if matches!(dragged_insert, Some(CanvasInsert::Group)) {
                        ui.drag_preview(|ui| {
                            ui.text("分组").text_sm();
                        });
                    }
                    if let Some(id) = self.view.drawing.editing_node.clone() {
                        if let Some(node) =
                            self.document.obsidian_canvas.as_mut().and_then(|canvas| {
                                canvas.nodes.iter_mut().find(|node| node.id == id)
                            })
                        {
                            ui.key(&id, |ui| {
                                let rect = response.rect();
                                let group = node.node_type == "group";
                                let left = if group { 0.0 } else { 8.0 };
                                let width = ((node.width as f32 - left * 2.0) * self.zoom).max(1.0);
                                let styled = node.styled_node(&canvas_style);
                                let appearance = node.appearance(&canvas_style, theme);
                                let editor_theme = cpui::Theme {
                                    control_height: 24.0 * self.zoom,
                                    foreground: appearance.text,
                                    surface: if styled.no_fill
                                        || appearance.style == MindMapStyle::Minimal
                                    {
                                        appearance.fill.alpha(0.0)
                                    } else {
                                        appearance.fill
                                    },
                                    ..ui.theme()
                                        .with_font_size(styled.text_style.font_size * self.zoom)
                                };
                                let (font, line_height, line_advance) =
                                    text_metrics(node, self.zoom);
                                let previous = ui.local("canvas_editor", || None::<Response>);
                                let content_height = previous
                                    .filter(|editor| (editor.rect().w - width).abs() < 0.1)
                                    .and_then(|editor| ui.scroll_metrics(&editor))
                                    .map_or_else(
                                        || {
                                            canvas_text_lines(
                                                node.text.as_deref().unwrap_or_default(),
                                                width,
                                                |line| ui.font_system().measure(font, line),
                                            )
                                            .len()
                                                as f32
                                                * line_advance
                                        },
                                        |metrics| metrics.extent,
                                    );
                                let top = if group {
                                    -24.0
                                } else {
                                    ((node.height as f32
                                        - (content_height - line_advance + line_height)
                                            / self.zoom)
                                        / 2.0)
                                        .max(4.0)
                                };
                                let height = if group {
                                    26.0 * self.zoom
                                } else {
                                    ((node.height as f32 - top - 4.0) * self.zoom).max(line_advance)
                                };
                                let screen_x =
                                    rect.w / 2.0 + self.pan[0] + (node.x as f32 + left) * self.zoom;
                                let screen_y = rect.h / 2.0
                                    + self.pan[1]
                                    + node.y as f32 * self.zoom
                                    + top * self.zoom;
                                let editor = ui
                                    .column()
                                    .absolute()
                                    .left(screen_x)
                                    .top(screen_y)
                                    .w(width)
                                    .min_h(height)
                                    .overflow_hidden()
                                    .rounded(4)
                                    .bg(editor_theme.surface)
                                    .children(|ui| {
                                        ui.with_theme(editor_theme, |ui| {
                                            let enter = node.node_type == "text"
                                                && previous.is_some_and(|editor| {
                                                    ui.key_pressed_on(&editor, cpui::Key::Enter)
                                                })
                                                && ((!ui.input().shift
                                                    && !ui.input().command
                                                    && !ui.input().shortcuts.iter().any(
                                                        |shortcut| {
                                                            shortcut.key
                                                                == cpui::KeyCode::Named(
                                                                    cpui::Key::Enter,
                                                                )
                                                                && (shortcut.mods.ctrl
                                                                    || shortcut.mods.cmd)
                                                        },
                                                    ))
                                                    || !ui.input().preedit.is_empty())
                                                && ui.take_key(cpui::Key::Enter);
                                            let editor = if group {
                                                ui.text_input(node.label.get_or_insert_default())
                                                    .w_fill()
                                                    .h_fill()
                                                    .unframed()
                                                    .autofocus()
                                                    .aria_label("分组标题")
                                                    .response()
                                            } else if node.node_type == "text" {
                                                ui.stack().w_fill().min_h(height).children(|ui| {
                                                    let text = node.text.get_or_insert_default();
                                                    let editor = ui
                                                        .textarea(text)
                                                        .w_fill()
                                                        .h_fill()
                                                        .absolute()
                                                        .inset(0)
                                                        .unframed()
                                                        .autofocus()
                                                        .aria_label("卡片文字")
                                                        .response();
                                                    ui.set_scroll_offset(&editor, 0);
                                                    let mut measured = text.clone();
                                                    if editor.focused()
                                                        && !ui.input().preedit.is_empty()
                                                    {
                                                        if let Some(selection) =
                                                            ui.text_selection(&editor)
                                                        {
                                                            measured.replace_range(
                                                                selection.range(),
                                                                &ui.input().preedit,
                                                            );
                                                        }
                                                    }
                                                    ui.text(measured)
                                                        .w_fill()
                                                        .line_height(
                                                            line_advance / editor_theme.text_scale,
                                                        )
                                                        .text_color(
                                                            editor_theme.foreground.alpha(0.0),
                                                        )
                                                        .aria_label("")
                                                        .aria_value("");
                                                    editor
                                                })
                                            } else {
                                                return None;
                                            };
                                            changed |= editor.changed();
                                            self.view.history.text_focused |= editor.focused();
                                            if editor.changed() {
                                                self.view.history.edit =
                                                    Some(crate::history::Edit::Text(format!(
                                                        "canvas-node:{}",
                                                        node.id,
                                                    )));
                                            }
                                            if enter && ui.input().preedit.is_empty() {
                                                ui.clear_focus();
                                                self.view.drawing.editing_node = None;
                                            } else if editor.lost_focus()
                                                && ui.input().preedit.is_empty()
                                            {
                                                self.view.drawing.editing_node = None;
                                            }
                                            if editor.secondary_clicked() {
                                                self.view.drawing.end_interaction();
                                                self.view.drawing.context_item =
                                                    Some(CanvasItem::Node(node.id.clone()));
                                                self.view.drawing.selected_edge = None;
                                                self.selected_node = Some(node.id.clone());
                                                self.selected_nodes.clear();
                                                self.selected_nodes.insert(node.id.clone());
                                            }
                                            if let Some(item) = canvas_delete_menu(
                                                ui,
                                                &editor,
                                                self.view.drawing.context_item.as_ref(),
                                            ) {
                                                delete_item = Some(item);
                                            }
                                            Some(editor)
                                        })
                                    });
                                if let Some(editor) = editor {
                                    ui.local_mut(
                                        "canvas_editor",
                                        || None,
                                        |previous| *previous = Some(editor),
                                    );
                                    if !group {
                                        if (editor.rect().w - width).abs() < 0.1 {
                                            if let Some(metrics) = ui.scroll_metrics(&editor) {
                                                let height = (metrics.extent / self.zoom + 8.0)
                                                    .ceil()
                                                    .max(28.0)
                                                    as f64;
                                                if node.height < height {
                                                    node.height = height;
                                                    self.view.history.edit =
                                                        Some(crate::history::Edit::Text(format!(
                                                            "canvas-node:{}",
                                                            node.id,
                                                        )));
                                                    changed = true;
                                                    ui.request_repaint();
                                                }
                                            }
                                        }
                                        if editor.changed()
                                            || !ui.input().preedit.is_empty()
                                            || (editor.rect().w - width).abs() >= 0.1
                                        {
                                            ui.request_repaint();
                                        }
                                    }
                                }
                            });
                        }
                    }
                    if let Some(item) =
                        canvas_delete_menu(ui, &response, self.view.drawing.context_item.as_ref())
                    {
                        delete_item = Some(item);
                    }
                    if (self.selected_node.is_some()
                        || !self.selected_nodes.is_empty()
                        || self.view.drawing.selected_edge.is_some()
                        || !self.view.drawing.selected_strokes.is_empty())
                        && (ui.key_pressed_on(&response, cpui::Key::Delete)
                            || ui.key_pressed_on(&response, cpui::Key::Backspace))
                    {
                        ui.take_key(cpui::Key::Delete);
                        ui.take_key(cpui::Key::Backspace);
                        delete_selected = true;
                    }
                    if delete_selected || delete_item.is_some() {
                        let mut removed = false;
                        let item = delete_item
                            .or_else(|| self.view.drawing.selected_edge.clone().map(CanvasItem::Edge));
                        match (item, self.document.obsidian_canvas.as_mut()) {
                            (Some(CanvasItem::Stroke(index)), _)
                                if index < self.document.strokes.len() =>
                            {
                                self.document.strokes.remove(index);
                                removed = true;
                            }
                            (Some(CanvasItem::Node(id)), Some(canvas)) => {
                                removed = canvas.remove_node(&id);
                            }
                            (Some(CanvasItem::Edge(id)), Some(canvas)) => {
                                let count = canvas.edges.len();
                                canvas.edges.retain(|edge| edge.id != id);
                                removed = canvas.edges.len() != count;
                            }
                            (None, canvas) => {
                                if let Some(canvas) = canvas {
                                    for id in self.selected_nodes.iter().chain(self.selected_node.iter()) {
                                        removed |= canvas.remove_node(id);
                                    }
                                }
                                for &index in self.view.drawing.selected_strokes.iter().rev() {
                                    if index < self.document.strokes.len() {
                                        self.document.strokes.remove(index);
                                        removed = true;
                                    }
                                }
                            }
                            _ => {}
                        }
                        if removed {
                            self.clear_canvas_selection();
                            self.view.drawing.stop_editing();
                            self.view.history.edit = None;
                            ui.clear_focus();
                            changed = true;
                            ui.request_repaint();
                        }
                    }
                    if response.hovered() && (pressed || secondary) {
                        ui.request_repaint();
                    }
                    self.surface_navigation(ui, &response);
                    if hovered {
                        ui.set_cursor(CursorIcon::Copy);
                    } else if response.hovered() {
                        let cursor = if self.view.drawing.resizing {
                            CursorIcon::ResizeNwse
                        } else if space
                            || mode == CanvasMode::Pan
                            || self.view.drawing.panning
                            || endpoint_hovered.is_some()
                            || self.view.drawing.drag_endpoint.is_some()
                        {
                            CursorIcon::Grab
                        } else if mode == CanvasMode::Pen {
                            #[cfg(target_os = "macos")]
                            {
                                self.view.drawing.pen_hovered = true;
                            }
                            #[cfg(not(target_os = "macos"))]
                            ui.request_repaint_after(Duration::from_millis(16));
                            CursorIcon::Default
                        } else if mode == CanvasMode::Connect
                            || self.view.drawing.connecting.is_some()
                            || connection_handle_hovered
                        {
                            CursorIcon::Crosshair
                        } else {
                            CursorIcon::Default
                        };
                        ui.set_cursor(cursor);
                    }
                    self.surface_zoom_controls(ui);
                });
                let pen = self.canvas_mode() == CanvasMode::Pen
                    || (self.selected_nodes.is_empty() && !self.view.drawing.selected_strokes.is_empty());
                changed |= self.drawing_style_panel(ui, pen);
            });
            if editing_node != self.view.drawing.editing_node {
                if let Some(node) = self.document.obsidian_canvas.as_mut().and_then(|canvas| {
                    canvas.nodes.iter_mut().find(|node| {
                        node.node_type == "text" && editing_node.as_ref() == Some(&node.id)
                    })
                }) {
                    let (font, _, line_advance) = text_metrics(node, 1.0);
                    let [width, height] = canvas_text_card_size(
                        node.text.as_deref().unwrap_or_default(),
                        line_advance,
                        |line| ui.font_system().measure(font, line),
                    );
                    if node.width != width || node.height != height {
                        node.width = width;
                        node.height = height;
                        changed = true;
                        ui.request_repaint();
                    }
                }
            }
            if unify_card_sizes {
                if let Some(canvas) = self.document.obsidian_canvas.as_mut() {
                    let width = canvas
                        .nodes
                        .iter()
                        .filter(|node| selected_cards.contains(&node.id))
                        .map(|node| node.width)
                        .fold(100.0, f64::max);
                    let height = canvas
                        .nodes
                        .iter()
                        .filter(|node| selected_cards.contains(&node.id))
                        .map(|node| {
                            let (font, _, line_advance) = text_metrics(node, self.zoom);
                            let content_height = (canvas_text_lines(
                                node.text.as_deref().unwrap_or_default(),
                                (width as f32 - 16.0) * self.zoom,
                                |line| ui.font_system().measure(font, line),
                            )
                            .len() as f32
                                * line_advance
                                / self.zoom
                                + 8.0)
                                .ceil() as f64;
                            node.height.max(content_height)
                        })
                        .fold(28.0, f64::max);
                    for node in canvas
                        .nodes
                        .iter_mut()
                        .filter(|node| selected_cards.contains(&node.id))
                    {
                        changed |= node.width != width || node.height != height;
                        node.width = width;
                        node.height = height;
                    }
                    ui.request_repaint();
                }
            }
            if changed {
                self.changed();
            }
        });
    }

    fn insert_canvas_item(&mut self, item: CanvasInsert, center: [f32; 2], group_selection: bool) {
        let canvas = self.document.obsidian_canvas.get_or_insert_default();
        let id = match item {
            CanvasInsert::Text => canvas.add_text_node(center[0] as f64, center[1] as f64),
            CanvasInsert::Group => {
                let bounds = canvas
                    .nodes
                    .iter()
                    .filter(|node| {
                        group_selection
                            && (self.selected_nodes.contains(&node.id)
                                || self.selected_node.as_ref() == Some(&node.id))
                    })
                    .fold(None::<[f64; 4]>, |bounds, node| {
                        let top = node.y - if node.node_type == "group" { 28.0 } else { 0.0 };
                        Some(match bounds {
                            Some([left, min_y, right, bottom]) => [
                                left.min(node.x),
                                min_y.min(top),
                                right.max(node.x + node.width),
                                bottom.max(node.y + node.height),
                            ],
                            None => [node.x, top, node.x + node.width, node.y + node.height],
                        })
                    });
                let id = canvas.add_group(center[0] as f64, center[1] as f64);
                if let (Some([left, top, right, bottom]), Some(group)) =
                    (bounds, canvas.nodes.last_mut())
                {
                    let padding = 24.0;
                    group.x = left - padding;
                    group.y = top - padding;
                    group.width = (right - left + padding * 2.0).max(120.0);
                    group.height = (bottom - top + padding * 2.0).max(80.0);
                }
                id
            }
        };
        self.selected_node = Some(id.clone());
        self.selected_nodes.clear();
        self.selected_nodes.insert(id.clone());
        self.view.drawing.selected_edge = None;
        self.view.drawing.selected_strokes.clear();
        self.view.drawing.end_interaction();
        self.view.drawing.tool = Some(CanvasMode::Select);
        self.view.drawing.editing_node = match item {
            CanvasInsert::Text => Some(id),
            CanvasInsert::Group => None,
        };
    }

    pub(crate) fn surface_zoom_controls(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        ui.row()
            .absolute()
            .right(16)
            .bottom(16)
            .px(8)
            .py(6)
            .gap(4)
            .items_center()
            .rounded(theme.radius)
            .bg(theme.surface)
            .border(1, theme.border)
            .children_with_response(|ui| {
                if ui
                    .button("缩小")
                    .icon(IconName::ZoomOut)
                    .icon_only()
                    .tooltip("缩小")
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.zoom = (self.zoom / 1.2).max(if self.document.obsidian_canvas.is_some() {
                        0.05
                    } else {
                        0.2
                    });
                    ui.request_repaint();
                }
                ui.text(format!("{:.0}%", self.zoom * 100.0))
                    .text_sm()
                    .muted()
                    .w(48)
                    .text_align(cpui::Align::Center);
                if ui
                    .button("放大")
                    .icon(IconName::ZoomIn)
                    .icon_only()
                    .tooltip("放大")
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.zoom = (self.zoom * 1.2).min(4.0);
                    ui.request_repaint();
                }
                if ui
                    .button("复位")
                    .icon(IconName::RotateCcw)
                    .icon_only()
                    .tooltip("复位")
                    .ghost()
                    .small()
                    .clicked()
                {
                    if self.document.obsidian_canvas.is_some() {
                        self.view.drawing.fit_canvas();
                    } else {
                        self.zoom = 1.0;
                        self.pan = [0.0, 0.0];
                    }
                    ui.request_repaint();
                }
            });
    }

    pub(crate) fn surface_navigation(&mut self, ui: &mut Ui<'_>, response: &Response) {
        if !response.hovered() {
            return;
        }
        let scroll = ui.input().scroll;
        let pinch = ui.pinch_on(response);
        let factor = pinch
            .map(|pinch| pinch.factor)
            .unwrap_or_else(|| (-scroll * 0.0015).exp());
        if factor == 1.0 {
            return;
        }
        let before = self.zoom;
        self.zoom = (self.zoom * factor).clamp(
            if self.document.obsidian_canvas.is_some() {
                0.05
            } else {
                0.2
            },
            4.0,
        );
        if let Some((x, y)) = ui.pointer() {
            let rect = response.rect();
            let offset = (x - rect.x - rect.w / 2.0, y - rect.y - rect.h / 2.0);
            let ratio = self.zoom / before;
            self.pan[0] = offset.0 - (offset.0 - self.pan[0]) * ratio;
            self.pan[1] = offset.1 - (offset.1 - self.pan[1]) * ratio;
        }
        ui.request_repaint();
    }

    pub(crate) fn paint_surface(&self, p: &mut Painter<'_>) {
        let theme = *p.theme();
        let (w, h) = p.size();
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        p.opaque();
        let hide_grid = if self.document.kind == DocumentKind::Canvas {
            self.document.canvas_style.hide_grid
        } else {
            self.view.hide_surface_grid
        };
        if hide_grid {
            return;
        }
        let step = (24.0 * self.zoom).max(16.0);
        let mut y = (h / 2.0 + self.pan[1]).rem_euclid(step);
        while y < h {
            let mut x = (w / 2.0 + self.pan[0]).rem_euclid(step);
            while x < w {
                p.rounded(
                    Rect::new(x, y, 1.3, 1.3),
                    0.65,
                    theme.border_strong.alpha(0.42),
                );
                x += step;
            }
            y += step;
        }
    }
}

pub(crate) fn paint_selection(p: &mut Painter<'_>, selection: Rect) {
    let accent = p.theme().accent;
    p.rect(selection, accent.alpha(0.10));
    let mut outline = cpui::Path::new();
    outline
        .move_to(selection.x, selection.y)
        .line_to(selection.x + selection.w, selection.y)
        .line_to(selection.x + selection.w, selection.y + selection.h)
        .line_to(selection.x, selection.y + selection.h)
        .close();
    p.stroke_path(&outline, cpui::StrokeStyle::new(1.0), accent);
}

pub(crate) fn world_point((x, y): (f32, f32), rect: Rect, pan: [f32; 2], zoom: f32) -> [f32; 2] {
    [
        (x - rect.x - rect.w / 2.0 - pan[0]) / zoom,
        (y - rect.y - rect.h / 2.0 - pan[1]) / zoom,
    ]
}

fn canvas_delete_menu(
    ui: &mut Ui<'_>,
    response: &Response,
    item: Option<&CanvasItem>,
) -> Option<CanvasItem> {
    ui.context_menu(response)
        .children(|ui| {
            item.filter(|_| {
                ui.menu_item("删除")
                    .icon(IconName::Trash)
                    .danger()
                    .clicked()
            })
            .cloned()
        })
        .flatten()
}

fn canvas_node_at(canvas: &ObsidianCanvas, world: [f32; 2]) -> Option<&CanvasNode> {
    canvas
        .nodes
        .iter()
        .rev()
        .filter(|node| node.node_type != "group")
        .chain(
            canvas
                .nodes
                .iter()
                .rev()
                .filter(|node| node.node_type == "group"),
        )
        .find(|node| {
            world[0] >= node.x as f32
                && world[0] <= (node.x + node.width) as f32
                && world[1] >= node.y as f32 - if node.node_type == "group" { 28.0 } else { 0.0 }
                && world[1] <= (node.y + node.height) as f32
        })
}

fn stroke_intersects_rect(stroke: &[[f32; 2]], min: [f32; 2], max: [f32; 2]) -> bool {
    if let [point] = stroke {
        return (0..2).all(|axis| (min[axis]..=max[axis]).contains(&point[axis]));
    }
    stroke.windows(2).any(|segment| {
        let (mut enter, mut exit) = (0.0_f32, 1.0_f32);
        for axis in 0..2 {
            let from = segment[0][axis];
            let delta = segment[1][axis] - from;
            if delta == 0.0 {
                if from < min[axis] || from > max[axis] {
                    return false;
                }
                continue;
            }
            let a = (min[axis] - from) / delta;
            let b = (max[axis] - from) / delta;
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
            if enter > exit {
                return false;
            }
        }
        true
    })
}

fn canvas_polyline_hit(
    world: [f32; 2],
    points: impl IntoIterator<Item = (f32, f32)>,
    hit_distance: f32,
) -> bool {
    let mut points = points.into_iter();
    let Some(mut from) = points.next() else {
        return false;
    };
    if (world[0] - from.0).hypot(world[1] - from.1) <= hit_distance {
        return true;
    }
    points.any(|to| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let projection = (((world[0] - from.0) * dx + (world[1] - from.1) * dy)
            / (dx * dx + dy * dy).max(f32::EPSILON))
        .clamp(0.0, 1.0);
        let hit = (world[0] - from.0 - projection * dx).hypot(world[1] - from.1 - projection * dy)
            <= hit_distance;
        from = to;
        hit
    })
}

fn paint_canvas_handle(p: &mut Painter<'_>, (x, y): (f32, f32), radius: f32) {
    let theme = *p.theme();
    p.rounded(
        Rect::new(x - radius, y - radius, radius * 2.0, radius * 2.0),
        radius,
        theme.surface,
    );
    p.circle((x, y), radius, 1.5, theme.accent);
}

fn canvas_edge_ends<'a>(
    canvas: &'a ObsidianCanvas,
    edge: &'a CanvasEdge,
) -> Option<[(&'a CanvasNode, &'a str); 2]> {
    let node = |id: &str| canvas.nodes.iter().find(|node| node.id == id);
    Some([
        (node(&edge.from_node)?, edge.from_side.as_deref().unwrap_or("right")),
        (node(&edge.to_node)?, edge.to_side.as_deref().unwrap_or("left")),
    ])
}

fn canvas_item_at(
    canvas: &ObsidianCanvas,
    strokes: &[Vec<[f32; 2]>],
    world: [f32; 2],
    zoom: f32,
    style: &CanvasStyle,
) -> Option<CanvasItem> {
    let distance = 6.0 / zoom + style.pen_width().width() / 2.0;
    if let Some(index) = strokes.iter().rposition(|stroke| {
        canvas_polyline_hit(world, stroke.iter().map(|p| (p[0], p[1])), distance)
    }) {
        return Some(CanvasItem::Stroke(index));
    }
    let node = canvas_node_at(canvas, world);
    if let Some(node) = node.filter(|node| node.node_type != "group") {
        return Some(CanvasItem::Node(node.id.clone()));
    }
    for edge in canvas.edges.iter().rev() {
        let edge_style = edge.canvas_style(style);
        if edge_style.line_pattern == MindMapLinePattern::None {
            continue;
        }
        let hit_distance = edge_style.line_width.width() / 2.0 + 6.0 / zoom;
        let Some(ends) = canvas_edge_ends(canvas, edge) else {
            continue;
        };
        let [from, to] = ends.map(|(node, side)| (node.rect([0.0, 0.0], 1.0), side));
        if canvas_polyline_hit(
            world,
            canvas_connection_points(from, to, 1.0, &edge_style),
            hit_distance,
        ) {
            return Some(CanvasItem::Edge(edge.id.clone()));
        }
    }
    node.map(|node| CanvasItem::Node(node.id.clone()))
}

fn canvas_connection_handle_at(
    canvas: &ObsidianCanvas,
    world: [f32; 2],
    zoom: f32,
) -> Option<(&CanvasNode, &'static str)> {
    canvas_connection_at(canvas, world, zoom, None).filter(|(node, side)| {
        let anchor = node.anchor(side);
        node.node_type != "group"
            && (world[0] - anchor[0]).hypot(world[1] - anchor[1]) <= 12.0 / zoom
    })
}

fn free_canvas_endpoint<'a>(
    (node, side): (&CanvasNode, &str),
    previous_side: Option<&'a str>,
    mut point: [f32; 2],
    origin: [f32; 2],
    zoom: f32,
    style: MindMapLineStyle,
) -> (Rect, &'a str) {
    let (opposite, axis) = opposite_side(side);
    let anchor = node.anchor(side);
    let aligned = snaps_line(style) && (point[axis] - anchor[axis]).abs() * zoom <= LINE_SNAP_PX;
    if aligned {
        point[axis] = anchor[axis];
    }
    (
        Rect::new(
            origin[0] + point[0] * zoom,
            origin[1] + point[1] * zoom,
            0.0,
            0.0,
        ),
        if aligned {
            opposite
        } else {
            previous_side.unwrap_or(opposite)
        },
    )
}

fn canvas_connection_at<'a>(
    canvas: &'a ObsidianCanvas,
    world: [f32; 2],
    zoom: f32,
    fixed: Option<(&str, MindMapLineStyle)>,
) -> Option<(&'a CanvasNode, &'static str)> {
    let hit = canvas_node_at(canvas, world);
    let excluded = fixed.map(|(id, _)| id);
    let snap_distance = if fixed.is_some_and(|(_, style)| snaps_line(style)) {
        ANCHOR_SNAP_PX
    } else {
        12.0
    } / zoom;
    for group in [false, true] {
        if let Some(node) = hit.filter(|node| (node.node_type == "group") == group) {
            return (Some(node.id.as_str()) != excluded).then(|| (node, node.nearest_side(world)));
        }
        let nearest = canvas
            .nodes
            .iter()
            .rev()
            .filter(|node| {
                (node.node_type == "group") == group && Some(node.id.as_str()) != excluded
            })
            .map(|node| {
                let side = node.nearest_side(world);
                let anchor = node.anchor(side);
                (
                    node,
                    side,
                    (world[0] - anchor[0]).hypot(world[1] - anchor[1]),
                )
            })
            .filter(|(_, _, distance)| *distance <= snap_distance)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(node, side, _)| (node, side));
        if nearest.is_some() {
            return nearest;
        }
    }
    None
}

fn canvas_text(
    p: &mut Painter<'_>,
    rect: Rect,
    text: &str,
    (font, line_height, line_advance): (Font, f32, f32),
    color: Color,
    centred: bool,
    style: &MindNodeTextStyle,
) {
    let lines = canvas_text_lines(text, rect.w, |line| p.measure(font, line));
    let mut y = rect.y
        + if centred {
            ((rect.h - (lines.len() - 1) as f32 * line_advance - line_height) / 2.0).max(0.0)
        } else {
            0.0
        };
    for line in lines {
        if y + line_height > rect.y + rect.h {
            break;
        }
        let width = p.measure(font, &line);
        let x = rect.x
            + match style.align {
                MindNodeTextAlign::Left => 0.0,
                MindNodeTextAlign::Center => (rect.w - width) / 2.0,
                MindNodeTextAlign::Right => rect.w - width,
            };
        p.text(font, (x, y), &line, color);
        for (enabled, offset) in [
            (style.underline, font.size * 1.15),
            (style.strikethrough, font.size * 0.65),
        ] {
            if enabled {
                p.line(
                    (x, y + offset),
                    (x + width, y + offset),
                    (font.size / 14.0).max(0.5),
                    color,
                );
            }
        }
        y += line_advance;
    }
}

fn canvas_text_card_size(
    text: &str,
    line_advance: f32,
    measure: impl Fn(&str) -> f32,
) -> [f64; 2] {
    let width = text
        .split('\n')
        .map(|line| measure(line) + 16.0)
        .fold(112.0, f32::max)
        .min(176.0);
    let height = (canvas_text_lines(text, width - 16.0, measure).len() as f32 * line_advance
        + 8.0)
        .max(28.0);
    [width as f64, height as f64]
}

fn canvas_text_lines(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for character in paragraph.chars() {
            if !line.is_empty() && measure(&format!("{line}{character}")) > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push(character);
        }
        lines.push(line);
    }
    lines
}
