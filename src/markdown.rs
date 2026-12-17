use crate::{pasted_image, App, ImageSource};
use cpui::{Align, Color, IconName, Ui};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
};

mod export;
mod highlight;
mod images;
mod visual;

pub(crate) use export::export_png;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    #[default]
    Split,
    Preview,
    Edit,
    Visual,
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct ReadingPosition {
    scroll: f32,
    source_selection: Option<(usize, usize)>,
    visual_selection: Option<(usize, usize, usize)>,
    collapsed: BTreeSet<(String, usize)>,
}

#[derive(Default)]
pub(crate) struct Preview {
    revision: Option<(u64, bool)>,
    parts: Vec<Part>,
    blanks: Vec<usize>,
    collapsed: BTreeSet<(String, usize)>,
    path: PathBuf,
    editor: visual::Editor,
    history_action: Option<bool>,
    pub(crate) history_before: Option<HistorySelection>,
    edited_source: Option<String>,
    empty: Option<usize>,
    table_rows: Option<f64>,
    table_columns: Option<f64>,
    images: images::Cache,
    scroll_metrics: Option<[cpui::ScrollMetrics; 2]>,
    reading_scroll: f32,
    pending_scroll: Option<f32>,
    source_selection: Option<(usize, usize)>,
    pending_source_selection: Option<(usize, usize)>,
    exporting: bool,
    image_target: Option<(u64, ImageTarget)>,
    paste_image: Option<ImageSource>,
    image_copy: bool,
}

#[derive(Clone)]
pub(crate) struct HistorySelection {
    active: Option<usize>,
    selection: Range<usize>,
    empty: Option<usize>,
}

#[derive(Clone, Default)]
struct Block {
    spans: Vec<Span>,
    heading: u8,
    section: Option<(String, usize)>,
    align: Option<Align>,
    indent: usize,
    quote: bool,
    code: bool,
    task: Option<(usize, bool)>,
    prefix: String,
    range: Option<Range<usize>>,
    table_cell: bool,
    append: bool,
    heading_range: Option<Range<usize>>,
}

#[derive(Clone, Default)]
struct Span {
    text: String,
    strong: bool,
    italic: bool,
    strike: bool,
    code: bool,
    syntax: Option<Color>,
    link: Option<String>,
    image: bool,
}

enum Part {
    Text(Block),
    Table(Vec<Vec<Block>>),
    Rule(Range<usize>),
}

#[derive(Clone, Copy)]
enum Format {
    Heading(u8),
    Inline(&'static str, &'static str, &'static str),
    List(&'static str),
    Quote,
    Align(&'static str),
    Table(usize, usize),
    InsertImage,
}

enum ImageTarget {
    Source(Range<usize>),
    Visual {
        id: usize,
        block: Block,
        range: Range<usize>,
    },
}

struct Edit {
    range: Range<usize>,
    text: String,
    selection: Range<usize>,
}

fn toolbar(ui: &mut Ui<'_>, preview: &mut Preview) -> Option<Format> {
    let mut action = None;
    crate::ui::toolbar_group(ui, |ui| {
        let heading = ui
            .button("标题")
            .icon(IconName::Heading1)
            .icon_end(IconName::ChevronDown)
            .icon_only()
            .tooltip("标题级别")
            .ghost()
            .response();
        ui.dropdown_menu(&heading).children(|ui| {
            for (level, label) in [
                (0, "正文"),
                (1, "一级标题"),
                (2, "二级标题"),
                (3, "三级标题"),
                (4, "四级标题"),
                (5, "五级标题"),
                (6, "六级标题"),
            ] {
                if ui.menu_item(label).clicked() {
                    action = Some(Format::Heading(level));
                }
            }
        });
        let table = ui
            .button("表格")
            .icon(IconName::Table)
            .icon_only()
            .ghost()
            .tooltip("插入表格")
            .response();
        ui.popover(&table).w(240).children(|ui| {
            let rows = preview.table_rows.get_or_insert(3.0);
            let columns = preview.table_columns.get_or_insert(3.0);
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("行数").text_sm().w(32);
                ui.number_input(rows, 1.0..=20.0)
                    .step(1.0)
                    .decimals(0)
                    .w_fill();
            });
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("列数").text_sm().w(32);
                ui.number_input(columns, 1.0..=12.0)
                    .step(1.0)
                    .decimals(0)
                    .w_fill();
            });
            if ui.button("插入表格").small().clicked() {
                action = Some(Format::Table(*rows as usize, *columns as usize));
            }
        });
    });
    for group in [
        &[
            ("加粗", IconName::Bold, Format::Inline("**", "**", "文字")),
            ("斜体", IconName::Italic, Format::Inline("*", "*", "文字")),
            (
                "删除线",
                IconName::Strikethrough,
                Format::Inline("~~", "~~", "文字"),
            ),
            ("行内代码", IconName::Code, Format::Inline("`", "`", "代码")),
        ][..],
        &[
            (
                "链接",
                IconName::Link,
                Format::Inline("[", "](https://)", "链接文字"),
            ),
            ("图片", IconName::Image, Format::InsertImage),
        ][..],
        &[
            ("无序列表", IconName::List, Format::List("- ")),
            ("编号列表", IconName::ListOrdered, Format::List("1. ")),
            ("任务列表", IconName::SquareCheck, Format::List("- [ ] ")),
            ("引用", IconName::Quote, Format::Quote),
        ][..],
        &[
            ("左对齐", IconName::AlignLeft, Format::Align("left")),
            ("居中对齐", IconName::AlignCenter, Format::Align("center")),
            ("右对齐", IconName::AlignRight, Format::Align("right")),
        ][..],
    ] {
        crate::ui::toolbar_group(ui, |ui| {
            for &(label, icon, format) in group {
                let response = ui
                    .button(label)
                    .icon(icon)
                    .tooltip(label)
                    .ghost()
                    .icon_only()
                    .response();
                if matches!(format, Format::InsertImage) {
                    if response.clicked() {
                        preview.image_copy = true;
                    }
                    ui.popover(&response).w(220).children(|ui| {
                        ui.checkbox(&mut preview.image_copy, "复制图片到 images");
                        ui.row().w_fill().gap(8).children(|ui| {
                            if ui.button("选择图片").small().clicked() {
                                action = Some(Format::InsertImage);
                                ui.close_popover();
                                ui.show_file_dialog(
                                    "markdown-image",
                                    cpui::FileDialog::open_file()
                                        .title("选择图片")
                                        .filter("图片", &["png", "jpg", "jpeg", "gif", "webp"]),
                                );
                            }
                            if ui.button("图片链接").small().ghost().clicked() {
                                action = Some(Format::Inline("![", "](https://)", "图片"));
                                ui.close_popover();
                            }
                        });
                    });
                } else if response.clicked() {
                    action = Some(format);
                }
            }
        });
    }
    action
}

fn format_edit(source: &str, selection: Range<usize>, format: Format) -> Edit {
    if let Format::Inline(before, after, placeholder) = format {
        let selected = &source[selection.clone()];
        if selection.start >= before.len()
            && source[..selection.start].ends_with(before)
            && source[selection.end..].starts_with(after)
            && (before != "*"
                || (source[..selection.start]
                    .bytes()
                    .rev()
                    .take_while(|&c| c == b'*')
                    .count()
                    % 2
                    == 1
                    && source[selection.end..]
                        .bytes()
                        .take_while(|&c| c == b'*')
                        .count()
                        % 2
                        == 1))
        {
            return Edit {
                range: selection.start - before.len()..selection.end + after.len(),
                text: selected.into(),
                selection: selection.start - before.len()..selection.end - before.len(),
            };
        }
        let content = if selected.is_empty() {
            placeholder
        } else {
            selected
        };
        return Edit {
            range: selection.clone(),
            text: format!("{before}{content}{after}"),
            selection: selection.start + before.len()
                ..selection.start + before.len() + content.len(),
        };
    }
    if let Format::Table(rows, columns) = format {
        let rows = rows.max(1);
        let columns = columns.max(1);
        let start = source[..selection.start].rfind('\n').map_or(0, |i| i + 1);
        let end = source[selection.end..]
            .find('\n')
            .map_or(source.len(), |i| selection.end + i);
        let header = (0..columns).map(|_| "标题").collect::<Vec<_>>();
        let separator = (0..columns).map(|_| "---").collect::<Vec<_>>();
        let body = std::iter::repeat_n(
            (0..columns).map(|_| "").collect::<Vec<_>>(),
            rows.saturating_sub(1),
        );
        let table = std::iter::once(header)
            .chain(std::iter::once(separator))
            .chain(body)
            .map(|cells| format!("| {} |", cells.join(" | ")))
            .collect::<Vec<_>>()
            .join("\n");
        let before = if start > 0 && !source[..start].ends_with("\n\n") {
            "\n"
        } else {
            ""
        };
        let after = if end < source.len() && !source[end..].starts_with("\n\n") {
            "\n"
        } else {
            ""
        };
        let text = format!("{before}{table}{after}");
        let header_start = start + before.len() + 2;
        return Edit {
            range: start..end,
            text,
            selection: header_start..header_start + "标题".len(),
        };
    }
    let start = source[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    let end = if selection.end > selection.start && source[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        source[selection.end..]
            .find('\n')
            .map_or(source.len(), |i| selection.end + i)
    };
    let mut range = start..end;
    if let Format::Align(align) = format {
        let mut openings = Vec::new();
        let mut wrappers = Vec::new();
        for (event, offset) in Parser::new(source).into_offset_iter() {
            if let Event::Html(html) = event {
                let mut position = offset.start;
                for line in html.split_inclusive('\n') {
                    let tag = position..position + line.trim_end_matches(['\r', '\n']).len();
                    if alignment_tag(line).is_some() {
                        openings.push(tag);
                    } else if line.trim() == "</div>" {
                        if let Some(open) = openings.pop() {
                            wrappers.push((open, tag));
                        }
                    }
                    position += line.len();
                }
            }
        }
        for (open, close) in &wrappers {
            if open.start <= range.end && close.end >= range.start {
                range.start = range.start.min(open.start);
                range.end = range.end.max(close.end);
            }
        }
        let mut tags = wrappers
            .into_iter()
            .filter(|(open, close)| open.start >= range.start && close.end <= range.end)
            .flat_map(|(open, close)| [open, close])
            .collect::<Vec<_>>();
        tags.sort_by_key(|tag| tag.start);
        let mut content = source[range.clone()].to_owned();
        for tag in tags.into_iter().rev() {
            content.replace_range(tag.start - range.start..tag.end - range.start, "");
        }
        let content = content.trim_matches('\n');
        let before = format!(
            "{}<div align=\"{align}\">\n\n",
            if range.start > 0 && !source[..range.start].ends_with("\n\n") {
                "\n"
            } else {
                ""
            }
        );
        let after = if range.end < source.len() && !source[range.end..].starts_with("\n\n") {
            "\n"
        } else {
            ""
        };
        return Edit {
            selection: range.start + before.len()..range.start + before.len() + content.len(),
            range,
            text: format!("{before}{content}\n\n</div>{after}"),
        };
    }
    let text = source[range.clone()]
        .split('\n')
        .enumerate()
        .map(|(index, line)| {
            let content = line.trim_start_matches([' ', '\t']);
            let indent = &line[..line.len() - content.len()];
            match format {
                Format::Heading(level) => {
                    let hashes = content.bytes().take_while(|&c| c == b'#').count();
                    let content = if (1..=6).contains(&hashes)
                        && content[hashes..].starts_with([' ', '\t'])
                    {
                        content[hashes..].trim_start_matches([' ', '\t'])
                    } else {
                        content
                    };
                    if level == 0 {
                        format!("{indent}{content}")
                    } else {
                        format!("{indent}{} {content}", "#".repeat(level as usize))
                    }
                }
                Format::List(prefix) => {
                    let content = content
                        .strip_prefix("- [ ] ")
                        .or_else(|| content.strip_prefix("- [x] "))
                        .or_else(|| content.strip_prefix("- [X] "))
                        .or_else(|| content.strip_prefix("- "))
                        .or_else(|| content.strip_prefix("* "))
                        .or_else(|| content.strip_prefix("+ "))
                        .or_else(|| {
                            let digits = content.bytes().take_while(u8::is_ascii_digit).count();
                            (digits > 0)
                                .then(|| {
                                    content[digits..]
                                        .strip_prefix(". ")
                                        .or_else(|| content[digits..].strip_prefix(") "))
                                })
                                .flatten()
                        })
                        .unwrap_or(content);
                    if prefix == "1. " {
                        format!("{indent}{}. {content}", index + 1)
                    } else {
                        format!("{indent}{prefix}{content}")
                    }
                }
                Format::Quote => format!(
                    "{indent}> {}",
                    content.strip_prefix("> ").unwrap_or(content)
                ),
                _ => unreachable!(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    Edit {
        selection: range.start..range.start + text.len(),
        range,
        text,
    }
}

fn alignment_tag(tag: &str) -> Option<Align> {
    match tag.trim() {
        "<div align=\"left\">" => Some(Align::Start),
        "<div align=\"center\">" => Some(Align::Center),
        "<div align=\"right\">" => Some(Align::End),
        _ => None,
    }
}

fn text_of(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

fn list_continuation(
    source: &str,
    caret: usize,
    enters: usize,
) -> Option<(Range<usize>, String)> {
    if enters == 0 {
        return None;
    }
    let newline_start = caret.checked_sub(enters)?;
    if !source.get(newline_start..caret)?.bytes().all(|byte| byte == b'\n') {
        return None;
    }
    let before = source.get(..newline_start)?;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = &before[line_start..];
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut content = &line[indent..];
    let mut prefix = line[..indent].to_owned();
    let mut quoted = false;
    while let Some(rest) = content.strip_prefix('>') {
        quoted = true;
        content = rest.trim_start_matches([' ', '\t']);
        let spacing = &rest[..rest.len() - content.len()];
        prefix.push('>');
        prefix.push_str(if spacing.is_empty() { " " } else { spacing });
    }
    let digits = content.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if content.starts_with(['-', '*', '+']) {
        Some((1, content[..1].to_owned()))
    } else if (1..=9).contains(&digits) && content[digits..].starts_with(['.', ')']) {
        let number = content[..digits].parse::<u64>().ok()?.checked_add(1)?;
        Some((digits + 1, format!("{number}{}", &content[digits..digits + 1])))
    } else {
        None
    };
    if let Some((length, marker)) = marker.filter(|(length, _)| {
        content[*length..].is_empty() || content[*length..].starts_with([' ', '\t'])
    }) {
        let rest = &content[length..];
        content = rest.trim_start_matches([' ', '\t']);
        let spacing = &rest[..rest.len() - content.len()];
        prefix.push_str(&marker);
        prefix.push_str(if spacing.is_empty() { " " } else { spacing });
        if let Some(rest) = content
            .strip_prefix("[ ]")
            .or_else(|| content.strip_prefix("[x]"))
            .or_else(|| content.strip_prefix("[X]"))
            .filter(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        {
            content = rest.trim_start_matches([' ', '\t']);
            let spacing = &rest[..rest.len() - content.len()];
            prefix.push_str("[ ]");
            prefix.push_str(if spacing.is_empty() { " " } else { spacing });
        }
    } else if !quoted {
        return None;
    }
    if Parser::new(source).into_offset_iter().any(|(event, range)| {
        matches!(event, Event::Start(Tag::CodeBlock(_)))
            && range.contains(&newline_start)
    }) {
        return None;
    }
    let after = source.get(caret..)?.split('\n').next().unwrap_or_default();
    if content.trim().is_empty() && after.trim().is_empty() {
        Some((line_start..caret, "\n".repeat(enters - 1)))
    } else if enters > 1 && after.trim().is_empty() {
        Some((newline_start..caret, "\n".repeat(enters - 1)))
    } else {
        Some((newline_start..caret, format!("\n{prefix}").repeat(enters)))
    }
}

fn slice_spans(spans: &[Span], range: Range<usize>) -> Vec<Span> {
    let mut offset = 0;
    spans
        .iter()
        .filter_map(|span| {
            let start = range.start.saturating_sub(offset).min(span.text.len());
            let end = range.end.saturating_sub(offset).min(span.text.len());
            offset += span.text.len();
            (start < end).then(|| Span {
                text: span.text[start..end].into(),
                ..span.clone()
            })
        })
        .collect()
}

fn same_style(a: &Span, b: &Span) -> bool {
    a.strong == b.strong
        && a.italic == b.italic
        && a.strike == b.strike
        && a.code == b.code
        && a.link == b.link
        && a.image == b.image
}

fn inline_source(spans: &[Span], code: bool) -> String {
    if code {
        return text_of(spans);
    }
    let mut grouped: Vec<Span> = Vec::new();
    for span in spans {
        if let Some(last) = grouped
            .last_mut()
            .filter(|last| !span.image && same_style(last, span))
        {
            last.text.push_str(&span.text);
        } else {
            grouped.push(span.clone());
        }
    }
    let mut output = String::new();
    let mut active: Vec<(String, String)> = Vec::new();
    let mut whitespace = String::new();
    for span in grouped {
        let content = span.text.trim_matches(char::is_whitespace);
        if content.is_empty() && !span.image {
            whitespace.push_str(&span.text);
            continue;
        }
        let leading = span.text.len() - span.text.trim_start_matches(char::is_whitespace).len();
        let trailing = leading + content.len();
        let mut tags = Vec::new();
        if let Some(url) = &span.link {
            let url = url
                .replace('\\', "\\\\")
                .replace('>', "%3E")
                .replace('<', "%3C")
                .replace(' ', "%20");
            tags.push((
                if span.image { "![".into() } else { "[".into() },
                format!("](<{url}>)"),
            ));
        }
        if span.strong {
            tags.push(("**".into(), "**".into()));
        }
        if span.italic {
            tags.push(("*".into(), "*".into()));
        }
        if span.strike {
            tags.push(("~~".into(), "~~".into()));
        }
        let text = if span.code {
            let fence =
                "`".repeat(content.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1);
            let pad = if content.starts_with('`') || content.ends_with('`') {
                " "
            } else {
                ""
            };
            tags.push((format!("{fence}{pad}"), format!("{pad}{fence}")));
            content.to_owned()
        } else {
            let mut escaped = String::new();
            for c in content.chars() {
                if c.is_ascii_punctuation() {
                    escaped.push('\\');
                }
                escaped.push(c);
            }
            escaped
        };
        let common = if span.image {
            0
        } else {
            active.iter().zip(&tags).take_while(|(a, b)| a == b).count()
        };
        for (_, close) in active[common..].iter().rev() {
            output.push_str(close);
        }
        output.push_str(&whitespace);
        output.push_str(&span.text[..leading]);
        for (open, _) in &tags[common..] {
            output.push_str(open);
        }
        output.push_str(&text);
        whitespace = span.text[trailing..].to_owned();
        active = tags;
    }
    for (_, close) in active.iter().rev() {
        output.push_str(close);
    }
    output.push_str(&whitespace);
    output
}

fn replace_spans(block: &Block, range: Range<usize>, text: &str) -> Vec<Span> {
    let mut result = slice_spans(&block.spans, 0..range.start);
    if !text.is_empty() {
        let mut offset = 0;
        let style = block.spans.iter().find(|span| {
            offset += span.text.len();
            offset > range.start || (range.is_empty() && offset == range.start)
        });
        result.push(style.filter(|span| !span.image).map_or_else(
            || Span {
                text: text.into(),
                ..Span::default()
            },
            |span| Span {
                text: text.into(),
                ..span.clone()
            },
        ));
    }
    result.extend(slice_spans(&block.spans, range.end..usize::MAX));
    result
}

impl Preview {
    pub(crate) fn reading_position(&self) -> ReadingPosition {
        ReadingPosition {
            scroll: self.reading_scroll,
            source_selection: self.source_selection,
            visual_selection: self
                .editor
                .active
                .map(|active| (active, self.editor.selection.start, self.editor.selection.end)),
            collapsed: self.collapsed.clone(),
        }
    }

    pub(crate) fn restore_position(&mut self, path: PathBuf, position: ReadingPosition) {
        self.path = path;
        self.reading_scroll = if position.scroll.is_finite() {
            position.scroll.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.pending_scroll = Some(self.reading_scroll);
        self.source_selection = position.source_selection;
        self.pending_source_selection = position.source_selection;
        self.collapsed = position.collapsed;
        self.editor = visual::Editor::default();
        if let Some((active, start, end)) = position.visual_selection {
            self.editor.active = Some(active);
            self.editor.select(start..end);
        }
        self.scroll_metrics = None;
        self.revision = None;
        self.edited_source = None;
        self.image_target = None;
        self.paste_image = None;
    }

    fn restore_scroll(&mut self, ui: &mut Ui<'_>, areas: [Option<cpui::Response>; 2]) {
        let Some(progress) = self.pending_scroll else {
            return;
        };
        let metrics = areas.map(|area| area.and_then(|area| ui.scroll_metrics(&area)));
        if areas[0].is_some() && metrics[0].is_none() {
            return;
        }
        if metrics[0].is_none() && metrics[1].is_none() {
            return;
        }
        for (index, area) in areas.into_iter().enumerate() {
            if let (Some(area), Some(metrics)) = (area, metrics[index]) {
                ui.set_scroll_offset(&area, metrics.max_offset() * progress);
            }
        }
        self.reading_scroll = progress;
        self.scroll_metrics = metrics[0].zip(metrics[1]).map(|(editor, preview)| {
            let mut editor = editor;
            let mut preview = preview;
            editor.offset = editor.max_offset() * progress;
            preview.offset = preview.max_offset() * progress;
            [editor, preview]
        });
        self.pending_scroll = None;
    }

    fn sync_scroll(&mut self, ui: &mut Ui<'_>, areas: [cpui::Response; 2]) {
        let [Some(editor), Some(preview)] = areas.map(|area| ui.scroll_metrics(&area)) else {
            return;
        };
        let mut metrics = [editor, preview];
        let from = self.scroll_metrics.map_or(Some(0), |previous| {
            (0..2)
                .find(|&index| (metrics[index].offset - previous[index].offset).abs() > 0.01)
                .or_else(|| {
                    (metrics.map(|metrics| metrics.max_offset())
                        != previous.map(|metrics| metrics.max_offset()))
                    .then_some(0)
                })
        });
        if let Some(from) = from {
            let to = 1 - from;
            metrics[to].offset = metrics[to].max_offset() * metrics[from].progress();
            ui.set_scroll_offset(&areas[to], metrics[to].offset);
        }
        self.scroll_metrics = Some(metrics);
        self.reading_scroll = metrics[1].progress();
    }

    fn edited_block(&mut self, source: &str, block: &Block, previous_len: usize) {
        self.empty = self.empty.and_then(|offset| {
            if block
                .range
                .as_ref()
                .is_some_and(|range| range.is_empty() && range.start == offset)
            {
                None
            } else if block
                .range
                .as_ref()
                .is_some_and(|range| range.start < offset)
            {
                Some(offset.saturating_add_signed(source.len() as isize - previous_len as isize))
            } else {
                Some(offset)
            }
        });
        self.edited_source = Some(source.into());
    }

    pub(crate) fn history_selection(&self) -> HistorySelection {
        HistorySelection {
            active: self.editor.active,
            selection: self.editor.selection.clone(),
            empty: self.empty,
        }
    }

    fn remember_selection(&mut self) {
        if self.history_before.is_none() {
            self.history_before = Some(self.history_selection());
        }
    }

    pub(crate) fn restore_history_selection(&mut self, selection: HistorySelection, source: &str) {
        self.editor.active = selection.active;
        self.empty = selection.empty;
        self.editor.select(selection.selection);
        self.edited_source = Some(source.into());
        self.history_before = None;
        self.revision = None;
    }
}

fn write_block(source: &mut String, block: &Block, spans: &[Span]) {
    let Some(range) = block.range.clone() else {
        return;
    };
    let mut text = inline_source(spans, block.code);
    if block.quote {
        text = text.replace('\n', "\n> ");
    } else if block.indent > 0 {
        let line = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
        text = text.replace('\n', &format!("\n{}", " ".repeat(range.start - line)));
    }
    if block.append && !source.is_empty() && !source.ends_with("\n\n") {
        text.insert_str(0, if source.ends_with('\n') { "\n" } else { "\n\n" });
    }
    if let Some(heading) = &block.heading_range {
        let newline = if source[heading.clone()].ends_with('\n') {
            "\n"
        } else {
            ""
        };
        source.replace_range(
            heading.clone(),
            &format!("{} {text}{newline}", "#".repeat(block.heading as usize)),
        );
    } else {
        source.replace_range(range, &text);
    }
}

fn visual_replace(
    source: &mut String,
    preview: &mut Preview,
    id: usize,
    block: &Block,
    range: Range<usize>,
    text: &str,
) {
    preview.editor.active = Some(id);
    preview.editor.selection = range.clone();
    preview.remember_selection();
    let previous_len = source.len();
    if text == "\n" && !block.code && !block.table_cell {
        let before = slice_spans(&block.spans, 0..range.start);
        let after = slice_spans(&block.spans, range.end..usize::MAX);
        if block.task.is_some() && range.is_empty() && text_of(&block.spans).is_empty() {
            if let Some(range) = &block.range {
                let line_start = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
                source.replace_range(line_start..range.start, "");
            }
            preview.empty = None;
            preview.editor.active = Some(id);
            preview.editor.select(0..0);
            preview.edited_source = Some(source.clone());
            return;
        }
        let prefix = if block.task.is_some() {
            "- [ ] ".into()
        } else if !block.prefix.is_empty() {
            if let Some(number) = block
                .prefix
                .strip_suffix('.')
                .and_then(|s| s.parse::<u64>().ok())
            {
                format!("{}. ", number + 1)
            } else {
                "- ".into()
            }
        } else {
            String::new()
        };
        let separator = if block.quote {
            "\n>\n> ".into()
        } else if prefix.is_empty() {
            "\n\n".into()
        } else {
            format!(
                "\n{}{prefix}",
                " ".repeat(block.indent.saturating_sub(1) * 2)
            )
        };
        let mut replacement = inline_source(&before, false);
        replacement.push_str(&separator);
        replacement.push_str(&inline_source(&after, false));
        if let Some(heading) = &block.heading_range {
            let newline = if source[heading.clone()].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            source.replace_range(
                heading.clone(),
                &format!(
                    "{} {replacement}{newline}",
                    "#".repeat(block.heading as usize)
                ),
            );
        } else if let Some(range) = &block.range {
            source.replace_range(range.clone(), &replacement);
        }
        preview.empty = if after.is_empty() && prefix.is_empty() && !block.quote {
            block.range.as_ref().map(|range| {
                block.heading_range.as_ref().map_or(range.start, |heading| {
                    heading.start + block.heading as usize + 1
                }) + inline_source(&before, false).len()
                    + separator.len()
            })
        } else {
            None
        };
        preview.editor.active = Some(id + 1);
        preview.editor.select(0..0);
    } else {
        let text = if block.table_cell {
            text.replace('\n', " ")
        } else {
            text.into()
        };
        let spans = replace_spans(block, range.clone(), &text);
        write_block(source, block, &spans);
        preview.edited_block(source, block, previous_len);
        if text_of(&spans).is_empty()
            && block.heading == 0
            && block.indent == 0
            && !block.code
            && !block.table_cell
        {
            preview.empty = block.range.as_ref().map(|range| range.start);
        }
        let caret = range.start + text.len();
        preview.editor.select(caret..caret);
    }
    preview.edited_source = Some(source.clone());
}

fn visual_format(
    source: &mut String,
    preview: &mut Preview,
    id: usize,
    block: &Block,
    format: Format,
) -> bool {
    if block.code || (block.table_cell && !matches!(format, Format::Inline(..))) {
        return false;
    }
    preview.editor.active = Some(id);
    let selection = preview.editor.selection.clone();
    preview.remember_selection();
    let previous_len = source.len();
    if let Format::Inline(before, _, placeholder) = format {
        let mut spans = if selection.is_empty() {
            replace_spans(block, selection.clone(), placeholder)
        } else {
            block.spans.clone()
        };
        let selection = selection.start..if selection.is_empty() {
            selection.start + placeholder.len()
        } else {
            selection.end
        };
        let selected = slice_spans(&spans, selection.clone());
        let enabled = !selected.iter().all(|span| match before {
            "**" => span.strong,
            "*" => span.italic,
            "~~" => span.strike,
            "`" => span.code,
            "[" => span.link.is_some(),
            "![" => span.image,
            _ => false,
        });
        let mut selected = selected;
        for span in &mut selected {
            match before {
                "**" => span.strong = enabled,
                "*" => span.italic = enabled,
                "~~" => span.strike = enabled,
                "`" => span.code = enabled,
                "[" => span.link = enabled.then(|| "https://".into()),
                "![" => {
                    span.link = enabled.then(|| "https://".into());
                    span.image = enabled;
                }
                _ => {}
            }
        }
        let after = slice_spans(&spans, selection.end..usize::MAX);
        spans = slice_spans(&spans, 0..selection.start);
        spans.extend(selected);
        spans.extend(after);
        write_block(source, block, &spans);
        preview.editor.select(selection);
    } else if let Some(range) = &block.range {
        let edit = format_edit(source, range.clone(), format);
        source.replace_range(edit.range, &edit.text);
        if matches!(format, Format::Table(..)) {
            preview.editor.select(2.."标题".len() + 2);
        } else {
            preview.editor.select(selection);
        }
    }
    preview.edited_block(source, block, previous_len);
    true
}

impl App {
    pub(crate) fn markdown(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let path = self.workspace.as_ref().map_or_else(
            || self.path.clone(),
            |workspace| workspace.root.join(&self.path),
        );
        if self.markdown_preview.path != path {
            self.markdown_preview = Preview {
                path,
                ..Preview::default()
            };
        }
        let root = self.workspace.as_ref().map_or_else(
            || {
                self.markdown_preview
                    .path
                    .parent()
                    .unwrap_or(Path::new("."))
                    .to_owned()
            },
            |workspace| workspace.root.clone(),
        );
        let mut editor = None;
        let mut preview = None;
        ui.column().fill().gap(12).children(|ui| {
            let action = crate::ui::module_toolbar(ui, |ui| {
                self.document_actions(ui);
                let action = if self.markdown_mode != Mode::Preview {
                    toolbar(ui, &mut self.markdown_preview)
                } else {
                    None
                };
                self.document_export_actions(ui);
                action
            });
            ui.grid_cols(if self.markdown_mode == Mode::Split {
                2
            } else {
                1
            })
            .fill()
            .gap(12)
            .children(|ui| {
                if matches!(self.markdown_mode, Mode::Split | Mode::Edit) {
                    ui.key("markdown-editor", |ui| {
                        ui.column()
                            .w_fill()
                            .h(cpui::Sizing::Percent(1.0))
                            .bg(theme.surface)
                            .border(1, theme.border)
                            .rounded(theme.radius_lg)
                            .shadow(8, 2, theme.shadow)
                            .p(24)
                            .gap(20)
                            .overflow_hidden()
                            .children(|ui| {
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text("MARKDOWN")
                                        .w_fill()
                                        .text_sm()
                                        .text_color(theme.accent);
                                });
                                let paste = ui
                                    .input()
                                    .shortcuts
                                    .contains(&cpui::Shortcut::command('v'));
                                let image = paste.then(|| pasted_image(ui)).flatten();
                                let input = ui
                                    .textarea(&mut self.document.markdown)
                                    .when(image.is_some(), |input| input.read_only())
                                    .mono()
                                    .unframed()
                                    .w_fill()
                                    .h_fill()
                                    .aria_label("Markdown 源码")
                                    .placeholder("从这里开始记录…")
                                    .response();
                                if let Some((anchor, caret)) =
                                    self.markdown_preview.pending_source_selection.take()
                                {
                                    ui.select_text(&input, anchor.min(caret)..anchor.max(caret));
                                    ui.focus(&input);
                                }
                                editor = Some(input);
                                self.view.history.text_focused |= input.focused();
                                if input.changed()
                                    && ui.key_pressed_on(&input, cpui::Key::Enter)
                                    && !ui.input().shift
                                    && ui.input().preedit.is_empty()
                                {
                                    if let Some(selection) = ui.text_selection(&input) {
                                        let enters = ui
                                            .input()
                                            .keys
                                            .iter()
                                            .filter(|&&key| key == cpui::Key::Enter)
                                            .count();
                                        if let Some((range, text)) = list_continuation(
                                            &self.document.markdown,
                                            selection.caret,
                                            enters,
                                        ) {
                                            ui.take_key(cpui::Key::Enter);
                                            ui.replace_text(&input, range, &text);
                                        }
                                    }
                                }
                                if input.changed() {
                                    self.view.history.edit = Some(crate::history::Edit::Text(
                                        "markdown-source".into(),
                                    ));
                                    self.changed();
                                }
                                if let Some(selection) = ui.text_selection(&input) {
                                    let image = if input.pasted() && !paste {
                                        pasted_image(ui)
                                    } else {
                                        image.filter(|_| input.focused())
                                    };
                                    let preview = &mut self.markdown_preview;
                                    let mut range = selection.range();
                                    if image.is_some()
                                        || matches!(action, Some(Format::InsertImage))
                                    {
                                        if input.pasted() && input.changed() {
                                            if let Some((anchor, caret)) = preview.source_selection {
                                                range = anchor.min(caret)..selection.caret;
                                            }
                                        }
                                        preview.image_target =
                                            Some((self.revision, ImageTarget::Source(range)));
                                        preview.paste_image = image;
                                    } else if let Some(action) = action {
                                        let edit =
                                            format_edit(&self.document.markdown, range, action);
                                        ui.replace_text(&input, edit.range, &edit.text);
                                        ui.select_text(&input, edit.selection);
                                        ui.focus(&input);
                                    }
                                    preview.source_selection =
                                        Some((selection.anchor, selection.caret));
                                }
                            });
                    });
                }
                if self.markdown_mode != Mode::Edit {
                    ui.key("markdown-preview", |ui| {
                        ui.column()
                            .w_fill()
                            .h(cpui::Sizing::Percent(1.0))
                            .bg(theme.surface)
                            .border(1, theme.border)
                            .rounded(theme.radius_lg)
                            .shadow(8, 2, theme.shadow)
                            .p(24)
                            .gap(20)
                            .overflow_hidden()
                            .children(|ui| {
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text(if self.markdown_mode == Mode::Visual {
                                        "所见即所得"
                                    } else {
                                        "预览"
                                    })
                                    .w_fill()
                                    .text_sm()
                                    .muted();
                                });
                                let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                                    if render(
                                        ui,
                                        &mut self.document.markdown,
                                        &mut self.markdown_preview,
                                        self.revision,
                                        self.markdown_mode == Mode::Visual,
                                        action,
                                        (&root, &self.path),
                                    ) {
                                        self.changed();
                                    }
                                });
                                preview = Some(area);
                            });
                    });
                }
            });
        });
        if self.markdown_preview.image_target.is_some() {
            self.insert_markdown_image(ui, editor);
        }
        if self.markdown_preview.pending_scroll.is_some() {
            self.markdown_preview.restore_scroll(ui, [editor, preview]);
        } else if self.markdown_mode == Mode::Split {
            if let (Some(editor), Some(preview)) = (editor, preview) {
                self.markdown_preview.sync_scroll(ui, [editor, preview]);
            }
        } else {
            self.markdown_preview.scroll_metrics = None;
            if let Some(area) = preview.or(editor) {
                if let Some(metrics) = ui.scroll_metrics(&area) {
                    self.markdown_preview.reading_scroll = metrics.progress();
                }
            }
        }
        if let Some(redo) = self.markdown_preview.history_action.take() {
            self.view.history.action = Some(redo);
            ui.take_key(if redo { cpui::Key::Redo } else { cpui::Key::Undo });
        }
    }

    fn insert_markdown_image(&mut self, ui: &mut Ui<'_>, editor: Option<cpui::Response>) {
        let preview = &mut self.markdown_preview;
        let (image, copy) = if let Some(image) = preview.paste_image.take() {
            (Some(image), true)
        } else {
            let image = match ui.file_dialog_outcome("markdown-image") {
                None => return,
                Some(cpui::FileDialogOutcome::Chosen([path])) => {
                    Some(ImageSource::File(path.clone()))
                }
                Some(cpui::FileDialogOutcome::Unavailable) => {
                    self.error = Some("无法打开图片选择窗口，请重试。".into());
                    None
                }
                _ => None,
            };
            (image, preview.image_copy)
        };
        let Some((revision, target)) = preview.image_target.take() else {
            return;
        };
        if revision != self.revision {
            return;
        }
        match (&target, editor) {
            (ImageTarget::Source(_), Some(input)) => ui.focus(&input),
            (ImageTarget::Visual { id, range, .. }, _) if self.markdown_mode == Mode::Visual => {
                preview.editor.active = Some(*id);
                preview.editor.select(range.clone());
                ui.request_repaint();
            }
            _ => return,
        }
        let Some(image) = image else { return };
        let path = match self.markdown_image_path(&image, copy) {
            Ok(path) => path,
            Err(error) => {
                self.error = Some(error.to_string());
                return;
            }
        };
        let source = &mut self.document.markdown;
        let preview = &mut self.markdown_preview;
        match target {
            ImageTarget::Source(range) => {
                if let Some(input) = editor {
                    ui.replace_text(&input, range, &format!("![图片]({path})"));
                }
            }
            ImageTarget::Visual { id, block, range } => {
                if block.code {
                    visual_replace(
                        source,
                        preview,
                        id,
                        &block,
                        range,
                        &format!("![图片]({path})"),
                    );
                } else {
                    preview.remember_selection();
                    let mut spans = slice_spans(&block.spans, 0..range.start);
                    spans.push(Span {
                        text: "图片".into(),
                        link: Some(path),
                        image: true,
                        ..Span::default()
                    });
                    spans.extend(slice_spans(&block.spans, range.end..usize::MAX));
                    let previous_len = source.len();
                    write_block(source, &block, &spans);
                    let caret = range.start + "图片".len();
                    preview.editor.select(caret..caret);
                    preview.edited_block(source, &block, previous_len);
                }
                self.changed();
            }
        }
    }
}

fn render(
    ui: &mut Ui<'_>,
    source: &mut String,
    preview: &mut Preview,
    revision: u64,
    editable: bool,
    format: Option<Format>,
    location: (&Path, &Path),
) -> bool {
    let theme = ui.theme();
    let cache_key = (revision, theme.is_dark());
    if preview.revision != Some(cache_key) {
        if preview
            .edited_source
            .as_ref()
            .is_some_and(|previous| previous != source)
        {
            preview.editor = visual::Editor::default();
            preview.empty = None;
        }
        preview.edited_source = Some(source.clone());
        preview.parts = parse_markdown(source, theme.is_dark());
        preview.blanks = empty_paragraphs(source);
        preview.collapsed.retain(|section| {
            preview.parts.iter().any(
                |part| matches!(part, Part::Text(block) if block.section.as_ref() == Some(section)),
            )
        });
        preview.revision = Some(cache_key);
    }
    let mut toggle = None;
    let mut fold = None;
    let mut hidden_level = None;
    let mut action = None;
    let mut next_id = 0;
    let mut visible_blocks = Vec::new();
    let trailing = Part::Text(Block {
        range: Some(source.len()..source.len()),
        append: true,
        ..Block::default()
    });
    let empty: Vec<_> = preview
        .blanks
        .iter()
        .copied()
        .chain(preview.empty)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|offset| {
            Part::Text(Block {
                range: Some(offset..offset),
                ..Block::default()
            })
        })
        .collect();
    let mut displayed: Vec<&Part> = preview.parts.iter().collect();
    if editable {
        for part in &empty {
            let Part::Text(Block {
                range: Some(range), ..
            }) = part
            else {
                continue;
            };
            let position = displayed
                .iter()
                .position(|part| match part {
                    Part::Text(block) => block
                        .range
                        .as_ref()
                        .is_some_and(|other| other.start >= range.start),
                    Part::Table(rows) => rows
                        .first()
                        .and_then(|row| row.first())
                        .and_then(|cell| cell.range.as_ref())
                        .is_some_and(|other| other.start >= range.start),
                    Part::Rule(other) => other.start >= range.start,
                })
                .unwrap_or(displayed.len());
            displayed.insert(position, part);
        }
        if preview.empty != Some(source.len()) {
            displayed.push(&trailing);
        }
    }
    ui.column().w_fill().gap(12).children(|ui| {
        for (index, part) in displayed.iter().copied().enumerate() {
            if std::ptr::eq(part, &trailing) || (empty.iter().any(|empty| std::ptr::eq(part, empty)) && index + 1 == displayed.len()) { hidden_level = None; }
            let id = next_id;
            next_id += match part {
                Part::Text(_) => 1,
                Part::Table(rows) => rows.iter().map(Vec::len).sum(),
                Part::Rule(_) => 0,
            };
            let heading = match part { Part::Text(block) => block.heading, _ => 0 };
            if let Some(level) = hidden_level {
                if heading == 0 || heading > level { continue; }
                hidden_level = None;
            }
            let collapsed = matches!(part, Part::Text(block)
                if block.section.as_ref().is_some_and(|section| preview.collapsed.contains(section)));
            if collapsed { hidden_level = Some(heading); }
            ui.key(index, |ui| match part {
                Part::Rule(_) => {
                    ui.separator();
                }
                Part::Table(rows) => {
                    let mut cell_id = id;
                    let inner_radius = (theme.radius - 1.0).max(0.0);
                    ui.column().w_fill().bordered().rounded_md().p(1).children(|ui| {
                        for (row_index, row) in rows.iter().enumerate() {
                            if row_index > 0 {
                                ui.separator();
                            }
                            ui.row()
                                .w_fill()
                                .when(row_index == 0, |row| row.rounded_t(inner_radius))
                                .when(row_index + 1 == rows.len(), |row| row.rounded_b(inner_radius))
                                .bg(if row_index % 2 == 0 {
                                    theme.background
                                } else {
                                    theme.surface
                                })
                                .children(|ui| {
                                    for (column_index, cell) in row.iter().enumerate() {
                                        if column_index > 0 {
                                            ui.vertical_separator();
                                        }
                                        visible_blocks.push((cell_id, cell));
                                        ui.column().w_fill().p(9).children(|ui| {
                                            if editable {
                                                if let Some(edit) = visual::show(ui, &mut preview.editor, Some(cell_id), &cell.spans, 14.0, Align::Start, row_index == 0) {
                                                    action = Some((cell_id, edit));
                                                }
                                            } else {
                                                draw_spans(ui, &cell.spans, 14.0, Align::Start, row_index == 0, &mut preview.images, location);
                                            }
                                            if editable {
                                                for span in cell.spans.iter().filter(|span| span.image) {
                                                    preview.images.show(ui, location, span);
                                                }
                                            }
                                        });
                                        cell_id += 1;
                                    }
                                });
                        }
                    });
                }
                Part::Text(block) => {
                    visible_blocks.push((id, block));
                    ui.column()
                        .w_fill()
                        .pl(block.indent.saturating_sub(1) as f32 * 18.0)
                        .when(block.code, |panel| {
                            panel.bg(theme.background).bordered().px(16).py(10).rounded_md()
                        })
                        .when(block.quote && !block.code, |panel| {
                            panel.bg_muted().p(14).rounded_md()
                        })
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_start().children(|ui| {
                                if let Some((offset, checked)) = block.task {
                                    let mut checked = checked;
                                    if ui.checkbox(&mut checked, "").changed() {
                                        toggle = Some((offset, checked));
                                    }
                                } else if !block.prefix.is_empty() {
                                    ui.text(&block.prefix).text_color(theme.foreground);
                                }
                                let size = match block.heading {
                                    1 => 28.0,
                                    2 => 22.0,
                                    3 => 18.0,
                                    _ => 14.0,
                                };
                                if let Some(section) = block.section.as_ref().filter(|_| !preview.exporting) {
                                    let has_content = displayed.get(index + 1).is_some_and(|next| {
                                        !matches!(next, Part::Text(next) if next.heading > 0 && next.heading <= block.heading)
                                    });
                                    if has_content {
                                        let label = if collapsed { "展开小节" } else { "折叠小节" };
                                        let metrics = ui.font_system().metrics(cpui::Font::ui(if editable { size } else { theme.text_size(size) }));
                                        let first_line_height = if editable {
                                            metrics.ascent + metrics.descent + 4.0
                                        } else {
                                            (metrics.ascent + metrics.descent).ceil()
                                        };
                                        if ui.button(label).icon(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                                            .icon_only().ghost().small().mt((first_line_height - theme.control_height_sm) / 2.0).tooltip(label).clicked() {
                                            fold = Some(section.clone());
                                        }
                                    }
                                }
                                ui.column().w_fill().gap(8).children(|ui| {
                                    if editable {
                                        if let Some(edit) = visual::show(ui, &mut preview.editor, Some(id), &block.spans, size, block.align.unwrap_or(Align::Start), block.heading > 0) {
                                            action = Some((id, edit));
                                        }
                                        for span in block.spans.iter().filter(|span| span.image) {
                                            preview.images.show(ui, location, span);
                                        }
                                    } else {
                                        draw_spans(ui, &block.spans, size, block.align.unwrap_or(Align::Start), block.heading > 0, &mut preview.images, location);
                                    }
                                });
                            });
                        });
                }
            });
        }
    });
    let format_target = if editable && format.is_some() {
        visible_blocks
            .iter()
            .find(|(id, _)| Some(*id) == preview.editor.active)
            .or_else(|| visible_blocks.first())
            .map(|(id, block)| (*id, (*block).clone()))
    } else {
        None
    };
    let target = action.and_then(|(id, edit)| {
        let position = visible_blocks
            .iter()
            .position(|(candidate, _)| *candidate == id)?;
        let previous = position
            .checked_sub(1)
            .map(|i| (visible_blocks[i].0, visible_blocks[i].1.clone()));
        let next = visible_blocks
            .get(position + 1)
            .map(|(id, block)| (*id, (*block).clone()));
        Some((id, visible_blocks[position].1.clone(), edit, previous, next))
    });
    if let Some(section) = fold {
        if !preview.collapsed.remove(&section) {
            preview.collapsed.insert(section);
        }
        ui.request_repaint();
    }
    if let (Some(format), Some((id, block))) = (format, format_target) {
        if matches!(format, Format::InsertImage) {
            let range = if preview.editor.active == Some(id) {
                preview.editor.selection.clone()
            } else {
                0..0
            };
            preview.image_target = Some((revision, ImageTarget::Visual { id, block, range }));
            return false;
        }
        return visual_format(source, preview, id, &block, format);
    }
    if let Some((id, block, edit, previous, next)) = target {
        match edit {
            visual::Action::Replace { range, text } => {
                visual_replace(source, preview, id, &block, range, &text);
                return true;
            }
            visual::Action::Undo | visual::Action::Redo => {
                preview.history_action = Some(matches!(edit, visual::Action::Redo));
            }
            visual::Action::Previous | visual::Action::Next => {
                let backwards = matches!(edit, visual::Action::Previous);
                if let Some((id, block)) = if backwards { previous } else { next } {
                    preview.editor.active = Some(id);
                    let caret = if backwards {
                        text_of(&block.spans).len()
                    } else {
                        0
                    };
                    preview.editor.select(caret..caret);
                }
            }
            visual::Action::PasteImage(image) => {
                let range = preview.editor.selection.clone();
                preview.image_target = Some((revision, ImageTarget::Visual { id, block, range }));
                preview.paste_image = Some(image);
            }
            visual::Action::BackspaceStart | visual::Action::DeleteEnd => {
                let backwards = matches!(edit, visual::Action::BackspaceStart);
                if let Some((other_id, other)) = if backwards { previous } else { next } {
                    if !block.table_cell && !other.table_cell && !block.code && !other.code {
                        let (first_id, first, second) = if backwards {
                            (other_id, other, block)
                        } else {
                            (id, block, other)
                        };
                        if let (Some(a), Some(b)) = (&first.range, &second.range) {
                            let line_start = source[..b.start].rfind('\n').map_or(0, |i| i + 1);
                            if line_start < a.end || !source[a.end..line_start].trim().is_empty() {
                                return false;
                            }
                            preview.remember_selection();
                            let caret = text_of(&first.spans).len();
                            let mut spans = first.spans.clone();
                            spans.extend(second.spans.clone());
                            source.replace_range(a.start..b.end, &inline_source(&spans, false));
                            preview.empty = None;
                            preview.editor.active = Some(first_id);
                            preview.editor.select(caret..caret);
                            preview.edited_source = Some(source.clone());
                            return true;
                        }
                    }
                }
            }
        }
    }
    if let Some((offset, checked)) = toggle {
        if source.get(offset..offset + 1).is_some() {
            if editable {
                preview.remember_selection();
            }
            source.replace_range(offset..offset + 1, if checked { "x" } else { " " });
            preview.edited_source = Some(source.clone());
            return true;
        }
    }
    false
}

fn draw_spans(
    ui: &mut Ui<'_>,
    spans: &[Span],
    size: f32,
    align: Align,
    bold: bool,
    images: &mut images::Cache,
    location: (&Path, &Path),
) {
    if let Some(index) = spans.iter().position(|span| span.image) {
        if index > 0 {
            draw_spans(ui, &spans[..index], size, align, bold, images, location);
        }
        images.show(ui, location, &spans[index]);
        if index + 1 < spans.len() {
            draw_spans(ui, &spans[index + 1..], size, align, bold, images, location);
        }
        return;
    }
    if spans.iter().any(|span| span.code) {
        ui.stack().w_fill().children(|ui| {
            let mut selection = ui.local("inline-selection", visual::Editor::default);
            let size = ui.theme().text_size(size);
            visual::show(ui, &mut selection, None, spans, size, align, bold);
            ui.local_mut("inline-selection", visual::Editor::default, |saved| *saved = selection);
        });
        return;
    }
    let clicked = ui
        .rich_text(|text| {
            for (index, span) in spans.iter().enumerate() {
                let mut run = if let Some(color) = span.syntax {
                    text.text(&span.text).mono().text_color(color)
                } else if span.link.is_some() {
                    text.link(&span.text, index)
                } else {
                    text.text(&span.text)
                };
                if span.strong || bold {
                    run = run.font_bold();
                }
                if span.italic {
                    run = run.italic();
                }
                if span.strike {
                    run = run.line_through();
                }
                let _ = run;
            }
        })
        .text_size(size)
        .text_align(align)
        .w_fill()
        .selectable()
        .clicked_key();
    if let Some(url) = clicked
        .and_then(|index| spans.get(index))
        .and_then(|span| span.link.as_ref())
    {
        open_link(url);
    }
}

pub(crate) fn open_link(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(target_os = "windows") {
            "explorer"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(program).arg(url).spawn();
    }
}

fn empty_paragraphs(source: &str) -> Vec<usize> {
    let mut gaps = Vec::new();
    let mut depth = 0;
    let mut end = 0;
    for (event, range) in Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH,
    )
    .into_offset_iter()
    {
        if depth == 0 {
            gaps.push(end..range.start);
            end = source[..range.end].trim_end_matches(['\r', '\n']).len();
        }
        if matches!(&event, Event::Text(_)) {
            end = end.max(range.end);
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    gaps.push(end..source.len());
    gaps.into_iter()
        .filter(|gap| source[gap.clone()].trim().is_empty())
        .flat_map(|gap| {
            source[gap.clone()]
                .split_inclusive('\n')
                .scan(gap.start, |offset, line| {
                    let start = *offset;
                    *offset += line.len();
                    line.ends_with('\n').then_some(start)
                })
                .collect::<Vec<_>>()
                .chunks_exact(2)
                .skip(usize::from(gap.start > 0))
                .map(|pair| pair[0])
                .collect::<Vec<_>>()
        })
        .collect()
}

fn parse_markdown(source: &str, dark: bool) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut block = Block::default();
    let mut heading = 0;
    let mut strong = false;
    let mut italic = false;
    let mut strike = false;
    let mut link = None;
    let mut image = false;
    let mut image_start = 0;
    let mut embed_end = 0;
    let mut code = None;
    let mut quote = false;
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut table = None;
    let mut row = Vec::new();
    let mut alignments = Vec::new();
    for (event, range) in Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH,
    )
    .into_offset_iter()
    {
        if range.start < embed_end
            && range.end <= embed_end
            && matches!(
                &event,
                Event::Text(_)
                    | Event::Code(_)
                    | Event::Start(
                        Tag::Strong
                            | Tag::Emphasis
                            | Tag::Strikethrough
                            | Tag::Link { .. }
                            | Tag::Image { .. }
                    )
                    | Event::End(
                        TagEnd::Strong
                            | TagEnd::Emphasis
                            | TagEnd::Strikethrough
                            | TagEnd::Link
                            | TagEnd::Image
                    )
            )
        {
            continue;
        }
        if matches!(&event, Event::Text(_))
            && code.is_none()
            && link.is_none()
            && source[..range.start]
                .bytes()
                .rev()
                .take_while(|&byte| byte == b'\\')
                .count()
                % 2
                == 0
        {
            if let Some(target) = source[range.start..]
                .strip_prefix("![[")
                .and_then(|rest| rest.split_once("]]"))
                .filter(|(target, _)| !target.contains('\n'))
            {
                let (target, _) = target;
                embed_end = range.start + 3 + target.len() + 2;
                let (target, label) = target.split_once('|').unwrap_or((target, target));
                let target = target.trim();
                if let Some(covered) = &mut block.range {
                    covered.end = embed_end;
                } else {
                    block.range = Some(range.start..embed_end);
                }
                block.heading = heading;
                block.align = alignments.last().copied();
                block.quote = quote;
                block.spans.push(Span {
                    text: label.into(),
                    strong,
                    italic,
                    strike,
                    link: Some(target.into()),
                    image: true,
                    ..Span::default()
                });
                continue;
            }
        }
        if matches!(
            &event,
            Event::Text(_)
                | Event::Code(_)
                | Event::SoftBreak
                | Event::HardBreak
                | Event::Start(
                    Tag::Strong
                        | Tag::Emphasis
                        | Tag::Strikethrough
                        | Tag::Link { .. }
                        | Tag::Image { .. }
                )
                | Event::End(
                    TagEnd::Strong
                        | TagEnd::Emphasis
                        | TagEnd::Strikethrough
                        | TagEnd::Link
                        | TagEnd::Image
                )
        ) {
            if let Some(covered) = &mut block.range {
                covered.start = covered.start.min(range.start);
                covered.end = covered.end.max(range.end);
            } else {
                block.range = Some(range.clone());
            }
        }
        let inline_code = matches!(&event, Event::Code(_));
        match event {
            Event::Html(html) => {
                for line in html.lines() {
                    if let Some(align) = alignment_tag(line) {
                        alignments.push(align);
                    } else if line.trim() == "</div>" {
                        alignments.pop();
                    }
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                heading = level as u8;
                block.heading = heading;
                block.heading_range = Some(range.clone());
                let raw = &source[range.clone()];
                let prefix = raw.bytes().take_while(|&c| c == b'#').count();
                let offset = if prefix > 0 {
                    prefix + raw[prefix..].len()
                        - raw[prefix..].trim_start_matches([' ', '\t']).len()
                } else {
                    0
                };
                block.range = Some(range.start + offset..range.start + offset);
            }
            Event::Start(Tag::Strong) => strong = true,
            Event::End(TagEnd::Strong) => strong = false,
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::Strikethrough) => strike = true,
            Event::End(TagEnd::Strikethrough) => strike = false,
            Event::Start(Tag::CodeBlock(kind)) => {
                flush(&mut parts, &mut block);
                code = Some(kind);
            }
            Event::End(TagEnd::CodeBlock) => {
                let kind = code.take();
                if let Some(covered) = &mut block.range {
                    let mut text = text_of(&block.spans);
                    if text.ends_with('\n') {
                        text.pop();
                        covered.end -= if source[..covered.end].ends_with("\r\n") {
                            2
                        } else {
                            1
                        };
                        covered.start = covered.start.min(covered.end);
                    }
                    let language = match &kind {
                        Some(CodeBlockKind::Fenced(info)) => {
                            info.split_whitespace().next().unwrap_or("")
                        }
                        _ => "",
                    };
                    block.spans = highlight::highlight(&text, language, dark);
                }
                flush(&mut parts, &mut block);
            }
            Event::Start(Tag::BlockQuote(_)) => quote = true,
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut parts, &mut block);
                quote = false;
            }
            Event::Start(Tag::List(start)) => lists.push(start),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut parts, &mut block);
                block.indent = lists.len();
                let raw = &source[range.clone()];
                let marker = raw.find([' ', '\t']).unwrap_or(raw.len());
                let mut offset = marker + raw[marker..].len()
                    - raw[marker..].trim_start_matches([' ', '\t']).len();
                if raw[offset..].starts_with("[ ] ")
                    || raw[offset..].starts_with("[x] ")
                    || raw[offset..].starts_with("[X] ")
                {
                    offset += 4;
                }
                block.range = Some(range.start + offset..range.start + offset);
                block.prefix = if let Some(Some(number)) = lists.last_mut() {
                    let prefix = format!("{number}.");
                    *number += 1;
                    prefix
                } else {
                    "•".into()
                };
            }
            Event::TaskListMarker(checked) => {
                block.prefix.clear();
                if let Some(open) = source[range.clone()].find('[') {
                    block.task = Some((range.start + open + 1, checked));
                }
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                image = source[range.clone()].starts_with('!');
                image_start = block.spans.len();
                link = Some(dest_url.into_string());
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if image {
                    let text = text_of(&block.spans[image_start..]);
                    block.spans.truncate(image_start);
                    block.spans.push(Span {
                        text,
                        strong,
                        italic,
                        strike,
                        link: link.clone(),
                        image: true,
                        ..Span::default()
                    });
                }
                link = None;
                image = false;
            }
            Event::Start(Tag::Table(_)) => {
                flush(&mut parts, &mut block);
                table = Some(Vec::new());
            }
            Event::Start(Tag::TableCell) => {
                block.range = Some(range);
                block.table_cell = true;
            }
            Event::End(TagEnd::TableCell) => row.push(std::mem::take(&mut block)),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if let Some(table) = &mut table {
                    table.push(std::mem::take(&mut row));
                }
                strong = false;
            }
            Event::End(TagEnd::Table) => {
                if let Some(table) = table.take() {
                    parts.push(Part::Table(table));
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => {
                flush(&mut parts, &mut block);
                heading = 0;
            }
            Event::Text(text) | Event::Code(text) => {
                block.heading = heading;
                block.align = alignments.last().copied();
                block.code = code.is_some();
                block.quote = quote;
                block.spans.push(Span {
                    text: text.into_string(),
                    strong,
                    italic,
                    strike,
                    code: inline_code,
                    syntax: None,
                    link: link.clone(),
                    image,
                });
            }
            Event::SoftBreak | Event::HardBreak => block.spans.push(Span {
                text: "\n".into(),
                ..Span::default()
            }),
            Event::Rule => {
                flush(&mut parts, &mut block);
                parts.push(Part::Rule(range));
            }
            _ => {}
        }
    }
    flush(&mut parts, &mut block);
    let mut occurrences = BTreeMap::new();
    for part in &mut parts {
        if let Part::Text(block) = part {
            if block.heading > 0 {
                let title: String = block.spans.iter().map(|span| span.text.as_str()).collect();
                let occurrence = occurrences.entry(title.clone()).or_insert(0);
                block.section = Some((title, *occurrence));
                *occurrence += 1;
            }
        }
    }
    parts
}

fn flush(parts: &mut Vec<Part>, block: &mut Block) {
    if !block.spans.is_empty() || block.task.is_some() || block.heading > 0 || block.indent > 0 {
        parts.push(Part::Text(std::mem::take(block)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Vec<Part> {
        parse_markdown(source, false)
    }

    #[test]
    fn unlabelled_code_highlights_shell_and_keeps_intentional_blank_lines() {
        for (source, expected) in [
            ("```\necho 'hello';\n```", "echo 'hello';"),
            ("```\r\necho 'hello';\r\n\r\n```", "echo 'hello';\n"),
        ] {
            let parts = parse(source);
            let Part::Text(block) = &parts[0] else {
                panic!("expected code block");
            };
            assert!(block.code && block.spans.iter().all(|span| !span.code));
            assert!(block.spans.windows(2).any(|pair| pair[0].syntax != pair[1].syntax));
            assert_eq!(text_of(&block.spans), expected);
        }
    }

    #[test]
    fn empty_paragraphs_preserve_extra_breaks_outside_markdown_blocks() {
        for (source, expected) in [
            ("", vec![]),
            ("\n\n", vec![0]),
            ("\n\n明天", vec![0]),
            ("\n\n\n\n明天", vec![0, 2]),
            ("甲\n\n乙", vec![]),
            ("甲\n\n\n\n乙", vec![5]),
            ("甲\n\n\n\n", vec![5]),
            ("甲\r\n\r\n\r\n\r\n乙", vec![7]),
            ("```\n\n\n\n```", vec![]),
            ("```\n\n\n\n", vec![]),
            ("- 甲\n\n  乙", vec![]),
            ("- [ ] 周五\n\n\n\n明天", vec![14]),
            ("> 甲\n>\n> 乙", vec![]),
        ] {
            assert_eq!(empty_paragraphs(source), expected, "{source:?}");
        }
    }

    #[derive(Default)]
    struct ScrollPanes {
        preview: Preview,
        source: String,
        metrics: Option<[cpui::ScrollMetrics; 2]>,
    }

    impl cpui::App for ScrollPanes {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().fill().children(|ui| {
                let editor = ui.textarea(&mut self.source).w(240).h(200).response();
                let (_, preview) = ui.scroll().w(240).h(200).children_with_response(|ui| {
                    for line in 1..=100 {
                        ui.row().h(40).children(|ui| {
                            ui.text(format!("Paragraph {line}"));
                        });
                    }
                });
                self.preview.sync_scroll(ui, [editor, preview]);
                if let [Some(editor), Some(preview)] =
                    [editor, preview].map(|area| ui.scroll_metrics(&area))
                {
                    self.metrics = Some([editor, preview]);
                }
            });
        }
    }

    #[test]
    fn split_scroll_follows_either_pane_and_its_scrollbar() {
        let mut app = ScrollPanes {
            source: "Source line\n".repeat(100),
            ..ScrollPanes::default()
        };
        let mut context = cpui::Context::new(cpui::Theme {
            motion: 0.0,
            ..cpui::Theme::light()
        });
        let mut target = cpui::Offscreen::new(480.0, 200.0, 1.0).unwrap();
        context.frame(&mut target, &mut app);
        context.frame(&mut target, &mut app);
        for side in [0, 1] {
            let area = cpui::Rect::new(side as f32 * 240.0, 0.0, 240.0, 200.0);
            context.input.pointer = Some((area.x + 50.0, area.y + 50.0));
            context.input.scroll_began = true;
            context.input.scroll = 150.0;
            context.frame(&mut target, &mut app);
            context.frame(&mut target, &mut app);
            let [editor, preview] = app.metrics.unwrap();
            assert!(
                editor.offset > 0.0
                    && preview.offset > 0.0
                    && (editor.progress() - preview.progress()).abs() < 0.0001,
                "wheel on side {side}: {editor:?}, {preview:?}"
            );

            let metrics = app.metrics.unwrap()[side];
            let track = area.h - 4.0;
            let thumb = (track * metrics.viewport / metrics.extent).max(24.0);
            let top = 2.0 + (track - thumb) * metrics.progress();
            context.input.pointer = Some((area.right() - 5.0, area.y + top + thumb / 2.0));
            context.frame(&mut target, &mut app);
            context.input.pressed = true;
            context.input.down = true;
            context.frame(&mut target, &mut app);
            context.input.pointer = Some((area.right() - 5.0, area.bottom() - 5.0));
            context.frame(&mut target, &mut app);
            context.input.down = false;
            context.input.released = true;
            context.frame(&mut target, &mut app);
            context.frame(&mut target, &mut app);
            let [editor, preview] = app.metrics.unwrap();
            assert!(
                editor.progress() == 1.0 && preview.progress() == 1.0,
                "scrollbar on side {side}: {editor:?}, {preview:?}"
            );
            context.input.pointer = Some((area.x + 50.0, area.y + 50.0));
            context.input.scroll_began = true;
            context.input.scroll = -10000.0;
            context.frame(&mut target, &mut app);
            context.frame(&mut target, &mut app);
        }
        context.input.pointer = Some((40.0, 40.0));
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut app);
        context.input.released = true;
        context.input.down = false;
        context.frame(&mut target, &mut app);
        context.input.keys.push(cpui::Key::SelectAll);
        context.frame(&mut target, &mut app);
        context.frame(&mut target, &mut app);
        let [editor, preview] = app.metrics.unwrap();
        assert!(
            editor.offset > 0.0 && (editor.progress() - preview.progress()).abs() < 0.0001,
            "keyboard: {editor:?}, {preview:?}"
        );
        app.source.push_str(&"Another line\n".repeat(100));
        context.frame(&mut target, &mut app);
        context.frame(&mut target, &mut app);
        let [editor, preview] = app.metrics.unwrap();
        assert!(
            (editor.progress() - preview.progress()).abs() < 0.0001,
            "content resized: {editor:?}, {preview:?}"
        );
    }

    #[test]
    fn image_embeds_include_standard_and_obsidian_targets() {
        let source = "前文 ![[负载均衡-证书配置.png]] 后文\n\n![说明](images/photo.png)\n\n![](images/empty.png)";
        let images: Vec<_> = parse(source)
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(block) => Some(block.spans),
                _ => None,
            })
            .flatten()
            .filter(|span| span.image)
            .map(|span| (span.text, span.link))
            .collect();
        assert_eq!(
            images,
            [
                (
                    "负载均衡-证书配置.png".into(),
                    Some("负载均衡-证书配置.png".into())
                ),
                ("说明".into(), Some("images/photo.png".into())),
                ("".into(), Some("images/empty.png".into())),
            ]
        );
    }

    #[test]
    fn image_embeds_preserve_surrounding_blocks_and_code_examples() {
        let source = "前文 ![[附件/图片.png|示例]] 后文\n\n`![[代码.png]]`\n\n```text\n![[代码块.png]]\n```\n\n![**加粗说明**](photo.png)\n\n后文";
        let blocks: Vec<_> = parse(source)
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(block) => Some((
                    text_of(&block.spans),
                    block
                        .spans
                        .into_iter()
                        .filter(|span| span.image)
                        .map(|span| span.link.unwrap())
                        .collect::<Vec<_>>(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            blocks,
            [
                ("前文 示例 后文".into(), vec!["附件/图片.png".into()]),
                ("![[代码.png]]".into(), vec![]),
                ("![[代码块.png]]".into(), vec![]),
                ("加粗说明".into(), vec!["photo.png".into()]),
                ("后文".into(), vec![]),
            ]
        );
    }

    #[test]
    fn adjacent_obsidian_images_keep_unicode_and_spaces_in_targets() {
        let images: Vec<_> = parse("![[第一 张.png]]![[第二张.jpg]]\n![[附件/第三 张.webp|300]]")
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(block) => Some(block.spans),
                _ => None,
            })
            .flatten()
            .filter(|span| span.image)
            .map(|span| span.link.unwrap())
            .collect();
        assert_eq!(images, ["第一 张.png", "第二张.jpg", "附件/第三 张.webp"]);
    }

    #[test]
    fn escaped_obsidian_image_markers_remain_literal_text() {
        let blocks: Vec<_> = [
            r"\![[a.png]]tail",
            r"\\![[a.png]]tail",
            r"\\\![[a.png]]tail",
        ]
        .into_iter()
        .map(|source| {
            let parts = parse(source);
            let Part::Text(block) = &parts[0] else {
                panic!("expected text");
            };
            (
                block.spans.iter().any(|span| span.image),
                text_of(&block.spans),
            )
        })
        .collect();
        assert_eq!(
            blocks,
            [
                (false, "![[a.png]]tail".into()),
                (true, "\\a.pngtail".into()),
                (false, "\\![[a.png]]tail".into()),
            ]
        );
    }

    #[test]
    fn task_offsets_point_to_source_markers() {
        let source = "# 中文标题\n\n- [ ] 待办\n- [x] 完成\n";
        let markers: Vec<&str> = parse(source)
            .iter()
            .filter_map(|part| match part {
                Part::Text(Block {
                    task: Some((offset, _)),
                    ..
                }) => source.get(*offset..*offset + 1),
                _ => None,
            })
            .collect();
        assert_eq!(markers, [" ", "x"]);
    }

    #[test]
    fn tables_keep_columns_and_inline_styles() {
        let parts = parse("| Name | Value |\n| --- | --- |\n| **Total** | `42` |\n");
        assert!(
            matches!(&parts[0], Part::Table(rows) if rows.len() == 2 && rows[1][0].spans[0].strong && rows[1][1].spans[0].code)
        );
    }

    #[test]
    fn table_format_uses_requested_dimensions() {
        let edit = format_edit("", 0..0, Format::Table(3, 2));
        assert!(matches!(
            &parse(&edit.text)[0],
            Part::Table(rows) if rows.len() == 3 && rows.iter().all(|row| row.len() == 2)
        ));
    }

    #[test]
    fn alignment_changes_without_nesting_and_keeps_following_text() {
        let mut source = "前文\n中文 **内容**\n后文".to_owned();
        let edit = format_edit(
            &source,
            "前文\n".len().."前文\n中文".len(),
            Format::Align("center"),
        );
        source.replace_range(edit.range, &edit.text);
        let edit = format_edit(&source, edit.selection, Format::Align("right"));
        source.replace_range(edit.range, &edit.text);
        let blocks = parse(&source)
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(block) => Some((
                    block
                        .spans
                        .into_iter()
                        .map(|span| span.text)
                        .collect::<String>(),
                    block.align,
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            blocks,
            [
                ("前文".into(), None),
                ("中文 内容".into(), Some(Align::End)),
                ("后文".into(), None)
            ]
        );
    }

    #[test]
    fn italic_preserves_existing_bold_and_toggles_independently() {
        let mut source = "**中文**".to_owned();
        let edit = format_edit(
            &source,
            2..source.len() - 2,
            Format::Inline("*", "*", "文字"),
        );
        source.replace_range(edit.range, &edit.text);
        assert_eq!(source, "***中文***");
        let edit = format_edit(&source, edit.selection, Format::Inline("*", "*", "文字"));
        source.replace_range(edit.range, &edit.text);
        assert_eq!(source, "**中文**");
    }

    #[test]
    fn alignment_on_empty_document_selects_a_valid_insertion_point() {
        let edit = format_edit("", 0..0, Format::Align("center"));
        assert_eq!(&edit.text[edit.selection], "");
    }

    #[test]
    fn alignment_replaces_existing_wrappers_when_selecting_multiple_blocks() {
        let source = "<div align=\"center\">\n\n中文\n\n</div>\n\n普通段落\n";
        let edit = format_edit(source, 0..source.len(), Format::Align("right"));
        let alignments = parse(&edit.text)
            .into_iter()
            .filter_map(|part| match part {
                Part::Text(block) => block.align,
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(alignments, [Align::End, Align::End]);
    }

    #[test]
    fn alignment_preserves_html_examples_inside_code_blocks() {
        let source = "```html\n<div align=\"center\">\n\n示例\n\n</div>\n```";
        let edit = format_edit(source, 0..source.len(), Format::Align("right"));
        assert_eq!(&edit.text[edit.selection], source);
    }

    #[test]
    fn line_formatting_excludes_a_line_selected_only_at_its_start() {
        let source = "苹果\n香蕉\n梨";
        let edit = format_edit(source, 0.."苹果\n香蕉\n".len(), Format::List("1. "));
        let mut result = source.to_owned();
        result.replace_range(edit.range, &edit.text);
        assert_eq!(result, "1. 苹果\n2. 香蕉\n梨");
    }

    #[test]
    fn visual_serialisation_preserves_nested_and_adjacent_inline_styles() {
        for source in [
            "a*b*c",
            "**A*B*C**",
            "**粗体**_斜体_~~删除~~",
            "[**中文**](https://example.com) `a``b`",
            "文字 \\* 字符 &amp; 结束",
        ] {
            let original = parse(source);
            let Part::Text(block) = &original[0] else {
                panic!("expected text");
            };
            let rendered = inline_source(&block.spans, false);
            let parsed = parse(&rendered);
            let Part::Text(round_trip) = &parsed[0] else {
                panic!("expected text");
            };
            let styles = |spans: &[Span]| {
                spans
                    .iter()
                    .flat_map(|span| {
                        span.text.chars().filter(|c| !c.is_whitespace()).map(|c| {
                            (
                                c,
                                span.strong,
                                span.italic,
                                span.strike,
                                span.code,
                                span.link.clone(),
                            )
                        })
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                styles(&round_trip.spans),
                styles(&block.spans),
                "{source} -> {rendered}"
            );
        }
    }

    #[test]
    fn visual_inline_edit_keeps_the_surrounding_quote_and_code_fences() {
        for source in [
            "> 引用 **粗体**\n> 另一行\n\n后文",
            "```rust\nlet n = 1;\n```\n\n后文",
        ] {
            let mut edited = source.to_owned();
            let parts = parse(source);
            let Part::Text(block) = &parts[0] else {
                panic!("expected text");
            };
            let text = text_of(&block.spans);
            write_block(
                &mut edited,
                block,
                &replace_spans(block, text.len()..text.len(), "新增"),
            );
            let parsed = parse(&edited);
            assert!(
                matches!(&parsed[0], Part::Text(updated) if updated.quote == block.quote && updated.code == block.code && text_of(&updated.spans).contains("新增")),
                "{edited}"
            );
        }
    }
}
