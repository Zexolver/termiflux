//! Settings: **Client** (how termiflux works), **Fluxer** (your account's status and profile,
//! and how conversations look) and **Extuxer** (plugins).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::config::{Config, Gifs, Pictures};
use crate::model::Store;
use crate::pictures::{Drawn, Support};
use crate::plugins::{self, Plugins};
use crate::question::{Answer, Question};

const SECTIONS: [&str; 3] = ["Client", "Fluxer", "Extuxer"];

/// A row shown: its label, its value, and the value's colour.
type Row = (String, String, Option<Color>);

const BG: Color = Color::Rgb(38, 37, 44);
const SIDE: Color = Color::Rgb(30, 29, 35);
const PICKED: Color = Color::Rgb(64, 62, 74);
const TEXT: Color = Color::Rgb(222, 222, 230);
const MUTED: Color = Color::Rgb(148, 147, 160);
const FAINT: Color = Color::Rgb(100, 99, 112);
const ACCENT: Color = Color::Rgb(88, 101, 242);
const GOOD: Color = Color::Rgb(35, 165, 90);
const BAD: Color = Color::Rgb(218, 55, 60);

/// One of the client's settings (Settings → Client), each asked as a [`Question`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Setting {
    Pictures,
    Gifs,
    Shortcut,
}

pub const CLIENT_SETTINGS: [Setting; 3] = [Setting::Pictures, Setting::Gifs, Setting::Shortcut];

/// A text being written in settings, and what it is for.
#[derive(Clone, Debug, PartialEq)]
enum Field {
    CustomStatus,
    DisplayName,
    Pronouns,
    Bio,
    AddPlugin,
    /// A plugin's text setting: the plugin, its key.
    PluginText(usize, String),
}

enum Confirm {
    Remove(usize),
    Allow(usize),
}

/// What settings asks of the app after a key.
pub enum Outcome {
    Stay,
    Close,
    /// Answer `i` to a client question.
    Client(Setting, usize),
    /// Change your Fluxer account: PATCH `path` with `body`.
    Update {
        path: String,
        body: Value,
        what: String,
    },
}

pub struct Settings {
    section: usize,
    /// Moving between sections (not in one).
    sidebar: bool,
    row: usize,
    pub open: Option<Question>,
    input: Option<(Field, String)>,
    /// A plugin's own settings, shown.
    plugin: Option<usize>,
    confirm: Option<Confirm>,
    /// extuxer-plugins' latest release: (file, link).
    catalog: Option<Vec<(String, String)>>,
    pub note: Option<String>,
}

/// The rows of the Fluxer section.
const STATUSES: [(&str, &str); 4] =
    [("online", "Online"), ("idle", "Idle"), ("dnd", "Do not disturb"), ("invisible", "Invisible")];

impl Settings {
    pub fn new() -> Settings {
        Settings {
            section: 0,
            sidebar: true,
            row: 0,
            open: None,
            input: None,
            plugin: None,
            confirm: None,
            catalog: None,
            note: None,
        }
    }

    fn rows(&self, plugins: &Plugins) -> usize {
        match (self.section, self.plugin, &self.catalog) {
            (0, ..) => crate::settings::CLIENT_SETTINGS.len(),
            (1, ..) => 8,
            (2, Some(p), _) => plugins.list.get(p).map_or(0, |p| p.manifest.settings.len()),
            (2, None, Some(c)) => c.len(),
            _ => plugins.list.len() + 2,
        }
    }

    pub fn key(
        &mut self,
        key: KeyEvent,
        config: &mut Config,
        support: &Support,
        plugins: &mut Plugins,
        store: Option<&Store>,
    ) -> Outcome {
        self.note = None;
        // Writing a text.
        if let Some((field, text)) = &mut self.input {
            match key.code {
                KeyCode::Esc => self.input = None,
                KeyCode::Enter => {
                    let (field, text) = (field.clone(), text.trim().to_owned());
                    self.input = None;
                    return self.submit(field, text, plugins);
                }
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => text.clear(),
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => text.push(c),
                _ => {}
            }
            return Outcome::Stay;
        }
        if let Some(confirm) = self.confirm.take() {
            let yes = matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y'));
            match (confirm, yes) {
                (Confirm::Remove(at), true) => {
                    let name = plugins.list.get(at).map(|p| p.manifest.name.clone()).unwrap_or_default();
                    plugins.remove(at);
                    self.note = Some(format!("{name} removed."));
                }
                (Confirm::Allow(at), true) => plugins.set_enabled(at, true),
                _ => self.note = Some("Left as it was.".into()),
            }
            return Outcome::Stay;
        }
        if let Some(question) = &mut self.open {
            match question.key(key) {
                Answer::Open => {}
                Answer::Cancelled => self.open = None,
                Answer::Chosen(i) => {
                    self.open = None;
                    return Outcome::Client(CLIENT_SETTINGS[self.row], i);
                }
            }
            return Outcome::Stay;
        }
        let last = self.rows(plugins).saturating_sub(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') if self.sidebar => self.section = self.section.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') if self.sidebar => {
                self.section = (self.section + 1).min(SECTIONS.len() - 1)
            }
            KeyCode::Up | KeyCode::Char('k') => self.row = self.row.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.row = (self.row + 1).min(last),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab if self.sidebar => {
                self.sidebar = false;
                self.row = 0;
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') | KeyCode::BackTab if !self.sidebar => {
                if self.plugin.take().is_some() || self.catalog.take().is_some() {
                    self.row = 0;
                } else {
                    self.sidebar = true;
                }
            }
            KeyCode::Esc | KeyCode::Char('q') => return Outcome::Close,
            KeyCode::Enter | KeyCode::Char(' ') if self.sidebar => {
                self.sidebar = false;
                self.row = 0;
            }
            KeyCode::Enter | KeyCode::Char(' ') => return self.choose(config, support, plugins, store),
            KeyCode::Char('x') | KeyCode::Delete
                if self.section == 2 && self.plugin.is_none() && self.catalog.is_none() =>
            {
                if let Some(p) = plugins.list.get(self.row) {
                    self.note = Some(format!("Remove {}? y / n", p.manifest.name));
                    self.confirm = Some(Confirm::Remove(self.row));
                }
            }
            KeyCode::Char('o') | KeyCode::Right
                if self.section == 2
                    && self.plugin.is_none()
                    && self.catalog.is_none()
                    && self.row < plugins.list.len() =>
            {
                self.plugin = Some(self.row);
                self.row = 0;
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// Enter on a row.
    fn choose(
        &mut self,
        config: &mut Config,
        support: &Support,
        plugins: &mut Plugins,
        store: Option<&Store>,
    ) -> Outcome {
        match self.section {
            0 => self.open = Some(crate::app::question_for(CLIENT_SETTINGS[self.row], config, support)),
            1 => {
                let Some(store) = store else {
                    if self.row < 5 {
                        self.note = Some("Sign in first to change your Fluxer account.".into());
                        return Outcome::Stay;
                    }
                    return self.local(config);
                };
                let user = &store.me_user;
                let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
                match self.row {
                    0 => {
                        let now = store.my_settings["status"].as_str().unwrap_or("online");
                        let at = STATUSES.iter().position(|(s, _)| *s == now).unwrap_or(0);
                        let (next, label) = STATUSES[(at + 1) % STATUSES.len()];
                        return Outcome::Update {
                            path: "/users/@me/settings".into(),
                            body: json!({ "status": next }),
                            what: format!("your status to {label}"),
                        };
                    }
                    1 => self.input = Some((Field::CustomStatus, text(&store.my_settings["custom_status"]["text"]))),
                    2 => self.input = Some((Field::DisplayName, text(&user["global_name"]))),
                    3 => self.input = Some((Field::Pronouns, text(&user["pronouns"]))),
                    4 => self.input = Some((Field::Bio, text(&user["bio"]))),
                    _ => return self.local(config),
                }
            }
            _ => {
                if let Some(at) = self.plugin {
                    let Some(spec) = plugins.list.get(at).and_then(|p| p.manifest.settings.get(self.row)).cloned()
                    else {
                        return Outcome::Stay;
                    };
                    let now = plugins.setting(at, &spec.key);
                    match spec.kind.as_str() {
                        "bool" => plugins.set_setting(at, &spec.key, Value::Bool(now != Value::Bool(true))),
                        "choice" if !spec.choices.is_empty() => {
                            let i =
                                spec.choices.iter().position(|c| Some(c.as_str()) == now.as_str()).map_or(0, |i| i + 1);
                            plugins.set_setting(at, &spec.key, json!(spec.choices[i % spec.choices.len()]));
                        }
                        _ => {
                            self.input =
                                Some((Field::PluginText(at, spec.key.clone()), now.as_str().unwrap_or("").to_owned()))
                        }
                    }
                    return Outcome::Stay;
                }
                if let Some(catalog) = &self.catalog {
                    let Some((name, url)) = catalog.get(self.row).cloned() else { return Outcome::Stay };
                    self.note = Some(match plugins::download(&url).and_then(|b| plugins.install(&b)) {
                        Ok(id) => format!("{name} installed ({id}). Turn it on in the list."),
                        Err(e) => format!("Couldn't install {name}: {e}"),
                    });
                    self.catalog = None;
                    self.row = 0;
                    return Outcome::Stay;
                }
                let n = plugins.list.len();
                match self.row {
                    r if r < n => {
                        let on = plugins.list[r].running.is_some() || plugins.list[r].saved.enabled;
                        if on {
                            plugins.set_enabled(r, false);
                        } else {
                            let missing = plugins.missing_permissions(r);
                            if missing.is_empty() {
                                plugins.set_enabled(r, true);
                            } else {
                                self.note = Some(format!("It asks to: {}. Allow? y / n", missing.join(", ")));
                                self.confirm = Some(Confirm::Allow(r));
                            }
                        }
                        if let Some(trouble) = plugins.list.get(r).and_then(|p| p.trouble.clone()) {
                            self.note = Some(format!("It couldn't start: {trouble}"));
                        }
                    }
                    r if r == n => self.input = Some((Field::AddPlugin, String::new())),
                    _ => {
                        self.note = Some(match plugins::catalog() {
                            Ok(list) if !list.is_empty() => {
                                self.catalog = Some(list);
                                self.row = 0;
                                return Outcome::Stay;
                            }
                            Ok(_) => "extuxer-plugins has no plugins released yet.".into(),
                            Err(e) => format!("Couldn't reach extuxer-plugins: {e}"),
                        });
                    }
                }
            }
        }
        Outcome::Stay
    }

    /// The Fluxer section's rows kept here (not in your account).
    fn local(&mut self, config: &mut Config) -> Outcome {
        let client = &mut config.client;
        match self.row {
            5 => client.clock_24h = !client.clock_24h,
            6 => client.typing = !client.typing,
            7 => client.bell = !client.bell,
            _ => {}
        }
        let _ = config.save();
        Outcome::Stay
    }

    fn submit(&mut self, field: Field, text: String, plugins: &mut Plugins) -> Outcome {
        let update = |body: Value, what: &str| Outcome::Update { path: "/users/@me".into(), body, what: what.into() };
        let null_if_empty = |t: &str| if t.is_empty() { Value::Null } else { json!(t) };
        match field {
            Field::CustomStatus => Outcome::Update {
                path: "/users/@me/settings".into(),
                body: json!({ "custom_status": if text.is_empty() { Value::Null } else { json!({ "text": text }) } }),
                what: "your custom status".into(),
            },
            Field::DisplayName => update(json!({ "global_name": null_if_empty(&text) }), "your display name"),
            Field::Pronouns => update(json!({ "pronouns": null_if_empty(&text) }), "your pronouns"),
            Field::Bio => update(json!({ "bio": null_if_empty(&text) }), "your bio"),
            Field::PluginText(at, key) => {
                plugins.set_setting(at, &key, json!(text));
                Outcome::Stay
            }
            Field::AddPlugin => {
                if text.is_empty() {
                    return Outcome::Stay;
                }
                let bytes = if text.starts_with("http://") || text.starts_with("https://") {
                    plugins::download(&text)
                } else {
                    let path = match text.strip_prefix("~/") {
                        Some(rest) => {
                            directories::BaseDirs::new().map_or(text.clone().into(), |b| b.home_dir().join(rest))
                        }
                        None => std::path::PathBuf::from(&text),
                    };
                    std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
                };
                self.note = Some(match bytes.and_then(|b| plugins.install(&b)) {
                    Ok(id) => format!("Installed {id}. Turn it on with Enter."),
                    Err(e) => format!("Couldn't add it: {e}"),
                });
                Outcome::Stay
            }
        }
    }

    pub fn draw(
        &self,
        frame: &mut Frame,
        config: &Config,
        support: &Support,
        plugins: &Plugins,
        store: Option<&Store>,
        sample: &mut Option<(usize, Drawn)>,
    ) {
        let area = frame.area();
        frame.render_widget(Block::default().style(Style::default().bg(BG)), area);
        let [side, body] = Layout::horizontal([Constraint::Length(20), Constraint::Min(30)]).areas(area);
        frame.render_widget(Block::default().style(Style::default().bg(SIDE)), side);
        let mut lines = vec![
            Line::default(),
            Line::from(Span::styled("  SETTINGS", Style::default().fg(FAINT).add_modifier(Modifier::BOLD))),
        ];
        for (i, name) in SECTIONS.iter().enumerate() {
            let picked = i == self.section;
            let bg = if picked { PICKED } else { SIDE };
            let fg = if picked { TEXT } else { MUTED };
            let mark = if picked && self.sidebar { "▸" } else { " " };
            lines.push(Line::from(Span::styled(
                format!(" {mark} {name:<16}"),
                Style::default().fg(fg).bg(bg).add_modifier(if picked { Modifier::BOLD } else { Modifier::empty() }),
            )));
        }
        lines.push(Line::default());
        lines.push(Line::from(Span::styled("  Esc  back", Style::default().fg(FAINT))));
        frame.render_widget(Paragraph::new(lines), side);
        let body = Rect {
            x: body.x + 2,
            width: body.width.saturating_sub(4),
            y: body.y + 1,
            height: body.height.saturating_sub(1),
        };
        if let Some(question) = &self.open {
            question.draw(frame, body, support, sample);
            return;
        }
        let [content, foot] = Layout::vertical([Constraint::Min(3), Constraint::Length(3)]).areas(body);
        let width = content.width as usize;
        let (title, rows, help): (String, Vec<Row>, &str) = match self.section {
            0 => ("Client".into(), client_rows(config, support), "How termiflux itself works. Enter to change."),
            1 => (
                "Fluxer".into(),
                fluxer_rows(config, store),
                "Your account (sent to Fluxer) and how conversations look here. Enter to change.",
            ),
            _ => match (self.plugin, &self.catalog) {
                (Some(at), _) => {
                    let p = &plugins.list[at];
                    let rows = p
                        .manifest
                        .settings
                        .iter()
                        .map(|s| {
                            let value = plugins.setting(at, &s.key);
                            let shown = match &value {
                                Value::Bool(true) => "on".into(),
                                Value::Bool(false) => "off".into(),
                                Value::String(t) => t.clone(),
                                Value::Null => "—".into(),
                                other => other.to_string(),
                            };
                            (s.label.clone(), shown, None)
                        })
                        .collect();
                    (
                        format!("{} · settings", p.manifest.name),
                        rows,
                        "Enter to change (switches flip, choices go round, text to write). Esc back.",
                    )
                }
                (None, Some(catalog)) => (
                    "Get plugins (extuxer-plugins)".into(),
                    catalog.iter().map(|(name, _)| (name.clone(), "Enter to install".into(), None)).collect(),
                    "The plugins in the latest release of github.com/Zexolver/extuxer-plugins.",
                ),
                (None, None) => {
                    let mut rows: Vec<Row> = plugins
                        .list
                        .iter()
                        .map(|p| {
                            let (state, color) = match (&p.running, &p.trouble, p.saved.enabled) {
                                (Some(_), _, _) => ("● on", GOOD),
                                (None, Some(_), _) => ("✕ couldn't start", BAD),
                                _ => ("○ off", FAINT),
                            };
                            (format!("{} {}", p.manifest.name, p.manifest.version), state.to_owned(), Some(color))
                        })
                        .collect();
                    rows.push(("+ Add a plugin".into(), "from a file or a link".into(), None));
                    rows.push(("⇩ Get plugins".into(), "from extuxer-plugins".into(), None));
                    (
                        "Extuxer · plugins".into(),
                        rows,
                        "Enter turns a plugin on or off · → or o its settings · x removes it",
                    )
                }
            },
        };
        let mut lines = vec![
            Line::from(Span::styled(title, Style::default().fg(TEXT).add_modifier(Modifier::BOLD))),
            Line::from(Span::styled(help, Style::default().fg(MUTED))),
            Line::default(),
        ];
        let label_width = rows.iter().map(|r| r.0.width()).max().unwrap_or(10).clamp(10, width / 2);
        for (i, (label, value, color)) in rows.iter().enumerate() {
            let picked = !self.sidebar && i == self.row;
            let bg = if picked { PICKED } else { BG };
            let label = fit(label, label_width);
            let pad = " ".repeat(label_width.saturating_sub(label.width()) + 3);
            let value = fit(value, width.saturating_sub(label_width + 6));
            let fill = " ".repeat(width.saturating_sub(label_width + 5 + value.width()));
            lines.push(Line::from(vec![
                Span::styled(format!(" {} ", if picked { "▸" } else { " " }), Style::default().fg(ACCENT).bg(bg)),
                Span::styled(format!("{label}{pad}"), Style::default().fg(TEXT).bg(bg)),
                Span::styled(format!("{value}{fill}"), Style::default().fg(color.unwrap_or(MUTED)).bg(bg)),
            ]));
        }
        // What the picked plugin is.
        if self.section == 2
            && self.plugin.is_none()
            && self.catalog.is_none()
            && !self.sidebar
            && let Some(p) = plugins.list.get(self.row)
        {
            lines.push(Line::default());
            let m = &p.manifest;
            lines.push(Line::from(Span::styled(m.description.clone(), Style::default().fg(TEXT))));
            let by = if m.author.is_empty() { String::new() } else { format!("by {} · ", m.author) };
            let perms = if m.permissions.is_empty() {
                "needs no permissions".to_owned()
            } else {
                format!("may: {}", m.permissions.join(", "))
            };
            lines.push(Line::from(Span::styled(format!("{by}{} · {perms}", m.id), Style::default().fg(FAINT))));
            if let Some(trouble) = &p.trouble {
                lines.push(Line::from(Span::styled(trouble.clone(), Style::default().fg(BAD))));
            }
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), content);
        // Below: the text being written, or a note.
        let foot_lines = if let Some((field, text)) = &self.input {
            let label = match field {
                Field::CustomStatus => "Custom status (empty clears it)",
                Field::DisplayName => "Display name (empty: your username)",
                Field::Pronouns => "Pronouns",
                Field::Bio => "About me",
                Field::AddPlugin => "A plugin's file path or link (.wasm)",
                Field::PluginText(..) => "Text",
            };
            frame.set_cursor_position((foot.x + 2 + text.width() as u16, foot.y + 1));
            vec![
                Line::from(Span::styled(format!("{label} · Enter to save, Esc to cancel"), Style::default().fg(MUTED))),
                Line::from(Span::styled(format!("  {text}"), Style::default().fg(TEXT).bg(Color::Rgb(50, 49, 58)))),
            ]
        } else {
            self.note
                .iter()
                .map(|n| Line::from(Span::styled(n.clone(), Style::default().fg(Color::Rgb(240, 178, 50)))))
                .collect()
        };
        frame.render_widget(Paragraph::new(foot_lines).wrap(Wrap { trim: false }), foot);
    }
}

fn client_rows(config: &Config, support: &Support) -> Vec<Row> {
    let client = &config.client;
    CLIENT_SETTINGS
        .iter()
        .map(|s| match s {
            Setting::Pictures => (
                "Pictures".into(),
                match client.pictures {
                    Pictures::Off => "off (links)".to_owned(),
                    Pictures::Ascii => "ASCII art".to_owned(),
                    Pictures::Halfblocks => "half-blocks".to_owned(),
                    Pictures::Graphics => match support.graphics_name() {
                        Some(name) => format!("terminal graphics ({name})"),
                        None => "terminal graphics (none here: half-blocks)".to_owned(),
                    },
                },
                None,
            ),
            Setting::Gifs => (
                "GIFs".into(),
                match client.gifs {
                    Gifs::Off => "off (links)",
                    Gifs::Still => "still",
                    Gifs::Animated => "animated",
                }
                .into(),
                None,
            ),
            Setting::Shortcut => (
                "`tif` shortcut".into(),
                client.shortcut.as_ref().map_or("not made".into(), |p| format!("made ({})", p.display())),
                None,
            ),
        })
        .collect()
}

fn fluxer_rows(config: &Config, store: Option<&Store>) -> Vec<Row> {
    let get = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let (status, custom, name, pronouns, bio) = match store {
        Some(s) => (
            get(&s.my_settings["status"]).unwrap_or_else(|| "online".into()),
            get(&s.my_settings["custom_status"]["text"]),
            get(&s.me_user["global_name"]),
            get(&s.me_user["pronouns"]),
            get(&s.me_user["bio"]).map(|b| b.lines().next().unwrap_or("").to_owned()),
        ),
        None => ("—".into(), None, None, None, None),
    };
    let status_label = STATUSES.iter().find(|(s, _)| *s == status).map_or(status.clone(), |(_, l)| l.to_string());
    let none = || "—".to_owned();
    let on = |b: bool| if b { "on".to_owned() } else { "off".to_owned() };
    vec![
        ("Status".into(), format!("{status_label}  (Enter: next)"), None),
        ("Custom status".into(), custom.unwrap_or_else(none), None),
        ("Display name".into(), name.unwrap_or_else(none), None),
        ("Pronouns".into(), pronouns.unwrap_or_else(none), None),
        ("About me".into(), bio.unwrap_or_else(none), None),
        ("24-hour clock".into(), on(config.client.clock_24h), None),
        ("Show who's typing".into(), on(config.client.typing), None),
        ("Bell on pings".into(), on(config.client.bell), None),
    ]
}

fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) + 1 > width {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}
