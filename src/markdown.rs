//! Message text as the terminal shows it: Fluxer's markdown (bold, italic, underline,
//! strikethrough, code, spoilers, quotes), mentions and custom emoji by name.

use std::collections::HashMap;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Names for mentions: people and channels by id.
pub struct Names<'a> {
    pub users: &'a HashMap<String, String>,
    pub channels: &'a HashMap<String, String>,
}

/// `text` as lines of styled spans (before wrapping), mentions named from `names`.
pub fn render(text: &str, names: &Names, base: Style) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut in_code_block = false;
    for raw in text.split('\n') {
        if raw.trim_start().starts_with("```") {
            in_code_block = !in_code_block;
            // (The language name after the fence isn't shown.)
            continue;
        }
        if in_code_block {
            lines.push(Line::from(Span::styled(format!("  {raw}"), base.fg(Color::LightYellow))));
            continue;
        }
        let (quote, rest) = match raw.strip_prefix("> ") {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        let (heading, rest) = match rest.trim_start() {
            r if r.starts_with("# ") || r.starts_with("## ") || r.starts_with("### ") => {
                (true, r.trim_start_matches('#').trim_start())
            }
            _ => (false, rest),
        };
        let mut spans = Vec::new();
        if quote {
            spans.push(Span::styled("▌ ", base.fg(Color::DarkGray)));
        }
        let style = if heading { base.add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { base };
        spans.extend(inline(rest, names, style));
        lines.push(Line::from(spans));
    }
    lines
}

/// One line's inline formatting.
fn inline(text: &str, names: &Names, base: Style) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut style = base;
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |plain: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !plain.is_empty() {
            spans.push(Span::styled(std::mem::take(plain), style));
        }
    };
    let at = |i: usize, s: &str| chars[i..].iter().take(s.chars().count()).copied().eq(s.chars());
    while i < chars.len() {
        // Inline code: as it is, no formatting inside.
        if chars[i] == '`'
            && let Some(len) = chars[i + 1..].iter().position(|&c| c == '`')
        {
            flush(&mut plain, &mut spans, style);
            let code: String = chars[i + 1..i + 1 + len].iter().collect();
            spans.push(Span::styled(code, style.fg(Color::LightYellow)));
            i += len + 2;
            continue;
        }
        // Spoilers: hidden behind blocks.
        if at(i, "||")
            && let Some(len) = (i + 2..chars.len().saturating_sub(1)).position(|j| at(j, "||"))
        {
            flush(&mut plain, &mut spans, style);
            spans.push(Span::styled("█".repeat(len.max(3)), style.fg(Color::DarkGray)));
            i += len + 4;
            continue;
        }
        // Mentions and custom emoji.
        if chars[i] == '<'
            && let Some(len) = chars[i + 1..].iter().position(|&c| c == '>')
        {
            let inner: String = chars[i + 1..i + 1 + len].iter().collect();
            let shown = if let Some(id) = inner
                .strip_prefix("@!")
                .or_else(|| inner.strip_prefix('@'))
                .filter(|id| id.chars().all(|c| c.is_ascii_digit()))
            {
                Some((
                    format!("@{}", names.users.get(id).cloned().unwrap_or_else(|| "someone".into())),
                    Color::LightBlue,
                ))
            } else if let Some(id) = inner.strip_prefix("#").filter(|id| id.chars().all(|c| c.is_ascii_digit())) {
                Some((
                    format!("#{}", names.channels.get(id).cloned().unwrap_or_else(|| "channel".into())),
                    Color::LightBlue,
                ))
            } else if let Some(rest) = inner.strip_prefix("a:").or_else(|| inner.strip_prefix(':')) {
                rest.split(':').next().map(|name| (format!(":{name}:"), Color::LightMagenta))
            } else {
                None
            };
            if let Some((shown, color)) = shown {
                flush(&mut plain, &mut spans, style);
                spans.push(Span::styled(shown, style.fg(color)));
                i += len + 2;
                continue;
            }
        }
        // Emphasis markers turn their style on and off.
        let toggle = if at(i, "**") {
            Some((2, Modifier::BOLD))
        } else if at(i, "__") {
            Some((2, Modifier::UNDERLINED))
        } else if at(i, "~~") {
            Some((2, Modifier::CROSSED_OUT))
        } else if (chars[i] == '*' || chars[i] == '_') && closes(&chars, i) {
            Some((1, Modifier::ITALIC))
        } else {
            None
        };
        if let Some((len, modifier)) = toggle {
            flush(&mut plain, &mut spans, style);
            style = if style.add_modifier.contains(modifier) {
                style.remove_modifier(modifier)
            } else {
                style.add_modifier(modifier)
            };
            i += len;
            continue;
        }
        plain.push(chars[i]);
        i += 1;
    }
    flush(&mut plain, &mut spans, style);
    spans
}

/// Whether a single `*` or `_` at `i` is emphasis (it has a partner later on the line, and
/// isn't inside a word for `_`, as in snake_case).
fn closes(chars: &[char], i: usize) -> bool {
    let mark = chars[i];
    if mark == '_' && i > 0 && chars[i - 1].is_alphanumeric() && chars.get(i + 1).is_some_and(|c| c.is_alphanumeric()) {
        return false;
    }
    chars[i + 1..].contains(&mark) || chars[..i].contains(&mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<(String, Modifier)> {
        let mut users = HashMap::new();
        users.insert("42".to_owned(), "Ann".to_owned());
        let mut channels = HashMap::new();
        channels.insert("7".to_owned(), "help".to_owned());
        render(text, &Names { users: &users, channels: &channels }, Style::default())[0]
            .spans
            .iter()
            .map(|s| (s.content.to_string(), s.style.add_modifier))
            .collect()
    }

    #[test]
    fn markdown_becomes_terminal_styles() {
        assert_eq!(
            spans("a **b** c"),
            [("a ".into(), Modifier::empty()), ("b".into(), Modifier::BOLD), (" c".into(), Modifier::empty())]
        );
        assert_eq!(spans("*it*")[0], ("it".into(), Modifier::ITALIC));
        assert_eq!(spans("snake_case_name")[0].0, "snake_case_name");
        assert_eq!(spans("hi <@42>!")[1].0, "@Ann");
        assert_eq!(spans("see <#7>")[1].0, "#help");
        assert_eq!(spans("<:blob:123>")[0].0, ":blob:");
        assert_eq!(spans("`**not bold**`")[0], ("**not bold**".into(), Modifier::empty()));
        assert!(spans("||secret||")[0].0.chars().all(|c| c == '█'));
    }
}
