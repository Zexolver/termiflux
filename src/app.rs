//! The screens and what keys do on them.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};

use crate::config::{Config, Gifs, Pictures};
use crate::gateway;
use crate::pictures::{Drawn, Support};
use crate::question::{self, Answer, Question};
use crate::session::Session;
use crate::shortcut;
use crate::signin::{self, Progress};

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
    SignIn(SignIn),
    Home,
    Settings {
        row: usize,
        open: Option<Question>,
    },
}

/// The sign-in form.
#[derive(Default)]
struct SignIn {
    login: String,
    password: String,
    /// The authenticator app's code, once the account asked for one (with this ticket).
    code: String,
    ticket: Option<String>,
    /// Which field is being typed in: 0 the login, 1 the password (the code has its own form).
    field: usize,
    /// What is happening, while it does (signing in, the bot check).
    busy: Option<&'static str>,
}

pub struct App {
    pub config: Config,
    session: Option<Session>,
    /// Who is signed in, as their name.
    name: Option<String>,
    progress: (std::sync::mpsc::Sender<Progress>, std::sync::mpsc::Receiver<Progress>),
    /// Fluxer's live events, once connected (see [`gateway`]).
    live: Option<std::sync::mpsc::Receiver<gateway::Event>>,
    /// What the connection is doing, said on the home screen.
    connection: String,
    /// What READY brought: servers and direct-message channels, as (name, …) for now.
    servers: Vec<String>,
    dms: usize,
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
        let session = Session::load();
        let screen = if setup || !config.set_up {
            Screen::Setup { step: 0, question: question_for(Setting::Pictures, &config, &support) }
        } else if session.is_some() {
            Screen::Home
        } else {
            Screen::SignIn(SignIn::default())
        };
        let mut app = App {
            config,
            session: None,
            name: None,
            progress: std::sync::mpsc::channel(),
            live: None,
            connection: String::new(),
            servers: Vec::new(),
            dms: 0,
            support,
            screen,
            sample: None,
            message: None,
            quit: false,
        };
        if let Some(session) = session {
            app.signed_in(session);
        }
        app
    }

    /// Takes the session and connects to the gateway with it.
    fn signed_in(&mut self, session: Session) {
        let (tell, live) = std::sync::mpsc::channel();
        gateway::start(session.token.clone(), tell);
        self.live = Some(live);
        self.connection = "Connecting…".into();
        self.session = Some(session);
    }

    fn signed_out(&mut self) {
        Session::forget();
        self.session = None;
        self.name = None;
        self.live = None; // (the gateway thread stops at its next event)
        self.servers.clear();
        self.screen = Screen::SignIn(SignIn::default());
    }

    /// Where to go from setup or settings: home if signed in, else signing in.
    fn home(&self) -> Screen {
        if self.session.is_some() { Screen::Home } else { Screen::SignIn(SignIn::default()) }
    }

    /// Takes in what work done off the screen's thread reports. True if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(event) = self.live.as_ref().and_then(|l| l.try_recv().ok()) {
            changed = true;
            match event {
                gateway::Event::Ready(data) => {
                    let text = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned);
                    self.name = text(&data["user"], "global_name").or_else(|| text(&data["user"], "username"));
                    self.servers = data["guilds"]
                        .as_array()
                        .map(|gs| {
                            gs.iter()
                                .filter_map(|g| text(&g["properties"], "name").or_else(|| text(g, "name")))
                                .collect()
                        })
                        .unwrap_or_default();
                    self.dms = data["private_channels"].as_array().map_or(0, Vec::len);
                    self.connection = "Connected".into();
                }
                gateway::Event::Dispatch(..) => {}
                gateway::Event::Lost(why) => self.connection = format!("Connection lost ({why}); trying again…"),
                gateway::Event::SignedOut => {
                    self.message = Some("Fluxer doesn't accept this session any more: sign in again.".into());
                    self.signed_out();
                }
            }
        }
        while let Ok(progress) = self.progress.1.try_recv() {
            changed = true;
            let Screen::SignIn(form) = &mut self.screen else { continue };
            match progress {
                Progress::Checking => form.busy = Some("Passing Fluxer's bot check (a few seconds)…"),
                Progress::NeedsCode { ticket } => {
                    form.busy = None;
                    form.ticket = Some(ticket);
                    form.code.clear();
                }
                Progress::Failed(why) => {
                    form.busy = None;
                    self.message = Some(why);
                }
                Progress::Done { session, name } => {
                    if let Err(e) = session.save() {
                        self.message = Some(format!("Signed in, but couldn't keep the session: {e}"));
                    } else {
                        self.message = Some(format!("Signed in as {name}."));
                    }
                    self.signed_in(session);
                    self.name = Some(name);
                    self.screen = Screen::Home;
                }
            }
        }
        changed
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
                            self.screen = self.home();
                            self.message
                                .get_or_insert_with(|| "All set. Change these any time in Settings (s).".into());
                        }
                    }
                }
            },
            Screen::SignIn(form) => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                if ctrl && key.code == KeyCode::Char('s') {
                    self.screen = Screen::Settings { row: 0, open: None };
                    return;
                }
                if form.busy.is_some() {
                    return;
                }
                let text = match (&form.ticket, form.field) {
                    (Some(_), _) => &mut form.code,
                    (None, 0) => &mut form.login,
                    (None, _) => &mut form.password,
                };
                match key.code {
                    KeyCode::Char(c) if !ctrl => text.push(c),
                    KeyCode::Backspace => {
                        text.pop();
                    }
                    KeyCode::Tab | KeyCode::Down | KeyCode::Up | KeyCode::BackTab => form.field = 1 - form.field,
                    KeyCode::Esc if form.ticket.is_some() => {
                        form.ticket = None;
                        form.code.clear();
                    }
                    KeyCode::Enter => {
                        if let Some(ticket) = &form.ticket {
                            if !form.code.trim().is_empty() {
                                form.busy = Some("Checking the code…");
                                signin::code(ticket.clone(), form.code.clone(), self.progress.0.clone());
                            }
                        } else if form.field == 0 || form.password.is_empty() {
                            form.field = 1;
                        } else if form.login.trim().is_empty() {
                            form.field = 0;
                        } else {
                            form.busy = Some("Signing in…");
                            signin::start(form.login.trim().to_owned(), form.password.clone(), self.progress.0.clone());
                        }
                    }
                    _ => {}
                }
            }
            Screen::Home => match key.code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Char('s') => self.screen = Screen::Settings { row: 0, open: None },
                KeyCode::Char('o') => {
                    self.signed_out();
                    self.message = Some("Signed out on this device.".into());
                }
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
                    KeyCode::Esc | KeyCode::Char('q') => self.screen = self.home(),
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
        let [main, status] = Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).areas(frame.area());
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
                    Line::from(format!("Signed in as {}.", self.name.as_deref().unwrap_or("you"))),
                    Line::from(Span::styled(self.connection.clone(), Style::default().fg(Color::Gray))),
                    Line::default(),
                    Line::from(format!("{} servers, {} direct messages", self.servers.len(), self.dms)),
                    Line::from(Span::styled(
                        self.servers.iter().take(12).cloned().collect::<Vec<_>>().join(", "),
                        Style::default().fg(Color::Gray).add_modifier(Modifier::ITALIC),
                    )),
                    Line::default(),
                    Line::from("Browsing servers, channels and messages comes next."),
                    Line::default(),
                    Line::from(Span::styled("s  settings    o  sign out    q  quit", Style::default().fg(Color::Gray))),
                ];
                frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), centered(main, 80));
            }
            Screen::SignIn(form) => {
                let area = centered(main, 64);
                let block = Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(Span::styled(" Sign in to Fluxer ", Style::default().add_modifier(Modifier::BOLD)));
                let field = |label: &str, value: String, active: bool| {
                    let style = if active {
                        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    };
                    Line::from(vec![
                        Span::styled(format!("{} {label:<10}", if active { "▸" } else { " " }), style),
                        Span::raw(value),
                        Span::styled(if active { "▏" } else { "" }, Style::default().fg(Color::Cyan)),
                    ])
                };
                let mut lines = vec![Line::default()];
                if form.ticket.is_some() {
                    lines.push(Line::from("Your account asks for a code from your authenticator app."));
                    lines.push(Line::default());
                    lines.push(field("Code", form.code.clone(), true));
                } else {
                    lines.push(field("Email", form.login.clone(), form.field == 0));
                    lines.push(field("Password", "•".repeat(form.password.chars().count()), form.field == 1));
                }
                lines.push(Line::default());
                match form.busy {
                    Some(doing) => lines.push(Line::from(Span::styled(doing, Style::default().fg(Color::Yellow)))),
                    None => lines.push(Line::from(Span::styled(
                        if form.ticket.is_some() {
                            "Enter to send · Esc back · Ctrl+S settings · Ctrl+C quit"
                        } else {
                            "Tab next field · Enter sign in · Ctrl+S settings · Ctrl+C quit"
                        },
                        Style::default().fg(Color::DarkGray),
                    ))),
                }
                let height = lines.len() as u16 + 2;
                let area = Rect {
                    y: area.y + area.height.saturating_sub(height) / 3,
                    height: height.min(area.height),
                    ..area
                };
                frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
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
                Paragraph::new(Span::styled(message.clone(), Style::default().fg(Color::Yellow)))
                    .wrap(Wrap { trim: true }),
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
