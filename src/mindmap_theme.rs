use crate::model::MindNode;
use crate::palette;
use cpui::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapPalette {
    #[default]
    Default,
    Dawn,
    Rainbow,
    Vivid,
    Dance,
    Code,
    Breeze,
    Island,
    Rose,
    Mint,
    GreenTea,
    Blue,
    Forest,
    Ink,
    Coffee,
    Ocean,
}

impl MindMapPalette {
    pub const COLOURFUL: [Self; 10] = [
        Self::Dawn,
        Self::Rainbow,
        Self::Vivid,
        Self::Dance,
        Self::Code,
        Self::Breeze,
        Self::Island,
        Self::Rose,
        Self::Mint,
        Self::GreenTea,
    ];
    pub const CLASSIC: [Self; 6] = [
        Self::Default,
        Self::Blue,
        Self::Forest,
        Self::Ink,
        Self::Coffee,
        Self::Ocean,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "默认",
            Self::Dawn => "晨曦",
            Self::Rainbow => "彩虹",
            Self::Vivid => "活力",
            Self::Dance => "舞动",
            Self::Code => "代码",
            Self::Breeze => "和风",
            Self::Island => "岛屿",
            Self::Rose => "玫瑰",
            Self::Mint => "薄荷",
            Self::GreenTea => "绿茶",
            Self::Blue => "商务蓝",
            Self::Forest => "森林绿",
            Self::Ink => "水墨",
            Self::Coffee => "咖啡",
            Self::Ocean => "深海",
        }
    }

    pub fn colors(self) -> [u32; 6] {
        match self {
            Self::Default | Self::Dawn => palette::COLORS,
            Self::Rainbow => [0xff8585, 0xffb780, 0xf1d98a, 0xa4d8b5, 0x8acbf0, 0xcba4eb],
            Self::Vivid => [0x83b5ed, 0xff6b6b, 0xffba78, 0x88d9cb, 0xc28be4, 0xa1b5bc],
            Self::Dance => [0xa69aee, 0xf7839c, 0xf1c58b, 0x94cdd7, 0xd98ba7, 0xb3aaa8],
            Self::Code => [0x9da6ae, 0xf4d88e, 0xb3dba8, 0xd4a0e8, 0x9bc8f2, 0x99d8d0],
            Self::Breeze => [0xb4a8de, 0xffb5ac, 0xffac80, 0xa2c7f2, 0xc4aff0, 0xa4d4cb],
            Self::Island => [0xa9bba5, 0xf5d4ba, 0xeac5b2, 0xdcaf96, 0xc4cfb5, 0xb1c5b3],
            Self::Rose => [0xe68eaa, 0xf6d0db, 0xf4b8cd, 0xf39dba, 0xeb8ca8, 0xdba1ba],
            Self::Mint => [0x84c7bb, 0xc6eee8, 0xade5dd, 0x98dcd2, 0x88d1c5, 0xa3d5bd],
            Self::GreenTea => [0x98b99a, 0xdce5c8, 0xc9d5b0, 0xb0d0aa, 0xb3c69e, 0xa3c6a8],
            Self::Blue => [0x8bb9dc, 0x9ac8eb, 0xb2d8f1, 0xc6e5f6, 0x9fd2ee, 0x8fc3e5],
            Self::Forest => [0x8fbea3, 0xa2ceb0, 0xb7dcc1, 0xcde7ce, 0xadd2b4, 0x98c6a9],
            Self::Ink => [0x90989e, 0xa5adb3, 0xb9c0c5, 0xd1d6da, 0xadb5bc, 0x9ba4ac],
            Self::Coffee => [0xc5aa99, 0xd7b79e, 0xe4c6ad, 0xf0d7be, 0xdcc0a8, 0xcdb09b],
            Self::Ocean => [0x88bcc5, 0x9bd0d6, 0xb0dfe1, 0xc7eaea, 0xa1d5db, 0x90c6d0],
        }
    }

    fn branch_and_depth<'a>(node: &'a MindNode, nodes: &'a [MindNode]) -> (&'a MindNode, usize) {
        let mut branch = node;
        let mut depth: usize = 0;
        for _ in 0..nodes.len() {
            let Some(parent) = branch
                .parent
                .as_ref()
                .and_then(|id| nodes.iter().find(|n| &n.id == id))
            else {
                break;
            };
            depth += 1;
            if parent.parent.is_none() {
                break;
            }
            branch = parent;
        }
        (branch, depth)
    }

    pub fn node_color(self, node: &MindNode, nodes: &[MindNode]) -> Option<Color> {
        if self == Self::Default && node.parent.is_none() {
            return None;
        }
        let (_, depth) = Self::branch_and_depth(node, nodes);
        let index = depth.saturating_sub(usize::from(self == Self::Default));
        Some(Color::hex(self.colors()[index % 6]))
    }

    pub fn branch_color(self, node: &MindNode, nodes: &[MindNode]) -> Option<Color> {
        let (branch, _) = Self::branch_and_depth(node, nodes);
        let root = branch.parent.as_ref()?;
        let index = nodes
            .iter()
            .filter(|n| n.parent.as_ref() == Some(root))
            .position(|n| n.id == branch.id)?;
        let colors = self.colors();
        Some(Color::hex(colors[index % colors.len()]))
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapStyle {
    #[default]
    Rounded,
    Minimal,
    Outline,
    Capsule,
    Square,
    Underline,
    Ellipse,
    Accent,
    DoubleUnderline,
    Circle,
    Diamond,
    Parallelogram,
    Hexagon,
    VerticalHexagon,
    Barrel,
    Heart,
    Cloud,
    Star,
    Drop,
    Gem,
    Shield,
    LeftArrow,
    RightArrow,
    Tag,
    Ribbon,
    Page,
    Stack,
    AngleBrackets,
    DoubleAngleBrackets,
    SquareBrackets,
}

impl MindMapStyle {
    pub const ALL: [Self; 8] = [
        Self::Rounded,
        Self::Minimal,
        Self::Outline,
        Self::Capsule,
        Self::Square,
        Self::Underline,
        Self::Ellipse,
        Self::Accent,
    ];

    pub const SHAPE_GROUPS: [(&'static str, &'static [Self]); 4] = [
        ("基础", &[
            Self::Square, Self::Rounded, Self::Underline,
            Self::DoubleUnderline, Self::Circle, Self::Ellipse,
            Self::Diamond, Self::Parallelogram, Self::Capsule,
            Self::Hexagon, Self::VerticalHexagon, Self::Barrel,
        ]),
        ("高级选项", &[
            Self::Heart, Self::Cloud, Self::Star,
            Self::Drop, Self::Gem, Self::Shield,
            Self::LeftArrow, Self::RightArrow, Self::Tag,
            Self::Ribbon, Self::Page, Self::Stack,
            Self::Accent,
        ]),
        ("标点", &[Self::AngleBrackets, Self::DoubleAngleBrackets, Self::SquareBrackets]),
        ("其他", &[Self::Minimal, Self::Outline]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rounded => "圆角卡片",
            Self::Minimal => "简约",
            Self::Outline => "线框",
            Self::Capsule => "胶囊",
            Self::Square => "方框",
            Self::Underline => "下划线",
            Self::Ellipse => "椭圆",
            Self::Accent => "强调",
            Self::DoubleUnderline => "双下划线",
            Self::Circle => "圆形",
            Self::Diamond => "菱形",
            Self::Parallelogram => "平行四边形",
            Self::Hexagon => "六边形",
            Self::VerticalHexagon => "纵向六边形",
            Self::Barrel => "桶形",
            Self::Heart => "心形",
            Self::Cloud => "云朵",
            Self::Star => "五角星",
            Self::Drop => "水滴",
            Self::Gem => "宝石",
            Self::Shield => "盾牌",
            Self::LeftArrow => "左箭头",
            Self::RightArrow => "右箭头",
            Self::Tag => "标签",
            Self::Ribbon => "飘带",
            Self::Page => "折角文档",
            Self::Stack => "层叠卡片",
            Self::AngleBrackets => "单书名号",
            Self::DoubleAngleBrackets => "双书名号",
            Self::SquareBrackets => "方括号",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes() -> Vec<MindNode> {
        [
            ("root", None),
            ("first", Some("root")),
            ("second", Some("root")),
            ("leaf", Some("first")),
            ("deep", Some("leaf")),
        ]
        .into_iter()
        .map(|(id, parent)| MindNode {
            id: id.into(),
            parent: parent.map(str::to_owned),
            ..MindNode::default()
        })
        .collect()
    }

    #[test]
    fn descendants_follow_the_palette_by_depth() {
        let nodes = nodes();
        for palette in MindMapPalette::COLOURFUL
            .into_iter()
            .chain(MindMapPalette::CLASSIC)
        {
            let offset = usize::from(palette != MindMapPalette::Default);
            assert_eq!(
                (
                    palette.node_color(&nodes[0], &nodes),
                    palette.node_color(&nodes[1], &nodes),
                    palette.node_color(&nodes[3], &nodes),
                    palette.node_color(&nodes[4], &nodes),
                ),
                (
                    (palette != MindMapPalette::Default)
                        .then(|| Color::hex(palette.colors()[0])),
                    Some(Color::hex(palette.colors()[offset])),
                    Some(Color::hex(palette.colors()[offset + 1])),
                    Some(Color::hex(palette.colors()[offset + 2])),
                ),
                "{palette:?}",
            );
        }
    }

    #[test]
    fn nodes_at_the_same_depth_have_the_same_colour() {
        let nodes = nodes();
        for palette in MindMapPalette::COLOURFUL
            .into_iter()
            .chain(MindMapPalette::CLASSIC)
        {
            assert_eq!(
                palette.node_color(&nodes[1], &nodes),
                palette.node_color(&nodes[2], &nodes),
                "{palette:?}",
            );
        }
    }

    #[test]
    fn branch_lines_follow_the_main_branch_independently_of_card_colours() {
        let mut document = crate::model::Document {
            mind_nodes: nodes(),
            mind_palette: MindMapPalette::Blue,
            mind_branch_palette: Some(MindMapPalette::Rainbow),
            ..Default::default()
        };
        let theme = cpui::Theme::light();
        let fill = |doc: &crate::model::Document| doc.mind_node_appearance(&doc.mind_nodes[3], theme).fill;
        let original = fill(&document);
        let colors = MindMapPalette::Rainbow.colors();
        let lines = [1, 2, 3, 4]
            .map(|i| document.mind_connection_color(&document.mind_nodes[i], theme));
        document.mind_branch_palette = Some(MindMapPalette::Forest);
        assert_eq!(
            (lines, fill(&document)),
            ([0, 1, 0, 0].map(|i| Color::hex(colors[i])), original),
        );
    }

    #[test]
    fn new_nodes_advance_and_cycle_without_changing_existing_colours() {
        let mut nodes = nodes();
        let palette = MindMapPalette::Dawn;
        let before: Vec<_> = nodes
            .iter()
            .map(|node| palette.node_color(node, &nodes))
            .collect();
        for (id, parent) in [
            ("new-child", "deep"),
            ("new-deep", "new-child"),
            ("cycle", "new-deep"),
            ("cycle-child", "cycle"),
        ] {
            nodes.push(MindNode {
                id: id.into(),
                parent: Some(parent.into()),
                ..MindNode::default()
            });
        }
        assert_eq!(
            nodes
                .iter()
                .map(|node| palette.node_color(node, &nodes))
                .collect::<Vec<_>>(),
            before
                .iter()
                .copied()
                .chain([4, 5, 0, 1].map(|index| Some(Color::hex(palette.colors()[index]))))
                .collect::<Vec<_>>(),
        );
    }

    #[test]
    fn cycles_and_missing_parents_keep_palette_lookup_bounded() {
        let nodes: Vec<_> = [
            ("isolated", None),
            ("orphan", Some("missing")),
            ("orphan-child", Some("orphan")),
            ("cycle-a", Some("cycle-b")),
            ("cycle-b", Some("cycle-a")),
            ("self-cycle", Some("self-cycle")),
        ]
        .into_iter()
        .map(|(id, parent)| MindNode {
            id: id.into(),
            parent: parent.map(str::to_owned),
            ..MindNode::default()
        })
        .collect();
        let palette = MindMapPalette::Blue;
        assert!(nodes
            .iter()
            .all(|node| palette.node_color(node, &nodes).is_some()));
    }
}
