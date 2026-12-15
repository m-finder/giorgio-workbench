use super::Span;
use cpui::{Align, CursorIcon, Font, FontSystem, Key, Rect, Sizing, TextDirection, Ui};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const CODE_PADDING: f32 = 6.0;

#[derive(Clone, Default)]
pub(super) struct Editor {
    pub(super) active: Option<usize>,
    pub(super) selection: Range<usize>,
    pub(super) focus_pending: bool,
    anchor: usize,
    caret: usize,
    vertical_x: Option<f32>,
    pending_enters: usize,
}

impl Editor {
    pub(super) fn select(&mut self, range: Range<usize>) {
        self.anchor = range.start;
        self.caret = range.end;
        self.selection = self.anchor.min(self.caret)..self.anchor.max(self.caret);
        self.vertical_x = None;
        self.focus_pending = true;
    }

    fn move_to(&mut self, caret: usize, extend: bool) {
        self.caret = caret;
        if !extend {
            self.anchor = caret;
        }
        self.selection = self.anchor.min(self.caret)..self.anchor.max(self.caret);
    }
}

pub(super) enum Action {
    Replace { range: Range<usize>, text: String },
    Undo,
    Redo,
    Previous,
    Next,
    BackspaceStart,
    DeleteEnd,
    PasteImage(crate::ImageSource),
}

struct Piece {
    range: Range<usize>,
    x: f32,
    row: usize,
    width: f32,
    font: Font,
    span: usize,
}

struct Line {
    range: Range<usize>,
    width: f32,
    x: f32,
}

struct Layout {
    pieces: Vec<Piece>,
    lines: Vec<Line>,
    line_height: f32,
}

impl Layout {
    fn new(
        fonts: &FontSystem,
        spans: &[Span],
        size: f32,
        width: f32,
        align: Align,
        bold: bool,
    ) -> Self {
        let mut layout = Self {
            pieces: Vec::new(),
            lines: vec![Line {
                range: 0..0,
                width: 0.0,
                x: 0.0,
            }],
            line_height: (size * 1.5).ceil(),
        };
        let mut offset = 0;
        for (index, span) in spans.iter().enumerate() {
            let padding = if span.code { CODE_PADDING } else { 0.0 };
            let mut font = if span.code || span.syntax.is_some() {
                Font::mono(size)
            } else {
                Font::ui(size)
            };
            if span.strong || bold {
                font = font.bold();
            }
            if span.italic {
                font = font.italic();
            }
            for segment in span.text.split_inclusive('\n') {
                let body = segment.strip_suffix('\n').unwrap_or(segment);
                let mut clusters = Vec::new();
                fonts.clusters(font, body, TextDirection::Ltr, |cluster| {
                    clusters.push(cluster)
                });
                let inline_width = if span.code {
                    clusters.iter().map(|cluster| cluster.width).sum::<f32>() + 2.0 * padding
                } else {
                    0.0
                };
                for cluster in clusters {
                    let range = offset + cluster.range.start..offset + cluster.range.end;
                    let row = layout.lines.len() - 1;
                    let needed = if cluster.range.start == 0 && inline_width <= width && span.code {
                        inline_width
                    } else if cluster.range.start == 0 {
                        cluster.width + 2.0 * padding
                    } else {
                        cluster.width
                    };
                    if layout.lines[row].width > 0.0 && layout.lines[row].width + needed > width {
                        layout.lines.push(Line {
                            range: range.start..range.start,
                            width: 0.0,
                            x: 0.0,
                        });
                    }
                    let row = layout.lines.len() - 1;
                    let line = &mut layout.lines[row];
                    line.range.end = range.end;
                    if let Some(piece) = layout.pieces.last_mut().filter(|piece| {
                        piece.row == row && piece.span == index
                    }) {
                        piece.range.end = range.end;
                        piece.width += cluster.width;
                    } else {
                        layout.pieces.push(Piece {
                            range,
                            x: line.width + padding,
                            row,
                            width: cluster.width,
                            font,
                            span: index,
                        });
                        line.width += 2.0 * padding;
                    }
                    line.width += cluster.width;
                }
                offset += segment.len();
                if segment.ends_with('\n') {
                    layout.lines.push(Line {
                        range: offset..offset,
                        width: 0.0,
                        x: 0.0,
                    });
                }
            }
        }
        for line in &mut layout.lines {
            line.x = match align {
                Align::Center => (width - line.width).max(0.0) / 2.0,
                Align::End => (width - line.width).max(0.0),
                _ => 0.0,
            };
        }
        layout
    }

    fn row(&self, caret: usize) -> usize {
        self.lines
            .iter()
            .rposition(|line| line.range.start <= caret)
            .unwrap_or(0)
    }

    fn caret(&self, fonts: &FontSystem, text: &str, caret: usize) -> (f32, f32) {
        let row = self.row(caret);
        let line = &self.lines[row];
        let x = self
            .pieces
            .iter()
            .find(|piece| {
                piece.row == row && piece.range.start <= caret && caret <= piece.range.end
            })
            .map_or(line.x, |piece| {
                line.x
                    + piece.x
                    + fonts.caret_x(
                        piece.font,
                        &text[piece.range.clone()],
                        TextDirection::Ltr,
                        caret
                            .saturating_sub(piece.range.start)
                            .min(piece.range.len()),
                    )
            });
        (x, row as f32 * self.line_height + 2.0)
    }

    fn hit(&self, fonts: &FontSystem, text: &str, x: f32, y: f32) -> usize {
        let row = ((y / self.line_height).floor().max(0.0) as usize).min(self.lines.len() - 1);
        let line = &self.lines[row];
        if x <= line.x {
            return line.range.start;
        }
        for piece in self.pieces.iter().filter(|piece| piece.row == row) {
            if x <= line.x + piece.x + piece.width {
                return piece.range.start
                    + fonts.index_at(
                        piece.font,
                        &text[piece.range.clone()],
                        TextDirection::Ltr,
                        (x - line.x - piece.x).max(0.0),
                    );
            }
        }
        line.range.end
    }
}

pub(super) fn show(
    ui: &mut Ui<'_>,
    editor: &mut Editor,
    block_id: Option<usize>,
    spans: &[Span],
    size: f32,
    align: Align,
    heading_bold: bool,
) -> Option<Action> {
    let text = super::text_of(spans);
    let editable = block_id.is_some();
    let id = block_id.unwrap_or_default();
    let width = ui.available_width().max(1.0);
    let fonts = ui.font_system().clone();
    let layout = Layout::new(&fonts, spans, size, width, align, heading_bold);
    if editor.active == Some(id) {
        editor.anchor = boundary(&text, editor.anchor);
        editor.caret = boundary(&text, editor.caret);
        editor.selection = editor.anchor.min(editor.caret)..editor.anchor.max(editor.caret);
    }
    let canvas = ui.canvas(
        Sizing::FILL,
        layout.lines.len() as f32 * layout.line_height + 4.0,
    );
    let canvas = if editable {
        canvas
            .ime()
            .aria_role(cpui::accesskit::Role::MultilineTextInput)
            .aria_label(format!("Markdown 内容 {}", id + 1))
    } else {
        canvas
            .keys(&[Key::SelectAll, Key::Copy])
            .aria_role(cpui::accesskit::Role::Label)
    };
    let response = canvas
        .aria_value(&text)
        .paint(|p| {
            let theme = *p.theme();
            let active = editor.active == Some(id) && (editable || p.response().focused());
            for piece in &layout.pieces {
                let span = &spans[piece.span];
                let x = layout.lines[piece.row].x + piece.x;
                let y = piece.row as f32 * layout.line_height + 2.0;
                if span.code {
                    let metrics = fonts.metrics(piece.font);
                    p.rounded(
                        Rect::new(
                            x - CODE_PADDING,
                            y - 2.0,
                            piece.width + 2.0 * CODE_PADDING,
                            (metrics.ascent + metrics.descent + 4.0).min(layout.line_height),
                        ),
                        theme.radius_sm,
                        theme
                            .surface
                            .mix(theme.success, if theme.is_dark() { 0.24 } else { 0.32 }),
                    );
                }
                if active
                    && editor.selection.start < piece.range.end
                    && editor.selection.end > piece.range.start
                {
                    let start = editor.selection.start.max(piece.range.start) - piece.range.start;
                    let end = editor.selection.end.min(piece.range.end) - piece.range.start;
                    fonts.selection_spans(
                        piece.font,
                        &text[piece.range.clone()],
                        TextDirection::Ltr,
                        start..end,
                        |left, right| {
                            p.rect(
                                Rect::new(x + left, y, right - left, layout.line_height),
                                theme.accent.alpha(0.22),
                            )
                        },
                    );
                }
                let color = if span.link.is_some() {
                    theme.accent
                } else {
                    span.syntax.unwrap_or(theme.foreground)
                };
                p.text(piece.font, (x, y), &text[piece.range.clone()], color);
                if span.strike {
                    p.line(
                        (x, y + size * 0.65),
                        (x + piece.width, y + size * 0.65),
                        1.0,
                        color,
                    );
                }
                if editable && span.link.is_some() {
                    p.line(
                        (x, y + size * 1.1),
                        (x + piece.width, y + size * 1.1),
                        1.0,
                        color,
                    );
                }
            }
            if editable && active && p.response().focused() {
                let (x, y) = layout.caret(&fonts, &text, editor.caret);
                if let Some(ime) = p.ime().filter(|ime| !ime.preedit().is_empty()) {
                    let preedit = ime.preedit();
                    let font = Font::ui(size);
                    let width = fonts.measure(font, preedit);
                    p.rect(Rect::new(x, y, width, layout.line_height), theme.surface);
                    p.text(font, (x, y), preedit, theme.foreground);
                    p.line(
                        (x, y + size * 1.2),
                        (x + width, y + size * 1.2),
                        1.0,
                        theme.foreground,
                    );
                    let cursor = ime
                        .preedit_cursor()
                        .map_or(preedit.len(), |range| range.end);
                    let caret_x = x + fonts.caret_x(font, preedit, TextDirection::Ltr, cursor);
                    p.line(
                        (caret_x, y),
                        (caret_x, y + size * 1.2),
                        1.0,
                        theme.foreground,
                    );
                    p.ime_caret(Rect::new(caret_x, y, 1.0, layout.line_height));
                } else {
                    if editor.selection.is_empty() {
                        p.line((x, y), (x, y + size * 1.2), 1.0, theme.foreground);
                    }
                    p.ime_caret(Rect::new(x, y, 1.0, layout.line_height));
                }
            }
        });
    if editable && editor.active == Some(id) && editor.focus_pending {
        ui.focus(&response);
        editor.focus_pending = false;
        ui.request_repaint();
    }
    if response.hovered() || response.pressed() {
        ui.set_cursor(CursorIcon::Text);
    }
    if !editable {
        for piece in &layout.pieces {
            let span = &spans[piece.span];
            let Some(url) = &span.link else { continue };
            let pad = if span.code { CODE_PADDING } else { 0.0 };
            let x = layout.lines[piece.row].x + piece.x - pad;
            let y = piece.row as f32 * layout.line_height;
            ui.column().pl(x).pt(y).children(|ui| {
                let link = ui
                    .canvas(piece.width + 2.0 * pad, layout.line_height)
                    .keys(&[Key::Enter, Key::Space])
                    .aria_role(cpui::accesskit::Role::Link)
                    .aria_label(&span.text)
                    .paint(|p| {
                        if p.response().hovered() {
                            let line = size * 1.1 + 2.0;
                            p.line((pad, line), (pad + piece.width, line), 1.0, p.theme().accent);
                        }
                    });
                if link.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if link.clicked()
                    || ui.key_pressed_on(&link, Key::Enter)
                    || ui.key_pressed_on(&link, Key::Space)
                {
                    super::open_link(url);
                }
            });
        }
    }
    if response.pressed() && ui.input().pressed {
        editor.active = Some(id);
        if let Some((x, y)) = ui.pointer() {
            let rect = response.rect();
            editor.move_to(
                layout.hit(&fonts, &text, x - rect.x, y - rect.y),
                ui.input().shift,
            );
            editor.vertical_x = None;
        }
        ui.focus(&response);
        ui.request_repaint();
    } else if editor.active == Some(id) && response.pressed() && ui.input().down {
        if let Some((x, y)) = ui.pointer() {
            let rect = response.rect();
            editor.move_to(layout.hit(&fonts, &text, x - rect.x, y - rect.y), true);
            ui.request_repaint();
        }
    }
    if response.double_clicked() {
        let word = text
            .split_word_bound_indices()
            .find(|(start, word)| *start <= editor.caret && editor.caret < *start + word.len());
        if let Some((start, word)) = word {
            editor.select(start..start + word.len());
        }
    } else if response.clicks() >= 3 {
        editor.select(0..text.len());
    }
    if !response.focused() || (editor.focus_pending && editor.active != Some(id)) {
        return None;
    }
    if !ui.input().keys.is_empty() || !ui.input().text.is_empty() {
        ui.request_repaint();
    }
    if editor.active != Some(id) {
        editor.active = Some(id);
        editor.move_to(0, false);
    }
    if ui.key_pressed_on(&response, Key::SelectAll) {
        editor.anchor = 0;
        editor.move_to(text.len(), true);
        editor.vertical_x = None;
        ui.request_repaint();
    }
    let cut = editable && ui.key_pressed_on(&response, Key::Cut);
    if (ui.key_pressed_on(&response, Key::Copy) || cut) && !editor.selection.is_empty() {
        ui.copy_text(&text[editor.selection.clone()]);
        if cut {
            let range = editor.selection.clone();
            editor.move_to(range.start, false);
            return Some(Action::Replace {
                range,
                text: String::new(),
            });
        }
    }
    if !editable {
        return None;
    }
    if ui.key_pressed_on(&response, Key::Undo) {
        return Some(Action::Undo);
    }
    if ui.key_pressed_on(&response, Key::Redo) {
        return Some(Action::Redo);
    }
    let shift = ui.input().shift;
    for key in [
        Key::Left,
        Key::Right,
        Key::WordLeft,
        Key::WordRight,
        Key::Up,
        Key::Down,
        Key::Home,
        Key::End,
    ] {
        if !ui.key_pressed_on(&response, key) {
            continue;
        }
        let row = layout.row(editor.caret);
        let caret = match key {
            Key::Left if !shift && !editor.selection.is_empty() => editor.selection.start,
            Key::Right if !shift && !editor.selection.is_empty() => editor.selection.end,
            Key::Left if editor.caret == 0 => return Some(Action::Previous),
            Key::Right if editor.caret == text.len() => return Some(Action::Next),
            Key::Left => previous(&text, editor.caret),
            Key::Right => next(&text, editor.caret),
            Key::WordLeft => text[..editor.caret]
                .split_word_bound_indices()
                .rev()
                .find(|(_, word)| !word.trim().is_empty())
                .map_or(0, |(start, _)| start),
            Key::WordRight => text[editor.caret..]
                .split_word_bound_indices()
                .find(|(_, word)| !word.trim().is_empty())
                .map_or(text.len(), |(start, word)| {
                    editor.caret + start + word.len()
                }),
            Key::Home => layout.lines[row].range.start,
            Key::End => layout.lines[row].range.end,
            Key::Up if row == 0 => return Some(Action::Previous),
            Key::Down if row + 1 == layout.lines.len() => return Some(Action::Next),
            Key::Up | Key::Down => {
                let (x, _) = layout.caret(&fonts, &text, editor.caret);
                let x = *editor.vertical_x.get_or_insert(x);
                let row = if key == Key::Up { row - 1 } else { row + 1 };
                layout.hit(&fonts, &text, x, row as f32 * layout.line_height + 2.0)
            }
            _ => editor.caret,
        };
        if !matches!(key, Key::Up | Key::Down) {
            editor.vertical_x = None;
        }
        editor.move_to(caret, shift);
        ui.request_repaint();
    }
    if ui.ime_on(&response).is_some_and(|ime| ime.pasted()) {
        if let Some(image) = crate::pasted_image(ui) {
            return Some(Action::PasteImage(image));
        }
    }
    if let Some(typed) = ui
        .ime_on(&response)
        .map(|ime| ime.text())
        .filter(|text| !text.is_empty())
    {
        let typed = typed.to_owned();
        let range = editor.selection.clone();
        editor.move_to(range.start + typed.len(), false);
        editor.vertical_x = None;
        return Some(Action::Replace { range, text: typed });
    }
    if ui.key_pressed_on(&response, Key::Enter) {
        editor.pending_enters = editor.pending_enters.saturating_add(
            ui.input()
                .keys
                .iter()
                .filter(|&&key| key == Key::Enter)
                .count(),
        );
    }
    if editor.pending_enters > 0 {
        editor.pending_enters -= 1;
        let range = editor.selection.clone();
        editor.move_to(range.start + 1, false);
        editor.vertical_x = None;
        ui.request_repaint();
        return Some(Action::Replace {
            range,
            text: "\n".into(),
        });
    }
    for key in [Key::Backspace, Key::Delete] {
        if !ui.key_pressed_on(&response, key) {
            continue;
        }
        let range = if !editor.selection.is_empty() {
            editor.selection.clone()
        } else if key == Key::Backspace {
            if editor.caret == 0 {
                return Some(Action::BackspaceStart);
            }
            previous(&text, editor.caret)..editor.caret
        } else {
            if editor.caret == text.len() {
                return Some(Action::DeleteEnd);
            }
            editor.caret..next(&text, editor.caret)
        };
        editor.move_to(range.start, false);
        editor.vertical_x = None;
        return Some(Action::Replace {
            range,
            text: String::new(),
        });
    }
    if ui.key_pressed(Key::Escape) {
        ui.clear_focus();
    }
    None
}

fn boundary(text: &str, mut offset: usize) -> usize {
    offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn previous(text: &str, caret: usize) -> usize {
    text[..caret]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(start, _)| start)
}

fn next(text: &str, caret: usize) -> usize {
    text[caret..]
        .graphemes(true)
        .next()
        .map_or(text.len(), |grapheme| caret + grapheme.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Document {
        editor: Editor,
        spans: Vec<Span>,
    }

    impl cpui::App for Document {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().fill().children(|ui| {
                if let Some(Action::Replace { range, text }) = show(
                    ui,
                    &mut self.editor,
                    Some(0),
                    &self.spans,
                    18.0,
                    Align::Start,
                    false,
                ) {
                    self.spans[0].text.replace_range(range, &text);
                }
            });
        }
    }

    struct Session {
        context: cpui::Context,
        target: cpui::Offscreen,
        document: Document,
    }

    impl Session {
        fn new(text: &str) -> Self {
            let mut session = Self {
                context: cpui::Context::new(cpui::Theme::light()),
                target: cpui::Offscreen::new(320.0, 240.0, 1.0).unwrap(),
                document: Document {
                    editor: Editor::default(),
                    spans: vec![Span {
                        text: text.into(),
                        strong: true,
                        ..Span::default()
                    }],
                },
            };
            session.frame();
            session.frame();
            session.context.input.pointer = Some((5.0, 10.0));
            session.context.input.pressed = true;
            session.context.input.down = true;
            session.frame();
            session.context.input.down = false;
            session.context.input.released = true;
            session.frame();
            session
        }

        fn frame(&mut self) {
            self.context.frame(&mut self.target, &mut self.document);
        }

        fn key(&mut self, key: Key) {
            self.context.input.keys.push(key);
            self.frame();
        }
    }

    #[test]
    fn rendered_content_accepts_chinese_text_after_selecting_all() {
        let mut session = Session::new("已有内容");
        session.key(Key::SelectAll);
        session.context.input.text = "直接编辑中文".into();
        session.frame();
        assert_eq!(session.document.spans[0].text, "直接编辑中文");
    }

    #[test]
    fn input_method_composition_is_only_saved_when_committed() {
        let mut session = Session::new("原文");
        session.key(Key::SelectAll);
        session.context.input.preedit = "zhongwen".into();
        session.context.input.preedit_cursor = Some((0, 8));
        session.frame();
        let composed = session.document.spans[0].text.clone();
        session.context.input.preedit.clear();
        session.context.input.preedit_cursor = None;
        session.context.input.text = "中文".into();
        session.context.input.keys.push(Key::Enter);
        session.frame();
        assert_eq!(
            (composed.as_str(), session.document.spans[0].text.as_str()),
            ("原文", "中文")
        );
    }

    #[test]
    fn backspace_removes_whole_emoji_and_combining_characters() {
        let mut session = Session::new("A👩‍💻e\u{301}中");
        session.key(Key::End);
        session.key(Key::Backspace);
        session.key(Key::Backspace);
        session.key(Key::Backspace);
        assert_eq!(session.document.spans[0].text, "A");
    }

    #[test]
    fn shift_arrow_selection_replaces_rendered_text_at_the_caret() {
        let mut session = Session::new("第一段");
        session.key(Key::Home);
        session.context.input.shift = true;
        session.key(Key::Right);
        session.context.input.shift = false;
        session.context.input.text = "新".into();
        session.frame();
        assert_eq!(session.document.spans[0].text, "新一段");
    }
}
