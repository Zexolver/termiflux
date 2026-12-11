//! A multiple-choice question on screen: the first-run setup asks them, and Settings asks
//! the same ones again.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};

use crate::config::{Gifs, Pictures};
use crate::pictures::{self, Drawn, Support};

pub struct Choice {
    pub label: String,
    pub detail: String,
    /// Said beside it, set apart (that the terminal can't do it, say).
    pub note: Option<String>,
}

pub struct Question {
    pub title: String,
    pub help: String,
    pub choices: Vec<Choice>,
    pub selected: usize,
    /// Shows the sample picture drawn the selected way (the pictures question).
    pub preview: bool,
}

pub enum Answer {
    /// Still being answered.
    Open,
    Chosen(usize),
    /// Esc: back out without changing anything.
    Cancelled,
}

impl Question {
    pub fn key(&mut self, key: KeyEvent) -> Answer {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(self.choices.len() - 1),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = self.choices.len() - 1,
            KeyCode::Enter | KeyCode::Char(' ') => return Answer::Chosen(self.selected),
            KeyCode::Esc => return Answer::Cancelled,
            KeyCode::Char(c) if c.is_ascii_digit() => {
                let n = c.to_digit(10).unwrap_or(0) as usize;
                if (1..=self.choices.len()).contains(&n) {
                    self.selected = n - 1;
                    return Answer::Chosen(self.selected);
                }
            }
            _ => {}
        }
        Answer::Open
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, support: &Support, sample: &mut Option<(usize, Drawn)>) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(format!(" {} ", self.title), Style::default().add_modifier(Modifier::BOLD)));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let [text, preview] = if self.preview && inner.width >= 60 {
            Layout::horizontal([Constraint::Min(30), Constraint::Length(30)]).areas(inner)
        } else {
            [inner, Rect::default()]
        };
        let mut lines = vec![Line::from(self.help.clone()), Line::default()];
        for (i, choice) in self.choices.iter().enumerate() {
            let chosen = i == self.selected;
            let mark = if chosen { "▸ " } else { "  " };
            let style =
                if chosen { Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD) } else { Style::default() };
            let mut spans = vec![Span::styled(format!("{mark}{}. {}", i + 1, choice.label), style)];
            if let Some(note) = &choice.note {
                spans.push(Span::styled(
                    format!("  ({note})"),
                    Style::default().fg(Color::Yellow).add_modifier(Modifier::ITALIC),
                ));
            }
            lines.push(Line::from(spans));
            lines.push(Line::from(Span::styled(
                format!("      {}", choice.detail),
                Style::default().fg(Color::Gray).add_modifier(Modifier::ITALIC),
            )));
        }
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "↑/↓ to choose, Enter to pick, Esc to go back",
            Style::default().fg(Color::DarkGray),
        )));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), text);
        if preview.width > 0 {
            let how = pictures_choice(self.selected);
            let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).title(" Looks like ");
            let area = block.inner(preview);
            frame.render_widget(block, preview);
            if sample.as_ref().is_none_or(|(at, _)| *at != self.selected) {
                let size = ratatui::layout::Size::new(area.width, area.height.min(14));
                *sample = Some((self.selected, pictures::prepare(&pictures::sample(), how, size, support)));
            }
            match (how, sample) {
                (Pictures::Off, _) => frame.render_widget(
                    Paragraph::new("🖼  https://fluxerusercontent.com/attachments/…/sunset.png")
                        .wrap(Wrap { trim: false }),
                    area,
                ),
                (_, Some((_, drawn))) => frame.render_widget(&*drawn, area),
                _ => {}
            }
        }
    }
}

/// The pictures question's choices, in order.
pub const PICTURES: [Pictures; 4] = [Pictures::Off, Pictures::Ascii, Pictures::Halfblocks, Pictures::Graphics];
pub const GIFS: [Gifs; 3] = [Gifs::Off, Gifs::Still, Gifs::Animated];

fn pictures_choice(i: usize) -> Pictures {
    PICTURES.get(i).copied().unwrap_or_default()
}

pub fn pictures(current: Pictures, support: &Support) -> Question {
    let graphics_note = match support.graphics_name() {
        Some(name) => format!("this terminal has {name}"),
        None => "this terminal has none: half-blocks are used instead".to_owned(),
    };
    Question {
        title: "Pictures".into(),
        help: "Should pictures in messages (images people send, avatars) be shown? Without them, a message with a picture shows its link, so you still see that something was sent.".into(),
        choices: vec![
            Choice { label: "Off".into(), detail: "Just the link. Lightest and fastest.".into(), note: None },
            Choice { label: "ASCII art".into(), detail: "Coloured characters. Works in every terminal.".into(), note: None },
            Choice { label: "Half-blocks".into(), detail: "Two coloured pixels per character cell: rough, but works in every terminal.".into(), note: None },
            Choice { label: "Terminal graphics".into(), detail: "Real pictures, where the terminal can show them (kitty, sixel, iTerm2).".into(), note: Some(graphics_note) },
        ],
        selected: PICTURES.iter().position(|&p| p == current).unwrap_or(0),
        preview: true,
    }
}

pub fn gifs(current: Gifs) -> Question {
    Question {
        title: "GIFs".into(),
        help: "And animated pictures (GIFs), drawn the way pictures are? Off shows their link.".into(),
        choices: vec![
            Choice { label: "Off".into(), detail: "Just the link.".into(), note: None },
            Choice { label: "Still".into(), detail: "Their first frame, not moving.".into(), note: None },
            Choice { label: "Animated".into(), detail: "Moving. Uses more of the processor.".into(), note: None },
        ],
        selected: GIFS.iter().position(|&g| g == current).unwrap_or(0),
        preview: false,
    }
}

pub fn shortcut(made: bool) -> Question {
    Question {
        title: "Shortcut".into(),
        help: "Also make a short command, `tif`, that starts termiflux?".into(),
        choices: vec![
            Choice {
                label: "Yes".into(),
                detail: "Put beside termiflux (or in ~/.local/bin on Linux and macOS).".into(),
                note: made.then(|| "already made".to_owned()),
            },
            Choice { label: "No".into(), detail: "Just `termiflux`.".into(), note: None },
        ],
        selected: 0,
        preview: false,
    }
}
