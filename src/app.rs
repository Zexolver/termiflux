//! The screens and what keys do on them.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};

use crate::config::{Config, Gifs, Pictures};
use crate::pictures::{Drawn, Support};
use crate::question::{self, Answer, Question};
use crate::shortcut;

/// One of the client's settings (Settings → Client), each asked as a [`Question`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Setting {
    Pictures,
    Gifs,
    Shortcut,
}

const CLIENT_SETTINGS: [Setting; 3] = [Setting::Pictures, Setting::Gifs, Setting::Shortcut];

enum Screen {
    /// First run: the client's questions, one after another.
    Setup {
        step: usize,
        question: Question,
    },
    Home,
    Settings {
        row: usize,
        open: Option<Question>,
    },
}

pub struct App {
    pub config: Config,
    pub support: Support,
    screen: Screen,
    /// The sample picture, drawn the way last shown (it costs a moment to make).
    sample: Option<(usize, Drawn)>,
    /// Said at the bottom until the next key.
    message: Option<String>,
    pub quit: bool,
}

impl App {
    pub fn new(config: Config, support: Support, setup: bool) -> App {
        let screen = if setup || !config.set_up {
            Screen::Setup { step: 0, question: question_for(Setting::Pictures, &config, &support) }
        } else {
            Screen::Home
        };
        App { config, support, screen, sample: None, message: None, quit: false }
    }

    pub fn key(&mut self, key: KeyEvent) {
        self.message = None;
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return;
        }
        match &mut self.screen {
            Screen::Setup { step, question } => match question.key(key) {
                Answer::Open => {}
                Answer::Cancelled if *step == 0 => self.quit = true,
                Answer::Cancelled => {
                    *step -= 1;
                    *question = question_for(CLIENT_SETTINGS[*step], &self.config, &self.support);
                }
                Answer::Chosen(i) => {
                    let setting = CLIENT_SETTINGS[*step];
                    let step = *step + 1;
                    self.apply(setting, i);
                    // GIFs only matter when pictures are shown.
                    let next = CLIENT_SETTINGS
                        .iter()
                        .enumerate()
                        .skip(step)
                        .find(|(_, s)| !(**s == Setting::Gifs && self.config.client.pictures == Pictures::Off));
                    match next {
                        Some((n, &s)) => {
                            self.screen =
                                Screen::Setup { step: n, question: question_for(s, &self.config, &self.support) }
                        }
                        None => {
                            self.config.set_up = true;
                            self.save();
                            self.screen = Screen::Home;
                            self.message
                                .get_or_insert_with(|| "All set. Change these any time in Settings (s).".into());
                        }
                    }
                }
            },
            Screen::Home => match key.code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Char('s') => self.screen = Screen::Settings { row: 0, open: None },
                _ => {}
            },
            Screen::Settings { row, open } => {
                if let Some(question) = open {
                    match question.key(key) {
                        Answer::Open => {}
                        Answer::Cancelled => *open = None,
                        Answer::Chosen(i) => {
                            let setting = CLIENT_SETTINGS[*row];
                            *open = None;
                            self.apply(setting, i);
                            self.save();
                        }
                    }
                    return;
                }
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.screen = Screen::Home,
                    KeyCode::Up | KeyCode::Char('k') => *row = row.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => *row = (*row + 1).min(CLIENT_SETTINGS.len() - 1),
                    KeyCode::Enter | KeyCode::Char(' ') => {
                        *open = Some(question_for(CLIENT_SETTINGS[*row], &self.config, &self.support));
                    }
                    _ => {}
                }
            }
        }
    }

    /// Takes answer `i` to the question about `setting`.
    fn apply(&mut self, setting: Setting, i: usize) {
        let client = &mut self.config.client;
        match setting {
            Setting::Pictures => client.pictures = question::PICTURES[i],
            Setting::Gifs => client.gifs = question::GIFS[i],
            Setting::Shortcut if i == 0 => match shortcut::make() {
                Ok(path) => {
                    self.message = Some(if shortcut::on_path(&path) {
                        format!("`tif` made: {}", path.display())
                    } else {
                        format!("`tif` made at {}, but that folder isn't on your PATH yet", path.display())
                    });
                    client.shortcut = Some(path);
                }
                Err(e) => self.message = Some(format!("Couldn't make `tif`: {e}")),
            },
            Setting::Shortcut => {
                if let Some(path) = client.shortcut.take() {
                    self.message = Some(match shortcut::remove(&path) {
                        Ok(()) => format!("`tif` removed ({})", path.display()),
                        Err(e) => e,
                    });
                }
            }
        }
    }

    fn save(&mut self) {
        if let Err(e) = self.config.save() {
            self.message = Some(format!("Couldn't save the settings: {e}"));
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let [main, status] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
        match &self.screen {
            Screen::Setup { step, question } => {
                let [head, body] = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).areas(main);
                let shown = CLIENT_SETTINGS.len();
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::from(Span::styled("Welcome to termiflux", Style::default().add_modifier(Modifier::BOLD))),
                        Line::from(Span::styled(
                            format!("A few questions about how it should work ({} of {shown}).", step + 1),
                            Style::default().fg(Color::Gray),
                        )),
                    ]),
                    head,
                );
                question.draw(frame, centered(body, 100), &self.support, &mut self.sample);
            }
            Screen::Home => {
                let lines = vec![
                    Line::from(Span::styled(
                        format!("termiflux {}", env!("CARGO_PKG_VERSION")),
                        Style::default().add_modifier(Modifier::BOLD),
                    )),
                    Line::default(),
                    Line::from("Signing in to Fluxer comes next: this build has the settings only."),
                    Line::default(),
                    Line::from(Span::styled("s  settings    q  quit", Style::default().fg(Color::Gray))),
                ];
                frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), centered(main, 80));
            }
            Screen::Settings { row, open } => {
                let [side, body] = Layout::horizontal([Constraint::Length(18), Constraint::Min(20)]).areas(main);
                let sections =
                    Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).title(" Settings ");
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        "▸ Client",
                        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                    )))
                    .block(sections),
                    side,
                );
                if let Some(question) = open {
                    question.draw(frame, body, &self.support, &mut self.sample);
                } else {
                    let client = &self.config.client;
                    let value = |s: Setting| match s {
                        Setting::Pictures => match client.pictures {
                            Pictures::Off => "off (links)".to_owned(),
                            Pictures::Ascii => "ASCII art".to_owned(),
                            Pictures::Halfblocks => "half-blocks".to_owned(),
                            Pictures::Graphics => match self.support.graphics_name() {
                                Some(name) => format!("terminal graphics ({name})"),
                                None => "terminal graphics (none here: half-blocks)".to_owned(),
                            },
                        },
                        Setting::Gifs => match client.gifs {
                            Gifs::Off => "off (links)",
                            Gifs::Still => "still",
                            Gifs::Animated => "animated",
                        }
                        .to_owned(),
                        Setting::Shortcut => match &client.shortcut {
                            Some(path) => format!("made ({})", path.display()),
                            None => "not made".to_owned(),
                        },
                    };
                    let name = |s: Setting| match s {
                        Setting::Pictures => "Pictures",
                        Setting::Gifs => "GIFs",
                        Setting::Shortcut => "`tif` shortcut",
                    };
                    let mut lines = vec![Line::default()];
                    for (i, &s) in CLIENT_SETTINGS.iter().enumerate() {
                        let chosen = i == *row;
                        let style = if chosen {
                            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        };
                        lines.push(Line::from(vec![
                            Span::styled(format!("{} {:<16}", if chosen { "▸" } else { " " }, name(s)), style),
                            Span::raw(value(s)),
                        ]));
                    }
                    lines.push(Line::default());
                    lines.push(Line::from(Span::styled(
                        "Enter to change, Esc to go back",
                        Style::default().fg(Color::DarkGray),
                    )));
                    let block =
                        Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).title(" Client ");
                    frame.render_widget(Paragraph::new(lines).block(block), body);
                }
            }
        }
        if let Some(message) = &self.message {
            frame.render_widget(
                Paragraph::new(Span::styled(message.clone(), Style::default().fg(Color::Yellow))),
                status,
            );
        }
    }
}

fn question_for(setting: Setting, config: &Config, support: &Support) -> Question {
    match setting {
        Setting::Pictures => question::pictures(config.client.pictures, support),
        Setting::Gifs => question::gifs(config.client.gifs),
        Setting::Shortcut => question::shortcut(config.client.shortcut.is_some()),
    }
}

/// `area`, at most `width` wide, in the middle.
fn centered(area: Rect, width: u16) -> Rect {
    let w = area.width.min(width);
    Rect { x: area.x + (area.width - w) / 2, width: w, ..area }
}
