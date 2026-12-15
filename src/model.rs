use crate::{kanban::Kanban, obsidian_canvas::{CanvasStyle, ObsidianCanvas}};
use crate::{
    mindmap_layout::{MindMapLayoutOptions, MindMapStructure, MindMapTableStyle},
    mindmap_theme::{MindMapPalette, MindMapStyle},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const DATA_MARKER: &str = "\n<!-- workbench-data:";
const WORKSPACE_FILE: &str = ".workbench.json";
static NEXT_SAVE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    #[default]
    Markdown,
    Todo,
    Canvas,
    MindMap,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Card {
    pub text: String,
    #[serde(alias = "status")]
    pub column_id: String,
    #[serde(default)]
    pub checked: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct TodoColumn {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

pub fn default_todo_columns() -> Vec<TodoColumn> {
    [
        ("todo", "待处理"),
        ("in_progress", "处理中"),
        ("done", "已完成"),
    ]
    .into_iter()
    .map(|(id, title)| TodoColumn {
        id: id.into(),
        title: title.into(),
        color: None,
    })
    .collect()
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct MindNode {
    pub id: String,
    pub text: String,
    pub pos: [f32; 2],
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_offset: Option<[f32; 2]>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "MindNodeTextStyle::is_default")]
    pub text_style: MindNodeTextStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<MindMapStyle>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_fill: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_pattern: Option<MindMapLinePattern>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindNodeTextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct MindNodeTextStyle {
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub text_color: Option<String>,
    pub align: MindNodeTextAlign,
}

impl Default for MindNodeTextStyle {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            text_color: None,
            align: MindNodeTextAlign::Center,
        }
    }
}

impl MindNodeTextStyle {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn font(&self, zoom: f32) -> cpui::Font {
        let mut font = cpui::Font::ui(
            if self.font_size.is_finite() {
                self.font_size.clamp(8.0, 30.0)
            } else {
                14.0
            } * zoom,
        );
        if self.bold {
            font = font.bold();
        }
        if self.italic {
            font = font.italic();
        }
        font
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapLayout {
    Down,
    #[default]
    Right,
    Left,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapLineStyle {
    #[default]
    Curve,
    Straight,
    RightAngle,
    Rounded,
    Brace,
    Angled,
    Arc,
}

impl MindMapLineStyle {
    pub const ALL: [Self; 7] = [
        Self::Rounded,
        Self::RightAngle,
        Self::Straight,
        Self::Curve,
        Self::Brace,
        Self::Angled,
        Self::Arc,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Curve => "柔和曲线",
            Self::Straight => "直线",
            Self::RightAngle => "直角",
            Self::Rounded => "圆角",
            Self::Brace => "花括号",
            Self::Angled => "折线",
            Self::Arc => "弧线",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapLinePattern {
    None,
    #[default]
    #[serde(alias = "hand_drawn")]
    Solid,
    Dotted,
    #[serde(alias = "hand_drawn_dashed")]
    Dashed,
}

impl MindMapLinePattern {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "无",
            Self::Solid => "实线",
            Self::Dotted => "点虚线",
            Self::Dashed => "段虚线",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapLineWidth {
    ExtraThin,
    #[default]
    Thin,
    Medium,
    Thick,
    ExtraThick,
}

impl MindMapLineWidth {
    pub const ALL: [Self; 5] = [
        Self::ExtraThin,
        Self::Thin,
        Self::Medium,
        Self::Thick,
        Self::ExtraThick,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ExtraThin => "极细",
            Self::Thin => "细",
            Self::Medium => "中等",
            Self::Thick => "粗",
            Self::ExtraThick => "极粗",
        }
    }

    pub fn width(self) -> f32 {
        match self {
            Self::ExtraThin => 0.8,
            Self::Thin => 1.6,
            Self::Medium => 2.4,
            Self::Thick => 3.2,
            Self::ExtraThick => 4.8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapLineEnd {
    #[default]
    None,
    Circle,
    Triangle,
    Arrow,
    Square,
    Diamond,
    ReverseArrow,
    DoubleArrow,
    ReverseTriangle,
    Bar,
    HalfArrow,
}

impl MindMapLineEnd {
    pub const ALL: [Self; 11] = [
        Self::None,
        Self::Circle,
        Self::Triangle,
        Self::Arrow,
        Self::Square,
        Self::Diamond,
        Self::ReverseArrow,
        Self::DoubleArrow,
        Self::ReverseTriangle,
        Self::Bar,
        Self::HalfArrow,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "无",
            Self::Circle => "圆形",
            Self::Triangle => "三角形",
            Self::Arrow => "箭头",
            Self::Square => "方形",
            Self::Diamond => "菱形",
            Self::ReverseArrow => "反向箭头",
            Self::DoubleArrow => "双箭头",
            Self::ReverseTriangle => "反向三角形",
            Self::Bar => "竖线",
            Self::HalfArrow => "半箭头",
        }
    }
}

pub fn default_annotation_pattern() -> MindMapLinePattern {
    MindMapLinePattern::Dashed
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MindMapGroupKind {
    #[default]
    Boundary,
    Summary,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct MindMapGroup {
    pub id: String,
    pub node_ids: Vec<String>,
    pub text: String,
    pub kind: MindMapGroupKind,
    #[serde(default = "default_annotation_pattern")]
    pub pattern: MindMapLinePattern,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct MindMapRelation {
    pub id: String,
    pub from: String,
    pub to: String,
    pub text: String,
    #[serde(default = "default_annotation_pattern")]
    pub pattern: MindMapLinePattern,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waypoint: Option<[f32; 2]>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Document {
    pub title: String,
    pub kind: DocumentKind,
    #[serde(default, skip_serializing)]
    pub markdown: String,
    #[serde(default = "default_todo_columns")]
    pub columns: Vec<TodoColumn>,
    pub cards: Vec<Card>,
    pub strokes: Vec<Vec<[f32; 2]>>,
    pub mind_nodes: Vec<MindNode>,
    #[serde(default)]
    pub mind_layout: MindMapLayout,
    #[serde(default)]
    pub mind_layout_options: MindMapLayoutOptions,
    #[serde(default)]
    pub mind_line_style: MindMapLineStyle,
    #[serde(default)]
    pub mind_line_pattern: MindMapLinePattern,
    #[serde(default)]
    pub mind_line_width: MindMapLineWidth,
    #[serde(default)]
    pub mind_line_end: MindMapLineEnd,
    #[serde(default)]
    pub mind_line_color: Option<String>,
    #[serde(default)]
    pub mind_palette: MindMapPalette,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mind_branch_palette: Option<MindMapPalette>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mind_monochrome_branches: bool,
    #[serde(default)]
    pub mind_style: MindMapStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mind_node_color: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mind_no_fill: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mind_border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mind_border_pattern: Option<MindMapLinePattern>,
    #[serde(default, skip_serializing_if = "MindNodeTextStyle::is_default")]
    pub mind_text_style: MindNodeTextStyle,
    #[serde(default)]
    pub mind_structure: MindMapStructure,
    #[serde(default, skip_serializing_if = "MindMapTableStyle::is_default")]
    pub mind_table_style: MindMapTableStyle,
    #[serde(default)]
    pub mind_groups: Vec<MindMapGroup>,
    #[serde(default)]
    pub mind_relations: Vec<MindMapRelation>,
    #[serde(default, skip_serializing_if = "CanvasStyle::is_default")]
    pub canvas_style: CanvasStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obsidian_canvas: Option<ObsidianCanvas>,
}

#[derive(Deserialize, Serialize)]
struct CanvasFile<C, S> {
    #[serde(flatten)]
    canvas: C,
    #[serde(rename = "workbenchStrokes", skip_serializing_if = "Option::is_none")]
    strokes: Option<S>,
}

impl Document {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let mut document = Self {
            title: path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned(),
            markdown: fs::read_to_string(path)?,
            ..Self::default()
        };
        if path
            .extension()
            .is_some_and(|extension| extension == "canvas")
        {
            let CanvasFile { canvas, strokes }: CanvasFile<ObsidianCanvas, _> =
                serde_json::from_str(&document.markdown)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            document.strokes = strokes.unwrap_or_default();
            document.canvas_style = canvas.style();
            document.obsidian_canvas = Some(canvas);
            document.kind = DocumentKind::Canvas;
            document.markdown.clear();
            return Ok(document);
        }
        if let Some(marker) = document.markdown.rfind(DATA_MARKER) {
            if let Some(json) = document.markdown[marker + DATA_MARKER.len()..]
                .trim_end()
                .strip_suffix("-->")
            {
                if let Ok(mut saved) = serde_json::from_str::<Self>(json) {
                    saved.markdown = document.markdown[..marker].to_owned();
                    document = saved;
                }
            }
        }
        if let Some(kanban) = Kanban::parse(&document.markdown)
            .filter(|_| matches!(document.kind, DocumentKind::Markdown | DocumentKind::Todo))
        {
            document.kind = DocumentKind::Todo;
            document.columns = kanban.columns;
            document.cards = kanban.cards;
        }
        if document.kind == DocumentKind::Todo {
            if document.columns.is_empty() {
                document.columns = default_todo_columns();
            }
            if let Some(first) = document.columns.first() {
                for card in &mut document.cards {
                    if !document
                        .columns
                        .iter()
                        .any(|column| column.id == card.column_id)
                    {
                        card.column_id = first.id.clone();
                    }
                }
            }
        }
        Ok(document)
    }

    pub fn add_column(&mut self) -> String {
        let mut number = 1;
        let id = loop {
            let id = format!("column-{number}");
            if !self.columns.iter().any(|column| column.id == id) {
                break id;
            }
            number += 1;
        };
        let index = Kanban::parse(&self.markdown)
            .and_then(|kanban| {
                kanban
                    .archive_column_id()
                    .and_then(|archive| self.columns.iter().position(|column| column.id == archive))
            })
            .unwrap_or(self.columns.len());
        self.columns.insert(
            index,
            TodoColumn {
                id: id.clone(),
                title: "新栏目".into(),
                color: None,
            },
        );
        id
    }

    pub fn remove_column(&mut self, id: &str) -> bool {
        if self.columns.len() <= 1 {
            return false;
        }
        let Some(index) = self.columns.iter().position(|column| column.id == id) else {
            return false;
        };
        self.columns.remove(index);
        for card in &mut self.cards {
            if card.column_id == id {
                card.column_id = self.columns[0].id.clone();
            }
        }
        true
    }

    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        if path
            .as_ref()
            .extension()
            .is_some_and(|extension| extension == "canvas")
        {
            let canvas = self
                .obsidian_canvas
                .as_ref()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "缺少画布数据"))?;
            return atomic_write(
                path.as_ref(),
                &serde_json::to_vec_pretty(&CanvasFile {
                    canvas,
                    strokes: (!self.strokes.is_empty()).then_some(&self.strokes),
                })
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            );
        }
        if let Some(kanban) = Kanban::parse(&self.markdown)
            .filter(|_| matches!(self.kind, DocumentKind::Markdown | DocumentKind::Todo))
        {
            let source = if self.kind == DocumentKind::Todo
                && (kanban.columns != self.columns || kanban.cards != self.cards)
            {
                kanban.render(&self.columns, &self.cards)
            } else {
                self.markdown.clone()
            };
            return atomic_write(path.as_ref(), source.as_bytes());
        }
        let mut source = self.markdown.clone();
        source.push_str(DATA_MARKER);
        source.push_str(
            &serde_json::to_string(self)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                .replace("--", "\\u002d\\u002d"),
        );
        source.push_str("-->");
        atomic_write(path.as_ref(), source.as_bytes())
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct WorkspaceEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub color: Option<String>,
    pub children: Vec<WorkspaceEntry>,
}

#[derive(Clone, Debug, Default)]
pub struct Workspace {
    pub root: PathBuf,
    pub entries: Vec<WorkspaceEntry>,
    folder_colors: BTreeMap<PathBuf, String>,
}

#[derive(Deserialize, Serialize)]
struct WorkspaceMetadata {
    #[serde(default)]
    folder_colors: BTreeMap<PathBuf, String>,
}

impl Workspace {
    pub fn load(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref().to_path_buf();
        let config = root.join(WORKSPACE_FILE);
        let folder_colors = if config.exists() {
            serde_json::from_slice::<WorkspaceMetadata>(&fs::read(config)?)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                .folder_colors
        } else {
            BTreeMap::new()
        };
        let entries = read_entries(&root, &root, &folder_colors)?;
        Ok(Self {
            root,
            entries,
            folder_colors,
        })
    }

    pub fn set_folder_color(
        &mut self,
        relative_path: impl AsRef<Path>,
        color: impl Into<String>,
    ) -> io::Result<()> {
        let relative_path = relative_path.as_ref();
        if relative_path.is_absolute()
            || relative_path
                .components()
                .any(|part| part.as_os_str() == std::ffi::OsStr::new(".."))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "folder path must be relative",
            ));
        }
        let color = color.into();
        let mut folder_colors = self.folder_colors.clone();
        folder_colors.insert(relative_path.to_path_buf(), color.clone());
        self.save_folder_colors(folder_colors)?;
        set_entry_color(&mut self.entries, relative_path, &color);
        Ok(())
    }

    pub fn update_folder_colors(&mut self, source: &Path, target: Option<&Path>) -> io::Result<()> {
        let mut colors = self.folder_colors.clone();
        remap_folder_paths(&mut colors, source, target);
        if colors != self.folder_colors {
            self.save_folder_colors(colors)?;
        }
        Ok(())
    }

    fn save_folder_colors(&mut self, folder_colors: BTreeMap<PathBuf, String>) -> io::Result<()> {
        let metadata = WorkspaceMetadata { folder_colors };
        atomic_write(
            &self.root.join(WORKSPACE_FILE),
            &serde_json::to_vec_pretty(&metadata)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
        )?;
        self.folder_colors = metadata.folder_colors;
        Ok(())
    }
}

pub fn remap_folder_path(path: PathBuf, source: &Path, target: Option<&Path>) -> Option<PathBuf> {
    if path == source {
        target.map(Path::to_owned)
    } else if let Ok(suffix) = path.strip_prefix(source) {
        target.map(|target| target.join(suffix))
    } else if target.is_some_and(|target| path.starts_with(target)) {
        None
    } else {
        Some(path)
    }
}

pub fn remap_folder_paths<T>(
    paths: &mut BTreeMap<PathBuf, T>,
    source: &Path,
    target: Option<&Path>,
) {
    *paths = std::mem::take(paths)
        .into_iter()
        .filter_map(|(path, value)| Some((remap_folder_path(path, source, target)?, value)))
        .collect();
}

fn atomic_write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
    let temporary = path.with_file_name(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        NEXT_SAVE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(contents)?;
        if let Ok(metadata) = fs::metadata(path) {
            file.set_permissions(metadata.permissions())?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn read_entries(
    root: &Path,
    directory: &Path,
    folder_colors: &BTreeMap<PathBuf, String>,
) -> io::Result<Vec<WorkspaceEntry>> {
    let mut entries = Vec::new();
    let mut children = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let path = child.path();
        let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        let name = child.file_name().to_string_lossy().into_owned();
        let is_dir = child.file_type()?.is_dir();
        if name == WORKSPACE_FILE || name.starts_with('.') {
            continue;
        }
        if is_dir {
            entries.push(WorkspaceEntry {
                name,
                path: relative.clone(),
                is_dir: true,
                color: folder_colors.get(&relative).cloned(),
                children: read_entries(root, &path, folder_colors)?,
            });
        } else if path
            .extension()
            .is_some_and(|extension| extension == "md" || extension == "canvas")
            || is_image_path(&path)
        {
            entries.push(WorkspaceEntry {
                name,
                path: relative,
                is_dir: false,
                color: None,
                children: Vec::new(),
            });
        }
    }
    Ok(entries)
}

pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "gif" | "jpeg" | "jpg" | "png" | "webp"
            )
        })
}

fn set_entry_color(entries: &mut [WorkspaceEntry], path: &Path, color: &str) {
    for entry in entries {
        if entry.is_dir && entry.path == path {
            entry.color = Some(color.to_owned());
        }
        set_entry_color(&mut entry.children, path, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "markdown-workbench-model-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn document_round_trips_metadata_and_markdown() {
        let root = temp_dir();
        let path = root.join("todo.md");
        let document = Document {
            title: "Plan".into(),
            kind: DocumentKind::Todo,
            markdown: "# Plan\n\n- item".into(),
            columns: vec![TodoColumn {
                id: "review".into(),
                title: "待审核".into(),
                color: None,
            }],
            cards: vec![Card {
                text: "Ship".into(),
                checked: false,
                column_id: "review".into(),
            }],
            strokes: vec![vec![[1.0, 2.0], [3.0, 4.0]]],
            mind_nodes: vec![MindNode {
                id: "root".into(),
                text: "Root".into(),
                pos: [5.0, 6.0],
                parent: None,
                color: None,
                ..MindNode::default()
            }],
            ..Document::default()
        };
        document.save(&path).unwrap();
        assert_eq!(Document::load(&path).unwrap(), document);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn todo_column_colors_survive_saving_and_older_columns_keep_their_defaults() {
        let root = temp_dir();
        let path = root.join("board.md");
        let document = Document {
            kind: DocumentKind::Todo,
            columns: serde_json::from_str(
                r##"[{"id":"review","title":"Review","color":"#72a9b5"},{"id":"done","title":"Done"}]"##,
            )
            .unwrap(),
            ..Document::default()
        };
        document.save(&path).unwrap();
        let columns = serde_json::to_value(Document::load(&path).unwrap().columns).unwrap();
        assert_eq!(
            (columns[0]["color"].as_str(), columns[1].get("color")),
            (Some("#72a9b5"), None),
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mind_map_options_default_when_loading_older_documents() {
        let document: Document = serde_json::from_str(
            r#"{"title":"Map","kind":"mind_map","columns":[],"cards":[],"strokes":[],"mind_nodes":[{"id":"root","text":"Root","pos":[0.0,0.0],"parent":null}]}"#,
        )
        .unwrap();
        assert_eq!(document.mind_layout, MindMapLayout::Right);
        assert_eq!(document.mind_line_style, MindMapLineStyle::Curve);
        assert_eq!(document.mind_line_pattern, MindMapLinePattern::Solid);
        assert_eq!(document.mind_line_color, None);
        assert_eq!(document.mind_palette, MindMapPalette::Default);
        assert_eq!(document.mind_style, MindMapStyle::Rounded);
        assert_eq!(document.mind_node_color, None);
        assert!(!document.mind_no_fill);
        assert_eq!(document.mind_border_color, None);
        assert_eq!(document.mind_text_style, MindNodeTextStyle::default());
        assert_eq!(document.mind_structure, MindMapStructure::Logic);
        assert_eq!(document.mind_table_style, MindMapTableStyle::Bordered);
        assert!(document.mind_groups.is_empty());
        assert!(document.mind_relations.is_empty());
        assert_eq!(document.mind_nodes[0].color, None);
    }

    #[test]
    fn mind_node_text_styles_preserve_defaults_and_round_trip() {
        let old: MindNode =
            serde_json::from_str(r#"{"id":"root","text":"Root","pos":[0.0,0.0],"parent":null}"#)
                .unwrap();
        let mut styled = serde_json::to_value(&old).unwrap();
        styled["text_style"] = serde_json::json!({
            "font_size": 20.0,
            "bold": true,
            "italic": true,
            "underline": true,
            "strikethrough": true,
            "text_color": "#123456",
            "align": "right",
        });
        styled["shape"] = "capsule".into();
        styled["no_fill"] = true.into();
        styled["border_color"] = "#abcdef".into();
        let loaded: MindNode = serde_json::from_value(styled.clone()).unwrap();
        assert_eq!(
            (
                serde_json::to_value(old).unwrap().get("text_style"),
                serde_json::to_value(loaded).unwrap(),
            ),
            (None, styled),
        );
    }

    #[test]
    fn annotations_default_to_dashed_lines_when_loading_older_documents() {
        let group: MindMapGroup = serde_json::from_str(
            r#"{"id":"boundary","node_ids":["root"],"text":"Group","kind":"boundary"}"#,
        )
        .unwrap();
        let relation: MindMapRelation =
            serde_json::from_str(r#"{"id":"relation","from":"root","to":"child","text":"Link"}"#)
                .unwrap();
        assert_eq!(group.pattern, MindMapLinePattern::Dashed);
        assert_eq!(relation.pattern, MindMapLinePattern::Dashed);
    }

    #[test]
    fn mind_map_styles_survive_save_and_reload() {
        let root = temp_dir();
        let path = root.join("map.md");
        let document = Document {
            title: "Map".into(),
            kind: DocumentKind::MindMap,
            mind_nodes: vec![MindNode {
                id: "root".into(),
                color: Some("#d98ba2".into()),
                shape: Some(MindMapStyle::Capsule),
                no_fill: true,
                border_color: Some("#abcdef".into()),
                text_style: MindNodeTextStyle {
                    font_size: 24.0,
                    bold: true,
                    italic: true,
                    underline: true,
                    strikethrough: true,
                    text_color: Some("#123456".into()),
                    align: MindNodeTextAlign::Right,
                },
                ..MindNode::default()
            }],
            mind_layout: MindMapLayout::Left,
            mind_line_style: MindMapLineStyle::RightAngle,
            mind_line_color: Some("#72a9b5".into()),
            mind_line_pattern: MindMapLinePattern::Dotted,
            mind_palette: MindMapPalette::Rose,
            mind_style: MindMapStyle::Ellipse,
            mind_node_color: Some("#d98ba2".into()),
            mind_no_fill: true,
            mind_border_color: Some("#abcdef".into()),
            mind_text_style: MindNodeTextStyle {
                font_size: 24.0,
                bold: true,
                italic: true,
                underline: true,
                strikethrough: true,
                text_color: Some("#123456".into()),
                align: MindNodeTextAlign::Right,
            },
            mind_structure: MindMapStructure::Matrix,
            mind_table_style: MindMapTableStyle::Bands,
            mind_groups: vec![MindMapGroup {
                id: "boundary".into(),
                node_ids: vec!["root".into()],
                text: "Group".into(),
                kind: MindMapGroupKind::Boundary,
                pattern: MindMapLinePattern::Dashed,
            }],
            mind_relations: vec![MindMapRelation {
                id: "link".into(),
                from: "root".into(),
                to: "root".into(),
                text: "Related".into(),
                pattern: MindMapLinePattern::Dotted,
                ..MindMapRelation::default()
            }],
            ..Document::default()
        };
        document.save(&path).unwrap();
        let loaded = Document::load(&path).unwrap();
        assert_eq!(loaded.mind_layout, MindMapLayout::Left);
        assert_eq!(loaded.mind_line_style, MindMapLineStyle::RightAngle);
        assert_eq!(loaded.mind_line_color.as_deref(), Some("#72a9b5"));
        assert_eq!(loaded.mind_line_pattern, MindMapLinePattern::Dotted);
        assert_eq!(loaded.mind_palette, MindMapPalette::Rose);
        assert_eq!(loaded.mind_style, MindMapStyle::Ellipse);
        assert_eq!(loaded.mind_node_color.as_deref(), Some("#d98ba2"));
        assert!(loaded.mind_no_fill);
        assert_eq!(loaded.mind_border_color.as_deref(), Some("#abcdef"));
        assert_eq!(loaded.mind_text_style, document.mind_text_style);
        assert_eq!(loaded.mind_structure, MindMapStructure::Matrix);
        assert_eq!(loaded.mind_table_style, MindMapTableStyle::Bands);
        assert_eq!(loaded.mind_groups, document.mind_groups);
        assert_eq!(loaded.mind_relations, document.mind_relations);
        assert_eq!(loaded.mind_nodes, document.mind_nodes);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_card_statuses_load_into_default_columns() {
        let root = temp_dir();
        let path = root.join("todo.md");
        fs::write(
            &path,
            "# Tasks\n<!-- workbench-data:{\"title\":\"Tasks\",\"kind\":\"todo\",\"cards\":[{\"text\":\"One\",\"status\":\"todo\"},{\"text\":\"Two\",\"status\":\"in_progress\"},{\"text\":\"Three\",\"status\":\"done\"}],\"strokes\":[],\"mind_nodes\":[]}-->",
        )
        .unwrap();
        let document = Document::load(path).unwrap();
        assert_eq!(document.columns, default_todo_columns());
        assert_eq!(
            document
                .cards
                .iter()
                .map(|card| card.column_id.as_str())
                .collect::<Vec<_>>(),
            ["todo", "in_progress", "done"]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn loading_unknown_card_columns_moves_tasks_to_the_first_column() {
        let root = temp_dir();
        let path = root.join("todo.md");
        Document {
            kind: DocumentKind::Todo,
            columns: vec![TodoColumn {
                id: "review".into(),
                title: "待审核".into(),
                color: None,
            }],
            cards: vec![Card {
                text: "Ship".into(),
                checked: false,
                column_id: "missing".into(),
            }],
            ..Document::default()
        }
        .save(&path)
        .unwrap();
        assert_eq!(Document::load(path).unwrap().cards[0].column_id, "review");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn loading_empty_todo_columns_restores_defaults_and_keeps_tasks_visible() {
        let root = temp_dir();
        let path = root.join("todo.md");
        Document {
            kind: DocumentKind::Todo,
            cards: vec![Card {
                text: "Ship".into(),
                checked: false,
                column_id: "missing".into(),
            }],
            ..Document::default()
        }
        .save(&path)
        .unwrap();
        let document = Document::load(path).unwrap();
        assert_eq!(document.columns, default_todo_columns());
        assert_eq!(document.cards[0].column_id, "todo");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removing_a_column_moves_its_tasks_to_the_first_remaining_column() {
        let mut document = Document {
            columns: default_todo_columns(),
            cards: vec![
                Card {
                    text: "One".into(),
                    checked: false,
                    column_id: "todo".into(),
                },
                Card {
                    text: "Two".into(),
                    checked: false,
                    column_id: "done".into(),
                },
            ],
            ..Document::default()
        };
        assert!(document.remove_column("todo"));
        assert_eq!(document.columns[0].id, "in_progress");
        assert_eq!(document.cards[0].column_id, "in_progress");
        assert_eq!(document.cards[1].column_id, "done");
    }

    #[test]
    fn removing_a_column_preserves_the_last_column() {
        let mut document = Document {
            columns: vec![TodoColumn {
                id: "todo".into(),
                title: "待处理".into(),
                color: None,
            }],
            ..Document::default()
        };
        assert!(!document.remove_column("todo"));
        assert_eq!(document.columns.len(), 1);
    }

    #[test]
    fn new_columns_have_unique_ids_after_deletion() {
        let mut document = Document {
            columns: default_todo_columns(),
            ..Document::default()
        };
        let first = document.add_column();
        let second = document.add_column();
        assert_ne!(first, second);
        assert!(document.remove_column(&first));
        let replacement = document.add_column();
        assert_ne!(replacement, second);
        assert_eq!(document.columns.last().unwrap().title, "新栏目");
    }

    #[test]
    fn plain_markdown_loads_without_metadata() {
        let root = temp_dir();
        let path = root.join("notes.md");
        fs::write(&path, "# Notes\n").unwrap();
        let document = Document::load(path).unwrap();
        assert_eq!(document.kind, DocumentKind::Markdown);
        assert_eq!(document.markdown, "# Notes\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsidian_kanban_loads_columns_tasks_and_archive() {
        let root = temp_dir();
        let path = root.join("第二周.md");
        fs::write(&path, "---\n\nkanban-plugin: board\n\n---\n\n## 待处理\n\n- [ ] 第一项\n\t补充内容\n\n## 待验证\n\n## 已完成\n\n- [x] 第二项\n\n***\n\n## 归档\n\n- [ ] 旧任务\n\n%% kanban:settings\n```\n{\"kanban-plugin\":\"board\"}\n```\n%%").unwrap();
        let document = Document::load(&path).unwrap();
        assert_eq!(
            (
                document.kind,
                document.title.as_str(),
                document
                    .columns
                    .iter()
                    .map(|column| column.title.as_str())
                    .collect::<Vec<_>>(),
                document
                    .cards
                    .iter()
                    .map(|card| (card.text.as_str(), card.column_id.as_str()))
                    .collect::<Vec<_>>(),
            ),
            (
                DocumentKind::Todo,
                "第二周",
                vec!["待处理", "待验证", "已完成", "归档"],
                vec![
                    ("第一项\n\t补充内容", "todo"),
                    ("第二项", "done"),
                    ("旧任务", "obsidian-3")
                ],
            )
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsidian_kanban_takes_precedence_over_old_markdown_metadata() {
        let root = temp_dir();
        let path = root.join("board.md");
        fs::write(&path, "---\nkanban-plugin: board\n---\n\n## 待处理\n\n- [ ] Task\n<!-- workbench-data:{\"title\":\"Board\",\"kind\":\"markdown\",\"cards\":[],\"strokes\":[],\"mind_nodes\":[]}-->").unwrap();
        assert_eq!(Document::load(&path).unwrap().kind, DocumentKind::Todo);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsidian_kanban_saves_edits_in_the_original_format() {
        let root = temp_dir();
        let path = root.join("board.md");
        let source = "---\r\nkanban-plugin: board\r\ncustom: kept\r\n---\r\n\r\n## 待处理\r\n\r\n- [ ] Task\r\n\tDetails\r\n\r\n## 已完成\r\n\r\n- [x] Done\r\n\r\n***\r\n\r\n## 归档\r\n\r\n- [ ] Archived\r\n\r\n%% kanban:settings\r\n```\r\n{\"kanban-plugin\":\"board\",\"list-collapse\":[false,false,false]}\r\n```\r\n%%";
        fs::write(&path, source).unwrap();
        let mut document = Document::load(&path).unwrap();
        document.save(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        document.cards[0].column_id = "done".into();
        document.cards[1].text = "Edited".into();
        document.columns[2].title = "历史".into();
        document.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let loaded = Document::load(&path).unwrap();
        assert_eq!(
            (
                loaded.kind,
                loaded
                    .cards
                    .iter()
                    .map(|card| (card.text.as_str(), card.checked))
                    .collect::<Vec<_>>()
            ),
            (
                DocumentKind::Todo,
                vec![
                    ("Task\n\tDetails", false),
                    ("Edited", true),
                    ("Archived", false)
                ]
            )
        );
        assert!(saved.starts_with("---\r\nkanban-plugin: board\r\ncustom: kept\r\n---"));
        assert!(saved.contains("***\r\n\r\n## 历史"));
        assert!(saved.ends_with(source.split("%% kanban:settings").last().unwrap()));
        assert!(!saved.contains("workbench-data"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsidian_kanban_colors_survive_saving_and_replace_the_previous_color() {
        let root = temp_dir();
        let path = root.join("board.md");
        let source = "---\r\nkanban-plugin: board\r\ncustom: kept\r\n---\r\n\r\n## 待处理\r\n<!-- workbench-color:#d98ba2 -->\r\n栏目说明\r\n\r\n- [ ] Task\r\n\r\n***\r\n\r\n## 归档\r\n\r\n- [x] Archived\r\n\r\n%% kanban:settings\r\n```\r\n{\"kanban-plugin\":\"board\"}\r\n```\r\n%%";
        fs::write(&path, source).unwrap();
        let mut document = Document::load(&path).unwrap();
        document.save(&path).unwrap();
        document = Document::load(&path).unwrap();
        let original = serde_json::to_value(&document.columns).unwrap();
        document.columns[0] =
            serde_json::from_str(r##"{"id":"todo","title":"待处理","color":"#72a9b5"}"##).unwrap();
        document.save(&path).unwrap();
        document = Document::load(&path).unwrap();
        document.cards[0].text = "Edited".into();
        document.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let loaded = Document::load(&path).unwrap();
        let columns = serde_json::to_value(&loaded.columns).unwrap();
        assert_eq!(
            (
                original[0]["color"].as_str(),
                columns[0]["color"].as_str(),
                saved.matches("<!-- workbench-color:").count(),
                saved.contains("## 待处理\r\n<!-- workbench-color:#72a9b5 -->\r\n栏目说明\r\n"),
                saved.starts_with("---\r\nkanban-plugin: board\r\ncustom: kept\r\n---"),
                saved.contains("***\r\n\r\n## 归档\r\n"),
                saved.ends_with(source.split("%% kanban:settings").last().unwrap()),
                loaded.cards[0].text.as_str(),
                loaded.cards[1].checked,
            ),
            (
                Some("#d98ba2"),
                Some("#72a9b5"),
                1,
                true,
                true,
                true,
                true,
                "Edited",
                true
            ),
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ordinary_frontmatter_is_not_treated_as_a_kanban() {
        let root = temp_dir();
        let path = root.join("notes.md");
        fs::write(&path, "---\nproject: board\n---\n\n## Tasks\n\n- [ ] Item").unwrap();
        assert_eq!(Document::load(&path).unwrap().kind, DocumentKind::Markdown);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsidian_kanban_preserves_column_notes_and_adds_columns_before_the_archive() {
        let root = temp_dir();
        let path = root.join("board.md");
        fs::write(&path, "---\nkanban-plugin: board\n---\n\n## 待处理\n栏目说明\n\n- [ ] Task\n\n***\n\n## 归档\n\n- [ ] Archived\n").unwrap();
        let mut document = Document::load(&path).unwrap();
        document.add_column();
        document.cards[0].text = "Edited".into();
        document.save(&path).unwrap();
        assert_eq!(
            (
                Document::load(&path)
                    .unwrap()
                    .columns
                    .iter()
                    .map(|column| column.title.as_str())
                    .collect::<Vec<_>>(),
                fs::read_to_string(&path)
                    .unwrap()
                    .contains("## 待处理\n栏目说明\n")
            ),
            (vec!["待处理", "新栏目", "归档"], true)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsidian_canvas_round_trips_as_json_and_appears_in_the_workspace() {
        let root = temp_dir();
        let path = root.join("graph.canvas");
        let source = r#"{"nodes":[{"id":"one","type":"text","x":-10,"y":20,"width":250,"height":60,"text":"内容","color":"2"}],"edges":[],"custom":true}"#;
        fs::write(&path, source).unwrap();
        let mut document = Document::load(&path).unwrap();
        document.obsidian_canvas.as_mut().unwrap().nodes[0].text = Some("新内容".into());
        document.save(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            (
                document.kind,
                Workspace::load(&root).unwrap().entries[0].name.as_str(),
                saved["nodes"][0]["text"].as_str().unwrap(),
                saved["nodes"][0]["color"].as_str().unwrap(),
                saved["custom"].as_bool().unwrap()
            ),
            (DocumentKind::Canvas, "graph.canvas", "新内容", "2", true)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn markdown_with_metadata_examples_remains_plain_markdown() {
        let root = temp_dir();
        let path = root.join("examples.md");
        let markdown = "# Examples\n\n<!-- workbench-data:not application data -->\n\nMore text\n";
        fs::write(&path, markdown).unwrap();
        assert_eq!(Document::load(path).unwrap().markdown, markdown);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn saves_preserve_line_endings_without_duplicating_body() {
        let root = temp_dir();
        let path = root.join("notes.md");
        for markdown in ["", "# Notes", "# Notes\n", "# Notes\n\n"] {
            let document = Document {
                title: "<!-- workbench-data: -->".into(),
                markdown: markdown.into(),
                ..Document::default()
            };
            document.save(&path).unwrap();
            assert_eq!(Document::load(&path).unwrap(), document);
            assert!(!fs::read_to_string(&path).unwrap().contains("\"markdown\":"));
        }
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workspace_lists_recursively_and_persists_folder_colors() {
        let root = temp_dir();
        fs::create_dir_all(root.join("notes/deep")).unwrap();
        fs::create_dir(root.join("images")).unwrap();
        fs::write(root.join("notes/deep/task.md"), "task").unwrap();
        fs::write(root.join("images/photo.png"), b"image").unwrap();
        fs::write(root.join("skip.txt"), "skip").unwrap();
        let mut workspace = Workspace::load(&root).unwrap();
        workspace.set_folder_color("notes", "#e08098").unwrap();
        let loaded = Workspace::load(&root).unwrap();
        let notes = loaded
            .entries
            .iter()
            .find(|entry| entry.name == "notes")
            .unwrap();
        let images = loaded
            .entries
            .iter()
            .find(|entry| entry.name == "images")
            .unwrap();
        assert_eq!(notes.color.as_deref(), Some("#e08098"));
        assert_eq!(notes.children[0].children[0].name, "task.md");
        assert_eq!(images.children[0].name, "photo.png");
        fs::remove_dir_all(root).unwrap();
    }
}
