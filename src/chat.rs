//! The chat screen: servers (in their folders) and direct messages on the left, the open
//! channel's messages in the middle, and the box to write in below them.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::config::{Client, Gifs, Pictures};
use crate::markdown;
use crate::model::{Message, Store, kind};
use crate::net::Job;
use crate::pictures::{self, Drawn, Support};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    List,
    Messages,
    Composer,
}

/// One row of the list on the left.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Heading(&'static str),
    Dm(String),
    Folder(usize),
    Guild(String, u16),
    Category(String, u16),
    Channel(String, u16),
}

/// A picture of a message, once asked for.
enum Picture {
    Loading,
    Ready(image::DynamicImage),
    Failed,
}

/// What the screen asks of the app after a key (beyond its own changes).
pub enum Wants {
    Nothing,
    Settings,
    Quit,
}

pub struct Chat {
    pub store: Store,
    pub focus: Focus,
    /// The channel shown.
    pub open: Option<String>,
    selected: usize,
    /// Servers and folders opened in the list.
    expanded: HashSet<String>,
    show_dms: bool,
    pub composer: String,
    /// How many lines up from the newest message the view is.
    scroll: usize,
    /// For requests (history, sending, pictures); none in the demo.
    pub jobs: Option<Sender<Job>>,
    pictures: HashMap<String, Picture>,
    /// Pictures made ready to draw, by link and size.
    drawn: HashMap<(String, u16, u16), Drawn>,
    /// Where the list and messages were last drawn (for the mouse).
    list_area: Rect,
    messages_area: Rect,
    list_top: usize,
    /// Said at the bottom (a failure to send, …).
    pub notice: Option<String>,
    nonces: u64,
}

impl Chat {
    pub fn new(store: Store, jobs: Option<Sender<Job>>) -> Chat {
        Chat {
            store,
            focus: Focus::List,
            open: None,
            selected: 0,
            expanded: HashSet::new(),
            show_dms: true,
            composer: String::new(),
            scroll: 0,
            jobs,
            pictures: HashMap::new(),
            drawn: HashMap::new(),
            list_area: Rect::default(),
            messages_area: Rect::default(),
            list_top: 0,
            notice: None,
            nonces: 0,
        }
    }

    /// The rows of the list, as now expanded.
    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::Heading("Direct messages")];
        if self.show_dms {
            rows.extend(self.store.dms.iter().map(|c| Row::Dm(c.id.clone())));
        }
        rows.push(Row::Heading("Servers"));
        for (i, folder) in self.store.folders.iter().enumerate() {
            let depth = if folder.name.is_some() || folder.guilds.len() > 1 {
                rows.push(Row::Folder(i));
                if !self.expanded.contains(&format!("folder:{i}")) {
                    continue;
                }
                1
            } else {
                0
            };
            for gid in &folder.guilds {
                rows.push(Row::Guild(gid.clone(), depth));
                if !self.expanded.contains(gid) {
                    continue;
                }
                if let Some(g) = self.store.guild(gid) {
                    for c in &g.channels {
                        let indent = depth + 1 + u16::from(c.parent.is_some());
                        rows.push(if c.kind == kind::CATEGORY {
                            Row::Category(c.name.clone(), depth + 1)
                        } else {
                            Row::Channel(c.id.clone(), indent)
                        });
                    }
                }
            }
        }
        rows
    }

    /// Opens a channel: shows it, and asks for its history the first time.
    pub fn open_channel(&mut self, id: &str) {
        self.open = Some(id.to_owned());
        self.scroll = 0;
        if !self.store.loaded.contains(id) {
            self.store.loaded.insert(id.to_owned());
            if let Some(jobs) = &self.jobs {
                let _ = jobs.send(Job::History(id.to_owned()));
            }
        }
    }

    pub fn key(&mut self, key: KeyEvent, client: &Client) -> Wants {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code == KeyCode::Tab || key.code == KeyCode::BackTab {
            let order = [Focus::List, Focus::Messages, Focus::Composer];
            let at = order.iter().position(|f| *f == self.focus).unwrap_or(0);
            let step = if key.code == KeyCode::BackTab { 2 } else { 1 };
            self.focus = order[(at + step) % 3];
            if self.focus != Focus::List && self.open.is_none() {
                self.focus = Focus::List;
            }
            return Wants::Nothing;
        }
        match self.focus {
            Focus::Composer => self.composer_key(key, ctrl),
            Focus::Messages => {
                match key.code {
                    KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => self.focus = Focus::List,
                    KeyCode::Up | KeyCode::Char('k') => self.scroll += 1,
                    KeyCode::Down | KeyCode::Char('j') => self.scroll = self.scroll.saturating_sub(1),
                    KeyCode::PageUp => self.scroll += self.messages_area.height.max(2) as usize - 1,
                    KeyCode::PageDown => {
                        self.scroll = self.scroll.saturating_sub(self.messages_area.height.max(2) as usize - 1)
                    }
                    KeyCode::End | KeyCode::Char('G') => self.scroll = 0,
                    KeyCode::Char('i') | KeyCode::Enter => self.focus = Focus::Composer,
                    KeyCode::Char('q') => return Wants::Quit,
                    KeyCode::Char('s') => return Wants::Settings,
                    _ => {}
                }
                Wants::Nothing
            }
            Focus::List => self.list_key(key, client),
        }
    }

    fn composer_key(&mut self, key: KeyEvent, ctrl: bool) -> Wants {
        match key.code {
            KeyCode::Esc => self.focus = Focus::List,
            KeyCode::Enter if key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) => {
                self.composer.push('\n')
            }
            KeyCode::Enter => self.send(),
            KeyCode::Backspace if ctrl => {
                let keep = self.composer.trim_end().rfind(' ').map_or(0, |i| i + 1);
                self.composer.truncate(keep);
            }
            KeyCode::Backspace => {
                self.composer.pop();
            }
            KeyCode::Char('u') if ctrl => self.composer.clear(),
            KeyCode::Char(c) if !ctrl => self.composer.push(c),
            KeyCode::PageUp => self.scroll += self.messages_area.height.max(2) as usize - 1,
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_sub(self.messages_area.height.max(2) as usize - 1)
            }
            _ => {}
        }
        Wants::Nothing
    }

    /// Pasted text goes into the box being written in.
    pub fn paste(&mut self, text: &str) {
        if self.focus == Focus::Composer {
            self.composer.push_str(&text.replace("\r\n", "\n"));
        }
    }

    fn send(&mut self) {
        let content = self.composer.trim().to_owned();
        let Some(channel) = self.open.clone() else { return };
        if content.is_empty() {
            return;
        }
        self.nonces += 1;
        let nonce = format!("{}{:04}", chrono::Utc::now().timestamp_millis(), self.nonces % 10_000);
        self.store.pending(&channel, &content, &nonce);
        self.composer.clear();
        self.scroll = 0;
        match &self.jobs {
            Some(jobs) => {
                let _ = jobs.send(Job::Send { channel, content, nonce });
            }
            // The demo: the "server" takes it at once.
            None => {
                if let Some(m) = self.store.messages.get_mut(&channel).and_then(|l| l.last_mut()) {
                    m.pending = false;
                    let ms = chrono::Utc::now().timestamp_millis() as u64 - 1_420_070_400_000;
                    m.id = ((ms << 22) | self.nonces).to_string();
                }
            }
        }
    }

    fn list_key(&mut self, key: KeyEvent, client: &Client) -> Wants {
        let _ = client;
        let rows = self.rows();
        let last = rows.len().saturating_sub(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(last),
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.selected = last,
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(self.list_area.height as usize),
            KeyCode::PageDown => self.selected = (self.selected + self.list_area.height as usize).min(last),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => self.activate(&rows),
            KeyCode::Left | KeyCode::Char('h') => self.collapse(&rows),
            KeyCode::Char('i') if self.open.is_some() => self.focus = Focus::Composer,
            KeyCode::Char('s') => return Wants::Settings,
            KeyCode::Char('q') => return Wants::Quit,
            _ => {}
        }
        Wants::Nothing
    }

    /// Enter on a row: opens a channel, opens or closes a server or folder.
    fn activate(&mut self, rows: &[Row]) {
        let Some(row) = rows.get(self.selected) else { return };
        let toggle = |set: &mut HashSet<String>, key: String| {
            if !set.remove(&key) {
                set.insert(key);
            }
        };
        match row {
            Row::Heading("Direct messages") => self.show_dms = !self.show_dms,
            Row::Heading(_) | Row::Category(..) => {}
            Row::Folder(i) => toggle(&mut self.expanded, format!("folder:{i}")),
            Row::Guild(id, _) => toggle(&mut self.expanded, id.clone()),
            Row::Dm(id) | Row::Channel(id, _) => {
                let readable = self.store.channel(id).is_some_and(|(c, _)| c.is_text());
                if readable {
                    let id = id.clone();
                    self.open_channel(&id);
                    self.focus = Focus::Composer;
                } else {
                    self.notice = Some("Voice channels aren't supported yet.".into());
                }
            }
        }
    }

    /// Left on a row: closes what it is in (or it, if it's open).
    fn collapse(&mut self, rows: &[Row]) {
        let Some(row) = rows.get(self.selected).cloned() else { return };
        let close = match &row {
            Row::Guild(id, _) if self.expanded.contains(id) => Some(id.clone()),
            Row::Folder(i) => Some(format!("folder:{i}")),
            // Up to the server it's in.
            Row::Channel(..) | Row::Category(..) | Row::Guild(..) => rows[..self.selected]
                .iter()
                .rposition(|r| match (r, &row) {
                    (Row::Guild(..), Row::Channel(..) | Row::Category(..)) => true,
                    (Row::Folder(_), Row::Guild(_, depth)) => *depth > 0,
                    _ => false,
                })
                .map(|at| {
                    self.selected = at;
                    match &rows[at] {
                        Row::Guild(id, _) => id.clone(),
                        Row::Folder(i) => format!("folder:{i}"),
                        _ => String::new(),
                    }
                }),
            _ => None,
        };
        if let Some(key) = close {
            self.expanded.remove(&key);
        }
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        let (x, y) = (mouse.column, mouse.row);
        let inside = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        match mouse.kind {
            MouseEventKind::ScrollUp if inside(self.messages_area) => self.scroll += 3,
            MouseEventKind::ScrollDown if inside(self.messages_area) => self.scroll = self.scroll.saturating_sub(3),
            MouseEventKind::ScrollUp if inside(self.list_area) => self.selected = self.selected.saturating_sub(3),
            MouseEventKind::ScrollDown if inside(self.list_area) => {
                self.selected = (self.selected + 3).min(self.rows().len().saturating_sub(1))
            }
            MouseEventKind::Down(_) if inside(self.list_area) => {
                let rows = self.rows();
                let at = self.list_top + (y - self.list_area.y) as usize;
                if at < rows.len() {
                    self.selected = at;
                    self.focus = Focus::List;
                    self.activate(&rows);
                }
            }
            MouseEventKind::Down(_) if inside(self.messages_area) && self.open.is_some() => {
                self.focus = Focus::Composer
            }
            _ => {}
        }
    }

    /// A picture known already (the demo's).
    pub fn known_picture(&mut self, url: &str, picture: image::DynamicImage) {
        self.pictures.insert(url.to_owned(), Picture::Ready(picture));
    }

    /// A picture arrived (or failed to).
    pub fn picture(&mut self, url: String, bytes: Result<Vec<u8>, String>) {
        let picture = bytes.ok().and_then(|b| image::load_from_memory(&b).ok()).map_or(Picture::Failed, Picture::Ready);
        self.pictures.insert(url, picture);
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, client: &Client, support: &Support) {
        let list_width = (area.width / 4).clamp(18, 32);
        let [list, right] = Layout::horizontal([Constraint::Length(list_width), Constraint::Min(20)]).areas(area);
        self.draw_list(frame, list);
        let composer_lines =
            self.composer.lines().count().clamp(1, 6) as u16 + u16::from(self.composer.ends_with('\n'));
        let [messages, composer] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(composer_lines.min(6) + 2)]).areas(right);
        self.draw_messages(frame, messages, client, support);
        self.draw_composer(frame, composer);
    }

    fn draw_list(&mut self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == Focus::List;
        let block = panel(" Fluxer ", focused);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.list_area = inner;
        let rows = self.rows();
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        let height = inner.height as usize;
        if self.selected < self.list_top {
            self.list_top = self.selected;
        } else if height > 0 && self.selected >= self.list_top + height {
            self.list_top = self.selected + 1 - height;
        }
        let width = inner.width as usize;
        let lines: Vec<Line> = rows
            .iter()
            .enumerate()
            .skip(self.list_top)
            .take(height)
            .map(|(i, row)| {
                let (text, mut style) = match row {
                    Row::Heading(name) => {
                        let open = if *name == "Direct messages" && !self.show_dms { "▸" } else { "▾" };
                        (
                            format!("{open} {}", name.to_uppercase()),
                            Style::default().fg(Color::Gray).add_modifier(Modifier::BOLD),
                        )
                    }
                    Row::Dm(id) => {
                        let name = self.store.channel(id).map_or("?".to_owned(), |(c, _)| c.name.clone());
                        let prefix = if self.store.channel(id).is_some_and(|(c, _)| c.kind == kind::GROUP_DM) {
                            "◆"
                        } else {
                            "@"
                        };
                        (format!(" {prefix} {name}"), Style::default())
                    }
                    Row::Folder(i) => {
                        let f = &self.store.folders[*i];
                        let open = if self.expanded.contains(&format!("folder:{i}")) { "▾" } else { "▸" };
                        let color =
                            f.color.map_or(Color::Yellow, |c| Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
                        (
                            format!("{open} 📁 {}", f.name.clone().unwrap_or_else(|| "Folder".into())),
                            Style::default().fg(color),
                        )
                    }
                    Row::Guild(id, depth) => {
                        let name = self.store.guild(id).map_or("?".to_owned(), |g| g.name.clone());
                        let open = if self.expanded.contains(id) { "▾" } else { "▸" };
                        (
                            format!("{}{open} {name}", "  ".repeat(*depth as usize)),
                            Style::default().add_modifier(Modifier::BOLD),
                        )
                    }
                    Row::Category(name, depth) => (
                        format!("{}{}", "  ".repeat(*depth as usize), name.to_uppercase()),
                        Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD),
                    ),
                    Row::Channel(id, depth) => {
                        let (name, voice) = self
                            .store
                            .channel(id)
                            .map_or(("?".to_owned(), false), |(c, _)| (c.name.clone(), c.kind == kind::VOICE));
                        let mark = if voice { "🔊" } else { "#" };
                        (
                            format!("{}{mark} {name}", "  ".repeat(*depth as usize)),
                            Style::default().fg(if voice { Color::DarkGray } else { Color::Reset }),
                        )
                    }
                };
                let open = match row {
                    Row::Dm(id) | Row::Channel(id, _) => self.open.as_ref() == Some(id),
                    _ => false,
                };
                if open {
                    style = style.fg(Color::Cyan).add_modifier(Modifier::BOLD);
                }
                if i == self.selected && focused {
                    style = style.add_modifier(Modifier::REVERSED);
                } else if i == self.selected {
                    style = style.add_modifier(Modifier::UNDERLINED);
                }
                Line::from(Span::styled(fit(&text, width), style))
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn draw_messages(&mut self, frame: &mut Frame, area: Rect, client: &Client, support: &Support) {
        let title = match self.open.as_ref().and_then(|id| self.store.channel(id)) {
            Some((c, Some(g))) => match &c.topic {
                Some(topic) => format!(" #{} · {} · {} ", c.name, g.name, topic.lines().next().unwrap_or("")),
                None => format!(" #{} · {} ", c.name, g.name),
            },
            Some((c, None)) => format!(" @{} ", c.name),
            None => " termiflux ".to_owned(),
        };
        let block = panel(&title, self.focus == Focus::Messages);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.messages_area = inner;
        let Some(open) = self.open.clone() else {
            let lines = vec![
                Line::default(),
                Line::from(format!("Signed in as {}.", self.store.my_name)),
                Line::default(),
                Line::from(Span::styled(
                    "Pick a conversation or a server on the left.",
                    Style::default().fg(Color::Gray),
                )),
                Line::from(Span::styled(
                    "↑/↓ move · Enter open · ← close · Tab next pane · s settings · q quit",
                    Style::default().fg(Color::DarkGray),
                )),
            ];
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        };
        let width = inner.width.saturating_sub(1) as usize;
        let items = self.layout(&open, width, client);
        // Pictures shown get asked for.
        for item in &items {
            if let Item::Picture { url, .. } = item
                && !self.pictures.contains_key(url)
            {
                self.pictures.insert(url.clone(), Picture::Loading);
                if let Some(jobs) = &self.jobs {
                    let _ = jobs.send(Job::Picture(url.clone()));
                }
            }
        }
        let total: usize = items.iter().map(Item::height).sum();
        let height = inner.height as usize;
        self.scroll = self.scroll.min(total.saturating_sub(height));
        // The window of lines on screen, counted from the bottom.
        let bottom = total - self.scroll;
        let top = bottom.saturating_sub(height);
        let mut y = 0usize; // line index of the item's top
        let mut row = inner.y + (height.saturating_sub(total) as u16);
        for item in items {
            let h = item.height();
            let (start, end) = (y, y + h);
            y = end;
            if end <= top || start >= bottom {
                continue;
            }
            match item {
                Item::Line(line) => {
                    frame.render_widget(
                        Paragraph::new(line),
                        Rect { x: inner.x, y: row, width: inner.width, height: 1 },
                    );
                    row += 1;
                }
                Item::Picture { url, rows, cols } => {
                    let visible_from = top.saturating_sub(start);
                    let visible = (end.min(bottom) - start.max(top)) as u16;
                    let area = Rect {
                        x: inner.x + 2,
                        y: row,
                        width: cols.min(inner.width.saturating_sub(2)),
                        height: visible,
                    };
                    // Drawn only when all of it is in view (pictures can't be cut in half).
                    if visible_from == 0 && visible == rows {
                        if let Some(Picture::Ready(picture)) = self.pictures.get(&url) {
                            let key = (url.clone(), area.width, area.height);
                            let drawn = self.drawn.entry(key).or_insert_with(|| {
                                pictures::prepare(picture, client.pictures, Size::new(area.width, area.height), support)
                            });
                            frame.render_widget(&*drawn, area);
                        } else {
                            let what = match self.pictures.get(&url) {
                                Some(Picture::Failed) => "(couldn't load the picture)",
                                _ => "(loading the picture…)",
                            };
                            frame.render_widget(
                                Paragraph::new(Span::styled(what, Style::default().fg(Color::DarkGray))),
                                area,
                            );
                        }
                    }
                    row += visible;
                }
            }
        }
        if self.scroll > 0 {
            let hint = format!(" ↓ {} more ", self.scroll);
            let w = hint.width() as u16;
            frame.render_widget(
                Paragraph::new(Span::styled(hint, Style::default().fg(Color::Black).bg(Color::Cyan))),
                Rect {
                    x: inner.x + inner.width.saturating_sub(w),
                    y: inner.y + inner.height.saturating_sub(1),
                    width: w,
                    height: 1,
                },
            );
        }
    }

    /// The open channel's messages as lines (and pictures) at `width`.
    fn layout(&self, channel: &str, width: usize, client: &Client) -> Vec<Item> {
        let mut items = Vec::new();
        let Some(list) = self.store.messages.get(channel) else {
            items.push(Item::Line(Line::from(Span::styled("Loading messages…", Style::default().fg(Color::Gray)))));
            return items;
        };
        if list.is_empty() {
            items.push(Item::Line(Line::from(Span::styled(
                "No messages here yet. Say hi!",
                Style::default().fg(Color::Gray),
            ))));
        }
        let channel_names = self.store.channel_names();
        let names = markdown::Names { users: &self.store.users, channels: &channel_names };
        let mut previous: Option<&Message> = None;
        let mut last_day = String::new();
        for m in list {
            let time = chrono::DateTime::parse_from_rfc3339(&m.timestamp).map(|t| t.with_timezone(&chrono::Local)).ok();
            let day = time.map(|t| t.format("%A, %B %-d, %Y").to_string()).unwrap_or_default();
            if !day.is_empty() && day != last_day {
                let rule = "─".repeat(width.saturating_sub(day.width() + 4) / 2);
                items.push(Item::Line(Line::from(Span::styled(
                    format!("{rule} {day} {rule}"),
                    Style::default().fg(Color::DarkGray),
                ))));
                last_day = day;
                previous = None;
            }
            let together = previous.is_some_and(|p| {
                p.author_id == m.author_id
                    && m.reply.is_none()
                    && match (snowflake_ms(&p.id), snowflake_ms(&m.id)) {
                        (Some(a), Some(b)) => b.saturating_sub(a) < 7 * 60 * 1000,
                        _ => true,
                    }
            });
            if !together {
                if previous.is_some() {
                    items.push(Item::Line(Line::default()));
                }
                if let Some((who, excerpt)) = &m.reply {
                    items.push(Item::Line(Line::from(Span::styled(
                        fit(&format!("  ╭ {who}: {excerpt}"), width),
                        Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
                    ))));
                }
                let mut header = vec![Span::styled(
                    m.author.clone(),
                    Style::default().fg(name_color(&m.author_id)).add_modifier(Modifier::BOLD),
                )];
                if let Some(t) = time {
                    header.push(Span::styled(format!("  {}", t.format("%H:%M")), Style::default().fg(Color::DarkGray)));
                }
                items.push(Item::Line(Line::from(header)));
            }
            let base = if m.pending { Style::default().fg(Color::DarkGray) } else { Style::default() };
            let mut body = markdown::render(&m.content, &names, base);
            if m.content.is_empty() {
                body.clear();
            }
            if m.edited
                && let Some(last) = body.last_mut()
            {
                last.spans.push(Span::styled(" (edited)", Style::default().fg(Color::DarkGray)));
            }
            for line in body {
                for wrapped in wrap(line, width.saturating_sub(2)) {
                    let mut spans = vec![Span::raw("  ")];
                    spans.extend(wrapped.spans);
                    items.push(Item::Line(Line::from(spans)));
                }
            }
            for a in &m.attachments {
                let show =
                    a.is_picture() && client.pictures != Pictures::Off && (!a.is_gif() || client.gifs != Gifs::Off);
                if show {
                    let (rows, cols) = (10.min(width as u16 / 3).max(4), (width as u16).saturating_sub(2).min(40));
                    items.push(Item::Picture { url: a.url.clone(), rows, cols });
                }
                let size = if a.size > 0 { format!(" ({})", human_size(a.size)) } else { String::new() };
                let icon = if a.is_picture() { "🖼" } else { "📎" };
                items.push(Item::Line(Line::from(vec![
                    Span::raw(format!("  {icon} ")),
                    Span::styled(format!("{}{size}", a.filename), Style::default().fg(Color::Gray)),
                ])));
                for wrapped in wrap(
                    Line::from(Span::styled(
                        a.url.clone(),
                        Style::default().fg(Color::Blue).add_modifier(Modifier::UNDERLINED),
                    )),
                    width.saturating_sub(5),
                ) {
                    let mut spans = vec![Span::raw("     ")];
                    spans.extend(wrapped.spans);
                    items.push(Item::Line(Line::from(spans)));
                }
            }
            for url in &m.embeds {
                if m.content.contains(url.as_str()) {
                    continue; // the link is in the text already
                }
                items.push(Item::Line(Line::from(vec![
                    Span::raw("  🔗 "),
                    Span::styled(
                        fit(url, width.saturating_sub(5)),
                        Style::default().fg(Color::Blue).add_modifier(Modifier::UNDERLINED),
                    ),
                ])));
            }
            previous = Some(m);
        }
        let typing = self.store.typing_in(channel);
        if !typing.is_empty() {
            let who = match typing.len() {
                1 => format!("{} is typing…", typing[0]),
                2 => format!("{} and {} are typing…", typing[0], typing[1]),
                _ => "Several people are typing…".to_owned(),
            };
            items.push(Item::Line(Line::default()));
            items.push(Item::Line(Line::from(Span::styled(
                who,
                Style::default().fg(Color::Gray).add_modifier(Modifier::ITALIC),
            ))));
        }
        items
    }

    fn draw_composer(&self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == Focus::Composer;
        let title = match (&self.open, crate::api::read_only()) {
            (None, _) => " Message ".to_owned(),
            (Some(_), true) => " Message (read-only: nothing is sent) ".to_owned(),
            (Some(id), false) => match self.store.channel(id) {
                Some((c, Some(_))) => format!(" Message #{} ", c.name),
                Some((c, None)) => format!(" Message @{} ", c.name),
                None => " Message ".to_owned(),
            },
        };
        let block = panel(&title, focused);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let text: Vec<Line> = if self.composer.is_empty() && !focused {
            vec![Line::from(Span::styled(
                if self.open.is_some() { "Press i or Tab to write · Enter sends · Alt+Enter new line" } else { "" },
                Style::default().fg(Color::DarkGray),
            ))]
        } else {
            let mut lines: Vec<Line> = Vec::new();
            for raw in self.composer.split('\n') {
                lines.extend(wrap(Line::from(raw.to_owned()), inner.width.saturating_sub(1) as usize));
            }
            lines
        };
        // The end of what's written stays in view.
        let skip = text.len().saturating_sub(inner.height as usize);
        let shown: Vec<Line> = text.into_iter().skip(skip).collect();
        let cursor_row = shown.len().saturating_sub(1);
        let cursor_col = shown.last().map_or(0, |l| l.width());
        frame.render_widget(Paragraph::new(shown), inner);
        if focused {
            frame.set_cursor_position((inner.x + cursor_col as u16, inner.y + cursor_row as u16));
        }
        if let Some(notice) = &self.notice {
            let w = (notice.width() as u16 + 2).min(area.width.saturating_sub(4));
            frame.render_widget(
                Paragraph::new(Span::styled(
                    format!(" {notice} "),
                    Style::default().fg(Color::Black).bg(Color::Yellow),
                )),
                Rect { x: area.x + area.width.saturating_sub(w + 2), y: area.y, width: w, height: 1 },
            );
        }
    }
}

enum Item {
    Line(Line<'static>),
    Picture { url: String, rows: u16, cols: u16 },
}

impl Item {
    fn height(&self) -> usize {
        match self {
            Item::Line(_) => 1,
            Item::Picture { rows, .. } => *rows as usize,
        }
    }
}

fn panel(title: &str, focused: bool) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if focused { Color::Cyan } else { Color::DarkGray }))
        .title(Span::styled(title.to_owned(), Style::default().add_modifier(Modifier::BOLD)))
}

/// `text` cut to `width` columns (with … if cut).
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

/// A styled line broken into lines at most `width` columns wide, at spaces where it can.
pub fn wrap(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let width = width.max(1);
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    // Words (with the spaces after them), each keeping its style.
    let mut words: Vec<(String, Style)> = Vec::new();
    for span in &line.spans {
        let mut word = String::new();
        for c in span.content.chars() {
            word.push(c);
            if c == ' ' {
                words.push((std::mem::take(&mut word), span.style));
            }
        }
        if !word.is_empty() {
            words.push((word, span.style));
        }
    }
    for (mut word, style) in words {
        loop {
            let w = word.trim_end().width();
            if used + w <= width {
                used += word.width();
                current.push(Span::styled(word, style));
                break;
            }
            if used > 0 {
                out.push(Line::from(std::mem::take(&mut current)));
                used = 0;
                continue;
            }
            // A word longer than the line (a link): cut it.
            let mut head = String::new();
            let mut rest = String::new();
            for c in word.chars() {
                if rest.is_empty() && head.width() + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) <= width {
                    head.push(c);
                } else {
                    rest.push(c);
                }
            }
            out.push(Line::from(Span::styled(head, style)));
            if rest.is_empty() {
                break;
            }
            word = rest;
        }
    }
    if !current.is_empty() || out.is_empty() {
        out.push(Line::from(current));
    }
    out
}

/// When a message was sent, from its id (Fluxer's ids hold the time, as Discord's do).
fn snowflake_ms(id: &str) -> Option<u64> {
    id.parse::<u64>().ok().map(|n| n >> 22)
}

/// A colour for a person's name, the same each time.
fn name_color(id: &str) -> Color {
    const COLORS: [Color; 8] = [
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
        Color::Rgb(255, 170, 90),
        Color::Rgb(180, 150, 255),
    ];
    let hash = id.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    COLORS[hash as usize % COLORS.len()]
}

fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_breaks_at_spaces_and_cuts_long_words() {
        let lines = wrap(Line::from("one two three"), 8);
        let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        assert_eq!(text, ["one two ", "three"]);
        let long = wrap(Line::from("abcdefghij"), 4);
        assert_eq!(long.iter().map(|l| l.to_string()).collect::<Vec<_>>(), ["abcd", "efgh", "ij"]);
    }
}
