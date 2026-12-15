use super::Span;
use cpui::Color;
use std::sync::LazyLock;
use syntect::{easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

pub(super) fn highlight(text: &str, language: &str, dark: bool) -> Vec<Span> {
    let plain = || {
        vec![Span {
            text: text.into(),
            syntax: Some(Color::hex(if dark { 0xc0c5ce } else { 0x323232 })),
            ..Span::default()
        }]
    };
    if text.is_empty() {
        return plain();
    }
    let syntax = match language {
        "" => SYNTAXES
            .find_syntax_by_first_line(text.lines().next().unwrap_or_default())
            .or_else(|| SYNTAXES.find_syntax_by_extension("sh")),
        "shell" => SYNTAXES.find_syntax_by_extension("sh"),
        tag => SYNTAXES.find_syntax_by_token(tag),
    };
    let Some(syntax) = syntax else {
        return plain();
    };
    let theme = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let mut highlighter = HighlightLines::new(syntax, &THEMES.themes[theme]);
    if language.eq_ignore_ascii_case("php")
        && !text.contains("<?")
        && highlighter.highlight_line("<?php\n", &SYNTAXES).is_err()
    {
        return plain();
    }
    let mut spans: Vec<Span> = Vec::new();
    for line in text.split_inclusive('\n') {
        let Ok(tokens) = highlighter.highlight_line(line, &SYNTAXES) else {
            return plain();
        };
        for (style, token) in tokens {
            let c = style.foreground;
            let syntax = Some(Color::hex(u32::from_be_bytes([0, c.r, c.g, c.b])));
            if let Some(last) = spans.last_mut().filter(|span| span.syntax == syntax) {
                last.text.push_str(token);
            } else {
                spans.push(Span {
                    text: token.into(),
                    syntax,
                    ..Span::default()
                });
            }
        }
    }
    spans
}
