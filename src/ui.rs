use crate::style_color::{color_popover, format_color};
use crate::*;
use cpui::{Color, IconName, Rect, Ui};
use giorgio_workbench::mindmap_render::parse_map_color;
use giorgio_workbench::model::is_image_path;
use std::collections::BTreeSet;

const IMAGE_ZOOM_MIN: f32 = 0.05;
const IMAGE_ZOOM_MAX: f32 = 8.0;

pub(crate) const COLORS: [Color; 6] = [
    palette::CORAL,
    palette::ORANGE,
    palette::MINT,
    palette::TEAL,
    palette::BLUE,
    palette::PURPLE,
];

pub(crate) fn module_toolbar<R>(ui: &mut Ui<'_>, controls: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let theme = ui.theme();
    ui.flow()
        .w_fill()
        .p(8)
        .gap(8)
        .items_center()
        .bg(theme.surface)
        .border(1, theme.border)
        .rounded(theme.radius)
        .children(controls)
}

pub(crate) fn toolbar_group<R>(ui: &mut Ui<'_>, controls: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row().gap(4).items_center().children(controls)
}

fn copy_image_menu_item(
    ui: &mut Ui<'_>,
    error: &mut Option<String>,
    load: impl FnOnce() -> Result<cpui::Bitmap, String>,
) {
    if ui.menu_item("复制图片").icon(IconName::Copy).clicked() {
        match load().and_then(|image| {
            cpui::ClipboardImage::from_bitmap(&image).ok_or_else(|| "无法编码图片".to_owned())
        }) {
            Ok(image) => ui.copy_image(image),
            Err(reason) => *error = Some(format!("复制图片失败：{reason}")),
        }
    }
}

#[derive(Default)]
pub(crate) struct ViewState {
    #[cfg(target_os = "macos")]
    pub(crate) workspace_selection: macos::WorkspaceSelection,
    pub(crate) drawing: crate::drawing::DrawingState,
    pub(crate) mindmap: crate::mindmap::MindMapState,
    pub(crate) history: crate::history::History,
    pub(crate) hide_surface_grid: bool,
    pub(crate) expanded: BTreeSet<PathBuf>,
    pub(crate) sort_descending: bool,
    pub(crate) sidebar_collapsed: bool,
    revealed_path: PathBuf,
    selected_card: Option<usize>,
    editing_card: Option<usize>,
    card_preview: Option<(usize, Rect)>,
    card_landing: Option<CardLanding>,
    column_editor: Option<ColumnEditor>,
    recent_column_colors: Vec<Color>,
    removing_column: Option<String>,
    reveal_column: bool,
    color_folder: Option<(PathBuf, Color)>,
    removing_folder: Option<PathBuf>,
    document_name: Option<String>,
    file_name: Option<EntryRename>,
    about_image: Option<cpui::Bitmap>,
    pub(crate) image_zoomed: bool,
    collapse_icon: Option<(Color, cpui::Bitmap)>,
    theme_swatches: [[Option<cpui::Bitmap>; ThemeColor::OPTIONS.len()]; 2],
    transition_started: Option<Instant>,
}

impl ViewState {
    pub(crate) fn end_document_editing(&mut self) {
        self.selected_card = None;
        self.editing_card = None;
        self.card_preview = None;
        self.card_landing = None;
        self.column_editor = None;
        self.removing_column = None;
        self.drawing.stop_editing();
    }

    pub(crate) fn prepare_for_path(&mut self, path: &Path) {
        if self.revealed_path != path {
            self.transition_started =
                (!self.revealed_path.as_os_str().is_empty()).then(Instant::now);
            for ancestor in path.ancestors().skip(1) {
                self.expanded.insert(ancestor.to_owned());
            }
            self.remember_path(path);
            self.end_document_editing();
            self.document_name = None;
            self.file_name = None;
            self.image_zoomed = false;
            self.reveal_column = false;
            self.recent_column_colors.clear();
            self.drawing.reset();
            self.mindmap = crate::mindmap::MindMapState::default();
            self.history = crate::history::History::default();
        }
    }

    pub(crate) fn remember_path(&mut self, path: &Path) {
        self.revealed_path = path.to_owned();
    }
}

#[derive(Clone)]
struct ColumnEditor {
    id: Option<String>,
    title: String,
}

#[derive(Clone, Copy)]
struct CardDrag {
    index: usize,
    grab: (f32, f32),
    size: (f32, f32),
}

impl CardDrag {
    fn preview_rect(self, (x, y): (f32, f32)) -> Rect {
        Rect::new(x - self.grab.0, y - self.grab.1, self.size.0, self.size.1)
    }
}

struct CardLanding {
    index: usize,
    source_index: usize,
    source: String,
    from: Rect,
    started: Duration,
}

#[derive(Default)]
struct CardSlots {
    centres: Vec<(f32, f32)>,
    shifts: Vec<f32>,
    space: f32,
}

struct EntryDrag {
    path: PathBuf,
    is_dir: bool,
    label: String,
}

struct EntryRename {
    path: PathBuf,
    is_dir: bool,
    name: String,
    select_all: bool,
}

impl EntryRename {
    fn new(entry: &WorkspaceEntry) -> Self {
        Self {
            path: entry.path.clone(),
            is_dir: entry.is_dir,
            name: entry_label(entry).to_owned(),
            select_all: true,
        }
    }
}

fn entry_label(entry: &WorkspaceEntry) -> &str {
    if entry.is_dir {
        &entry.name
    } else {
        entry.name.trim_end_matches(".md")
    }
}

fn file_icon(path: &Path) -> IconName {
    if is_image_path(path) {
        IconName::Image
    } else {
        IconName::FileText
    }
}

fn sidebar_color(mut color: Color, theme: &cpui::Theme) -> Color {
    let luminance = |c: Color| {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    };
    let highlight = theme.muted.mix(theme.selection, theme.selection.a);
    let background = luminance(highlight) + 0.05;
    let step = if theme.is_dark() { 0.05 } else { -0.05 };
    for _ in 0..20 {
        let foreground = luminance(color) + 0.05;
        if foreground.max(background) / foreground.min(background) >= 4.5 {
            return color;
        }
        color.r = (color.r + step).clamp(0.0, 1.0);
        color.g = (color.g + step).clamp(0.0, 1.0);
        color.b = (color.b + step).clamp(0.0, 1.0);
    }
    theme.foreground
}

enum TreeAction {
    Open(PathBuf),
    Rename(EntryRename),
    Move(EntryDrag, PathBuf),
    Folder(PathBuf),
    Toggle(PathBuf),
    Color(PathBuf, Color),
    SetColor(PathBuf, Color),
    Duplicate(PathBuf),
    Delete(PathBuf),
}

impl App {
    pub(crate) fn open_about(&mut self, ui: &mut Ui<'_>) {
        ui.open_window(
            cpui::Window::named("about"),
            cpui::Options::new("")
                .size(440, 198)
                .integrated_title_bar(true)
                .resizable(false)
                .parent(cpui::Window::MAIN)
                .centered(),
        );
    }

    pub(crate) fn render(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        if ui.window() == cpui::Window::named("settings") {
            let mut enabled = self.settings.autosave_enabled;
            let mut seconds = self.settings.autosave_interval_ms as f64 / 1000.0;
            let mut interval_changed = false;
            ui.column()
                .fill()
                .gap(0)
                .bg(theme.background)
                .children(|ui| {
                    #[cfg(target_os = "macos")]
                    {
                        let height = ui.title_bar_insets().height.max(44.0);
                        crate::macos::align_window_buttons(ui, height);
                        ui.row()
                            .w_fill()
                            .h(height)
                            .items_center()
                            .justify_center()
                            .drag_window()
                            .children(|ui| {
                                ui.text("设置").font_semibold();
                            });
                    }
                    ui.column()
                        .fill()
                        .m(16)
                        .mt(if cfg!(target_os = "macos") { 4 } else { 16 })
                        .px(16)
                        .gap(0)
                        .rounded(12)
                        .bg(theme.surface)
                        .border(1, theme.border)
                        .children(|ui| {
                            let (_, row) = ui
                                .row()
                                .fill()
                                .items_center()
                                .justify_between()
                                .children_with_response(|ui| {
                                    ui.text("自动保存").font_medium();
                                    ui.switch(&mut enabled, "").aria_label("自动保存").mr(-8);
                                });
                            if row.hovered() {
                                ui.set_cursor(cpui::CursorIcon::Pointer);
                            }
                            if row.clicked() {
                                enabled = !enabled;
                                ui.request_repaint();
                            }
                            ui.separator();
                            ui.row().fill().gap(6).items_center().children(|ui| {
                                ui.text("停止编辑后");
                                ui.spacer();
                                interval_changed = ui
                                    .number_input(
                                        &mut seconds,
                                        AUTOSAVE_MIN_MS as f64 / 1000.0
                                            ..=AUTOSAVE_MAX_MS as f64 / 1000.0,
                                    )
                                    .step(0.1)
                                    .decimals(1)
                                    .aria_label("自动保存间隔")
                                    .small()
                                    .w(72)
                                    .changed();
                                ui.text("秒").text_sm().muted();
                            });
                        });
                });
            if interval_changed || enabled != self.settings.autosave_enabled {
                self.set_autosave(enabled, (seconds * 1000.0).round() as u64);
            }
            return;
        }
        if ui.window() == cpui::Window::named("about") {
            let title_bar_height = ui.title_bar_insets().height;
            ui.column()
                .fill()
                .pt(title_bar_height.max(20.0))
                .px(16)
                .pb(4)
                .bg(theme.surface)
                .drag_window()
                .items_center()
                .children(|ui| {
                    ui.separator();
                    ui.image(self.view.about_image.get_or_insert_with(|| {
                        cpui::Bitmap::from_png(include_bytes!("../assets/about.png"))
                            .expect("embedded about image must be a valid PNG")
                    }))
                    .size(52, 52)
                    .mt(14);
                    ui.text("Coding is life, life is fancy.")
                        .font_semibold()
                        .text_size(16)
                        .w_fill()
                        .text_align(cpui::Align::Center)
                        .mt(34);
                    ui.spacer();
                    if let Some(url) = ui
                        .rich_text(|text| {
                            text.text("© Giorgio Workbench by ").muted();
                            text.link("M-finder", "https://github.com/m-finder/giorgio-workbench");
                            text.text(format!(", 2026-{}", chrono::Local::now().format("%Y")))
                                .muted();
                        })
                        .text_size(12)
                        .clicked_key()
                    {
                        markdown::open_link(url);
                    }
                });
            if ui.key_pressed(cpui::Key::Escape) || ui.shortcut_pressed(Shortcut::command('w')) {
                ui.close_window();
            }
            return;
        }
        self.view.prepare_for_path(&self.path);
        let sidebar = ui.animate_with(
            "sidebar-visible",
            if self.view.sidebar_collapsed {
                0.0
            } else {
                1.0
            },
            cpui::Motion::new(0.24).cubic_bezier(0.2, 0.0, 0.0, 1.0),
        );
        let reveal = if theme.motion > 0.0 {
            self.view.transition_started.map_or(1.0, |started| {
                (started.elapsed().as_secs_f32() / theme.motion).min(1.0)
            })
        } else {
            1.0
        };
        if reveal < 1.0 {
            ui.request_repaint();
        }
        let reveal = 1.0 - (1.0 - reveal).powi(3);
        ui.column()
            .fill()
            .gap(0)
            .bg(theme.background)
            .children(|ui| {
                self.toolbar(ui, sidebar);
                ui.row()
                    .fill()
                    .gap(0)
                    .items_stretch()
                    .bg(theme.background)
                    .children(|ui| {
                        if sidebar > 0.0 {
                            ui.column()
                                .w(248.0 * sidebar)
                                .h_fill()
                                .overflow_hidden()
                                .opacity(sidebar)
                                .children(|ui| {
                                    ui.with_theme(
                                        cpui::Theme {
                                            accent: sidebar_color(theme.accent, &theme),
                                            motion: 0.0,
                                            ..theme
                                        },
                                        |ui| self.sidebar(ui),
                                    );
                                });
                        }
                        ui.key("document-content", |ui| {
                            ui.column().fill().p(16).gap(12).children(|ui| {
                                if self.image.is_some() || self.document.kind == DocumentKind::Todo {
                                    module_toolbar(ui, |ui| self.document_actions(ui));
                                }
                                ui.column()
                                    .fill()
                                    .opacity(0.55 + 0.45 * reveal)
                                    .offset(0, 8.0 * (1.0 - reveal))
                                    .children(|ui| {
                                        if let Some(image) = &self.image {
                                            ui.key(("image-preview", &self.path), |ui| {
                                                let previous = ui.local("image-area", || {
                                                    None::<(cpui::Response, (f32, f32), [f32; 2])>
                                                });
                                                let viewport =
                                                    previous.as_ref().and_then(|(area, _, _)| {
                                                        Some((
                                                            ui.scroll_metrics_x(area)?.viewport,
                                                            ui.scroll_metrics(area)?.viewport,
                                                        ))
                                                    });
                                                let (width, height) = image.size();
                                                if !self.view.image_zoomed {
                                                    if let Some((available_width, available_height)) =
                                                        viewport
                                                    {
                                                        let zoom = (available_width / width as f32)
                                                            .min(available_height / height as f32)
                                                            .min(1.0);
                                                        if self.zoom != zoom {
                                                            self.zoom = zoom;
                                                            ui.request_repaint();
                                                        }
                                                    }
                                                }
                                                let ((_, scroll), area) = ui
                                                    .column()
                                                    .fill()
                                                    .p(16)
                                                    .rounded(theme.radius_lg)
                                                    .bg(theme.surface)
                                                    .border(1, theme.border)
                                                    .shadow(8, 2, theme.shadow)
                                                    .children_with_response(|ui| {
                                                        ui.scroll()
                                                            .both_axes()
                                                            .fill()
                                                            .children_with_response(|ui| {
                                                                if viewport.is_some() {
                                                                    let (_, target) = ui.row().children_with_response(|ui| {
                                                                        ui.image(image)
                                                                            .size(
                                                                                width as f32 * self.zoom,
                                                                                height as f32 * self.zoom,
                                                                            )
                                                                            .alt(&self.document.title);
                                                                    });
                                                                    ui.context_menu(&target).children(|ui| {
                                                                        copy_image_menu_item(ui, &mut self.error, || Ok(image.clone()));
                                                                    });
                                                                }
                                                            })
                                                    });
                                                let window_size = ui.window_size();
                                                if previous
                                                    .as_ref()
                                                    .map_or(true, |(_, size, _)| *size != window_size)
                                                {
                                                    ui.request_repaint();
                                                }
                                                let wheel = if area.hovered()
                                                    && !ui.input().touch_scroll
                                                {
                                                    ui.input().scroll
                                                } else {
                                                    0.0
                                                };
                                                let offset = if wheel != 0.0 {
                                                    previous.as_ref().map_or(
                                                        [0.0; 2],
                                                        |(_, _, offset)| *offset,
                                                    )
                                                } else {
                                                    [
                                                        ui.scroll_offset_x(&scroll),
                                                        ui.scroll_offset(&scroll),
                                                    ]
                                                };
                                                if wheel != 0.0 {
                                                    ui.set_scroll_offset_x(&scroll, offset[0]);
                                                    ui.set_scroll_offset(&scroll, offset[1]);
                                                }
                                                ui.local_mut("image-area", || None, |previous| {
                                                    *previous = Some((scroll, window_size, offset));
                                                });
                                                if let Some(factor) = ui
                                                    .pinch_on(&area)
                                                    .map(|pinch| pinch.factor)
                                                    .or_else(|| {
                                                        (wheel != 0.0)
                                                            .then(|| (-wheel * 0.0015).exp())
                                                    })
                                                {
                                                    self.view.image_zoomed = true;
                                                    self.zoom = (self.zoom * factor)
                                                        .clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
                                                    ui.request_repaint();
                                                }
                                            });
                                        } else {
                                            match self.document.kind {
                                                DocumentKind::Todo => self.board(ui),
                                                DocumentKind::Markdown => self.markdown(ui),
                                                DocumentKind::Canvas => self.canvas(ui),
                                                DocumentKind::MindMap => self.mindmap(ui),
                                            }
                                        }
                                    });
                            });
                        });
                    });
            });
        self.dialogs(ui);
    }

    fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let background = theme.muted;
        let icon_color = theme.foreground;
        let collapse_icon = match self.view.collapse_icon.as_ref() {
            Some((color, icon)) if *color == icon_color => icon.clone(),
            _ => {
                let red = (icon_color.r * 255.0) as u8;
                let green = (icon_color.g * 255.0) as u8;
                let blue = (icon_color.b * 255.0) as u8;
                let svg = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"48\" height=\"48\" viewBox=\"0 0 24 24\"><path d=\"M12 3v7m-3-3 3 3 3-3M12 21v-7m-3 3 3-3 3 3M4 12h16\" fill=\"none\" stroke=\"#{red:02x}{green:02x}{blue:02x}\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>"
                );
                let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
                    .expect("collapse icon must be valid SVG");
                let mut pixmap = resvg::tiny_skia::Pixmap::new(48, 48)
                    .expect("collapse icon dimensions must be valid");
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::default(),
                    &mut pixmap.as_mut(),
                );
                let rgba = pixmap
                    .data()
                    .chunks_exact(4)
                    .flat_map(|pixel| [red, green, blue, pixel[3]])
                    .collect::<Vec<_>>();
                let icon = cpui::Bitmap::from_rgba(48, 48, rgba)
                    .expect("collapse icon pixels must match its dimensions");
                self.view.collapse_icon = Some((icon_color, icon.clone()));
                icon
            }
        };
        ui.column()
            .w(248)
            .h_fill()
            .px(14)
            .py(12)
            .gap(10)
            .bg(background)
            .children(|ui| {
                ui.text_input(&mut self.search)
                    .w_fill()
                    .icon(IconName::Search)
                    .placeholder("搜索文件…")
                    .clearable();
                ui.row()
                    .w_fill()
                    .h(40)
                    .gap(6)
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        let add = ui
                            .button("新建")
                            .icon(IconName::Plus)
                            .icon_only()
                            .tooltip("新建")
                            .ghost()
                            .response();
                        ui.dropdown_menu(&add).children(|ui| {
                            for kind in [
                                DocumentKind::Markdown,
                                DocumentKind::Todo,
                                DocumentKind::Canvas,
                                DocumentKind::MindMap,
                            ] {
                                if ui
                                    .menu_item(format!("新建{}", kind_name(kind)))
                                    .icon(kind_icon(kind))
                                    .clicked()
                                {
                                    self.create = Some(Create::Document(kind));
                                    self.new_name.clear();
                                }
                            }
                            ui.menu_separator();
                            if ui
                                .menu_item("新建文件夹")
                                .icon(IconName::FolderPlus)
                                .clicked()
                            {
                                self.create = Some(Create::Folder);
                                self.new_name.clear();
                            }
                        });
                        let collapse = ui
                            .button("全部折叠")
                            .icon(&collapse_icon)
                            .icon_only()
                            .tooltip("全部折叠")
                            .ghost()
                            .response();
                        if collapse.clicked() {
                            self.view.expanded.clear();
                            self.search.clear();
                        }
                        let sort = ui
                            .button("排序")
                            .icon(IconName::Sort)
                            .icon_only()
                            .tooltip("排序")
                            .ghost()
                            .response();
                        ui.dropdown_menu(&sort)
                            .align(cpui::Align::End)
                            .children(|ui| {
                                if ui
                                    .menu_item("名称升序")
                                    .checked(!self.view.sort_descending)
                                    .clicked()
                                {
                                    self.view.sort_descending = false;
                                }
                                if ui
                                    .menu_item("名称降序")
                                    .checked(self.view.sort_descending)
                                    .clicked()
                                {
                                    self.view.sort_descending = true;
                                }
                            });
                        let menu = ui
                            .button("工作区选项")
                            .icon(IconName::More)
                            .icon_only()
                            .ghost()
                            .tooltip("工作区选项")
                            .response();
                        ui.dropdown_menu(&menu)
                            .align(cpui::Align::End)
                            .children(|ui| {
                                if ui
                                    .menu_item("切换目录")
                                    .icon(IconName::FolderOpen)
                                    .shortcut(Shortcut::command('o'))
                                    .clicked()
                                {
                                    self.open_workspace(ui);
                                }
                                if ui.menu_item("刷新").icon(IconName::Refresh).clicked() {
                                    self.refresh();
                                }
                                ui.menu_separator();
                                for (dark, title, icon) in [
                                    (false, "浅色模式", IconName::Sun),
                                    (true, "深色模式", IconName::Moon),
                                ] {
                                    if ui
                                        .menu_item(title)
                                        .icon(icon)
                                        .checked(self.settings.dark_mode == dark)
                                        .clicked()
                                        && self.settings.dark_mode != dark
                                    {
                                        self.set_dark_mode(dark);
                                        ui.set_appearance(if dark {
                                            Appearance::Dark
                                        } else {
                                            Appearance::Light
                                        });
                                        ui.request_repaint();
                                    }
                                }
                                ui.submenu("配色方案").icon(IconName::Palette).children(|ui| {
                                    for (index, (color, title)) in
                                        ThemeColor::OPTIONS.into_iter().enumerate()
                                    {
                                        let swatch = color.color(self.settings.dark_mode);
                                        let swatch = self.view.theme_swatches
                                            [usize::from(self.settings.dark_mode)][index]
                                            .get_or_insert_with(|| {
                                                cpui::Bitmap::from_rgba(
                                                    1,
                                                    1,
                                                    vec![
                                                        (swatch.r * 255.0).round() as u8,
                                                        (swatch.g * 255.0).round() as u8,
                                                        (swatch.b * 255.0).round() as u8,
                                                        255,
                                                    ],
                                                )
                                                .expect("theme swatch must be a valid pixel")
                                            });
                                        if ui
                                            .menu_item(title)
                                            .icon(&*swatch)
                                            .checked(self.settings.theme_color == color)
                                            .clicked()
                                            && self.settings.theme_color != color
                                        {
                                            self.set_theme_color(color);
                                            ui.set_themes(
                                                self.settings.theme(false),
                                                self.settings.theme(true),
                                            );
                                            ui.request_repaint();
                                        }
                                    }
                                });
                                ui.menu_separator();
                                if ui.menu_item("设置").clicked() {
                                    ui.open_window(
                                        cpui::Window::named("settings"),
                                        cpui::Options::new("设置")
                                            .size(
                                                360,
                                                if cfg!(target_os = "macos") { 160 } else { 128 },
                                            )
                                            .integrated_title_bar(true)
                                            .resizable(false)
                                            .parent(cpui::Window::MAIN)
                                            .centered(),
                                    );
                                }
                                if ui.menu_item("关于").clicked() {
                                    self.open_about(ui);
                                }
                            });
                    });
                let entries = self
                    .workspace
                    .as_ref()
                    .map(|w| w.entries.as_slice())
                    .unwrap_or(&self.demo_entries);
                let query = self.search.to_lowercase();
                let mut rows = Vec::new();
                visible_entries(
                    entries,
                    &self.view.expanded,
                    &query,
                    self.view.sort_descending,
                    0,
                    &mut rows,
                );
                let mut action = None;
                let mut save_name = false;
                let mut last_row_bottom = None;
                let list = ui
                    .list(rows.len())
                    .fill()
                    .row_height(38)
                    .row_key(|i| &rows[i].0.path)
                    .show(|ui, index| {
                        let (entry, depth) = rows[index];
                        let selected = self.path == entry.path;
                        let can_hover = ui.drag_payload::<EntryDrag>().is_none_or(|drag| {
                            entry.is_dir
                                && !entry.path.starts_with(&drag.path)
                                && drag.path.parent() != Some(entry.path.as_path())
                        });
                        let indent = depth as u32 * 15;
                        let expanded =
                            self.view.expanded.contains(&entry.path) || !query.is_empty();
                        let color = entry.color.as_deref().and_then(parse_color);
                        let folder_color = color
                            .map(|color| sidebar_color(color, &theme))
                            .unwrap_or(theme.muted_foreground);
                        let (_, response) = ui
                            .row()
                            .w_fill()
                            .h(36)
                            .pl(6 + indent)
                            .pr(6)
                            .gap(6)
                            .items_center()
                            .rounded(theme.radius)
                            .when(selected, |row| row.bg(theme.selection))
                            .when(!selected && can_hover, |row| {
                                row.hover(|style| style.bg(theme.selection))
                            })
                            .children_with_response(|ui| {
                                if entry.is_dir {
                                    if ui
                                        .button("展开文件夹")
                                        .icon(if expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .icon_only()
                                        .tooltip("展开文件夹")
                                        .ghost()
                                        .small()
                                        .w(20)
                                        .clicked()
                                    {
                                        action = Some(TreeAction::Toggle(entry.path.clone()));
                                    }
                                    ui.icon(if expanded {
                                        IconName::FolderOpen
                                    } else {
                                        IconName::Folder
                                    })
                                    .size(16)
                                    .text_color(folder_color);
                                } else {
                                    ui.column().w(20).children(|_| {});
                                    ui.icon(file_icon(&entry.path))
                                        .size(16)
                                        .text_color(if selected {
                                            theme.accent
                                        } else {
                                            theme.muted_foreground
                                        });
                                }
                                if let Some(rename) = self
                                    .view
                                    .file_name
                                    .as_mut()
                                    .filter(|rename| rename.path == entry.path)
                                {
                                    let edit = ui
                                        .text_input(&mut rename.name)
                                        .small()
                                        .w_fill()
                                        .aria_label(if entry.is_dir {
                                            "文件夹名称"
                                        } else {
                                            "文件名称"
                                        })
                                        .autofocus()
                                        .response();
                                    if std::mem::take(&mut rename.select_all) {
                                        ui.select_text(&edit, 0..rename.name.len());
                                    }
                                    if ui.key_pressed(cpui::Key::Escape) {
                                        self.view.file_name = None;
                                        ui.clear_focus();
                                    } else if edit.submitted() || edit.lost_focus() {
                                        save_name = true;
                                    }
                                } else {
                                    ui.text(entry_label(entry))
                                        .w_fill()
                                        .truncate()
                                        .when(selected, |text| text.font_medium())
                                        .text_color(if entry.is_dir && color.is_some() {
                                            folder_color
                                        } else {
                                            theme.foreground
                                        });
                                }
                            });
                        if index + 1 == rows.len() {
                            let rect = response.rect();
                            last_row_bottom = Some(rect.y + rect.h);
                        }
                        if response.clicked() && action.is_none() {
                            if entry.is_dir {
                                action = Some(TreeAction::Folder(entry.path.clone()));
                            } else {
                                action = Some(TreeAction::Open(entry.path.clone()));
                            }
                        }
                        if response.double_clicked() && self.view.file_name.is_none() {
                            action = Some(if entry.is_dir {
                                TreeAction::Toggle(entry.path.clone())
                            } else {
                                TreeAction::Rename(EntryRename::new(entry))
                            });
                        }
                        if self.view.file_name.is_none() {
                            ui.drag_source(&response, || EntryDrag {
                                path: entry.path.clone(),
                                is_dir: entry.is_dir,
                                label: entry_label(entry).to_owned(),
                            });
                        }
                        if entry.is_dir {
                            if let Some(drag) = ui.drop_target::<EntryDrag>(&response).drop() {
                                if !entry.path.starts_with(&drag.path) {
                                    action = Some(TreeAction::Move(drag, entry.path.clone()));
                                }
                            }
                            ui.context_menu(&response).children(|ui| {
                                ui.menu_label("文件夹");
                                if ui
                                    .menu_item("在此新建文档")
                                    .icon(IconName::FilePlus)
                                    .clicked()
                                {
                                    action = Some(TreeAction::Folder(entry.path.clone()));
                                    self.create = Some(Create::Document(DocumentKind::Markdown));
                                    self.new_name.clear();
                                }
                                if ui.menu_item("重命名").icon(IconName::Edit).clicked() {
                                    action = Some(TreeAction::Rename(EntryRename::new(entry)));
                                }
                                if ui
                                    .menu_item("删除")
                                    .icon(IconName::Trash)
                                    .danger()
                                    .clicked()
                                {
                                    self.view.removing_folder = Some(entry.path.clone());
                                }
                                ui.menu_separator();
                                ui.menu_label("文件夹颜色");
                                let color = color.unwrap_or(theme.muted_foreground);
                                if let Some(preset) = color_presets(ui, color, true) {
                                    action = Some(TreeAction::SetColor(entry.path.clone(), preset));
                                }
                                if ui
                                    .menu_item("自定义颜色…")
                                    .icon(IconName::Palette)
                                    .clicked()
                                {
                                    action = Some(TreeAction::Color(entry.path.clone(), color));
                                }
                            });
                        } else {
                            ui.context_menu(&response).children(|ui| {
                                if let Some(workspace) = self
                                    .workspace
                                    .as_ref()
                                    .filter(|_| is_image_path(&entry.path))
                                {
                                    copy_image_menu_item(ui, &mut self.error, || {
                                        images::load(&workspace.root.join(&entry.path))
                                    });
                                }
                                if ui.menu_item("创建副本").icon(IconName::Copy).clicked() {
                                    action = Some(TreeAction::Duplicate(entry.path.clone()));
                                }
                                if ui
                                    .menu_item("删除")
                                    .icon(IconName::Trash)
                                    .danger()
                                    .clicked()
                                {
                                    action = Some(TreeAction::Delete(entry.path.clone()));
                                }
                            });
                        }
                    });
                if last_row_bottom.is_some_and(|bottom| {
                    ui.pointer().is_some_and(|(_, y)| y > bottom)
                }) {
                    if let Some(drag) = ui.drop_target::<EntryDrag>(&list).drop() {
                        action = Some(TreeAction::Move(drag, PathBuf::new()));
                    }
                }
                let dragging_nested_entry = ui.drag_payload::<EntryDrag>().is_some_and(|drag| {
                    drag.path.parent().is_some_and(|p| !p.as_os_str().is_empty())
                });
                let was_dragging = ui.local_mut("nested-entry-drag", || false, |active| {
                    std::mem::replace(active, dragging_nested_entry)
                });
                if dragging_nested_entry || was_dragging {
                    let (_, root) = ui
                        .row()
                        .w_fill()
                        .h(36)
                        .px(6)
                        .gap(6)
                        .items_center()
                        .rounded(theme.radius)
                        .bg(theme.surface)
                        .hover(|style| style.bg(theme.selection))
                        .children_with_response(|ui| {
                            ui.icon(IconName::FolderOpen).size(16);
                            ui.text("工作区根目录");
                        });
                    if let Some(drag) = ui.drop_target::<EntryDrag>(&root).drop() {
                        action = Some(TreeAction::Move(drag, PathBuf::new()));
                    }
                }
                if let Some(drag) = ui.drag_payload::<EntryDrag>() {
                    let name = drag.label.clone();
                    let icon = if drag.is_dir {
                        IconName::Folder
                    } else {
                        file_icon(&drag.path)
                    };
                    ui.drag_preview(|ui| {
                        ui.row().gap(6).items_center().max_w(220).children(|ui| {
                            ui.icon(icon).size(16);
                            ui.text(name).truncate();
                        });
                    });
                }
                if let Some(rename) = self.view.file_name.take_if(|_| save_name) {
                    let saved = if rename.is_dir {
                        self.rename_folder(&rename.path, &rename.name)
                    } else {
                        self.rename_document(&rename.name)
                    };
                    if !saved {
                        self.view.file_name = Some(rename);
                        return;
                    }
                }
                match action {
                    Some(TreeAction::Open(path)) => self.open_document(path),
                    Some(TreeAction::Rename(rename)) => {
                        if !rename.is_dir {
                            self.open_document(rename.path.clone());
                        }
                        if rename.is_dir || self.path == rename.path {
                            self.view.document_name = None;
                            self.view.file_name = Some(rename);
                            ui.request_repaint();
                        }
                    }
                    Some(TreeAction::Move(drag, parent)) => {
                        if let Some(name) = drag.path.file_name() {
                            self.change_entry(&drag.path, Some(&parent.join(name)), drag.is_dir);
                        }
                    }
                    Some(TreeAction::Folder(path)) => self.folder = path,
                    Some(TreeAction::Toggle(path)) => {
                        if !self.view.expanded.remove(&path) {
                            self.view.expanded.insert(path);
                        }
                        self.save_workspace_state();
                    }
                    Some(TreeAction::Color(path, color)) => {
                        self.view.color_folder = Some((path, color))
                    }
                    Some(TreeAction::SetColor(path, color)) => self.set_color(path, color),
                    Some(TreeAction::Duplicate(path)) => self.duplicate_entry(path),
                    Some(TreeAction::Delete(path)) => self.delete_entry(path),
                    None => {}
                }
            });
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>, sidebar: f32) {
        let theme = ui.theme();
        let insets = ui.title_bar_insets();
        #[cfg(target_os = "macos")]
        crate::macos::align_window_buttons(ui, insets.height.max(44.0));
        let compact_width = insets.left.max(14.0) + 42.0;
        let title_width = (ui.available_width()
            - (compact_width + (248.0 - compact_width) * sidebar)
            - insets.right
            - 32.0)
            .clamp(0.0, 420.0);
        let task_count = (self.image.is_none() && self.document.kind == DocumentKind::Todo)
            .then(|| format!("{} 项任务", self.document.cards.len()));
        let task_count_width = task_count.as_ref().map_or(0.0, |count| {
            ui.font_system()
                .measure(cpui::Font::ui(theme.font_size_sm), count)
                + 6.0
        });
        let name_width = (title_width - 22.0 - task_count_width).max(0.0);
        ui.row()
            .w_fill()
            .h(insets.height.max(44.0))
            .gap(0)
            .pr(insets.right)
            .items_stretch()
            .bg(theme.muted)
            .drag_window()
            .children(|ui| {
                ui.row()
                    .w(compact_width + (248.0 - compact_width) * sidebar)
                    .pl(insets.left.max(14.0))
                    .pr(14)
                    .gap(4)
                    .justify_end()
                    .overflow_hidden()
                    .items_center()
                    .children(|ui| {
                        let label = if self.view.sidebar_collapsed {
                            "展开侧边栏"
                        } else {
                            "折叠侧边栏"
                        };
                        if ui
                            .button(label)
                            .icon(if self.view.sidebar_collapsed {
                                IconName::SidebarCollapsed
                            } else {
                                IconName::Sidebar
                            })
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip(label)
                            .clicked()
                        {
                            self.view.sidebar_collapsed = !self.view.sidebar_collapsed;
                            ui.request_repaint();
                        }
                    });
                ui.row()
                    .w_fill()
                    .px(16)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        ui.key("document-title", |ui| {
                            ui.row()
                                .w(title_width)
                                .h(24)
                                .gap(6)
                                .items_center()
                                .overflow_hidden()
                                .children(|ui| {
                                    ui.icon(if self.image.is_some() {
                                        IconName::Image
                                    } else {
                                        kind_icon(self.document.kind)
                                    })
                                    .size(16)
                                    .text_color(theme.muted_foreground);
                                    if self.view.revealed_path != self.path {
                                        self.view.document_name = None;
                                    }
                                    if let Some(mut name) = self.view.document_name.take() {
                                        let edit = ui
                                            .text_input(&mut name)
                                            .small()
                                            .w(name_width.min(220.0))
                                            .aria_label("文档名称")
                                            .placeholder("输入名称")
                                            .autofocus()
                                            .response();
                                        if ui.key_pressed(cpui::Key::Escape) {
                                            ui.clear_focus();
                                        } else if !(edit.submitted() || edit.lost_focus())
                                            || !self.rename_document(&name)
                                        {
                                            self.view.document_name = Some(name);
                                        }
                                    } else {
                                        let (_, title) = ui
                                            .row()
                                            .h(24)
                                            .max_w(name_width)
                                            .items_center()
                                            .children_with_response(|ui| {
                                                ui.text(&self.document.title)
                                                    .aria_label("修改名称")
                                                    .font_semibold()
                                                    .truncate();
                                            });
                                        if title.hovered() {
                                            ui.set_cursor(cpui::CursorIcon::Pointer);
                                        }
                                        ui.tooltip(
                                            &title,
                                            format!("{}\n点击修改名称", self.path.display()),
                                        );
                                        if title.clicked() {
                                            self.view.document_name =
                                                Some(self.document.title.clone());
                                            ui.request_repaint();
                                        }
                                    }
                                    if let Some(count) = &task_count {
                                        ui.text(count).text_sm().muted();
                                    }
                                });
                        });
                        ui.spacer();
                    });
            });
    }

    pub(crate) fn document_actions(&mut self, ui: &mut Ui<'_>) {
        if self.image.is_some() {
            toolbar_group(ui, |ui| {
                if ui
                    .button("缩小")
                    .icon(IconName::ZoomOut)
                    .icon_only()
                    .tooltip("缩小")
                    .ghost()
                    .clicked()
                {
                    self.view.image_zoomed = true;
                    self.zoom = (self.zoom / 1.2).clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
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
                    .clicked()
                {
                    self.view.image_zoomed = true;
                    self.zoom = (self.zoom * 1.2).clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
                }
                if ui
                    .button("复位")
                    .icon(IconName::RotateCcw)
                    .icon_only()
                    .tooltip("复位")
                    .ghost()
                    .clicked()
                {
                    self.view.image_zoomed = false;
                    self.zoom = 1.0;
                }
            });
            return;
        }
        self.history_actions(ui);
        if !self.settings.autosave_enabled {
            toolbar_group(ui, |ui| {
                if ui
                    .button("保存")
                    .icon(IconName::Save)
                    .icon_only()
                    .ghost()
                    .disabled(!self.dirty)
                    .tooltip("保存（⌘ / Ctrl + S）")
                    .clicked()
                {
                    self.save_document();
                }
            });
        }
        if matches!(self.document.kind, DocumentKind::Markdown | DocumentKind::Todo) {
            toolbar_group(ui, |ui| {
                if self.document.kind == DocumentKind::Markdown {
                    ui.select(
                        &mut self.markdown_mode,
                        &[
                            (markdown::Mode::Split, "双栏预览"),
                            (markdown::Mode::Preview, "仅预览"),
                            (markdown::Mode::Edit, "仅编辑"),
                            (markdown::Mode::Visual, "所见即所得"),
                        ],
                    )
                    .aria_label("Markdown 显示模式");
                }
                if self.document.kind == DocumentKind::Todo {
                    if ui
                        .button("添加栏目")
                        .icon(IconName::Plus)
                        .icon_only()
                        .ghost()
                        .tooltip("添加栏目")
                        .clicked()
                    {
                        self.start_column_edit(ColumnEditor {
                            id: None,
                            title: String::new(),
                        });
                    }
                }
            });
        }
    }

    pub(crate) fn document_export_actions(&mut self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .gap(4)
            .items_center()
            .justify_end()
            .children(|ui| {
                if self.document.kind == DocumentKind::MindMap
                    && ui
                        .button("样式")
                        .icon(IconName::Palette)
                        .icon_only()
                        .tooltip("样式")
                        .when(self.view.mindmap.style_open, |button| button.outline())
                        .when(!self.view.mindmap.style_open, |button| button.ghost())
                        .clicked()
                {
                    self.view.mindmap.style_open = !self.view.mindmap.style_open;
                    self.view.mindmap.stop_editing();
                    if !self.view.mindmap.style_open {
                        ui.clear_focus();
                    }
                }
                if self.document.kind == DocumentKind::Canvas
                    && ui
                        .button("样式")
                        .icon(IconName::Palette)
                        .icon_only()
                        .tooltip("样式")
                        .when(self.view.drawing.style_open, |button| button.outline())
                        .when(!self.view.drawing.style_open, |button| button.ghost())
                        .clicked()
                {
                    self.view.drawing.style_open = !self.view.drawing.style_open;
                    self.view.drawing.stop_editing();
                    if !self.view.drawing.style_open {
                        ui.clear_focus();
                    }
                }
                if ui
                    .button("导出 PNG")
                    .icon(IconName::Download)
                    .icon_only()
                    .tooltip("导出 PNG")
                    .ghost()
                    .clicked()
                {
                    self.export_png(ui);
                }
            });
    }

    fn board(&mut self, ui: &mut Ui<'_>) {
        const CARD_GAP: f32 = 4.0;
        let theme = ui.theme();
        let card_text_color = |column: &str| {
            if column == "done" {
                theme.muted_foreground
            } else {
                theme.foreground
            }
        };
        let mut changed = false;
        let mut remove = None;
        let mut clear_column = None;
        let mut moved = None;
        let mut drop_slot = None;
        let mut add = None;
        let mut remaining = 0.0;
        if let Some(landing) = &self.view.card_landing {
            let elapsed = ui.elapsed().saturating_sub(landing.started).as_secs_f32();
            if elapsed < theme.motion && !ui.input().pressed {
                remaining = (1.0 - elapsed / theme.motion).powi(3);
                ui.request_repaint();
            } else {
                self.view.card_landing = None;
            }
        }
        let mut landing_rect = None;
        let dragging = ui.drag_payload::<CardDrag>().copied();
        let released = self.view.card_preview.take_if(|_| dragging.is_none());
        let columns = self.document.columns.clone();
        let mut reordered_columns = columns.clone();
        let (_, board) = ui
            .scroll()
            .flex_row()
            .fill()
            .items_stretch()
            .children_with_response(|ui| {
                let reordered = ui
                    .reorderable(&mut reordered_columns, |column| column.id.clone())
                    .row()
                    .gap(14)
                    .w_fill()
                    .show(|ui, column, item| {
                        if item.hovered()
                            && ui.pointer().is_some_and(|(x, y)| item.rect().contains(x, y))
                        {
                            ui.set_cursor(cpui::CursorIcon::Default);
                        }
                        let column_index = self
                            .document
                            .columns
                            .iter()
                            .position(|candidate| candidate.id == column.id)
                            .unwrap_or_default();
                        ui.key(("column", &column.id), |ui| {
                            let mut color = parse_map_color(
                                column.color.as_deref(),
                                match column.id.as_str() {
                                    "todo" => theme.accent,
                                    "in_progress" => theme.warning,
                                    "done" => theme.success,
                                    _ => COLORS[column_index % COLORS.len()],
                                },
                            );
                            let indices: Vec<usize> = self
                                .document
                                .cards
                                .iter()
                                .enumerate()
                                .filter(|(_, card)| card.column_id == column.id)
                                .map(|(i, _)| i)
                                .collect();
                            ui.column()
                                .w(280)
                                .h_fill()
                                .p(12)
                                .gap(12)
                                .rounded(theme.radius_lg)
                                .bg(theme.muted)
                                .children(|ui| {
                                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                                        let dot = ui
                                            .canvas(20, 24)
                                            .focusable()
                                            .rounded(6)
                                            .aria_role(cpui::accesskit::Role::Button)
                                            .aria_label(format!("{}栏目颜色", column.title))
                                            .aria_value(format_color(color))
                                            .paint(|p| {
                                                p.rounded(
                                                    Rect::new(2.0, 4.0, 16.0, 16.0),
                                                    6.0,
                                                    color.alpha(color.a * 0.14),
                                                );
                                                p.rounded(Rect::new(6.0, 8.0, 8.0, 8.0), 4.0, color)
                                            });
                                        if dot.hovered() {
                                            ui.set_cursor(cpui::CursorIcon::Pointer);
                                        }
                                        ui.tooltip(&dot, "修改栏目颜色");
                                        let (color_changed, reset) = color_popover(
                                            ui.popover(&dot),
                                            ("栏目颜色", "栏目不透明度"),
                                            &mut color,
                                            false,
                                            None,
                                            &mut self.view.recent_column_colors,
                                            true,
                                        );
                                        if color_changed || reset {
                                            let value = (!reset).then(|| format_color(color));
                                            if column.color != value {
                                                self.document.columns[column_index].color = value;
                                                changed = true;
                                            }
                                        }
                                        let handle = ui
                                            .icon(IconName::GripVertical)
                                            .size(16)
                                            .text_color(theme.muted_foreground)
                                            .response();
                                        if handle.hovered() {
                                            ui.set_cursor(cpui::CursorIcon::Grab);
                                        }
                                        ui.tooltip(&handle, "拖动调整栏目顺序");
                                        if let Some(mut editor) =
                                            self.view.column_editor.take_if(|editor| {
                                                editor.id.as_deref() == Some(column.id.as_str())
                                            })
                                        {
                                            let edit = ui
                                                .text_input(&mut editor.title)
                                                .small()
                                                .w_fill()
                                                .placeholder("栏目标题")
                                                .autofocus()
                                                .response();
                                            if ui.key_pressed(cpui::Key::Escape) {
                                                ui.clear_focus();
                                            } else if edit.submitted() || edit.lost_focus() {
                                                let title = editor.title.trim();
                                                if !title.is_empty() && title != column.title {
                                                    self.document.columns[column_index].title =
                                                        title.to_owned();
                                                    changed = true;
                                                }
                                                if edit.submitted() {
                                                    ui.clear_focus();
                                                }
                                            } else {
                                                self.view.column_editor = Some(editor);
                                            }
                                        } else {
                                            let (_, title) =
                                                ui.row().w_fill().children_with_response(|ui| {
                                                    ui.text(&column.title)
                                                        .font_semibold()
                                                        .w_fill()
                                                        .truncate();
                                                });
                                            ui.tooltip(&title, "点击修改栏目标题");
                                            if title.clicked() {
                                                self.start_column_edit(ColumnEditor {
                                                    id: Some(column.id.clone()),
                                                    title: column.title.clone(),
                                                });
                                                ui.request_repaint();
                                            }
                                        }
                                        ui.row().children_with_response(|ui| {
                                            ui.text(indices.len()).text_sm().muted();
                                        });
                                        if ui
                                            .button("复制栏目内容")
                                            .icon(IconName::Copy)
                                            .icon_only()
                                            .ghost()
                                            .small()
                                            .tooltip("复制栏目内容")
                                            .disabled(indices.is_empty())
                                            .clicked()
                                        {
                                            ui.copy_text(
                                                indices
                                                    .iter()
                                                    .map(|&index| {
                                                        self.document.cards[index]
                                                            .text
                                                            .replace("\r\n", " ")
                                                            .replace(['\r', '\n'], " ")
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join("\n"),
                                            );
                                        }
                                        if ui
                                            .button("清空栏目")
                                            .icon(IconName::Eraser)
                                            .icon_only()
                                            .ghost()
                                            .small()
                                            .tooltip("清空栏目")
                                            .disabled(indices.is_empty())
                                            .clicked()
                                        {
                                            clear_column = Some(column.id.clone());
                                        }
                                        if ui
                                            .button("删除栏目")
                                            .icon(IconName::Trash)
                                            .icon_only()
                                            .ghost()
                                            .small()
                                            .tooltip("删除栏目")
                                            .disabled(columns.len() == 1)
                                            .clicked()
                                        {
                                            self.view.removing_column = Some(column.id.clone());
                                        }
                                    });
                                    let incoming = ui
                                        .drop_target::<CardDrag>(item)
                                        .payload()
                                        .copied();
                                    let drag = incoming.or(dragging);
                                    let source_row = drag
                                        .map(|drag| drag.index)
                                        .or_else(|| released.map(|(index, _)| index))
                                        .and_then(|index| indices.binary_search(&index).ok());
                                    let landing = self.view.card_landing.as_ref();
                                    let landing_index = landing.map(|card| card.index);
                                    let closing = landing.filter(|card| column.id == card.source);
                                    let settling = closing.is_some()
                                        || landing_index
                                            .is_some_and(|index| indices.contains(&index));
                                    ui.scroll().fill().gap(CARD_GAP).children(|ui| {
                                        let mut slots = ui.local_mut(
                                            "card-slots",
                                            CardSlots::default,
                                            std::mem::take,
                                        );
                                        slots.centres.resize(indices.len(), (0.0, 0.0));
                                        if let Some(drag) = incoming.or(source_row.and(dragging)) {
                                            slots.space = drag.size.1 + CARD_GAP;
                                        } else if settling {
                                            slots.space = 0.0;
                                        }
                                        let insert = incoming.and_then(|drag| {
                                            let pointer = ui.pointer()?;
                                            let Some(source) = source_row else {
                                                return Some(slots.centres.partition_point(
                                                    |&(mid, _)| mid < pointer.1,
                                                ));
                                            };
                                            let rect = drag.preview_rect(pointer);
                                            let above = slots.centres[..source]
                                                .partition_point(|&(mid, _)| mid < rect.y);
                                            let below = slots.centres[source + 1..]
                                                .partition_point(|&(mid, _)| mid < rect.bottom());
                                            Some(above + below)
                                        });
                                        let slot_count = indices.len() + 1;
                                        if let Some(card) = closing
                                            .filter(|_| slots.shifts.len() > slot_count)
                                        {
                                            let source = indices
                                                .partition_point(|&index| index < card.source_index);
                                            slots.shifts.remove(source);
                                            for shift in &mut slots.shifts[source..] {
                                                *shift += card.from.h + CARD_GAP;
                                            }
                                        }
                                        slots.shifts.resize(slot_count, 0.0);
                                        let direction = |row| match (source_row, insert) {
                                            (Some(from), None) if row > from => -1.0,
                                            (Some(from), Some(to)) if from < row && row <= to => -1.0,
                                            (Some(from), Some(to)) if to <= row && row < from => 1.0,
                                            (None, Some(to)) if row >= to => 1.0,
                                            _ => 0.0,
                                        };
                                        for (row, shift) in slots.shifts.iter_mut().enumerate() {
                                            let progress =
                                                ui.animate(("card-shift", row), direction(row));
                                            if !settling && released.is_none() {
                                                *shift = slots.space * progress;
                                            }
                                        }
                                        let shift = |row: usize| {
                                            if settling {
                                                slots.shifts[row] * remaining
                                            } else {
                                                slots.shifts[row]
                                            }
                                        };
                                        for (row, &index) in indices.iter().enumerate() {
                                            ui.key(("card", index), |ui| {
                                                let selected = self.view.selected_card == Some(index);
                                                let arriving = landing_index == Some(index);
                                                let offset = shift(row);
                                                let (_, card) = ui
                                                    .column()
                                                    .w_fill()
                                                    .when(
                                                        arriving || source_row == Some(row),
                                                        |card| card.opacity(0.0),
                                                    )
                                                    .offset(0, offset)
                                                    .p(14)
                                                    .gap(10)
                                                    .rounded(theme.radius)
                                                    .bg(theme.surface)
                                                    .border(
                                                        1,
                                                        if selected {
                                                            theme.accent
                                                        } else {
                                                            theme.border.alpha(0.85)
                                                        },
                                                    )
                                                    .shadow(4, 1, theme.shadow)
                                                    .hover(|style| {
                                                        style
                                                            .border(
                                                                1,
                                                                if selected {
                                                                    theme.accent
                                                                } else {
                                                                    color.alpha(0.48)
                                                                },
                                                            )
                                                            .shadow(8, 2, theme.shadow)
                                                    })
                                                    .children_with_response(|ui| {
                                                        ui.row()
                                                            .w_fill()
                                                            .gap(6)
                                                            .items_start()
                                                            .children(|ui| {
                                                                if self.view.editing_card
                                                                    == Some(index)
                                                                {
                                                                    let enter = ui
                                                                        .local("card_editor", || {
                                                                            None::<cpui::Response>
                                                                        })
                                                                        .is_some_and(|edit| {
                                                                            ui.key_pressed_on(
                                                                                &edit,
                                                                                cpui::Key::Enter,
                                                                            )
                                                                        })
                                                                        && ((!ui.input().shift
                                                                            && !ui.input().command
                                                                            && !ui
                                                                                .input()
                                                                                .shortcuts
                                                                                .iter()
                                                                                .any(|shortcut| {
                                                                                    shortcut.key
                                                                                        == cpui::KeyCode::Named(
                                                                                            cpui::Key::Enter,
                                                                                        )
                                                                                        && (shortcut
                                                                                            .mods
                                                                                            .ctrl
                                                                                            || shortcut
                                                                                                .mods
                                                                                                .cmd)
                                                                                }))
                                                                            || !ui
                                                                                .input()
                                                                                .preedit
                                                                                .is_empty())
                                                                        && ui.take_key(
                                                                            cpui::Key::Enter,
                                                                        );
                                                                    let text = &mut self
                                                                        .document
                                                                        .cards[index]
                                                                        .text;
                                                                    let edit =
                                                                        card_text_editor(ui, text);
                                                                    ui.local_mut(
                                                                        "card_editor",
                                                                        || None,
                                                                        |previous| {
                                                                            *previous = Some(edit)
                                                                        },
                                                                    );
                                                                    changed |= edit.changed();
                                                                    self.view.history.text_focused |=
                                                                        edit.focused();
                                                                    if edit.changed() {
                                                                        self.view.history.edit = Some(
                                                                            crate::history::Edit::Text(
                                                                                format!("todo-card:{index}"),
                                                                            ),
                                                                        );
                                                                    }
                                                                    if enter
                                                                        && ui
                                                                            .input()
                                                                            .preedit
                                                                            .is_empty()
                                                                    {
                                                                        ui.clear_focus();
                                                                        self.view.editing_card =
                                                                            None;
                                                                    } else if edit.lost_focus() {
                                                                        self.view.editing_card =
                                                                            None;
                                                                    }
                                                                } else {
                                                                    ui.text(
                                                                        &self.document.cards[index]
                                                                            .text,
                                                                    )
                                                                    .w_fill()
                                                                    .self_center()
                                                                    .line_clamp(3)
                                                                    .text_color(card_text_color(&column.id));
                                                                }
                                                                let menu = ui
                                                                    .button("卡片操作")
                                                                    .icon(IconName::More)
                                                                    .icon_only()
                                                                    .tooltip("卡片操作")
                                                                    .ghost()
                                                                    .small()
                                                                    .response();
                                                                ui.dropdown_menu(&menu).children(
                                                                    |ui| {
                                                                        if ui
                                                                            .menu_item("编辑任务")
                                                                            .icon(IconName::Edit)
                                                                            .clicked()
                                                                        {
                                                                            self.view
                                                                                .selected_card =
                                                                                Some(index);
                                                                            self.view
                                                                                .editing_card =
                                                                                Some(index);
                                                                        }
                                                                        ui.menu_separator();
                                                                        for target in &columns {
                                                                            if ui
                                                                                .menu_item(
                                                                                    &target.title,
                                                                                )
                                                                                .checked(
                                                                                    column.id
                                                                                        == target
                                                                                            .id,
                                                                                )
                                                                                .clicked()
                                                                            {
                                                                                moved = Some((
                                                                                    index,
                                                                                    target
                                                                                        .id
                                                                                        .clone(),
                                                                                    None,
                                                                                ));
                                                                            }
                                                                        }
                                                                        ui.menu_separator();
                                                                        if ui
                                                                            .menu_item("删除任务")
                                                                            .icon(IconName::Trash)
                                                                            .danger()
                                                                            .clicked()
                                                                        {
                                                                            remove = Some(index);
                                                                        }
                                                                    },
                                                                );
                                                            });
                                                    });
                                                if card.clicked() {
                                                    self.view.selected_card = Some(index);
                                                    if self.view.editing_card != Some(index) {
                                                        self.view.editing_card = None;
                                                        ui.clear_focus();
                                                    }
                                                    ui.request_repaint();
                                                }
                                                if card.double_clicked() {
                                                    self.view.selected_card = Some(index);
                                                    self.view.editing_card = Some(index);
                                                    ui.request_repaint();
                                                }
                                                let rect = card.rect();
                                                let (_, previous) = slots.centres[row];
                                                slots.centres[row] = (rect.y + rect.h * 0.5 - previous, offset);
                                                if arriving {
                                                    if rect.w > 0.0 && rect.h > 0.0 {
                                                        landing_rect = Some(rect);
                                                    } else {
                                                        ui.scroll_into_view(&card);
                                                    }
                                                }
                                                let pointer = ui.pointer();
                                                let down = ui.input().down;
                                                let pressed = ui.input().pressed;
                                                let grab = ui.local_mut(
                                                    "card-grab",
                                                    || None,
                                                    |grab| {
                                                        if !down || pressed {
                                                            *grab = None;
                                                        }
                                                        if card.pressed() && grab.is_none() {
                                                            *grab = pointer.map(|(x, y)| {
                                                                (x - rect.x, y - rect.y)
                                                            });
                                                        }
                                                        grab.unwrap_or((0.0, 0.0))
                                                    },
                                                );
                                                ui.drag_source(&card, || CardDrag {
                                                    index,
                                                    grab,
                                                    size: (rect.w, rect.h),
                                                });
                                            });
                                        }
                                        let add_shift = shift(indices.len());
                                        if ui.with_theme(
                                            cpui::Theme {
                                                muted: theme.secondary,
                                                control_height_sm: theme.control_height,
                                                ..theme
                                            },
                                            |ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .mt(add_shift)
                                                    .px(6)
                                                    .pt(8)
                                                    .justify_center()
                                                    .children(|ui| {
                                                        ui.button("添加任务")
                                                            .icon(IconName::Plus)
                                                            .ghost()
                                                            .small()
                                                            .clicked()
                                                    })
                                            },
                                        ) {
                                            add = Some(column.id.clone());
                                        }
                                        if let (Some(row), Some(drag)) =
                                            (insert, ui.drop_target::<CardDrag>(item).drop())
                                        {
                                            let from = ui.pointer()
                                                .filter(|_| theme.motion > 0.0)
                                                .map(|pointer| drag.preview_rect(pointer));
                                            moved = Some((drag.index, column.id.clone(), from));
                                            drop_slot = Some((indices, row));
                                            if from.is_some() && Some(row) != source_row {
                                                for (i, shift) in slots.shifts.iter_mut().enumerate() {
                                                    *shift -= slots.space * direction(i);
                                                }
                                                if let Some(source) = source_row {
                                                    slots.shifts.remove(source);
                                                }
                                                slots.shifts.insert(row, 0.0);
                                            }
                                            slots.space = 0.0;
                                        }
                                        ui.local_mut("card-slots", CardSlots::default, |state| {
                                            *state = slots;
                                        });
                                    });
                                });
                        });
                    });
                if let Some((from, to)) = reordered {
                    if from < to {
                        self.document.columns[from..=to].rotate_left(1);
                    } else {
                        self.document.columns[to..=from].rotate_right(1);
                    }
                    changed = true;
                }
            });
        if std::mem::take(&mut self.view.reveal_column) {
            ui.scroll_to_end(&board);
        }
        if let Some((index, column_id, from)) = moved {
            if let Some(card) = self
                .document
                .cards
                .get_mut(index)
                .filter(|card| drop_slot.is_some() || card.column_id != column_id)
            {
                let column_changed = card.column_id != column_id;
                let source = std::mem::replace(&mut card.column_id, column_id);
                let source_index = index;
                let mut index = index;
                if let Some((mut indices, row)) = drop_slot {
                    let mut pos = indices.partition_point(|&i| i < index);
                    if column_changed {
                        indices.insert(pos, index);
                    }
                    while pos != row {
                        pos = if pos < row { pos + 1 } else { pos - 1 };
                        let next = indices[pos];
                        self.document.cards.swap(index, next);
                        for selected in [&mut self.view.selected_card, &mut self.view.editing_card] {
                            if *selected == Some(index) {
                                *selected = Some(next);
                            } else if *selected == Some(next) {
                                *selected = Some(index);
                            }
                        }
                        index = next;
                    }
                }
                self.view.card_landing = from.map(|from| CardLanding {
                    index,
                    source_index,
                    source,
                    from,
                    started: ui.elapsed(),
                });
                remaining = 1.0;
                if column_changed || index != source_index {
                    self.view.history.edit = None;
                    changed = true;
                }
            }
        } else if let Some((index, from)) = released.filter(|_| theme.motion > 0.0) {
            self.view.card_landing = self.document.cards.get(index).map(|card| CardLanding {
                index,
                source_index: index,
                source: card.column_id.clone(),
                from,
                started: ui.elapsed(),
            });
            remaining = 1.0;
        }
        let preview = if let Some(landing) = &self.view.card_landing {
            let from = landing.from;
            let mut rect = landing_rect.unwrap_or(from);
            rect.x += (from.x - rect.x) * remaining;
            rect.y += (from.y - rect.y) * remaining;
            Some((landing.index, rect, 1.0 - remaining))
        } else {
            ui.drag_payload::<CardDrag>().and_then(|drag| {
                let pointer = ui.pointer().filter(|_| !ui.drag_outside_window())?;
                let rect = drag.preview_rect(pointer);
                self.view.card_preview = Some((drag.index, rect));
                Some((drag.index, rect, 0.0))
            })
        };
        if let Some((index, rect, progress)) = preview {
            if let Some(card) = self.document.cards.get(index) {
                let text = card.text.clone();
                let target = card_text_color(&card.column_id);
                let text_color = self.view.card_landing.as_ref().map_or(target, |landing| {
                    card_text_color(&landing.source).mix(target, progress)
                });
                let mut border = theme.border.alpha(0.85);
                if self.view.selected_card == Some(index) {
                    border = border.mix(theme.accent, progress);
                }
                ui.with_theme(
                    cpui::Theme {
                        disabled_opacity: 1.0,
                        ..theme
                    },
                    |ui| {
                        ui.overlay(cpui::Place::Edge(cpui::Side::Top))
                            .size(0, 0)
                            .offset(rect.x, rect.y)
                            .opacity(0.9 + 0.1 * progress)
                            .disabled(true)
                            .children(|ui| {
                                ui.column()
                                    .size(rect.w, rect.h)
                                    .p(14)
                                    .gap(10)
                                    .rounded(theme.radius)
                                    .bg(theme.surface)
                                    .border(1, border)
                                    .shadow(4, 1, theme.shadow)
                                    .children(|ui| {
                                        ui.row().w_fill().gap(6).items_start().children(|ui| {
                                            ui.text(text)
                                                .w_fill()
                                                .self_center()
                                                .line_clamp(3)
                                                .text_color(text_color);
                                            ui.button("卡片操作")
                                                .icon(IconName::More)
                                                .icon_only()
                                                .tooltip("卡片操作")
                                                .ghost()
                                                .small();
                                        });
                                    });
                            });
                    },
                );
            }
        }
        if let Some(column_id) = clear_column {
            let removed_indices: Vec<usize> = self
                .document
                .cards
                .iter()
                .enumerate()
                .filter(|(_, card)| card.column_id == column_id)
                .map(|(index, _)| index)
                .collect();
            if !removed_indices.is_empty() {
                let remap_index = |index: Option<usize>| {
                    index.and_then(|index| {
                        (!removed_indices.contains(&index)).then(|| {
                            index - removed_indices.partition_point(|&removed| removed < index)
                        })
                    })
                };
                let editing_removed = self.view.editing_card.is_some_and(|index| {
                    removed_indices.binary_search(&index).is_ok()
                });
                self.view.selected_card = remap_index(self.view.selected_card);
                self.view.editing_card = remap_index(self.view.editing_card);
                self.view.card_preview = self
                    .view
                    .card_preview
                    .and_then(|(index, rect)| remap_index(Some(index)).map(|index| (index, rect)));
                self.view.card_landing = self.view.card_landing.take().and_then(|mut landing| {
                    let index = remap_index(Some(landing.index))?;
                    let source_index = remap_index(Some(landing.source_index))?;
                    landing.index = index;
                    landing.source_index = source_index;
                    Some(landing)
                });
                self.document
                    .cards
                    .retain(|card| card.column_id != column_id);
                if editing_removed {
                    ui.clear_focus();
                }
                self.view.history.edit = None;
                changed = true;
            }
        }
        if let Some(index) = remove {
            self.document.cards.remove(index);
            self.view.selected_card = None;
            self.view.editing_card = None;
            self.view.history.edit = None;
            ui.clear_focus();
            changed = true;
        }
        if let Some(column_id) = add {
            self.view.history.edit = None;
            self.document.cards.push(Card {
                text: String::new(),
                column_id,
                checked: false,
            });
            self.view.selected_card = Some(self.document.cards.len() - 1);
            self.view.editing_card = self.view.selected_card;
            changed = true;
        }
        if changed {
            self.changed();
        }
    }

    fn start_column_edit(&mut self, editor: ColumnEditor) {
        if let Some(previous) = self.view.column_editor.replace(editor) {
            if let Some(column) = self
                .document
                .columns
                .iter_mut()
                .find(|column| Some(&column.id) == previous.id.as_ref())
            {
                let title = previous.title.trim();
                if !title.is_empty() && title != column.title {
                    column.title = title.to_owned();
                    self.changed();
                }
            }
        }
    }

    fn dialogs(&mut self, ui: &mut Ui<'_>) {
        if ui.dialog_dismissed("todo-column") {
            self.view.column_editor = None;
        }
        if let Some(mut editor) = self
            .view
            .column_editor
            .clone()
            .filter(|editor| editor.id.is_none())
        {
            if !ui.is_dialog_open("todo-column") {
                ui.open_dialog("todo-column");
            }
            let mut confirm = false;
            let mut cancel = false;
            ui.dialog("todo-column").title("添加栏目").children(|ui| {
                ui.column().w_fill().gap(16).children(|ui| {
                    let submitted = ui
                        .text_input(&mut editor.title)
                        .w_fill()
                        .placeholder("栏目标题")
                        .autofocus()
                        .submitted();
                    ui.row().w_fill().gap(8).justify_end().children(|ui| {
                        cancel = ui.button("取消").ghost().clicked();
                        confirm = (ui
                            .button("保存")
                            .primary()
                            .disabled(editor.title.trim().is_empty())
                            .clicked()
                            || submitted)
                            && !editor.title.trim().is_empty();
                    });
                });
            });
            if confirm {
                self.view.reveal_column = true;
                let id = self.document.add_column();
                if let Some(column) = self
                    .document
                    .columns
                    .iter_mut()
                    .find(|column| column.id == id)
                {
                    column.title = editor.title.trim().to_owned();
                    self.changed();
                }
                self.view.column_editor = None;
                ui.close_dialog("todo-column");
            } else if cancel {
                self.view.column_editor = None;
                ui.close_dialog("todo-column");
            } else {
                self.view.column_editor = Some(editor);
            }
        }
        if ui.dialog_dismissed("remove-todo-column") {
            self.view.removing_column = None;
        }
        if let Some(id) = self.view.removing_column.clone() {
            if let (Some(column), Some(target)) = (
                self.document.columns.iter().find(|column| column.id == id),
                self.document.columns.iter().find(|column| column.id != id),
            ) {
                if !ui.is_dialog_open("remove-todo-column") {
                    ui.open_dialog("remove-todo-column");
                }
                let mut confirm = false;
                let mut cancel = false;
                ui.dialog("remove-todo-column")
                    .title("删除栏目")
                    .children(|ui| {
                        ui.column().w_fill().gap(16).children(|ui| {
                            ui.text(format!(
                                "删除“{}”后，其中的 {} 项任务将移至“{}”。",
                                column.title,
                                self.document
                                    .cards
                                    .iter()
                                    .filter(|card| card.column_id == id)
                                    .count(),
                                target.title,
                            ))
                            .w_fill();
                            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                                cancel = ui.button("取消").ghost().clicked();
                                confirm = ui.button("删除栏目").danger().clicked();
                            });
                        });
                    });
                if confirm {
                    if self.document.remove_column(&id) {
                        self.view.selected_card = None;
                        self.view.editing_card = None;
                        self.changed();
                    }
                    self.view.removing_column = None;
                    ui.close_dialog("remove-todo-column");
                } else if cancel {
                    self.view.removing_column = None;
                    ui.close_dialog("remove-todo-column");
                }
            }
        }
        if ui.dialog_dismissed("create-entry") {
            self.create = None;
        }
        if let Some(mut kind) = self.create {
            if !ui.is_dialog_open("create-entry") {
                ui.open_dialog("create-entry");
            }
            let title = match kind {
                Create::Folder => "新建文件夹".into(),
                Create::Document(kind) => format!("新建{}", kind_name(kind)),
            };
            ui.dialog("create-entry").title(title).children(|ui| {
                ui.column().w_fill().gap(14).children(|ui| {
                    ui.text(format!(
                        "创建到：{}",
                        if self.folder.as_os_str().is_empty() {
                            "工作区根目录".into()
                        } else {
                            self.folder.to_string_lossy()
                        }
                    ))
                    .text_sm()
                    .muted();
                    if let Create::Document(mut document_kind) = kind {
                        ui.row().w_fill().gap(8).children(|ui| {
                            for option in [
                                DocumentKind::Markdown,
                                DocumentKind::Todo,
                                DocumentKind::Canvas,
                                DocumentKind::MindMap,
                            ] {
                                if ui
                                    .button(kind_name(option))
                                    .icon(kind_icon(option))
                                    .when(option == document_kind, |button| button.primary())
                                    .when(option != document_kind, |button| button.outline())
                                    .w_fill()
                                    .small()
                                    .clicked()
                                {
                                    document_kind = option;
                                }
                            }
                        });
                        kind = Create::Document(document_kind);
                        self.create = Some(kind);
                    }
                    let submitted = ui
                        .text_input(&mut self.new_name)
                        .w_fill()
                        .placeholder("输入名称")
                        .autofocus()
                        .submitted();
                    ui.row().w_fill().gap(8).justify_end().children(|ui| {
                        if ui.button("取消").ghost().clicked() {
                            self.create = None;
                        }
                        if ui
                            .button("创建")
                            .primary()
                            .disabled(self.new_name.trim().is_empty())
                            .clicked()
                            || submitted
                        {
                            self.create_entry(kind);
                        }
                    });
                });
            });
            if self.create.is_none() {
                ui.close_dialog("create-entry");
            }
        }
        if ui.dialog_dismissed("remove-folder") {
            self.view.removing_folder = None;
        }
        if let Some(path) = self.view.removing_folder.clone() {
            if !ui.is_dialog_open("remove-folder") {
                ui.open_dialog("remove-folder");
            }
            let mut confirm = false;
            let mut cancel = false;
            ui.dialog("remove-folder").title("删除文件夹").children(|ui| {
                ui.column().w_fill().gap(16).children(|ui| {
                    ui.text(format!("永久删除“{}”及其全部内容？", path.display())).w_fill();
                    ui.row().w_fill().gap(8).justify_end().children(|ui| {
                        cancel = ui.button("取消").ghost().clicked();
                        confirm = ui.button("删除文件夹").danger().clicked();
                    });
                });
            });
            if confirm || cancel {
                self.view.removing_folder = None;
                ui.close_dialog("remove-folder");
                if confirm {
                    self.change_entry(&path, None, true);
                }
            }
        }
        if ui.dialog_dismissed("folder-color") {
            self.view.color_folder = None;
        }
        if let Some((path, mut color)) = self.view.color_folder.clone() {
            if !ui.is_dialog_open("folder-color") {
                ui.open_dialog("folder-color");
            }
            let mut confirm = false;
            let mut cancel = false;
            ui.dialog("folder-color")
                .title("文件夹颜色")
                .children(|ui| {
                    ui.column().w_fill().gap(16).children(|ui| {
                        ui.text(path.file_name().unwrap_or_default().to_string_lossy())
                            .muted();
                        if let Some(preset) = color_presets(ui, color, false) {
                            color = preset;
                        }
                        ui.row().gap(12).items_center().children(|ui| {
                            ui.text("自定义").text_sm().muted();
                            ui.color_picker(&mut color);
                        });
                        ui.row().w_fill().gap(8).justify_end().children(|ui| {
                            cancel = ui.button("取消").ghost().clicked();
                            confirm = ui.button("应用颜色").primary().clicked();
                        });
                    });
                });
            if confirm {
                self.set_color(path, color);
                self.view.color_folder = None;
                ui.close_dialog("folder-color");
            } else if cancel {
                self.view.color_folder = None;
                ui.close_dialog("folder-color");
            } else {
                self.view.color_folder = Some((path, color));
            }
        }
        if ui.dialog_dismissed("error") {
            self.error = None;
        }
        if let Some(error) = self.error.clone() {
            if !ui.is_dialog_open("error") {
                ui.open_dialog("error");
            }
            ui.dialog("error").title("操作未完成").children(|ui| {
                ui.column().w_fill().gap(16).children(|ui| {
                    ui.text(error).w_fill();
                    ui.row().w_fill().justify_end().children(|ui| {
                        if ui.button("知道了").primary().clicked() {
                            self.error = None;
                            ui.close_dialog("error");
                        }
                    });
                });
            });
        }
    }
}

pub(crate) fn color_presets(ui: &mut Ui<'_>, color: Color, compact: bool) -> Option<Color> {
    let mut selected = None;
    let size = if compact { 20.0 } else { 32.0 };
    let inset = if compact { 3.0 } else { 5.0 };
    ui.row().gap(if compact { 2 } else { 8 }).children(|ui| {
        for preset in COLORS {
            let current = color == preset;
            let dot = ui
                .canvas(size, size)
                .rounded(size / 2.0)
                .keys(&[cpui::Key::Space, cpui::Key::Enter])
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(color_hex(preset))
                .aria_value(if current { "已选择" } else { "未选择" })
                .paint(|p| {
                    p.rounded(
                        Rect::new(inset, inset, size - inset * 2.0, size - inset * 2.0),
                        size / 2.0 - inset,
                        preset,
                    );
                    if current {
                        p.circle(
                            (size / 2.0, size / 2.0),
                            size / 2.0 - 2.0,
                            2.0,
                            p.theme().accent,
                        );
                    }
                });
            if dot.hovered() {
                ui.set_cursor(cpui::CursorIcon::Pointer);
            }
            if dot.clicked()
                || ui.key_pressed_on(&dot, cpui::Key::Space)
                || ui.key_pressed_on(&dot, cpui::Key::Enter)
            {
                selected = Some(preset);
            }
        }
    });
    selected
}

fn card_text_editor(ui: &mut Ui<'_>, text: &mut String) -> cpui::Response {
    let theme = ui.theme();
    let metrics = ui.font_system().metrics(cpui::Font::ui(theme.font_size));
    let line = (metrics.ascent + metrics.descent).ceil();
    let advance = (theme.font_size * 1.5).max(line).round();
    ui.stack()
        .w_fill()
        .min_h(advance)
        .self_center()
        .children(|ui| {
            let edit = ui
                .textarea(text)
                .w_fill()
                .h_fill()
                .absolute()
                .inset(0)
                .unframed()
                .autofocus()
                .response();
            ui.set_scroll_offset(&edit, 0);
            let selection = ui.text_selection(&edit);
            let mut measured = text.clone();
            if edit.focused() && !ui.input().preedit.is_empty() {
                if let Some(selection) = selection {
                    measured.replace_range(selection.range(), &ui.input().preedit);
                }
            }
            ui.text(measured)
                .w_fill()
                .line_height(advance / theme.text_scale)
                .text_color(theme.foreground.alpha(0.0))
                .aria_label("")
                .aria_value("");
            if let Some(selection) = selection {
                let caret = selection.caret_rect;
                let current = (
                    selection.caret,
                    ui.input().preedit.clone(),
                    ui.input().preedit_cursor,
                );
                let previous = ui.local_mut(
                    "caret",
                    || None,
                    |previous| previous.replace(current.clone()),
                );
                let top = caret.y - edit.rect().y + ui.scroll_offset(&edit);
                let marker = ui
                    .column()
                    .absolute()
                    .w(1)
                    .h(line)
                    .left(caret.x - edit.rect().x)
                    .top(top)
                    .children(|ui| ui.canvas(1, line).pointer_events_none().paint(|_| {}));
                if edit.focused() && (edit.changed() || previous != Some(current)) {
                    ui.scroll_into_view(&marker);
                }
            }
            edit
        })
}

fn visible_entries<'a>(
    entries: &'a [WorkspaceEntry],
    expanded: &BTreeSet<PathBuf>,
    search: &str,
    descending: bool,
    depth: usize,
    rows: &mut Vec<(&'a WorkspaceEntry, usize)>,
) {
    let mut sorted: Vec<_> = entries.iter().collect();
    sorted.sort_by_cached_key(|&entry| {
        let name = entry.name.to_lowercase();
        (week_sort_key(&name).unwrap_or(name), &entry.path)
    });
    if descending {
        sorted.reverse();
    }
    for entry in sorted {
        if !search.is_empty() && !entry_matches(entry, search) {
            continue;
        }
        rows.push((entry, depth));
        if entry.is_dir && (expanded.contains(&entry.path) || !search.is_empty()) {
            visible_entries(
                &entry.children,
                expanded,
                search,
                descending,
                depth + 1,
                rows,
            );
        }
    }
}

fn week_sort_key(name: &str) -> Option<String> {
    let (prefix, rest) = name.rsplit_once('第')?;
    let (number, suffix) = rest.split_once('周')?;
    let digit = |s: &str| {
        ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"]
            .iter()
            .position(|&d| d == s)
    };
    let week = if let Some((tens, ones)) = number.split_once('十') {
        let tens = if tens.is_empty() { 1 } else { digit(tens)? };
        let ones = if ones.is_empty() { 0 } else { digit(ones)? };
        tens * 10 + ones
    } else {
        digit(number).or_else(|| number.parse().ok())?
    };
    Some(format!("{prefix}第{week:020}周{suffix}"))
}

fn entry_matches(entry: &WorkspaceEntry, search: &str) -> bool {
    entry.name.to_lowercase().contains(search)
        || entry
            .children
            .iter()
            .any(|entry| entry_matches(entry, search))
}

fn parse_color(color: &str) -> Option<Color> {
    Some(Color::hex(
        u32::from_str_radix(color.strip_prefix('#')?, 16).ok()?,
    ))
}

pub(crate) fn kind_name(kind: DocumentKind) -> &'static str {
    match kind {
        DocumentKind::Markdown => "文本",
        DocumentKind::Todo => "看板",
        DocumentKind::Canvas => "画板",
        DocumentKind::MindMap => "导图",
    }
}

pub(crate) fn kind_icon(kind: DocumentKind) -> IconName {
    match kind {
        DocumentKind::Markdown => IconName::FileMarkdown,
        DocumentKind::Todo => IconName::SquareCheck,
        DocumentKind::Canvas => IconName::PenTool,
        DocumentKind::MindMap => IconName::GitBranch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Key, Offscreen};

    struct Session {
        app: App,
        context: Context,
        target: Offscreen,
    }

    impl Session {
        fn new(kind: DocumentKind) -> Self {
            let mut app = crate::tests::app();
            if kind != DocumentKind::Todo {
                app.document = new_document("交互检查", kind);
            }
            let mut context = Context::new(theme(false));
            context.set_themes(
                cpui::Theme {
                    motion: 0.0,
                    ..theme(false)
                },
                cpui::Theme {
                    motion: 0.0,
                    ..theme(true)
                },
            );
            context.set_appearance(Appearance::Light);
            let mut session = Self {
                app,
                context,
                target: Offscreen::new(1260.0, 820.0, 1.0).unwrap(),
            };
            session.frame();
            session.frame();
            session
        }

        fn frame(&mut self) -> cpui::FrameOutput {
            self.context.frame(&mut self.target, &mut self.app)
        }

        fn markdown_workspace(root: &Path) -> Self {
            let mut session = Self::new(DocumentKind::Markdown);
            session.app.document.markdown = "原内容".into();
            fs::create_dir_all(root.join("notes/week")).unwrap();
            session
                .app
                .document
                .save(root.join("notes/week/note.md"))
                .unwrap();
            session.app.load_workspace(root.to_owned());
            session.app.settings.autosave_enabled = false;
            session.frame();
            session.click_label("Markdown 源码");
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session
        }

        fn visual_markdown(source: &str) -> Self {
            let mut session = Self::new(DocumentKind::Markdown);
            session.app.document.markdown = source.into();
            session.app.markdown_mode = markdown::Mode::Visual;
            session.app.changed();
            session.frame();
            session.frame();
            session
        }

        fn paste(&mut self, text: Option<&'static str>) {
            struct Paste(App, Option<&'static str>);

            impl cpui::App for Paste {
                fn ui(&mut self, ui: &mut Ui<'_>) {
                    if let Some(text) = self.1 {
                        ui.copy_text(text);
                    } else {
                        ui.copy_image(
                            cpui::ClipboardImage::from_png(
                                include_bytes!("../assets/gw.png").to_vec(),
                            )
                            .unwrap(),
                        );
                    }
                    cpui::App::ui(&mut self.0, ui);
                }
            }

            self.context.input.shortcuts.push(Shortcut::command('v'));
            self.context.input.text = text.unwrap_or_default().into();
            let mut paste = Paste(std::mem::replace(&mut self.app, crate::tests::app()), text);
            self.context.frame(&mut self.target, &mut paste);
            self.app = paste.0;
        }

        fn press(&mut self, at: (f32, f32)) {
            self.context.input.pointer = Some(at);
            self.context.input.pressed = true;
            self.context.input.down = true;
            self.frame();
        }

        fn drag(&mut self, to: (f32, f32)) {
            self.context.input.pointer = Some(to);
            self.context.input.down = true;
            self.frame();
        }

        fn release(&mut self, at: (f32, f32)) -> cpui::FrameOutput {
            self.context.input.pointer = Some(at);
            self.context.input.down = false;
            self.context.input.released = true;
            self.frame()
        }

        fn click(&mut self, at: (f32, f32)) -> cpui::FrameOutput {
            self.press(at);
            self.release(at)
        }

        fn double_click(&mut self, at: (f32, f32)) {
            let time = Instant::now();
            self.context.input.time = Some(time);
            self.click(at);
            self.context.input.time = Some(time + Duration::from_millis(100));
            self.click(at);
            self.frame();
        }

        fn double_click_file(&mut self, name: &str) {
            let bounds = self.text_bounds(name);
            self.double_click((
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            ));
        }

        fn text_bounds(&self, text: &str) -> cpui::accesskit::Rect {
            self.context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.value() == Some(text) && node.label() != Some("修改名称"))
                .unwrap_or_else(|| panic!("missing text: {text}"))
                .1
                .bounds()
                .unwrap()
        }

        fn click_label(&mut self, label: &str) -> cpui::FrameOutput {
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
            ))
        }

        fn click_column_title(&mut self, title: &str) -> cpui::FrameOutput {
            let bounds = self
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.value() == Some(title))
                .unwrap_or_else(|| panic!("missing column title: {title}"))
                .1
                .bounds()
                .unwrap();
            self.click((
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            ))
        }
    }

    #[test]
    fn compact_header_keeps_controls_aligned_and_sidebar_actions_below_it() {
        for width in [390.0, 768.0, 880.0, 1024.0, 1440.0] {
            for insets in [
                cpui::TitleBarInsets::default(),
                cpui::TitleBarInsets::new(78.0, 0.0, 28.0),
                cpui::TitleBarInsets::new(0.0, 138.0, 32.0),
            ] {
                for collapsed in [false, true] {
                    if width < 880.0 && (!collapsed || insets.height > 0.0) {
                        continue;
                    }
                    let mut session = Session::new(DocumentKind::Markdown);
                    session.target = Offscreen::new(width, 820.0, 1.0).unwrap();
                    session.context.set_title_bar_insets(insets);
                    session.app.view.sidebar_collapsed = collapsed;
                    session.app.document.title = "需要完整保留的长文档名称".repeat(20);
                    session.app.settings.autosave_enabled = false;
                    session.app.dirty = true;
                    session.frame();
                    session.frame();
                    let labels = [
                        if collapsed {
                            "展开侧边栏"
                        } else {
                            "折叠侧边栏"
                        },
                        "修改名称",
                        "保存",
                        "Markdown 显示模式",
                        "导出 PNG",
                    ];
                    let nodes = session.context.accessibility().nodes;
                    let controls = labels.map(|label| {
                        nodes
                            .iter()
                            .find(|(_, node)| node.label() == Some(label))
                            .unwrap()
                            .1
                            .bounds()
                            .unwrap()
                    });
                    let header_height = f64::from(insets.height.max(44.0));
                    let sidebar_below = ["新建", "全部折叠", "排序"].iter().all(|label| {
                        let control = nodes.iter().find(|(_, node)| node.label() == Some(*label));
                        if collapsed {
                            control.is_none()
                        } else {
                            control.is_some_and(|(_, node)| {
                                node.bounds()
                                    .is_some_and(|bounds| bounds.y0 >= header_height)
                            })
                        }
                    });
                    if let Ok(directory) = std::env::var("WORKBENCH_PREVIEW_DIR") {
                        fs::create_dir_all(&directory).unwrap();
                        let snapshot = session.target.snapshot();
                        image::save_buffer(
                            Path::new(&directory)
                                .join(format!("toolbar-{width}-{}-{collapsed}.png", insets.height)),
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
                    session.click_label("修改名称");
                    session.frame();
                    let renamed = session.context.accessibility().nodes;
                    let name = renamed
                        .iter()
                        .find(|(_, node)| node.label() == Some("文档名称"))
                        .unwrap()
                        .1
                        .bounds()
                        .unwrap();
                    assert!(
                        sidebar_below
                            && controls.iter().all(|bounds| {
                                bounds.x0 >= f64::from(insets.left)
                                    && bounds.x1 <= f64::from(width - insets.right)
                                    && bounds.y0 >= 0.0
                                    && bounds.y1 <= header_height
                                    && ((bounds.y0 + bounds.y1) / 2.0 - header_height / 2.0).abs() < 0.5
                            })
                            && controls.windows(2).all(|pair| pair[0].x1 <= pair[1].x0)
                            && name.x0 >= controls[1].x0
                            && name.x1 <= controls[2].x0
                            && labels[2..].iter().zip(&controls[2..]).all(|(label, bounds)| {
                                renamed
                                    .iter()
                                    .find(|(_, node)| node.label() == Some(*label))
                                    .and_then(|(_, node)| node.bounds()) == Some(*bounds)
                            }),
                        "width={width}, insets={insets:?}, collapsed={collapsed}: {controls:?}, name={name:?}, sidebar_below={sidebar_below}",
                    );
                }
            }
        }
    }

    #[test]
    fn save_shortcut_writes_the_latest_edit_with_the_editor_focused() {
        for mode in [
            markdown::Mode::Split,
            markdown::Mode::Edit,
            markdown::Mode::Visual,
        ] {
            let root = crate::tests::TestWorkspace::new();
            let mut session = Session::markdown_workspace(&root.0);
            session.app.markdown_mode = mode;
            session.frame();
            session.frame();
            session.click_label(if mode == markdown::Mode::Visual {
                "Markdown 内容 1"
            } else {
                "Markdown 源码"
            });
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.context.input.text = "快捷键保存内容".into();
            session.context.input.shortcuts.push(Shortcut {
                mods: cpui::Mods {
                    cmd: cfg!(target_os = "macos"),
                    ctrl: !cfg!(target_os = "macos"),
                    ..cpui::Mods::default()
                },
                key: 's'.into(),
            });
            session.frame();
            assert_eq!(
                (
                    session.app.dirty,
                    Document::load(root.0.join(&session.app.path))
                        .unwrap()
                        .markdown,
                ),
                (false, "快捷键保存内容".into()),
                "{mode:?}",
            );
        }
    }

    #[test]
    fn document_modules_only_show_their_own_editor() {
        for (kind, editor) in [
            (DocumentKind::Markdown, "Markdown 源码"),
            (DocumentKind::Todo, "添加栏目"),
            (DocumentKind::Canvas, "画笔"),
            (DocumentKind::MindMap, "导图画布"),
        ] {
            let session = Session::new(kind);
            let nodes = session.context.accessibility().nodes;
            assert_eq!(
                (
                    nodes.iter().any(|(_, node)| node.label() == Some(editor)),
                    nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("文档视图")),
                    nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("Markdown 源码")),
                    nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("Markdown 显示模式")),
                ),
                (
                    true,
                    false,
                    kind == DocumentKind::Markdown,
                    kind == DocumentKind::Markdown,
                ),
                "{kind:?}",
            );
        }
    }

    #[test]
    fn manual_save_button_is_hidden_when_autosave_is_enabled() {
        let mut session = Session::new(DocumentKind::Todo);
        assert!(!session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("保存")));
        session.app.settings.autosave_enabled = false;
        session.frame();
        assert!(session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("保存")));
    }

    #[test]
    fn mindmap_png_export_keeps_theme_colors_and_retina_resolution() {
        let root = crate::tests::TestWorkspace::new();
        for dark in [false, true] {
            for custom_line in [false, true] {
                let mut session = Session::new(DocumentKind::MindMap);
                session.app.settings.dark_mode = dark;
                session.context.set_appearance(if dark {
                    Appearance::Dark
                } else {
                    Appearance::Light
                });
                session.app.document.mind_nodes = vec![
                    MindNode {
                        id: "root".into(),
                        pos: [-400.0, 0.0],
                        ..MindNode::default()
                    },
                    MindNode {
                        id: "child".into(),
                        parent: Some("root".into()),
                        ..MindNode::default()
                    },
                    MindNode {
                        id: "custom".into(),
                        pos: [400.0, 0.0],
                        parent: Some("child".into()),
                        color: Some("#123456".into()),
                        ..MindNode::default()
                    },
                ];
                session.app.document.mind_line_style = MindMapLineStyle::Straight;
                session.app.document.mind_line_color = custom_line.then(|| "#12c56a".into());
                session.app.selected_node = None;
                session.app.zoom = 0.6;
                session.app.pan = [20.0, -30.0];
                session.frame();
                session.frame();
                let (id, _) = session.click_label("导出 PNG").file_dialog.unwrap();
                let path = root.0.join(format!("mindmap-{dark}-{custom_line}.png"));
                session.context.input.file_dialog = Some((id, vec![path.clone()]));
                session.frame();
                let image = image::open(path).unwrap().to_rgba8();
                let colors = [
                    ACCENT,
                    theme(dark).surface,
                    Color::hex(0x123456),
                    if custom_line {
                        Color::hex(0x12c56a)
                    } else {
                        theme(dark).border_strong
                    },
                ]
                .map(|color| {
                    Some([
                        (color.r * 255.0).round() as u8,
                        (color.g * 255.0).round() as u8,
                        (color.b * 255.0).round() as u8,
                        255,
                    ])
                });
                assert_eq!(
                    (
                        image.dimensions(),
                        [(234, 104), (1034, 104), (1834, 104), (634, 104)]
                            .map(|(x, y)| image.get_pixel_checked(x, y).map(|pixel| pixel.0)),
                        session.app.error.as_deref(),
                    ),
                    ((2068, 208), colors, None),
                    "dark={dark}, custom_line={custom_line}",
                );
            }
        }
    }

    #[test]
    fn markdown_exports_the_full_preview_in_every_display_mode() {
        let root = crate::tests::TestWorkspace::new();
        fs::create_dir_all(root.0.join("attachments")).unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([212, 48, 64, 255]))
            .save(root.0.join("attachments/footer.png"))
            .unwrap();
        for mode in [
            markdown::Mode::Split,
            markdown::Mode::Preview,
            markdown::Mode::Edit,
            markdown::Mode::Visual,
        ] {
            let mut session = Session::new(DocumentKind::Markdown);
            session.app.path = root.0.join("note.md");
            session.app.markdown_mode = mode;
            session.app.document.markdown = format!(
                "# 导出标题\n\n{}\n\n| 标题 | 内容 |\n| --- | --- |\n| 表格 | **加粗** |\n\n> 引用\n\n```rust\nlet value = 1;\n```\n\n- [x] 已完成\n\n最后一段\n\n![尾图](attachments/footer.png)",
                "解析后的 **加粗** 和 *斜体* 内容。\n\n".repeat(40),
            );
            session.app.changed();
            session.frame();
            session.frame();
            if mode != markdown::Mode::Edit {
                session.click_label("折叠小节");
            }
            let (id, dialog) = session.click_label("导出 PNG").file_dialog.unwrap();
            let path = root.0.join(format!("{mode:?}.png"));
            session.context.input.file_dialog = Some((id, vec![path.clone()]));
            session.frame();
            let image = image::open(path).unwrap().to_rgba8();
            assert!(
                dialog.kind == cpui::FileDialogKind::SaveFile
                    && image.height() > session.target.snapshot().height
                    && image.pixels().any(|pixel| pixel[0] < 100)
                    && image.enumerate_pixels().any(|(_, y, pixel)| {
                        y > image.height() - 128 && pixel.0 == [212, 48, 64, 255]
                    })
                    && session.app.error.is_none(),
                "{mode:?} failed to export the full preview",
            );
        }
    }

    #[test]
    fn about_menu_opens_a_screenshot_sized_window() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("工作区选项");
        session.frame();
        let output = session.click_label("关于");
        let [(window, options)] = output.open_windows.as_slice() else {
            panic!("expected the about window to open");
        };
        assert_eq!(
            (
                *window,
                options.title.as_str(),
                options.size,
                options.resizable,
                options.parent,
            ),
            (
                cpui::Window::named("about"),
                "",
                (440.0, 198.0),
                false,
                Some(cpui::Window::MAIN),
            ),
        );
    }

    #[test]
    fn about_content_fits_inside_the_screenshot_sized_window() {
        let mut session = Session::new(DocumentKind::Todo);
        let about = cpui::Window::named("about");
        session
            .context
            .set_windows(about, &[cpui::Window::MAIN, about]);
        session.target = Offscreen::new(440.0, 198.0, 1.0).unwrap();
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.value() == Some("Coding is life, life is fancy."))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(bounds.x0 >= 0.0 && bounds.y0 >= 0.0 && bounds.x1 <= 440.0 && bounds.y1 <= 198.0);
    }

    #[test]
    fn escape_closes_the_about_window() {
        let mut session = Session::new(DocumentKind::Todo);
        let about = cpui::Window::named("about");
        session
            .context
            .set_windows(about, &[cpui::Window::MAIN, about]);
        session.context.input.keys.push(Key::Escape);
        assert!(session.frame().close_window);
    }

    #[test]
    fn create_dialog_uses_the_selected_type_and_preserves_the_name() {
        for kind in [
            DocumentKind::Markdown,
            DocumentKind::Todo,
            DocumentKind::Canvas,
            DocumentKind::MindMap,
        ] {
            let mut session = Session::new(DocumentKind::Markdown);
            session.app.create = Some(Create::Document(DocumentKind::Markdown));
            session.app.new_name = "本周计划".into();
            session.frame();
            session.frame();
            session.click_label(kind_name(kind));
            session.click_label("创建");
            assert_eq!(
                (
                    session.app.document.kind,
                    session.app.document.title.as_str(),
                    session.app.create.is_none(),
                ),
                (kind, "本周计划", true),
            );
        }
    }

    #[test]
    fn create_dialog_preserves_the_type_chosen_in_the_menu() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.click_label("新建");
        session.click_label("新建导图");
        session.frame();
        session.context.input.text = "产品规划".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        assert_eq!(
            (
                session.app.document.kind,
                session.app.document.title.as_str(),
                session.app.create.is_none(),
            ),
            (DocumentKind::MindMap, "产品规划", true),
        );
    }

    #[test]
    fn create_folder_dialog_has_no_document_type_choices() {
        let mut session = Session::new(DocumentKind::Markdown);
        let document = session.app.document.clone();
        session.app.create = Some(Create::Folder);
        session.app.new_name = "新的文件夹".into();
        session.frame();
        session.frame();
        let type_choice = session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("导图"));
        session.click_label("创建");
        assert_eq!(
            (
                type_choice,
                &session.app.document,
                session.app.folder.file_name().unwrap().to_str(),
                session.app.create.is_none(),
            ),
            (false, &document, Some("新的文件夹"), true),
        );
    }

    #[test]
    fn markdown_toolbar_formats_chinese_selections_and_preserves_focus_and_undo() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = "中文内容".into();
        session.app.changed();
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("加粗");
        session.frame();
        let formatted = session.app.document.markdown.clone();
        let tree = session.context.accessibility();
        let focused = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, node)| node.label())
            .map(str::to_owned);
        session.context.input.keys.push(Key::Undo);
        session.frame();
        let undone = session.app.document.markdown.clone();
        session.context.input.keys.push(Key::Redo);
        session.frame();
        assert_eq!(
            (
                formatted.as_str(),
                focused.as_deref(),
                undone.as_str(),
                session.app.document.markdown.as_str(),
            ),
            (
                "**中文内容**",
                Some("Markdown 源码"),
                "中文内容",
                "**中文内容**",
            ),
        );
    }

    #[test]
    fn markdown_toolbar_inserts_images_and_preserves_focus_and_undo() {
        for mode in [markdown::Mode::Split, markdown::Mode::Edit] {
            for (content, alt) in [("", "图片"), ("中文内容", "中文内容")] {
                let mut session = Session::new(DocumentKind::Markdown);
                session.app.document.markdown = content.into();
                session.app.markdown_mode = mode;
                session.app.changed();
                session.frame();
                session.click_label("Markdown 源码");
                session.context.input.keys.push(Key::SelectAll);
                session.frame();
                session.click_label("图片");
                session.click_label("图片链接");
                session.frame();
                let inserted = session.app.document.markdown.clone();
                let tree = session.context.accessibility();
                let focused = tree
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == tree.focus)
                    .and_then(|(_, node)| node.label());
                session.context.input.keys.push(Key::Undo);
                session.frame();
                let undone = session.app.document.markdown.clone();
                session.context.input.keys.push(Key::Redo);
                session.frame();
                assert_eq!(
                    (
                        inserted.as_str(),
                        focused,
                        undone.as_str(),
                        session.app.document.markdown.as_str(),
                    ),
                    (
                        format!("![{alt}](https://)").as_str(),
                        Some("Markdown 源码"),
                        content,
                        inserted.as_str(),
                    ),
                );
            }
        }
    }

    #[test]
    fn markdown_visual_toolbar_inserts_images_and_undoes_them() {
        for (content, alt) in [("", "图片"), ("中文内容", "中文内容")] {
            let mut session = Session::visual_markdown(content);
            session.click_label("Markdown 内容 1");
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.click_label("图片");
            session.click_label("图片链接");
            session.frame();
            let inserted = session.app.document.markdown.clone();
            session.context.input.keys.push(Key::Undo);
            session.frame();
            let undone = session.app.document.markdown.clone();
            session.context.input.keys.push(Key::Redo);
            session.frame();
            let redone = session.app.document.markdown.clone();
            session.click_label("图片");
            session.click_label("图片链接");
            session.frame();
            assert_eq!(
                (
                    inserted.as_str(),
                    undone.as_str(),
                    redone.as_str(),
                    session.app.document.markdown.as_str(),
                ),
                (
                    format!("![{alt}](<https://>)").as_str(),
                    content,
                    inserted.as_str(),
                    alt,
                ),
            );
        }
    }

    #[test]
    fn markdown_image_picker_copies_by_default_and_can_reference_the_original() {
        for copy in [true, false] {
            let root = crate::tests::TestWorkspace::new();
            let mut session = Session::markdown_workspace(&root.0);
            let path = root.0.join("my photo.png");
            fs::write(&path, include_bytes!("../assets/gw.png")).unwrap();
            session.click_label("图片");
            if !copy {
                session.click_label("复制图片到 images");
            }
            let (id, _) = session.click_label("选择图片").file_dialog.unwrap();
            session.context.input.file_dialog = Some((id, vec![path.clone()]));
            session.frame();
            let target = session
                .app
                .document
                .markdown
                .strip_prefix("![图片](")
                .unwrap()
                .strip_suffix(')')
                .unwrap();
            let copied = root.0.join("images/my photo.png");
            let expected = if copy { &copied } else { &path };
            assert_eq!(
                (
                    target == "../../images/my%20photo.png",
                    target.starts_with("file:///"),
                    copied.exists(),
                    crate::images::resolve(&root.0, &session.app.path, target)
                        .and_then(|file| file.canonicalize().ok()),
                ),
                (copy, !copy, copy, Some(expected.canonicalize().unwrap())),
            );
        }
    }

    #[test]
    fn cancelling_the_markdown_image_picker_keeps_the_selection() {
        let root = crate::tests::TestWorkspace::new();
        let mut session = Session::markdown_workspace(&root.0);
        session.click_label("图片");
        let (id, _) = session.click_label("选择图片").file_dialog.unwrap();
        session.context.input.file_dialog = Some((id, Vec::new()));
        session.frame();
        session.context.input.text = "新内容".into();
        session.frame();
        assert_eq!(
            (
                session.app.document.markdown.as_str(),
                root.0.join("images").exists(),
            ),
            ("新内容", false),
        );
    }

    #[test]
    fn markdown_toolbar_numbers_each_selected_line() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = "苹果\n香蕉\n梨".into();
        session.app.changed();
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("编号列表");
        session.frame();
        assert_eq!(session.app.document.markdown, "1. 苹果\n2. 香蕉\n3. 梨");
    }

    #[test]
    fn markdown_toolbar_quotes_each_selected_line() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = "苹果\n香蕉".into();
        session.app.changed();
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("引用");
        session.frame();
        assert_eq!(session.app.document.markdown, "> 苹果\n> 香蕉");
    }

    #[test]
    fn markdown_visual_toolbar_quotes_selected_text() {
        let mut session = Session::visual_markdown("引用内容");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("引用");
        session.frame();
        assert_eq!(session.app.document.markdown, "> 引用内容");
    }

    #[test]
    fn markdown_editor_continues_numbered_lists_on_enter() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = "1. 周一\n2. 周二\n3. 周三".into();
        session.app.changed();
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::End);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.context.input.text = "周四".into();
        session.frame();

        assert_eq!(
            session.app.document.markdown,
            "1. 周一\n2. 周二\n3. 周三\n4. 周四"
        );
    }

    #[test]
    fn markdown_toolbar_changes_heading_levels_and_restores_body_text() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = "本周计划".into();
        session.app.changed();
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("标题");
        session.click_label("二级标题");
        session.frame();
        let heading = session.app.document.markdown.clone();
        session.click_label("标题");
        session.click_label("正文");
        session.frame();
        assert_eq!(
            (heading.as_str(), session.app.document.markdown.as_str()),
            ("## 本周计划", "本周计划"),
        );
    }

    #[test]
    fn markdown_toolbar_alignment_keeps_the_preview_text_visible() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = "居中正文".into();
        session.app.changed();
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("居中对齐");
        session.frame();
        let preview = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .filter(|(_, node)| node.role() == cpui::accesskit::Role::Label)
            .filter_map(|(_, node)| node.value().map(str::to_owned))
            .collect::<Vec<_>>();
        assert_eq!(
            (
                session.app.document.markdown.as_str(),
                preview.iter().any(|text| text == "居中正文"),
                preview.iter().any(|text| text.contains("<div")),
            ),
            ("<div align=\"center\">\n\n居中正文\n\n</div>", true, false,),
        );
    }

    #[test]
    fn markdown_heading_sections_collapse_their_children_and_expand_again() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown =
            "# 第一节\n\n第一节正文\n\n## 子标题\n\n子节正文\n\n# 第二节\n\n第二节正文".into();
        session.app.changed();
        session.frame();
        let heading = session.text_bounds("第一节");
        let body = session.text_bounds("第一节正文");
        let header = session.text_bounds("预览");
        let fold = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("折叠小节"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let source = session.app.document.markdown.clone();
        let revision = session.app.revision;
        session.click_label("折叠小节");
        session.frame();
        let collapsed = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .filter(|(_, node)| node.role() == cpui::accesskit::Role::Label)
            .filter_map(|(_, node)| node.value().map(str::to_owned))
            .collect::<Vec<_>>();
        session.click_label("展开小节");
        session.frame();
        let expanded = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .filter(|(_, node)| node.role() == cpui::accesskit::Role::Label)
            .filter_map(|(_, node)| node.value().map(str::to_owned))
            .collect::<Vec<_>>();
        assert_eq!(
            (
                fold.x1 <= heading.x0,
                (body.x0 - header.x0).abs() < 0.1,
                collapsed.iter().any(|text| text == "第一节"),
                ["第一节正文", "子标题", "子节正文"]
                    .iter()
                    .any(|text| collapsed.iter().any(|value| value == text)),
                ["第二节", "第二节正文"]
                    .iter()
                    .all(|text| collapsed.iter().any(|value| value == text)),
                ["第一节正文", "子标题", "子节正文"]
                    .iter()
                    .all(|text| expanded.iter().any(|value| value == text)),
                &session.app.document.markdown,
                session.app.revision,
            ),
            (true, true, true, false, true, true, &source, revision),
        );
    }

    #[test]
    fn markdown_visual_edits_rendered_headings_and_preserves_other_blocks() {
        let mut session = Session::visual_markdown(
            "# **原标题**\n\n段落 [链接](https://example.com)\n\n- [x] 完成\n",
        );
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "新标题".into();
        session.frame();
        let source_visible = session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Markdown 源码"));
        assert_eq!(
            (source_visible, session.app.document.markdown.as_str()),
            (
                false,
                "# **新标题**\n\n段落 [链接](https://example.com)\n\n- [x] 完成\n"
            )
        );
    }

    #[test]
    fn markdown_visual_formats_rendered_text_and_undoes_document_edits() {
        let mut session = Session::visual_markdown("中文正文");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.click_label("加粗");
        session.frame();
        let bold = session.app.document.markdown.clone();
        session.context.input.keys.push(Key::Undo);
        session.frame();
        let undone = session.app.document.markdown.clone();
        session.context.input.keys.push(Key::Redo);
        session.frame();
        assert_eq!(
            (
                bold.as_str(),
                undone.as_str(),
                session.app.document.markdown.as_str()
            ),
            ("**中文正文**", "中文正文", "**中文正文**")
        );
    }

    #[test]
    fn markdown_visual_enter_continues_tasks_and_keeps_the_new_item_editable() {
        let mut session = Session::visual_markdown("- [x] 第一项");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        session.context.input.text = "第二项".into();
        session.frame();
        assert_eq!(session.app.document.markdown, "- [x] 第一项\n- [ ] 第二项");
    }

    #[test]
    fn markdown_visual_enter_exits_an_empty_task_item() {
        let mut session =
            Session::visual_markdown("- [ ] 周一\n- [ ] 周二\n- [ ] 周三\n- [ ] 周四\n- [ ] ");
        session.click_label("Markdown 内容 5");
        session.context.input.keys.push(Key::Enter);
        session.frame();
        let checkboxes = session
            .context
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == cpui::accesskit::Role::CheckBox)
            .count();

        assert_eq!(
            (session.app.document.markdown.as_str(), checkboxes),
            ("- [ ] 周一\n- [ ] 周二\n- [ ] 周三\n- [ ] 周四\n", 4),
        );
    }

    #[test]
    fn markdown_visual_enter_splits_a_heading_into_a_new_paragraph() {
        let mut session = Session::visual_markdown("## 标题正文");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        session.context.input.text = "新段落".into();
        session.frame();
        assert_eq!(session.app.document.markdown, "## 标题正文\n\n新段落");
    }

    #[test]
    fn markdown_visual_enter_inserts_consecutive_blank_lines() {
        let mut session = Session::visual_markdown("第一段");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        for _ in 0..3 {
            session.context.input.keys.push(Key::Enter);
        }
        for _ in 0..3 {
            session.frame();
        }

        assert_eq!(session.app.document.markdown, "第一段\n\n\n\n\n\n");
    }

    #[test]
    fn markdown_visual_enter_continues_after_exiting_an_empty_task_item() {
        let mut session =
            Session::visual_markdown("- [ ] 周一\n- [ ] 周二\n- [ ] 周三\n- [ ] 周四");
        session.click_label("Markdown 内容 4");
        session.context.input.keys.push(Key::End);
        session.frame();
        for _ in 0..3 {
            session.context.input.keys.push(Key::Enter);
            session.frame();
        }

        assert_eq!(
            session.app.document.markdown,
            "- [ ] 周一\n- [ ] 周二\n- [ ] 周三\n- [ ] 周四\n\n\n"
        );
    }

    #[test]
    fn markdown_visual_enter_inserts_a_paragraph_before_the_following_paragraph() {
        let mut session = Session::visual_markdown("第一段\n\n后续段落");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        session.context.input.text = "新段落".into();
        session.frame();
        assert_eq!(
            session.app.document.markdown,
            "第一段\n\n新段落\n\n后续段落"
        );
    }

    #[test]
    fn markdown_visual_enter_at_paragraph_start_inserts_an_editable_blank_paragraph() {
        for (source, label, expected) in [
            (
                "明天买菜\n\n后续段落",
                "Markdown 内容 1",
                "新增\n\n明天买菜\n\n后续段落",
            ),
            (
                "- [ ] 周五\n\n明天买菜\n\n后续段落",
                "Markdown 内容 2",
                "- [ ] 周五\n\n新增\n\n明天买菜\n\n后续段落",
            ),
        ] {
            let mut session = Session::visual_markdown(source);
            session.click_label(label);
            session.context.input.keys.push(Key::Home);
            session.frame();
            session.context.input.keys.push(Key::Enter);
            session.frame();
            session.frame();
            session.context.input.keys.push(Key::Up);
            session.frame();
            session.frame();
            session.context.input.text = "新增".into();
            session.frame();

            assert_eq!(session.app.document.markdown, expected);
        }
    }

    #[test]
    fn markdown_visual_repeated_enter_at_paragraph_start_keeps_the_caret_with_the_text() {
        let mut session = Session::visual_markdown("明天买菜\n\n后续段落");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::Home);
        session.frame();
        for _ in 0..2 {
            session.context.input.keys.push(Key::Enter);
            session.frame();
            session.frame();
        }
        session.context.input.text = "今天和".into();
        session.frame();

        assert_eq!(
            session.app.document.markdown,
            "\n\n\n\n今天和明天买菜\n\n后续段落"
        );
    }

    #[test]
    fn markdown_visual_blank_paragraphs_support_undo_redo_and_backspace() {
        let source = "明天买菜\n\n后续段落";
        let mut session = Session::visual_markdown(source);
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::Home);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        session.context.input.keys.push(Key::Undo);
        session.frame();
        session.frame();
        let undone = session.app.document.markdown.clone();
        session.context.input.keys.push(Key::Redo);
        session.frame();
        session.frame();
        let redone = session.app.document.markdown.clone();
        session.context.input.keys.push(Key::Backspace);
        session.frame();
        session.frame();
        session.context.input.text = "今天和".into();
        session.frame();

        assert_eq!(
            (
                undone.as_str(),
                redone.as_str(),
                session.app.document.markdown.as_str()
            ),
            (
                source,
                "\n\n明天买菜\n\n后续段落",
                "今天和明天买菜\n\n后续段落"
            )
        );
    }

    #[test]
    fn markdown_visual_enter_on_a_blank_paragraph_keeps_both_blanks_editable() {
        let mut session = Session::visual_markdown("\n\n明天买菜");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        session.context.input.text = "新增".into();
        session.frame();

        assert_eq!(session.app.document.markdown, "\n\n新增\n\n明天买菜");
    }

    #[test]
    fn markdown_visual_deleting_a_blank_paragraph_keeps_the_remaining_blank_editable() {
        let mut session = Session::visual_markdown("第一段");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        for _ in 0..2 {
            session.context.input.keys.push(Key::Enter);
            session.frame();
            session.frame();
        }
        session.click_label("Markdown 内容 2");
        session.context.input.keys.push(Key::Backspace);
        session.frame();
        session.frame();
        session.click_label("Markdown 内容 2");
        session.context.input.text = "新段落".into();
        session.frame();

        assert_eq!(session.app.document.markdown, "第一段\n\n新段落");
    }

    #[test]
    fn markdown_visual_keeps_code_fences_closed_when_typing_at_the_end() {
        let mut session = Session::visual_markdown("```rust\nlet first = 1;\n```\n\n后续正文");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.context.input.text = "let second = 2;".into();
        session.frame();
        session.app.markdown_mode = markdown::Mode::Preview;
        session.frame();
        let following_paragraph_visible = session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some("后续正文"));
        assert_eq!(
            (
                session.app.document.markdown.as_str(),
                following_paragraph_visible,
            ),
            (
                "```rust\nlet first = 1;\nlet second = 2;\n```\n\n后续正文",
                true,
            ),
        );
    }

    #[test]
    fn markdown_visual_edits_table_cells_without_changing_the_table() {
        let mut session =
            Session::visual_markdown("| 名称 | 值 |\n| --- | --- |\n| **旧值** | `42` |\n");
        session.click_label("Markdown 内容 3");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "新值".into();
        session.frame();
        assert_eq!(
            session.app.document.markdown,
            "| 名称 | 值 |\n| --- | --- |\n|**新值**| `42` |\n"
        );
    }

    #[test]
    fn markdown_visual_edits_an_empty_document_and_keeps_content_when_switching_modes() {
        let mut session = Session::visual_markdown("");
        session.click_label("Markdown 内容 1");
        session.context.input.text = "第一段".into();
        session.frame();
        session.app.markdown_mode = markdown::Mode::Split;
        session.frame();
        session.app.markdown_mode = markdown::Mode::Visual;
        session.frame();
        assert_eq!(session.app.document.markdown, "第一段");
    }

    #[test]
    fn markdown_visual_is_available_from_the_display_mode_menu() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.click_label("Markdown 显示模式");
        session.click_label("所见即所得");
        session.frame();
        assert_eq!(session.app.markdown_mode, markdown::Mode::Visual);
    }

    #[test]
    fn markdown_visual_formats_a_new_empty_paragraph_before_typing() {
        let mut session = Session::visual_markdown("第一段\n\n后续段落");
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::End);
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        session.click_label("标题");
        session.click_label("二级标题");
        session.frame();
        session.context.input.text = "新增标题".into();
        session.frame();
        assert_eq!(
            session.app.document.markdown,
            "第一段\n\n## 新增标题\n\n后续段落"
        );
    }

    #[test]
    fn markdown_visual_saves_edits_and_supports_pasting_images_with_undo() {
        let root = crate::tests::TestWorkspace::new();
        let mut session = Session::markdown_workspace(&root.0);
        session.app.markdown_mode = markdown::Mode::Visual;
        session.frame();
        session.frame();
        session.click_label("Markdown 内容 1");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "渲染编辑".into();
        session.frame();
        session.app.save_document();
        let saved = Document::load(root.0.join(&session.app.path))
            .unwrap()
            .markdown;
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.paste(None);
        let image = session.app.document.markdown.clone();
        session.context.input.keys.push(Key::Undo);
        session.frame();
        assert_eq!(
            (
                saved.as_str(),
                image.as_str(),
                session.app.document.markdown.as_str()
            ),
            (
                "渲染编辑",
                "![图片](<../../images/image-1.png>)",
                "渲染编辑"
            )
        );
    }

    #[test]
    fn markdown_visual_keeps_section_folding_available() {
        let mut session = Session::visual_markdown("# 第一节\n\n子内容\n\n# 第二节\n\n第二节内容");
        session.click_label("折叠小节");
        session.frame();
        let hidden = !session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some("子内容"));
        session.click_label("展开小节");
        session.frame();
        let visible = session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some("子内容"));
        assert_eq!((hidden, visible), (true, true));
    }

    #[test]
    fn pasting_an_image_creates_the_images_directory_and_replaces_the_selection() {
        let root = crate::tests::TestWorkspace::new();
        let mut session = Session::markdown_workspace(&root.0);
        session.paste(None);
        let pasted = session.app.document.markdown.clone();
        let dirty = session.app.dirty;
        session.context.input.keys.push(Key::Undo);
        session.frame();
        assert_eq!(
            (
                pasted.as_str(),
                dirty,
                session.app.document.markdown.as_str(),
                fs::read_dir(root.0.join("images"))
                    .map(|files| files.count())
                    .ok(),
                fs::read(root.0.join("images/image-1.png"))
                    .is_ok_and(|png| png == include_bytes!("../assets/gw.png")),
            ),
            (
                "![图片](../../images/image-1.png)",
                true,
                "原内容",
                Some(1),
                true,
            ),
        );
    }

    #[test]
    fn pasting_text_does_not_create_an_images_directory() {
        let root = crate::tests::TestWorkspace::new();
        let mut session = Session::markdown_workspace(&root.0);
        session.paste(Some("粘贴文字"));
        assert_eq!(
            (
                session.app.document.markdown.as_str(),
                root.0.join("images").exists(),
            ),
            ("粘贴文字", false),
        );
    }

    #[test]
    fn failing_to_create_the_images_directory_preserves_the_document() {
        let root = crate::tests::TestWorkspace::new();
        let mut session = Session::markdown_workspace(&root.0);
        fs::write(root.0.join("images"), "现有文件").unwrap();
        session.paste(None);
        assert_eq!(
            (
                session.app.document.markdown.as_str(),
                session.app.dirty,
                session.app.error.is_some(),
                fs::read_to_string(root.0.join("images")).unwrap(),
            ),
            ("原内容", false, true, "现有文件".into()),
        );
    }

    #[test]
    fn collapsing_the_sidebar_expands_the_editor_and_restores_the_file_tree() {
        let mut session = Session::new(DocumentKind::Markdown);
        let path = session.app.path.clone();
        let expanded = session.app.view.expanded.clone();
        session.app.search = "出发准备".into();
        session.frame();
        session.click_label("折叠侧边栏");
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "# 折叠后继续编辑".into();
        session.frame();
        let collapsed_source = session.app.document.markdown.clone();
        session.click_label("展开侧边栏");
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "# 展开后继续编辑".into();
        session.frame();
        assert_eq!(
            (
                collapsed_source,
                &session.app.path,
                session.app.document.markdown.as_str(),
                session.app.search.as_str(),
                &session.app.view.expanded,
                session.app.view.sidebar_collapsed,
            ),
            (
                "# 折叠后继续编辑".into(),
                &path,
                "# 展开后继续编辑",
                "出发准备",
                &expanded,
                false,
            ),
        );
    }

    #[test]
    fn file_tree_sorting_preserves_hierarchy_in_both_directions() {
        let entries = vec![
            WorkspaceEntry {
                name: "Beta".into(),
                path: PathBuf::from("beta.md"),
                is_dir: false,
                color: None,
                children: Vec::new(),
            },
            WorkspaceEntry {
                name: "Alpha".into(),
                path: PathBuf::from("alpha"),
                is_dir: true,
                color: None,
                children: vec![WorkspaceEntry {
                    name: "Child".into(),
                    path: PathBuf::from("alpha/child.md"),
                    is_dir: false,
                    color: None,
                    children: Vec::new(),
                }],
            },
        ];
        let expanded = [PathBuf::from("alpha")].into_iter().collect();
        let mut ascending = Vec::new();
        visible_entries(&entries, &expanded, "", false, 0, &mut ascending);
        let mut descending = Vec::new();
        visible_entries(&entries, &expanded, "", true, 0, &mut descending);
        assert_eq!(
            (
                ascending
                    .iter()
                    .map(|(entry, _)| entry.path.as_path())
                    .collect::<Vec<_>>(),
                descending
                    .iter()
                    .map(|(entry, _)| entry.path.as_path())
                    .collect::<Vec<_>>(),
            ),
            (
                vec![
                    Path::new("alpha"),
                    Path::new("alpha/child.md"),
                    Path::new("beta.md")
                ],
                vec![
                    Path::new("beta.md"),
                    Path::new("alpha"),
                    Path::new("alpha/child.md")
                ],
            ),
        );
    }

    #[test]
    fn file_tree_sorts_weeks_numerically() {
        let entries = ["第三周.md", "第十周.md", "第二周.md", "第一周.md", "第九周.md"]
            .map(|name| entry(Path::new(name), false, None));
        let mut rows = Vec::new();
        visible_entries(&entries, &BTreeSet::new(), "", false, 0, &mut rows);
        assert_eq!(
            rows.iter()
                .map(|(entry, _)| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["第一周.md", "第二周.md", "第三周.md", "第九周.md", "第十周.md"],
        );
    }

    #[test]
    fn sidebar_actions_collapse_the_tree_and_open_folder_creation() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.search = "出发准备".into();
        session.frame();
        session.click_label("全部折叠");
        assert_eq!(
            (session.app.search.as_str(), session.app.view.expanded.len()),
            ("", 0)
        );
        session.click_label("新建");
        session.frame();
        assert_eq!(
            session
                .context
                .accessibility()
                .nodes
                .iter()
                .filter(|(_, node)| node.label() == Some("新建文件夹"))
                .count(),
            1,
        );
        session.click_label("新建文件夹");
        assert!(matches!(session.app.create, Some(Create::Folder)));
    }

    #[test]
    fn sidebar_images_open_in_the_content_area_and_save_the_document() {
        let root = crate::tests::TestWorkspace::new();
        fs::create_dir(root.0.join("images")).unwrap();
        fs::write(
            root.0.join("images/photo.png"),
            include_bytes!("../assets/gw.png"),
        )
        .unwrap();
        let mut session = Session::markdown_workspace(&root.0);
        session.app.document.markdown = "尚未保存".into();
        session.app.changed();
        session.app.view.expanded.insert(PathBuf::from("images"));
        session.frame();
        session.frame();
        let image = session.text_bounds("photo.png");
        session.click((
            ((image.x0 + image.x1) / 2.0) as f32,
            ((image.y0 + image.y1) / 2.0) as f32,
        ));
        session.frame();
        assert_eq!(
            (
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| {
                        node.role() == cpui::accesskit::Role::Image
                            && node.label() == Some("photo.png")
                    }),
                session.app.path.as_path(),
                session.app.document.markdown.as_str(),
                session.app.dirty,
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.role() == cpui::accesskit::Role::Dialog),
                Document::load(root.0.join("notes/week/note.md"))
                    .unwrap()
                    .markdown,
            ),
            (
                true,
                Path::new("images/photo.png"),
                "",
                false,
                false,
                "尚未保存".into()
            ),
        );
        session.context.input.keys.push(Key::Escape);
        session.frame();
        session.frame();
        assert!(session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| { node.role() == cpui::accesskit::Role::Image }));
        session
            .app
            .open_document(PathBuf::from("notes/week/note.md"));
        session.frame();
        assert_eq!(
            (
                session.app.document.markdown.as_str(),
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.role() == cpui::accesskit::Role::Image),
            ),
            ("尚未保存", false),
        );
    }

    #[test]
    fn image_preview_zoom_controls_resize_the_image() {
        let root = crate::tests::TestWorkspace::new();
        image::RgbImage::from_pixel(200, 100, image::Rgb([212, 48, 64]))
            .save(root.0.join("photo.png"))
            .unwrap();
        let mut session = Session::markdown_workspace(&root.0);
        session.app.open_document(PathBuf::from("photo.png"));
        session.frame();
        session.frame();
        let mut sizes = Vec::new();
        for control in ["放大", "缩小", "缩小", "复位"] {
            session.click_label(control);
            session.frame();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.role() == cpui::accesskit::Role::Image)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            sizes.push((bounds.x1 - bounds.x0, bounds.y1 - bounds.y0));
        }
        assert_eq!(
            sizes
                .into_iter()
                .map(|(width, height)| (width.round() as u32, height.round() as u32))
                .collect::<Vec<_>>(),
            [(240, 120), (200, 100), (167, 83), (200, 100)],
        );
    }

    #[test]
    fn large_image_previews_scroll_in_both_directions_and_accept_pinches() {
        let root = crate::tests::TestWorkspace::new();
        image::RgbImage::from_pixel(1400, 1000, image::Rgb([212, 48, 64]))
            .save(root.0.join("photo.png"))
            .unwrap();
        let mut session = Session::markdown_workspace(&root.0);
        session.app.open_document(PathBuf::from("photo.png"));
        session.frame();
        session.frame();
        let image_bounds = |session: &Session| {
            session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.role() == cpui::accesskit::Role::Image)
                .unwrap()
                .1
                .bounds()
                .unwrap()
        };
        let before = image_bounds(&session);
        session.context.input.pointer = Some((700.0, 400.0));
        session.context.input.scroll_x = 100.0;
        session.context.input.scroll = 100.0;
        session.frame();
        let scrolled = image_bounds(&session);
        session.context.input.pinch = Some(cpui::Pinch {
            factor: 0.5,
            center: (700.0, 400.0),
        });
        session.frame();
        session.frame();
        let zoomed = image_bounds(&session);
        assert!(
            scrolled.x0 < before.x0
                && scrolled.y0 < before.y0
                && (zoomed.width() - 700.0).abs() < 0.1
                && (zoomed.height() - 500.0).abs() < 0.1
                && zoomed.x0 >= before.x0
                && zoomed.y0 >= before.y0,
            "before: {before:?}, scrolled: {scrolled:?}, zoomed: {zoomed:?}",
        );
    }

    #[test]
    fn markdown_previews_render_standard_and_obsidian_images() {
        let root = crate::tests::TestWorkspace::new();
        fs::create_dir_all(root.0.join("attachments/screenshots")).unwrap();
        image::RgbImage::from_pixel(80, 40, image::Rgb([212, 48, 64]))
            .save(root.0.join("attachments/screenshots/证书 配置.png"))
            .unwrap();
        let mut session = Session::markdown_workspace(&root.0);
        let source = "部署流程：\n\n![标准图片](../../attachments/screenshots/证书%20配置.png)\n\n![[证书 配置.png]]\n\n结束";
        session.app.document.markdown = source.into();
        session.app.changed();
        for mode in [
            markdown::Mode::Split,
            markdown::Mode::Preview,
            markdown::Mode::Visual,
        ] {
            session.app.markdown_mode = mode;
            session.frame();
            session.frame();
            let labels: Vec<_> = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .filter(|(_, node)| node.role() == cpui::accesskit::Role::Image)
                .map(|(_, node)| node.label().unwrap().to_owned())
                .collect();
            assert_eq!(
                (
                    labels,
                    session
                        .target
                        .snapshot()
                        .pixels
                        .iter()
                        .filter(|pixel| **pixel & 0x00ff_ffff == 0xd43040)
                        .count(),
                    session.app.document.markdown.as_str()
                ),
                (
                    vec!["标准图片".into(), "证书 配置.png".into()],
                    80 * 40 * 2,
                    source
                ),
                "{mode:?}",
            );
        }
    }

    #[test]
    fn markdown_split_images_fit_the_preview_when_resizing() {
        let root = crate::tests::TestWorkspace::new();
        for (name, width, height) in [("wide", 2000, 1000), ("small", 80, 40)] {
            image::RgbImage::from_pixel(width, height, image::Rgb([212, 48, 64]))
                .save(root.0.join(format!("{name}.png")))
                .unwrap();
        }
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.path = root.0.join("note.md");
        session.app.document.markdown =
            "![宽图](wide.png)\n\n![小图](small.png)\n\n> ![引用图片](wide.png)\n\n- ![列表图片](wide.png)".into();
        session.app.changed();
        for (width, height) in [
            (1260.0, 820.0),
            (900.0, 700.0),
            (1600.0, 900.0),
            (900.0, 700.0),
        ] {
            session.target = Offscreen::new(width, height, 1.0).unwrap();
            session.frame();
            session.frame();
            let nodes = session.context.accessibility().nodes;
            let editor = nodes
                .iter()
                .find(|(_, node)| node.label() == Some("Markdown 源码"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let preview = nodes
                .iter()
                .find(|(_, node)| node.value() == Some("预览"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let images: Vec<_> = nodes
                .iter()
                .filter(|(_, node)| node.role() == cpui::accesskit::Role::Image)
                .map(|(_, node)| node.bounds().unwrap())
                .collect();
            assert!(
                images.len() == 4
                    && (images[0].width() - editor.width()).abs() < 0.1
                    && (images[0].width() - preview.width()).abs() < 0.1
                    && images.iter().all(|bounds| {
                        bounds.x0 >= preview.x0
                            && bounds.x1 <= preview.x1 + 0.1
                            && (bounds.height() * 2.0 - bounds.width()).abs() < 0.1
                    })
                    && images[1].width() == 80.0
                    && images[1].height() == 40.0,
                "window {width}×{height}: editor {editor:?}, images {images:?}"
            );
        }
    }

    #[test]
    fn broken_sidebar_images_report_an_error_and_keep_the_document() {
        let root = crate::tests::TestWorkspace::new();
        fs::write(root.0.join("broken.png"), b"invalid image").unwrap();
        let mut session = Session::markdown_workspace(&root.0);
        let path = session.app.path.clone();
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.value() == Some("broken.png"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        session.click((
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        ));
        session.frame();
        assert_eq!(
            (
                session
                    .app
                    .error
                    .as_ref()
                    .is_some_and(|error| error.starts_with("图片无法预览：")),
                session.app.path,
                session.app.image.is_none()
            ),
            (true, path, true),
        );
    }

    #[test]
    fn file_context_menu_creates_a_copy_with_pending_edits() {
        let root = crate::tests::TestWorkspace::new();
        new_document("note", DocumentKind::Markdown)
            .save(root.0.join("note.md"))
            .unwrap();
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.load_workspace(root.0.clone());
        session.app.settings.autosave_enabled = false;
        session.frame();
        session.frame();
        session.app.document.markdown = "尚未保存".into();
        session.app.changed();
        let entry = session.text_bounds("note");
        session.context.input.pointer = Some((
            ((entry.x0 + entry.x1) / 2.0) as f32,
            ((entry.y0 + entry.y1) / 2.0) as f32,
        ));
        session.context.input.secondary = true;
        session.frame();
        session.frame();
        session.click_label("创建副本");
        session.frame();
        assert_eq!(
            (
                session.app.error,
                session.app.path.as_path(),
                fs::read(root.0.join("note 副本.md")).unwrap(),
                session.app.dirty,
            ),
            (
                None,
                Path::new("note.md"),
                fs::read(root.0.join("note.md")).unwrap(),
                false,
            ),
        );
    }

    #[test]
    fn file_context_menu_deletes_the_current_file_without_recreating_it() {
        let root = crate::tests::TestWorkspace::new();
        for name in ["a", "b"] {
            new_document(name, DocumentKind::Markdown)
                .save(root.0.join(format!("{name}.md")))
                .unwrap();
        }
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.load_workspace(root.0.clone());
        session.frame();
        session.frame();
        session.app.document.markdown = "尚未保存".into();
        session.app.changed();
        let entry = session.text_bounds("a");
        session.context.input.pointer = Some((
            ((entry.x0 + entry.x1) / 2.0) as f32,
            ((entry.y0 + entry.y1) / 2.0) as f32,
        ));
        session.context.input.secondary = true;
        session.frame();
        session.frame();
        session.click_label("删除");
        session.frame();
        assert_eq!(
            (
                root.0.join("a.md").exists(),
                session.app.path.as_path(),
                session.app.document.title.as_str(),
                session.app.dirty,
            ),
            (false, Path::new(""), "", false),
        );
    }

    #[test]
    fn folder_colors_are_visible_and_apply_directly_from_the_context_menu() {
        let mut session = Session::new(DocumentKind::Todo);
        let path = PathBuf::from(DEMO_FOLDER);
        let entry = session.text_bounds(DEMO_FOLDER);
        session.context.input.pointer = Some((
            ((entry.x0 + entry.x1) / 2.0) as f32,
            ((entry.y0 + entry.y1) / 2.0) as f32,
        ));
        session.context.input.secondary = true;
        session.frame();
        session.frame();
        let presets: Vec<_> = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .filter(|(_, node)| {
                node.role() == cpui::accesskit::Role::Button
                    && COLORS
                        .iter()
                        .any(|&color| node.label() == Some(color_hex(color).as_str()))
            })
            .map(|(_, node)| node.bounds().unwrap())
            .collect();
        assert_eq!(
            (
                presets.len(),
                presets.last().unwrap().x1 - presets[0].x0 <= 184.0,
            ),
            (COLORS.len(), true),
        );
        let preset = presets[1];
        session.click((
            ((preset.x0 + preset.x1) / 2.0) as f32,
            ((preset.y0 + preset.y1) / 2.0) as f32,
        ));
        assert_eq!(
            (
                find_entry(&session.app.demo_entries, &path)
                    .unwrap()
                    .color
                    .clone(),
                session.app.view.color_folder.is_none(),
            ),
            (Some(color_hex(COLORS[1])), true),
        );
    }

    #[test]
    fn folder_color_presets_can_be_selected_without_opening_the_custom_picker() {
        let mut session = Session::new(DocumentKind::Todo);
        let path = PathBuf::from(DEMO_FOLDER);
        session.app.view.color_folder = Some((path.clone(), COLORS[0]));
        session.frame();
        session.frame();
        session.click((448.0, 410.0));
        let chosen = session
            .app
            .view
            .color_folder
            .as_ref()
            .map(|(_, color)| *color);
        session.click((786.0, 505.0));
        assert_eq!(
            (
                chosen,
                find_entry(&session.app.demo_entries, &path)
                    .unwrap()
                    .color
                    .clone(),
                session.app.view.color_folder.is_none(),
            ),
            (Some(COLORS[1]), Some(color_hex(COLORS[1])), true),
        );
    }

    #[test]
    fn markdown_split_scrolls_preview_with_source() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.app.document.markdown = (1..=100).map(|line| format!("第 {line} 段\n\n")).collect();
        session.app.changed();
        session.frame();
        session.frame();
        let preview_top = |session: &Session| {
            session
                .context
                .accessibility()
                .nodes
                .iter()
                .find(|(_, node)| node.value() == Some("第 1 段"))
                .and_then(|(_, node)| node.bounds())
                .map_or(f64::NEG_INFINITY, |bounds| bounds.y0)
        };
        let before = preview_top(&session);
        session.context.input.pointer = Some((400.0, 400.0));
        session.context.input.scroll = 300.0;
        session.frame();
        session.frame();
        assert!(before.is_finite() && preview_top(&session) < before);
    }

    #[test]
    fn markdown_split_keeps_equal_panes_with_wide_content() {
        let mut session = Session::new(DocumentKind::Markdown);
        for (width, height) in [(1260.0, 820.0), (900.0, 700.0), (1600.0, 900.0)] {
            session.target = Offscreen::new(width, height, 1.0).unwrap();
            for source in [
                "简短正文".to_owned(),
                "长段落需要在预览栏内自动换行。".repeat(100),
                format!("```\n{}\n```", "wide_content".repeat(30)),
                format!(
                    "| {} | 标题 |\n| --- | --- |\n| 内容 | 值 |",
                    "宽表格".repeat(30)
                ),
            ] {
                session.app.document.markdown = source;
                session.app.changed();
                session.frame();
                session.frame();
                let nodes = session.context.accessibility().nodes;
                let editor = nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some("Markdown 源码"))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap();
                let preview = nodes
                    .iter()
                    .find(|(_, node)| node.value() == Some("预览"))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap();
                let header = nodes
                    .iter()
                    .find(|(_, node)| node.value() == Some("MARKDOWN"))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    (editor.width() - preview.width()).abs() < 0.1
                        && (header.x0 - editor.x0).abs() < 0.1
                        && (header.width() - editor.width()).abs() < 0.1
                        && (header.y0 - preview.y0).abs() < 0.1
                        && preview.x0 > editor.x1
                        && editor.y0 > preview.y1
                        && editor.y1 < f64::from(height),
                    "window {width}×{height}: editor {editor:?}, preview {preview:?}"
                );
            }
        }
    }

    #[test]
    fn preview_only_hides_the_editor_without_losing_its_contents() {
        let mut session = Session::new(DocumentKind::Markdown);
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "# 三种模式\n\n正文".into();
        session.frame();
        let source = session.app.document.markdown.clone();
        session.click_label("Markdown 显示模式");
        session.frame();
        session.click_label("仅预览");
        session.frame();
        let preview = session.text_bounds("预览");
        session.click((
            ((preview.x0 + preview.x1) / 2.0) as f32,
            ((preview.y0 + preview.y1) / 2.0) as f32,
        ));
        session.context.input.text = "不应写入的内容".into();
        session.frame();
        let preview_source = session.app.document.markdown.clone();
        let preview_mode = session.app.markdown_mode;
        session.click_label("Markdown 显示模式");
        session.frame();
        session.click_label("仅编辑");
        session.frame();
        session.click_label("Markdown 源码");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "# 切回编辑\n\n最新内容".into();
        session.frame();
        let edit_mode = session.app.markdown_mode;
        session.click_label("Markdown 显示模式");
        session.frame();
        session.click_label("双栏预览");
        session.frame();
        assert_eq!(
            (
                preview_source,
                session.app.document.markdown.as_str(),
                [preview_mode, edit_mode, session.app.markdown_mode],
            ),
            (
                source,
                "# 切回编辑\n\n最新内容",
                [
                    markdown::Mode::Preview,
                    markdown::Mode::Edit,
                    markdown::Mode::Split
                ],
            ),
        );
    }

    #[test]
    fn autosave_settings_accept_a_custom_interval_and_can_be_disabled() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("工作区选项");
        session.frame();
        session.click_label("设置");
        let settings = cpui::Window::named("settings");
        session
            .context
            .set_windows(settings, &[cpui::Window::MAIN, settings]);
        session.frame();
        session.click_label("自动保存间隔");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "2.5".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        let switch = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.role() == cpui::accesskit::Role::Switch)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        session.click((
            ((switch.x0 + switch.x1) / 2.0) as f32,
            ((switch.y0 + switch.y1) / 2.0) as f32,
        ));
        assert_eq!(
            (
                session.app.settings.autosave_enabled,
                session.app.settings.autosave_interval_ms,
            ),
            (false, 2500),
        );
    }

    #[test]
    fn clicking_a_document_title_edits_it_inline() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("修改名称");
        session.frame();
        let tree = session.context.accessibility();
        let input = &tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .unwrap()
            .1;
        assert_eq!(
            (
                input.role(),
                input.value(),
                input
                    .bounds()
                    .map(|bounds| bounds.x0 < 400.0 && bounds.y0 < 100.0),
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.role() == cpui::accesskit::Role::Dialog),
            ),
            (
                cpui::accesskit::Role::TextInput,
                Some(session.app.document.title.as_str()),
                Some(true),
                false,
            ),
        );
    }

    #[test]
    fn double_clicking_a_file_edits_its_name_in_the_sidebar() {
        let mut session = Session::new(DocumentKind::Todo);
        session.double_click_file("两日行程");
        let tree = session.context.accessibility();
        let input = &tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .unwrap()
            .1;
        assert_eq!(
            (
                &session.app.path,
                input.role(),
                input.value(),
                input
                    .bounds()
                    .map(|bounds| bounds.x1 <= 248.0 && bounds.y0 > 100.0),
            ),
            (
                &Path::new(DEMO_FOLDER).join("两日行程.md"),
                cpui::accesskit::Role::TextInput,
                Some("两日行程"),
                Some(true),
            ),
        );
    }

    #[test]
    fn double_clicking_a_file_renames_it_on_disk() {
        let root = crate::tests::TestWorkspace::new();
        let mut session = Session::markdown_workspace(&root.0);
        session.double_click_file("note");
        session.context.input.text = "新名称".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.frame();
        assert_eq!(
            (
                &session.app.path,
                root.0.join("notes/week/note.md").exists(),
                Document::load(root.0.join("notes/week/新名称.md")).unwrap(),
                session.app.view.file_name.is_none(),
                find_entry(
                    &session.app.workspace.as_ref().unwrap().entries,
                    &session.app.path,
                )
                .is_some(),
            ),
            (
                &PathBuf::from("notes/week/新名称.md"),
                false,
                session.app.document.clone(),
                true,
                true,
            ),
        );
    }

    #[test]
    fn leaving_a_file_rename_saves_before_opening_another_file() {
        let mut session = Session::new(DocumentKind::Todo);
        session.double_click_file("出发准备");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "新的周计划".into();
        session.frame();
        let bounds = session.text_bounds("两日行程");
        session.click((
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        ));
        session.frame();
        assert_eq!(
            (
                &session.app.path,
                session
                    .app
                    .demo
                    .contains_key(&Path::new(DEMO_FOLDER).join("新的周计划.md")),
                session
                    .app
                    .demo
                    .contains_key(&Path::new(DEMO_FOLDER).join("出发准备.md")),
                session.app.view.file_name.is_none(),
            ),
            (&Path::new(DEMO_FOLDER).join("两日行程.md"), true, false, true),
        );
    }

    #[test]
    fn escaping_a_file_rename_keeps_the_original_name() {
        let mut session = Session::new(DocumentKind::Todo);
        let path = session.app.path.clone();
        let document = session.app.document.clone();
        session.double_click_file("出发准备");
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "放弃修改".into();
        session.frame();
        session.context.input.keys.push(Key::Escape);
        session.frame();
        session.frame();
        assert_eq!(
            (
                &session.app.path,
                &session.app.document,
                session.app.view.file_name.is_none(),
            ),
            (&path, &document, true),
        );
    }

    #[test]
    fn an_invalid_file_name_can_be_corrected_in_the_sidebar() {
        let mut session = Session::new(DocumentKind::Todo);
        let path = session.app.path.clone();
        session.double_click_file("出发准备");
        session.context.input.text = "无效/名称".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        let unchanged = session.app.path == path && session.app.error.is_some();
        session.click_label("知道了");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "有效名称".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        assert_eq!(
            (
                unchanged,
                &session.app.path,
                session.app.view.file_name.is_none(),
                session.app.error.is_none(),
            ),
            (true, &path.with_file_name("有效名称.md"), true, true),
        );
    }

    #[test]
    fn clicking_a_document_title_renames_the_document() {
        for kind in [
            DocumentKind::Markdown,
            DocumentKind::Todo,
            DocumentKind::Canvas,
            DocumentKind::MindMap,
        ] {
            let mut session = Session::new(kind);
            let old_path = session.app.path.clone();
            let path = old_path.with_file_name("本周计划.md");
            session.click_label("修改名称");
            session.frame();
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.context.input.text = "本周计划".into();
            session.frame();
            session.context.input.keys.push(Key::Enter);
            session.frame();
            assert_eq!(
                (
                    session.app.document.title.as_str(),
                    &session.app.path,
                    session.app.demo.contains_key(&old_path),
                    session.app.demo.get(&path),
                    find_entry(&session.app.demo_entries, &path).is_some(),
                    find_entry(&session.app.demo_entries, &old_path).is_none(),
                ),
                (
                    "本周计划",
                    &path,
                    false,
                    Some(&session.app.document),
                    true,
                    true
                ),
            );
        }
    }

    #[test]
    fn leaving_a_document_title_saves_the_name() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("修改名称");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "失焦保存".into();
        session.frame();
        session.click_label("工作区选项");
        session.frame();
        assert_eq!(
            (
                session.app.document.title.as_str(),
                session.app.view.document_name.is_none(),
            ),
            ("失焦保存", true),
        );
    }

    #[test]
    fn an_invalid_document_title_can_be_corrected_inline() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("修改名称");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "无效/名称".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        session.click_label("知道了");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "有效名称".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        assert_eq!(
            (
                session.app.document.title.as_str(),
                session.app.view.document_name.is_none(),
                session.app.error.is_none(),
            ),
            ("有效名称", true, true),
        );
    }

    #[test]
    fn dismissing_a_document_rename_keeps_the_original_name() {
        let mut session = Session::new(DocumentKind::Todo);
        let path = session.app.path.clone();
        let document = session.app.document.clone();
        session.click_label("修改名称");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "放弃修改".into();
        session.frame();
        session.context.input.keys.push(Key::Escape);
        session.frame();
        session.frame();
        assert_eq!(
            (
                &session.app.path,
                &session.app.document,
                session.app.view.document_name.is_none(),
            ),
            (&path, &document, true),
        );
    }

    #[test]
    fn selecting_dark_mode_updates_the_window_theme() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("工作区选项");
        session.frame();
        session.click_label("深色模式");
        session.frame();
        assert!(session.context.theme().is_dark());
    }

    #[test]
    fn theme_colors_apply_in_both_modes_and_remain_selected() {
        for (index, (color, title)) in ThemeColor::OPTIONS.into_iter().enumerate() {
            for dark in [false, true] {
                let mut session = Session::new(DocumentKind::Todo);
                let width = [1440.0, 1260.0, 1024.0, 880.0][index % 4];
                session.target = Offscreen::new(width, 820.0, 1.0).unwrap();
                session.frame();
                session.frame();
                session.click_label("工作区选项");
                session.frame();
                session.click_label(if dark { "浅色模式" } else { "深色模式" });
                session.frame();
                session.click_label("配色方案");
                session.frame();
                session.click_label(title);
                session.frame();
                session.click_label(if dark { "深色模式" } else { "浅色模式" });
                let mut time = Instant::now();
                for _ in 0..8 {
                    time += Duration::from_millis(80);
                    session.context.input.time = Some(time);
                    session.frame();
                }
                session.click_label("配色方案");
                session.frame();
                let nodes = session.context.accessibility().nodes;
                assert_eq!(
                    (
                        session.app.settings.theme_color,
                        session.context.theme().accent,
                        session.context.theme().is_dark(),
                        session.app.dirty,
                        ThemeColor::OPTIONS.iter().all(|(option, label)| {
                            nodes.iter().any(|(_, node)| {
                                node.label() == Some(*label)
                                    && node.toggled()
                                        == Some(if *option == color {
                                            cpui::accesskit::Toggled::True
                                        } else {
                                            cpui::accesskit::Toggled::False
                                        })
                                    && node.bounds().is_some_and(|bounds| {
                                        bounds.x0 >= 0.0
                                            && bounds.x1 <= f64::from(width)
                                            && bounds.y0 >= 0.0
                                            && bounds.y1 <= 820.0
                                    })
                            })
                        }),
                    ),
                    (color, color.color(dark), dark, false, true),
                );
                if let Ok(directory) = std::env::var("WORKBENCH_PREVIEW_DIR") {
                    fs::create_dir_all(&directory).unwrap();
                    let snapshot = session.target.snapshot();
                    image::save_buffer(
                        Path::new(&directory).join(format!("theme-{color:?}-{dark}-{width}.png")),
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
            }
        }
    }

    #[test]
    fn adding_a_column_uses_its_custom_title() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_label("添加栏目");
        session.frame();
        session.context.input.text = "待验收".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        assert_eq!(session.app.document.columns.last().unwrap().title, "待验收");
    }

    #[test]
    fn column_color_presets_apply_directly_and_close_the_palette() {
        let mut session = Session::new(DocumentKind::Todo);
        let cards = session.app.document.cards.clone();
        session.click_label("待处理栏目颜色");
        session.frame();
        session.click_label("#ffbf00");
        session.frame();
        let palette_open = session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("#ffbf00"));
        assert_eq!(
            (
                session.app.document.columns[0].color.as_deref(),
                session.app.document.columns[1].color.is_none(),
                session.app.dirty,
                &session.app.document.cards,
                palette_open,
            ),
            (Some("#ffbf00"), true, true, &cards, false),
        );
    }

    #[test]
    fn dismissing_column_color_presets_keeps_the_board_unchanged() {
        let mut session = Session::new(DocumentKind::Todo);
        let document = session.app.document.clone();
        session.click_label("待处理栏目颜色");
        session.frame();
        session.context.input.keys.push(Key::Escape);
        session.frame();
        let palette_open = session
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("#ffbf00"));
        assert_eq!(
            (&session.app.document, session.app.dirty, palette_open),
            (&document, false, false),
        );
    }

    #[test]
    fn each_board_lane_has_one_task_creation_button() {
        let session = Session::new(DocumentKind::Todo);
        let nodes = session.context.accessibility().nodes;
        assert_eq!(
            (
                nodes
                    .iter()
                    .filter(|(_, node)| node.label() == Some("添加任务"))
                    .count(),
                nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("添加卡片")),
            ),
            (session.app.document.columns.len(), false),
        );
    }

    #[test]
    fn renaming_a_column_keeps_its_cards() {
        let mut session = Session::new(DocumentKind::Todo);
        let cards = session.app.document.cards.clone();
        session.click_column_title("待处理");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "本周计划".into();
        session.frame();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        assert_eq!(
            (
                session.app.document.columns[0].title.as_str(),
                &session.app.document.cards
            ),
            ("本周计划", &cards),
        );
    }

    #[test]
    fn clicking_a_column_title_edits_it_without_shifting_the_board() {
        for width in [1260.0, 880.0] {
            let mut session = Session::new(DocumentKind::Todo);
            session.target = Offscreen::new(width, 820.0, 1.0).unwrap();
            session.frame();
            session.frame();
            let nodes = session.context.accessibility().nodes;
            let title = nodes
                .iter()
                .find(|(_, node)| node.value() == Some("待处理"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let controls = ["复制栏目内容", "删除栏目", "卡片操作"].map(|label| {
                nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap()
            });
            session.click_column_title("待处理");
            session.frame();
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.context.input.text = "很长的栏目标题".repeat(20);
            session.frame();
            let tree = session.context.accessibility();
            let input = &tree
                .nodes
                .iter()
                .find(|(id, _)| *id == tree.focus)
                .unwrap()
                .1;
            let bounds = input.bounds().unwrap();
            assert!(
                input.role() == cpui::accesskit::Role::TextInput
                    && bounds.x0 == title.x0
                    && bounds.x1 == title.x1
                    && bounds.y0 == controls[0].y0
                    && bounds.y1 == controls[0].y1
                    && ["复制栏目内容", "删除栏目", "卡片操作"]
                        .iter()
                        .zip(controls)
                        .all(|(label, bounds)| {
                            tree.nodes
                                .iter()
                                .find(|(_, node)| node.label() == Some(label))
                                .unwrap()
                                .1
                                .bounds()
                                == Some(bounds)
                        })
                    && tree
                        .nodes
                        .iter()
                        .all(|(_, node)| node.role() != cpui::accesskit::Role::Dialog),
                "input: {bounds:?}, title: {title:?}, controls: {controls:?}",
            );
        }
    }

    #[test]
    fn a_column_title_saves_on_enter_or_losing_focus() {
        for submit in [true, false] {
            let mut session = Session::new(DocumentKind::Todo);
            let cards = session.app.document.cards.clone();
            session.click_column_title("处理中");
            session.frame();
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.context.input.text = "  本周计划  ".into();
            session.frame();
            if submit {
                session.context.input.keys.push(Key::Enter);
                session.frame();
            } else {
                session.click_label("工作区选项");
            }
            session.frame();
            assert_eq!(
                (
                    session.app.document.columns[1].title.as_str(),
                    &session.app.document.cards,
                    session.app.view.column_editor.is_none(),
                    session.app.dirty,
                ),
                ("本周计划", &cards, true, true),
            );
        }
    }

    #[test]
    fn switching_column_titles_saves_the_previous_edit() {
        for (index, from, to, id) in [
            (1, "处理中", "待处理", "todo"),
            (0, "待处理", "处理中", "in_progress"),
        ] {
            let mut session = Session::new(DocumentKind::Todo);
            session.click_column_title(from);
            session.frame();
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.context.input.text = "本周计划".into();
            session.frame();
            session.click_column_title(to);
            session.frame();
            assert_eq!(
                (
                    session.app.document.columns[index].title.as_str(),
                    session
                        .app
                        .view
                        .column_editor
                        .as_ref()
                        .and_then(|editor| editor.id.as_deref()),
                ),
                ("本周计划", Some(id)),
            );
        }
    }

    #[test]
    fn adding_a_column_saves_the_current_title_edit() {
        let mut session = Session::new(DocumentKind::Todo);
        session.click_column_title("待处理");
        session.frame();
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "本周计划".into();
        session.frame();
        session.click_label("添加栏目");
        session.frame();
        assert_eq!(
            (
                session.app.document.columns[0].title.as_str(),
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.role() == cpui::accesskit::Role::Dialog),
            ),
            ("本周计划", true),
        );
    }

    #[test]
    fn cancelling_or_clearing_a_column_title_keeps_the_original() {
        for (text, key) in [("放弃修改", Key::Escape), ("   ", Key::Enter)] {
            let mut session = Session::new(DocumentKind::Todo);
            let document = session.app.document.clone();
            session.click_column_title("待处理");
            session.frame();
            session.context.input.keys.push(Key::SelectAll);
            session.frame();
            session.context.input.text = text.into();
            session.frame();
            session.context.input.keys.push(key);
            session.frame();
            session.frame();
            assert_eq!(
                (
                    &session.app.document,
                    session.app.view.column_editor.is_none(),
                    session.app.dirty,
                ),
                (&document, true, false),
            );
        }
    }

    #[test]
    fn card_editor_keeps_controls_on_the_first_line_without_a_checkbox() {
        let mut session = Session::new(DocumentKind::Todo);
        session.app.document.cards.truncate(1);
        session.app.document.cards[0].text = "第一行".into();
        session.app.view.editing_card = None;
        session.frame();
        session.frame();
        let shown_menu = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("卡片操作"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        session.app.view.editing_card = Some(0);
        session.frame();
        session.frame();
        let editing_menu = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("卡片操作"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert_eq!(
            (editing_menu.y0, editing_menu.y1),
            (shown_menu.y0, shown_menu.y1),
        );
        let long_text = (0..20).map(|_| "补充说明").collect::<Vec<_>>().join("\n");
        let wrapped_text = "补充说明".repeat(500);
        for text in ["", "第一行\n第二行\n第三行", &long_text, &wrapped_text] {
            session.app.document.cards[0].text = text.to_owned();
            session.frame();
            session.frame();
            let nodes = session.context.accessibility().nodes;
            let input = nodes
                .iter()
                .find(|(_, node)| node.role() == cpui::accesskit::Role::MultilineTextInput)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let menu = nodes
                .iter()
                .find(|(_, node)| node.label() == Some("卡片操作"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            assert!(
                menu.y0 == input.y0
                    && (text.chars().count() <= 40 || input.height() > 200.0)
                    && nodes
                        .iter()
                        .all(|(_, node)| node.role() != cpui::accesskit::Role::CheckBox),
                "input: {input:?}, menu: {menu:?}",
            );
        }
    }

    #[test]
    fn double_clicking_a_card_allows_editing_its_text() {
        let mut session = Session::new(DocumentKind::Todo);
        let card = session.text_bounds(&session.app.document.cards[0].text);
        session.double_click((
            ((card.x0 + card.x1) / 2.0) as f32,
            ((card.y0 + card.y1) / 2.0) as f32,
        ));
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "重新安排的任务".into();
        session.frame();
        assert_eq!(session.app.document.cards[0].text, "重新安排的任务");
    }

    #[test]
    fn card_editor_finishes_on_enter_and_inserts_a_line_break_on_shift_enter() {
        for new_card in [false, true] {
            for (shift, preedit, newline) in [
                (false, "", ""),
                (true, "", "\n"),
                (false, "正在选字", ""),
                (true, "正在选字", ""),
            ] {
                let mut session = Session::new(DocumentKind::Todo);
                let index = if new_card {
                    session.click_label("添加任务");
                    session.app.document.cards.len() - 1
                } else {
                    let card = session.text_bounds(&session.app.document.cards[0].text);
                    session.double_click((
                        ((card.x0 + card.x1) / 2.0) as f32,
                        ((card.y0 + card.y1) / 2.0) as f32,
                    ));
                    0
                };
                session.frame();
                session.context.input.keys.push(Key::SelectAll);
                session.frame();
                session.context.input.text = "重新安排的任务".into();
                session.frame();
                session.context.input.shift = shift;
                session.context.input.preedit = preedit.into();
                session.context.input.keys.push(Key::Enter);
                session.frame();
                session.frame();
                assert_eq!(
                    (
                        session.app.document.cards[index].text.clone(),
                        session.app.view.editing_card,
                        session.app.dirty,
                    ),
                    (
                        format!("重新安排的任务{newline}"),
                        (shift || !preedit.is_empty()).then_some(index),
                        true,
                    ),
                );
            }
        }
    }

    #[test]
    fn copying_a_lane_copies_only_its_tasks_as_one_line_each() {
        let mut session = Session::new(DocumentKind::Todo);
        session.app.document.cards = vec![
            Card {
                text: "第一项\n补充说明".into(),
                checked: false,
                column_id: "todo".into(),
            },
            Card {
                text: "正在处理".into(),
                checked: false,
                column_id: "in_progress".into(),
            },
            Card {
                text: "第二项\r\n更多说明\r最后说明".into(),
                checked: false,
                column_id: "todo".into(),
            },
            Card {
                text: "已完成".into(),
                checked: false,
                column_id: "done".into(),
            },
        ];
        session.frame();
        session.frame();
        let document = session.app.document.clone();
        for (index, expected) in [
            "第一项 补充说明\n第二项 更多说明 最后说明",
            "正在处理",
            "已完成",
        ]
        .into_iter()
        .enumerate()
        {
            let copy = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .filter(|(_, node)| node.label() == Some("复制栏目内容"))
                .nth(index)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let output = session.click((
                ((copy.x0 + copy.x1) / 2.0) as f32,
                ((copy.y0 + copy.y1) / 2.0) as f32,
            ));
            assert_eq!(
                (
                    output.clipboard.as_deref(),
                    &session.app.document,
                    session.app.dirty
                ),
                (Some(expected), &document, false),
            );
        }
    }

    #[test]
    fn copying_a_custom_lane_uses_its_column_id() {
        let mut session = Session::new(DocumentKind::Todo);
        session.app.document.columns[0].id = "custom".into();
        session.app.document.columns[0].title = "待验收".into();
        session.app.document.cards.push(Card {
            text: "自定义泳道任务".into(),
            checked: false,
            column_id: "custom".into(),
        });
        session.frame();
        session.frame();
        assert_eq!(
            session.click_label("复制栏目内容").clipboard.as_deref(),
            Some("自定义泳道任务"),
        );
    }

    #[test]
    fn copying_an_empty_lane_leaves_the_clipboard_unchanged() {
        let mut session = Session::new(DocumentKind::Todo);
        session.app.document.cards.clear();
        session.frame();
        session.frame();
        assert_eq!(session.click_label("复制栏目内容").clipboard, None);
    }

    #[test]
    fn dragged_card_preview_stays_near_the_pointer() {
        let mut session = Session::new(DocumentKind::Todo);
        let card = session.text_bounds(&session.app.document.cards[0].text);
        let start = (
            ((card.x0 + card.x1) / 2.0) as f32,
            ((card.y0 + card.y1) / 2.0) as f32,
        );
        session.press(start);
        session.drag((start.0 + 40.0, start.1 + 32.0));
        session.drag((740.0, 291.0));
        let accent = session.context.theme().accent;
        let accent = ((accent.r * 255.0).round() as u32) << 16
            | ((accent.g * 255.0).round() as u32) << 8
            | (accent.b * 255.0).round() as u32;
        let snapshot = session.target.snapshot();
        let (x, y) = snapshot
            .pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| **pixel & 0x00ff_ffff == accent)
            .fold((snapshot.width, snapshot.height), |(left, top), (i, _)| {
                (
                    left.min(i as u32 % snapshot.width),
                    top.min(i as u32 / snapshot.width),
                )
            });
        assert!(x <= 752 && y <= 303, "preview starts at ({x}, {y})");
    }

    #[test]
    fn dragging_a_card_to_another_lane_changes_its_status() {
        let mut session = Session::new(DocumentKind::Todo);
        let source = session.text_bounds(&session.app.document.cards[0].text);
        let controls = session.context.accessibility().nodes;
        let target = controls
            .iter()
            .filter(|(_, node)| node.label() == Some("添加任务"))
            .nth(1)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let start = (
            ((source.x0 + source.x1) / 2.0) as f32,
            ((source.y0 + source.y1) / 2.0) as f32,
        );
        let end = (
            ((target.x0 + target.x1) / 2.0) as f32,
            ((target.y0 + target.y1) / 2.0) as f32,
        );
        session.press(start);
        session.drag((start.0 + 40.0, start.1 + 32.0));
        session.drag(end);
        session.release(end);
        assert_eq!(session.app.document.cards[0].column_id, "in_progress");
    }

    #[test]
    fn dragging_a_column_handle_reorders_lanes_without_moving_cards() {
        let mut session = Session::new(DocumentKind::Todo);
        let cards = session.app.document.cards.clone();
        let nodes = session.context.accessibility().nodes;
        let source = nodes
            .iter()
            .find(|(_, node)| node.value() == Some("待处理"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let target = nodes
            .iter()
            .find(|(_, node)| node.value() == Some("处理中"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let start = (
            (source.x0 - 16.0) as f32,
            ((source.y0 + source.y1) / 2.0) as f32,
        );
        let end = (
            (target.x0 - 16.0) as f32,
            ((target.y0 + target.y1) / 2.0) as f32,
        );
        session.press(start);
        session.drag((start.0 + 40.0, start.1 + 10.0));
        session.drag(end);
        session.release(end);
        assert_eq!(
            (
                session
                    .app
                    .document
                    .columns
                    .iter()
                    .map(|column| column.id.as_str())
                    .collect::<Vec<_>>(),
                &session.app.document.cards,
                session.app.dirty,
            ),
            (vec!["in_progress", "todo", "done"], &cards, true,),
        );
    }

    #[test]
    fn dragging_a_card_to_a_custom_column_updates_its_column() {
        let mut session = Session::new(DocumentKind::Todo);
        session.app.document.remove_column("done");
        let id = session.app.document.add_column();
        session.frame();
        session.frame();
        let source = session.text_bounds(&session.app.document.cards[0].text);
        let controls = session.context.accessibility().nodes;
        let target = controls
            .iter()
            .filter(|(_, node)| node.label() == Some("添加任务"))
            .nth(2)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let start = (
            ((source.x0 + source.x1) / 2.0) as f32,
            ((source.y0 + source.y1) / 2.0) as f32,
        );
        let end = (
            ((target.x0 + target.x1) / 2.0) as f32,
            ((target.y0 + target.y1) / 2.0) as f32,
        );
        session.press(start);
        session.drag((start.0 + 40.0, start.1 + 32.0));
        session.drag(end);
        session.release(end);
        assert_eq!(session.app.document.cards[0].column_id, id);
    }

    #[test]
    fn drawing_a_stroke_records_pointer_movement_in_document_space() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.press((700.0, 450.0));
        session.drag((720.0, 470.0));
        session.drag((750.0, 480.0));
        session.release((750.0, 480.0));
        assert_eq!(
            session.app.document.strokes.first().map(|stroke| {
                let first = stroke.first().unwrap();
                let last = stroke.last().unwrap();
                [last[0] - first[0], last[1] - first[1]]
            }),
            Some([50.0, 30.0])
        );
    }

    #[test]
    fn canvas_navigation_persists_without_saving_the_document() {
        let root = crate::tests::TestWorkspace::new();
        let source = br#"{"nodes":[{"id":"one","type":"text","x":-50,"y":-20,"width":100,"height":40,"text":"Card"}],"edges":[]}"#;
        fs::write(root.0.join("scene.canvas"), source).unwrap();
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.state_path = Some(root.0.join("workspace.json"));
        session.app.load_workspace(root.0.clone());
        session.frame();
        session.frame();
        session.click_label("放大");
        session.click_label("平移");
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let start = (
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        let end = (start.0 + 40.0, start.1 + 20.0);
        session.press(start);
        session.drag(end);
        session.release(end);
        let mut reopened = crate::tests::app();
        reopened.state_path = session.app.state_path.clone();
        reopened.restore_workspace(None);
        let mut context = Context::new(theme(false));
        let mut target = Offscreen::new(1260.0, 820.0, 1.0).unwrap();
        context.frame(&mut target, &mut reopened);
        context.frame(&mut target, &mut reopened);
        assert_eq!(
            (
                (session.app.zoom, session.app.pan),
                (reopened.zoom, reopened.pan),
                session.app.dirty,
                reopened.dirty,
                fs::read(root.0.join("scene.canvas")).unwrap(),
            ),
            (
                (1.2, [40.0, 20.0]),
                (1.2, [40.0, 20.0]),
                false,
                false,
                source.to_vec(),
            ),
        );
    }

    #[test]
    fn canvas_marquee_selects_crossing_strokes_and_dots_without_cards() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.settings.autosave_enabled = false;
        for (start, end) in [
            ((640.0, 450.0), (820.0, 450.0)),
            ((640.0, 420.0), (740.0, 320.0)),
        ] {
            session.press(start);
            session.drag(end);
            session.release(end);
        }
        session.click((740.0, 425.0));
        let strokes = session.app.document.strokes.clone();
        session.click_label("选择");
        session.press((780.0, 490.0));
        session.drag((700.0, 400.0));
        session.release((700.0, 400.0));
        let selected = session.app.view.drawing.selected_strokes.clone();
        session.frame();
        session.click_label("删除选中");
        let remaining = session.app.document.strokes.clone();
        session.context.input.keys.push(Key::Undo);
        session.frame();
        let expected = std::collections::BTreeSet::from([0, 2]);
        assert_eq!(
            (
                &selected,
                remaining,
                &session.app.document.strokes,
                &session.app.view.drawing.selected_strokes,
            ),
            (&expected, vec![strokes[1].clone()], &strokes, &expected),
        );
    }

    #[test]
    fn canvas_marquee_selects_multiple_cards_only_on_release_after_zoom_and_pan() {
        for reverse in [false, true] {
            let mut session = Session::new(DocumentKind::Canvas);
            session.app.document.obsidian_canvas = Some(serde_json::from_str(
                r#"{"nodes":[{"id":"one","type":"text","x":-200,"y":-30,"width":100,"height":60,"text":"第一张"},{"id":"two","type":"text","x":-10,"y":-30,"width":100,"height":60,"text":"第二张"},{"id":"three","type":"text","x":200,"y":-30,"width":100,"height":60,"text":"框外"}]}"#,
            ).unwrap());
            session.app.zoom = 0.5;
            session.app.pan = [60.0, -30.0];
            session.app.selected_node = Some("three".into());
            session.app.selected_nodes.insert("three".into());
            session.frame();
            session.frame();
            let document = session.app.document.clone();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("画板区域"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let origin = (
                (bounds.x0 + bounds.x1) as f32 / 2.0 + 60.0,
                (bounds.y0 + bounds.y1) as f32 / 2.0 - 30.0,
            );
            let (start, end) = if reverse {
                (
                    (origin.0 + 60.0, origin.1 + 30.0),
                    (origin.0 - 110.0, origin.1 - 30.0),
                )
            } else {
                (
                    (origin.0 - 110.0, origin.1 - 30.0),
                    (origin.0 + 60.0, origin.1 + 30.0),
                )
            };
            let gap_pixels = |session: &Session| {
                let snapshot = session.target.snapshot();
                ((origin.1 as usize - 3)..(origin.1 as usize + 3))
                    .flat_map(|y| {
                        let start = y * snapshot.width as usize + origin.0 as usize - 28;
                        snapshot.pixels[start..start + 6].iter().copied()
                    })
                    .collect::<Vec<_>>()
            };
            let empty_gap = gap_pixels(&session);
            session.press(start);
            session.drag(end);
            let preview_gap = gap_pixels(&session);
            let selected_before_release = session.app.selected_nodes.contains("one")
                || session.app.selected_nodes.contains("two");
            session.release(end);
            session.frame();
            assert_eq!(
                (
                    selected_before_release,
                    empty_gap != preview_gap && empty_gap == gap_pixels(&session),
                    session
                        .app
                        .selected_nodes
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    session.app.pan,
                    &session.app.document,
                    session
                        .context
                        .accessibility()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("卡片文字")),
                ),
                (
                    false,
                    true,
                    vec!["one", "two"],
                    [60.0, -30.0],
                    &document,
                    false
                ),
                "reverse={reverse}",
            );
        }
    }

    #[test]
    fn canvas_marquee_can_be_cancelled_before_releasing_the_mouse() {
        for escape in [false, true] {
            let mut session = Session::new(DocumentKind::Canvas);
            session.app.document.obsidian_canvas = Some(serde_json::from_str(
                r#"{"nodes":[{"id":"one","type":"text","x":-50,"y":-20,"width":100,"height":40,"text":"卡片"}]}"#,
            ).unwrap());
            session.frame();
            session.frame();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("画板区域"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let origin = (
                (bounds.x0 + bounds.x1) as f32 / 2.0,
                (bounds.y0 + bounds.y1) as f32 / 2.0,
            );
            let end = (origin.0 + 80.0, origin.1 + 40.0);
            session.press((origin.0 - 80.0, origin.1 - 40.0));
            session.drag(end);
            if escape {
                session.context.input.keys.push(Key::Escape);
            } else {
                session.context.input.cancel = true;
            }
            session.frame();
            session.release(end);
            assert_eq!(
                (
                    session.app.selected_nodes.len(),
                    session.app.pan,
                    session.app.dirty
                ),
                (0, [0.0, 0.0], false),
                "escape={escape}",
            );
        }
    }

    #[test]
    fn canvas_space_drag_pans_over_empty_space_and_selected_cards() {
        for offset in [(140.0, 80.0), (0.0, 0.0), (25.0, 10.0)] {
            let mut session = Session::new(DocumentKind::Canvas);
            session.app.document.obsidian_canvas = Some(serde_json::from_str(
                r#"{"nodes":[{"id":"one","type":"text","x":-50,"y":-20,"width":100,"height":40,"text":"卡片"}]}"#,
            ).unwrap());
            session.app.zoom = 0.5;
            session.app.pan = [60.0, -30.0];
            session.app.selected_node = Some("one".into());
            session.app.selected_nodes.insert("one".into());
            session.frame();
            session.frame();
            let document = session.app.document.clone();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("画板区域"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let start = (
                (bounds.x0 + bounds.x1) as f32 / 2.0 + 60.0 + offset.0,
                (bounds.y0 + bounds.y1) as f32 / 2.0 - 30.0 + offset.1,
            );
            let end = (start.0 + 40.0, start.1 + 20.0);
            session.context.input.keys.push(Key::Space);
            session.press(start);
            session.drag(end);
            session.release(end);
            assert_eq!(
                (
                    session.app.pan,
                    &session.app.document,
                    session
                        .app
                        .selected_nodes
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    session.app.dirty,
                    session
                        .context
                        .accessibility()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("卡片文字")),
                ),
                ([100.0, -10.0], &document, vec!["one"], false, false),
                "offset={offset:?}",
            );
        }
    }

    #[test]
    fn canvas_marquee_selection_moves_and_deletes_groups_without_moving_children_twice() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.settings.autosave_enabled = false;
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"group","type":"group","x":-220,"y":-100,"width":180,"height":200,"label":"分组"},{"id":"one","type":"text","x":-200,"y":-20,"width":100,"height":40,"text":"组内"},{"id":"two","type":"text","x":20,"y":-20,"width":100,"height":40,"text":"组外"},{"id":"three","type":"text","x":220,"y":-20,"width":100,"height":40,"text":"保留"}],"edges":[{"id":"deleted","fromNode":"one","toNode":"two"},{"id":"crossing","fromNode":"two","toNode":"three"},{"id":"kept","fromNode":"three","toNode":"three"}]}"#,
        ).unwrap());
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let origin = (
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        let end = (origin.0 + 140.0, origin.1 + 110.0);
        session.press((origin.0 - 230.0, origin.1 - 140.0));
        session.drag(end);
        session.release(end);
        let moved = (origin.0 + 90.0, origin.1 + 25.0);
        session.press((origin.0 + 70.0, origin.1));
        session.drag(moved);
        session.release(moved);
        let positions = session
            .app
            .document
            .obsidian_canvas
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .map(|node| (node.id.clone(), node.x, node.y))
            .collect::<Vec<_>>();
        session.click_label("删除选中");
        let canvas = session.app.document.obsidian_canvas.as_ref().unwrap();
        assert_eq!(
            (
                positions,
                canvas
                    .nodes
                    .iter()
                    .map(|node| node.id.as_str())
                    .collect::<Vec<_>>(),
                canvas
                    .edges
                    .iter()
                    .map(|edge| edge.id.as_str())
                    .collect::<Vec<_>>(),
                session.app.selected_nodes.len(),
                session.app.selected_node.as_deref(),
            ),
            (
                vec![
                    ("group".into(), -200.0, -75.0),
                    ("one".into(), -180.0, 5.0),
                    ("two".into(), 40.0, 5.0),
                    ("three".into(), 220.0, -20.0)
                ],
                vec!["three"],
                vec!["kept"],
                0,
                None,
            ),
        );
    }

    #[test]
    fn canvas_empty_click_clears_a_marquee_selection() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"one","type":"text","x":-50,"y":-20,"width":100,"height":40,"text":"卡片"}]}"#,
        ).unwrap());
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let origin = (
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        let end = (origin.0 + 80.0, origin.1 + 40.0);
        session.press((origin.0 - 80.0, origin.1 - 40.0));
        session.drag(end);
        session.release(end);
        let selected_before_click = session.app.selected_nodes.len();
        session.click((origin.0 + 150.0, origin.1 + 100.0));
        assert_eq!(
            (
                selected_before_click,
                session.app.selected_nodes.len(),
                session.app.selected_node.as_deref(),
                session.app.pan
            ),
            (1, 0, None, [0.0, 0.0]),
        );
    }

    #[test]
    fn canvas_context_menu_deletes_the_clicked_card_and_its_connections() {
        for editing in [false, true] {
            let mut session = Session::new(DocumentKind::Canvas);
            session.app.settings.autosave_enabled = false;
            session.app.document.obsidian_canvas = Some(serde_json::from_str(
                r#"{"nodes":[{"id":"one","type":"text","x":-200,"y":-30,"width":160,"height":60,"text":"保留"},{"id":"two","type":"text","x":40,"y":-30,"width":160,"height":60,"text":"删除"},{"id":"three","type":"text","x":280,"y":-30,"width":160,"height":60,"text":"保留"}],"edges":[{"id":"incoming","fromNode":"one","toNode":"two"},{"id":"outgoing","fromNode":"two","toNode":"three"},{"id":"kept","fromNode":"one","toNode":"three"}]}"#,
            ).unwrap());
            session.app.zoom = 0.5;
            session.app.pan = [60.0, -30.0];
            session.app.selected_node = Some("one".into());
            session.frame();
            session.frame();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("画板区域"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let point = (
                (bounds.x0 + bounds.x1) as f32 / 2.0 + 120.0,
                (bounds.y0 + bounds.y1) as f32 / 2.0 - 30.0,
            );
            if editing {
                session.double_click(point);
                session.frame();
            }
            session.context.input.pointer = Some(point);
            session.context.input.secondary = true;
            session.frame();
            session.frame();
            session.click_label("删除");
            session.frame();
            let canvas = session.app.document.obsidian_canvas.as_ref().unwrap();
            assert_eq!(
                (
                    canvas
                        .nodes
                        .iter()
                        .map(|node| node.id.as_str())
                        .collect::<Vec<_>>(),
                    canvas
                        .edges
                        .iter()
                        .map(|edge| edge.id.as_str())
                        .collect::<Vec<_>>(),
                    session.app.selected_node.as_deref(),
                    session
                        .context
                        .accessibility()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("卡片文字")),
                    session.app.dirty,
                ),
                (vec!["one", "three"], vec!["kept"], None, false, true),
                "editing={editing}",
            );
        }
    }

    #[test]
    fn canvas_context_menu_has_no_delete_action_for_empty_space() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"one","type":"text","x":-80,"y":-30,"width":160,"height":60,"text":"保留"}]}"#,
        ).unwrap());
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let point = (
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        let document = session.app.document.clone();
        session.context.input.pointer = Some(point);
        session.context.input.secondary = true;
        session.frame();
        session.frame();
        session.context.input.keys.push(Key::Escape);
        session.frame();
        session.context.input.pointer = Some((point.0 + 200.0, point.1 + 120.0));
        session.context.input.secondary = true;
        session.frame();
        session.frame();
        assert_eq!(
            (
                &session.app.document,
                session.app.dirty,
                session
                    .context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("删除") && node.bounds().is_some()),
            ),
            (&document, false, false),
        );
    }

    #[test]
    fn canvas_connect_tool_links_cards_after_zoom_and_pan_without_moving_them() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.settings.autosave_enabled = false;
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"one","type":"text","x":-200,"y":-30,"width":160,"height":60,"text":"起点"},{"id":"two","type":"text","x":40,"y":-30,"width":160,"height":60,"text":"终点"}]}"#,
        ).unwrap());
        session.app.zoom = 0.5;
        session.app.pan = [60.0, -30.0];
        session.frame();
        session.frame();
        let nodes = session
            .app
            .document
            .obsidian_canvas
            .as_ref()
            .unwrap()
            .nodes
            .clone();
        session.click_label("连接");
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let origin = (
            (bounds.x0 + bounds.x1) as f32 / 2.0 + 60.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0 - 30.0,
        );
        let gap_pixels = |session: &Session| {
            let snapshot = session.target.snapshot();
            ((origin.1 as usize - 4)..(origin.1 as usize + 4))
                .flat_map(|y| {
                    let start = y * snapshot.width as usize + origin.0 as usize - 8;
                    snapshot.pixels[start..start + 16].iter().copied()
                })
                .collect::<Vec<_>>()
        };
        let empty_gap = gap_pixels(&session);
        session.press((origin.0 - 21.0, origin.1));
        session.drag((origin.0 + 21.0, origin.1));
        let preview_gap = gap_pixels(&session);
        session.release((origin.0 + 21.0, origin.1));
        let connected_gap = gap_pixels(&session);
        let canvas = session.app.document.obsidian_canvas.as_ref().unwrap();
        assert_eq!(
            (
                &canvas.nodes,
                canvas
                    .edges
                    .iter()
                    .map(|edge| (
                        edge.from_node.as_str(),
                        edge.from_side.as_deref(),
                        edge.to_node.as_str(),
                        edge.to_side.as_deref(),
                    ))
                    .collect::<Vec<_>>(),
                session.app.dirty,
                empty_gap != preview_gap
                    && empty_gap != connected_gap
                    && preview_gap != connected_gap
            ),
            (
                &nodes,
                vec![("one", Some("right"), "two", Some("left"))],
                true,
                true
            )
        );
    }

    #[test]
    fn canvas_connect_tool_cancels_invalid_connections_and_allows_selecting_again() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.settings.autosave_enabled = false;
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"one","type":"text","x":-200,"y":-30,"width":160,"height":60,"text":"起点"},{"id":"two","type":"text","x":40,"y":-30,"width":160,"height":60,"text":"终点"}]}"#,
        ).unwrap());
        session.frame();
        session.frame();
        session.click_label("连接");
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let origin = (
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        let start = (origin.0 - 42.0, origin.1);
        for end in [
            (origin.0, origin.1),
            (origin.0 - 180.0, origin.1),
            (bounds.x1 as f32 + 1.0, origin.1),
        ] {
            session.press(start);
            session.drag(end);
            session.release(end);
        }
        session.press(start);
        session.drag((origin.0 + 42.0, origin.1));
        session.context.input.keys.push(Key::Escape);
        session.frame();
        session.release((origin.0 + 42.0, origin.1));
        session.press(start);
        session.drag((origin.0 + 42.0, origin.1));
        session.context.input.cancel = true;
        session.release((origin.0 + 42.0, origin.1));
        let unchanged = !session.app.dirty;
        session.click_label("选择");
        session.press(start);
        session.drag((start.0 + 30.0, start.1 + 20.0));
        session.release((start.0 + 30.0, start.1 + 20.0));
        let canvas = session.app.document.obsidian_canvas.as_ref().unwrap();
        assert_eq!(
            (
                canvas.edges.len(),
                unchanged,
                canvas.nodes[0].x,
                canvas.nodes[0].y,
                session.app.pan
            ),
            (0, true, -170.0, -10.0, [0.0, 0.0])
        );
    }

    #[test]
    fn dragging_a_mindmap_node_updates_only_its_position() {
        let mut session = Session::new(DocumentKind::MindMap);
        let canvas = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("导图画布"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let center = (
            ((canvas.x0 + canvas.x1) / 2.0) as f32,
            ((canvas.y0 + canvas.y1) / 2.0) as f32,
        );
        let moved = (center.0 + 60.0, center.1 + 40.0);
        session.press(center);
        session.drag(moved);
        session.release(moved);
        assert_eq!(session.app.document.mind_nodes[0].pos, [60.0, 40.0]);
    }

    #[test]
    fn canvas_toolbar_drops_compact_cards_at_the_pointer_after_zoom_and_pan() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(Default::default());
        session.app.zoom = 0.5;
        session.app.pan = [60.0, -30.0];
        session.frame();
        session.frame();
        let controls = session.context.accessibility().nodes;
        let toolbar = controls
            .iter()
            .find(|(_, node)| node.label() == Some("卡片"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let canvas = controls
            .iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let point = (
            (canvas.x0 + canvas.x1) as f32 / 2.0 + 120.0,
            (canvas.y0 + canvas.y1) as f32 / 2.0 + 50.0,
        );
        session.press((
            (toolbar.x0 + toolbar.x1) as f32 / 2.0,
            (toolbar.y0 + toolbar.y1) as f32 / 2.0,
        ));
        session.drag(point);
        session.release(point);
        session.context.input.text = "拖入的卡片".into();
        session.frame();
        let canvas = session.app.document.obsidian_canvas.as_ref().unwrap();
        assert_eq!(
            canvas
                .nodes
                .iter()
                .map(|node| (
                    node.node_type.as_str(),
                    node.x,
                    node.y,
                    node.width,
                    node.height,
                    node.text.as_deref()
                ))
                .collect::<Vec<_>>(),
            vec![("text", 64.0, 146.0, 112.0, 28.0, Some("拖入的卡片"))]
        );
    }

    #[test]
    fn selected_canvas_cards_can_be_resized_from_the_corner() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(Default::default());
        session.frame();
        session.frame();
        session.click_label("卡片");
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let corner = (
            (bounds.x0 + bounds.x1) as f32 / 2.0 + 55.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0 + 13.0,
        );
        session.press(corner);
        session.drag((corner.0 - 50.0, corner.1 - 30.0));
        session.release((corner.0 - 50.0, corner.1 - 30.0));
        let node = &session.app.document.obsidian_canvas.as_ref().unwrap().nodes[0];
        assert_eq!(
            (node.x, node.y, node.width, node.height),
            (-56.0, -14.0, 100.0, 28.0)
        );
    }

    #[test]
    fn compact_cards_button_resizes_existing_text_cards() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"card","type":"text","x":50,"y":70,"width":400,"height":300,"text":"一段简短的说明"}]}"#,
        ).unwrap());
        session.frame();
        session.frame();
        session.click_label("紧凑卡片");
        let node = &session.app.document.obsidian_canvas.as_ref().unwrap().nodes[0];
        assert_eq!(
            (node.x, node.y, node.width, node.height),
            (50.0, 70.0, 112.0, 28.0)
        );
    }

    #[test]
    fn selecting_a_canvas_card_keeps_the_top_clear() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"card","type":"text","x":-56,"y":-40,"width":112,"height":80,"text":"管理后台"}]}"#,
        ).unwrap());
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let center = (
            ((bounds.x0 + bounds.x1) / 2.0) as u32,
            ((bounds.y0 + bounds.y1) / 2.0) as u32,
        );
        let before = session.target.snapshot().pixels.to_vec();
        session.click((center.0 as f32, center.1 as f32));
        session.frame();
        session.frame();
        let after = session.target.snapshot();
        assert!((center.1 - 37..center.1 - 30).all(|y| {
            (center.0 - 20..center.0 + 20).all(|x| {
                before[(y * after.width + x) as usize]
                    == after.pixels[(y * after.width + x) as usize]
            })
        }));
    }

    #[test]
    fn canvas_card_text_stays_vertically_centred() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"card","type":"text","x":-56,"y":-40,"width":112,"height":80,"text":"管理后台"}]}"#,
        ).unwrap());
        for (text, expected_shift) in [
            ("管理后台", 20),
            ("管理后台\n固定提成", 20),
            ("管理后台固定提成团单名称", 20),
            ("一\n二\n三\n四\n五\n六", 5),
        ] {
            session.app.document.obsidian_canvas.as_mut().unwrap().nodes[0].text =
                Some(text.into());
            session.frame();
            session.frame();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("画板区域"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let left = ((bounds.x0 + bounds.x1) / 2.0) as u32 - 48;
            let top = ((bounds.y0 + bounds.y1) / 2.0) as u32 - 40;
            let mut ink = Vec::new();
            for height in [80.0, 120.0] {
                session.app.document.obsidian_canvas.as_mut().unwrap().nodes[0].height = height;
                session.frame();
                session.frame();
                let snapshot = session.target.snapshot();
                let rows: Vec<_> = (top + 8..top + height as u32 - 8)
                    .filter(|y| {
                        (left..left + 96).any(|x| {
                            let pixel = snapshot.pixels[(y * snapshot.width + x) as usize];
                            ((pixel >> 16) & 255) < 100
                                && ((pixel >> 8) & 255) < 100
                                && (pixel & 255) < 100
                        })
                    })
                    .collect();
                ink.push(*rows.first().expect("card text must be visible"));
            }
            assert_eq!(ink[1] - ink[0], expected_shift, "{text}");
            session.app.document.obsidian_canvas.as_mut().unwrap().nodes[0].height = 80.0;
        }
    }

    #[test]
    fn canvas_card_editor_centres_single_line_after_zooming() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(
            r#"{"nodes":[{"id":"card","type":"text","x":-56,"y":-14,"width":112,"height":28,"text":"管理后台"}]}"#,
        ).unwrap());
        for zoom in [0.5, 1.0, 2.0] {
            session.app.zoom = zoom;
            session.frame();
            session.frame();
            let bounds = session
                .context
                .accessibility()
                .nodes
                .into_iter()
                .find(|(_, node)| node.label() == Some("画板区域"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let center = (
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            );
            session.double_click(center);
            session.frame();
            session.frame();
            let snapshot = session.target.snapshot();
            let rows: Vec<_> = ((center.1 - 12.0 * zoom).ceil() as u32
                ..(center.1 + 12.0 * zoom).floor() as u32)
                .filter(|y| {
                    ((center.0 - 48.0 * zoom).ceil() as u32
                        ..(center.0 + 48.0 * zoom).floor() as u32)
                        .any(|x| {
                            let pixel = snapshot.pixels[(y * snapshot.width + x) as usize];
                            ((pixel >> 16) & 255) < 180
                                && ((pixel >> 8) & 255) < 180
                                && (pixel & 255) < 180
                        })
                })
                .collect();
            assert!(
                ((rows.first().unwrap() + rows.last().unwrap()) as f32 / 2.0 - center.1).abs()
                    <= 2.0 * zoom,
                "zoom {zoom}: {rows:?}",
            );
        }
    }

    #[test]
    fn obsidian_canvas_nodes_can_be_dragged_and_edited_without_losing_edges() {
        let mut session = Session::new(DocumentKind::Canvas);
        session.app.document.obsidian_canvas = Some(serde_json::from_str(r#"{"nodes":[{"id":"group","type":"group","x":-250,"y":-150,"width":500,"height":300,"label":"迁移分组"},{"id":"one","type":"text","x":-200,"y":-30,"width":160,"height":60,"text":"旧数据"},{"id":"two","type":"text","x":40,"y":-30,"width":160,"height":60,"text":"新数据"}],"edges":[{"id":"edge","fromNode":"one","fromSide":"right","toNode":"two","toSide":"left"}]}"#).unwrap());
        session.frame();
        session.frame();
        let bounds = session
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("画板区域"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let start = (
            (bounds.x0 + bounds.x1) as f32 / 2.0 - 120.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        let end = (start.0 + 30.0, start.1 + 20.0);
        session.press(start);
        session.drag(end);
        session.release(end);
        session.double_click(end);
        session.context.input.keys.push(Key::SelectAll);
        session.frame();
        session.context.input.text = "编辑后的内容".into();
        session.frame();
        let canvas = session.app.document.obsidian_canvas.as_ref().unwrap();
        assert_eq!(
            (
                session.app.selected_node.as_deref(),
                canvas.nodes[1].x,
                canvas.nodes[1].y,
                canvas.nodes[1].text.as_deref(),
                canvas.edges.len()
            ),
            (Some("one"), -170.0, -10.0, Some("编辑后的内容"), 1)
        );
        if let Ok(directory) = std::env::var("WORKBENCH_PREVIEW_DIR") {
            fs::create_dir_all(&directory).unwrap();
            let snapshot = session.target.snapshot();
            image::save_buffer(
                Path::new(&directory).join("obsidian-canvas.png"),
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
    }

    #[test]
    fn card_editor_grows_without_internal_scrolling_or_idle_movement() {
        #[derive(Default)]
        struct Editor {
            text: String,
            bounds: Rect,
            metrics: Option<cpui::ScrollMetrics>,
            caret: Option<cpui::TextSelection>,
            lane_metrics: Option<cpui::ScrollMetrics>,
        }

        impl cpui::App for Editor {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(16).children(|ui| {
                    let (_, lane) = ui.scroll().fill().children_with_response(|ui| {
                        let edit = card_text_editor(ui, &mut self.text);
                        self.bounds = edit.rect();
                        self.metrics = ui.scroll_metrics(&edit);
                        self.caret = ui.text_selection(&edit);
                    });
                    self.lane_metrics = ui.scroll_metrics(&lane);
                });
            }
        }

        for width in [1440.0, 1024.0, 768.0, 390.0] {
            for scale in [1.0, 2.0] {
                let mut context = Context::new(cpui::Theme {
                    motion: 0.0,
                    ..theme(false)
                });
                let mut target = Offscreen::new(width, 320.0, scale).unwrap();
                let mut editor = Editor {
                    text: "第一行".into(),
                    ..Editor::default()
                };
                let mut check_frame = |context: &mut Context, editor: &mut Editor| {
                    context.frame(&mut target, editor);
                    if let Some(metrics) = editor.metrics {
                        assert_eq!(
                            (metrics.offset, metrics.max_offset()),
                            (0.0, 0.0),
                            "width {width}, scale {scale}, text {:?}: {metrics:?}",
                            editor.text,
                        );
                    }
                };
                check_frame(&mut context, &mut editor);
                check_frame(&mut context, &mut editor);
                for text in ["继续输入", "并在同一行继续输入"] {
                    context.input.text = text.into();
                    check_frame(&mut context, &mut editor);
                }
                for key in [Key::Enter, Key::Backspace, Key::Enter] {
                    context.input.keys.push(key);
                    check_frame(&mut context, &mut editor);
                }
                context.input.text = "补充说明，包含中文和 English wrapping words。\n".repeat(40);
                check_frame(&mut context, &mut editor);
                context.input.preedit = "正在输入的中文".repeat(8);
                check_frame(&mut context, &mut editor);
                context.input.preedit.clear();
                context.input.text = "完成输入".into();
                check_frame(&mut context, &mut editor);
                check_frame(&mut context, &mut editor);
                check_frame(&mut context, &mut editor);
                let settled = (editor.bounds, editor.lane_metrics.unwrap().offset);
                for _ in 0..6 {
                    check_frame(&mut context, &mut editor);
                    assert_eq!(
                        (editor.bounds, editor.lane_metrics.unwrap().offset),
                        settled,
                        "idle movement at width {width}, scale {scale}",
                    );
                }
                let caret = editor.caret.unwrap().caret_rect;
                let lane = Rect::new(16.0, 16.0, width - 32.0, 288.0);
                assert!(
                    editor.lane_metrics.unwrap().offset > 0.0
                        && caret.y >= lane.y
                        && caret.bottom() <= lane.bottom(),
                    "width {width}, scale {scale}: caret {caret:?}, lane {lane:?}",
                );
                for key in [Key::Up, Key::PageUp, Key::Home, Key::Down, Key::End] {
                    context.input.keys.push(key);
                    check_frame(&mut context, &mut editor);
                    check_frame(&mut context, &mut editor);
                    let caret = editor.caret.unwrap().caret_rect;
                    assert!(
                        caret.y >= lane.y && caret.bottom() <= lane.bottom(),
                        "{key:?} at width {width}, scale {scale}: {caret:?}",
                    );
                }
                context.input.keys.push(Key::SelectAll);
                check_frame(&mut context, &mut editor);
                context.input.text = "短任务".into();
                check_frame(&mut context, &mut editor);
                check_frame(&mut context, &mut editor);
                assert_eq!(
                    (
                        editor.text.as_str(),
                        editor.lane_metrics.unwrap().max_offset(),
                        context
                            .accessibility()
                            .nodes
                            .iter()
                            .filter(|(_, node)| node.value() == Some("短任务"))
                            .count(),
                    ),
                    ("短任务", 0.0, 1),
                );
            }
        }
    }
}
