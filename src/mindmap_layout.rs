use crate::mindmap_render::{
    connection_endpoints, group_bounds, group_member_ids, node_half_height, node_half_width,
    node_min_half_size, paint_connection_with_end, summary_node,
    paint_line_end, patterned_line, patterned_polyline, with_node_half_size,
    NODE_HALF_HEIGHT, NODE_HALF_WIDTH,
};
use crate::model::{
    Document, MindMapGroup, MindMapGroupKind, MindMapLayout, MindMapLineEnd, MindMapLinePattern,
    MindMapLineStyle, MindMapLineWidth, MindNode,
};
use crate::obsidian_canvas::visible_segment;
use cpui::{Color, Painter, Rect};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_LEVEL_SPACING: f32 = 180.0;
const BRANCH_LEVEL_SPACING: f32 = 80.0;
const TABLE_COLUMN_WIDTH: f32 = 216.0;
const TABLE_ROW_HEIGHT: f32 = 64.0;

fn table_dimensions(nodes: &[MindNode]) -> (f32, f32) {
    nodes.iter().fold(
        (TABLE_COLUMN_WIDTH, TABLE_ROW_HEIGHT),
        |(width, height), node| {
            (
                width.max(node_half_width(node) * 2.0 + 24.0),
                height.max(node_half_height(node) * 2.0 + 12.0),
            )
        },
    )
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapTableStyle {
    #[default]
    Bordered,
    Rows,
    Bands,
    Header,
    Dashed,
    Plain,
}

impl MindMapTableStyle {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub const ALL: [Self; 6] = [
        Self::Bordered,
        Self::Rows,
        Self::Bands,
        Self::Header,
        Self::Dashed,
        Self::Plain,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bordered => "全边框",
            Self::Rows => "横线",
            Self::Bands => "间隔底色",
            Self::Header => "表头强调",
            Self::Dashed => "虚线",
            Self::Plain => "无边框",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct MindMapLayoutOptions {
    pub auto_balance: bool,
    pub compact: bool,
    pub align_siblings: bool,
    pub free_branches: bool,
    pub flexible_floating: bool,
}

impl Default for MindMapLayoutOptions {
    fn default() -> Self {
        Self {
            auto_balance: true,
            compact: false,
            align_siblings: false,
            free_branches: false,
            flexible_floating: false,
        }
    }
}

impl MindMapLayoutOptions {
    pub fn requires_rearrangement(self, structure: MindMapStructure) -> bool {
        structure != MindMapStructure::Logic
            || self.auto_balance
            || self.compact
            || self.align_siblings
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapStructure {
    MindMap,
    #[default]
    Logic,
    Bracket,
    Organisation,
    Tree,
    Timeline,
    Fishbone,
    TreeTable,
    Matrix,
    Grid,
}

impl MindMapStructure {
    pub const ALL: [Self; 10] = [
        Self::MindMap,
        Self::Logic,
        Self::Bracket,
        Self::Organisation,
        Self::Tree,
        Self::Timeline,
        Self::Fishbone,
        Self::TreeTable,
        Self::Matrix,
        Self::Grid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MindMap => "思维导图",
            Self::Logic => "逻辑图",
            Self::Bracket => "括号图",
            Self::Organisation => "组织结构图",
            Self::Tree => "树形图",
            Self::Timeline => "时间轴",
            Self::Fishbone => "鱼骨图",
            Self::TreeTable => "树型表格",
            Self::Matrix => "矩阵图",
            Self::Grid => "网格",
        }
    }

    pub fn is_table(self) -> bool {
        matches!(self, Self::TreeTable | Self::Matrix | Self::Grid)
    }

    pub fn half_size(self, node: &MindNode, nodes: &[MindNode]) -> (f32, f32) {
        if self.is_table() {
            let (width, height) = table_dimensions(nodes);
            (width / 2.0, height / 2.0)
        } else {
            (node_half_width(node), node_half_height(node))
        }
    }

    pub fn supports_layout(self, layout: MindMapLayout) -> bool {
        match self {
            Self::Logic | Self::Bracket => true,
            Self::Organisation | Self::Tree => layout == MindMapLayout::Down,
            Self::MindMap | Self::Timeline | Self::TreeTable | Self::Matrix | Self::Grid => {
                layout != MindMapLayout::Down
            }
            Self::Fishbone => layout == MindMapLayout::Left,
        }
    }

    pub fn default_layout(self) -> MindMapLayout {
        match self {
            Self::Organisation | Self::Tree => MindMapLayout::Down,
            Self::Fishbone => MindMapLayout::Left,
            _ => MindMapLayout::Right,
        }
    }
}

struct LayoutTree {
    index: usize,
    children: Vec<LayoutTree>,
}

fn node_growth(node: &MindNode, axis: usize) -> f32 {
    let minimum = node_min_half_size(node);
    if axis == 0 {
        (node_half_width(node) - minimum.0).max(0.0)
    } else {
        (node_half_height(node) - minimum.1).max(0.0)
    }
}

impl LayoutTree {
    fn collect(
        index: usize,
        nodes: &[MindNode],
        children: &BTreeMap<&str, Vec<usize>>,
        visited: &mut [bool],
    ) -> Self {
        visited[index] = true;
        let mut tree = Self {
            index,
            children: Vec::new(),
        };
        if let Some(children_indices) = children.get(nodes[index].id.as_str()) {
            for &child in children_indices {
                if !visited[child] {
                    tree.children
                        .push(Self::collect(child, nodes, children, visited));
                }
            }
        }
        tree
    }

    fn depth(&self) -> usize {
        self.children.iter().map(Self::depth).max().unwrap_or(0) + 1
    }

    fn translate(&self, nodes: &mut [MindNode], delta: [f32; 2]) {
        nodes[self.index].pos[0] += delta[0];
        nodes[self.index].pos[1] += delta[1];
        for child in &self.children {
            child.translate(nodes, delta);
        }
    }

    fn find(&self, index: usize) -> Option<&Self> {
        if self.index == index {
            Some(self)
        } else {
            self.children.iter().find_map(|child| child.find(index))
        }
    }

    fn resize_contour(
        &self,
        nodes: &[MindNode],
        axis: usize,
        depth: usize,
        previous_size: Option<(usize, (f32, f32))>,
        contour: &mut BTreeMap<usize, (f32, f32)>,
    ) {
        let node = &nodes[self.index];
        let half_size = if let Some((_, size)) = previous_size.filter(|(index, _)| *index == self.index) {
            if axis == 0 { size.0 } else { size.1 }
        } else if axis == 0 {
            node_half_width(node)
        } else {
            node_half_height(node)
        };
        let start = node.pos[axis] - half_size;
        let end = node.pos[axis] + half_size;
        contour.entry(depth)
            .and_modify(|bounds| {
                bounds.0 = bounds.0.min(start);
                bounds.1 = bounds.1.max(end);
            })
            .or_insert((start, end));
        for child in &self.children {
            child.resize_contour(nodes, axis, depth + 1, previous_size, contour);
        }
    }

    fn resize_separation(
        &self,
        next: &Self,
        nodes: &[MindNode],
        previous: &[MindNode],
        axis: usize,
        previous_size: (usize, (f32, f32)),
    ) -> f32 {
        let mut before = BTreeMap::new();
        let mut before_next = BTreeMap::new();
        let mut after = BTreeMap::new();
        let mut after_next = BTreeMap::new();
        self.resize_contour(previous, axis, 0, Some(previous_size), &mut before);
        next.resize_contour(previous, axis, 0, Some(previous_size), &mut before_next);
        self.resize_contour(nodes, axis, 0, None, &mut after);
        next.resize_contour(nodes, axis, 0, None, &mut after_next);
        after.iter().filter_map(|(depth, bounds)| {
            let next = after_next.get(depth)?;
            let gap = (before_next.get(depth)?.0 - before.get(depth)?.1).min(24.0);
            Some(bounds.1 + gap - next.0)
        }).fold(0.0, f32::max)
    }

    fn separate_resized_branch(
        &self,
        nodes: &mut [MindNode],
        previous: &[MindNode],
        index: usize,
        axis: usize,
        previous_half_size: (f32, f32),
    ) -> bool {
        if self.index == index {
            return true;
        }
        let Some(changed) = self.children.iter().position(|child| {
            child.separate_resized_branch(nodes, previous, index, axis, previous_half_size)
        }) else {
            return false;
        };
        let direction = |child: &Self| {
            (previous[child.index].pos[1 - axis] - previous[self.index].pos[1 - axis]).signum()
        };
        let side = direction(&self.children[changed]);
        let mut siblings: Vec<_> = self.children.iter()
            .filter(|child| direction(child) == side)
            .collect();
        siblings.sort_by(|a, b| previous[a.index].pos[axis].total_cmp(&previous[b.index].pos[axis]));
        let changed = siblings.iter().position(|child| child.find(index).is_some()).unwrap();
        for pair in siblings[changed..].windows(2) {
            let mut delta = [0.0; 2];
            delta[axis] = pair[0].resize_separation(
                pair[1], nodes, previous, axis, (index, previous_half_size),
            );
            pair[1].translate(nodes, delta);
        }
        for pair in siblings[..=changed].windows(2).rev() {
            let mut delta = [0.0; 2];
            delta[axis] = -pair[0].resize_separation(
                pair[1], nodes, previous, axis, (index, previous_half_size),
            );
            pair[0].translate(nodes, delta);
        }
        true
    }

    fn apply_layout_delta(
        &self,
        nodes: &mut [MindNode],
        before: &[MindNode],
        after: &[MindNode],
        anchor: [f32; 2],
    ) {
        for axis in 0..2 {
            nodes[self.index].pos[axis] +=
                after[self.index].pos[axis] - before[self.index].pos[axis] - anchor[axis];
        }
        for child in &self.children {
            child.apply_layout_delta(nodes, before, after, anchor);
        }
    }

    fn contour(
        &self,
        nodes: &[MindNode],
        axis: usize,
        direction: f32,
        depth: usize,
        contour: &mut BTreeMap<usize, (f32, f32)>,
    ) {
        let coordinate = nodes[self.index].pos[axis] * direction;
        let growth = node_growth(&nodes[self.index], axis);
        contour
            .entry(depth)
            .and_modify(|bounds| {
                bounds.0 = bounds.0.min(coordinate - growth);
                bounds.1 = bounds.1.max(coordinate + growth);
            })
            .or_insert((coordinate - growth, coordinate + growth));
        for child in &self.children {
            child.contour(nodes, axis, direction, depth + 1, contour);
        }
    }

    fn growth_bounds(&self, nodes: &[MindNode], axis: usize, direction: f32) -> (f32, f32) {
        let coordinate = nodes[self.index].pos[axis] * direction;
        let growth = node_growth(&nodes[self.index], axis);
        self.children.iter().fold(
            (coordinate - growth, coordinate + growth),
            |bounds, child| {
                let next = child.growth_bounds(nodes, axis, direction);
                (bounds.0.min(next.0), bounds.1.max(next.1))
            },
        )
    }

    fn arrange_children(
        &self,
        nodes: &mut [MindNode],
        axis: usize,
        direction: f32,
        spacing: f32,
        options: MindMapLayoutOptions,
    ) {
        if options.compact {
            let mut occupied = BTreeMap::<usize, (f32, f32)>::new();
            let mut first_edge = None;
            for child in &self.children {
                let mut contour = BTreeMap::new();
                child.contour(nodes, axis, direction, 0, &mut contour);
                let edge = contour
                    .values()
                    .map(|bounds| bounds.0)
                    .fold(f32::INFINITY, f32::min);
                let minimum = *first_edge.get_or_insert(edge);
                let shift = contour
                    .iter()
                    .filter_map(|(depth, bounds)| {
                        occupied
                            .get(depth)
                            .map(|previous| previous.1 + spacing - bounds.0)
                    })
                    .reduce(f32::max)
                    .unwrap_or(0.0)
                    .max(minimum - edge);
                let mut delta = [0.0; 2];
                delta[axis] = shift * direction;
                child.translate(nodes, delta);
                for (depth, bounds) in contour {
                    occupied
                        .entry(depth)
                        .and_modify(|previous| {
                            previous.0 = previous.0.min(bounds.0 + shift);
                            previous.1 = previous.1.max(bounds.1 + shift);
                        })
                        .or_insert((bounds.0 + shift, bounds.1 + shift));
                }
            }
        }
        if options.align_siblings && self.children.len() > 1 {
            let bounds: Vec<_> = self
                .children
                .iter()
                .map(|child| {
                    let centre = nodes[child.index].pos[axis] * direction;
                    let (start, end) = child.growth_bounds(nodes, axis, direction);
                    (centre, start, end)
                })
                .collect();
            let gap = bounds
                .windows(2)
                .map(|pair| pair[0].2 - pair[0].0 + pair[1].0 - pair[1].1 + spacing)
                .fold(spacing, f32::max);
            for (index, child) in self.children.iter().enumerate() {
                let mut delta = [0.0; 2];
                delta[axis] =
                    (bounds[0].0 + index as f32 * gap - bounds[index].0) * direction;
                child.translate(nodes, delta);
            }
        }
    }

    fn apply_offsets(&self, nodes: &mut [MindNode], inherited: [f32; 2]) {
        let own = nodes[self.index]
            .layout_offset
            .filter(|offset| offset.iter().all(|coordinate| coordinate.is_finite()))
            .unwrap_or_default();
        let offset = [inherited[0] + own[0], inherited[1] + own[1]];
        nodes[self.index].pos[0] += offset[0];
        nodes[self.index].pos[1] += offset[1];
        for child in &self.children {
            child.apply_offsets(nodes, offset);
        }
    }

    fn place_hierarchy(
        &self,
        nodes: &mut [MindNode],
        distance: f32,
        cursor: &mut f32,
        layout: MindMapLayout,
        structure: MindMapStructure,
        options: MindMapLayoutOptions,
    ) -> f32 {
        let (column_width, row_height) = if structure.is_table() {
            table_dimensions(nodes)
        } else {
            (TABLE_COLUMN_WIDTH, TABLE_ROW_HEIGHT)
        };
        let spacing = if options.compact && structure != MindMapStructure::TreeTable {
            if layout == MindMapLayout::Down {
                NODE_HALF_WIDTH * 2.0 + 24.0
            } else {
                NODE_HALF_HEIGHT * 2.0 + 24.0
            }
        } else {
            match structure {
                MindMapStructure::Logic if options.align_siblings && layout == MindMapLayout::Down => {
                    NODE_HALF_WIDTH * 2.0 + 24.0
                }
                MindMapStructure::Logic => 105.0,
                MindMapStructure::Bracket if layout != MindMapLayout::Down => 80.0,
                MindMapStructure::TreeTable => row_height,
                _ => 220.0,
            }
        };
        let level_spacing = if options.compact && structure != MindMapStructure::TreeTable {
            if layout == MindMapLayout::Down {
                NODE_HALF_HEIGHT * 2.0 + 40.0
            } else {
                NODE_HALF_WIDTH * 2.0 + 40.0
            }
        } else {
            match structure {
                MindMapStructure::Organisation => 108.0,
                MindMapStructure::Tree => 92.0,
                MindMapStructure::TreeTable => column_width,
                _ => DEFAULT_LEVEL_SPACING,
            }
        };
        let level_axis = usize::from(layout == MindMapLayout::Down);
        let cross_axis = 1 - level_axis;
        let next_distance = distance + level_spacing
            + if structure == MindMapStructure::TreeTable {
                0.0
            } else {
                node_growth(&nodes[self.index], level_axis)
                    + self.children.iter()
                        .map(|child| node_growth(&nodes[child.index], level_axis))
                        .fold(0.0, f32::max)
            };
        let growth = if structure == MindMapStructure::TreeTable {
            0.0
        } else {
            node_growth(&nodes[self.index], cross_axis)
        };
        let start = *cursor;
        let mut centres: Vec<_> = self
            .children
            .iter()
            .map(|child| {
                child.place_hierarchy(nodes, next_distance, cursor, layout, structure, options)
            })
            .collect();
        if structure != MindMapStructure::TreeTable
            && (options.compact || options.align_siblings)
            && !self.children.is_empty()
        {
            let axis = usize::from(layout != MindMapLayout::Down);
            self.arrange_children(nodes, axis, 1.0, spacing, options);
            centres = self
                .children
                .iter()
                .map(|child| nodes[child.index].pos[axis])
                .collect();
            *cursor = self
                .children
                .iter()
                .map(|child| child.growth_bounds(nodes, axis, 1.0).1)
                .fold(start, f32::max)
                + spacing;
        }
        let mut cross = if let Some(&first) = centres.first() {
            let last = centres.last().copied().unwrap_or(first);
            if structure == MindMapStructure::TreeTable {
                (start + *cursor - spacing) / 2.0
            } else if !options.auto_balance || structure == MindMapStructure::Tree {
                first
            } else {
                (first + last) / 2.0
            }
        } else {
            *cursor += spacing + growth * 2.0;
            start + growth
        };
        if !centres.is_empty() && growth > 0.0 {
            let shift = (start + growth - cross).max(0.0);
            if shift > 0.0 {
                let mut delta = [0.0; 2];
                delta[cross_axis] = shift;
                for child in &self.children {
                    child.translate(nodes, delta);
                }
                cross += shift;
                *cursor += shift;
            }
            *cursor = (*cursor).max(cross + spacing + growth);
        }
        nodes[self.index].pos = match layout {
            MindMapLayout::Down => [cross, distance],
            MindMapLayout::Right => [distance, cross],
            MindMapLayout::Left => [-distance, cross],
        };
        cross
    }

    fn place_branch(
        &self,
        nodes: &mut [MindNode],
        cursor: &mut f32,
        distance: f32,
        baseline: f32,
        direction: (f32, f32),
        options: MindMapLayoutOptions,
    ) -> f32 {
        let spacing = if options.compact {
            NODE_HALF_WIDTH * 2.0 + 24.0
        } else {
            220.0
        };
        let next_distance = distance
            + if options.compact {
                NODE_HALF_HEIGHT * 2.0 + 24.0
            } else {
                BRANCH_LEVEL_SPACING
            }
            + node_growth(&nodes[self.index], 1)
            + self.children.iter()
                .map(|child| node_growth(&nodes[child.index], 1))
                .fold(0.0, f32::max);
        let growth = node_growth(&nodes[self.index], 0);
        let first = *cursor;
        let mut centres: Vec<_> = self
            .children
            .iter()
            .map(|child| child.place_branch(nodes, cursor, next_distance, baseline, direction, options))
            .collect();
        if (options.compact || options.align_siblings) && !self.children.is_empty() {
            self.arrange_children(nodes, 0, direction.0, spacing, options);
            centres = self
                .children
                .iter()
                .map(|child| nodes[child.index].pos[0] * direction.0)
                .collect();
            *cursor = self
                .children
                .iter()
                .map(|child| child.growth_bounds(nodes, 0, direction.0).1)
                .fold(first, f32::max)
                + spacing;
        }
        let mut x = if let Some(&first) = centres.first() {
            if options.auto_balance {
                (first + centres.last().copied().unwrap_or(first)) / 2.0
            } else {
                first
            }
        } else {
            *cursor += spacing + growth * 2.0;
            first + growth
        };
        if !centres.is_empty() && growth > 0.0 {
            let shift = (first + growth - x).max(0.0);
            if shift > 0.0 {
                for child in &self.children {
                    child.translate(nodes, [shift * direction.0, 0.0]);
                }
                x += shift;
                *cursor += shift;
            }
            *cursor = (*cursor).max(x + spacing + growth);
        }
        nodes[self.index].pos = [
            x * direction.0,
            baseline + direction.1 * distance,
        ];
        x
    }

    fn place_column(&self, nodes: &mut [MindNode], x: f32, row: &mut f32) {
        nodes[self.index].pos = [x, *row];
        *row += table_dimensions(nodes).1;
        for child in &self.children {
            child.place_column(nodes, x, row);
        }
    }

    fn bounds(&self, nodes: &[MindNode]) -> (f32, f32, f32, f32) {
        let [x, y] = nodes[self.index].pos;
        self.children.iter().fold((x, y, x, y), |bounds, child| {
            let next = child.bounds(nodes);
            (
                bounds.0.min(next.0),
                bounds.1.min(next.1),
                bounds.2.max(next.2),
                bounds.3.max(next.3),
            )
        })
    }

    fn table_cells(
        &self,
        nodes: &[MindNode],
        far_edge: f32,
        leftward: bool,
        cells: &mut Vec<(Rect, bool)>,
    ) {
        let (column_width, row_height) = table_dimensions(nodes);
        let [x, _] = nodes[self.index].pos;
        let (_, top, _, bottom) = self.bounds(nodes);
        let (left, right) = if self.children.is_empty() {
            if leftward {
                (far_edge, x + column_width / 2.0)
            } else {
                (x - column_width / 2.0, far_edge)
            }
        } else {
            (x - column_width / 2.0, x + column_width / 2.0)
        };
        cells.push((
            Rect::new(
                left,
                top - row_height / 2.0,
                (right - left).max(column_width),
                bottom - top + row_height,
            ),
            !self.children.is_empty(),
        ));
        for child in &self.children {
            child.table_cells(nodes, far_edge, leftward, cells);
        }
    }
}

fn layout_forest(nodes: &[MindNode]) -> Vec<LayoutTree> {
    let mut children = BTreeMap::<&str, Vec<usize>>::new();
    let mut roots = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if let Some(parent) = node
            .parent
            .as_deref()
            .filter(|parent| nodes.iter().any(|candidate| candidate.id == *parent))
        {
            children.entry(parent).or_default().push(index);
        } else {
            roots.push(index);
        }
    }
    let mut visited = vec![false; nodes.len()];
    let mut forest = Vec::new();
    for index in roots.into_iter().chain(0..nodes.len()) {
        if !visited[index] {
            forest.push(LayoutTree::collect(index, nodes, &children, &mut visited));
        }
    }
    forest
}

pub fn arrange_mindmap(nodes: &mut [MindNode], layout: MindMapLayout, structure: MindMapStructure) {
    arrange_mindmap_with_options(nodes, layout, structure, MindMapLayoutOptions::default());
}

fn summary_branch_ids(nodes: &[MindNode], groups: &[MindMapGroup]) -> BTreeSet<String> {
    let mut ids: BTreeSet<_> = groups.iter()
        .filter(|group| group.kind == MindMapGroupKind::Summary)
        .map(|group| group.id.clone())
        .collect();
    loop {
        let count = ids.len();
        for node in nodes {
            if node.parent.as_ref().is_some_and(|parent| ids.contains(parent)) {
                ids.insert(node.id.clone());
            }
        }
        if ids.len() == count {
            return ids;
        }
    }
}

pub fn arrange_mindmap_with_groups(
    nodes: &mut [MindNode],
    groups: &[MindMapGroup],
    layout: MindMapLayout,
    structure: MindMapStructure,
    options: MindMapLayoutOptions,
) {
    let summary_ids = summary_branch_ids(nodes, groups);
    if summary_ids.is_empty() {
        arrange_mindmap_with_options(nodes, layout, structure, options);
        return;
    }
    let mut main: Vec<_> = nodes.iter()
        .filter(|node| !summary_ids.contains(&node.id))
        .cloned()
        .collect();
    arrange_mindmap_with_options(&mut main, layout, structure, options);
    for arranged in main {
        if let Some(node) = nodes.iter_mut().find(|node| node.id == arranged.id) {
            node.pos = arranged.pos;
        }
    }
    arrange_summary_branches(nodes, groups, layout, options);
}

pub fn arrange_summary_branches(
    nodes: &mut [MindNode],
    groups: &[MindMapGroup],
    layout: MindMapLayout,
    options: MindMapLayoutOptions,
) {
    let mut pending: Vec<_> = groups.iter()
        .filter(|group| group.kind == MindMapGroupKind::Summary)
        .collect();
    let mut placed = BTreeSet::new();
    while !pending.is_empty() {
        let Some(index) = pending.iter().position(|group| {
            let mut ancestors: BTreeSet<_> = group.node_ids.iter().cloned().collect();
            loop {
                let count = ancestors.len();
                for node in nodes.iter() {
                    if ancestors.contains(&node.id) {
                        if let Some(parent) = &node.parent {
                            ancestors.insert(parent.clone());
                        }
                    }
                }
                if ancestors.len() == count {
                    break;
                }
            }
            !pending.iter().any(|other| {
                other.id != group.id && ancestors.contains(&other.id)
                    && !placed.contains(&other.id)
            })
        }) else {
            break;
        };
        let group = pending.remove(index);
        placed.insert(group.id.clone());
        let Some(anchor) = summary_node(group, nodes, layout) else {
            continue;
        };
        let mut ids = BTreeSet::from([group.id.clone()]);
        loop {
            let count = ids.len();
            for node in nodes.iter() {
                if node.parent.as_ref().is_some_and(|parent| ids.contains(parent)) {
                    ids.insert(node.id.clone());
                }
            }
            if ids.len() == count {
                break;
            }
        }
        let mut branch = vec![MindNode { parent: None, ..anchor.clone() }];
        branch.extend(nodes.iter().filter(|node| ids.contains(&node.id)).cloned());
        with_node_half_size(&branch[0].clone(), (70.0, 20.0), || {
            arrange_mindmap_with_options(
                &mut branch, layout, MindMapStructure::Logic,
                MindMapLayoutOptions { flexible_floating: false, ..options },
            );
        });
        let delta = [anchor.pos[0] - branch[0].pos[0], anchor.pos[1] - branch[0].pos[1]];
        for arranged in branch.into_iter().skip(1) {
            if let Some(node) = nodes.iter_mut().find(|node| node.id == arranged.id) {
                node.pos = [arranged.pos[0] + delta[0], arranged.pos[1] + delta[1]];
            }
        }
        let mut protected = group_member_ids(group, nodes);
        protected.extend(ids.iter().cloned());
        loop {
            let count = protected.len();
            for node in nodes.iter() {
                if protected.contains(&node.id) {
                    if let Some(parent) = &node.parent {
                        protected.insert(parent.clone());
                    }
                }
            }
            if count == protected.len() {
                break;
            }
        }
        let mut occupied: Vec<_> = nodes.iter().filter(|node| ids.contains(&node.id))
            .map(|node| Rect::new(
                node.pos[0] - node_half_width(node), node.pos[1] - node_half_height(node),
                node_half_width(node) * 2.0, node_half_height(node) * 2.0,
            )).collect();
        occupied.extend(group_bounds(group, nodes, layout));
        let axis = usize::from(layout != MindMapLayout::Down);
        let forest = layout_forest(nodes);
        for index in 0..nodes.len() {
            if protected.contains(&nodes[index].id) {
                continue;
            }
            let Some(tree) = forest.iter().find_map(|tree| tree.find(index)) else {
                continue;
            };
            if nodes.iter().enumerate().any(|(candidate, node)| {
                protected.contains(&node.id) && tree.find(candidate).is_some()
            }) {
                continue;
            }
            let (left, top, right, bottom) = tree.bounds(nodes);
            let bounds = Rect::new(left, top, right - left, bottom - top);
            let conflicts: Vec<_> = occupied.iter().filter(|other| {
                bounds.x < other.right() + 24.0 && bounds.right() > other.x - 24.0
                    && bounds.y < other.bottom() + 24.0 && bounds.bottom() > other.y - 24.0
            }).collect();
            if conflicts.is_empty() {
                continue;
            }
            let forward = nodes[index].pos[axis] >= anchor.pos[axis];
            let shift = conflicts.into_iter().map(|other| {
                match (axis, forward) {
                    (0, true) => other.right() + 32.0 - bounds.x,
                    (0, false) => other.x - 32.0 - bounds.right(),
                    (_, true) => other.bottom() + 32.0 - bounds.y,
                    (_, false) => other.y - 32.0 - bounds.bottom(),
                }
            }).reduce(|a, b| if forward { a.max(b) } else { a.min(b) }).unwrap_or(0.0);
            let mut delta = [0.0; 2];
            delta[axis] = shift;
            tree.translate(nodes, delta);
        }
    }
}

pub fn resize_mindmap_node(
    nodes: &mut [MindNode],
    previous_node: &MindNode,
    previous_half_size: (f32, f32),
    layout: MindMapLayout,
    structure: MindMapStructure,
    options: MindMapLayoutOptions,
) {
    let Some(index) = nodes.iter().position(|node| node.id == previous_node.id) else {
        return;
    };
    let growth = [
        node_half_width(&nodes[index]) - previous_half_size.0,
        node_half_height(&nodes[index]) - previous_half_size.1,
    ];
    let mut previous = nodes.to_vec();
    previous[index] = previous_node.clone();
    let forest = layout_forest(nodes);
    if structure.is_table() {
        let mut before = previous;
        let mut after = nodes.to_vec();
        with_node_half_size(previous_node, previous_half_size, || {
            arrange_mindmap_with_options(&mut before, layout, structure, options);
        });
        arrange_mindmap_with_options(&mut after, layout, structure, options);
        for tree in &forest {
            let root = tree.index;
            let anchor = [
                after[root].pos[0] - before[root].pos[0],
                after[root].pos[1] - before[root].pos[1],
            ];
            tree.apply_layout_delta(nodes, &before, &after, anchor);
        }
        return;
    }
    let Some(tree) = forest.iter().find(|tree| tree.find(index).is_some()) else {
        return;
    };
    let resized = tree.find(index).unwrap();
    let level_axis = match structure {
        MindMapStructure::Organisation | MindMapStructure::Tree
        | MindMapStructure::Timeline | MindMapStructure::Fishbone => 1,
        _ => usize::from(layout == MindMapLayout::Down),
    };
    let direction = |from: usize, to: usize, axis: usize| {
        let distance = previous[to].pos[axis] - previous[from].pos[axis];
        if distance == 0.0 {
            if axis == 0 && layout == MindMapLayout::Left { -1.0 } else { 1.0 }
        } else {
            distance.signum()
        }
    };
    if let Some(parent) = previous_node.parent.as_ref()
        .and_then(|id| previous.iter().position(|node| &node.id == id))
    {
        let mut delta = [0.0; 2];
        delta[level_axis] = growth[level_axis] * direction(parent, index, level_axis);
        resized.translate(nodes, delta);
        for child in &resized.children {
            child.translate(nodes, delta);
        }
    } else {
        for child in &resized.children {
            let mut delta = [0.0; 2];
            delta[level_axis] = growth[level_axis] * direction(index, child.index, level_axis);
            if matches!(structure, MindMapStructure::Timeline | MindMapStructure::Fishbone) {
                delta[0] = growth[0] * direction(index, child.index, 0);
            }
            child.translate(nodes, delta);
        }
    }
    tree.separate_resized_branch(nodes, &previous, index, 1 - level_axis, previous_half_size);
}

pub fn arrange_mindmap_with_options(
    nodes: &mut [MindNode],
    layout: MindMapLayout,
    structure: MindMapStructure,
    options: MindMapLayoutOptions,
) {
    let (column_width, row_height) = if structure.is_table() {
        table_dimensions(nodes)
    } else {
        (TABLE_COLUMN_WIDTH, TABLE_ROW_HEIGHT)
    };
    let mut forest = layout_forest(nodes);
    let floating_positions: Vec<_> = forest
        .iter()
        .map(|tree| nodes[tree.index].pos)
        .collect();
    let mut cursor = 0.0;
    match structure {
        MindMapStructure::MindMap => {
            let mut directions = [MindMapLayout::Right, MindMapLayout::Left];
            if layout == MindMapLayout::Left {
                directions.reverse();
            }
            for tree in &mut forest {
                let mut branches = [Vec::new(), Vec::new()];
                for (index, child) in tree.children.drain(..).enumerate() {
                    branches[index % 2].push(child);
                }
                for (direction, children) in directions.into_iter().zip(branches) {
                    let side = LayoutTree {
                        index: tree.index,
                        children,
                    };
                    let mut row = 0.0;
                    let centre = side.place_hierarchy(
                        nodes, 0.0, &mut row, direction, MindMapStructure::Logic, options,
                    );
                    side.translate(nodes, [0.0, -centre]);
                    tree.children.extend(side.children);
                }
                let (_, top, _, bottom) = tree.bounds(nodes);
                let offset = if cursor == 0.0 { 0.0 } else { cursor - top };
                if offset != 0.0 {
                    tree.translate(nodes, [0.0, offset]);
                }
                cursor = bottom + offset + 100.0;
            }
        }
        MindMapStructure::Logic
        | MindMapStructure::Bracket
        | MindMapStructure::Organisation
        | MindMapStructure::Tree
        | MindMapStructure::TreeTable => {
            let direction = match structure {
                MindMapStructure::Organisation | MindMapStructure::Tree => MindMapLayout::Down,
                MindMapStructure::TreeTable if layout == MindMapLayout::Down => {
                    MindMapLayout::Right
                }
                _ => layout,
            };
            for tree in &forest {
                if cursor > 0.0 {
                    cursor += 100.0;
                }
                tree.place_hierarchy(nodes, 0.0, &mut cursor, direction, structure, options);
            }
        }
        MindMapStructure::Timeline | MindMapStructure::Fishbone => {
            let height = forest.iter().map(LayoutTree::depth).max().unwrap_or(1) as f32
                * if options.compact { 64.0 } else { BRANCH_LEVEL_SPACING }
                + 60.0;
            let direction =
                if structure == MindMapStructure::Fishbone || layout == MindMapLayout::Left {
                    -1.0
                } else {
                    1.0
                };
            for tree in &forest {
                nodes[tree.index].pos = [0.0, cursor];
                let mut column = 260.0 + node_growth(&nodes[tree.index], 0);
                for (index, child) in tree.children.iter().enumerate() {
                    let mut branch_cursor = column;
                    let distance = if options.compact {
                        24.0 + NODE_HALF_HEIGHT * 2.0 + 24.0
                    } else {
                        30.0 + BRANCH_LEVEL_SPACING
                    } + node_growth(&nodes[tree.index], 1)
                        + node_growth(&nodes[child.index], 1);
                    child.place_branch(
                        nodes,
                        &mut branch_cursor,
                        distance,
                        cursor,
                        (direction, if index % 2 == 0 { -1.0 } else { 1.0 }),
                        options,
                    );
                    column = if options.compact || options.align_siblings {
                        child.growth_bounds(nodes, 0, direction).1
                            + if options.compact {
                                NODE_HALF_WIDTH * 2.0 + 24.0
                            } else {
                                220.0
                            }
                            + 80.0
                    } else {
                        branch_cursor + 80.0
                    };
                }
                if options.align_siblings {
                    tree.arrange_children(
                        nodes,
                        0,
                        direction,
                        if options.compact {
                            NODE_HALF_WIDTH * 2.0 + 24.0
                        } else {
                            220.0
                        },
                        options,
                    );
                }
                let (top, bottom) = tree.growth_bounds(nodes, 1, 1.0);
                cursor += (height * 2.0).max(bottom - top) + 100.0;
            }
        }
        MindMapStructure::Grid => {
            let direction = if layout == MindMapLayout::Left {
                MindMapLayout::Left
            } else {
                MindMapLayout::Right
            };
            for tree in &forest {
                nodes[tree.index].pos = [0.0, cursor];
                cursor += row_height;
                let half_span = tree.depth().saturating_sub(2) as f32 * column_width / 2.0;
                let x = if direction == MindMapLayout::Left { half_span } else { -half_span };
                for child in &tree.children {
                    child.place_hierarchy(
                        nodes, 0.0, &mut cursor, direction, MindMapStructure::TreeTable, options,
                    );
                    child.translate(nodes, [x, 0.0]);
                }
                cursor += 100.0;
            }
        }
        MindMapStructure::Matrix => {
            let direction = if layout == MindMapLayout::Left {
                -1.0
            } else {
                1.0
            };
            for tree in &forest {
                nodes[tree.index].pos = [
                    tree.children.len().saturating_sub(1) as f32 * column_width / 2.0
                        * direction,
                    cursor,
                ];
                let mut bottom = cursor + row_height;
                for (index, child) in tree.children.iter().enumerate() {
                    let mut row = cursor + row_height;
                    child.place_column(
                        nodes,
                        index as f32 * column_width * direction,
                        &mut row,
                    );
                    bottom = bottom.max(row);
                }
                cursor = bottom + 100.0;
            }
        }
    }
    if options.free_branches {
        for tree in &forest {
            tree.apply_offsets(nodes, [0.0; 2]);
        }
    }
    if options.flexible_floating {
        for (tree, previous) in forest.iter().zip(floating_positions).skip(1) {
            if previous.iter().all(|coordinate| coordinate.is_finite()) {
                let arranged = nodes[tree.index].pos;
                tree.translate(nodes, [previous[0] - arranged[0], previous[1] - arranged[1]]);
            }
        }
    }
}

fn structure_cells(
    nodes: &[MindNode],
    layout: MindMapLayout,
    structure: MindMapStructure,
) -> Vec<(Rect, bool)> {
    let mut cells = Vec::new();
    if !structure.is_table() {
        return cells;
    }
    let (column_width, row_height) = table_dimensions(nodes);
    for tree in layout_forest(nodes) {
        let (left, top, right, bottom) = tree.bounds(nodes);
        let left = left - column_width / 2.0;
        let right = right + column_width / 2.0;
        match structure {
            MindMapStructure::TreeTable | MindMapStructure::Grid => {
                let leftward = layout == MindMapLayout::Left;
                let far_edge = if leftward { left } else { right };
                let rows = if structure == MindMapStructure::Grid {
                    tree.children.as_slice()
                } else {
                    std::slice::from_ref(&tree)
                };
                for row in rows {
                    row.table_cells(nodes, far_edge, leftward, &mut cells);
                }
            }
            MindMapStructure::Matrix => {
                let header_bottom = top + row_height / 2.0;
                cells.push((
                    Rect::new(
                        left,
                        top - row_height / 2.0,
                        right - left,
                        row_height,
                    ),
                    true,
                ));
                if tree.children.is_empty() {
                    continue;
                }
                for child in &tree.children {
                    let x = nodes[child.index].pos[0] - column_width / 2.0;
                    let mut y = header_bottom;
                    while y < bottom + row_height / 2.0 - f32::EPSILON {
                        cells.push((
                            Rect::new(
                                x,
                                y,
                                column_width,
                                row_height.min(bottom + row_height / 2.0 - y),
                            ),
                            y == header_bottom,
                        ));
                        y += row_height;
                    }
                }
            }
            _ => {}
        }
    }
    cells
}

pub fn paint_structure_grid(
    painter: &mut Painter<'_>,
    nodes: &[MindNode],
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    structure: MindMapStructure,
    table_style: MindMapTableStyle,
    color: Color,
) {
    if !structure.is_table() || table_style == MindMapTableStyle::Plain {
        return;
    }
    let width = zoom.max(0.75);
    let shade = color.mix(painter.theme().foreground, 0.4);
    let row_height = table_dimensions(nodes).1;
    for (world, header) in structure_cells(nodes, layout, structure) {
        let rect = Rect::new(
            origin.0 + world.x * zoom,
            origin.1 + world.y * zoom,
            world.w * zoom,
            world.h * zoom,
        );
        if table_style == MindMapTableStyle::Bands {
            let alternate = (world.y / row_height).floor().rem_euclid(2.0) == 0.0;
            painter.rounded(rect, 0.0, shade.alpha(if alternate { 0.16 } else { 0.04 }));
            continue;
        }
        if table_style == MindMapTableStyle::Header {
            if header {
                painter.rounded(rect, 0.0, shade.alpha(0.26));
            }
            painter.line(
                (rect.x, rect.bottom()),
                (rect.right(), rect.bottom()),
                if header { width * 2.0 } else { width },
                shade.alpha(if header { 0.8 } else { 0.25 }),
            );
            continue;
        }
        if header && table_style == MindMapTableStyle::Bordered {
            painter.rounded(rect, 0.0, color.alpha(0.06));
        }
        let pattern = if table_style == MindMapTableStyle::Dashed {
            MindMapLinePattern::Dashed
        } else {
            MindMapLinePattern::Solid
        };
        let mut edge = |from, to| {
            patterned_line(painter, from, to, width, color.alpha(0.6), pattern);
        };
        for y in [rect.y, rect.bottom()] {
            edge((rect.x, y), (rect.right(), y));
        }
        if table_style != MindMapTableStyle::Rows {
            for x in [rect.x, rect.right()] {
                edge((x, rect.y), (x, rect.bottom()));
            }
        }
    }
}

fn connection_layout(
    structure: MindMapStructure,
    layout: MindMapLayout,
    parent: &MindNode,
    child: &MindNode,
) -> MindMapLayout {
    match structure {
        MindMapStructure::MindMap if child.pos[0] < parent.pos[0] => MindMapLayout::Left,
        MindMapStructure::MindMap => MindMapLayout::Right,
        _ => layout,
    }
}

fn branch_axes((x, y): (f32, f32), layout: MindMapLayout) -> (f32, f32) {
    match layout {
        MindMapLayout::Right => (x, y),
        MindMapLayout::Left => (-x, y),
        MindMapLayout::Down => (y, x),
    }
}

struct RightAngleBranches {
    layout: MindMapLayout,
    from: (f32, f32),
    gap: f32,
    targets: Vec<(f32, f32)>,
    color: Color,
}

impl RightAngleBranches {
    fn paint(
        &self,
        painter: &mut Painter<'_>,
        width: f32,
        pattern: MindMapLinePattern,
        end: MindMapLineEnd,
    ) {
        let point = |x, y| branch_axes((x, y), self.layout);
        let (x, y) = self.from;
        let clearance = match end {
            MindMapLineEnd::None => 0.0,
            MindMapLineEnd::Bar => 2.0,
            MindMapLineEnd::Square | MindMapLineEnd::ReverseTriangle => 5.0,
            MindMapLineEnd::Circle => 6.0,
            MindMapLineEnd::Triangle | MindMapLineEnd::Diamond => 7.0,
            MindMapLineEnd::ReverseArrow => 11.0,
            _ => 8.0,
        };
        let rail = x + (self.gap - clearance * width).clamp(self.gap * 0.25, self.gap * 0.5);
        let from = point(x, y);
        let bend = point(rail, y);
        if pattern == MindMapLinePattern::Solid {
            let (low, high) = self.targets.iter().fold((y, y), |(low, high), &(_, cross)| {
                (low.min(cross), high.max(cross))
            });
            painter.line(from, bend, width, self.color);
            if low < high {
                painter.line(point(rail, low), point(rail, high), width, self.color);
            }
        }
        for &(along, cross) in &self.targets {
            let start = point(rail, cross);
            let to = point(along, cross);
            if pattern == MindMapLinePattern::Solid {
                painter.line(start, to, width, self.color);
            } else {
                patterned_polyline(painter, &[from, bend, start, to], width, self.color, pattern);
            }
            if end != MindMapLineEnd::None {
                let size = width.min((along - rail) / clearance);
                paint_line_end(painter, start, to, size, self.color, end);
            }
        }
    }
}

pub fn paint_mindmap_connections(
    painter: &mut Painter<'_>,
    document: &Document,
    origin: (f32, f32),
    zoom: f32,
) {
    let structure = document.mind_structure;
    let pattern = document.mind_line_pattern;
    if structure.is_table() || pattern == MindMapLinePattern::None {
        return;
    }
    let (w, h) = painter.size();
    let theme = *painter.theme();
    let center = |node: &MindNode| (origin.0 + node.pos[0] * zoom, origin.1 + node.pos[1] * zoom);
    let width = document.mind_line_width.width();
    let shared = document.mind_line_style == MindMapLineStyle::RightAngle
        && matches!(structure, MindMapStructure::Logic | MindMapStructure::MindMap);
    let nodes: BTreeMap<_, _> = document
        .mind_nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let summaries: BTreeMap<_, _> = document.mind_groups.iter()
        .filter_map(|group| summary_node(group, &document.mind_nodes, document.mind_layout))
        .map(|node| (node.id.clone(), node))
        .collect();
    let mut branches = BTreeMap::new();
    for child in &document.mind_nodes {
        let Some(&parent) = child.parent.as_deref().and_then(|id| nodes.get(id)) else {
            if let Some(parent) = child.parent.as_ref().and_then(|id| summaries.get(id)) {
                with_node_half_size(parent, (70.0, 20.0), || {
                    paint_structure_connection_with_end(
                        painter, (parent, child), origin, zoom, document.mind_layout,
                        MindMapStructure::Logic, document.mind_line_style, pattern, width,
                        document.mind_connection_color(child, theme), document.mind_line_end,
                    );
                });
            }
            continue;
        };
        let visible = visible_segment(center(parent), center(child), w, h);
        if shared {
            let layout = connection_layout(structure, document.mind_layout, parent, child);
            let (from, to) = connection_endpoints((parent, child), origin, zoom, layout);
            let from = branch_axes(from, layout);
            let to = branch_axes(to, layout);
            let gap = to.0 - from.0;
            if gap > 0.0 {
                let key = (parent.id.as_str(), layout == MindMapLayout::Left);
                let group = branches.entry(key).or_insert_with(|| RightAngleBranches {
                    layout,
                    from,
                    gap,
                    targets: Vec::new(),
                    color: document.mind_connection_color(child, theme),
                });
                group.gap = group.gap.min(gap);
                if visible {
                    group.targets.push(to);
                }
                continue;
            }
        }
        if visible {
            paint_structure_connection_with_end(
                painter,
                (parent, child),
                origin,
                zoom,
                document.mind_layout,
                structure,
                document.mind_line_style,
                pattern,
                width,
                document.mind_connection_color(child, theme),
                document.mind_line_end,
            );
        }
    }
    for group in branches.values().filter(|group| !group.targets.is_empty()) {
        group.paint(painter, width * zoom, pattern, document.mind_line_end);
    }
}

pub fn paint_structure_connection(
    painter: &mut Painter<'_>,
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    structure: MindMapStructure,
    style: MindMapLineStyle,
    color: Color,
) {
    paint_structure_connection_with_pattern(
        painter,
        nodes,
        origin,
        zoom,
        layout,
        structure,
        style,
        MindMapLinePattern::Solid,
        MindMapLineWidth::default().width(),
        color,
    );
}

pub fn paint_structure_connection_with_pattern(
    painter: &mut Painter<'_>,
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    structure: MindMapStructure,
    style: MindMapLineStyle,
    pattern: MindMapLinePattern,
    width: f32,
    color: Color,
) {
    paint_structure_connection_with_end(
        painter,
        nodes,
        origin,
        zoom,
        layout,
        structure,
        style,
        pattern,
        width,
        color,
        MindMapLineEnd::None,
    );
}

pub fn paint_structure_connection_with_end(
    painter: &mut Painter<'_>,
    nodes: (&MindNode, &MindNode),
    origin: (f32, f32),
    zoom: f32,
    layout: MindMapLayout,
    structure: MindMapStructure,
    style: MindMapLineStyle,
    pattern: MindMapLinePattern,
    width: f32,
    color: Color,
    end: MindMapLineEnd,
) {
    if pattern == MindMapLinePattern::None || structure.is_table() {
        return;
    }
    let (parent, child) = nodes;
    if matches!(structure, MindMapStructure::MindMap | MindMapStructure::Logic)
        || matches!(
            style,
            MindMapLineStyle::Straight
                | MindMapLineStyle::Rounded
                | MindMapLineStyle::Brace
                | MindMapLineStyle::Angled
                | MindMapLineStyle::Arc
        )
    {
        let layout = connection_layout(structure, layout, parent, child);
        paint_connection_with_end(
            painter, nodes, origin, zoom, layout, style, pattern, width, color, end,
        );
        return;
    }
    let parent_center = (
        origin.0 + parent.pos[0] * zoom,
        origin.1 + parent.pos[1] * zoom,
    );
    let child_center = (
        origin.0 + child.pos[0] * zoom,
        origin.1 + child.pos[1] * zoom,
    );
    let parent_half_width = node_half_width(parent) * zoom;
    let parent_half_height = node_half_height(parent) * zoom;
    let child_half_width = node_half_width(child) * zoom;
    let child_half_height = node_half_height(child) * zoom;
    let mut points = Vec::with_capacity(4);
    match structure {
        MindMapStructure::MindMap
        | MindMapStructure::Logic
        | MindMapStructure::TreeTable
        | MindMapStructure::Grid
        | MindMapStructure::Matrix => unreachable!(),
        MindMapStructure::Bracket => {
            if layout == MindMapLayout::Down {
                let from = (parent_center.0, parent_center.1 + parent_half_height);
                let to = (child_center.0, child_center.1 - child_half_height);
                let rail = to.1 - 24.0 * zoom;
                points.extend([from, (from.0, rail), (to.0, rail), to]);
            } else {
                let direction = if layout == MindMapLayout::Left {
                    -1.0
                } else {
                    1.0
                };
                let from = (parent_center.0 + parent_half_width * direction, parent_center.1);
                let to = (child_center.0 - child_half_width * direction, child_center.1);
                let rail = to.0 - 24.0 * zoom * direction;
                points.extend([from, (rail, from.1), (rail, to.1), to]);
            }
        }
        MindMapStructure::Organisation | MindMapStructure::Tree => {
            let from = (parent_center.0, parent_center.1 + parent_half_height);
            let to = (child_center.0, child_center.1 - child_half_height);
            let rail = if structure == MindMapStructure::Tree {
                to.1 - 20.0 * zoom
            } else {
                (from.1 + to.1) / 2.0
            };
            points.extend([from, (from.0, rail), (to.0, rail), to]);
        }
        MindMapStructure::Timeline => {
            let direction = if child_center.1 < parent_center.1 {
                -1.0
            } else {
                1.0
            };
            let to = (child_center.0, child_center.1 - child_half_height * direction);
            if parent.parent.is_none() {
                let direction = if child_center.0 < parent_center.0 {
                    -1.0
                } else {
                    1.0
                };
                let from = (parent_center.0 + parent_half_width * direction, parent_center.1);
                points.extend([from, (to.0, from.1), to]);
            } else {
                let from = (parent_center.0, parent_center.1 + parent_half_height * direction);
                let rail = (from.1 + to.1) / 2.0;
                points.extend([from, (from.0, rail), (to.0, rail), to]);
            }
        }
        MindMapStructure::Fishbone => {
            let from = (parent_center.0 - parent_half_width, parent_center.1);
            let to = (child_center.0 + child_half_width, child_center.1);
            if parent.parent.is_none() {
                points.extend([from, (to.0 + 65.0 * zoom, from.1), to]);
            } else {
                points.extend([from, to]);
            }
        }
    }
    for pair in points.windows(2) {
        patterned_line(painter, pair[0], pair[1], width * zoom, color, pattern);
    }
    if let Some((&to, preceding)) = points.split_last() {
        if let Some(&from) = preceding.iter().rev().find(|&&point| point != to) {
            paint_line_end(painter, from, to, width * zoom, color, end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Offscreen, Sizing, Ui};

    fn nodes() -> Vec<MindNode> {
        [
            ("root", None),
            ("first", Some("root")),
            ("second", Some("root")),
            ("leaf", Some("first")),
            ("last", Some("first")),
            ("other", None),
            ("orphan", Some("missing")),
            ("cycle-a", Some("cycle-b")),
            ("cycle-b", Some("cycle-a")),
        ]
        .into_iter()
        .map(|(id, parent)| MindNode {
            id: id.into(),
            parent: parent.map(str::to_owned),
            pos: [f32::NAN, f32::NAN],
            ..MindNode::default()
        })
        .collect()
    }

    #[test]
    fn logic_keeps_the_existing_leaf_order_and_spacing() {
        let mut nodes = nodes();
        arrange_mindmap(&mut nodes, MindMapLayout::Right, MindMapStructure::Logic);
        assert_eq!(
            nodes[..5].iter().map(|node| node.pos).collect::<Vec<_>>(),
            vec![
                [0.0, 131.25],
                [180.0, 52.5],
                [180.0, 210.0],
                [360.0, 0.0],
                [360.0, 105.0],
            ],
        );
    }

    #[test]
    fn mind_map_centres_the_root_and_keeps_each_branch_on_its_side() {
        let mut nodes = nodes();
        nodes.truncate(7);
        nodes[5].parent = Some("root".into());
        nodes[6].parent = Some("root".into());
        arrange_mindmap(&mut nodes, MindMapLayout::Right, MindMapStructure::MindMap);
        assert_eq!(
            nodes.iter().map(|node| node.pos).collect::<Vec<_>>(),
            vec![
                [0.0, 0.0],
                [180.0, -78.75],
                [-180.0, -52.5],
                [360.0, -131.25],
                [360.0, -26.25],
                [180.0, 78.75],
                [-180.0, 52.5],
            ],
        );
    }

    #[test]
    fn straight_connections_follow_the_selected_style_in_every_structure() {
        struct Connection {
            nodes: [MindNode; 2],
            layout: MindMapLayout,
            structure: MindMapStructure,
            pattern: MindMapLinePattern,
        }

        impl cpui::App for Connection {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                    paint_structure_connection_with_pattern(
                        p,
                        (&self.nodes[0], &self.nodes[1]),
                        if self.layout == MindMapLayout::Left {
                            (320.0, 50.0)
                        } else {
                            (80.0, 50.0)
                        },
                        1.0,
                        self.layout,
                        self.structure,
                        MindMapLineStyle::Straight,
                        self.pattern,
                        MindMapLineWidth::default().width(),
                        Color::hex(0),
                    );
                });
            }
        }

        let mut target = Offscreen::new_transparent(400.0, 240.0, 1.0).unwrap();
        let mut context = Context::new(cpui::Theme::light());
        for pattern in [
            MindMapLinePattern::Solid,
            MindMapLinePattern::Dotted,
            MindMapLinePattern::Dashed,
        ] {
            for layout in [
                MindMapLayout::Right,
                MindMapLayout::Left,
                MindMapLayout::Down,
            ] {
                let mut connection = Connection {
                    nodes: [
                        MindNode {
                            id: "root".into(),
                            ..MindNode::default()
                        },
                        MindNode {
                            parent: Some("root".into()),
                            pos: match layout {
                                MindMapLayout::Right => [240.0, 100.0],
                                MindMapLayout::Left => [-240.0, 100.0],
                                MindMapLayout::Down => [160.0, 120.0],
                            },
                            ..MindNode::default()
                        },
                    ],
                    layout,
                    structure: MindMapStructure::Logic,
                    pattern,
                };
                context.frame(&mut target, &mut connection);
                context.frame(&mut target, &mut connection);
                let straight = target.snapshot().pixels.to_vec();
                for structure in MindMapStructure::ALL {
                    if !structure.supports_layout(layout) {
                        continue;
                    }
                    connection.structure = structure;
                    context.frame(&mut target, &mut connection);
                    context.frame(&mut target, &mut connection);
                    let pixels = &target.snapshot().pixels;
                    assert!(
                        straight.iter().any(|pixel| pixel >> 24 != 0)
                            && if structure.is_table() {
                                pixels.iter().all(|pixel| pixel >> 24 == 0)
                            } else {
                                pixels == &straight
                            },
                        "{structure:?} {layout:?} {pattern:?}",
                    );
                }
            }
        }
    }

    #[test]
    fn supported_layouts_match_the_structure_direction() {
        for structure in MindMapStructure::ALL {
            assert!(structure.supports_layout(structure.default_layout()));
            let supported: Vec<_> = [
                MindMapLayout::Right,
                MindMapLayout::Left,
                MindMapLayout::Down,
            ]
            .into_iter()
            .filter(|layout| structure.supports_layout(*layout))
            .collect();
            assert_eq!(
                supported.len(),
                match structure {
                    MindMapStructure::Logic | MindMapStructure::Bracket => 3,
                    MindMapStructure::MindMap
                    | MindMapStructure::Timeline
                    | MindMapStructure::TreeTable
                    | MindMapStructure::Grid
                    | MindMapStructure::Matrix => 2,
                    _ => 1,
                },
            );
            for layout in supported {
                let mut nodes = nodes();
                nodes.truncate(5);
                arrange_mindmap(&mut nodes, layout, structure);
                let descendants = &nodes[1..];
                assert!(
                    match layout {
                        MindMapLayout::Down =>
                            descendants.iter().all(|node| node.pos[1] > nodes[0].pos[1]),
                        MindMapLayout::Right if structure == MindMapStructure::MindMap =>
                            nodes[1].pos[0] > nodes[0].pos[0] && nodes[2].pos[0] < nodes[0].pos[0],
                        MindMapLayout::Left if structure == MindMapStructure::MindMap =>
                            nodes[1].pos[0] < nodes[0].pos[0] && nodes[2].pos[0] > nodes[0].pos[0],
                        MindMapLayout::Right if structure == MindMapStructure::Matrix =>
                            nodes[2].pos[0] > nodes[1].pos[0],
                        MindMapLayout::Left if structure == MindMapStructure::Matrix =>
                            nodes[2].pos[0] < nodes[1].pos[0],
                        MindMapLayout::Right if structure == MindMapStructure::Grid =>
                            nodes[3].pos[0] > nodes[1].pos[0],
                        MindMapLayout::Left if structure == MindMapStructure::Grid =>
                            nodes[3].pos[0] < nodes[1].pos[0],
                        MindMapLayout::Right =>
                            descendants.iter().all(|node| node.pos[0] > nodes[0].pos[0]),
                        MindMapLayout::Left =>
                            descendants.iter().all(|node| node.pos[0] < nodes[0].pos[0]),
                    },
                    "{structure:?} {layout:?}"
                );
            }
        }
    }

    #[test]
    fn structures_preserve_nodes_and_separate_their_bounds() {
        for structure in MindMapStructure::ALL {
            for layout in [
                MindMapLayout::Right,
                MindMapLayout::Left,
                MindMapLayout::Down,
            ] {
                let mut nodes = nodes();
                let ids: Vec<_> = nodes.iter().map(|node| node.id.clone()).collect();
                arrange_mindmap(&mut nodes, layout, structure);
                assert_eq!(
                    nodes.iter().map(|node| node.id.clone()).collect::<Vec<_>>(),
                    ids
                );
                for (index, node) in nodes.iter().enumerate() {
                    assert!(node.pos.iter().all(|value| value.is_finite()));
                    if structure == MindMapStructure::Logic && layout == MindMapLayout::Down {
                        continue;
                    }
                    for other in &nodes[index + 1..] {
                        assert!(
                            (node.pos[0] - other.pos[0]).abs() >= NODE_HALF_WIDTH * 2.0
                                || (node.pos[1] - other.pos[1]).abs() >= NODE_HALF_HEIGHT * 2.0,
                            "{structure:?} {layout:?}: {} and {} overlap",
                            node.id,
                            other.id,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn presets_produce_distinct_arrangements() {
        let positions: Vec<Vec<_>> = MindMapStructure::ALL
            .into_iter()
            .map(|structure| {
                let mut nodes = nodes();
                arrange_mindmap(&mut nodes, MindMapLayout::Right, structure);
                nodes.into_iter().map(|node| node.pos).collect()
            })
            .collect();
        for (index, position) in positions.iter().enumerate() {
            assert!(!positions[index + 1..].contains(position));
        }
    }

    #[test]
    fn tree_table_merges_parent_rows_and_extends_short_branches() {
        let mut nodes = nodes();
        nodes.truncate(5);
        arrange_mindmap(
            &mut nodes,
            MindMapLayout::Right,
            MindMapStructure::TreeTable,
        );
        let cells = structure_cells(&nodes, MindMapLayout::Right, MindMapStructure::TreeTable);
        assert_eq!(
            cells
                .iter()
                .map(|(rect, _)| (rect.x, rect.y, rect.w, rect.h))
                .collect::<Vec<_>>(),
            vec![
                (-108.0, -32.0, 216.0, 192.0),
                (108.0, -32.0, 216.0, 128.0),
                (324.0, -32.0, 216.0, 64.0),
                (324.0, 32.0, 216.0, 64.0),
                (108.0, 96.0, 432.0, 64.0),
            ],
        );
    }

    #[test]
    fn matrix_has_a_merged_title_and_equal_column_rows() {
        let mut nodes = nodes();
        nodes.truncate(5);
        arrange_mindmap(&mut nodes, MindMapLayout::Right, MindMapStructure::Matrix);
        let cells = structure_cells(&nodes, MindMapLayout::Right, MindMapStructure::Matrix);
        assert_eq!(
            cells
                .iter()
                .map(|(rect, header)| (rect.x, rect.y, rect.w, rect.h, *header))
                .collect::<Vec<_>>(),
            vec![
                (-108.0, -32.0, 432.0, 64.0, true),
                (-108.0, 32.0, 216.0, 64.0, true),
                (-108.0, 96.0, 216.0, 64.0, false),
                (-108.0, 160.0, 216.0, 64.0, false),
                (108.0, 32.0, 216.0, 64.0, true),
                (108.0, 96.0, 216.0, 64.0, false),
                (108.0, 160.0, 216.0, 64.0, false),
            ],
        );
    }

    #[test]
    fn grid_centres_the_title_above_branch_rows() {
        let mut nodes = nodes();
        nodes.truncate(5);
        arrange_mindmap(&mut nodes, MindMapLayout::Right, MindMapStructure::Grid);
        assert_eq!(
            nodes.iter().map(|node| node.pos).collect::<Vec<_>>(),
            vec![
                [0.0, 0.0],
                [-108.0, 96.0],
                [-108.0, 192.0],
                [108.0, 64.0],
                [108.0, 128.0],
            ],
        );
        let cells = structure_cells(&nodes, MindMapLayout::Right, MindMapStructure::Grid);
        assert_eq!(
            cells.iter().map(|(r, _)| (r.x, r.y, r.w, r.h)).collect::<Vec<_>>(),
            vec![
                (-216.0, 32.0, 216.0, 128.0),
                (0.0, 32.0, 216.0, 64.0),
                (0.0, 96.0, 216.0, 64.0),
                (-216.0, 160.0, 432.0, 64.0),
            ],
        );
    }

    #[test]
    fn table_grids_stay_inside_the_export_margin() {
        for structure in MindMapStructure::ALL.into_iter().filter(|s| s.is_table()) {
            for layout in [
                MindMapLayout::Right,
                MindMapLayout::Left,
                MindMapLayout::Down,
            ] {
                let mut nodes = nodes();
                arrange_mindmap(&mut nodes, layout, structure);
                nodes[4].pos[1] += 13.0;
                let left = nodes
                    .iter()
                    .map(|node| node.pos[0] - TABLE_COLUMN_WIDTH / 2.0)
                    .fold(f32::INFINITY, f32::min);
                let top = nodes
                    .iter()
                    .map(|node| node.pos[1] - NODE_HALF_HEIGHT - 24.0)
                    .fold(f32::INFINITY, f32::min);
                let right = nodes
                    .iter()
                    .map(|node| node.pos[0] + TABLE_COLUMN_WIDTH / 2.0)
                    .fold(f32::NEG_INFINITY, f32::max);
                let bottom = nodes
                    .iter()
                    .map(|node| node.pos[1] + NODE_HALF_HEIGHT + 24.0)
                    .fold(f32::NEG_INFINITY, f32::max);
                assert!(structure_cells(&nodes, layout, structure)
                    .iter()
                    .all(|(rect, _)| {
                        rect.x >= left
                            && rect.y >= top
                            && rect.x + rect.w <= right
                            && rect.y + rect.h <= bottom
                    }));
            }
        }
    }
}
