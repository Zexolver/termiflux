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
    /// Who a DM is with (their ids, without you).
    pub recipients: Vec<String>,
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
    /// Role names by id (for the member list's groups).
    pub roles: HashMap<String, String>,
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
    /// Whether it pings you (you, or everyone).
    pub mentions_me: bool,
    /// The author's nickname in the server it was sent in.
    pub nick: Option<String>,
}

/// How far you've read a channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Read {
    /// The last message read.
    pub last: u64,
    /// Pings since.
    pub mentions: u32,
}

/// Someone's presence: `online`, `idle`, `dnd` or `offline`, and their custom status.
#[derive(Clone, Debug, Default)]
pub struct Presence {
    pub status: String,
    pub custom: Option<String>,
    /// On a phone (all Fluxer says of the platform).
    pub mobile: bool,
}

/// One entry of a server's member list: a heading (a role, "Online") or a member.
#[derive(Clone, Debug)]
pub enum ListItem {
    Group { name: String, count: u64 },
    Member { id: String, name: String, status: String },
}

/// A server's member list as the gateway sends it (the first hundred).
#[derive(Clone, Debug, Default)]
pub struct MemberList {
    pub channel: String,
    pub items: Vec<ListItem>,
    pub online: u64,
    pub total: u64,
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
    /// Nicknames you gave friends: user id → nickname.
    pub nicknames: HashMap<String, String>,
    /// DMs you pinned, in order.
    pub pinned_dms: Vec<String>,
    pub read: HashMap<String, Read>,
    pub presence: HashMap<String, Presence>,
    /// Member lists of servers, as asked for.
    pub members: HashMap<String, MemberList>,
    /// Your account as Fluxer has it (display name, bio, pronouns…).
    pub me_user: Value,
    /// Your settings as Fluxer has them (status, custom status…).
    pub my_settings: Value,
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
    let mut recipients: Vec<String> = c
        .get("recipients")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(|u| text(u, "id")).filter(|id| id != me).collect())
        .unwrap_or_default();
    if recipients.is_empty() {
        recipients = c
            .get("recipient_ids")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).filter(|id| *id != me).map(str::to_owned).collect())
            .unwrap_or_default();
    }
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
        recipients,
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
    let roles = g
        .get("roles")
        .or_else(|| props.get("roles"))
        .and_then(Value::as_array)
        .map(|rs| rs.iter().filter_map(|r| Some((text(r, "id")?, text(r, "name")?))).collect())
        .unwrap_or_default();
    Some(Guild { id, name, channels: order_channels(channels), roles })
}

pub fn message(m: &Value) -> Option<Message> {
    message_for(m, "")
}

/// A message as `me` sees it (whether it pings them).
pub fn message_for(m: &Value, me: &str) -> Option<Message> {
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
        mentions_me: !me.is_empty()
            && (m.get("mention_everyone").and_then(Value::as_bool) == Some(true)
                || m.get("mentions")
                    .and_then(Value::as_array)
                    .is_some_and(|ms| ms.iter().any(|u| text(u, "id").as_deref() == Some(me)))),
        nick: m.get("member").and_then(|mb| text(mb, "nick")),
    })
}

impl Store {
    /// Everything from the gateway's READY.
    pub fn ready(&mut self, data: &Value) {
        let user = &data["user"];
        self.me = text(user, "id").unwrap_or_default();
        self.my_name = user_name(user);
        self.users.insert(self.me.clone(), self.my_name.clone());
        self.me_user = user.clone();
        self.my_settings = data.get("user_settings").cloned().unwrap_or(Value::Null);
        for u in data.get("users").and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = text(u, "id") {
                self.users.insert(id, user_name(u));
            }
        }
        // People in DMs and friends, by name.
        let recipients = data
            .get("private_channels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|c| c.get("recipients").and_then(Value::as_array).into_iter().flatten());
        let friends =
            data.get("relationships").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r.get("user"));
        for u in recipients.chain(friends) {
            if let Some(id) = text(u, "id") {
                self.users.insert(id, user_name(u));
            }
        }
        self.nicknames.clear();
        for r in data.get("relationships").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(id), Some(nick)) = (text(r, "id"), text(r, "nickname")) {
                self.nicknames.insert(id, nick);
            }
        }
        self.pinned_dms = data
            .get("pinned_dms")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        self.read.clear();
        for r in data.get("read_states").and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = text(r, "id") {
                let mentions = r.get("mention_count").and_then(Value::as_u64).unwrap_or(0) as u32;
                self.read.insert(id, Read { last: snowflake(r, "last_message_id"), mentions });
            }
        }
        self.presence.clear();
        for p in data.get("presences").and_then(Value::as_array).into_iter().flatten() {
            self.presence_update(p);
        }
        for g in data.get("guilds").and_then(Value::as_array).into_iter().flatten() {
            for p in g.get("presences").and_then(Value::as_array).into_iter().flatten() {
                self.presence_update(p);
            }
            for m in g.get("members").and_then(Value::as_array).into_iter().flatten() {
                if let Some(u) = m.get("user")
                    && let Some(id) = text(u, "id")
                {
                    self.users.entry(id).or_insert_with(|| user_name(u));
                }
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

    fn presence_update(&mut self, p: &Value) {
        let Some(id) = p.get("user").and_then(|u| text(u, "id")).or_else(|| text(p, "user_id")) else { return };
        let entry = self.presence.entry(id).or_default();
        if let Some(status) = text(p, "status") {
            entry.status = status;
        }
        if let Some(mobile) = p.get("mobile").and_then(Value::as_bool) {
            entry.mobile = mobile;
        }
        if let Some(custom) = p.get("custom_status") {
            entry.custom = if custom.is_null() {
                None
            } else {
                let emoji = text(custom, "emoji_name").map(|e| format!("{e} ")).unwrap_or_default();
                text(custom, "text")
                    .map(|t| format!("{emoji}{t}"))
                    .or_else(|| (!emoji.is_empty()).then(|| emoji.trim().to_owned()))
            };
        }
    }

    /// A person's name as you see it: the nickname you gave them, else theirs.
    pub fn name_of(&self, user: &str, fallback: &str) -> String {
        self.nicknames
            .get(user)
            .cloned()
            .unwrap_or_else(|| self.users.get(user).cloned().unwrap_or_else(|| fallback.to_owned()))
    }

    /// A DM's name: who it's with, by the names you see (nicknames first); a group's own name.
    pub fn dm_name(&self, c: &Channel) -> String {
        if c.kind == kind::GROUP_DM && !c.name.is_empty() && c.name != "(nobody)" && !c.recipients.is_empty() {
            let named_by_people =
                c.recipients.iter().filter_map(|r| self.users.get(r)).cloned().collect::<Vec<_>>().join(", ");
            if c.name != named_by_people {
                return c.name.clone();
            }
        }
        if c.recipients.is_empty() {
            return c.name.clone();
        }
        c.recipients.iter().map(|r| self.name_of(r, "someone")).collect::<Vec<_>>().join(", ")
    }

    /// Everyone's presence, as plugins see it.
    pub fn presences_for_plugins(&self) -> Vec<Value> {
        self.presence
            .iter()
            .map(|(id, p)| {
                crate::plugins::presence(id, if p.status.is_empty() { "offline" } else { &p.status }, p.mobile)
            })
            .collect()
    }

    /// Someone's status (`online`, `idle`, `dnd`, `offline`).
    pub fn status_of(&self, user: &str) -> &str {
        self.presence.get(user).map_or("offline", |p| if p.status.is_empty() { "offline" } else { p.status.as_str() })
    }

    /// Whether `channel` has messages you haven't read.
    pub fn unread(&self, channel: &Channel) -> bool {
        channel.is_text() && channel.last_message > self.read.get(&channel.id).map_or(0, |r| r.last)
    }

    pub fn mentions(&self, channel: &str) -> u32 {
        self.read.get(channel).map_or(0, |r| r.mentions)
    }

    /// A server's unread state: whether anything is unread, and its pings.
    pub fn guild_unread(&self, guild: &str) -> (bool, u32) {
        self.guild(guild).map_or((false, 0), |g| {
            (g.channels.iter().any(|c| self.unread(c)), g.channels.iter().map(|c| self.mentions(&c.id)).sum())
        })
    }

    /// Marks `channel` read up to its last message; that message's id if anything changed
    /// (for telling Fluxer).
    pub fn mark_read(&mut self, channel: &str) -> Option<String> {
        let (c, _) = self.channel(channel)?;
        let last = c.last_message.max(
            self.messages
                .get(channel)
                .and_then(|l| l.iter().rev().find(|m| !m.pending))
                .and_then(|m| m.id.parse().ok())
                .unwrap_or(0),
        );
        let read = self.read.entry(channel.to_owned()).or_default();
        if last == 0 || (read.last >= last && read.mentions == 0) {
            return None;
        }
        read.last = last;
        read.mentions = 0;
        Some(last.to_string())
    }

    /// A message of yours, the last one in `channel` (for editing it with ↑).
    pub fn my_last(&self, channel: &str) -> Option<&Message> {
        self.messages.get(channel)?.iter().rev().find(|m| m.author_id == self.me && !m.pending)
    }

    fn set_last_message(&mut self, channel: &str, id: u64) {
        if let Some(dm) = self.dms.iter_mut().find(|c| c.id == channel) {
            dm.last_message = dm.last_message.max(id);
            self.sort_dms();
            return;
        }
        for g in &mut self.guilds {
            if let Some(c) = g.channels.iter_mut().find(|c| c.id == channel) {
                c.last_message = c.last_message.max(id);
                return;
            }
        }
    }

    /// A member list update from the gateway (`GUILD_MEMBER_LIST_UPDATE`).
    fn member_list(&mut self, d: &Value) -> Option<()> {
        let guild = text(d, "guild_id")?;
        let roles = self.guild(&guild).map(|g| g.roles.clone()).unwrap_or_default();
        let item = |v: &Value,
                    users: &mut HashMap<String, String>,
                    presence: &mut HashMap<String, Presence>|
         -> Option<ListItem> {
            if let Some(g) = v.get("group") {
                let id = text(g, "id").unwrap_or_default();
                let name = match id.as_str() {
                    "online" => "Online".to_owned(),
                    "offline" => "Offline".to_owned(),
                    other => roles.get(other).cloned().unwrap_or_else(|| "Members".into()),
                };
                return Some(ListItem::Group { name, count: g.get("count").and_then(Value::as_u64).unwrap_or(0) });
            }
            let m = v.get("member")?;
            let user = m.get("user")?;
            let id = text(user, "id")?;
            users.entry(id.clone()).or_insert_with(|| user_name(user));
            let name = text(m, "nick").unwrap_or_else(|| user_name(user));
            let status = m.get("presence").and_then(|p| text(p, "status")).unwrap_or_else(|| "offline".into());
            let seen = presence.entry(id.clone()).or_default();
            seen.status = status.clone();
            if let Some(mobile) = m.get("presence").and_then(|p| p.get("mobile")).and_then(Value::as_bool) {
                seen.mobile = mobile;
            }
            Some(ListItem::Member { id, name, status })
        };
        let list = self.members.entry(guild).or_default();
        if let Some(c) = text(d, "channel_id") {
            list.channel = c;
        }
        list.online = d.get("online_count").and_then(Value::as_u64).unwrap_or(list.online);
        list.total = d.get("member_count").and_then(Value::as_u64).unwrap_or(list.total);
        let mut items = std::mem::take(&mut list.items);
        for op in d.get("ops").and_then(Value::as_array).into_iter().flatten() {
            let index = op.get("index").and_then(Value::as_u64).map(|i| i as usize);
            let range = op.get("range").and_then(Value::as_array).map(|r| {
                (
                    r.first().and_then(Value::as_u64).unwrap_or(0) as usize,
                    r.get(1).and_then(Value::as_u64).unwrap_or(0) as usize,
                )
            });
            match op.get("op").and_then(Value::as_str) {
                Some("SYNC") => {
                    let (from, _) = range.unwrap_or((0, 0));
                    let new: Vec<ListItem> = op
                        .get("items")
                        .and_then(Value::as_array)
                        .map(|xs| xs.iter().filter_map(|x| item(x, &mut self.users, &mut self.presence)).collect())
                        .unwrap_or_default();
                    items.truncate(from.min(items.len()));
                    items.extend(new);
                }
                Some("INVALIDATE") => {
                    let (from, to) = range.unwrap_or((0, 0));
                    if from < items.len() {
                        items.drain(from..(to + 1).min(items.len()));
                    }
                }
                Some("INSERT") => {
                    if let (Some(i), Some(x)) =
                        (index, op.get("item").and_then(|x| item(x, &mut self.users, &mut self.presence)))
                    {
                        items.insert(i.min(items.len()), x);
                    }
                }
                Some("UPDATE") => {
                    if let (Some(i), Some(x)) =
                        (index, op.get("item").and_then(|x| item(x, &mut self.users, &mut self.presence)))
                        && i < items.len()
                    {
                        items[i] = x;
                    }
                }
                Some("DELETE") => {
                    if let Some(i) = index.filter(|&i| i < items.len()) {
                        items.remove(i);
                    }
                }
                _ => {}
            }
        }
        if let Some(list) = self.members.get_mut(&text(d, "guild_id")?) {
            list.items = items;
        }
        Some(())
    }

    fn sort_dms(&mut self) {
        self.dms.sort_by_key(|c| std::cmp::Reverse(c.last_message));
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
        let me = self.me.clone();
        let mut list: Vec<Message> = newest_first
            .as_array()
            .map(|ms| ms.iter().rev().filter_map(|m| message_for(m, &me)).collect())
            .unwrap_or_default();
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
            mentions_me: false,
            nick: None,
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
                let m = message_for(d, &self.me)?;
                let channel = m.channel.clone();
                self.users.entry(m.author_id.clone()).or_insert_with(|| m.author.clone());
                self.set_last_message(&channel, m.id.parse().unwrap_or(0));
                // A ping (every message in a DM is one), unless it's yours.
                let is_dm = self.dms.iter().any(|c| c.id == channel);
                if m.author_id == self.me {
                    let read = self.read.entry(channel.clone()).or_default();
                    read.last = read.last.max(m.id.parse().unwrap_or(0));
                } else if m.mentions_me || is_dm {
                    self.read.entry(channel.clone()).or_default().mentions += 1;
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
            "MESSAGE_ACK" => {
                let channel = text(d, "channel_id")?;
                let read = self.read.entry(channel.clone()).or_default();
                read.last = read.last.max(snowflake(d, "message_id"));
                read.mentions = d.get("mention_count").and_then(Value::as_u64).unwrap_or(0) as u32;
                Some(channel)
            }
            "PRESENCE_UPDATE" => {
                self.presence_update(d);
                None
            }
            "USER_UPDATE" if text(d, "id").as_deref() == Some(self.me.as_str()) => {
                if let Some(user) = self.me_user.as_object_mut() {
                    for (k, v) in d.as_object()? {
                        user.insert(k.clone(), v.clone());
                    }
                }
                self.my_name = user_name(&self.me_user);
                self.users.insert(self.me.clone(), self.my_name.clone());
                None
            }
            "USER_SETTINGS_UPDATE" => {
                if let Some(settings) = self.my_settings.as_object_mut() {
                    for (k, v) in d.as_object()? {
                        settings.insert(k.clone(), v.clone());
                    }
                }
                None
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                let id = text(d, "id")?;
                if let Some(u) = d.get("user") {
                    self.users.insert(id.clone(), user_name(u));
                }
                match text(d, "nickname") {
                    Some(nick) => self.nicknames.insert(id, nick),
                    None => self.nicknames.remove(&id),
                };
                None
            }
            "RELATIONSHIP_REMOVE" => {
                self.nicknames.remove(&text(d, "id")?);
                None
            }
            "USER_PINNED_DMS_UPDATE" => {
                let ids = d.as_array().or_else(|| d.get("pinned_dms").and_then(Value::as_array))?;
                self.pinned_dms = ids.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect();
                None
            }
            "GUILD_MEMBER_LIST_UPDATE" => {
                self.member_list(d);
                None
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
    fn nicknames_pins_unread_and_pings() {
        let mut store = Store::default();
        let mut data = ready();
        data["relationships"] =
            json!([{ "id": "2", "type": 1, "nickname": "Annie", "user": { "id": "2", "username": "ann" } }]);
        data["pinned_dms"] = json!(["50"]);
        data["read_states"] = json!([{ "id": "50", "last_message_id": "500", "mention_count": 0 }, { "id": "51", "last_message_id": "100", "mention_count": 2 }]);
        data["presences"] = json!([{ "user": { "id": "3" }, "status": "dnd", "custom_status": { "text": "busy", "emoji_name": "🔧" } }]);
        store.ready(&data);
        let dm = |s: &Store, id: &str| s.dms.iter().find(|c| c.id == id).unwrap().clone();
        assert_eq!(store.dm_name(&dm(&store, "50")), "Annie", "your nickname for a friend");
        assert_eq!(store.pinned_dms, ["50"]);
        assert!(!store.unread(&dm(&store, "50")));
        assert!(store.unread(&dm(&store, "51")), "its last message is newer than what you read");
        assert_eq!(store.mentions("51"), 2);
        assert_eq!(store.status_of("3"), "dnd");
        assert_eq!(store.presence["3"].custom.as_deref(), Some("🔧 busy"));
        // A new message in a DM pings; reading it clears that.
        let m = json!({ "id": "600", "channel_id": "50", "author": { "id": "2", "username": "ann" }, "content": "hi" });
        store.event("MESSAGE_CREATE", &m);
        assert!(store.unread(&dm(&store, "50")));
        assert_eq!(store.mentions("50"), 1);
        assert_eq!(store.mark_read("50").as_deref(), Some("600"));
        assert!(!store.unread(&dm(&store, "50")));
        assert_eq!(store.mark_read("50"), None, "nothing new to tell Fluxer");
    }

    #[test]
    fn a_member_list_follows_its_updates() {
        let mut store = Store::default();
        store.ready(&ready());
        let member = |id: &str, name: &str, status: &str| json!({ "member": { "user": { "id": id, "username": name }, "presence": { "status": status } } });
        store.event("GUILD_MEMBER_LIST_UPDATE", &json!({ "guild_id": "10", "online_count": 2, "member_count": 5, "ops": [
            { "op": "SYNC", "range": [0, 99], "items": [{ "group": { "id": "online", "count": 2 } }, member("2", "ann", "online"), member("3", "bob", "idle")] }
        ]}));
        let names = |s: &Store| {
            s.members["10"]
                .items
                .iter()
                .map(|i| match i {
                    ListItem::Group { name, .. } => name.clone(),
                    ListItem::Member { name, .. } => name.clone(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&store), ["Online", "ann", "bob"]);
        store.event(
            "GUILD_MEMBER_LIST_UPDATE",
            &json!({ "guild_id": "10", "ops": [
                { "op": "DELETE", "index": 1 }, { "op": "INSERT", "index": 2, "item": member("4", "cy", "online") }
            ]}),
        );
        assert_eq!(names(&store), ["Online", "bob", "cy"]);
        assert_eq!(store.status_of("4"), "online");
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
