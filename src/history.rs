use crate::*;
use cpui::{IconName, Key, Ui};

const HISTORY_LIMIT: usize = 100;

struct Snapshot {
    document: Document,
    selected_node: Option<String>,
    selected_nodes: BTreeSet<String>,
    selected_canvas_edge: Option<String>,
    selected_canvas_strokes: BTreeSet<usize>,
    markdown_selection: markdown::HistorySelection,
}

#[derive(PartialEq)]
pub(crate) enum Edit {
    Text(String),
    Gesture,
}

#[derive(Default)]
pub(crate) struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    pub(crate) action: Option<bool>,
    pub(crate) edit: Option<Edit>,
    pub(crate) text_focused: bool,
    last_edit: Option<Edit>,
}

impl History {
    fn push(history: &mut Vec<Snapshot>, snapshot: Snapshot) {
        if history.len() == HISTORY_LIMIT {
            history.remove(0);
        }
        history.push(snapshot);
    }
}

impl App {
    fn document_snapshot(&self) -> Snapshot {
        Snapshot {
            document: Document {
                title: String::new(),
                ..self.document.clone()
            },
            selected_node: self.selected_node.clone(),
            selected_nodes: self.selected_nodes.clone(),
            selected_canvas_edge: self.view.drawing.selected_edge.clone(),
            selected_canvas_strokes: self.view.drawing.selected_strokes.clone(),
            markdown_selection: self.markdown_preview.history_selection(),
        }
    }

    pub(crate) fn history_actions(&mut self, ui: &mut Ui<'_>) {
        if self.document.kind == DocumentKind::MindMap {
            return;
        }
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
                        self.view.history.redo.is_empty()
                    } else {
                        self.view.history.undo.is_empty()
                    })
                    .clicked()
                {
                    self.view.history.action = Some(redo);
                }
            }
        });
    }

    pub(crate) fn render_with_history(&mut self, ui: &mut Ui<'_>) {
        if self.document.kind == DocumentKind::MindMap || self.image.is_some() {
            self.render(ui);
            return;
        }
        self.view.history.edit = None;
        self.view.history.text_focused = false;
        let undo_pressed = ui.input().keys.contains(&Key::Undo);
        let redo_pressed = ui.input().keys.contains(&Key::Redo);
        if ui.input().pressed
            || ui.input().secondary
            || ui.input().cancel
            || ui
                .input()
                .keys
                .iter()
                .any(|key| matches!(key, Key::Enter | Key::Tab | Key::Escape))
        {
            self.view.history.last_edit = None;
        }
        let path = self.path.clone();
        let mut before = self.document_snapshot();
        self.render(ui);
        if let Some(selection) = self.markdown_preview.history_before.take() {
            before.markdown_selection = selection;
        }
        if self.path != path || self.document.kind != before.document.kind || self.image.is_some() {
            return;
        }
        let title = std::mem::take(&mut self.document.title);
        let changed = self.document != before.document;
        if changed && self.view.history.text_focused && (undo_pressed || redo_pressed) {
            if undo_pressed {
                History::push(&mut self.view.history.redo, before);
                if let Some(index) = self
                    .view
                    .history
                    .undo
                    .iter()
                    .rposition(|snapshot| snapshot.document == self.document)
                {
                    self.view.history.undo.truncate(index);
                }
            } else {
                History::push(&mut self.view.history.undo, before);
                if let Some(index) = self
                    .view
                    .history
                    .redo
                    .iter()
                    .rposition(|snapshot| snapshot.document == self.document)
                {
                    self.view.history.redo.truncate(index);
                }
            }
            self.view.history.last_edit = None;
        } else if changed {
            let mut edit = self.view.history.edit.take();
            if edit.is_none()
                && (ui.input().down
                    || (ui.input().released
                        && self.view.history.last_edit == Some(Edit::Gesture)))
            {
                edit = Some(Edit::Gesture);
            }
            if edit.is_none() || self.view.history.last_edit != edit {
                History::push(&mut self.view.history.undo, before);
            } else if self
                .view
                .history
                .undo
                .last()
                .is_some_and(|snapshot| snapshot.document == self.document)
            {
                self.view.history.undo.pop();
                edit = None;
            }
            self.view.history.redo.clear();
            self.view.history.last_edit = edit;
        }
        self.document.title = title;
        if ui.input().released {
            self.view.history.last_edit = None;
        }
        let text_fallback =
            !changed && self.view.history.text_focused && ui.input().preedit.is_empty();
        if ui.key_pressed(Key::Undo) || (undo_pressed && text_fallback) {
            ui.take_key(Key::Undo);
            self.view.history.action = Some(false);
        } else if ui.key_pressed(Key::Redo) || (redo_pressed && text_fallback) {
            ui.take_key(Key::Redo);
            self.view.history.action = Some(true);
        }
        if let Some(redo) = self.view.history.action.take() {
            let history = if redo {
                &mut self.view.history.redo
            } else {
                &mut self.view.history.undo
            };
            if let Some(mut snapshot) = history.pop() {
                let current = self.document_snapshot();
                if redo {
                    History::push(&mut self.view.history.undo, current);
                } else {
                    History::push(&mut self.view.history.redo, current);
                }
                snapshot.document.title = std::mem::take(&mut self.document.title);
                self.document = snapshot.document;
                self.selected_node = snapshot.selected_node;
                self.selected_nodes = snapshot.selected_nodes;
                self.view.drawing.selected_edge = snapshot.selected_canvas_edge;
                self.view.drawing.selected_strokes = snapshot.selected_canvas_strokes;
                self.view.end_document_editing();
                ui.close_dialog("todo-column");
                ui.close_dialog("remove-todo-column");
                self.view.history.last_edit = None;
                ui.clear_focus();
                if self.document.kind == DocumentKind::Markdown {
                    self.markdown_preview.restore_history_selection(
                        snapshot.markdown_selection,
                        &self.document.markdown,
                    );
                }
                self.changed();
                ui.request_repaint();
            }
        }
    }
}
