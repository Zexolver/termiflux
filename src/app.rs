//! The screens and what keys do on them.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};

use serde_json::json;

use crate::chat::{self, Chat};
use crate::config::{Config, Pictures};
use crate::gateway;
use crate::model::Store;
use crate::net;
use crate::pictures::{Drawn, Support};
use crate::plugins::Plugins;
use crate::question::{self, Answer, Question};
use crate::session::Session;
use crate::settings::{CLIENT_SETTINGS, Outcome, Setting, Settings};
use crate::shortcut;
use crate::signin::{self, Progress};

enum Screen {
    /// First run: the client's questions, one after another.
    Setup {
        step: usize,
        question: Question,
    },
    SignIn(SignIn),
    Home,
    Settings(Box<Settings>),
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
    /// The chat screen, once signed in (or in the demo).
    chat: Option<Chat>,
    /// What requests made for the chat screen answered.
    done: Option<std::sync::mpsc::Receiver<net::Done>>,
    pub support: Support,
    pub plugins: Plugins,
    screen: Screen,
    /// The sample picture, drawn the way last shown (it costs a moment to make).
    sample: Option<(usize, Drawn)>,
    /// Said at the bottom until the next key.
    message: Option<String>,
    pub quit: bool,
}

impl App {
    pub fn new(config: Config, support: Support, setup: bool) -> App {
        let demo = std::env::var_os("TERMIFLUX_DEMO").is_some_and(|v| !v.is_empty());
        let session = if demo { None } else { Session::load() };
        let screen = if setup || !config.set_up {
            Screen::Setup { step: 0, question: question_for(Setting::Pictures, &config, &support) }
        } else if session.is_some() || demo {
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
            chat: demo.then(|| {
                let mut chat = Chat::new(crate::demo::store(), None, None);
                chat.known_picture(crate::demo::PICTURE, crate::pictures::sample());
                chat
            }),
            done: None,
            support,
            plugins: Plugins::load(crate::config::dir().as_deref()),
            screen,
            sample: None,
            message: None,
            quit: false,
        };
        if let Some(session) = session {
            app.signed_in(session);
        }
        // (The demo is ready at once.)
        if let Some(chat) = &app.chat {
            let ready = json!({ "me": chat.store.me, "presences": chat.store.presences_for_plugins() });
            app.plugins.event("ready", &ready);
        }
        app
    }

    /// Takes the session and connects to the gateway with it.
    fn signed_in(&mut self, session: Session) {
        let (tell, live) = std::sync::mpsc::channel();
        let gateway = gateway::start(session.token.clone(), tell);
        self.live = Some(live);
        let (tell, done) = std::sync::mpsc::channel();
        self.chat = Some(Chat::new(Store::default(), Some(net::start(session.token.clone(), tell)), Some(gateway)));
        self.done = Some(done);
        self.connection = "Connecting…".into();
        self.session = Some(session);
    }

    fn signed_out(&mut self) {
        Session::forget();
        self.session = None;
        self.name = None;
        self.live = None; // (the gateway thread stops at its next event)
        self.chat = None;
        self.done = None;
        self.screen = Screen::SignIn(SignIn::default());
    }

    /// Where to go from setup or settings: home if signed in, else signing in.
    fn home(&self) -> Screen {
        if self.chat.is_some() { Screen::Home } else { Screen::SignIn(SignIn::default()) }
    }

    /// Takes in what work done off the screen's thread reports. True if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(event) = self.live.as_ref().and_then(|l| l.try_recv().ok()) {
            changed = true;
            match event {
                gateway::Event::Ready(data) => {
                    if let Some(chat) = &mut self.chat {
                        // (Plugins hear of it after the store has it; below.)
                        // (After a reconnect: what was open stays open, its messages fresh.)
                        let open = chat.open.clone();
                        chat.store.ready(&data);
                        chat.store.loaded.clear();
                        self.name = Some(chat.store.my_name.clone());
                        if let Some(open) = open {
                            chat.open_channel(&open);
                        }
                        let ready = json!({ "me": chat.store.me, "presences": chat.store.presences_for_plugins() });
                        self.plugins.event("ready", &ready);
                    }
                    self.connection = "Connected".into();
                }
                gateway::Event::Dispatch(name, data) => {
                    if let Some(chat) = &mut self.chat {
                        chat.store.event(&name, &data);
                        chat.after_change();
                        self.tell_plugins(&name, &data);
                    }
                }
                gateway::Event::Lost(why) => self.connection = format!("Connection lost ({why}); trying again…"),
                gateway::Event::SignedOut => {
                    self.message = Some("Fluxer doesn't accept this session any more: sign in again.".into());
                    self.signed_out();
                }
            }
        }
        while let Some(done) = self.done.as_ref().and_then(|d| d.try_recv().ok()) {
            changed = true;
            let Some(chat) = &mut self.chat else { continue };
            match done {
                net::Done::History(channel, Ok(list)) => {
                    chat.store.history(&channel, &list);
                    chat.after_change();
                }
                net::Done::Failed(why) => chat.notice = Some(why),
                net::Done::Updated(what, answer) => {
                    // Fluxer answers with the account or settings as they are now.
                    let target = if answer.get("status").is_some() || answer.get("custom_status").is_some() {
                        &mut chat.store.my_settings
                    } else {
                        &mut chat.store.me_user
                    };
                    if let (Some(into), Some(from)) = (target.as_object_mut(), answer.as_object()) {
                        for (k, v) in from {
                            into.insert(k.clone(), v.clone());
                        }
                    }
                    let note = format!("Changed {what}.");
                    match &mut self.screen {
                        Screen::Settings(settings) => settings.note = Some(note),
                        _ => chat.notice = Some(note),
                    }
                }
                net::Done::Profile(user, profile) => chat.profile(user, profile),
                net::Done::History(channel, Err(e)) => {
                    chat.store.loaded.remove(&channel);
                    chat.notice = Some(format!("Couldn't load the messages: {e}"));
                }
                net::Done::Sent { channel, nonce, error: Some(e) } => {
                    // The text goes back in the box, to send again.
                    let text = chat
                        .store
                        .messages
                        .get(&channel)
                        .and_then(|l| l.iter().find(|m| m.pending && m.nonce.as_deref() == Some(&nonce)))
                        .map(|m| m.content.clone());
                    chat.store.failed(&channel, &nonce);
                    if let Some(text) = text
                        && chat.composer.is_empty()
                    {
                        chat.composer = text;
                    }
                    chat.notice = Some(format!("Not sent: {e}"));
                }
                net::Done::Sent { .. } => {}
                net::Done::Picture(url, bytes) => chat.picture(url, bytes),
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

    /// Passes a gateway event on to the plugins that want it (as the extuxer API says), and
    /// rings the bell on a ping, if asked to.
    fn tell_plugins(&mut self, name: &str, data: &serde_json::Value) {
        let Some(chat) = &self.chat else { return };
        match name {
            "PRESENCE_UPDATE" => {
                let Some(user) = data["user"]["id"].as_str() else { return };
                let mobile = chat.store.presence.get(user).is_some_and(|p| p.mobile);
                let presence = crate::plugins::presence(user, chat.store.status_of(user), mobile);
                self.plugins.event("presence_update", &presence);
            }
            "MESSAGE_CREATE" => {
                let message = json!({
                    "id": data["id"], "channel_id": data["channel_id"],
                    "author_id": data["author"]["id"], "content": data["content"],
                });
                self.plugins.event("message_create", &json!({ "message": message }));
                let mine = data["author"]["id"].as_str() == Some(chat.store.me.as_str());
                let open = data["channel_id"].as_str() == chat.open.as_deref();
                let pings =
                    chat.store.channel(data["channel_id"].as_str().unwrap_or("")).is_some_and(|(_, g)| g.is_none())
                        || crate::model::message_for(data, &chat.store.me).is_some_and(|m| m.mentions_me);
                if self.config.client.bell && pings && !mine && !open {
                    use std::io::Write as _;
                    let _ = std::io::stdout().write_all(b"\x07");
                    let _ = std::io::stdout().flush();
                }
            }
            _ => {}
        }
        // Messages plugins asked to send (they had the permission).
        for (channel, content) in std::mem::take(&mut self.plugins.outbox) {
            if let Some(jobs) = &chat.jobs {
                let nonce = format!("{}", chrono::Utc::now().timestamp_millis());
                let _ = jobs.send(net::Job::Send { channel, content, nonce, reply: None });
            }
        }
        if self.plugins.log.len() > 500 {
            self.plugins.log.drain(..250);
        }
    }

    pub fn mouse(&mut self, mouse: crossterm::event::MouseEvent) {
        if let (Screen::Home, Some(chat)) = (&self.screen, &mut self.chat) {
            match chat.mouse(mouse) {
                chat::Wants::Settings => self.screen = Screen::Settings(Box::new(Settings::new())),
                chat::Wants::Quit => self.quit = true,
                chat::Wants::Nothing => {}
            }
        }
    }

    pub fn paste(&mut self, text: &str) {
        match (&mut self.screen, &mut self.chat) {
            (Screen::Home, Some(chat)) => chat.paste(text),
            (Screen::SignIn(form), _) if form.busy.is_none() => {
                let field = match (&form.ticket, form.field) {
                    (Some(_), _) => &mut form.code,
                    (None, 0) => &mut form.login,
                    (None, _) => &mut form.password,
                };
                field.push_str(text.trim());
            }
            _ => {}
        }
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
                    self.screen = Screen::Settings(Box::new(Settings::new()));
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
            Screen::Home => {
                let Some(chat) = &mut self.chat else { return };
                chat.notice = None;
                // Shift+O in the list: sign out on this device.
                if key.code == KeyCode::Char('O') && matches!(chat.focus, chat::Focus::Rail | chat::Focus::Channels) {
                    self.signed_out();
                    self.message = Some("Signed out on this device.".into());
                    return;
                }
                match chat.key(key, &self.config.client) {
                    chat::Wants::Nothing => {}
                    chat::Wants::Quit => self.quit = true,
                    chat::Wants::Settings => self.screen = Screen::Settings(Box::new(Settings::new())),
                }
            }
            Screen::Settings(settings) => {
                let store = self.chat.as_ref().map(|c| &c.store);
                match settings.key(key, &mut self.config, &self.support, &mut self.plugins, store) {
                    Outcome::Stay => {}
                    Outcome::Close => self.screen = self.home(),
                    Outcome::Client(setting, i) => {
                        self.apply(setting, i);
                        self.save();
                        if let (Screen::Settings(settings), Some(message)) = (&mut self.screen, self.message.take()) {
                            settings.note = Some(message);
                        }
                    }
                    Outcome::Update { path, body, what } => match self.chat.as_ref().and_then(|c| c.jobs.as_ref()) {
                        Some(jobs) => {
                            let _ = jobs.send(net::Job::Update { path, body, what });
                        }
                        None => settings.note = Some("The demo has no Fluxer account to change.".into()),
                    },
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
        // The chat has the whole screen; what the app has to say goes in its notice.
        if let (Screen::Home, Some(chat)) = (&self.screen, &mut self.chat) {
            if let Some(message) = self.message.take() {
                chat.notice = Some(message);
            }
            chat.connection =
                (self.connection != "Connected" && !self.connection.is_empty()).then(|| self.connection.clone());
            chat.draw(frame, frame.area(), &self.config.client, &self.support, &mut self.plugins);
            return;
        }
        if let Screen::Settings(settings) = &self.screen {
            let store = self.chat.as_ref().map(|c| &c.store);
            settings.draw(frame, &self.config, &self.support, &self.plugins, store, &mut self.sample);
            return;
        }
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
            Screen::Home => {}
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
            Screen::Settings(_) => {}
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

pub fn question_for(setting: Setting, config: &Config, support: &Support) -> Question {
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
