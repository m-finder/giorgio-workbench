use crate::model::{Card, TodoColumn};

const COLOR_MARKER: &str = "<!-- workbench-color:";

pub(crate) struct Kanban {
    prefix: String,
    suffix: String,
    newline: &'static str,
    sections: Vec<(String, TodoColumn, String)>,
    pub columns: Vec<TodoColumn>,
    pub cards: Vec<Card>,
}

impl Kanban {
    pub fn parse(source: &str) -> Option<Self> {
        let mut lines = source.split_inclusive('\n');
        let first = lines.next()?;
        if first.trim_end() != "---" {
            return None;
        }
        let mut header_end = first.len();
        let mut is_board = false;
        let mut closed = false;
        for line in lines {
            header_end += line.len();
            if line.trim_end() == "---" {
                closed = true;
                break;
            }
            if let Some((key, value)) = line.split_once(':') {
                is_board |= key.trim() == "kanban-plugin"
                    && value.trim().trim_matches(['\'', '"']) == "board";
            }
        }
        if !is_board || !closed {
            return None;
        }
        let body_end = source[header_end..]
            .find("%% kanban:settings")
            .map_or(source.len(), |offset| header_end + offset);
        let mut headings = Vec::new();
        let mut offset = header_end;
        let mut separator = None;
        for line in source[header_end..body_end].split_inclusive('\n') {
            if let Some(title) = line.trim_end().strip_prefix("## ") {
                headings.push((
                    separator.take().unwrap_or(offset),
                    offset,
                    offset + line.len(),
                    title.to_owned(),
                ));
            } else if line.trim_end() == "***" {
                separator = Some(offset);
            }
            offset += line.len();
        }
        let mut columns = Vec::new();
        let mut cards = Vec::new();
        let mut sections = Vec::new();
        for (index, &(start, heading, content, ref title)) in headings.iter().enumerate() {
            let id = match title.as_str() {
                "待处理" => "todo".to_owned(),
                "处理中" => "in_progress".to_owned(),
                "已完成" => "done".to_owned(),
                _ => format!("obsidian-{index}"),
            };
            let id = if columns.iter().any(|column: &TodoColumn| column.id == id) {
                format!("obsidian-{index}")
            } else {
                id
            };
            let end = headings.get(index + 1).map_or(body_end, |next| next.0);
            let mut content = content;
            let color = source[content..end]
                .split_inclusive('\n')
                .next()
                .and_then(|line| {
                    let color = line
                        .trim_end_matches(['\r', '\n'])
                        .strip_prefix(COLOR_MARKER)?
                        .strip_suffix(" -->")?;
                    let hex = color.strip_prefix('#')?;
                    if !matches!(hex.len(), 6 | 8)
                        || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
                    {
                        return None;
                    }
                    content += line.len();
                    Some(color.to_owned())
                });
            let column = TodoColumn {
                id,
                title: title.clone(),
                color,
            };
            let mut card: Option<Card> = None;
            let mut position = content;
            let mut preamble_end = end;
            for line in source[content..end].split_inclusive('\n') {
                let line_start = position;
                position += line.len();
                let line = line.trim_end_matches(['\r', '\n']);
                if let Some((checked, text)) = line.strip_prefix("- [").and_then(|task| {
                    let (mark, text) = task.split_once(']')?;
                    match mark {
                        " " => Some((false, text.strip_prefix(' ').unwrap_or(text))),
                        "x" | "X" => Some((true, text.strip_prefix(' ').unwrap_or(text))),
                        _ => None,
                    }
                }) {
                    if preamble_end == end {
                        preamble_end = line_start;
                    }
                    if let Some(mut previous) = card.take() {
                        previous
                            .text
                            .truncate(previous.text.trim_end_matches('\n').len());
                        cards.push(previous);
                    }
                    card = Some(Card {
                        text: text.to_owned(),
                        column_id: column.id.clone(),
                        checked,
                    });
                } else if let Some(card) = &mut card {
                    card.text.push('\n');
                    card.text.push_str(line);
                }
            }
            if let Some(mut card) = card {
                card.text.truncate(card.text.trim_end_matches('\n').len());
                cards.push(card);
            }
            sections.push((
                source[start..heading].to_owned(),
                column.clone(),
                source[content..preamble_end].to_owned(),
            ));
            columns.push(column);
        }
        Some(Self {
            prefix: source[..headings.first().map_or(body_end, |heading| heading.0)].to_owned(),
            suffix: source[body_end..].to_owned(),
            newline: if source.contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            },
            sections,
            columns,
            cards,
        })
    }

    pub fn render(&self, columns: &[TodoColumn], cards: &[Card]) -> String {
        let mut source = self.prefix.clone();
        for column in columns {
            let section = self.sections.iter().find(|(_, old, _)| old.id == column.id);
            if let Some((separator, _, _)) = section {
                source.push_str(separator);
            }
            source.push_str("## ");
            source.push_str(&column.title);
            source.push_str(self.newline);
            if let Some(color) = &column.color {
                source.push_str(COLOR_MARKER);
                source.push_str(color);
                source.push_str(" -->");
                source.push_str(self.newline);
            }
            if let Some((_, _, preamble)) = section {
                source.push_str(preamble);
            } else {
                source.push_str(self.newline);
            }
            for card in cards.iter().filter(|card| card.column_id == column.id) {
                source.push_str(if card.checked { "- [x] " } else { "- [ ] " });
                for (index, line) in card.text.split('\n').enumerate() {
                    if index > 0 {
                        source.push_str(self.newline);
                        if !line.is_empty() && !line.starts_with([' ', '\t']) {
                            source.push('\t');
                        }
                    }
                    source.push_str(line.trim_end_matches('\r'));
                }
                source.push_str(self.newline);
            }
            source.push_str(self.newline);
        }
        source.push_str(&self.suffix);
        source
    }

    pub fn archive_column_id(&self) -> Option<&str> {
        self.sections
            .iter()
            .find(|(separator, _, _)| !separator.is_empty())
            .map(|(_, column, _)| column.id.as_str())
    }
}
