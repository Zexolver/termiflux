//! The chat screen, laid out as Fluxer's own: the server rail on the far left, the channels
//! (or direct messages) of what's picked beside it with your panel at its foot, the open
//! conversation in the middle, and an optional side panel on the right (a server's members,
//! or the profile of who you're talking to).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;

use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::config::{Client, Gifs, Pictures};
use crate::markdown;
use crate::model::{ListItem, Message, Store, kind};
use crate::net::Job;
use crate::pictures::{self, Drawn, Support};
use crate::plugins::{Mark, Plugins};

/// Fluxer's dark colours.
mod theme {
    use ratatui::style::Color;
    pub const RAIL: Color = Color::Rgb(22, 21, 26);
    pub const SIDE: Color = Color::Rgb(30, 29, 35);
    pub const CHAT: Color = Color::Rgb(38, 37, 44);
    pub const INPUT: Color = Color::Rgb(50, 49, 58);
    pub const HOVER: Color = Color::Rgb(52, 51, 60);
    pub const SELECTED: Color = Color::Rgb(64, 62, 74);
    pub const TEXT: Color = Color::Rgb(222, 222, 230);
    pub const MUTED: Color = Color::Rgb(148, 147, 160);
    pub const FAINT: Color = Color::Rgb(100, 99, 112);
    pub const ACCENT: Color = Color::Rgb(88, 101, 242);
    pub const PING: Color = Color::Rgb(218, 55, 60);
    pub const LINK: Color = Color::Rgb(0, 168, 252);
    pub const ONLINE: Color = Color::Rgb(35, 165, 90);
    pub const IDLE: Color = Color::Rgb(240, 178, 50);
    pub const DND: Color = Color::Rgb(218, 55, 60);
}
use theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Rail,
    Channels,
    Messages,
    Composer,
}

/// What the rail shows: direct messages, a folder, a server.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tile {
    Home,
    Folder(usize),
    Guild(String),
}

/// A row of the channel column.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Heading(String),
    Channel(String),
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

/// What the box below the messages is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Writing {
    New,
    /// Answering a message: its id, author and the start of its text.
    Reply(String, String, String),
    /// Changing a message of yours.
    Edit(String),
}

/// Where things were drawn last, for the mouse.
#[derive(Default)]
struct Areas {
    rail: Vec<(Rect, Tile)>,
    channels: Rect,
    channel_top: usize,
    settings: Rect,
    panel_button: Rect,
    messages: Rect,
    /// Each message's lines on screen.
    message_rows: Vec<(Rect, String)>,
    composer: Rect,
}

pub struct Chat {
    pub store: Store,
    pub focus: Focus,
    /// The channel shown.
    pub open: Option<String>,
    /// What the rail has picked.
    tile: Tile,
    rail_selected: usize,
    channel_selected: usize,
    /// Folders opened on the rail.
    open_folders: HashSet<usize>,
    /// Categories closed in the channel column.
    closed_categories: HashSet<String>,
    pub composer: String,
    writing: Writing,
    /// The message picked in the conversation (to answer, change or delete).
    picked: Option<String>,
    /// Waiting for y/n before deleting this message.
    confirm_delete: Option<String>,
    /// How many lines up from the newest message the view is.
    scroll: usize,
    /// The side panel (members, or a profile) is open.
    pub panel: bool,
    /// The key help is shown.
    help: bool,
    /// For requests (history, sending, pictures); none in the demo.
    pub jobs: Option<Sender<Job>>,
    /// For gateway requests (member lists).
    pub gateway: Option<Sender<Value>>,
    pictures: HashMap<String, Picture>,
    drawn: HashMap<(String, u16, u16), Drawn>,
    /// Profiles asked for (None while on their way).
    profiles: HashMap<String, Option<Value>>,
    /// Member lists asked for: guild → channel.
    member_lists: HashMap<String, String>,
    areas: Areas,
    /// Said at the bottom (a failure to send, …).
    pub notice: Option<String>,
    /// The connection's trouble, if it has any (shown in your panel).
    pub connection: Option<String>,
    nonces: u64,
}

impl Chat {
    pub fn new(store: Store, jobs: Option<Sender<Job>>, gateway: Option<Sender<Value>>) -> Chat {
        Chat {
            store,
            focus: Focus::Rail,
            open: None,
            tile: Tile::Home,
            rail_selected: 0,
            channel_selected: 1,
            open_folders: HashSet::new(),
            closed_categories: HashSet::new(),
            composer: String::new(),
            writing: Writing::New,
            picked: None,
            confirm_delete: None,
            scroll: 0,
            panel: false,
            help: false,
            jobs,
            gateway,
            pictures: HashMap::new(),
            drawn: HashMap::new(),
            profiles: HashMap::new(),
            member_lists: HashMap::new(),
            areas: Areas::default(),
            notice: None,
            connection: None,
            nonces: 0,
        }
    }

    fn job(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    // ---- What is where ----

    /// The rail's tiles, as now opened.
    fn tiles(&self) -> Vec<(Tile, bool)> {
        let mut tiles = vec![(Tile::Home, false)];
        for (i, folder) in self.store.folders.iter().enumerate() {
            if folder.name.is_some() || folder.guilds.len() > 1 {
                tiles.push((Tile::Folder(i), false));
                if self.open_folders.contains(&i) {
                    tiles.extend(folder.guilds.iter().map(|g| (Tile::Guild(g.clone()), true)));
                }
            } else {
                tiles.extend(folder.guilds.iter().map(|g| (Tile::Guild(g.clone()), false)));
            }
        }
        tiles
    }

    /// The channel column's rows for what the rail has picked.
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        match &self.tile {
            Tile::Guild(gid) => {
                let Some(g) = self.store.guild(gid) else { return rows };
                let mut closed = false;
                for c in &g.channels {
                    if c.kind == kind::CATEGORY {
                        closed = self.closed_categories.contains(&c.id);
                        rows.push(Row::Heading(c.id.clone()));
                    } else if !(closed && c.parent.is_some()) {
                        rows.push(Row::Channel(c.id.clone()));
                    }
                }
            }
            _ => {
                let pinned: Vec<&String> =
                    self.store.pinned_dms.iter().filter(|id| self.store.dms.iter().any(|c| &&c.id == id)).collect();
                if !pinned.is_empty() {
                    rows.push(Row::Heading("pinned".into()));
                    rows.extend(pinned.iter().map(|id| Row::Channel((*id).clone())));
                }
                rows.push(Row::Heading("dms".into()));
                rows.extend(
                    self.store
                        .dms
                        .iter()
                        .filter(|c| !self.store.pinned_dms.contains(&c.id))
                        .map(|c| Row::Channel(c.id.clone())),
                );
            }
        }
        rows
    }

    /// Picks what the rail shows (a server opens its first readable channel's list).
    fn pick_tile(&mut self, tile: Tile) {
        match &tile {
            Tile::Folder(i) => {
                if !self.open_folders.remove(i) {
                    self.open_folders.insert(*i);
                }
                return;
            }
            _ if tile == self.tile => {}
            _ => {
                self.tile = tile;
                self.channel_selected = self.rows().iter().position(|r| matches!(r, Row::Channel(_))).unwrap_or(0);
            }
        }
        // A server opens on its first readable channel, as Fluxer does.
        if let Tile::Guild(gid) = &self.tile
            && self
                .open
                .as_ref()
                .is_none_or(|o| self.store.channel(o).is_none_or(|(_, g)| g.is_none_or(|g| &g.id != gid)))
            && let Some(first) =
                self.store.guild(gid).and_then(|g| g.channels.iter().find(|c| c.is_text())).map(|c| c.id.clone())
        {
            self.open_channel(&first);
            self.channel_selected = self.rows().iter().position(|r| r == &Row::Channel(first.clone())).unwrap_or(0);
        }
    }

    /// Opens a channel: shows it, and asks for its history the first time.
    pub fn open_channel(&mut self, id: &str) {
        if self.open.as_deref() != Some(id) {
            self.writing = Writing::New;
            self.picked = None;
        }
        self.open = Some(id.to_owned());
        self.scroll = 0;
        if !self.store.loaded.contains(id) {
            self.store.loaded.insert(id.to_owned());
            self.job(Job::History(id.to_owned()));
        }
        // The rail follows (a DM opened from elsewhere, say).
        match self.store.channel(id).map(|(_, g)| g.map(|g| g.id.clone())) {
            Some(Some(gid)) => self.tile = Tile::Guild(gid),
            Some(None) => self.tile = Tile::Home,
            None => {}
        }
        self.after_change();
    }

    /// After anything changed: the open channel is read, its side panel asked for.
    pub fn after_change(&mut self) {
        let Some(open) = self.open.clone() else { return };
        if self.scroll == 0
            && let Some(message) = self.store.mark_read(&open)
            && !message.starts_with("pending")
        {
            self.job(Job::Ack { channel: open.clone(), message });
        }
        if !self.panel {
            return;
        }
        match self.store.channel(&open).map(|(c, g)| (c.recipients.clone(), g.map(|g| g.id.clone()))) {
            Some((_, Some(gid))) => {
                if self.member_lists.get(&gid) != Some(&open)
                    && let Some(gateway) = &self.gateway
                {
                    let request = json!({ "op": 14, "d": { "subscriptions": { gid.clone(): {
                        "active": true, "member_list_channels": { open.clone(): [[0, 99]] }
                    }}}});
                    if gateway.send(request).is_ok() {
                        self.member_lists.insert(gid, open);
                    }
                }
            }
            Some((recipients, None)) if recipients.len() == 1 => {
                let user = recipients[0].clone();
                if !self.profiles.contains_key(&user) {
                    self.profiles.insert(user.clone(), None);
                    self.job(Job::Profile(user));
                }
            }
            _ => {}
        }
    }

    pub fn profile(&mut self, user: String, profile: Result<Value, String>) {
        self.profiles.insert(user, profile.ok());
    }

    // ---- Keys ----

    pub fn key(&mut self, key: KeyEvent, client: &Client) -> Wants {
        let _ = client;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.help {
            self.help = false;
            return Wants::Nothing;
        }
        // From anywhere.
        match key.code {
            KeyCode::F(2) => return Wants::Settings,
            KeyCode::Char('s') if ctrl => return Wants::Settings,
            KeyCode::F(3) => return self.toggle_panel(),
            KeyCode::Char('b') if ctrl => return self.toggle_panel(),
            KeyCode::F(1) => {
                self.help = true;
                return Wants::Nothing;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                let order = [Focus::Rail, Focus::Channels, Focus::Messages, Focus::Composer];
                let at = order.iter().position(|f| *f == self.focus).unwrap_or(0);
                let step = if key.code == KeyCode::BackTab { 3 } else { 1 };
                self.focus = order[(at + step) % 4];
                if matches!(self.focus, Focus::Messages | Focus::Composer) && self.open.is_none() {
                    self.focus = Focus::Rail;
                }
                return Wants::Nothing;
            }
            _ => {}
        }
        if let Some(message) = self.confirm_delete.take() {
            if matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter) {
                self.delete(&message);
            } else {
                self.notice = Some("Not deleted.".into());
            }
            return Wants::Nothing;
        }
        if self.focus == Focus::Composer {
            self.composer_key(key, ctrl);
            return Wants::Nothing;
        }
        // Not typing: letters are commands.
        match key.code {
            KeyCode::Char('q') => return Wants::Quit,
            KeyCode::Char('s') => return Wants::Settings,
            KeyCode::Char('m') => return self.toggle_panel(),
            KeyCode::Char('?') => {
                self.help = true;
                return Wants::Nothing;
            }
            KeyCode::Char('i') if self.open.is_some() => {
                self.focus = Focus::Composer;
                return Wants::Nothing;
            }
            _ => {}
        }
        match self.focus {
            Focus::Rail => self.rail_key(key),
            Focus::Channels => self.channels_key(key),
            Focus::Messages => self.messages_key(key),
            Focus::Composer => {}
        }
        Wants::Nothing
    }

    fn toggle_panel(&mut self) -> Wants {
        self.panel = !self.panel;
        self.after_change();
        Wants::Nothing
    }

    fn rail_key(&mut self, key: KeyEvent) {
        let tiles = self.tiles();
        let last = tiles.len().saturating_sub(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.rail_selected = self.rail_selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.rail_selected = (self.rail_selected + 1).min(last),
            KeyCode::Home | KeyCode::Char('g') => self.rail_selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.rail_selected = last,
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some((tile, _)) = tiles.get(self.rail_selected) {
                    let folder = matches!(tile, Tile::Folder(_));
                    self.pick_tile(tile.clone());
                    if !folder {
                        self.focus = Focus::Channels;
                    }
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if let Some((tile, _)) = tiles.get(self.rail_selected).filter(|(t, _)| !matches!(t, Tile::Folder(_))) {
                    self.pick_tile(tile.clone());
                }
                self.focus = Focus::Channels;
            }
            _ => {}
        }
    }

    fn channels_key(&mut self, key: KeyEvent) {
        let rows = self.rows();
        let last = rows.len().saturating_sub(1);
        let before = self.channel_selected;
        let going_up =
            matches!(key.code, KeyCode::Up | KeyCode::Char('k') | KeyCode::PageUp | KeyCode::Home | KeyCode::Char('g'));
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.channel_selected = self.channel_selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.channel_selected = (self.channel_selected + 1).min(last),
            KeyCode::Home | KeyCode::Char('g') => self.channel_selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.channel_selected = last,
            KeyCode::PageUp => {
                self.channel_selected = self.channel_selected.saturating_sub(self.areas.channels.height as usize)
            }
            KeyCode::PageDown => {
                self.channel_selected = (self.channel_selected + self.areas.channels.height as usize).min(last)
            }
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => self.focus = Focus::Rail,
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                return self.open_row(&rows, self.channel_selected);
            }
            _ => {}
        }
        // The DM list's headings can't be picked: the cursor goes past them.
        if self.channel_selected != before {
            self.channel_selected = self.selectable(&rows, self.channel_selected, going_up);
        }
    }

    /// Row `at`, or the nearest that can be picked (in direction `up` first).
    fn selectable(&self, rows: &[Row], at: usize, up: bool) -> usize {
        let fixed = |r: &Row| matches!(r, Row::Heading(h) if h == "pinned" || h == "dms");
        let ok = |i: usize| rows.get(i).is_some_and(|r| !fixed(r));
        if ok(at) {
            return at;
        }
        let search: Box<dyn Iterator<Item = usize>> = if up {
            Box::new((0..at).rev().chain(at + 1..rows.len()))
        } else {
            Box::new((at + 1..rows.len()).chain((0..at).rev()))
        };
        search.into_iter().find(|&i| ok(i)).unwrap_or(at)
    }

    fn open_row(&mut self, rows: &[Row], at: usize) {
        match rows.get(at) {
            Some(Row::Heading(id)) if matches!(self.tile, Tile::Guild(_)) => {
                if !self.closed_categories.remove(id) {
                    self.closed_categories.insert(id.clone());
                }
            }
            Some(Row::Channel(id)) => {
                if self.store.channel(id).is_some_and(|(c, _)| c.is_text()) {
                    let id = id.clone();
                    self.open_channel(&id);
                    self.focus = Focus::Composer;
                } else {
                    self.notice = Some("Voice channels aren't supported yet.".into());
                }
            }
            _ => {}
        }
    }

    /// The messages of the open channel, in order (for picking one).
    fn open_messages(&self) -> Vec<&Message> {
        self.open.as_ref().and_then(|o| self.store.messages.get(o)).map(|l| l.iter().collect()).unwrap_or_default()
    }

    fn messages_key(&mut self, key: KeyEvent) {
        let list: Vec<(String, bool, String, String)> = self
            .open_messages()
            .iter()
            .map(|m| {
                (
                    m.id.clone(),
                    m.author_id == self.store.me,
                    self.store.name_of(&m.author_id, &m.author),
                    m.content.clone(),
                )
            })
            .collect();
        let at = self.picked.as_ref().and_then(|p| list.iter().position(|(id, ..)| id == p));
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                let to = at.map_or(list.len().saturating_sub(1), |i| i.saturating_sub(1));
                self.picked = list.get(to).map(|(id, ..)| id.clone());
            }
            KeyCode::Down | KeyCode::Char('j') => match at {
                Some(i) if i + 1 < list.len() => self.picked = Some(list[i + 1].0.clone()),
                _ => {
                    self.picked = None;
                    self.scroll = 0;
                }
            },
            KeyCode::PageUp => self.scroll += self.areas.messages.height.max(2) as usize - 1,
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_sub(self.areas.messages.height.max(2) as usize - 1)
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.scroll = 0;
                self.picked = None;
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                if self.picked.take().is_none() {
                    self.focus = Focus::Channels;
                }
            }
            KeyCode::Char('r') | KeyCode::Enter => {
                if let Some(i) = at {
                    let (id, _, who, text) = &list[i];
                    self.writing = Writing::Reply(id.clone(), who.clone(), text.chars().take(60).collect());
                    self.focus = Focus::Composer;
                }
            }
            KeyCode::Char('e') => match at {
                Some(i) if list[i].1 => self.start_edit(&list[i].0.clone(), &list[i].3.clone()),
                Some(_) => self.notice = Some("You can only edit your own messages.".into()),
                None => {}
            },
            KeyCode::Char('d') | KeyCode::Delete => match at {
                Some(i) if list[i].1 => {
                    self.confirm_delete = Some(list[i].0.clone());
                    self.notice = Some("Delete this message? y / n".into());
                }
                Some(_) => self.notice = Some("You can only delete your own messages.".into()),
                None => {}
            },
            _ => {}
        }
    }

    fn start_edit(&mut self, id: &str, content: &str) {
        self.writing = Writing::Edit(id.to_owned());
        self.composer = content.to_owned();
        self.focus = Focus::Composer;
    }

    fn delete(&mut self, id: &str) {
        let Some(channel) = self.open.clone() else { return };
        if let Some(list) = self.store.messages.get_mut(&channel) {
            list.retain(|m| m.id != id);
        }
        self.picked = None;
        self.job(Job::Delete { channel, message: id.to_owned() });
    }

    fn composer_key(&mut self, key: KeyEvent, ctrl: bool) {
        match key.code {
            KeyCode::Esc if self.writing != Writing::New => {
                if matches!(self.writing, Writing::Edit(_)) {
                    self.composer.clear();
                }
                self.writing = Writing::New;
            }
            KeyCode::Esc => self.focus = Focus::Channels,
            KeyCode::Enter if key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) => {
                self.composer.push('\n')
            }
            KeyCode::Enter => self.send(),
            // ↑ in an empty box: change your last message.
            KeyCode::Up if self.composer.is_empty() => {
                if let Some((id, content)) =
                    self.open.as_ref().and_then(|o| self.store.my_last(o)).map(|m| (m.id.clone(), m.content.clone()))
                {
                    self.start_edit(&id, &content);
                }
            }
            KeyCode::Backspace if ctrl => {
                let keep = self.composer.trim_end().rfind(' ').map_or(0, |i| i + 1);
                self.composer.truncate(keep);
            }
            KeyCode::Backspace => {
                self.composer.pop();
            }
            KeyCode::Char('u') if ctrl => self.composer.clear(),
            KeyCode::Char(c) if !ctrl => self.composer.push(c),
            KeyCode::PageUp => self.scroll += self.areas.messages.height.max(2) as usize - 1,
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_sub(self.areas.messages.height.max(2) as usize - 1)
            }
            _ => {}
        }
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
        if let Writing::Edit(id) = self.writing.clone() {
            if content.is_empty() {
                self.confirm_delete = Some(id);
                self.notice = Some("Empty: delete this message instead? y / n".into());
                return;
            }
            if let Some(m) = self.store.messages.get_mut(&channel).and_then(|l| l.iter_mut().find(|m| m.id == id)) {
                m.content = content.clone();
                m.edited = true;
            }
            self.job(Job::Edit { channel, message: id, content });
            self.composer.clear();
            self.writing = Writing::New;
            return;
        }
        if content.is_empty() {
            return;
        }
        self.nonces += 1;
        let nonce = format!("{}{:04}", chrono::Utc::now().timestamp_millis(), self.nonces % 10_000);
        let reply = match &self.writing {
            Writing::Reply(id, who, text) => Some((id.clone(), who.clone(), text.clone())),
            _ => None,
        };
        self.store.pending(&channel, &content, &nonce);
        if let Some((_, who, text)) = &reply
            && let Some(m) = self.store.messages.get_mut(&channel).and_then(|l| l.last_mut())
        {
            m.reply = Some((who.clone(), text.clone()));
        }
        self.composer.clear();
        self.writing = Writing::New;
        self.scroll = 0;
        match &self.jobs {
            Some(jobs) => {
                let _ = jobs.send(Job::Send { channel, content, nonce, reply: reply.map(|r| r.0) });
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

    // ---- Mouse ----

    pub fn mouse(&mut self, mouse: MouseEvent) -> Wants {
        let (x, y) = (mouse.column, mouse.row);
        let inside = |r: Rect| r.width > 0 && x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        match mouse.kind {
            MouseEventKind::ScrollUp if inside(self.areas.messages) => self.scroll += 3,
            MouseEventKind::ScrollDown if inside(self.areas.messages) => self.scroll = self.scroll.saturating_sub(3),
            MouseEventKind::ScrollUp if inside(self.areas.channels) => {
                self.channel_selected = self.channel_selected.saturating_sub(3)
            }
            MouseEventKind::ScrollDown if inside(self.areas.channels) => {
                self.channel_selected = (self.channel_selected + 3).min(self.rows().len().saturating_sub(1))
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.help = false;
                if inside(self.areas.settings) {
                    return Wants::Settings;
                }
                if inside(self.areas.panel_button) {
                    return self.toggle_panel();
                }
                if let Some((_, tile)) = self.areas.rail.iter().find(|(r, _)| inside(*r)).cloned() {
                    self.rail_selected = self.tiles().iter().position(|(t, _)| *t == tile).unwrap_or(0);
                    self.focus = Focus::Rail;
                    self.pick_tile(tile);
                } else if inside(self.areas.channels) {
                    let rows = self.rows();
                    let at = self.areas.channel_top + (y - self.areas.channels.y) as usize;
                    if at < rows.len() {
                        self.channel_selected = at;
                        self.focus = Focus::Channels;
                        self.open_row(&rows, at);
                    }
                } else if let Some((_, id)) = self.areas.message_rows.iter().find(|(r, _)| inside(*r)).cloned() {
                    self.focus = Focus::Messages;
                    self.picked = Some(id);
                } else if inside(self.areas.composer) && self.open.is_some() {
                    self.focus = Focus::Composer;
                }
            }
            _ => {}
        }
        Wants::Nothing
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

    // ---- Drawing ----

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, client: &Client, support: &Support, plugins: &mut Plugins) {
        let channels_width = (area.width / 5).clamp(20, 30);
        let panel_width = if self.panel && area.width >= 90 { (area.width / 5).clamp(22, 32) } else { 0 };
        let [rail, channels, chat, panel] = Layout::horizontal([
            Constraint::Length(7),
            Constraint::Length(channels_width),
            Constraint::Min(30),
            Constraint::Length(panel_width),
        ])
        .areas(area);
        self.draw_rail(frame, rail);
        self.draw_channels(frame, channels, plugins);
        self.draw_chat(frame, chat, client, support, plugins);
        if panel.width > 0 {
            self.draw_panel(frame, panel, plugins);
        }
        if self.help {
            draw_help(frame, area);
        }
    }

    fn draw_rail(&mut self, frame: &mut Frame, area: Rect) {
        frame.render_widget(Block::default().style(Style::default().bg(RAIL)), area);
        self.areas.rail.clear();
        let tiles = self.tiles();
        self.rail_selected = self.rail_selected.min(tiles.len().saturating_sub(1));
        // Each tile is two rows and a gap; the rail scrolls to keep the picked one in view.
        let per = 3usize;
        let fits = (area.height as usize).saturating_sub(1) / per;
        let first = if self.rail_selected >= fits { self.rail_selected + 1 - fits } else { 0 };
        let buf = frame.buffer_mut();
        for (n, (tile, nested)) in tiles.iter().enumerate().skip(first).take(fits) {
            let y = area.y + 1 + ((n - first) * per) as u16;
            let x = area.x + 1;
            let (label, color, unread, pings) = match tile {
                Tile::Home => {
                    let pings = self.store.dms.iter().map(|c| self.store.mentions(&c.id)).sum::<u32>();
                    ("DM".to_owned(), ACCENT, false, pings)
                }
                Tile::Folder(i) => {
                    let f = &self.store.folders[*i];
                    let color = f
                        .color
                        .map_or(Color::Rgb(70, 72, 110), |c| Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
                    let (unread, pings) = f.guilds.iter().fold((false, 0), |(u, p), g| {
                        let (gu, gp) = self.store.guild_unread(g);
                        (u || gu, p + gp)
                    });
                    let open = self.open_folders.contains(i);
                    (
                        if open { "▾📁".into() } else { "📁".into() },
                        dim(color, 0.55),
                        unread && !open,
                        if open { 0 } else { pings },
                    )
                }
                Tile::Guild(gid) => {
                    let name = self.store.guild(gid).map_or("?".to_owned(), |g| g.name.clone());
                    let (unread, pings) = self.store.guild_unread(gid);
                    (initials(&name), tile_color(&name), unread, pings)
                }
            };
            let current = *tile == self.tile;
            let selected = n == self.rail_selected && self.focus == Focus::Rail;
            // The tile: 4 wide, 2 tall; nested (in an open folder) a column in.
            let tx = x + u16::from(*nested);
            let tile_area = Rect { x: tx, y, width: 4, height: 2 };
            let bg = if selected { Color::Rgb(235, 235, 240) } else { color };
            let fg = if selected { Color::Black } else { Color::White };
            for dy in 0..2 {
                for dx in 0..4 {
                    if let Some(cell) = buf.cell_mut((tx + dx, y + dy)) {
                        cell.set_char(' ').set_bg(bg);
                    }
                }
            }
            let lw = label.width() as u16;
            buf.set_string(
                tx + (4u16.saturating_sub(lw)) / 2,
                y,
                &label,
                Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
            );
            // The pill on the left edge: tall for what's shown, short for unread.
            if current || unread {
                let pill = Style::default().fg(Color::White).bg(RAIL);
                buf.set_string(area.x, y, "▐", pill);
                if current {
                    buf.set_string(area.x, y + 1, "▐", pill);
                }
            }
            if *nested && let Tile::Guild(_) = tile {
                // The open folder's band.
                for dy in 0..3 {
                    if let Some(cell) = buf.cell_mut((x, y + dy)) {
                        cell.set_char('▏').set_fg(MUTED);
                    }
                }
            }
            if pings > 0 {
                let badge = if pings > 9 { "9+".to_owned() } else { pings.to_string() };
                let bx = tx + 4 - badge.width() as u16;
                buf.set_string(
                    bx,
                    y + 1,
                    &badge,
                    Style::default().fg(Color::White).bg(PING).add_modifier(Modifier::BOLD),
                );
            }
            self.areas.rail.push((Rect { x: area.x, y, width: area.width, height: 2 }, tile.clone()));
            let _ = tile_area;
        }
    }

    fn draw_channels(&mut self, frame: &mut Frame, area: Rect, plugins: &mut Plugins) {
        frame.render_widget(Block::default().style(Style::default().bg(SIDE)), area);
        let [head, list, user] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1), Constraint::Length(3)]).areas(area);
        let title = match &self.tile {
            Tile::Guild(gid) => self.store.guild(gid).map_or("Server".to_owned(), |g| g.name.clone()),
            _ => "Direct Messages".to_owned(),
        };
        let focused = self.focus == Focus::Channels;
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    format!(" {}", fit(&title, head.width as usize - 2)),
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    "─".repeat(head.width as usize),
                    Style::default().fg(if focused { ACCENT } else { RAIL }),
                )),
            ])
            .style(Style::default().bg(SIDE)),
            head,
        );
        let list = Rect { x: list.x + 1, width: list.width.saturating_sub(2), ..list };
        self.areas.channels = list;
        let rows = self.rows();
        self.channel_selected = self.selectable(&rows, self.channel_selected.min(rows.len().saturating_sub(1)), false);
        let height = list.height as usize;
        let top = &mut self.areas.channel_top;
        if self.channel_selected < *top {
            *top = self.channel_selected;
        } else if height > 0 && self.channel_selected >= *top + height {
            *top = self.channel_selected + 1 - height;
        }
        let top = *top;
        let width = list.width as usize;
        let lines: Vec<Line> = rows
            .iter()
            .enumerate()
            .skip(top)
            .take(height)
            .map(|(i, row)| self.channel_line(row, i == self.channel_selected && focused, width, plugins))
            .collect();
        frame.render_widget(Paragraph::new(lines).style(Style::default().bg(SIDE)), list);
        self.draw_user_panel(frame, user);
    }

    fn channel_line(&self, row: &Row, selected: bool, width: usize, plugins: &mut Plugins) -> Line<'static> {
        let (mut left, mut style, badge) = match row {
            Row::Heading(id) => {
                let text = match id.as_str() {
                    "pinned" => "PINNED".to_owned(),
                    "dms" => "DIRECT MESSAGES".to_owned(),
                    id => {
                        let name = self.store.channel(id).map_or(String::new(), |(c, _)| c.name.to_uppercase());
                        let mark = if self.closed_categories.contains(id) { "›" } else { "⌄" };
                        format!("{mark} {name}")
                    }
                };
                return Line::from(Span::styled(
                    fit(&text, width),
                    Style::default().fg(FAINT).bg(if selected { HOVER } else { SIDE }).add_modifier(Modifier::BOLD),
                ));
            }
            Row::Channel(id) => {
                let Some((c, guild)) = self.store.channel(id) else { return Line::default() };
                let unread = self.store.unread(c);
                let pings = self.store.mentions(id);
                let base = if unread {
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(MUTED)
                };
                let left = if guild.is_some() {
                    let mark = match c.kind {
                        kind::VOICE => "🔊",
                        kind::ANNOUNCEMENT => "📢",
                        _ => "#",
                    };
                    format!("  {mark} {}", c.name)
                } else {
                    let status = if c.recipients.len() == 1 {
                        status_dot(self.store.status_of(&c.recipients[0]))
                    } else {
                        "◆"
                    };
                    // (What plugins put after a person's name, in a DM with one.)
                    let marks = match c.recipients.as_slice() {
                        [one] => marks_text(&plugins.marks(one, "dm_list")),
                        _ => String::new(),
                    };
                    format!(" {status} {}{marks}", self.store.dm_name(c))
                };
                (left, base, (pings > 0).then(|| pings.to_string()))
            }
        };
        let open = matches!(row, Row::Channel(id) if self.open.as_ref() == Some(id));
        let bg = if selected {
            SELECTED
        } else if open {
            HOVER
        } else {
            SIDE
        };
        if open {
            style = style.fg(Color::White);
        }
        let badge_width = badge.as_ref().map_or(0, |b| b.width() + 2);
        left = fit(&left, width.saturating_sub(badge_width));
        let pad = width.saturating_sub(left.width() + badge_width);
        let mut spans = vec![Span::styled(format!("{left}{}", " ".repeat(pad)), style.bg(bg))];
        // (Status dots in their colour.)
        if let Row::Channel(id) = row
            && let Some((c, None)) = self.store.channel(id)
            && c.recipients.len() == 1
        {
            let dot = status_dot(self.store.status_of(&c.recipients[0]));
            let text = spans[0].content.to_string();
            if let Some(rest) = text.strip_prefix(&format!(" {dot}")) {
                spans = vec![
                    Span::styled(" ", style.bg(bg)),
                    Span::styled(dot, Style::default().fg(status_color(self.store.status_of(&c.recipients[0]))).bg(bg)),
                    Span::styled(rest.to_owned(), style.bg(bg)),
                ];
            }
        }
        if let Some(badge) = badge {
            spans.push(Span::styled(
                format!(" {badge} "),
                Style::default().fg(Color::White).bg(PING).add_modifier(Modifier::BOLD),
            ));
        }
        Line::from(spans)
    }

    fn draw_user_panel(&mut self, frame: &mut Frame, area: Rect) {
        let bg = RAIL;
        frame.render_widget(Block::default().style(Style::default().bg(bg)), area);
        let me = self.store.me.clone();
        let status = self.store.status_of(&me).to_owned();
        let custom = self.store.presence.get(&me).and_then(|p| p.custom.clone());
        let name_line = Line::from(vec![
            Span::styled(format!(" {} ", status_dot(&status)), Style::default().fg(status_color(&status)).bg(bg)),
            Span::styled(
                fit(&self.store.my_name, area.width as usize - 4),
                Style::default().fg(TEXT).bg(bg).add_modifier(Modifier::BOLD),
            ),
        ]);
        let trouble = self.connection.clone();
        let second = trouble.clone().or(custom).unwrap_or_else(|| match status.as_str() {
            "idle" => "Idle".into(),
            "dnd" => "Do not disturb".into(),
            "offline" | "invisible" => "Invisible".into(),
            _ => "Online".into(),
        });
        let settings = " ⚙ Settings  F2 ";
        let lines = vec![
            name_line,
            Line::from(Span::styled(
                format!("   {}", fit(&second, area.width as usize - 4)),
                Style::default().fg(if trouble.is_some() { IDLE } else { MUTED }).bg(bg),
            )),
        ];
        frame.render_widget(Paragraph::new(lines).style(Style::default().bg(bg)), Rect { height: 2, ..area });
        let button = Rect {
            x: area.x + 1,
            y: area.y + 2,
            width: (settings.width() as u16).min(area.width.saturating_sub(2)),
            height: 1,
        };
        frame.render_widget(Paragraph::new(Span::styled(settings, Style::default().fg(TEXT).bg(HOVER))), button);
        self.areas.settings = button;
    }

    fn draw_chat(&mut self, frame: &mut Frame, area: Rect, client: &Client, support: &Support, plugins: &mut Plugins) {
        frame.render_widget(Block::default().style(Style::default().bg(CHAT)), area);
        let banner = u16::from(self.writing != Writing::New);
        let composer_lines = (self.composer.split('\n').count() as u16).clamp(1, 6);
        let [head, messages, typing, composer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(composer_lines + 2 + banner),
        ])
        .areas(area);
        self.draw_header(frame, head);
        let inner = Rect { x: messages.x + 2, width: messages.width.saturating_sub(3), ..messages };
        self.areas.messages = inner;
        self.draw_messages(frame, inner, client, support, plugins);
        if let Some(open) = &self.open
            && client.typing
        {
            let typing_now = self.store.typing_in(open);
            let text = match typing_now.len() {
                0 => String::new(),
                1 => format!("{} is typing…", typing_now[0]),
                2 => format!("{} and {} are typing…", typing_now[0], typing_now[1]),
                _ => "Several people are typing…".to_owned(),
            };
            frame.render_widget(
                Paragraph::new(Span::styled(
                    format!("  {text}"),
                    Style::default().fg(MUTED).add_modifier(Modifier::ITALIC),
                ))
                .style(Style::default().bg(CHAT)),
                typing,
            );
        }
        self.draw_composer(frame, composer);
    }

    fn draw_header(&mut self, frame: &mut Frame, area: Rect) {
        let (name, topic, is_dm) = match self.open.as_ref().and_then(|id| self.store.channel(id)) {
            Some((c, Some(_))) => (format!("# {}", c.name), c.topic.clone().unwrap_or_default(), false),
            Some((c, None)) => (format!("@ {}", self.store.dm_name(c)), String::new(), true),
            None => ("termiflux".to_owned(), String::new(), false),
        };
        let button = if self.open.is_none() {
            String::new()
        } else if is_dm {
            format!(" {} Profile  F3 ", if self.panel { "▸" } else { "◂" })
        } else {
            format!(" {} Members  F3 ", if self.panel { "▸" } else { "◂" })
        };
        let bw = button.width() as u16;
        let mut spans = vec![Span::styled(format!(" {name}"), Style::default().fg(TEXT).add_modifier(Modifier::BOLD))];
        if !topic.is_empty() {
            spans.push(Span::styled("  │  ", Style::default().fg(FAINT)));
            let room = (area.width as usize).saturating_sub(name.width() + 8 + bw as usize);
            spans.push(Span::styled(fit(topic.lines().next().unwrap_or(""), room), Style::default().fg(MUTED)));
        }
        let focused = matches!(self.focus, Focus::Messages | Focus::Composer);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(spans),
                Line::from(Span::styled(
                    "─".repeat(area.width as usize),
                    Style::default().fg(if focused { ACCENT } else { RAIL }),
                )),
            ])
            .style(Style::default().bg(CHAT)),
            area,
        );
        if bw > 0 {
            let b = Rect { x: area.x + area.width.saturating_sub(bw + 1), y: area.y, width: bw, height: 1 };
            frame.render_widget(Paragraph::new(Span::styled(button, Style::default().fg(TEXT).bg(HOVER))), b);
            self.areas.panel_button = b;
        } else {
            self.areas.panel_button = Rect::default();
        }
    }

    fn draw_messages(
        &mut self,
        frame: &mut Frame,
        inner: Rect,
        client: &Client,
        support: &Support,
        plugins: &mut Plugins,
    ) {
        self.areas.message_rows.clear();
        let Some(open) = self.open.clone() else {
            let lines = vec![
                Line::default(),
                Line::from(Span::styled(
                    format!("Welcome, {}.", self.store.my_name),
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                )),
                Line::default(),
                Line::from(Span::styled(
                    "Pick a server on the left, or DM for your direct messages.",
                    Style::default().fg(MUTED),
                )),
                Line::default(),
                Line::from(Span::styled(
                    "↑/↓ move · Enter open · Tab next pane · F2 settings · F3 side panel · ? keys",
                    Style::default().fg(FAINT),
                )),
            ];
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
            return;
        };
        let width = inner.width.saturating_sub(1) as usize;
        let items = self.layout(&open, width, client, plugins);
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
        // A picked message stays in view.
        if let Some(picked) = &self.picked {
            let mut y = 0;
            let mut span = None;
            for item in &items {
                if item.message() == Some(picked) {
                    span = Some(span.map_or((y, y + item.height()), |(a, _): (usize, usize)| (a, y + item.height())));
                }
                y += item.height();
            }
            if let Some((a, b)) = span {
                let bottom = total - self.scroll;
                if b > bottom {
                    self.scroll = total - b;
                } else if a < bottom.saturating_sub(height) {
                    self.scroll = total.saturating_sub(a + height);
                }
            }
        }
        self.scroll = self.scroll.min(total.saturating_sub(height));
        let bottom = total - self.scroll;
        let top = bottom.saturating_sub(height);
        let mut y = 0usize;
        let mut row = inner.y + (height.saturating_sub(total) as u16);
        for item in items {
            let h = item.height();
            let (start, end) = (y, y + h);
            y = end;
            if end <= top || start >= bottom {
                continue;
            }
            let picked = item.message().is_some() && item.message() == self.picked.as_ref();
            let bg = if picked { HOVER } else { CHAT };
            match item {
                Item::Line(line, id) => {
                    let area = Rect { x: inner.x, y: row, width: inner.width, height: 1 };
                    frame.render_widget(Paragraph::new(line).style(Style::default().bg(bg)), area);
                    if picked && let Some(cell) = frame.buffer_mut().cell_mut((inner.x.saturating_sub(1), row)) {
                        cell.set_char('▎').set_fg(ACCENT);
                    }
                    if let Some(id) = id {
                        self.areas.message_rows.push((area, id));
                    }
                    row += 1;
                }
                Item::Picture { url, rows, cols, .. } => {
                    let visible_from = top.saturating_sub(start);
                    let visible = (end.min(bottom) - start.max(top)) as u16;
                    let area = Rect {
                        x: inner.x + 2,
                        y: row,
                        width: cols.min(inner.width.saturating_sub(2)),
                        height: visible,
                    };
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
                            frame.render_widget(Paragraph::new(Span::styled(what, Style::default().fg(FAINT))), area);
                        }
                    }
                    row += visible;
                }
            }
        }
        if self.scroll > 0 {
            let hint = " ↓ newer messages · End ".to_owned();
            let w = hint.width() as u16;
            frame.render_widget(
                Paragraph::new(Span::styled(hint, Style::default().fg(Color::White).bg(ACCENT))),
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
    fn layout(&self, channel: &str, width: usize, client: &Client, plugins: &mut Plugins) -> Vec<Item> {
        let mut items = Vec::new();
        let Some(list) = self.store.messages.get(channel) else {
            items.push(Item::Line(Line::from(Span::styled("Loading messages…", Style::default().fg(MUTED))), None));
            return items;
        };
        if list.is_empty() {
            let name = self.store.channel(channel).map_or(String::new(), |(c, g)| {
                if g.is_some() { format!("#{}", c.name) } else { self.store.dm_name(c) }
            });
            items.push(Item::Line(
                Line::from(Span::styled(format!("This is the start of {name}."), Style::default().fg(MUTED))),
                None,
            ));
            return items;
        }
        let channel_names = self.store.channel_names();
        let names = markdown::Names { users: &self.store.users, channels: &channel_names };
        let mut previous: Option<&Message> = None;
        let mut last_day = String::new();
        let first_unread = self.store.read.get(channel).map(|r| r.last);
        let mut new_shown = false;
        for m in list {
            let id = Some(m.id.clone());
            let time = chrono::DateTime::parse_from_rfc3339(&m.timestamp).map(|t| t.with_timezone(&chrono::Local)).ok();
            let day = time.map(|t| t.format("%A, %B %-d, %Y").to_string()).unwrap_or_default();
            if !day.is_empty() && day != last_day {
                if previous.is_some() {
                    items.push(Item::Line(Line::default(), None));
                }
                let rule = "─".repeat(width.saturating_sub(day.width() + 4) / 2);
                items.push(Item::Line(
                    Line::from(Span::styled(format!("{rule} {day} {rule}"), Style::default().fg(FAINT))),
                    None,
                ));
                last_day = day;
                previous = None;
            }
            // Where unread messages start (as it was when the channel was opened).
            if !new_shown
                && m.author_id != self.store.me
                && first_unread.is_some_and(|r| r > 0 && m.id.parse::<u64>().unwrap_or(0) > r)
                && self.scroll > 0
            {
                let rule = "─".repeat(width.saturating_sub(5));
                items.push(Item::Line(
                    Line::from(vec![
                        Span::styled(rule, Style::default().fg(PING)),
                        Span::styled(" NEW", Style::default().fg(PING).add_modifier(Modifier::BOLD)),
                    ]),
                    None,
                ));
                new_shown = true;
            }
            let together = previous.is_some_and(|p| {
                p.author_id == m.author_id
                    && m.reply.is_none()
                    && match (snowflake_ms(&p.id), snowflake_ms(&m.id)) {
                        (Some(a), Some(b)) => b.saturating_sub(a) < 7 * 60 * 1000,
                        _ => true,
                    }
            });
            let author = m.nick.clone().unwrap_or_else(|| self.store.name_of(&m.author_id, &m.author));
            if !together {
                if previous.is_some() {
                    items.push(Item::Line(Line::default(), None));
                }
                if let Some((who, excerpt)) = &m.reply {
                    items.push(Item::Line(
                        Line::from(vec![
                            Span::styled("  ╭─ ", Style::default().fg(FAINT)),
                            Span::styled(format!("@{who} "), Style::default().fg(MUTED).add_modifier(Modifier::BOLD)),
                            Span::styled(
                                fit(excerpt, width.saturating_sub(who.width() + 7)),
                                Style::default().fg(MUTED),
                            ),
                        ]),
                        id.clone(),
                    ));
                }
                let mut header = vec![Span::styled(
                    author.clone(),
                    Style::default().fg(name_color(&m.author_id)).add_modifier(Modifier::BOLD),
                )];
                header.extend(mark_spans(&plugins.marks(&m.author_id, "message")));
                if let Some(t) = time {
                    let today = t.date_naive() == chrono::Local::now().date_naive();
                    let clock = if client.clock_24h { "%H:%M" } else { "%-I:%M %p" };
                    let when = if today {
                        format!("Today at {}", t.format(clock))
                    } else {
                        t.format(&format!("%d/%m/%Y {clock}")).to_string()
                    };
                    header.push(Span::styled(format!("  {when}"), Style::default().fg(FAINT)));
                }
                items.push(Item::Line(Line::from(header), id.clone()));
            }
            let mut base = if m.pending { Style::default().fg(FAINT) } else { Style::default().fg(TEXT) };
            if m.mentions_me {
                base = base.fg(Color::Rgb(250, 220, 150));
            }
            let mut body = markdown::render(&m.content, &names, base);
            if m.content.is_empty() {
                body.clear();
            }
            if m.edited
                && let Some(last) = body.last_mut()
            {
                last.spans.push(Span::styled(" (edited)", Style::default().fg(FAINT)));
            }
            for line in body {
                for wrapped in wrap(line, width.saturating_sub(2)) {
                    let mut spans = vec![Span::raw("  ")];
                    spans.extend(wrapped.spans);
                    items.push(Item::Line(Line::from(spans), id.clone()));
                }
            }
            for a in &m.attachments {
                let show =
                    a.is_picture() && client.pictures != Pictures::Off && (!a.is_gif() || client.gifs != Gifs::Off);
                if show {
                    let (rows, cols) = (10.min(width as u16 / 3).max(4), (width as u16).saturating_sub(2).min(40));
                    items.push(Item::Picture { url: a.url.clone(), rows, cols, message: m.id.clone() });
                }
                let size = if a.size > 0 { format!(" · {}", human_size(a.size)) } else { String::new() };
                let icon = if a.is_picture() { "🖼" } else { "📎" };
                items.push(Item::Line(
                    Line::from(vec![
                        Span::raw(format!("  {icon} ")),
                        Span::styled(format!("{}{size}", a.filename), Style::default().fg(MUTED)),
                    ]),
                    id.clone(),
                ));
                for wrapped in wrap(
                    Line::from(Span::styled(
                        a.url.clone(),
                        Style::default().fg(LINK).add_modifier(Modifier::UNDERLINED),
                    )),
                    width.saturating_sub(5),
                ) {
                    let mut spans = vec![Span::raw("     ")];
                    spans.extend(wrapped.spans);
                    items.push(Item::Line(Line::from(spans), id.clone()));
                }
            }
            for url in &m.embeds {
                if m.content.contains(url.as_str()) {
                    continue;
                }
                items.push(Item::Line(
                    Line::from(vec![
                        Span::raw("  🔗 "),
                        Span::styled(
                            fit(url, width.saturating_sub(5)),
                            Style::default().fg(LINK).add_modifier(Modifier::UNDERLINED),
                        ),
                    ]),
                    id.clone(),
                ));
            }
            previous = Some(m);
        }
        items
    }

    fn draw_composer(&mut self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == Focus::Composer;
        let area = Rect {
            x: area.x + 2,
            width: area.width.saturating_sub(4),
            y: area.y,
            height: area.height.saturating_sub(1),
        };
        self.areas.composer = area;
        let mut y = area.y;
        let banner = match &self.writing {
            Writing::New => None,
            Writing::Reply(_, who, _) => Some(format!(" Replying to {who}  ·  Esc to cancel")),
            Writing::Edit(_) => Some(" Editing your message  ·  Enter to save, Esc to cancel".to_owned()),
        };
        if let Some(banner) = banner {
            frame.render_widget(
                Paragraph::new(Span::styled(fit(&banner, area.width as usize), Style::default().fg(MUTED).bg(SIDE)))
                    .style(Style::default().bg(SIDE)),
                Rect { y, height: 1, ..area },
            );
            y += 1;
        }
        let input = Rect { y, height: area.height - (y - area.y), ..area };
        frame.render_widget(Block::default().style(Style::default().bg(INPUT)), input);
        let text_area = Rect {
            x: input.x + 2,
            width: input.width.saturating_sub(3),
            y: input.y + 1,
            height: input.height.saturating_sub(2).max(1),
        };
        let placeholder = match self.open.as_ref().and_then(|id| self.store.channel(id)) {
            _ if crate::api::read_only() => "Read-only: nothing is sent".to_owned(),
            Some((c, Some(_))) => format!("Message #{}", c.name),
            Some((c, None)) => format!("Message @{}", self.store.dm_name(c)),
            None => String::new(),
        };
        let lines: Vec<Line> = if self.composer.is_empty() {
            vec![Line::from(Span::styled(placeholder, Style::default().fg(FAINT)))]
        } else {
            let mut lines: Vec<Line> = Vec::new();
            for raw in self.composer.split('\n') {
                lines.extend(wrap(
                    Line::from(Span::styled(raw.to_owned(), Style::default().fg(TEXT))),
                    text_area.width.saturating_sub(1) as usize,
                ));
            }
            lines
        };
        let skip = lines.len().saturating_sub(text_area.height as usize);
        let shown: Vec<Line> = lines.into_iter().skip(skip).collect();
        let cursor_row = shown.len().saturating_sub(1);
        let cursor_col = if self.composer.is_empty() { 0 } else { shown.last().map_or(0, |l| l.width()) };
        frame.render_widget(Paragraph::new(shown).style(Style::default().bg(INPUT)), text_area);
        if focused {
            frame.set_cursor_position((text_area.x + cursor_col as u16, text_area.y + cursor_row as u16));
        }
        if let Some(notice) = &self.notice {
            let w = (notice.width() as u16 + 2).min(area.width);
            frame.render_widget(
                Paragraph::new(Span::styled(format!(" {notice} "), Style::default().fg(Color::Black).bg(IDLE))),
                Rect { x: area.x + area.width.saturating_sub(w), y: area.y.saturating_sub(1), width: w, height: 1 },
            );
        }
    }

    fn draw_panel(&mut self, frame: &mut Frame, area: Rect, plugins: &mut Plugins) {
        frame.render_widget(Block::default().style(Style::default().bg(SIDE)), area);
        let inner = Rect {
            x: area.x + 2,
            width: area.width.saturating_sub(3),
            y: area.y + 1,
            height: area.height.saturating_sub(1),
        };
        let width = inner.width as usize;
        let mut lines: Vec<Line> = Vec::new();
        match self
            .open
            .as_ref()
            .and_then(|id| self.store.channel(id))
            .map(|(c, g)| (c.clone(), g.map(|g| g.id.clone())))
        {
            Some((_, Some(gid))) => {
                let list = self.store.members.get(&gid);
                match list {
                    Some(list) if !list.items.is_empty() => {
                        for item in &list.items {
                            match item {
                                ListItem::Group { name, count } => {
                                    if !lines.is_empty() {
                                        lines.push(Line::default());
                                    }
                                    lines.push(Line::from(Span::styled(
                                        fit(&format!("{} — {count}", name.to_uppercase()), width),
                                        Style::default().fg(FAINT).add_modifier(Modifier::BOLD),
                                    )));
                                }
                                ListItem::Member { id, name, status } => {
                                    let status =
                                        self.store.presence.get(id).map_or(status.as_str(), |p| p.status.as_str());
                                    let shown = self.store.nicknames.get(id).cloned().unwrap_or_else(|| name.clone());
                                    let style = if status == "offline" {
                                        Style::default().fg(FAINT)
                                    } else {
                                        Style::default().fg(name_color(id))
                                    };
                                    let mut spans = vec![
                                        Span::styled(
                                            format!("{} ", status_dot(status)),
                                            Style::default().fg(status_color(status)),
                                        ),
                                        Span::styled(fit(&shown, width.saturating_sub(2)), style),
                                    ];
                                    spans.extend(mark_spans(&plugins.marks(id, "member_list")));
                                    if let Some(custom) = self.store.presence.get(id).and_then(|p| p.custom.clone()) {
                                        lines.push(Line::from(std::mem::take(&mut spans)));
                                        lines.push(Line::from(Span::styled(
                                            format!("  {}", fit(&custom, width.saturating_sub(2))),
                                            Style::default().fg(FAINT),
                                        )));
                                    } else {
                                        lines.push(Line::from(spans));
                                    }
                                }
                            }
                        }
                    }
                    _ if self.gateway.is_none() => {
                        // The demo: everyone it knows.
                        lines.push(Line::from(Span::styled(
                            "MEMBERS",
                            Style::default().fg(FAINT).add_modifier(Modifier::BOLD),
                        )));
                        let mut people: Vec<(String, String)> = self
                            .store
                            .users
                            .iter()
                            .map(|(id, name)| (id.clone(), self.store.name_of(id, name)))
                            .collect();
                        people.sort_by(|a, b| a.1.cmp(&b.1));
                        for (id, name) in &people {
                            let status = self.store.status_of(id).to_owned();
                            lines.push(Line::from(vec![
                                Span::styled(
                                    format!("{} ", status_dot(&status)),
                                    Style::default().fg(status_color(&status)),
                                ),
                                Span::styled(name.clone(), Style::default().fg(name_color(id))),
                            ]));
                            if let Some(last) = lines.last_mut() {
                                last.spans.extend(mark_spans(&plugins.marks(id, "member_list")));
                            }
                        }
                    }
                    _ => lines.push(Line::from(Span::styled("Loading members…", Style::default().fg(MUTED)))),
                }
            }
            Some((c, None)) if c.recipients.len() == 1 => {
                let user = &c.recipients[0];
                let status = self.store.status_of(user).to_owned();
                let name = self.store.name_of(user, "someone");
                let mut title =
                    vec![Span::styled(fit(&name, width), Style::default().fg(TEXT).add_modifier(Modifier::BOLD))];
                title.extend(mark_spans(&plugins.marks(user, "profile")));
                lines.push(Line::from(title));
                let profile = self.profiles.get(user).and_then(|p| p.clone());
                let handle = profile.as_ref().and_then(|p| p["user"]["username"].as_str()).map(str::to_owned);
                if let Some(handle) = handle {
                    lines.push(Line::from(Span::styled(fit(&format!("@{handle}"), width), Style::default().fg(MUTED))));
                }
                if self.store.nicknames.contains_key(user) {
                    lines.push(Line::from(Span::styled(
                        "(your nickname for them)",
                        Style::default().fg(FAINT).add_modifier(Modifier::ITALIC),
                    )));
                }
                lines.push(Line::default());
                lines.push(Line::from(vec![
                    Span::styled(format!("{} ", status_dot(&status)), Style::default().fg(status_color(&status))),
                    Span::styled(
                        match status.as_str() {
                            "online" => "Online",
                            "idle" => "Idle",
                            "dnd" => "Do not disturb",
                            _ => "Offline",
                        },
                        Style::default().fg(MUTED),
                    ),
                ]));
                if let Some(custom) = self.store.presence.get(user).and_then(|p| p.custom.clone()) {
                    for l in wrap(Line::from(Span::styled(custom, Style::default().fg(TEXT))), width) {
                        lines.push(l);
                    }
                }
                let profile_part = |key: &str| {
                    profile
                        .as_ref()
                        .and_then(|p| {
                            p["user_profile"][key].as_str().or(p["profile"][key].as_str()).or(p[key].as_str())
                        })
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                };
                if let Some(pronouns) = profile_part("pronouns") {
                    lines.push(Line::default());
                    lines.push(Line::from(Span::styled(
                        "PRONOUNS",
                        Style::default().fg(FAINT).add_modifier(Modifier::BOLD),
                    )));
                    lines.push(Line::from(Span::styled(fit(&pronouns, width), Style::default().fg(TEXT))));
                }
                match (profile_part("bio"), self.profiles.get(user)) {
                    (Some(bio), _) => {
                        lines.push(Line::default());
                        lines.push(Line::from(Span::styled(
                            "ABOUT ME",
                            Style::default().fg(FAINT).add_modifier(Modifier::BOLD),
                        )));
                        let names = markdown::Names { users: &self.store.users, channels: &HashMap::new() };
                        for line in markdown::render(&bio, &names, Style::default().fg(TEXT)) {
                            lines.extend(wrap(line, width));
                        }
                    }
                    (None, Some(None)) if self.jobs.is_some() => {
                        lines.push(Line::from(Span::styled("Loading the profile…", Style::default().fg(FAINT))))
                    }
                    _ => {}
                }
            }
            Some((c, None)) => {
                lines.push(Line::from(Span::styled(
                    format!("MEMBERS — {}", c.recipients.len() + 1),
                    Style::default().fg(FAINT).add_modifier(Modifier::BOLD),
                )));
                for user in c.recipients.iter().chain(std::iter::once(&self.store.me)) {
                    let status = self.store.status_of(user).to_owned();
                    let name = if user == &self.store.me {
                        self.store.my_name.clone()
                    } else {
                        self.store.name_of(user, "someone")
                    };
                    lines.push(Line::from(vec![
                        Span::styled(format!("{} ", status_dot(&status)), Style::default().fg(status_color(&status))),
                        Span::styled(fit(&name, width.saturating_sub(2)), Style::default().fg(name_color(user))),
                    ]));
                }
            }
            None => {}
        }
        frame.render_widget(Paragraph::new(lines).style(Style::default().bg(SIDE)), inner);
    }
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let lines = [
        ("Anywhere", ""),
        ("Tab / Shift+Tab", "next / previous pane"),
        ("F2 or Ctrl+S", "settings"),
        ("F3 or Ctrl+B", "side panel: members, or the profile in a DM"),
        ("Ctrl+C", "quit"),
        ("", ""),
        ("Not writing", ""),
        ("↑ ↓ / j k", "move"),
        ("Enter / →", "open"),
        ("← / Esc", "back"),
        ("i", "write a message"),
        ("s · m · ? · q", "settings · side panel · these keys · quit"),
        ("", ""),
        ("In a conversation", ""),
        ("↑ ↓", "pick a message"),
        ("r / Enter", "reply to it"),
        ("e", "edit it (yours)"),
        ("d", "delete it (yours)"),
        ("PgUp PgDn · End", "scroll · back to the newest"),
        ("", ""),
        ("Writing", ""),
        ("Enter", "send (Alt+Enter: new line)"),
        ("↑ in an empty box", "edit your last message"),
        ("Esc", "stop replying / editing, then leave the box"),
    ];
    let width = 64.min(area.width.saturating_sub(4));
    let height = (lines.len() as u16 + 4).min(area.height.saturating_sub(2));
    let r = Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height };
    frame.render_widget(Clear, r);
    let text: Vec<Line> = lines
        .iter()
        .map(|(k, v)| {
            if v.is_empty() {
                Line::from(Span::styled(k.to_string(), Style::default().fg(TEXT).add_modifier(Modifier::BOLD)))
            } else {
                Line::from(vec![
                    Span::styled(format!("  {k:<20}"), Style::default().fg(ACCENT)),
                    Span::styled(v.to_string(), Style::default().fg(MUTED)),
                ])
            }
        })
        .collect();
    let block = Block::default()
        .title(Span::styled(" Keys (any key to close) ", Style::default().fg(TEXT).add_modifier(Modifier::BOLD)))
        .borders(ratatui::widgets::Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().bg(SIDE));
    frame.render_widget(Paragraph::new(text).block(block), r);
}

enum Item {
    /// A line, and the message it belongs to.
    Line(Line<'static>, Option<String>),
    Picture {
        url: String,
        rows: u16,
        cols: u16,
        message: String,
    },
}

impl Item {
    fn height(&self) -> usize {
        match self {
            Item::Line(..) => 1,
            Item::Picture { rows, .. } => *rows as usize,
        }
    }

    fn message(&self) -> Option<&String> {
        match self {
            Item::Line(_, id) => id.as_ref(),
            Item::Picture { message, .. } => Some(message),
        }
    }
}

/// What plugins put after a name, as spans (in their colours, else faint).
fn mark_spans(marks: &[Mark]) -> Vec<Span<'static>> {
    marks
        .iter()
        .map(|m| {
            let color = m.color.map_or(FAINT, |(r, g, b)| Color::Rgb(r, g, b));
            Span::styled(format!(" {}", m.text), Style::default().fg(color))
        })
        .collect()
}

fn marks_text(marks: &[Mark]) -> String {
    marks.iter().map(|m| format!(" {}", m.text)).collect()
}

/// A server's initials, as its tile shows them.
fn initials(name: &str) -> String {
    let letters: String =
        name.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(2).collect();
    if letters.is_empty() { "?".into() } else { letters.to_uppercase() }
}

/// The colour of a server's tile: one of a few, the same for the same name.
fn tile_color(name: &str) -> Color {
    const COLORS: [Color; 8] = [
        Color::Rgb(88, 101, 242),
        Color::Rgb(59, 150, 90),
        Color::Rgb(200, 64, 70),
        Color::Rgb(196, 128, 24),
        Color::Rgb(186, 64, 136),
        Color::Rgb(26, 140, 128),
        Color::Rgb(136, 84, 184),
        Color::Rgb(44, 120, 180),
    ];
    let hash = name.bytes().fold(2_166_136_261_u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619));
    COLORS[hash as usize % COLORS.len()]
}

fn dim(color: Color, by: f32) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb((r as f32 * by) as u8, (g as f32 * by) as u8, (b as f32 * by) as u8),
        other => other,
    }
}

fn status_dot(status: &str) -> &'static str {
    match status {
        "online" | "idle" | "dnd" => "●",
        _ => "○",
    }
}

fn status_color(status: &str) -> Color {
    match status {
        "online" => ONLINE,
        "idle" => IDLE,
        "dnd" => DND,
        _ => FAINT,
    }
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
