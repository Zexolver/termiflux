//! What termiflux knows about your Fluxer account: servers (in your folders' order), their
//! channels, direct messages, and the messages of the channels you opened. Built from the
//! gateway's READY and kept up to date by its events.

use std::collections::HashMap;

use serde_json::Value;

/// Fluxer's channel kinds (as Discord's).
pub mod kind {
    pub const TEXT: u64 = 0;
    pub const DM: u64 = 1;
    pub const VOICE: u64 = 2;
    pub const GROUP_DM: u64 = 3;
    pub const CATEGORY: u64 = 4;
    pub const ANNOUNCEMENT: u64 = 5;
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub id: String,
    pub kind: u64,
    pub name: String,
    pub position: i64,
    pub parent: Option<String>,
    pub topic: Option<String>,
    pub last_message: u64,
}

impl Channel {
    /// Whether it holds messages to read and write (not a voice channel or a category).
    pub fn is_text(&self) -> bool {
        matches!(self.kind, kind::TEXT | kind::ANNOUNCEMENT | kind::DM | kind::GROUP_DM)
    }
}

#[derive(Clone, Debug)]
pub struct Guild {
    pub id: String,
    pub name: String,
    /// In the order shown: categories, each followed by its channels, after the channels
    /// without one.
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug)]
pub struct Folder {
    /// None for servers outside any folder.
    pub name: Option<String>,
    pub color: Option<u32>,
    pub guilds: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Attachment {
    pub filename: String,
    pub url: String,
    pub content_type: Option<String>,
    pub size: u64,
}

impl Attachment {
    pub fn is_picture(&self) -> bool {
        self.content_type.as_deref().is_some_and(|t| t.starts_with("image/"))
            || [".png", ".jpg", ".jpeg", ".webp", ".gif"]
                .iter()
                .any(|e| self.filename.to_ascii_lowercase().ends_with(e))
    }

    pub fn is_gif(&self) -> bool {
        self.content_type.as_deref() == Some("image/gif") || self.filename.to_ascii_lowercase().ends_with(".gif")
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub channel: String,
    pub author_id: String,
    pub author: String,
    pub content: String,
    pub timestamp: String,
    pub edited: bool,
    pub attachments: Vec<Attachment>,
    /// Links of embeds (a GIF from a picker, a video, a site's preview).
    pub embeds: Vec<String>,
    /// The message it answers: its author and the start of its text.
    pub reply: Option<(String, String)>,
    /// Not yet confirmed by the server (sent from here, still on its way).
    pub pending: bool,
    pub nonce: Option<String>,
}

#[derive(Default)]
pub struct Store {
    pub me: String,
    pub my_name: String,
    pub guilds: Vec<Guild>,
    pub folders: Vec<Folder>,
    pub dms: Vec<Channel>,
    /// Names of people seen: id → name shown.
    pub users: HashMap<String, String>,
    /// Messages of channels opened, oldest first.
    pub messages: HashMap<String, Vec<Message>>,
    /// Channels whose history was asked for.
    pub loaded: std::collections::HashSet<String>,
    /// Who is typing where, until when.
    pub typing: HashMap<String, Vec<(String, std::time::Instant)>>,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// A user's name as shown: their display name, else their username.
pub fn user_name(user: &Value) -> String {
    text(user, "global_name").or_else(|| text(user, "username")).unwrap_or_else(|| "someone".into())
}

fn snowflake(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_str).and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn channel(c: &Value, users: &HashMap<String, String>, me: &str) -> Option<Channel> {
    let id = text(c, "id")?;
    let kind = c.get("type").and_then(Value::as_u64).unwrap_or(0);
    let name = match text(c, "name") {
        Some(name) => name,
        // A DM is named after who it is with.
        None => {
            let mut names: Vec<String> = c
                .get("recipients")
                .and_then(Value::as_array)
                .map(|r| r.iter().filter(|u| text(u, "id").as_deref() != Some(me)).map(user_name).collect())
                .unwrap_or_default();
            if names.is_empty() {
                names = c
                    .get("recipient_ids")
                    .and_then(Value::as_array)
                    .map(|r| r.iter().filter_map(Value::as_str).filter_map(|id| users.get(id).cloned()).collect())
                    .unwrap_or_default();
            }
            if names.is_empty() { "(nobody)".to_owned() } else { names.join(", ") }
        }
    };
    Some(Channel {
        id,
        kind,
        name,
        position: c.get("position").and_then(Value::as_i64).unwrap_or(0),
        parent: text(c, "parent_id"),
        topic: text(c, "topic"),
        last_message: snowflake(c, "last_message_id"),
    })
}

/// A server's channels in the order they're shown.
fn order_channels(mut all: Vec<Channel>) -> Vec<Channel> {
    all.sort_by_key(|c| (c.position, c.id.parse::<u64>().unwrap_or(0)));
    let categories: Vec<Channel> = all.iter().filter(|c| c.kind == kind::CATEGORY).cloned().collect();
    let mut out: Vec<Channel> = all
        .iter()
        .filter(|c| {
            c.kind != kind::CATEGORY && c.parent.as_ref().is_none_or(|p| !categories.iter().any(|k| &k.id == p))
        })
        .cloned()
        .collect();
    for category in categories {
        let inside: Vec<Channel> = all.iter().filter(|c| c.parent.as_ref() == Some(&category.id)).cloned().collect();
        out.push(category);
        out.extend(inside);
    }
    out
}

fn guild(g: &Value, users: &HashMap<String, String>, me: &str) -> Option<Guild> {
    let props = g.get("properties").unwrap_or(g);
    let id = text(g, "id").or_else(|| text(props, "id"))?;
    let name = text(props, "name").or_else(|| text(g, "name")).unwrap_or_else(|| "(server)".into());
    let channels = g
        .get("channels")
        .and_then(Value::as_array)
        .map(|cs| cs.iter().filter_map(|c| channel(c, users, me)).collect())
        .unwrap_or_default();
    Some(Guild { id, name, channels: order_channels(channels) })
}

pub fn message(m: &Value) -> Option<Message> {
    let author = m.get("author").cloned().unwrap_or(Value::Null);
    let attachments = m
        .get("attachments")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|a| {
                    Some(Attachment {
                        filename: text(a, "filename").unwrap_or_else(|| "file".into()),
                        url: text(a, "url").or_else(|| text(a, "proxy_url"))?,
                        content_type: text(a, "content_type"),
                        size: a.get("size").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let embeds = m
        .get("embeds")
        .and_then(Value::as_array)
        .map(|e| {
            e.iter().filter_map(|e| text(e, "url").or_else(|| e.get("video").and_then(|v| text(v, "url")))).collect()
        })
        .unwrap_or_default();
    let reply = m.get("referenced_message").filter(|r| r.is_object()).map(|r| {
        let excerpt: String = text(r, "content").unwrap_or_default().chars().take(60).collect();
        (user_name(r.get("author").unwrap_or(&Value::Null)), excerpt)
    });
    Some(Message {
        id: text(m, "id")?,
        channel: text(m, "channel_id").unwrap_or_default(),
        author_id: text(&author, "id").unwrap_or_default(),
        author: user_name(&author),
        content: text(m, "content").unwrap_or_default(),
        timestamp: text(m, "timestamp").unwrap_or_default(),
        edited: m.get("edited_timestamp").is_some_and(|t| !t.is_null()),
        attachments,
        embeds,
        reply,
        pending: false,
        nonce: text(m, "nonce"),
    })
}

impl Store {
    /// Everything from the gateway's READY.
    pub fn ready(&mut self, data: &Value) {
        let user = &data["user"];
        self.me = text(user, "id").unwrap_or_default();
        self.my_name = user_name(user);
        for u in data.get("users").and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = text(u, "id") {
                self.users.insert(id, user_name(u));
            }
        }
        let guilds: Vec<Guild> = data
            .get("guilds")
            .and_then(Value::as_array)
            .map(|gs| {
                gs.iter()
                    .filter(|g| g.get("unavailable") != Some(&Value::Bool(true)))
                    .filter_map(|g| guild(g, &self.users, &self.me))
                    .collect()
            })
            .unwrap_or_default();
        // Folders, in your order; servers in none come after, each on its own.
        let mut folders = Vec::new();
        let settings = &data["user_settings"];
        for f in settings.get("guild_folders").and_then(Value::as_array).into_iter().flatten() {
            let ids: Vec<String> = f
                .get("guild_ids")
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter()
                        .filter_map(|i| i.as_str().map(str::to_owned).or_else(|| i.as_u64().map(|n| n.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            let real_folder = f.get("id").and_then(Value::as_i64).is_some_and(|id| id >= 0) && !ids.is_empty();
            if real_folder && (text(f, "name").is_some() || ids.len() > 1) {
                folders.push(Folder {
                    name: text(f, "name"),
                    color: f.get("color").and_then(Value::as_u64).map(|c| c as u32),
                    guilds: ids,
                });
            } else {
                folders.extend(ids.into_iter().map(|id| Folder { name: None, color: None, guilds: vec![id] }));
            }
        }
        for g in &guilds {
            if !folders.iter().any(|f| f.guilds.contains(&g.id)) {
                folders.push(Folder { name: None, color: None, guilds: vec![g.id.clone()] });
            }
        }
        folders.retain_mut(|f| {
            f.guilds.retain(|id| guilds.iter().any(|g| &g.id == id));
            !f.guilds.is_empty()
        });
        self.folders = folders;
        self.guilds = guilds;
        self.dms = data
            .get("private_channels")
            .and_then(Value::as_array)
            .map(|cs| cs.iter().filter_map(|c| channel(c, &self.users, &self.me)).collect())
            .unwrap_or_default();
        self.sort_dms();
    }

    fn sort_dms(&mut self) {
        self.dms.sort_by(|a, b| b.last_message.cmp(&a.last_message));
    }

    pub fn guild(&self, id: &str) -> Option<&Guild> {
        self.guilds.iter().find(|g| g.id == id)
    }

    /// A channel by id, with the server it is in (none for a DM).
    pub fn channel(&self, id: &str) -> Option<(&Channel, Option<&Guild>)> {
        if let Some(dm) = self.dms.iter().find(|c| c.id == id) {
            return Some((dm, None));
        }
        self.guilds.iter().find_map(|g| g.channels.iter().find(|c| c.id == id).map(|c| (c, Some(g))))
    }

    /// The history the server sent (newest first, as it does).
    pub fn history(&mut self, channel: &str, newest_first: &Value) {
        let mut list: Vec<Message> =
            newest_first.as_array().map(|ms| ms.iter().rev().filter_map(message).collect()).unwrap_or_default();
        // Messages that came live while the history was on its way stay.
        if let Some(had) = self.messages.get(channel) {
            for m in had {
                if !list.iter().any(|l| l.id == m.id) {
                    list.push(m.clone());
                }
            }
        }
        list.sort_by_key(|m| (m.pending, m.id.parse::<u64>().unwrap_or(u64::MAX)));
        self.messages.insert(channel.to_owned(), list);
    }

    /// A message sent from here, shown at once until the server confirms it.
    pub fn pending(&mut self, channel: &str, content: &str, nonce: &str) {
        let m = Message {
            id: format!("pending-{nonce}"),
            channel: channel.to_owned(),
            author_id: self.me.clone(),
            author: self.my_name.clone(),
            content: content.to_owned(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            edited: false,
            attachments: Vec::new(),
            embeds: Vec::new(),
            reply: None,
            pending: true,
            nonce: Some(nonce.to_owned()),
        };
        self.messages.entry(channel.to_owned()).or_default().push(m);
    }

    /// Sending failed: the pending message goes, with its text back to the caller.
    pub fn failed(&mut self, channel: &str, nonce: &str) {
        if let Some(list) = self.messages.get_mut(channel) {
            list.retain(|m| m.nonce.as_deref() != Some(nonce) || !m.pending);
        }
    }

    /// A gateway event. Returns the channel it changed, if any.
    pub fn event(&mut self, name: &str, d: &Value) -> Option<String> {
        match name {
            "MESSAGE_CREATE" => {
                let m = message(d)?;
                let channel = m.channel.clone();
                self.users.entry(m.author_id.clone()).or_insert_with(|| m.author.clone());
                if let Some(dm) = self.dms.iter_mut().find(|c| c.id == channel) {
                    dm.last_message = m.id.parse().unwrap_or(0);
                    self.sort_dms();
                }
                self.typing.entry(channel.clone()).or_default().retain(|(who, _)| who != &m.author_id);
                let list = self.messages.entry(channel.clone()).or_default();
                // Our own message coming back: it replaces the pending one.
                if let Some(nonce) = &m.nonce
                    && let Some(at) = list.iter().position(|p| p.pending && p.nonce.as_ref() == Some(nonce))
                {
                    list[at] = m;
                } else if !list.iter().any(|x| x.id == m.id) {
                    list.push(m);
                }
                Some(channel)
            }
            "MESSAGE_UPDATE" => {
                let id = text(d, "id")?;
                let channel = text(d, "channel_id")?;
                let list = self.messages.get_mut(&channel)?;
                let at = list.iter().position(|m| m.id == id)?;
                if let Some(content) = d.get("content").and_then(Value::as_str) {
                    list[at].content = content.to_owned();
                    list[at].edited = true;
                }
                if let Some(updated) = message(d).filter(|u| !u.attachments.is_empty() || !u.embeds.is_empty()) {
                    list[at].attachments = updated.attachments;
                    list[at].embeds = updated.embeds;
                }
                Some(channel)
            }
            "MESSAGE_DELETE" => {
                let (id, channel) = (text(d, "id")?, text(d, "channel_id")?);
                self.messages.get_mut(&channel)?.retain(|m| m.id != id);
                Some(channel)
            }
            "TYPING_START" => {
                let (channel, user) = (text(d, "channel_id")?, text(d, "user_id")?);
                if user == self.me {
                    return None;
                }
                if let Some(member) = d.get("member").and_then(|m| m.get("user")) {
                    self.users.insert(user.clone(), user_name(member));
                }
                let list = self.typing.entry(channel.clone()).or_default();
                list.retain(|(who, _)| who != &user);
                list.push((user, std::time::Instant::now() + std::time::Duration::from_secs(10)));
                Some(channel)
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                let c = channel(d, &self.users, &self.me)?;
                match text(d, "guild_id") {
                    None => match self.dms.iter_mut().find(|x| x.id == c.id) {
                        Some(old) => *old = c,
                        None => {
                            self.dms.push(c);
                            self.sort_dms();
                        }
                    },
                    Some(gid) => {
                        let g = self.guilds.iter_mut().find(|g| g.id == gid)?;
                        let mut all: Vec<Channel> = g.channels.drain(..).filter(|x| x.id != c.id).collect();
                        all.push(c);
                        g.channels = order_channels(all);
                    }
                }
                None
            }
            "CHANNEL_DELETE" => {
                let id = text(d, "id")?;
                self.dms.retain(|c| c.id != id);
                for g in &mut self.guilds {
                    g.channels.retain(|c| c.id != id);
                }
                None
            }
            "GUILD_CREATE" => {
                let g = guild(d, &self.users, &self.me)?;
                if !self.folders.iter().any(|f| f.guilds.contains(&g.id)) {
                    self.folders.push(Folder { name: None, color: None, guilds: vec![g.id.clone()] });
                }
                self.guilds.retain(|x| x.id != g.id);
                self.guilds.push(g);
                None
            }
            "GUILD_DELETE" => {
                let id = text(d, "id")?;
                self.guilds.retain(|g| g.id != id);
                for f in &mut self.folders {
                    f.guilds.retain(|g| g != &id);
                }
                self.folders.retain(|f| !f.guilds.is_empty());
                None
            }
            _ => None,
        }
    }

    /// Every channel's name by id (for `<#id>` mentions).
    pub fn channel_names(&self) -> HashMap<String, String> {
        self.guilds
            .iter()
            .flat_map(|g| g.channels.iter())
            .chain(&self.dms)
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect()
    }

    /// Who is typing in `channel` now, by name.
    pub fn typing_in(&self, channel: &str) -> Vec<String> {
        let now = std::time::Instant::now();
        self.typing
            .get(channel)
            .map(|list| {
                list.iter()
                    .filter(|(_, until)| *until > now)
                    .map(|(who, _)| self.users.get(who).cloned().unwrap_or_else(|| "someone".into()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ready() -> Value {
        json!({
            "user": { "id": "1", "username": "me", "global_name": "Me" },
            "guilds": [
                { "id": "10", "properties": { "name": "Alpha" }, "channels": [
                    { "id": "102", "type": 0, "name": "second", "position": 1, "parent_id": "100" },
                    { "id": "100", "type": 4, "name": "Text", "position": 0 },
                    { "id": "101", "type": 0, "name": "first", "position": 0, "parent_id": "100" },
                    { "id": "103", "type": 0, "name": "loose", "position": 0 },
                ]},
                { "id": "20", "properties": { "name": "Beta" }, "channels": [] },
                { "id": "30", "properties": { "name": "Gamma" }, "channels": [] },
            ],
            "private_channels": [
                { "id": "50", "type": 1, "recipients": [{ "id": "2", "username": "ann" }], "last_message_id": "500" },
                { "id": "51", "type": 1, "recipients": [{ "id": "3", "username": "bob", "global_name": "Bob" }], "last_message_id": "900" },
            ],
            "user_settings": { "guild_folders": [
                { "id": 7, "name": "Fun", "guild_ids": ["30", "10"] },
                { "id": -1, "guild_ids": ["20"] },
            ]},
        })
    }

    #[test]
    fn ready_gives_folders_channels_and_dms_in_order() {
        let mut store = Store::default();
        store.ready(&ready());
        assert_eq!(store.my_name, "Me");
        assert_eq!(store.folders[0].name.as_deref(), Some("Fun"));
        assert_eq!(store.folders[0].guilds, ["30", "10"]);
        assert_eq!(store.folders[1].guilds, ["20"]);
        let names: Vec<_> = store.guild("10").unwrap().channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["loose", "Text", "first", "second"]);
        let dms: Vec<_> = store.dms.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(dms, ["Bob", "ann"], "the newest conversation first");
    }

    #[test]
    fn messages_come_in_order_and_ours_replace_their_pending_copy() {
        let mut store = Store::default();
        store.ready(&ready());
        let msg = |id: &str, content: &str| json!({ "id": id, "channel_id": "50", "author": { "id": "2", "username": "ann" }, "content": content, "timestamp": "2026-12-11T10:00:00Z" });
        store.history("50", &json!([msg("12", "two"), msg("11", "one")]));
        let contents = |s: &Store| s.messages["50"].iter().map(|m| m.content.clone()).collect::<Vec<_>>();
        assert_eq!(contents(&store), ["one", "two"]);
        store.pending("50", "mine", "n1");
        assert!(store.messages["50"].last().unwrap().pending);
        let mut echo = msg("1000", "mine");
        echo["nonce"] = json!("n1");
        echo["author"] = json!({ "id": "1", "username": "me" });
        assert_eq!(store.event("MESSAGE_CREATE", &echo).as_deref(), Some("50"));
        assert_eq!(contents(&store), ["one", "two", "mine"]);
        assert!(!store.messages["50"][2].pending);
        assert_eq!(store.dms[0].id, "50", "the DM with the newest message comes first");
        store.event("MESSAGE_DELETE", &json!({ "id": "11", "channel_id": "50" }));
        assert_eq!(contents(&store), ["two", "mine"]);
    }
}
