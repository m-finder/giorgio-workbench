#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod drawing;
mod history;
mod images;
#[cfg(target_os = "macos")]
mod macos;
mod markdown;
mod mindmap;
mod drawing_style;
mod style_color;
mod ui;
mod window;

use cpui::{Appearance, Color, Shortcut};
#[cfg(test)]
use giorgio_workbench::mindmap_render::ACCENT;
use giorgio_workbench::{
    export,
    model::{
        default_todo_columns, is_image_path, remap_folder_path, remap_folder_paths, Card, Document,
        DocumentKind, MindMapGroup, MindMapGroupKind, MindMapLayout, MindMapLinePattern,
        MindMapLineStyle, MindMapRelation, MindNode, Workspace, WorkspaceEntry,
    },
    palette,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const AUTOSAVE_MIN_MS: u64 = 100;
const AUTOSAVE_MAX_MS: u64 = 3_600_000;
const WORKSPACE_POLL_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq)]
struct FileStamp {
    modified: Option<SystemTime>,
    length: u64,
}

struct App {
    workspace: Option<Workspace>,
    demo: BTreeMap<PathBuf, Document>,
    demo_entries: Vec<WorkspaceEntry>,
    path: PathBuf,
    folder: PathBuf,
    document: Document,
    image: Option<cpui::Bitmap>,
    document_stamp: Option<FileStamp>,
    dirty: bool,
    workspace_checked_at: Instant,
    edited_at: Instant,
    search: String,
    markdown_mode: markdown::Mode,
    zoom: f32,
    pan: [f32; 2],
    canvas_views: BTreeMap<PathBuf, CanvasView>,
    selected_node: Option<String>,
    selected_nodes: BTreeSet<String>,
    new_name: String,
    create: Option<Create>,
    error: Option<String>,
    pending_color: Option<(PathBuf, Color, Instant)>,
    view: ui::ViewState,
    markdown_preview: markdown::Preview,
    revision: u64,
    state_path: Option<PathBuf>,
    settings: Settings,
    view_states: BTreeMap<PathBuf, SavedView>,
    last_state_save: Instant,
    state_changed_at: Option<Instant>,
    choose_workspace: bool,
}

enum ImageSource {
    Clipboard(cpui::ClipboardImage),
    File(PathBuf),
}

fn pasted_image(ui: &cpui::Ui<'_>) -> Option<ImageSource> {
    #[cfg(target_os = "macos")]
    if let Some(path) = macos::clipboard_image_file(ui).filter(|path| is_image_path(path)) {
        return Some(ImageSource::File(path));
    }
    ui.clipboard_image().map(ImageSource::Clipboard)
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    dark_mode: bool,
    theme_color: ThemeColor,
    autosave_enabled: bool,
    autosave_interval_ms: u64,
    window: window::WindowState,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ThemeColor {
    Green,
    Teal,
    Amber,
    Rose,
    Graphite,
    #[default]
    #[serde(other)]
    Blue,
}

impl ThemeColor {
    const OPTIONS: [(Self, &'static str); 6] = [
        (Self::Blue, "蓝色"),
        (Self::Green, "绿色"),
        (Self::Teal, "青色"),
        (Self::Amber, "琥珀"),
        (Self::Rose, "玫瑰"),
        (Self::Graphite, "石墨"),
    ];

    fn color(self, dark: bool) -> Color {
        let color = match self {
            Self::Blue => palette::BLUE,
            Self::Green => palette::MINT,
            Self::Teal => palette::TEAL,
            Self::Amber => palette::ORANGE,
            Self::Rose => palette::CORAL,
            Self::Graphite => palette::GREY,
        };
        if dark {
            color.mix(palette::SURFACE, 0.06)
        } else {
            color
        }
    }

    fn theme(self, dark: bool) -> cpui::Theme {
        let [
            background,
            foreground,
            surface,
            muted,
            muted_foreground,
            border,
            border_strong,
            secondary,
            secondary_foreground,
        ] = if dark {
            [
                0x222629, 0xedf0f2, 0x2b3034, 0x272c30, 0xadb4b9, 0x3f474d, 0x626d75, 0x353c41,
                0xe2e7ea,
            ]
            .map(Color::hex)
        } else {
            [
                palette::BACKGROUND,
                palette::INK,
                palette::SURFACE,
                Color::hex(0xeef0f2),
                Color::hex(0x6e747a),
                Color::hex(0xdce0e3),
                Color::hex(0xbdc2c6),
                Color::hex(0xe8ecef),
                palette::INK,
            ]
        };
        let accent = self.color(dark);
        let theme = if dark {
            cpui::Theme::dark()
        } else {
            cpui::Theme::light()
        };
        cpui::Theme {
            background,
            foreground,
            surface,
            muted,
            muted_foreground,
            border,
            border_strong,
            secondary,
            secondary_foreground,
            accent,
            accent_hover: accent.mix(if dark { palette::SURFACE } else { palette::INK }, 0.06),
            accent_active: accent.mix(palette::INK, 0.12),
            accent_foreground: palette::INK,
            success: palette::MINT,
            success_foreground: palette::INK,
            warning: palette::ORANGE,
            warning_foreground: palette::INK,
            danger: palette::CORAL,
            danger_hover: palette::CORAL.mix(
                if dark { palette::SURFACE } else { palette::INK },
                0.06,
            ),
            danger_active: palette::CORAL.mix(palette::INK, 0.12),
            danger_foreground: palette::INK,
            ring: accent.alpha(if dark { 0.40 } else { 0.28 }),
            selection: accent.alpha(if dark { 0.30 } else { 0.22 }),
            shadow: palette::INK.alpha(if dark { 0.22 } else { 0.04 }),
            scrim: palette::INK.alpha(if dark { 0.60 } else { 0.30 }),
            tooltip: foreground,
            tooltip_foreground: background,
            radius_sm: 6.0,
            radius: 8.0,
            radius_lg: 16.0,
            motion: 0.18,
            ..theme.with_font_size(14)
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct WorkspaceState {
    root: PathBuf,
    selected: Option<PathBuf>,
    expanded: std::collections::BTreeSet<PathBuf>,
    canvas_views: BTreeMap<PathBuf, CanvasView>,
    views: BTreeMap<PathBuf, SavedView>,
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct SavedView {
    zoom: Option<f32>,
    pan: Option<[f32; 2]>,
    markdown_mode: Option<markdown::Mode>,
    markdown: markdown::ReadingPosition,
    sidebar_collapsed: bool,
    sort_descending: bool,
    hidden_grid: bool,
    selected_node: Option<String>,
    selected_nodes: BTreeSet<String>,
    mindmap_style_open: bool,
    image_zoomed: bool,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct CanvasView {
    zoom: f32,
    pan: [f32; 2],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            theme_color: ThemeColor::default(),
            autosave_enabled: true,
            autosave_interval_ms: 700,
            window: window::WindowState::default(),
        }
    }
}

impl Settings {
    fn theme(&self, dark: bool) -> cpui::Theme {
        self.theme_color.theme(dark)
    }

    fn load(path: &Path) -> Self {
        let mut settings: Self = fs::read(path.with_file_name("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        settings.autosave_interval_ms = settings
            .autosave_interval_ms
            .clamp(AUTOSAVE_MIN_MS, AUTOSAVE_MAX_MS);
        settings
    }
}

#[derive(Clone, Copy)]
enum Create {
    Folder,
    Document(DocumentKind),
}

impl App {
    fn new() -> Self {
        let (demo, demo_entries, path) = demo_workspace();
        let document = demo[&path].clone();
        let mut app = Self {
            workspace: None,
            demo,
            demo_entries,
            folder: path.parent().unwrap().to_owned(),
            path,
            document,
            image: None,
            document_stamp: None,
            dirty: false,
            workspace_checked_at: Instant::now(),
            edited_at: Instant::now(),
            search: String::new(),
            markdown_mode: markdown::Mode::Split,
            zoom: 1.0,
            pan: [0.0, 0.0],
            canvas_views: BTreeMap::new(),
            selected_node: None,
            selected_nodes: BTreeSet::new(),
            new_name: String::new(),
            create: None,
            error: None,
            pending_color: None,
            view: ui::ViewState::default(),
            markdown_preview: markdown::Preview::default(),
            revision: 0,
            state_path: None,
            settings: Settings::default(),
            view_states: BTreeMap::new(),
            last_state_save: Instant::now(),
            state_changed_at: None,
            choose_workspace: false,
        };
        app.state_path = std::env::var_os(if cfg!(target_os = "windows") {
            "APPDATA"
        } else {
            "HOME"
        })
        .map(PathBuf::from)
        .map(|home| {
            home.join(if cfg!(target_os = "macos") {
                "Library/Application Support/Giorgio Workbench/workspace.json"
            } else if cfg!(target_os = "windows") {
                "Giorgio Workbench/workspace.json"
            } else {
                ".config/giorgio-workbench/workspace.json"
            })
        });
        if let Some(path) = &app.state_path {
            app.settings = Settings::load(path);
        }
        app.restore_workspace(std::env::args_os().nth(1).map(PathBuf::from));
        app
    }

    fn restore_workspace(&mut self, root: Option<PathBuf>) {
        let previous = self.workspace_state().map(|state| state.root);
        if let Some(path) = root.or(previous).filter(|path| path.is_dir()) {
            self.load_workspace(path);
        }
        self.choose_workspace = self.workspace.is_none();
    }

    fn workspace_state(&self) -> Option<WorkspaceState> {
        let bytes = fs::read(self.state_path.as_ref()?).ok()?;
        serde_json::from_slice(&bytes).ok().or_else(|| {
            serde_json::from_slice::<PathBuf>(&bytes)
                .ok()
                .map(|root| WorkspaceState {
                    root,
                    ..WorkspaceState::default()
                })
        })
    }

    fn save_workspace_state(&mut self) {
        if self.state_path.is_none() || self.workspace.is_none() {
            return;
        }
        self.remember_view();
        self.remember_canvas_view();
        let (Some(path), Some(workspace)) = (&self.state_path, &self.workspace) else {
            return;
        };
        let state = WorkspaceState {
            root: workspace.root.clone(),
            selected: find_entry(&workspace.entries, &self.path)
                .filter(|entry| !entry.is_dir)
                .map(|entry| entry.path.clone()),
            expanded: self
                .view
                .expanded
                .iter()
                .filter(|path| {
                    find_entry(&workspace.entries, path).is_some_and(|entry| entry.is_dir)
                })
                .cloned()
                .collect(),
            canvas_views: self.canvas_views.clone(),
            views: self.view_states.clone(),
        };
        let saved = (|| -> std::io::Result<()> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, serde_json::to_vec(&state)?)
        })();
        if let Err(error) = saved {
            self.error = Some(error.to_string());
        } else {
            self.last_state_save = Instant::now();
            self.state_changed_at = None;
        }
    }

    fn remember_view(&mut self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let mut saved = SavedView {
            sidebar_collapsed: self.view.sidebar_collapsed,
            sort_descending: self.view.sort_descending,
            hidden_grid: self.view.hide_surface_grid,
            selected_node: self.selected_node.clone(),
            selected_nodes: self.selected_nodes.clone(),
            mindmap_style_open: self.view.mindmap.style_open,
            image_zoomed: self.view.image_zoomed,
            ..self.view_states.get(&self.path).cloned().unwrap_or_default()
        };
        if self.document.kind == DocumentKind::Markdown {
            saved.markdown_mode = Some(self.markdown_mode);
            saved.markdown = self.markdown_preview.reading_position();
        }
        if self.document.kind == DocumentKind::MindMap || self.image.is_some() {
            saved.zoom = Some(self.zoom);
            saved.pan = Some(self.pan);
        }
        if self.view_states.get(&self.path) != Some(&saved) {
            self.view_states.insert(self.path.clone(), saved);
            self.state_changed_at = Some(Instant::now());
        }
    }

    fn restore_view(&mut self) {
        let Some(saved) = self.view_states.get(&self.path) else {
            return;
        };
        self.view.sidebar_collapsed = saved.sidebar_collapsed;
        self.view.sort_descending = saved.sort_descending;
        self.view.hide_surface_grid = saved.hidden_grid;
        self.view.image_zoomed = saved.image_zoomed;
        if self.document.kind == DocumentKind::Markdown {
            self.markdown_mode = saved.markdown_mode.unwrap_or_default();
            let path = self.workspace.as_ref().map_or_else(
                || self.path.clone(),
                |workspace| workspace.root.join(&self.path),
            );
            self.markdown_preview
                .restore_position(path, saved.markdown.clone());
        }
        if self.document.kind == DocumentKind::MindMap || self.image.is_some() {
            if let Some(zoom) = saved.zoom.filter(|zoom| zoom.is_finite() && *zoom > 0.0) {
                self.zoom = zoom;
            }
            if let Some(pan) = saved.pan.filter(|pan| pan.iter().all(|value| value.is_finite())) {
                self.pan = pan;
            }
        }
        if self.document.kind == DocumentKind::MindMap {
            self.selected_node = saved
                .selected_node
                .as_ref()
                .filter(|id| self.document.mind_nodes.iter().any(|node| &node.id == *id))
                .cloned();
            self.selected_nodes = saved
                .selected_nodes
                .iter()
                .filter(|id| self.document.mind_nodes.iter().any(|node| &node.id == *id))
                .cloned()
                .collect();
            self.view.mindmap.style_open = saved.mindmap_style_open;
        }
    }

    fn remember_canvas_view(&mut self) {
        if self.document.kind == DocumentKind::Canvas
            && !self.path.as_os_str().is_empty()
            && !self.view.drawing.fit_canvas
        {
            self.canvas_views.insert(
                self.path.clone(),
                CanvasView {
                    zoom: self.zoom,
                    pan: self.pan,
                },
            );
        }
    }

    fn restore_canvas_view(&mut self) {
        self.zoom = 1.0;
        self.pan = [0.0, 0.0];
        if self.document.kind != DocumentKind::Canvas {
            return;
        }
        if let Some(view) = self.canvas_views.get(&self.path).filter(|view| {
            view.zoom.is_finite() && view.zoom > 0.0 && view.pan.iter().all(|value| value.is_finite())
        }) {
            self.zoom = view.zoom;
            self.pan = view.pan;
        } else if self.document.obsidian_canvas.is_some() {
            self.view.drawing.fit_canvas();
        }
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty = true;
        self.edited_at = Instant::now();
    }

    fn set_dark_mode(&mut self, dark_mode: bool) {
        self.settings.dark_mode = dark_mode;
        self.save_settings();
    }

    fn set_theme_color(&mut self, theme_color: ThemeColor) {
        self.settings.theme_color = theme_color;
        self.save_settings();
    }

    fn set_autosave(&mut self, enabled: bool, interval_ms: u64) {
        self.settings.autosave_enabled = enabled;
        self.settings.autosave_interval_ms = interval_ms.clamp(AUTOSAVE_MIN_MS, AUTOSAVE_MAX_MS);
        self.save_settings();
    }

    fn save_settings(&mut self) {
        if let Some(path) = &self.state_path {
            let saved = (|| -> std::io::Result<()> {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(
                    path.with_file_name("settings.json"),
                    serde_json::to_vec(&self.settings)?,
                )
            })();
            if let Err(error) = saved {
                self.error = Some(error.to_string());
            }
        }
    }

    fn report(&mut self, result: std::io::Result<()>) -> bool {
        match result {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }

    fn save_document(&mut self) -> bool {
        self.remember_canvas_view();
        if !self.dirty || self.path.as_os_str().is_empty() || self.image.is_some() {
            self.dirty = false;
            return true;
        }
        let result = if let Some(workspace) = &self.workspace {
            self.document.save(workspace.root.join(&self.path))
        } else {
            self.demo.insert(self.path.clone(), self.document.clone());
            Ok(())
        };
        if self.report(result) {
            self.dirty = false;
            self.document_stamp = self
                .workspace
                .as_ref()
                .and_then(|workspace| file_stamp(&workspace.root.join(&self.path)));
            true
        } else {
            false
        }
    }

    fn refresh_external_changes(&mut self) {
        if self.workspace_checked_at.elapsed() < WORKSPACE_POLL_INTERVAL {
            return;
        }
        self.workspace_checked_at = Instant::now();
        let Some(root) = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.root.clone())
        else {
            return;
        };
        if let Ok(workspace) = Workspace::load(&root) {
            if self
                .workspace
                .as_ref()
                .is_some_and(|current| current.entries != workspace.entries)
            {
                self.workspace = Some(workspace);
            }
        }
        if self.dirty || self.path.as_os_str().is_empty() {
            return;
        }
        let path = root.join(&self.path);
        let Some(stamp) = file_stamp(&path) else {
            return;
        };
        if self.document_stamp == Some(stamp) {
            return;
        }
        match load_file(&path) {
            Ok((document, image)) => {
                let preserve_canvas_view = self.document.kind == DocumentKind::Canvas
                    && document.kind == DocumentKind::Canvas
                    && !self.view.drawing.fit_canvas;
                self.document = document;
                self.image = image;
                self.document_stamp = Some(stamp);
                self.revision = self.revision.wrapping_add(1);
                self.selected_node = None;
                self.selected_nodes.clear();
                self.view.drawing.reset();
                self.view.mindmap = mindmap::MindMapState::default();
                self.view.history = history::History::default();
                if !preserve_canvas_view {
                    self.restore_canvas_view();
                }
                self.restore_view();
            }
            Err(error) => {
                self.document_stamp = Some(stamp);
                self.error = Some(error.to_string());
            }
        }
    }

    fn markdown_image_path(&mut self, image: &ImageSource, copy: bool) -> io::Result<String> {
        const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'/')
            .remove(b':')
            .remove(b'-')
            .remove(b'_')
            .remove(b'.')
            .remove(b'~');
        let source = match image {
            ImageSource::Clipboard(_) => Path::new("image.png"),
            ImageSource::File(path) => {
                if !is_image_path(path) || !path.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "请选择有效的图片文件。",
                    ));
                }
                if !copy {
                    let path = path.to_string_lossy();
                    #[cfg(windows)]
                    let path = path.replace('\\', "/");
                    let prefix = if path.starts_with('/') {
                        "file://"
                    } else {
                        "file:///"
                    };
                    let url = percent_encoding::utf8_percent_encode(&path, ESCAPE);
                    return Ok(format!("{prefix}{url}"));
                }
                path.as_path()
            }
        };
        let workspace = self
            .workspace
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "请先选择工作区目录。"))?;
        let directory = workspace.root.join("images");
        fs::create_dir_all(&directory)?;
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let extension = source.extension().unwrap_or_default().to_string_lossy();
        let mut number = 1;
        let name = loop {
            let name = if number == 1 && matches!(image, ImageSource::File(_)) {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}-{number}.{extension}")
            };
            let path = directory.join(&name);
            if matches!(image, ImageSource::File(original) if *original == path) {
                break name;
            }
            match fs::File::create_new(&path) {
                Ok(mut file) => {
                    let result = match image {
                        ImageSource::Clipboard(image) => file.write_all(image.png()),
                        ImageSource::File(source) => fs::File::open(source)
                            .and_then(|mut input| io::copy(&mut input, &mut file))
                            .map(|_| ()),
                    };
                    if let Err(error) = result {
                        let _ = fs::remove_file(&path);
                        return Err(error);
                    }
                    break name;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(error),
            }
        };
        self.refresh();
        let depth = self.path.parent().map_or(0, |path| path.components().count());
        Ok(format!(
            "{}images/{}",
            "../".repeat(depth),
            percent_encoding::utf8_percent_encode(&name, ESCAPE),
        ))
    }

    fn open_document(&mut self, path: PathBuf) {
        self.view.selected_folder = None;
        if path == self.path || !self.save_document() {
            return;
        }
        self.remember_view();
        let loaded = if let Some(workspace) = &self.workspace {
            load_file(&workspace.root.join(&path))
        } else {
            self.demo
                .get(&path)
                .cloned()
                .map(|document| (document, None))
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "找不到文档"))
        };
        match loaded {
            Ok((document, image)) => {
                self.document = document;
                self.image = image;
                self.document_stamp = self
                    .workspace
                    .as_ref()
                    .and_then(|workspace| file_stamp(&workspace.root.join(&path)));
                self.revision = self.revision.wrapping_add(1);
                self.folder = path.parent().unwrap_or(Path::new("")).to_owned();
                self.path = path;
                self.selected_node = None;
                self.selected_nodes.clear();
                self.view.prepare_for_path(&self.path);
                self.restore_canvas_view();
                self.restore_view();
                self.save_workspace_state();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn load_workspace(&mut self, root: PathBuf) {
        if !self.save_document() {
            return;
        }
        self.save_workspace_state();
        if let Some((path, color, _)) = self.pending_color.take() {
            self.set_color(path, color);
        }
        match std::path::absolute(root).and_then(Workspace::load) {
            Ok(workspace) => {
                let state = self
                    .workspace_state()
                    .filter(|state| state.root == workspace.root);
                let selected = state.as_ref().and_then(|state| {
                    state.selected.as_ref().filter(|path| {
                        find_entry(&workspace.entries, path).is_some_and(|entry| !entry.is_dir)
                    })
                });
                let path = selected
                    .cloned()
                    .or_else(|| first_document(&workspace.entries));
                let restored_selection = selected.is_some();
                let (document, image) = match &path {
                    Some(path) => match load_file(&workspace.root.join(path)) {
                        Ok(doc) => doc,
                        Err(error) => {
                            self.error = Some(error.to_string());
                            return;
                        }
                    },
                    None => (
                        Document {
                            title: "欢迎".into(),
                            markdown: "# 新的工作区\n\n点击左侧 ＋ 创建文档或文件夹。".into(),
                            ..Document::default()
                        },
                        None,
                    ),
                };
                self.path = path.unwrap_or_else(|| PathBuf::from("欢迎.md"));
                self.folder = self.path.parent().unwrap_or(Path::new("")).to_owned();
                self.workspace = Some(workspace);
                self.document = document;
                self.image = image;
                self.document_stamp = self
                    .workspace
                    .as_ref()
                    .and_then(|workspace| file_stamp(&workspace.root.join(&self.path)));
                self.view = ui::ViewState::default();
                self.canvas_views.clear();
                self.view_states.clear();
                if let Some(state) = state {
                    self.canvas_views = state.canvas_views;
                    self.view_states = state.views;
                    self.view.expanded = state
                        .expanded
                        .into_iter()
                        .filter(|path| {
                            self.workspace.as_ref().is_some_and(|workspace| {
                                find_entry(&workspace.entries, path)
                                    .is_some_and(|entry| entry.is_dir)
                            })
                        })
                        .collect();
                }
                if !restored_selection {
                    self.view.prepare_for_path(&self.path);
                } else {
                    self.view.remember_path(&self.path);
                }
                self.restore_canvas_view();
                self.selected_node = None;
                self.selected_nodes.clear();
                self.restore_view();
                self.choose_workspace = false;
                self.revision = self.revision.wrapping_add(1);
                self.revision = self.revision.wrapping_add(1);
                self.save_workspace_state();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn open_workspace(&mut self, ui: &mut cpui::Ui<'_>) {
        let mut dialog = cpui::FileDialog::open_folder().title("选择默认工作区目录");
        if let Some(workspace) = &self.workspace {
            dialog = dialog.directory(workspace.root.clone());
        }
        #[cfg(target_os = "macos")]
        if macos::show_workspace_dialog(ui, &dialog, &self.view.workspace_selection).is_some() {
            return;
        }
        ui.show_file_dialog("workspace", dialog);
    }

    fn refresh(&mut self) {
        if let Some(workspace) = &self.workspace {
            match Workspace::load(&workspace.root) {
                Ok(workspace) => self.workspace = Some(workspace),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
    }

    fn set_color(&mut self, path: PathBuf, color: Color) {
        let color = color_hex(color);
        if let Some(workspace) = &mut self.workspace {
            let result = workspace.set_folder_color(path, color);
            self.report(result);
        } else {
            set_demo_color(&mut self.demo_entries, &path, &color);
        }
    }

    fn duplicate_entry(&mut self, path: PathBuf) {
        if path == self.path && !self.save_document() {
            return;
        }
        let result = (|| {
            let mut number = 1;
            loop {
                let mut name = path.file_stem().unwrap_or_default().to_os_string();
                name.push(" 副本");
                if number > 1 {
                    name.push(format!(" {number}"));
                }
                if let Some(extension) = path.extension() {
                    name.push(".");
                    name.push(extension);
                }
                let copy = path.with_file_name(name);
                if let Some(workspace) = &self.workspace {
                    let mut source = fs::File::open(workspace.root.join(&path))?;
                    let destination = workspace.root.join(&copy);
                    match fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&destination)
                    {
                        Ok(mut file) => {
                            let result = io::copy(&mut source, &mut file).map(|_| ());
                            if result.is_err() {
                                drop(file);
                                let _ = fs::remove_file(destination);
                            }
                            break result;
                        }
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                } else if !self.demo.contains_key(&copy)
                    && find_entry(&self.demo_entries, &copy).is_none()
                {
                    let document = self
                        .demo
                        .get(&path)
                        .cloned()
                        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到文档"))?;
                    self.demo.insert(copy.clone(), document);
                    insert_demo_entry(&mut self.demo_entries, entry(&copy, false, None));
                    break Ok(());
                }
                number += 1;
            }
        })();
        if self.report(result) {
            self.refresh();
        }
    }

    fn delete_entry(&mut self, path: PathBuf) {
        let current = path == self.path;
        if current && !self.save_document() {
            return;
        }
        let result = if let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) {
            fs::remove_file(root.join(&path))
        } else if self.demo.remove(&path).is_some()
            && take_demo_entry(&mut self.demo_entries, &path).is_some()
        {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "找不到文档"))
        };
        if !self.report(result) {
            return;
        }
        self.canvas_views.remove(&path);
        self.refresh();
        if current {
            self.folder.clear();
            self.clear_document();
            self.save_workspace_state();
        }
    }

    fn clear_document(&mut self) {
        self.path.clear();
        self.document = Document::default();
        self.document_stamp = None;
        self.image = None;
        self.dirty = false;
        self.selected_node = None;
        self.selected_nodes.clear();
        self.view.prepare_for_path(&self.path);
        self.revision = self.revision.wrapping_add(1);
    }

    fn rename_target_exists(&self, source: &Path, target: &Path) -> bool {
        if let Some(workspace) = &self.workspace {
            let target = workspace.root.join(target);
            match target.symlink_metadata() {
                Err(error) => error.kind() != io::ErrorKind::NotFound,
                Ok(metadata) if metadata.is_symlink() => true,
                Ok(_) => match (target.canonicalize(), workspace.root.join(source).canonicalize()) {
                    (Ok(target), Ok(source)) => target != source,
                    _ => true,
                },
            }
        } else {
            self.demo.contains_key(target) || find_entry(&self.demo_entries, target).is_some()
        }
    }

    fn rename_folder(&mut self, source: &Path, name: &str) -> bool {
        let name = name.trim();
        if !valid_entry_name(name) {
            self.error = Some("名称不能为空，也不能包含路径分隔符或特殊字符。".into());
            return false;
        }
        self.change_entry(source, Some(&source.with_file_name(name)), true)
    }

    fn has_entry(&self, path: &Path, is_dir: bool) -> bool {
        let entries = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.entries.as_slice())
            .unwrap_or(&self.demo_entries);
        find_entry(entries, path).is_some_and(|entry| entry.is_dir == is_dir)
            && self.workspace.as_ref().is_none_or(|workspace| {
                path.ancestors()
                    .take_while(|p| !p.as_os_str().is_empty())
                    .all(|p| {
                        workspace.root.join(p).symlink_metadata().is_ok_and(|m| {
                            if p == path && !is_dir {
                                m.is_file()
                            } else {
                                m.is_dir()
                            }
                        })
                    })
            })
    }

    fn change_entry(&mut self, source: &Path, target: Option<&Path>, is_dir: bool) -> bool {
        if !self.has_entry(source, is_dir) {
            let message = if is_dir { "找不到文件夹。" } else { "找不到文件。" };
            self.error = Some(message.into());
            return false;
        }
        if let Some(target) = target {
            if target == source {
                return true;
            }
            if is_dir && target.starts_with(source) {
                self.error = Some("不能将文件夹移入自身或其子文件夹。".into());
                return false;
            }
            if !target
                .parent()
                .is_some_and(|p| p.as_os_str().is_empty() || self.has_entry(p, true))
            {
                self.error = Some("找不到目标文件夹。".into());
                return false;
            }
            if self.rename_target_exists(source, target) {
                self.error = Some("同名文件或文件夹已存在。".into());
                return false;
            }
        }
        let current = self.path.starts_with(source);
        if current && !self.save_document() {
            return false;
        }
        if let Some(workspace) = &mut self.workspace {
            let path = workspace.root.join(source);
            let result = match target {
                Some(target) => fs::rename(path, workspace.root.join(target)),
                None => fs::remove_dir_all(path),
            };
            if let Err(error) = result {
                self.error = Some(error.to_string());
                self.refresh();
                return false;
            }
            if is_dir {
                let result = workspace.update_folder_colors(source, target);
                self.report(result);
            }
            self.refresh();
        } else if let Some(mut entry) = take_demo_entry(&mut self.demo_entries, source) {
            if let Some(target) = target {
                entry.name = target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                move_demo_entry(&mut entry, target.to_owned());
                insert_demo_entry(&mut self.demo_entries, entry);
            }
            remap_folder_paths(&mut self.demo, source, target);
        }

        self.update_entry_state(source, target);
        self.save_workspace_state();
        true
    }

    fn update_entry_state(&mut self, source: &Path, target: Option<&Path>) {
        let remap = |path| remap_folder_path(path, source, target);
        self.view.selected_folder = self.view.selected_folder.take().and_then(remap);
        self.folder = remap(std::mem::take(&mut self.folder))
            .unwrap_or_else(|| source.parent().unwrap_or(Path::new("")).to_owned());
        self.view.expanded = std::mem::take(&mut self.view.expanded)
            .into_iter()
            .filter_map(remap)
            .collect();
        if let Some(target) = target.filter(|path| path.parent() != source.parent()) {
            for parent in target.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()) {
                self.view.expanded.insert(parent.to_owned());
            }
        }
        self.pending_color = self
            .pending_color
            .take()
            .and_then(|(path, color, time)| Some((remap(path)?, color, time)));
        remap_folder_paths(&mut self.canvas_views, source, target);
        remap_folder_paths(&mut self.view_states, source, target);
        if !self.path.starts_with(source) {
            return;
        }
        let Some(path) = remap(self.path.clone()) else {
            self.clear_document();
            return;
        };
        if self.path == source {
            self.folder = path.parent().unwrap_or(Path::new("")).to_owned();
        }
        self.path = path;
        self.view.remember_path(&self.path);
        if self.image.is_none() && self.document.kind == DocumentKind::Markdown {
            let path = self.workspace.as_ref().map_or_else(
                || self.path.clone(),
                |workspace| workspace.root.join(&self.path),
            );
            let position = self.markdown_preview.reading_position();
            self.markdown_preview.restore_position(path, position);
        }
    }

    fn creation_parent(&self, kind: Create) -> &Path {
        match kind {
            Create::Folder => self.view.selected_folder.as_deref().unwrap_or(Path::new("")),
            Create::Document(_) => &self.folder,
        }
    }

    fn create_entry(&mut self, kind: Create) {
        let name = self.new_name.trim().to_owned();
        if !valid_entry_name(&name) {
            self.error = Some("名称不能为空，也不能包含路径分隔符或特殊字符。".into());
            return;
        }
        let path = self.creation_parent(kind).join(match kind {
            Create::Folder => name.clone(),
            Create::Document(_) => format!("{}.md", name.trim_end_matches(".md")),
        });
        if self
            .workspace
            .as_ref()
            .is_some_and(|w| w.root.join(&path).exists())
            || (self.workspace.is_none()
                && (self.demo.contains_key(&path)
                    || find_entry(&self.demo_entries, &path).is_some()))
        {
            self.error = Some("同名文件或文件夹已存在。".into());
            return;
        }
        if !self.save_document() {
            return;
        }
        let result = match kind {
            Create::Folder => {
                if let Some(workspace) = &self.workspace {
                    fs::create_dir(workspace.root.join(&path))
                } else {
                    insert_demo_entry(&mut self.demo_entries, entry(&path, true, None));
                    Ok(())
                }
            }
            Create::Document(kind) => {
                let document = new_document(name.trim_end_matches(".md"), kind);
                if let Some(workspace) = &self.workspace {
                    document.save(workspace.root.join(&path))
                } else {
                    self.demo.insert(path.clone(), document);
                    insert_demo_entry(&mut self.demo_entries, entry(&path, false, None));
                    Ok(())
                }
            }
        };
        if self.report(result) {
            self.refresh();
            self.create = None;
            self.new_name.clear();
            match kind {
                Create::Folder => {
                    if let Some(parent) = &self.view.selected_folder {
                        self.view.expanded.insert(parent.clone());
                    }
                    self.folder = path;
                }
                Create::Document(_) => {
                    self.path.clear();
                    self.open_document(path);
                }
            }
        }
    }

    fn rename_document(&mut self, name: &str) -> bool {
        let name = name.trim();
        if !valid_entry_name(name) {
            self.error = Some("名称不能为空，也不能包含路径分隔符或特殊字符。".into());
            return false;
        }
        let extension = self
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("md");
        let title = name.trim_end_matches(&format!(".{extension}"));
        if title.is_empty() {
            self.error = Some("名称不能为空。".into());
            return false;
        }
        let path = self.path.with_file_name(format!("{title}.{extension}"));
        if path != self.path && self.rename_target_exists(&self.path, &path) {
            self.error = Some("同名文件或文件夹已存在。".into());
            return false;
        }
        if !self.save_document() {
            return false;
        }
        if path != self.path {
            if let Some(workspace) = &self.workspace {
                let source = workspace.root.join(&self.path);
                if source.exists() && !self.report(fs::rename(source, workspace.root.join(&path))) {
                    return false;
                }
            } else {
                self.demo.remove(&self.path);
                rename_demo_entry(&mut self.demo_entries, &self.path, &path);
            }
        }
        if let Some(view) = self.canvas_views.remove(&self.path) {
            self.canvas_views.insert(path.clone(), view);
        }
        self.path = path;
        if self.image.is_some() {
            self.document.title = self
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into();
            self.document_stamp = self
                .workspace
                .as_ref()
                .and_then(|workspace| file_stamp(&workspace.root.join(&self.path)));
        } else {
            self.document.title = title.to_owned();
            self.changed();
            self.save_document();
        }
        self.refresh();
        self.save_workspace_state();
        true
    }

    fn export_png(&mut self, ui: &mut cpui::Ui<'_>) {
        ui.show_file_dialog(
            "export",
            cpui::FileDialog::save_file()
                .filter("PNG", &["png"])
                .file_name(format!("{}.png", self.document.title)),
        );
    }
}

impl cpui::App for App {
    fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
        #[cfg(target_os = "macos")]
        {
            macos::set_application_icon();
            if macos::about_requested(ui) {
                self.open_about(ui);
            }
        }
        if ui.window() != cpui::Window::MAIN {
            self.render(ui);
            return;
        }
        if self.settings.window.update(ui) {
            self.save_settings();
        }
        let selection = match ui.file_dialog_outcome("workspace") {
            Some(cpui::FileDialogOutcome::Chosen([path])) => Some(Ok(path.clone())),
            Some(cpui::FileDialogOutcome::Unavailable) => Some(Err(())),
            _ => None,
        };
        #[cfg(target_os = "macos")]
        let selection = self.view.workspace_selection.take().or(selection);
        match selection {
            Some(Ok(path)) => self.load_workspace(path),
            Some(Err(())) => self.error = Some("无法打开目录选择窗口，请重试。".into()),
            None => {}
        }
        if self.choose_workspace && self.error.is_none() {
            self.choose_workspace = false;
            self.open_workspace(ui);
        }
        if let Some([path]) = ui.file_dialog_result("export") {
            let result = match self.document.kind {
                DocumentKind::Markdown => markdown::export_png(
                    path,
                    &self.document.markdown,
                    ui.theme(),
                    (
                        self.workspace
                            .as_ref()
                            .map_or(Path::new("."), |workspace| workspace.root.as_path()),
                        &self.path,
                    ),
                ),
                DocumentKind::Canvas => {
                    export::export_canvas_document_png(path, &self.document, ui.theme())
                }
                DocumentKind::MindMap => {
                    export::export_mindmap_document_png(path, &self.document, ui.theme())
                }
                _ => Ok(()),
            };
            self.report(result);
        }
        if ui.shortcut_pressed(Shortcut::command('o')) {
            self.open_workspace(ui);
        }
        self.refresh_external_changes();
        let canvas_view = (self.zoom, self.pan);
        self.render_with_history(ui);
        #[cfg(target_os = "macos")]
        macos::pen_cursor(ui, std::mem::take(&mut self.view.drawing.pen_hovered));
        self.remember_view();
        if self.document.kind == DocumentKind::Canvas && canvas_view != (self.zoom, self.pan) {
            self.save_workspace_state();
        }
        if self
            .state_changed_at
            .is_some_and(|at| at.elapsed() >= Duration::from_millis(350))
            && self.last_state_save.elapsed() >= Duration::from_millis(350)
        {
            self.save_workspace_state();
        } else if let Some(at) = self.state_changed_at {
            ui.request_repaint_after(Duration::from_millis(350).saturating_sub(at.elapsed()));
        }
        if ui.shortcut_pressed(Shortcut::command('s')) {
            self.save_document();
            ui.request_repaint();
        }
        if self.workspace.is_some() {
            ui.request_repaint_after(WORKSPACE_POLL_INTERVAL);
        }
        if let Some((_, _, edited_at)) = &self.pending_color {
            let remaining = Duration::from_millis(400).saturating_sub(edited_at.elapsed());
            if remaining.is_zero() {
                if let Some((path, color, _)) = self.pending_color.take() {
                    self.set_color(path, color);
                }
            } else {
                ui.request_repaint_after(remaining);
            }
        }
        if self.dirty && self.settings.autosave_enabled {
            let remaining = Duration::from_millis(self.settings.autosave_interval_ms)
                .saturating_sub(self.edited_at.elapsed());
            if remaining.is_zero() {
                self.save_document();
                ui.request_repaint();
            } else {
                ui.request_repaint_after(remaining);
            }
        }
    }

    fn close_requested(&mut self, window: cpui::Window) -> bool {
        if window != cpui::Window::MAIN {
            return true;
        }
        if !self.save_document() {
            return false;
        }
        self.save_workspace_state();
        self.save_settings();
        true
    }
}

#[cfg(test)]
fn theme(dark: bool) -> cpui::Theme {
    ThemeColor::default().theme(dark)
}

fn valid_entry_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;
    Some(FileStamp {
        modified: metadata.modified().ok(),
        length: metadata.len(),
    })
}

fn load_file(path: &Path) -> io::Result<(Document, Option<cpui::Bitmap>)> {
    if is_image_path(path) {
        let image = images::load(path)
            .map_err(|error| io::Error::other(format!("图片无法预览：{error}")))?;
        Ok((
            Document {
                title: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                ..Document::default()
            },
            Some(image),
        ))
    } else {
        Document::load(path).map(|document| (document, None))
    }
}

fn first_document(entries: &[WorkspaceEntry]) -> Option<PathBuf> {
    entries.iter().find_map(|entry| {
        if entry.is_dir {
            first_document(&entry.children)
        } else if is_image_path(&entry.path) {
            None
        } else {
            Some(entry.path.clone())
        }
    })
}
fn find_entry<'a>(entries: &'a [WorkspaceEntry], path: &Path) -> Option<&'a WorkspaceEntry> {
    entries.iter().find_map(|e| {
        if e.path == path {
            Some(e)
        } else {
            find_entry(&e.children, path)
        }
    })
}
fn color_hex(color: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8
    )
}
fn set_demo_color(entries: &mut [WorkspaceEntry], path: &Path, color: &str) {
    for entry in entries {
        if entry.path == path {
            entry.color = Some(color.into());
        }
        set_demo_color(&mut entry.children, path, color);
    }
}
fn entry(path: &Path, is_dir: bool, color: Option<&str>) -> WorkspaceEntry {
    WorkspaceEntry {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: path.to_owned(),
        is_dir,
        color: color.map(str::to_owned),
        children: Vec::new(),
    }
}
fn insert_demo_entry(entries: &mut Vec<WorkspaceEntry>, new: WorkspaceEntry) {
    let parent = new.path.parent().unwrap_or(Path::new(""));
    if parent.as_os_str().is_empty() {
        entries.push(new);
    } else {
        for entry in entries {
            if entry.path == parent {
                entry.children.push(new);
                return;
            }
            if parent.starts_with(&entry.path) {
                insert_demo_entry(&mut entry.children, new);
                return;
            }
        }
    }
}
fn rename_demo_entry(entries: &mut [WorkspaceEntry], path: &Path, renamed: &Path) {
    for item in entries {
        if item.path == path {
            *item = entry(renamed, false, None);
            return;
        }
        rename_demo_entry(&mut item.children, path, renamed);
    }
}

fn take_demo_entry(entries: &mut Vec<WorkspaceEntry>, path: &Path) -> Option<WorkspaceEntry> {
    let index = entries.iter().position(|entry| path.starts_with(&entry.path))?;
    if entries[index].path == path {
        Some(entries.remove(index))
    } else {
        take_demo_entry(&mut entries[index].children, path)
    }
}

fn move_demo_entry(entry: &mut WorkspaceEntry, path: PathBuf) {
    entry.path = path;
    for child in &mut entry.children {
        let path = entry.path.join(&child.name);
        move_demo_entry(child, path);
    }
}

fn new_document(title: &str, kind: DocumentKind) -> Document {
    Document {
        title: title.into(),
        kind,
        columns: if kind == DocumentKind::Todo {
            default_todo_columns()
        } else {
            Vec::new()
        },
        markdown: if kind == DocumentKind::Markdown {
            format!("# {title}\n\n")
        } else {
            String::new()
        },
        mind_nodes: if kind == DocumentKind::MindMap {
            vec![MindNode {
                id: "root".into(),
                text: title.into(),
                pos: [0.0, 0.0],
                parent: None,
                ..MindNode::default()
            }]
        } else {
            Vec::new()
        },
        ..Document::default()
    }
}

const DEMO_FOLDER: &str = "海岛漫游（演示）";

fn demo_workspace() -> (BTreeMap<PathBuf, Document>, Vec<WorkspaceEntry>, PathBuf) {
    let mut board = new_document("出发准备", DocumentKind::Todo);
    board.cards = [
        ("下载离线地图", "todo"),
        ("给相机和备用电池充电", "todo"),
        ("把防晒霜和雨衣放进背包", "todo"),
        ("挑选看日落的地点", "in_progress"),
        ("规划沿海骑行路线", "in_progress"),
        ("订好往返船票", "done"),
        ("预订渔港旁的民宿", "done"),
    ]
    .into_iter()
    .map(|(text, column_id)| Card {
        text: text.into(),
        checked: column_id == "done",
        column_id: column_id.into(),
    })
    .collect();

    let mut itinerary = new_document("两日行程", DocumentKind::Markdown);
    itinerary.markdown = "# 两日行程

## 第一天 · 从渔港到灯塔

坐早班船上岛。在码头租两辆自行车，沿着海岸线往西骑。

| 时间 | 地点 | 安排 |
| --- | --- | --- |
| 09:00 | 渔港 | 逛早市，吃一碗鱼丸面 |
| 14:00 | 白沙湾 | 拾贝壳，画一艘帆船 |
| 17:00 | 西岸灯塔 | 等落日，拍灯塔剪影 |

## 第二天 · 海边的清晨

- [ ] 到东岸看日出
- [ ] 在老街挑两张明信片
- [ ] 午饭后还车，坐船返程

> 如果下雨，就去港口的旧书店躲一会儿。
"
    .into();

    let mut map = new_document("取景灵感", DocumentKind::MindMap);
    map.mind_nodes = [
        ("root", "海岛光影", [0.0, 0.0], None),
        ("dawn", "晨雾里的渔船", [-220.0, -90.0], Some("root")),
        ("noon", "白墙上的树影", [-220.0, 90.0], Some("root")),
        ("dusk", "落日下的灯塔", [220.0, -90.0], Some("root")),
        ("night", "水面上的渔火", [220.0, 90.0], Some("root")),
    ]
    .into_iter()
    .map(|(id, text, pos, parent)| MindNode {
        id: id.into(),
        text: text.into(),
        pos,
        parent: parent.map(str::to_owned),
        ..MindNode::default()
    })
    .collect();

    let mut sketch = new_document("帆船速写", DocumentKind::Canvas);
    sketch.strokes = vec![
        vec![
            [-132.0, 54.0],
            [132.0, 54.0],
            [87.0, 94.0],
            [-95.0, 94.0],
            [-132.0, 54.0],
        ],
        vec![[0.0, 54.0], [0.0, -146.0]],
        vec![[-10.0, -128.0], [-110.0, 40.0], [-10.0, 40.0], [-10.0, -128.0]],
        vec![[10.0, -95.0], [98.0, 40.0], [10.0, 40.0], [10.0, -95.0]],
        vec![[0.0, -146.0], [52.0, -132.0], [0.0, -118.0]],
        vec![[-200.0, 106.0], [-60.0, 106.0]],
        vec![[-22.0, 106.0], [190.0, 106.0]],
        vec![[-95.0, 124.0], [64.0, 124.0]],
    ];

    let folder = Path::new(DEMO_FOLDER);
    let mut root = entry(folder, true, Some(&color_hex(palette::TEAL)));
    let mut docs = BTreeMap::new();
    for document in [board, itinerary, map, sketch] {
        let path = folder.join(format!("{}.md", document.title));
        root.children.push(entry(&path, false, None));
        docs.insert(path, document);
    }
    let initial_path = root.children[0].path.clone();
    (docs, vec![root], initial_path)
}

fn main() -> Result<(), cpui::Error> {
    let app = App::new();
    let options = cpui::Options::new("")
        .icon(
            cpui::Bitmap::from_png(include_bytes!("../assets/gw.png"))
                .expect("embedded app icon must be a valid PNG"),
        )
        .app_id("com.giorgio.gw")
        .size(1260, 820)
        .integrated_title_bar(true)
        .min_size(880, 560)
        .themes(app.settings.theme(false), app.settings.theme(true))
        .appearance(if app.settings.dark_mode {
            Appearance::Dark
        } else {
            Appearance::Light
        })
        .locale(cpui::Locale::zh_cn());
    cpui::run(
        app.settings.window.options(options),
        app,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_WORKSPACE: AtomicUsize = AtomicUsize::new(0);

    pub(crate) struct TestWorkspace(pub(crate) PathBuf);

    impl TestWorkspace {
        pub(crate) fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "giorgio-workbench-app-{}-{}",
                std::process::id(),
                NEXT_WORKSPACE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for TestWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(super) fn app() -> App {
        let (demo, demo_entries, path) = demo_workspace();
        App {
            document: demo[&path].clone(),
            image: None,
            folder: path.parent().unwrap().to_owned(),
            path,
            workspace: None,
            demo,
            demo_entries,
            document_stamp: None,
            dirty: false,
            workspace_checked_at: Instant::now(),
            edited_at: Instant::now(),
            search: String::new(),
            markdown_mode: markdown::Mode::Split,
            zoom: 1.0,
            pan: [0.0, 0.0],
            canvas_views: BTreeMap::new(),
            selected_node: None,
            selected_nodes: BTreeSet::new(),
            new_name: String::new(),
            create: None,
            error: None,
            pending_color: None,
            view: ui::ViewState::default(),
            markdown_preview: markdown::Preview::default(),
            revision: 0,
            state_path: None,
            settings: Settings::default(),
            view_states: BTreeMap::new(),
            last_state_save: Instant::now(),
            state_changed_at: None,
            choose_workspace: false,
        }
    }

    #[test]
    fn closing_about_keeps_unsaved_document_changes() {
        let mut app = app();
        app.dirty = true;
        assert!(cpui::App::close_requested(&mut app, cpui::Window::named("about")) && app.dirty);
    }

    #[test]
    fn pasted_images_keep_existing_files() {
        let root = TestWorkspace::new();
        fs::create_dir(root.0.join("images")).unwrap();
        fs::write(root.0.join("images/image-1.png"), b"existing image").unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        let image =
            cpui::ClipboardImage::from_png(include_bytes!("../assets/gw.png").to_vec()).unwrap();
        let path = app
            .markdown_image_path(&ImageSource::Clipboard(image.clone()), true)
            .unwrap();
        assert_eq!(
            (
                path.as_str(),
                fs::read(root.0.join("images/image-1.png")).unwrap(),
                fs::read(root.0.join(&path)).unwrap(),
            ),
            (
                "images/image-2.png",
                b"existing image".to_vec(),
                image.into_png()
            ),
        );
    }

    #[test]
    fn first_launch_requests_a_directory_only_once() {
        let root = TestWorkspace::new();
        let mut app = app();
        app.state_path = Some(root.0.join("workspace.json"));
        app.restore_workspace(None);
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        let (id, dialog) = context.frame(&mut target, &mut app).file_dialog.unwrap();
        context.input.file_dialog = Some((id, Vec::new()));
        assert_eq!(
            (
                dialog.kind,
                context.frame(&mut target, &mut app).file_dialog
            ),
            (cpui::FileDialogKind::OpenFolder, None),
        );
    }

    #[test]
    fn reopening_loads_the_default_directory() {
        let root = TestWorkspace::new();
        let mut first = app();
        first.state_path = Some(root.0.join("workspace.json"));
        first.load_workspace(root.0.clone());
        let mut reopened = app();
        reopened.state_path = first.state_path.clone();
        reopened.restore_workspace(None);
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        assert_eq!(
            (
                reopened
                    .workspace
                    .as_ref()
                    .map(|workspace| &workspace.root)
                    .cloned(),
                context.frame(&mut target, &mut reopened).file_dialog
            ),
            (Some(root.0.clone()), None),
        );
    }

    #[test]
    fn reopening_restores_the_selected_file_and_expanded_folders() {
        let root = TestWorkspace::new();
        fs::create_dir(root.0.join("notes")).unwrap();
        fs::create_dir(root.0.join("other")).unwrap();
        for path in ["a.md", "notes/b.md", "other/c.md"] {
            new_document(path, DocumentKind::Markdown)
                .save(root.0.join(path))
                .unwrap();
        }
        let mut first = app();
        first.state_path = Some(root.0.join("workspace.json"));
        first.load_workspace(root.0.clone());
        first.open_document(PathBuf::from("notes/b.md"));
        first.view.expanded.remove(Path::new("notes"));
        first.view.expanded.insert(PathBuf::from("other"));
        first.save_workspace_state();

        let mut reopened = app();
        reopened.state_path = first.state_path.clone();
        reopened.restore_workspace(None);
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        context.frame(&mut target, &mut reopened);
        let state = reopened.workspace_state().unwrap();

        assert_eq!(
            (
                reopened.path,
                state.selected,
                state.expanded,
                reopened.view.expanded,
            ),
            (
                PathBuf::from("notes/b.md"),
                Some(PathBuf::from("notes/b.md")),
                [PathBuf::from("other")].into_iter().collect(),
                [PathBuf::from("other")].into_iter().collect(),
            ),
        );
    }

    #[test]
    fn reopening_restores_the_selected_image() {
        let root = TestWorkspace::new();
        fs::write(root.0.join("photo.png"), include_bytes!("../assets/gw.png")).unwrap();
        let mut first = app();
        first.state_path = Some(root.0.join("workspace.json"));
        first.load_workspace(root.0.clone());
        first.open_document(PathBuf::from("photo.png"));
        let mut reopened = app();
        reopened.state_path = first.state_path.clone();
        reopened.restore_workspace(None);
        assert_eq!(
            (
                reopened.path,
                reopened.document.title,
                reopened.image.map(|image| image.size())
            ),
            (
                PathBuf::from("photo.png"),
                "photo.png".into(),
                first.image.map(|image| image.size())
            ),
        );
    }

    #[test]
    fn canvas_views_survive_switching_documents_and_reopening() {
        let root = TestWorkspace::new();
        new_document("drawing", DocumentKind::Canvas)
            .save(root.0.join("drawing.md"))
            .unwrap();
        fs::write(
            root.0.join("graph.canvas"),
            r#"{"nodes":[{"id":"one","type":"text","x":800,"y":400,"width":250,"height":60,"text":"内容"}],"edges":[]}"#,
        )
        .unwrap();
        let mut first = app();
        first.state_path = Some(root.0.join("workspace.json"));
        first.load_workspace(root.0.clone());
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        context.frame(&mut target, &mut first);
        first.zoom = 0.7;
        first.pan = [125.0, -90.0];
        first.open_document(PathBuf::from("graph.canvas"));
        context.frame(&mut target, &mut first);
        first.zoom = 1.8;
        first.pan = [-240.0, 160.0];
        first.open_document(PathBuf::from("drawing.md"));
        context.frame(&mut target, &mut first);
        let drawing_view = (first.zoom, first.pan);
        cpui::App::close_requested(&mut first, cpui::Window::MAIN);

        let mut reopened = app();
        reopened.state_path = first.state_path.clone();
        reopened.restore_workspace(None);
        context.frame(&mut target, &mut reopened);
        context.frame(&mut target, &mut reopened);
        let reopened_view = (reopened.zoom, reopened.pan);
        reopened.open_document(PathBuf::from("graph.canvas"));
        context.frame(&mut target, &mut reopened);
        context.frame(&mut target, &mut reopened);

        assert_eq!(
            (drawing_view, reopened_view, (reopened.zoom, reopened.pan)),
            (
                (0.7, [125.0, -90.0]),
                (0.7, [125.0, -90.0]),
                (1.8, [-240.0, 160.0]),
            ),
        );
    }

    #[test]
    fn canvas_views_survive_external_updates() {
        for path in ["drawing.md", "graph.canvas"] {
            let root = TestWorkspace::new();
            let mut document = new_document("drawing", DocumentKind::Canvas);
            if path.ends_with(".canvas") {
                document.obsidian_canvas = Some(Default::default());
            }
            document.save(root.0.join(path)).unwrap();
            let mut app = app();
            app.load_workspace(root.0.clone());
            let mut context = cpui::Context::new(theme(false));
            let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
            context.frame(&mut target, &mut app);
            app.zoom = 0.6;
            app.pan = [180.0, -120.0];
            if let Some(canvas) = &mut document.obsidian_canvas {
                canvas.add_text_node(800.0, 400.0);
            } else {
                document.strokes.push(vec![[800.0, 400.0]]);
            }
            document.save(root.0.join(path)).unwrap();
            app.workspace_checked_at = Instant::now() - WORKSPACE_POLL_INTERVAL;
            app.refresh_external_changes();
            context.frame(&mut target, &mut app);

            assert_eq!(
                (app.zoom, app.pan, app.document, app.dirty),
                (0.6, [180.0, -120.0], document, false),
            );
        }
    }

    #[test]
    fn renaming_and_saving_an_image_preserves_its_bytes() {
        let root = TestWorkspace::new();
        fs::write(root.0.join("photo.png"), include_bytes!("../assets/gw.png")).unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.open_document(PathBuf::from("photo.png"));
        assert!(app.rename_document("renamed"));
        app.changed();
        app.save_document();
        assert_eq!(
            (
                app.path,
                app.document.title,
                app.dirty,
                root.0.join("photo.png").exists(),
                fs::read(root.0.join("renamed.png")).unwrap(),
            ),
            (
                PathBuf::from("renamed.png"),
                "renamed.png".into(),
                false,
                false,
                include_bytes!("../assets/gw.png").to_vec(),
            ),
        );
    }

    #[test]
    fn externally_changed_images_reload_in_the_preview() {
        let root = TestWorkspace::new();
        fs::write(root.0.join("photo.png"), include_bytes!("../assets/gw.png")).unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.open_document(PathBuf::from("photo.png"));
        image::RgbImage::from_pixel(30, 20, image::Rgb([212, 48, 64]))
            .save(root.0.join("photo.png"))
            .unwrap();
        app.workspace_checked_at = Instant::now() - WORKSPACE_POLL_INTERVAL;
        app.refresh_external_changes();
        assert_eq!(
            (app.error, app.image.map(|image| image.size())),
            (None, Some((30, 20))),
        );
    }

    #[test]
    fn switching_directories_updates_the_default() {
        let root = TestWorkspace::new();
        let next = TestWorkspace::new();
        let mut app = app();
        app.state_path = Some(root.0.join("workspace.json"));
        app.load_workspace(root.0.clone());
        app.choose_workspace = true;
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        let (id, dialog) = context.frame(&mut target, &mut app).file_dialog.unwrap();
        context.input.file_dialog = Some((id, vec![next.0.clone()]));
        context.frame(&mut target, &mut app);
        let mut reopened = self::app();
        reopened.state_path = app.state_path.clone();
        reopened.restore_workspace(None);
        assert_eq!(
            (dialog.directory, reopened.workspace.unwrap().root),
            (Some(root.0.clone()), next.0.clone()),
        );
    }

    #[test]
    fn missing_default_directory_requests_a_new_directory() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        fs::write(&path, serde_json::to_vec(&root.0.join("missing")).unwrap()).unwrap();
        let mut app = app();
        app.state_path = Some(path);
        app.restore_workspace(None);
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        assert!(context.frame(&mut target, &mut app).file_dialog.is_some());
    }

    #[test]
    fn switching_directories_saves_pending_colors_to_the_old_directory() {
        let root = TestWorkspace::new();
        let next = TestWorkspace::new();
        fs::create_dir(root.0.join("notes")).unwrap();
        fs::create_dir(next.0.join("notes")).unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.pending_color = Some((PathBuf::from("notes"), ACCENT, Instant::now()));
        app.load_workspace(next.0.clone());
        assert_eq!(
            (
                Workspace::load(&root.0).unwrap().entries[0].color.clone(),
                app.workspace.as_ref().unwrap().entries[0].color.clone(),
                app.pending_color.is_none(),
            ),
            (Some(color_hex(ACCENT)), None, true),
        );
    }

    #[test]
    fn failed_directory_switch_keeps_the_default() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        let mut app = app();
        app.state_path = Some(path.clone());
        app.load_workspace(root.0.clone());
        app.load_workspace(root.0.join("missing"));
        assert_eq!(
            serde_json::from_slice::<PathBuf>(&fs::read(path).unwrap()).unwrap(),
            root.0,
        );
    }

    #[test]
    fn external_reload_updates_the_document_kind() {
        let root = TestWorkspace::new();
        let path = root.0.join("note.md");
        new_document("note", DocumentKind::MindMap)
            .save(&path)
            .unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        let mut document = new_document("note", DocumentKind::Canvas);
        document.strokes.push(vec![[0.0, 0.0], [10.0, 20.0]]);
        document.save(&path).unwrap();
        app.workspace_checked_at = Instant::now() - WORKSPACE_POLL_INTERVAL;
        app.refresh_external_changes();
        assert_eq!(app.document, document);
    }

    #[test]
    fn external_workspace_and_document_changes_are_refreshed() {
        let root = TestWorkspace::new();
        fs::write(root.0.join("note.md"), "before").unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        fs::write(root.0.join("note.md"), "updated outside the app").unwrap();
        fs::write(root.0.join("new.md"), "new file").unwrap();
        app.workspace_checked_at = Instant::now() - WORKSPACE_POLL_INTERVAL;

        app.refresh_external_changes();

        assert_eq!(
            (
                app.document.markdown.as_str(),
                find_entry(
                    &app.workspace.as_ref().unwrap().entries,
                    Path::new("new.md"),
                )
                .is_some(),
            ),
            ("updated outside the app", true),
        );
    }

    #[test]
    fn external_document_changes_do_not_replace_unsaved_edits() {
        let root = TestWorkspace::new();
        fs::write(root.0.join("note.md"), "before").unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.document.markdown = "unsaved edit".into();
        app.dirty = true;
        fs::write(root.0.join("note.md"), "updated outside the app").unwrap();
        app.workspace_checked_at = Instant::now() - WORKSPACE_POLL_INTERVAL;

        app.refresh_external_changes();

        assert_eq!(app.document.markdown, "unsaved edit");
    }

    #[test]
    fn appearance_settings_persist_without_changing_documents() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        let workspace = serde_json::to_vec(&root.0).unwrap();
        fs::write(&path, &workspace).unwrap();
        let mut app = app();
        let document = app.document.clone();
        app.state_path = Some(path.clone());
        for dark in [true, false] {
            app.set_dark_mode(dark);
            assert_eq!(
                (
                    Settings::load(&path).dark_mode,
                    app.dirty,
                    &app.document,
                    fs::read(&path).unwrap()
                ),
                (dark, false, &document, workspace.clone()),
            );
        }
    }

    #[test]
    fn theme_color_settings_persist_without_changing_documents() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        let workspace = serde_json::to_vec(&root.0).unwrap();
        fs::write(&path, &workspace).unwrap();
        let mut app = app();
        app.state_path = Some(path.clone());
        app.set_dark_mode(true);
        app.set_autosave(false, 12_500);
        let document = app.document.clone();
        for dirty in [false, true] {
            app.dirty = dirty;
            for (color, _) in ThemeColor::OPTIONS {
                app.set_theme_color(color);
                let settings = Settings::load(&path);
                assert_eq!(
                    (
                        settings.theme_color,
                        settings.dark_mode,
                        settings.autosave_enabled,
                        settings.autosave_interval_ms,
                        app.dirty,
                        &app.document,
                        fs::read(&path).unwrap(),
                    ),
                    (
                        color,
                        true,
                        false,
                        12_500,
                        dirty,
                        &document,
                        workspace.clone()
                    ),
                );
            }
        }
    }

    #[test]
    fn autosave_settings_persist_without_changing_documents() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        let mut app = app();
        app.state_path = Some(path.clone());
        app.set_dark_mode(true);
        let document = app.document.clone();
        app.set_autosave(false, 12_500);
        let settings = Settings::load(&path);
        assert_eq!(
            (
                settings.autosave_enabled,
                settings.autosave_interval_ms,
                settings.dark_mode,
                app.dirty,
                app.document,
            ),
            (false, 12_500, true, false, document),
        );
    }

    #[test]
    fn legacy_settings_keep_autosave_enabled() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        fs::write(
            path.with_file_name("settings.json"),
            r#"{"dark_mode":true}"#,
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(
            (
                settings.dark_mode,
                settings.autosave_enabled,
                settings.autosave_interval_ms,
                settings.theme_color,
            ),
            (true, true, 700, ThemeColor::Blue),
        );
    }

    #[test]
    fn unknown_theme_colors_keep_existing_preferences() {
        let root = TestWorkspace::new();
        let path = root.0.join("workspace.json");
        fs::write(
            path.with_file_name("settings.json"),
            r#"{"dark_mode":true,"autosave_enabled":false,"autosave_interval_ms":12500,"theme_color":"future-theme"}"#,
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(
            (
                settings.theme_color,
                settings.dark_mode,
                settings.autosave_enabled,
                settings.autosave_interval_ms,
            ),
            (ThemeColor::Blue, true, false, 12_500),
        );
    }

    #[test]
    fn theme_color_presets_keep_accent_text_readable() {
        let luminance = |color: Color| {
            let linear = |value: f32| {
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        };
        for (color, _) in ThemeColor::OPTIONS {
            let settings = Settings {
                theme_color: color,
                ..Settings::default()
            };
            for dark in [false, true] {
                let theme = settings.theme(dark);
                let background = luminance(theme.accent);
                let foreground = luminance(theme.accent_foreground);
                let contrast =
                    (background.max(foreground) + 0.05) / (background.min(foreground) + 0.05);
                assert!(contrast >= 4.5, "{color:?}, dark={dark}: {contrast}");
            }
        }
    }

    #[test]
    fn autosave_waits_for_the_configured_delay_before_writing_to_disk() {
        let root = TestWorkspace::new();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.document.markdown = "自动保存内容".into();
        app.settings.autosave_interval_ms = 60_000;
        app.changed();
        app.edited_at = Instant::now() - Duration::from_secs(30);
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        context.frame(&mut target, &mut app);
        let pending = app.dirty && !root.0.join(&app.path).exists();
        app.edited_at = Instant::now() - Duration::from_secs(61);
        context.frame(&mut target, &mut app);
        assert_eq!(
            (
                pending,
                app.dirty,
                Document::load(root.0.join(&app.path)).unwrap().markdown
            ),
            (true, false, "自动保存内容".into()),
        );
    }

    #[test]
    fn disabled_autosave_keeps_changes_until_manual_save() {
        let mut app = app();
        app.settings.autosave_enabled = false;
        app.document.markdown = "等待手动保存".into();
        app.changed();
        app.edited_at = Instant::now() - Duration::from_secs(3601);
        let mut context = cpui::Context::new(theme(false));
        let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        context.frame(&mut target, &mut app);
        let pending = app.dirty && app.demo[&app.path].markdown != app.document.markdown;
        app.save_document();
        assert_eq!(
            (pending, app.dirty, app.demo[&app.path].markdown.as_str()),
            (true, false, "等待手动保存"),
        );
    }

    #[test]
    fn real_workspace_allows_names_used_by_demo() {
        let root = TestWorkspace::new();
        let mut app = app();
        fs::create_dir(root.0.join(DEMO_FOLDER)).unwrap();
        app.load_workspace(root.0.clone());
        app.folder = PathBuf::from(DEMO_FOLDER);
        app.new_name = "两日行程.md".into();
        app.create_entry(Create::Document(DocumentKind::Markdown));
        assert!(root.0.join(DEMO_FOLDER).join("两日行程.md").is_file(), "{:?}", app.error);
    }

    #[test]
    fn duplicating_files_preserves_bytes_and_skips_existing_names() {
        for extension in ["md", "canvas", "png"] {
            let root = TestWorkspace::new();
            fs::create_dir(root.0.join("notes")).unwrap();
            let path = PathBuf::from(format!("notes/note.{extension}"));
            let first = root.0.join(format!("notes/note 副本.{extension}"));
            let second = root.0.join(format!("notes/note 副本 2.{extension}"));
            let third = PathBuf::from(format!("notes/note 副本 3.{extension}"));
            let source = b"# original\r\n\xff\x00";
            fs::write(root.0.join(&path), source).unwrap();
            fs::write(&first, b"existing").unwrap();
            fs::create_dir(&second).unwrap();
            let mut app = app();
            app.workspace = Some(Workspace::load(&root.0).unwrap());
            app.duplicate_entry(path.clone());
            assert_eq!(
                (
                    app.error,
                    fs::read(root.0.join(&path)).unwrap(),
                    fs::read(&first).unwrap(),
                    second.is_dir(),
                    fs::read(root.0.join(&third)).unwrap(),
                    find_entry(&app.workspace.as_ref().unwrap().entries, &third).is_some(),
                ),
                (
                    None,
                    source.to_vec(),
                    b"existing".to_vec(),
                    true,
                    source.to_vec(),
                    true
                ),
            );
        }
    }

    #[test]
    fn duplicating_demo_documents_keeps_pending_edits_and_adds_a_tree_entry() {
        let mut app = app();
        let path = app.path.clone();
        let first = path.with_file_name("出发准备 副本.md");
        let second = path.with_file_name("出发准备 副本 2.md");
        app.document.markdown = "尚未保存".into();
        app.changed();
        app.duplicate_entry(path.clone());
        app.duplicate_entry(path.clone());
        assert_eq!(
            (
                app.error,
                &app.path,
                app.dirty,
                &app.demo[&first],
                &app.demo[&second],
                find_entry(&app.demo_entries, &second).is_some(),
            ),
            (None, &path, false, &app.document, &app.document, true),
        );
    }

    #[test]
    fn renaming_a_document_preserves_pending_changes_on_disk() {
        for kind in [
            DocumentKind::Markdown,
            DocumentKind::Todo,
            DocumentKind::Canvas,
            DocumentKind::MindMap,
        ] {
            let root = TestWorkspace::new();
            fs::create_dir(root.0.join("notes")).unwrap();
            let old_path = PathBuf::from("notes/旧名称.md");
            new_document("旧名称", kind)
                .save(root.0.join(&old_path))
                .unwrap();
            let mut app = app();
            app.load_workspace(root.0.clone());
            app.document.markdown.push_str("尚未保存的内容");
            app.changed();
            let renamed = app.rename_document(" 新名称.md ");
            let path = PathBuf::from("notes/新名称.md");
            assert_eq!(
                (
                    renamed,
                    &app.path,
                    app.document.title.as_str(),
                    Document::load(root.0.join(&path)).unwrap(),
                    root.0.join(&old_path).exists(),
                    find_entry(&app.workspace.as_ref().unwrap().entries, &path).is_some(),
                    app.dirty,
                ),
                (
                    true,
                    &path,
                    "新名称",
                    app.document.clone(),
                    false,
                    true,
                    false
                ),
            );
        }
    }

    #[test]
    fn renaming_a_document_can_change_only_its_case() {
        let root = TestWorkspace::new();
        new_document("note", DocumentKind::Markdown)
            .save(root.0.join("note.md"))
            .unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        let renamed = app.rename_document("Note");
        assert_eq!(
            (
                renamed,
                app.document.title.as_str(),
                &app.path,
                app.workspace.as_ref().unwrap().entries[0].name.as_str(),
            ),
            (true, "Note", &PathBuf::from("Note.md"), "Note.md"),
        );
    }

    #[test]
    fn renaming_an_obsidian_canvas_preserves_its_extension_and_data() {
        let root = TestWorkspace::new();
        fs::write(root.0.join("旧名称.canvas"), r#"{"nodes":[{"id":"one","type":"text","x":0,"y":0,"width":250,"height":60,"text":"内容"}],"edges":[]}"#).unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        assert!(app.rename_document("新名称.canvas"));
        assert_eq!(
            (
                app.path.clone(),
                Document::load(root.0.join("新名称.canvas"))
                    .unwrap()
                    .obsidian_canvas
            ),
            (
                PathBuf::from("新名称.canvas"),
                app.document.obsidian_canvas.clone()
            )
        );
    }

    #[test]
    fn invalid_or_existing_names_leave_documents_unchanged() {
        let root = TestWorkspace::new();
        new_document("原名称", DocumentKind::Markdown)
            .save(root.0.join("原名称.md"))
            .unwrap();
        fs::write(root.0.join("同名.md"), "已有内容").unwrap();
        fs::create_dir(root.0.join("文件夹.md")).unwrap();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.open_document(PathBuf::from("原名称.md"));
        app.document.markdown.push_str("未保存内容");
        app.changed();
        let document = app.document.clone();
        for name in [
            "",
            " ",
            ".",
            "..",
            ".md",
            "../越界",
            "无效?",
            "同名",
            "文件夹",
        ] {
            let renamed = app.rename_document(name);
            assert_eq!(
                (
                    renamed,
                    &app.path,
                    &app.document,
                    app.dirty,
                    fs::read_to_string(root.0.join("同名.md")).unwrap(),
                ),
                (
                    false,
                    &PathBuf::from("原名称.md"),
                    &document,
                    true,
                    "已有内容".into()
                ),
            );
        }
    }

    #[test]
    fn renaming_the_empty_workspace_placeholder_creates_the_document() {
        let root = TestWorkspace::new();
        let mut app = app();
        app.load_workspace(root.0.clone());
        let renamed = app.rename_document("第一篇");
        assert_eq!(
            (
                renamed,
                Document::load(root.0.join("第一篇.md")).unwrap().title,
                root.0.join("欢迎.md").exists(),
            ),
            (true, "第一篇".into(), false),
        );
    }

    #[test]
    fn extension_only_document_name_is_rejected() {
        let root = TestWorkspace::new();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.new_name = ".md".into();
        app.create_entry(Create::Document(DocumentKind::Markdown));
        assert!(app.error.is_some() && !root.0.join(".md").exists());
    }

    #[test]
    fn welcome_name_replaces_empty_workspace_placeholder() {
        let root = TestWorkspace::new();
        let mut app = app();
        app.load_workspace(root.0.clone());
        app.new_name = "欢迎.md".into();
        app.create_entry(Create::Document(DocumentKind::Todo));
        assert_eq!(app.document.kind, DocumentKind::Todo);
    }

    #[test]
    fn all_document_views_render_without_a_window() {
        for dark in [false, true] {
            for kind in [
                DocumentKind::Markdown,
                DocumentKind::Todo,
                DocumentKind::Canvas,
                DocumentKind::MindMap,
            ] {
                let mut app = app();
                app.settings.dark_mode = dark;
                app.document = new_document("界面检查", kind);
                app.document.markdown =
                    "# Preview\n\n- [ ] Task\n\n| One | Two |\n| --- | --- |\n| A | B |".into();
                if kind == DocumentKind::Todo {
                    app.document = app.demo[&app.path].clone();
                    for title in ["待验收", "暂缓"] {
                        app.document.add_column();
                        app.document.columns.last_mut().unwrap().title = title.into();
                    }
                }
                app.document.strokes.push(vec![[0.0, 0.0], [100.0, 100.0]]);
                let mut target = cpui::Offscreen::new(1260.0, 820.0, 1.0).unwrap();
                let mut context = cpui::Context::new(theme(dark));
                context.frame(&mut target, &mut app);
                context.frame(&mut target, &mut app);
                assert_eq!(
                    context.frame(&mut target, &mut app).damaged,
                    0.0,
                    "{kind:?} redraws while idle"
                );
                if let Ok(directory) = std::env::var("WORKBENCH_PREVIEW_DIR") {
                    fs::create_dir_all(&directory).unwrap();
                    let snapshot = target.snapshot();
                    let bytes: Vec<u8> = snapshot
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
                        .collect();
                    image::save_buffer(
                        Path::new(&directory).join(format!(
                            "{kind:?}-{}.png",
                            if dark { "dark" } else { "light" }
                        )),
                        &bytes,
                        snapshot.width,
                        snapshot.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
    }
}
